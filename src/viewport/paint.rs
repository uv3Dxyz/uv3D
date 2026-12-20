mod falloff;
mod symmetry;

use super::{
    elements::{Range as PartRange, Values, ranges},
    pick::Picker,
};
use crate::geometry::Mesh;
use crate::graph::{Attribute, AttributeType, Element, MeshKey, NodeId, Scene, SelectionPart};
use crate::ui::{self, Icon, LABEL, TEXT};
use eframe::egui::*;
use falloff::Falloff;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use symmetry::Mirrors;

// A click-only button above the viewport can share hover with the canvas,
// which is still the drag target. Don't begin a stroke underneath that button.
pub(super) fn over_canvas(response: &Response) -> bool {
    response.hovered()
        && response.ctx.interaction_snapshot(|s| s.hovered.len() == 1)
        && !Popup::is_any_open(&response.ctx)
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum BrushKind {
    Draw,
    Add,
    Subtract,
    Smooth,
}

impl BrushKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Draw => "Draw",
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Smooth => "Smooth",
        }
    }

    pub fn choose(&mut self, ui: &mut Ui) {
        ui.set_min_width(125.);
        for (kind, hint) in [
            (Self::Draw, "Blend toward a value"),
            (Self::Add, "Increase weights or set elements to true"),
            (Self::Subtract, "Decrease weights or set elements to false"),
            (Self::Smooth, "Average connected elements  (hold Shift)"),
        ] {
            ui.selectable_value(self, kind, kind.name())
                .on_hover_text(hint);
        }
    }

    pub fn value_label(self, data_type: AttributeType) -> Option<&'static str> {
        match self {
            Self::Draw => Some("Value"),
            Self::Add | Self::Subtract if data_type == AttributeType::Float => Some("Amount"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Draw(f32),
    Add(f32),
    Smooth,
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Brush {
    pub kind: BrushKind,
    pub boolean: bool,
    pub weight: f32,
    pub radius: f32,
    pub strength: f32,
    pub symmetry: [bool; 3],
    pub falloff: Falloff,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            kind: BrushKind::Draw,
            boolean: true,
            weight: 1.,
            radius: 42.,
            strength: 1.,
            symmetry: [false; 3],
            falloff: Falloff::default(),
        }
    }
}

impl Brush {
    fn action(self, data_type: AttributeType, mods: Modifiers) -> Action {
        if mods.shift {
            return Action::Smooth;
        }
        if mods.ctrl || mods.command {
            return Action::Draw(0.);
        }
        let amount = if data_type == AttributeType::Float {
            self.weight
        } else {
            1.
        };
        match self.kind {
            BrushKind::Draw => Action::Draw(self.value(data_type)),
            BrushKind::Add => Action::Add(amount),
            BrushKind::Subtract => Action::Add(-amount),
            BrushKind::Smooth => Action::Smooth,
        }
    }

    fn influence(self, data_type: AttributeType, index: u32, proximity: f32) -> f32 {
        let amount = self.strength * self.falloff.sample(data_type, 1. - proximity);
        if data_type == AttributeType::Boolean {
            // Binary values cannot be partially blended. Use stable coverage
            // so the same stroke produces the same mask at any frame rate.
            let threshold = index.wrapping_mul(0x9e37_79b9) as f32 / u32::MAX as f32;
            return f32::from(amount >= 1. || amount > threshold);
        }
        amount
    }

    pub fn value(self, data_type: AttributeType) -> f32 {
        match data_type {
            AttributeType::Boolean => f32::from(self.boolean),
            AttributeType::Float => self.weight,
        }
    }

    pub fn shortcuts(&mut self, ctx: &Context) {
        let step = ctx.input(|i| {
            i.num_presses(Key::CloseBracket) as f32 - i.num_presses(Key::OpenBracket) as f32
        });
        if step != 0. {
            self.radius = (self.radius * 1.15_f32.powf(step)).clamp(2., 300.);
            ctx.request_repaint();
        }
    }

