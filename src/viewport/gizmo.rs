use super::{
    operation::{Constraint, Frame as TransformFrame, NAMES, Operation, Tool},
    pick::View,
    selection::ViewportTool,
};
use crate::keymap::Action as Shortcut;
use crate::{graph::Orientation, ui::*};
use eframe::egui::*;
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

const COLORS: [Color32; 3] = [
    Color32::from_rgb(255, 93, 110),
    Color32::from_rgb(130, 226, 122),
    Color32::from_rgb(87, 165, 255),
];
const SHADOW: Color32 = Color32::from_black_alpha(155);
const HOT: Color32 = Color32::from_rgb(255, 224, 123);

#[derive(Default, serde::Deserialize)]
pub struct Gizmo {
    // Older projects saved the gizmo independently of the selection tool.
    #[serde(rename = "tool")]
    pub(super) legacy: Option<Tool>,
    // Each camera projects the handles to different screen positions.
    #[serde(skip)]
    handles: std::collections::HashMap<Id, Handles>,
}

struct Handles {
    center: Pos2,
    axes: [Vec2; 3],
    rings: [Vec<Pos2>; 3],
}

fn distance(pos: Pos2, a: Pos2, b: Pos2) -> f32 {
    let v = b - a;
    let t = (v.dot(pos - a) / v.length_sq().max(0.00001)).clamp(0., 1.);
    pos.distance(a + t * v)
}

impl Handles {
    fn new(view: &View, pivot: Vec3, basis: Quat, tool: Tool) -> Self {
        let center = view.screen(pivot);
        let unit = std::array::from_fn::<_, 3, _>(|i| view.axis(pivot, basis, i));
        let axes = unit.map(|v| {
            if v.length() < 0.08 {
                Vec2::ZERO
            } else {
                v.normalized() * (v.length() * 99.).clamp(61., 102.)
            }
        });
        let rings = std::array::from_fn(|i| {
            if tool != Tool::Rotate {
                return Vec::new();
            }
            let (a, b) = (unit[(i + 1) % 3], unit[(i + 2) % 3]);
            (0..=96)
                .map(|step| {
                    let (s, c) = (TAU * step as f32 / 96.).sin_cos();
                    center + 76. * (a * c + b * s)
                })
                .collect()
        });
        Self {
            center,
            axes,
            rings,
        }
    }

    fn plane(&self, i: usize) -> Option<[Pos2; 4]> {
        let a = self.axes[(i + 1) % 3].normalized();
        let b = self.axes[(i + 2) % 3].normalized();
        if a.rot90().dot(b).abs() < 0.28 {
            return None;
        }
        Some(
            [(18., 18.), (33., 18.), (33., 33.), (18., 33.)]
                .map(|(x, y)| self.center + a * x + b * y),
        )
    }

    fn pick(&self, pos: Pos2, tool: Tool) -> Option<Constraint> {
        let radius = pos.distance(self.center);
        if tool == Tool::Rotate {
            if (radius - 92.).abs() < 5. {
                return Some(Constraint::Free);
            }
            let mut nearest = 6.;
            let mut hit = None;
            for (i, ring) in self.rings.iter().enumerate() {
                for segment in ring.windows(2) {
                    let dist = distance(pos, segment[0], segment[1]);
                    if dist < nearest {
                        nearest = dist;
                        hit = Some(Constraint::Axis(i));
                    }
                }
            }
            return hit;
        }
        if radius < 10. {
            return Some(Constraint::Free);
        }
        for i in 0..3 {
            if let Some([a, b, _, d]) = self.plane(i) {
                let (x, y, p) = (b - a, d - a, pos - a);
                let det = x.rot90().dot(y);
                if (0.0..=1.).contains(&(p.rot90().dot(y) / det))
                    && (0.0..=1.).contains(&(x.rot90().dot(p) / det))
                {
                    return Some(Constraint::Plane(i));
                }
            }
        }
        self.axes
            .iter()
            .enumerate()
            .filter(|(_, v)| v.length() > 0.)
            .map(|(i, &v)| (i, distance(pos, self.center, self.center + v)))
            .filter(|(_, d)| *d < 7.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| Constraint::Axis(i))
    }

