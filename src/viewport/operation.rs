use super::{
    pick::View,
    proportional::{Influence, Proportional},
    snap::{SnapState, Snapping},
};
use crate::geometry::Mesh;
use crate::graph::{Attribute, BoneSpace, Graph, NodeId, Orientation, Scene, Transform};
use eframe::egui::*;
use glam::{EulerRot, Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    Move,
    Rotate,
    Scale,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::Move => "Move",
            Self::Rotate => "Rotate",
            Self::Scale => "Scale",
        }
    }
    fn limit(self) -> f32 {
        match self {
            Self::Move => 10000.,
            Self::Rotate => 360000.,
            Self::Scale => 1000.,
        }
    }
}

pub const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
pub const NAMES: [&str; 3] = ["X", "Y", "Z"];

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Pivot {
    #[default]
    Median,
    Individual,
    Active,
    Cursor,
}

impl Pivot {
    pub fn name(self) -> &'static str {
        match self {
            Self::Median => "Median Point",
            Self::Individual => "Individual Origins",
            Self::Active => "Active Element",
            Self::Cursor => "3D Cursor",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    pub orientation: Orientation,
    pub pivot: Pivot,
    pub cursor: Vec3,
    #[serde(default)]
    pub proportional: Proportional,
}

#[derive(Clone, Copy)]
pub struct Target {
    pub influence: Option<f32>,
    pub id: NodeId,
    pub origin: Vec3,
    pub rotation: Quat,
    // Recorded at the start of the gesture, before any preview is applied.
    pub node: Option<NodeTransform>,
}

#[derive(Clone, Copy)]
pub struct NodeTransform {
    // The node being updated may be downstream of the active owner.
    pub id: NodeId,
    pub initial: Transform,
    pub basis: Quat,
    pub parent: Option<BoneSpace>,
}

pub struct Frame {
    pub targets: Vec<Target>,
    pub pivot: Vec3,
    pub local: Quat,
    pub pivot_edit: bool,
}

// Compose in the requested axes, then return to the node's XYZ channels.
// Keep exact typed values and full turns for simple single-axis edits.
fn rotate(angles: &mut [f32; 3], current: Quat, axes: Quat, basis: Quat, delta: Transform) {
    if delta.rotation == [0.; 3] {
        return;
    }
    let relative = axes.conjugate() * basis;
    if relative.xyz().length_squared() < 1e-12 {
        if *angles == [0.; 3] {
            *angles = delta.rotation;
            return;
        }
        for i in 0..3 {
            if (0..3).all(|j| i == j || (angles[j] == 0. && delta.rotation[j] == 0.)) {
                angles[i] += delta.rotation[i];
                return;
            }
        }
    }
    let q = (relative * delta.rotation() * relative.conjugate() * current).normalize();
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    *angles = [x, y, z].map(f32::to_degrees);
}

impl NodeTransform {
    fn apply(&self, target: &Target, delta: Transform, tool: Tool, pivot_edit: bool) -> Transform {
        let mut t = self.initial;
        let basis = delta.orientation.basis(target.rotation);
        let movement = basis * Vec3::from(delta.translation);
        let pivot_axes = self.basis * t.pivot_rotation();
        if pivot_edit {
            match tool {
                Tool::Move => {
                    let local = self
                        .parent
                        .map_or(movement, |parent| parent.local_vector(movement));
                    t.pivot = (Vec3::from(t.pivot) + local).into();
                }
                Tool::Rotate => rotate(
                    &mut t.pivot_rotation,
                    self.initial.pivot_rotation(),
                    self.basis,
                    basis,
                    delta,
                ),
                Tool::Scale => {}
            }
            return t;
        }

        // A shared pivot or the 3D cursor can also move the node origin.
        let offset = target.origin - Vec3::from(delta.pivot);
        let shift = match tool {
            Tool::Move => movement,
            Tool::Rotate => {
                rotate(
                    &mut t.rotation,
                    self.initial.rotation(),
                    pivot_axes,
                    basis,
                    delta,
                );
                delta.world_rotation(basis) * offset - offset
            }
            Tool::Scale if delta.scale == [delta.scale[0]; 3] => {
                let factor = delta.scale[0];
                t.scale = t.scale.map(|s| s * factor);
                offset * (factor - 1.)
            }
            Tool::Scale => {
                // Project the requested stretch onto the node's scale axes.
                // A TRS node has three signed scales and no shear channels.
                let relative = basis.conjugate() * pivot_axes * t.rotation();
                let factors = Vec3::from(delta.scale);
                for (i, axis) in AXES.iter().enumerate() {
                    let dir = relative * *axis;
                    let weights = (dir * dir).map(|w| if w < 1e-10 { 0. } else { w });
                    t.scale[i] *= (weights / weights.element_sum()).dot(factors);
                }
                basis * (factors * (basis.conjugate() * offset)) - offset
            }
        };
        let local = if let Some(parent) = self.parent {
            t.orientation.basis(t.pivot_rotation()).conjugate() * parent.local_vector(shift)
        } else {
            self.basis.conjugate() * shift
        };
        t.translation = (Vec3::from(t.translation) + local).into();
        t
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Constraint {
    #[default]
    Free,
    Axis(usize),
    Plane(usize),
}

impl Constraint {
    pub fn allows(self, i: usize) -> bool {
        match self {
            Self::Free => true,
            Self::Axis(a) => i == a,
            Self::Plane(a) => i != a,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Axis(a) => NAMES[a],
            Self::Plane(a) => ["YZ", "XZ", "XY"][a],
        }
    }
    fn fields(self, tool: Tool) -> usize {
        match self {
            Self::Free if tool != Tool::Rotate => 3,
            Self::Plane(_) => 2,
            _ => 1,
        }
    }
}

#[derive(Default)]
pub(super) struct Numbers {
    fields: [String; 3],
    index: usize,
}

impl Numbers {
    fn push(&mut self, text: &str) {
        let field = &mut self.fields[self.index];
        if field.len() + text.len() <= 128 {
            field.push_str(text);
        }
    }

    fn edit_key(&mut self, key: Key, text_input: bool) {
        match key {
            Key::Backspace => {
                self.fields[self.index].pop();
            }
            Key::Delete => *self = Self::default(),
            _ if !text_input => {
                let key = key.symbol_or_name();
                if key.chars().count() == 1 && "0123456789.,-−+*/%^()".contains(key) {
                    self.push(key);
                }
            }
            _ => {}
        }
    }

    pub(super) fn distance_input(&mut self, events: &[Event], shortcut: &str) {
        let text_input = events.iter().any(|e| matches!(e, Event::Text(_)));
        for event in events {
            match event {
                // Ignore native shortcut text and repeats, but keep the
                // same letter inside an expression such as 1e-3 or pi/4.
                Event::Text(text) if self.entered() || !text.eq_ignore_ascii_case(shortcut) => {
                    self.push(text)
                }
                Event::Paste(text) => self.push(text.trim()),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.command && !modifiers.ctrl && !modifiers.alt => {
                    self.edit_key(*key, text_input)
                }
                _ => {}
            }
        }
    }

    pub(super) fn distance(&self, mouse: f32) -> Option<f32> {
        if self.entered() {
            self.value(0, Tool::Move)
        } else {
            Some(mouse.clamp(-10000., 10000.))
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.fields[0]
    }

    fn entered(&self) -> bool {
        self.index > 0 || self.fields.iter().any(|s| !s.is_empty())
    }

    fn value(&self, slot: usize, tool: Tool) -> Option<f32> {
        if self.fields[slot].is_empty() {
            return Some(if tool == Tool::Scale { 1. } else { 0. });
        }
        let text = self.fields[slot].trim();
        // Keep the existing sign shortcut after a plain number. A following
        // operand turns the same keystroke into subtraction or addition.
        let number = if let Some(prefix) = text.strip_suffix(['-', '−', '+'])
            && let Ok(v) = prefix.replace('−', "-").replace(',', ".").parse::<f64>()
        {
            if text.ends_with('+') { v.abs() } else { -v }
        } else {
            crate::ui::evaluate_number(text)?
        };
        (number.is_finite() && number.abs() <= f64::from(tool.limit())).then_some(number as f32)
    }

    fn valid(&self, tool: Tool) -> bool {
        self.fields
            .iter()
            .enumerate()
            .all(|(i, _)| self.value(i, tool).is_some())
    }
}

pub struct Operation {
    pub(super) bezier: Option<super::bezier::Handle>,
    pub frame: Frame,
    pub snap: SnapState,
    settings: Settings,
    orientation: Orientation,
    pub mask: Option<Attribute>,
    pub(super) influence: Option<Box<Influence>>,
    pub transform: Transform,
    pub tool: Tool,
    start: Pos2,
    pointer: Pos2,
    pub drag: bool,
    pub direct_drag: bool,
    pub constraint: Constraint,
    numbers: Numbers,
    angle: f32,
}

impl Operation {
    pub fn new(
        frame: Frame,
        mask: Option<Attribute>,
        mesh: Arc<Mesh>,
        settings: Settings,
        tool: Tool,
        start: Pos2,
        drag: bool,
    ) -> Self {
        Self {
            bezier: None,
            frame,
            snap: SnapState::new(mesh, start),
            settings,
            orientation: settings.orientation,
            mask,
            influence: None,
            transform: Transform::default(),
            tool,
            start,
            pointer: start,
            drag,
            direct_drag: false,
            constraint: Constraint::Free,
            numbers: Numbers::default(),
            angle: 0.,
        }
    }

    pub fn valid(&self) -> bool {
        self.numbers.valid(self.tool)
    }

    pub fn basis(&self) -> Quat {
        self.orientation.basis(self.frame.local)
    }

    pub fn for_target(&self, target: &Target) -> Transform {
        let mut t = self.transform;
        if let Some(weight) = target.influence {
            t.translation = t.translation.map(|v| v * weight);
            t.rotation = t.rotation.map(|v| v * weight);
            t.scale = t.scale.map(|v| 1. + (v - 1.) * weight);
        }
        if self.settings.pivot == Pivot::Individual && self.mask.is_none() {
            t.pivot = target.origin.into();
        }
        // A shared pivot also shares the active object's local frame. With
        // individual origins each object can instead use its own axes.
        let view_relative = self.constraint == Constraint::Free
            && (self.tool == Tool::Rotate || (self.tool == Tool::Move && !self.numbers.entered()));
        if t.orientation == Orientation::Local
            && (self.settings.pivot != Pivot::Individual || view_relative)
            && self
                .frame
                .targets
                .last()
                .is_some_and(|active| active.id != target.id)
        {
            t.orientation = Orientation::Active(self.frame.local);
        }
        match &target.node {
            Some(node) => node.apply(target, t, self.tool, self.frame.pivot_edit),
            None => t,
        }
    }

    pub fn input(&mut self, events: &[Event], starting: bool, options: &mut Proportional) {
        // Native input sends both a physical keystroke and text. Keep the
        // opening transform shortcut and axis keys out of the expression.
        let mut opening = starting && !self.drag;
        let text_input = events.iter().any(|e| matches!(e, Event::Text(_)));
        for event in events {
            // Let O complete function names such as cos, round and floor.
            let in_function = self.numbers.fields[self.numbers.index]
                .ends_with(|c: char| c.is_ascii_alphabetic());
            if !starting
                && !in_function
                && matches!(event, Event::Key { key: Key::O, .. })
                && self.supports_proportional()
            {
                options.shortcut(event, self.mask.is_some());
            }
            match event {
                Event::Text(text) => {
                    let is_tool = opening
                        && matches!(
                            (self.tool, text.as_str()),
                            (Tool::Move, "g" | "G")
                                | (Tool::Rotate, "r" | "R")
                                | (Tool::Scale, "s" | "S")
                        );
                    opening = false;
                    if !is_tool
                        && !matches!(text.as_str(), "x" | "X" | "y" | "Y" | "z" | "Z")
                        && (in_function || !text.eq_ignore_ascii_case("o"))
                    {
                        self.numbers.push(text);
                    }
                }
                Event::Paste(text) => self.numbers.push(text.trim()),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } if !modifiers.command && !modifiers.ctrl && !modifiers.alt => {
                    if let Some(axis) = [Key::X, Key::Y, Key::Z].iter().position(|k| k == key) {
                        if *repeat {
                            continue;
                        }
                        let next = if modifiers.shift {
                            Constraint::Plane(axis)
                        } else {
                            Constraint::Axis(axis)
                        };
                        if self.constraint != next {
                            self.constraint = next;
                            self.orientation = self.settings.orientation;
                        } else if self.orientation == self.settings.orientation {
                            self.orientation = if self.orientation == Orientation::Global {
                                Orientation::Local
                            } else {
                                Orientation::Global
                            };
                        } else {
                            self.constraint = Constraint::Free;
                            self.orientation = self.settings.orientation;
                        }
                        self.numbers.index = 0;
                        self.numbers.fields[1..].fill(String::new());
                    } else if *key == Key::Tab && !modifiers.shift {
                        let n = self.constraint.fields(self.tool);
                        self.numbers.index = (self.numbers.index + 1) % n;
                    } else {
                        self.numbers.edit_key(*key, text_input);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn preview(
        &mut self,
        view: &View,
        pointer: Option<Pos2>,
        scene: &mut Scene,
        graph: &Graph,
        snap: Snapping,
    ) {
        // Keep keyboard input live if the pointer leaves the window.
        let pos = pointer.unwrap_or(self.pointer);
        self.pointer = pos;
        let pivot = self.frame.pivot;
        let basis = self.basis();
        let center = view.screen(pivot);
        let delta = pos - self.start;
        let mut t = Transform {
            pivot: pivot.into(),
            orientation: self.orientation,
            ..Default::default()
        };
        let typed = self.numbers.entered();
        self.snap.update(
            view,
            scene,
            &self.frame,
            self.mask.as_ref(),
            (snap.enabled && !typed).then_some(snap.mode),
            pos,
        );
        let reference = self.snap.reference(pivot, basis);
        let value = |i| {
            self.numbers
                .value(i, self.tool)
                .unwrap_or(if self.tool == Tool::Scale { 1. } else { 0. })
        };
        let allowed = (0..3).filter(|&i| self.constraint.allows(i));
        let a = self.start - center;
        let b = pos - center;
        match self.tool {
            Tool::Move => {
                if typed {
                    for (slot, i) in allowed.enumerate() {
                        t.translation[i] = value(slot);
                    }
                } else if let Some(target) = self.snap.target(pivot, basis) {
                    for i in allowed {
                        t.translation[i] = target[i];
                    }
                } else {
                    t.translation = view
                        .translation(pivot, basis, delta, self.constraint)
                        .to_array()
                        .map(|d| snap.increment(Tool::Move, d));
                }
            }
            Tool::Rotate => {
                let view_axis = basis.conjugate() * view.right.cross(view.up).normalize();
                let axis = match self.constraint {
                    Constraint::Axis(i) => AXES[i],
                    _ => view_axis,
                };
                let angle = if typed {
                    value(0)
                } else if let Some(degrees) = reference.as_ref().and_then(|r| r.angle(axis)) {
                    degrees
                } else if let Constraint::Axis(axis) = self.constraint {
                    view.rotation(pivot, basis, axis, a, b).to_degrees()
                } else if a.length() < 8. {
                    (delta.x * 0.012).to_degrees()
                } else {
                    (b.x * a.y - b.y * a.x).atan2(a.dot(b)).to_degrees()
                };
                let angle = if typed {
                    angle
                } else {
                    snap.increment(Tool::Rotate, angle)
                };
                self.angle = angle;
                match self.constraint {
                    Constraint::Free => {
                        let q = Quat::from_axis_angle(view_axis, angle.to_radians());
                        let (x, y, z) = q.to_euler(EulerRot::XYZ);
                        t.rotation = [x, y, z].map(f32::to_degrees);
                    }
                    Constraint::Axis(i) => t.rotation[i] = angle,
                    Constraint::Plane(excluded) => {
                        let angles = reference.as_ref().and_then(|r| r.plane_angles(excluded));
                        for (slot, i) in allowed.enumerate() {
                            t.rotation[i] = if typed {
                                value(slot)
                            } else if let Some(angles) = angles {
                                angles[i]
                            } else {
                                snap.increment(Tool::Rotate, [-delta.y, delta.x][slot] * 0.55)
                            };
                        }
                    }
                }
            }
            Tool::Scale => {
                let factor = if let Some(f) = reference.and_then(|r| r.factor(self.constraint)) {
                    f
                } else if a.length() < 10. {
                    1. + delta.x * 0.01
                } else if let Constraint::Axis(axis) = self.constraint
                    && let projected = view.axis(pivot, basis, axis)
                    && projected.length_sq() > 0.01
                {
                    let dir = projected.normalized();
                    let length = a.dot(dir);
                    if length.abs() > 5. {
                        b.dot(dir) / length
                    } else {
                        1. + delta.dot(dir) / 80.
                    }
                } else {
                    b.length() / a.length()
                };
                let uniform = self.numbers.fields[1..].iter().all(String::is_empty);
                for (slot, i) in allowed.enumerate() {
                    t.scale[i] = if typed {
                        value(if uniform { 0 } else { slot })
                    } else {
                        snap.increment(Tool::Scale, factor).clamp(-1000., 1000.)
                    };
                }
            }
        }
        self.transform = t;
        if let Some(handle) = &self.bezier {
            handle.preview(scene, t, basis);
            Scene::resolve_branches(&mut scene.parts);
            return;
        }
        // Override only the affected nodes. Applying a second layer here
        // would double-weight masks and skip downstream consumers.
        let preview: Vec<_> = self
            .frame
            .targets
            .iter()
            .filter_map(|target| Some((target.node.as_ref()?.id, self.for_target(target))))
            .collect();
        if !preview.is_empty() {
            let edit =
                (self.frame.pivot_edit || self.mask.is_some()).then(|| self.frame.targets[0].id);
            *scene =
                graph.interaction_scene(edit, self.frame.targets.iter().map(|t| t.id), &preview);
        }
        for target in self
            .frame
            .targets
            .iter()
            .filter(|target| target.node.is_none())
        {
            let t = self.for_target(target);
            for part in scene.parts.iter_mut().filter(|p| p.owner == target.id) {
                part.transform(t, self.mask.as_ref(), 0);
            }
        }
        Scene::resolve_branches(&mut scene.parts);
    }

    pub fn readout(&self) -> String {
        let t = self.transform;
        let unit = match self.tool {
            Tool::Move => " m",
            Tool::Rotate => "°",
            Tool::Scale => "×",
        };
        let value = if self.numbers.entered() {
            let count = self.constraint.fields(self.tool);
            let per_axis = self.numbers.index > 0
                || self.numbers.fields[1..].iter().any(|s| !s.is_empty())
                || self.tool != Tool::Scale;
            let fields = &self.numbers.fields[..if per_axis { count } else { 1 }];
            fields
                .iter()
                .enumerate()
                .map(|(slot, n)| {
                    let label = if fields.len() > 1 {
                        NAMES[(0..3)
                            .filter(|&i| self.constraint.allows(i))
                            .nth(slot)
                            .unwrap()]
                    } else {
                        ""
                    };
                    let n = if n.is_empty() { "_" } else { n.as_str() };
                    if slot == self.numbers.index {
                        format!("{label} [{n}]")
                    } else {
                        format!("{label} {n}")
                    }
                })
                .collect::<Vec<_>>()
                .join("   ")
        } else if self.tool == Tool::Rotate && !matches!(self.constraint, Constraint::Plane(_)) {
            format!("{:.2}", self.angle)
        } else {
            let v = match self.tool {
                Tool::Rotate => t.rotation,
                Tool::Scale => t.scale,
                Tool::Move => t.translation,
            };
            (0..3)
                .filter(|&i| self.constraint.allows(i))
                .map(|i| format!("{:.3}", v[i]))
                .collect::<Vec<_>>()
                .join("   ")
        };
        format!(
            "{}{}   {} {}    {}{}",
            self.tool.name(),
            if self.frame.pivot_edit { " Pivot" } else { "" },
            self.orientation.name(),
            self.constraint.name(),
            value,
            unit
        )
    }

    pub fn hint(&self) -> String {
        if !self.valid() {
            return format!(
                "Enter a number between −{} and {}   •   Backspace  Edit     •     Esc  Cancel",
                self.tool.limit(),
                self.tool.limit()
            );
        }
        if self.influence.is_some() {
            return "Wheel  Radius   •   Shift+O  Falloff   •   O  Disable   •   X Y Z  Lock   •   Ctrl  Invert snapping   •   Esc  Cancel".to_owned();
        }
        if self.drag {
            return "Release to confirm     •     Ctrl  Invert snapping     •     Esc  Cancel"
                .to_owned();
        }
        "X Y Z  Lock   •   Shift + axis  Exclude   •   Ctrl  Invert snapping   •   Type a value   •   Enter  Confirm   •   Esc  Cancel".to_owned()
    }
}