    pub fn menu(&mut self, ui: &Ui, at: Pos2, data_type: AttributeType, painting: bool) {
        let control = |x: f32, width: f32, id, text: &str| {
            let origin = at + vec2(x, 0.);
            let rect = Rect::from_center_size(origin + vec2(width * 0.5, 0.), vec2(width, 28.));
            let response = ui::hit(ui, rect, id);
            let color = ui::highlight(ui.painter(), &response, false);
            ui::label(ui.painter(), origin + vec2(7., 0.), text, 14., TEXT);
            Icon::Down.draw(
                ui.painter(),
                rect.right_center() - vec2(12., 0.),
                14.,
                color,
            );
            response
        };
        let kind = if painting { self.kind } else { BrushKind::Draw };
        if painting {
            let button = control(0., 88., "Paint brush", kind.name());
            Popup::menu(&button).show(|ui| self.kind.choose(ui));
            ui::divider(ui.painter(), at.x + 91., at.y);
        }
        let x = if painting { 94. } else { 0. };
        if let Some(title) = kind.value_label(data_type) {
            let value = match data_type {
                AttributeType::Boolean => if self.boolean { "True" } else { "False" }.to_owned(),
                AttributeType::Float => format!("{:.3}", self.weight),
            };
            let button = control(x, 114., "Attribute value", &format!("{title} {value}"));
            Popup::from_toggle_button_response(&button)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.strong("Attribute value");
                    match data_type {
                        AttributeType::Boolean => {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.boolean, true, "True");
                                ui.selectable_value(&mut self.boolean, false, "False");
                            });
                        }
                        AttributeType::Float => {
                            ui.add(Slider::new(&mut self.weight, 0.0..=1.).text(title));
                        }
                    }
                });
        } else {
            let text = format!("Strength  {:.2}", self.strength);
            ui::label(ui.painter(), at + vec2(x + 8., 0.), text, 14., LABEL);
        }
        ui::divider(ui.painter(), at.x + x + 117., at.y);
        if !painting {
            ui::label(
                ui.painter(),
                at + vec2(144., 0.),
                "Enter  Assign",
                14.,
                LABEL,
            );
            return;
        }
        let button = control(
            214.,
            79.,
            "Brush settings",
            &format!("{:.0} px", self.radius),
        )
        .on_hover_text("Radius  (F)\nStrength  (Shift+F)");
        Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.strong("Brush settings");
                ui.add(
                    Slider::new(&mut self.radius, 2.0..=300.)
                        .integer()
                        .suffix(" px")
                        .text("Radius"),
                );
                ui.add(Slider::new(&mut self.strength, 0.0..=1.).text("Strength"));
                if data_type == AttributeType::Boolean {
                    ui.weak("Strength controls mask coverage");
                }
                ui.weak("Shift to smooth   •   Ctrl to erase");
            });
    }

    pub fn cursor(self, p: &Painter, response: &Response, data_type: AttributeType, active: bool) {
        let ctx = &response.ctx;
        if !(over_canvas(response) || active) {
            return;
        }
        let Some(pos) = ctx
            .pointer_interact_pos()
            .filter(|&pos| response.rect.contains(pos))
        else {
            return;
        };
        ctx.set_cursor_icon(CursorIcon::None);
        let action = self.action(data_type, ctx.input(|i| i.modifiers));
        let color = match action {
            Action::Smooth => ui::MINT,
            Action::Draw(0.) => ui::PINK,
            Action::Add(v) if v < 0. => ui::PINK,
            Action::Add(_) => ui::BLUE,
            _ => Color32::WHITE,
        };
        p.circle_stroke(pos, self.radius, (3., Color32::from_black_alpha(155)));
        p.circle_stroke(pos, self.radius, (1.3, color));
        let core = self.falloff.core(data_type);
        if core > 0. && core < 1. {
            p.circle_stroke(pos, self.radius * core, (1., color.gamma_multiply(0.65)));
        }
        p.circle_filled(pos, 2.5, Color32::BLACK);
        p.circle_filled(pos, 1.5, color);
        if action == Action::Smooth && self.kind != BrushKind::Smooth {
            let at = pos + vec2(13., -16.);
            p.rect_filled(
                Rect::from_min_size(at - vec2(5., 10.), vec2(60., 20.)),
                4,
                ui::BAR,
            );
            ui::label(p, at, "Smooth", 13., color);
        }
    }
}

