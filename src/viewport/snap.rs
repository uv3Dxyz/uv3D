use super::{
    elements::ranges,
    operation::{AXES, Constraint, Frame, Tool},
    pick::{Picker, View},
};
use crate::{
    geometry::Mesh,
    graph::{Attribute, Element, Scene},
    ui::{BAR, MINT, PURPLE},
};
use eframe::egui::*;
use glam::{Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum SnapMode {
    Increment,
    Vertex,
    Edge,
    Midpoint,
    Face,
}

impl SnapMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Increment => "Increment",
            Self::Vertex => "Vertex",
            Self::Edge => "Edge",
            Self::Midpoint => "Edge Midpoint",
            Self::Face => "Face",
        }
    }
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Snapping {
    pub enabled: bool,
    pub mode: SnapMode,
    pub distance: f32,
    pub angle: f32,
    pub scale: f32,
}

impl Default for Snapping {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: SnapMode::Increment,
            distance: 0.5,
            angle: 5.,
            scale: 0.1,
        }
    }
}

impl Snapping {
    pub fn effective(mut self, ctrl: bool) -> Self {
        self.enabled ^= ctrl;
        self
    }

    pub fn increment(self, tool: Tool, value: f32) -> f32 {
        if !self.enabled || self.mode != SnapMode::Increment {
            return value;
        }
        let (step, origin) = match tool {
            Tool::Move => (self.distance, 0.),
            Tool::Rotate => (self.angle, 0.),
            Tool::Scale => (self.scale, 1.),
        };
        origin + ((value - origin) / step).round() * step
    }
}

// Keep the initial evaluated mesh for the entire drag. Project it only when
// geometry snapping becomes active, including when Ctrl turns it on mid-drag.
pub struct SnapState {
    pub(super) mesh: Arc<Mesh>,
    picker: Option<Picker>,
    start: Pos2,
    source: Option<Vec3>,
    hit: Option<Vec3>,
    mode: Option<SnapMode>,
}

impl SnapState {
    pub fn new(mesh: Arc<Mesh>, start: Pos2) -> Self {
        Self {
            mesh,
            picker: None,
            start,
            source: None,
            hit: None,
            mode: None,
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.picker = None;
        self.source = None;
        self.hit = None;
    }

    pub fn update(
        &mut self,
        view: &View,
        scene: &Scene,
        frame: &Frame,
        mask: Option<&Attribute>,
        mode: Option<SnapMode>,
        pos: Pos2,
    ) {
        self.mode = mode;
        self.hit = None;
        let Some(mode) = mode.filter(|m| *m != SnapMode::Increment) else {
            return;
        };
        if self.picker.as_ref().is_none_or(|p| !p.matches(view)) {
            let mut moving = vec![false; self.mesh.vertices.len()];
            for r in ranges(scene)
                .filter(|r| !frame.pivot_edit && frame.targets.iter().any(|t| t.id == r.part.owner))
            {
                if let Some(mask) = mask {
                    if let Some(part) = mask.parts.get(&r.part.key) {
                        for &v in part.vertices.iter() {
                            moving[r.first + v as usize] = true;
                        }
                    }
                } else {
                    moving[r.first..r.first + r.len(Element::Vertex)].fill(true);
                }
            }
            let picker = Picker::excluding(view, scene, self.mesh.clone(), &moving);
            self.source = picker.source(self.start, frame.pivot_edit);
            self.picker = Some(picker);
        }
        self.hit = self.picker.as_ref().and_then(|p| p.snap(pos, mode));
    }

    pub fn target(&self, pivot: Vec3, basis: Quat) -> Option<Vec3> {
        Some(basis.conjugate() * (self.hit? - pivot))
    }

    pub fn reference(&self, pivot: Vec3, basis: Quat) -> Option<Reference> {
        Some(Reference {
            source: basis.conjugate() * (self.source? - pivot),
            target: self.target(pivot, basis)?,
        })
    }

    pub fn draw(&self, p: &Painter, view: &View, tool: Tool, pivot: Vec3) {
        let Some(mode) = self.mode else { return };
        let tint = if self.hit.is_some() || mode == SnapMode::Increment {
            MINT
        } else {
            PURPLE
        };
        if let Some(hit) = self.hit {
            let point = view.screen(hit);
            if tool != Tool::Move
                && let Some(source) = self.source
            {
                let center = view.screen(pivot);
                p.line_segment([center, view.screen(source)], Stroke::new(1.3, PURPLE));
                p.line_segment([center, point], Stroke::new(1.3, MINT));
            }
            p.circle_stroke(point, 8., Stroke::new(5., BAR));
            p.circle_stroke(point, 8., Stroke::new(2.5, MINT));
            p.circle_filled(point, 2., MINT);
        }
        let at = view.rect.center_bottom() - vec2(0., 87.);
        let text = p.layout_no_wrap(
            format!("Snap   {}", mode.name()),
            FontId::proportional(13.),
            tint,
        );
        p.rect_filled(
            Rect::from_center_size(at, text.size() + vec2(18., 7.)),
            5,
            BAR,
        );
        p.galley(at - text.size() * 0.5, text, tint);
    }
}

// For rotation and scale, measure from the selected vertex nearest the
// starting pointer to the stationary geometry under the current pointer.
pub struct Reference {
    source: Vec3,
    target: Vec3,
}

impl Reference {
    pub fn angle(&self, axis: Vec3) -> Option<f32> {
        let a = self.source.reject_from_normalized(axis);
        let b = self.target.reject_from_normalized(axis);
        if a.length_squared() < 1e-10 || b.length_squared() < 1e-10 {
            return None;
        }
        Some(axis.dot(a.cross(b)).atan2(a.dot(b)).to_degrees())
    }

    pub fn factor(&self, constraint: Constraint) -> Option<f32> {
        let (mut a, mut b) = (self.source, self.target);
        match constraint {
            Constraint::Axis(i) => return (a[i].abs() > 0.00001).then(|| b[i] / a[i]),
            Constraint::Plane(i) => {
                a[i] = 0.;
                b[i] = 0.;
            }
            Constraint::Free => {}
        }
        (a.length_squared() > 1e-10).then(|| b.length() / a.length())
    }

    pub fn plane_angles(&self, excluded: usize) -> Option<[f32; 3]> {
        let a = self.source.try_normalize()?;
        let b = self.target.try_normalize()?;
        let [i, j] = [[1, 2], [0, 2], [0, 1]][excluded];
        // XYZ Euler order applies j first. Solve for the i component that
        // the final rotation about i will leave unchanged.
        let u = a[i];
        let v = AXES[j].cross(a)[i];
        let radius = u.hypot(v);
        let offset = if radius > 0.00001 {
            (b[i] / radius).clamp(-1., 1.).acos()
        } else {
            0.
        };
        [v.atan2(u) + offset, v.atan2(u) - offset]
            .map(|angle| {
                let rotated = Quat::from_axis_angle(AXES[j], angle) * a;
                let mut angles = [0.; 3];
                angles[i] = Reference {
                    source: rotated,
                    target: b,
                }
                .angle(AXES[i])
                .unwrap_or(0.);
                angles[j] = angle.sin().atan2(angle.cos()).to_degrees();
                angles
            })
            .into_iter()
            .min_by(|a, b| {
                let cost = |angles: &[f32; 3]| angles[i].abs() + angles[j].abs();
                cost(a).total_cmp(&cost(b))
            })
    }
}