    fn paint(&self, p: &Painter, tool: Tool, hot: Option<Constraint>) {
        let color = |constraint, base| if hot == Some(constraint) { HOT } else { base };
        let center = self.center;
        if tool == Tool::Rotate {
            p.circle_stroke(center, 92., Stroke::new(4., SHADOW));
            p.circle_stroke(center, 92., Stroke::new(1.7, color(Constraint::Free, TEXT)));
            for (i, ring) in self.rings.iter().enumerate() {
                p.line(ring.clone(), Stroke::new(4.5, SHADOW));
                p.line(
                    ring.clone(),
                    Stroke::new(2.6, color(Constraint::Axis(i), COLORS[i])),
                );
            }
            return;
        }
        for (i, &base) in COLORS.iter().enumerate() {
            if let Some(points) = self.plane(i) {
                let tint = color(Constraint::Plane(i), base);
                p.add(Shape::convex_polygon(
                    points.to_vec(),
                    tint.gamma_multiply(0.52),
                    Stroke::new(1.4, tint),
                ));
            }
        }
        for (i, &axis) in self.axes.iter().enumerate() {
            if axis == Vec2::ZERO {
                continue;
            }
            let tint = color(Constraint::Axis(i), COLORS[i]);
            let dir = axis.normalized();
            let tip = center + axis;
            let line = [center + dir * 9., tip - dir * 6.];
            p.line_segment(line, Stroke::new(5., SHADOW));
            p.line_segment(line, Stroke::new(2.7, tint));
            if tool == Tool::Move {
                let base = tip - dir * 12.;
                let side = dir.rot90() * 5.8;
                p.add(Shape::convex_polygon(
                    vec![tip + dir * 3., base - side, base + side],
                    tint,
                    Stroke::new(1., SHADOW),
                ));
            } else {
                p.rect(
                    Rect::from_center_size(tip, Vec2::splat(12.)),
                    2,
                    tint,
                    Stroke::new(1.3, SHADOW),
                    StrokeKind::Middle,
                );
            }
            let at = tip + dir * 15.;
            p.circle_filled(at, 8., SHADOW);
            p.text(
                at,
                Align2::CENTER_CENTER,
                NAMES[i],
                FontId::proportional(11.),
                tint,
            );
        }
        p.circle(
            center,
            8.,
            SHADOW,
            Stroke::new(2., color(Constraint::Free, TEXT)),
        );
    }
}