enum Setting {
    Radius,
    Strength,
}

pub(super) struct Adjustment {
    setting: Setting,
    center: Pos2,
    original: f32,
}

impl Adjustment {
    const FULL_STRENGTH: f32 = 150.;

    pub fn begin(response: &Response, brush: Brush) -> Option<Self> {
        let ctx = &response.ctx;
        if !over_canvas(response) || ctx.egui_wants_keyboard_input() {
            return None;
        }
        let pointer = ctx.pointer_interact_pos()?;
        let shift = ctx.input(|i| {
            if i.pointer.any_down() {
                return None;
            }
            i.events.iter().find_map(|event| match event {
                Event::Key {
                    key: Key::F,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if !modifiers.any() || modifiers.shift_only() => Some(modifiers.shift),
                _ => None,
            })
        })?;
        let (setting, original, radius) = if shift {
            (
                Setting::Strength,
                brush.strength,
                brush.strength * Self::FULL_STRENGTH,
            )
        } else {
            (Setting::Radius, brush.radius, brush.radius)
        };
        // Start on the rim, so invoking the control never changes the value.
        let direction = if pointer.x - radius < response.rect.left() {
            1.
        } else {
            -1.
        };
        let center = pointer + vec2(direction * radius, 0.);
        ctx.request_repaint();
        Some(Self {
            setting,
            center,
            original,
        })
    }

    pub fn update(&self, ctx: &Context, brush: &mut Brush) -> bool {
        let value = match self.setting {
            Setting::Radius => &mut brush.radius,
            Setting::Strength => &mut brush.strength,
        };
        let cancel = ctx.input(|i| {
            i.key_pressed(Key::Escape)
                || i.pointer.secondary_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
        });
        if cancel {
            *value = self.original;
            ctx.request_repaint();
            return true;
        }
        if let Some(pos) = ctx.pointer_interact_pos() {
            let distance = self.center.distance(pos);
            *value = match self.setting {
                Setting::Radius => distance.clamp(2., 300.),
                Setting::Strength => (distance / Self::FULL_STRENGTH).clamp(0., 1.),
            };
        }
        let done = ctx.input(|i| i.pointer.primary_pressed() || i.key_pressed(Key::Enter));
        if done {
            ctx.request_repaint();
        }
        done
    }

    pub fn show(&self, p: &Painter, brush: Brush) {
        let Some(pos) = p.ctx().pointer_interact_pos() else {
            return;
        };
        p.ctx().set_cursor_icon(CursorIcon::None);
        let (radius, label) = match self.setting {
            Setting::Radius => (brush.radius, format!("Radius   {:.0} px", brush.radius)),
            Setting::Strength => {
                p.circle(
                    self.center,
                    Self::FULL_STRENGTH,
                    Color32::from_black_alpha(58),
                    (1.2, Color32::from_white_alpha(160)),
                );
                (
                    brush.strength * Self::FULL_STRENGTH,
                    format!("Strength   {:.2}", brush.strength),
                )
            }
        };
        p.circle(
            self.center,
            radius,
            ui::PURPLE.gamma_multiply(0.12),
            (3., Color32::from_black_alpha(160)),
        );
        p.circle_stroke(self.center, radius, (1.5, ui::PURPLE));
        p.line_segment([self.center, pos], (1., Color32::WHITE));
        for at in [self.center, pos] {
            p.circle(at, 3.5, Color32::WHITE, (1.5, ui::BAR));
        }
        let at = p
            .clip_rect()
            .shrink2(vec2(72., 20.))
            .clamp(pos - vec2(0., 28.));
        p.rect_filled(Rect::from_center_size(at, vec2(130., 28.)), 5, ui::BAR);
        p.text(
            at,
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.),
            TEXT,
        );
    }
}

pub fn legend(p: &Painter, at: Pos2, data_type: AttributeType) {
    let blue = Color32::from_rgb(58, 83, 171);
    let yellow = Color32::from_rgb(255, 240, 92);
    if data_type == AttributeType::Boolean {
        for (offset, color, name) in [(0., yellow, "True"), (64., blue, "False")] {
            let end = at - vec2(offset, 0.);
            ui::right(p, end, name, 13., LABEL);
            p.circle_filled(end - vec2(42., 0.), 5., color);
        }
    } else {
        ui::right(p, at, "1", 13., LABEL);
        ui::right(p, at - vec2(134., 0.), "0", 13., LABEL);
        let mut ramp = epaint::Mesh::default();
        for (i, color) in [blue, Color32::from_rgb(20, 219, 207), yellow]
            .into_iter()
            .enumerate()
        {
            let pos = at - vec2(126. - i as f32 * 55., 0.);
            ramp.colored_vertex(pos - vec2(0., 4.), color);
            ramp.colored_vertex(pos + vec2(0., 4.), color);
        }
        ramp.indices.extend([0, 1, 2, 1, 2, 3, 2, 3, 4, 3, 4, 5]);
        p.add(ramp);
    }
}

// Build one ring per element in the mesh's own index space. Join inputs never
// share neighbors, even when their positions are identical.
struct Neighbors(Vec<Vec<u32>>);

impl Neighbors {
    fn new(part: PartRange<'_>, mesh: &Mesh, domain: Element) -> Self {
        let mut neighbors = vec![Vec::new(); part.len(domain)];
        let mut connect = |a: usize, b: usize| {
            neighbors[a].push(b as u32);
            neighbors[b].push(a as u32);
        };
        match domain {
            Element::Vertex => {
                for i in 0..part.len(Element::Edge) {
                    let [a, b, _, _] = part.vertices(mesh, Element::Edge, i);
                    connect(a - part.first, b - part.first);
                }
            }
            Element::Edge => {
                let mut incident = vec![Vec::new(); part.len(Element::Vertex)];
                for i in 0..part.len(domain) {
                    let [a, b, _, _] = part.vertices(mesh, domain, i);
                    for v in [a, b] {
                        let edges = &mut incident[v - part.first];
                        for &other in edges.iter() {
                            connect(i, other);
                        }
                        edges.push(i);
                    }
                }
            }
            Element::Face => {
                let mut borders = HashMap::new();
                for i in 0..part.len(domain) {
                    let [a, b, c, d] = part.vertices(mesh, domain, i);
                    for (u, v) in [(a, b), (b, c), (c, d), (d, a)] {
                        if let Some(other) = borders.insert((u.min(v), u.max(v)), i) {
                            connect(i, other);
                        }
                    }
                }
            }
        }
        Self(neighbors)
    }

    fn average(
        &self,
        index: u32,
        part: Option<&SelectionPart>,
        base: f32,
        data_type: AttributeType,
    ) -> f32 {
        let Some(part) = part else { return 0. };
        let ring = &self.0[index as usize];
        let sum = ring.iter().map(|&i| part.value(i)).sum::<f32>();
        match data_type {
            AttributeType::Float => (base + sum) / (ring.len() + 1) as f32,
            AttributeType::Boolean => {
                let half = ring.len() as f32 * 0.5;
                if sum == half {
                    base
                } else {
                    f32::from(sum > half)
                }
            }
        }
    }
}