impl Gizmo {
    pub fn toolbar(
        &mut self,
        ui: &Ui,
        start: Pos2,
        direction: Vec2,
        selected: &mut ViewportTool,
        pivot_edit: bool,
    ) {
        let height = if pivot_edit { 71. } else { 103. };
        ui.painter().rect_filled(
            Rect::from_two_pos(start, start + direction * (height - 39.)).expand2(vec2(18.5, 19.5)),
            7,
            BAR,
        );
        for (i, (mode, icon, help)) in [
            (
                Tool::Move,
                Icon::Move,
                Shortcut::Move.tooltip(ui.ctx(), "Move gizmo"),
            ),
            (
                Tool::Rotate,
                Icon::Rotate,
                Shortcut::Rotate.tooltip(ui.ctx(), "Rotate gizmo"),
            ),
            (
                Tool::Scale,
                Icon::Scale,
                Shortcut::Scale.tooltip(ui.ctx(), "Scale gizmo"),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if pivot_edit && mode == Tool::Scale {
                continue;
            }
            let active = *selected == ViewportTool::Gizmo(mode);
            if tool(
                ui,
                start + direction * (i as f32 * 32.),
                icon,
                &help,
                active,
            )
            .clicked()
            {
                *selected = if active {
                    ViewportTool::Box
                } else {
                    ViewportTool::Gizmo(mode)
                };
                self.handles.clear();
                ui.ctx().request_repaint();
            }
        }
    }

    pub fn pick(&self, id: Id, pos: Pos2, mode: Tool) -> Option<(Tool, Constraint)> {
        Some((mode, self.handles.get(&id)?.pick(pos, mode)?))
    }

    pub fn show(
        &mut self,
        p: &Painter,
        (id, view): (Id, &View),
        frame: Option<&TransformFrame>,
        orientation: Orientation,
        active: Option<Tool>,
        op: Option<&Operation>,
    ) {
        self.handles.remove(&id);
        if let Some(op) = op {
            let base = Vec3::from(op.transform.pivot);
            let position = base + op.basis() * Vec3::from(op.transform.translation);
            let at = view.screen(position);
            if let Some(influence) = &op.influence {
                influence
                    .settings
                    .draw(p, view, position, op.mask.is_some());
            }
            if op.constraint != Constraint::Free {
                for (i, &color) in COLORS.iter().enumerate() {
                    if op.constraint.allows(i) {
                        let dir =
                            view.axis(base, op.basis(), i).normalized() * view.rect.size().length();
                        p.line_segment(
                            [at - dir, at + dir],
                            Stroke::new(1.4, color.gamma_multiply(0.85)),
                        );
                    }
                }
            }
            p.circle_stroke(at, 4., Stroke::new(1.5, TEXT));
            if op.frame.pivot_edit {
                let axes = op.transform.world_rotation(op.basis()) * op.frame.local;
                draw_pivot(p, view, position, axes);
            }
            op.snap.draw(p, view, op.tool, base);
            if op.tool != Tool::Move
                && let Some(pos) = p.ctx().pointer_hover_pos()
            {
                p.line_segment([at, pos], Stroke::new(1., Color32::from_white_alpha(160)));
            }
            let text = p.layout_no_wrap(
                op.readout(),
                FontId::monospace(14.),
                if op.valid() { TEXT } else { COLORS[0] },
            );
            let rect = Rect::from_center_size(
                view.rect.center_bottom() - vec2(0., 55.),
                text.size() + vec2(26., 15.),
            );
            p.rect(rect, 6, BAR, Stroke::new(1., LINE), StrokeKind::Inside);
            p.galley(rect.center() - text.size() * 0.5, text, TEXT);
        } else if let Some(frame) = frame
            && view.scale_at(frame.pivot) > view.scale * 0.0001
        {
            if frame.pivot_edit {
                draw_pivot(p, view, frame.pivot, frame.local);
            }
            let Some(tool) = active.filter(|&t| !(frame.pivot_edit && t == Tool::Scale)) else {
                return;
            };
            let handles = Handles::new(view, frame.pivot, orientation.basis(frame.local), tool);
            let hot = p
                .ctx()
                .pointer_hover_pos()
                .filter(|&p| view.rect.contains(p))
                .and_then(|pos| handles.pick(pos, tool));
            if hot.is_some() {
                p.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            handles.paint(p, tool, hot);
            self.handles.insert(id, handles);
        }
    }
}

// Keep the pivot axes visible while rotating and when the main gizmo uses
// world axes. The small dots mark the positive directions.
fn draw_pivot(p: &Painter, view: &View, position: Vec3, rotation: Quat) {
    let center = view.screen(position);
    for (i, color) in COLORS.into_iter().enumerate() {
        let end = center + view.axis(position, rotation, i) * 44.;
        p.line_segment([center, end], Stroke::new(5., SHADOW));
        p.line_segment([center, end], Stroke::new(2.5, color));
        p.circle(end, 3.5, color, Stroke::new(1., SHADOW));
    }
    p.circle(center, 4., HOT, Stroke::new(1., SHADOW));
}