// Keep the input projection fixed and read all values from the same snapshot
// until the action changes. Each element uses its strongest sample only once.
pub struct Stroke {
    before: Attribute,
    baseline: Attribute,
    action: Option<Action>,
    neighbors: BTreeMap<MeshKey, Neighbors>,
    brush: Brush,
    picker: Arc<Picker>,
    mirrors: Mirrors,
    previous: Option<Pos2>,
    applied: Values,
}

impl Stroke {
    pub fn new(attribute: &Attribute, brush: Brush, scene: &Scene, picker: Arc<Picker>) -> Self {
        Self {
            before: attribute.clone(),
            baseline: attribute.clone(),
            action: None,
            neighbors: BTreeMap::new(),
            brush,
            mirrors: Mirrors::new(brush.symmetry, scene, &picker),
            picker,
            previous: None,
            applied: Values::new(),
        }
    }

    pub fn update(
        &mut self,
        ctx: &Context,
        scene: &Scene,
        attribute: &mut Attribute,
        id: NodeId,
    ) -> bool {
        let cancel = ctx.input(|i| {
            i.key_pressed(Key::Escape)
                || i.pointer.secondary_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
        });
        if cancel {
            attribute.clone_from(&self.before);
            ctx.request_repaint();
            return true;
        }
        let (down, action) = ctx.input(|i| {
            (
                i.pointer.primary_down(),
                self.brush.action(attribute.data_type, i.modifiers),
            )
        });
        let pos = ctx.pointer_interact_pos();
        if (down || self.action.is_none()) && self.action != Some(action) {
            self.applied.clear();
            self.baseline.clone_from(attribute);
            self.action = Some(action);
        }
        if let Some(end) = pos
            && self.previous != pos
        {
            let start = self
                .previous
                .or_else(|| ctx.input(|i| i.pointer.press_origin()))
                .unwrap_or(end);
            self.previous = pos;
            let mut changes = self.mirrors.sample(
                &self.picker,
                scene,
                attribute.domain,
                start,
                end,
                self.brush.radius,
            );
            let action = self.action.unwrap();
            for part in ranges(scene) {
                let key = &part.part.key;
                let Some(values) = changes.get_mut(key).filter(|v| !v.is_empty()) else {
                    continue;
                };
                let neighbors = (action == Action::Smooth).then(|| {
                    self.neighbors.entry(key.clone()).or_insert_with(|| {
                        Neighbors::new(part, self.picker.mesh(), attribute.domain)
                    })
                });
                let applied = self.applied.entry(key.clone()).or_default();
                let original = self.baseline.parts.get(key);
                values.retain(|i, value| {
                    let coverage_key = if attribute.data_type == AttributeType::Boolean {
                        self.mirrors
                            .coverage_key(part, self.picker.mesh(), attribute.domain, *i)
                    } else {
                        *i
                    };
                    let alpha = self
                        .brush
                        .influence(attribute.data_type, coverage_key, *value);
                    let strongest = applied.entry(*i).or_default();
                    if alpha <= *strongest {
                        return false;
                    }
                    *strongest = alpha;
                    let base = original.map_or(0., |p| p.value(*i));
                    *value = match action {
                        Action::Draw(target) => base * (1. - alpha) + target * alpha,
                        Action::Add(amount) => (base + amount * alpha).clamp(0., 1.),
                        Action::Smooth => {
                            let mean = neighbors.as_ref().unwrap().average(
                                *i,
                                original,
                                base,
                                attribute.data_type,
                            );
                            base * (1. - alpha) + mean * alpha
                        }
                    };
                    *value != base
                });
            }
            changes.retain(|_, v| !v.is_empty());
            if !changes.is_empty() {
                attribute.write(scene, self.picker.mesh(), id, changes);
                ctx.request_repaint();
            }
        }
        if !down {
            ctx.request_repaint();
        }
        !down
    }
}
