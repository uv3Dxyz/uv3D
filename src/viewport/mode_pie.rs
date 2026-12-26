use super::*;
use crate::keymap::Action as Shortcut;
use std::f32::consts::PI;

impl Mode {
    // Transforms preserve the geometry type, including a Sculpt input's tools.
    pub(super) fn source(graph: &Graph, id: NodeId) -> Option<&crate::graph::Node> {
        let mut node = graph.get(id)?;
        while let Kind::Transform(_) | Kind::Reroute = node.kind {
            node = graph.get(node.primary_input()?)?;
        }
        Some(node)
    }

    // The dropdown and the pie must agree about attribute connectivity.
    pub(crate) fn available(graph: &Graph, id: NodeId) -> &'static [Self] {
        let Some(node) = Self::source(graph, id) else {
            return &[Self::Object];
        };
        if node.bone() || node.camera() {
            &[Self::Object]
        } else if matches!(node.kind, Kind::Sculpt(_)) {
            &[Self::Object, Self::Edit, Self::Sculpt]
        } else if node.displayable() {
            &[Self::Object, Self::Edit]
        } else if node.kind.attribute_data().is_some() {
            if node.inputs[0].is_some() {
                &[Self::Object, Self::Edit, Self::Paint]
            } else {
                &[Self::Object]
            }
        } else {
            &[]
        }
    }

    fn direction(self, count: usize) -> f32 {
        match (self, count) {
            (_, 1) | (Self::Paint | Self::Sculpt, _) => -PI / 2.,
            (Self::Object, 2) => PI,
            (Self::Edit, 2) => 0.,
            (Self::Object, _) => 5. * PI / 6.,
            (Self::Edit, _) => PI / 6.,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Object => Icon::Cube,
            Self::Edit => Icon::Grid,
            Self::Paint | Self::Sculpt => Icon::Brush,
        }
    }
}

pub(super) fn shortcut(ui: &Ui, id: NodeId) -> Option<ModePie> {
    let start = ui.ctx().pointer_interact_pos()?;
    let key = Shortcut::ModePie.take_key(ui.ctx());
    if key.is_some() || Shortcut::ModePie.take_invocation(ui.ctx()) {
        ui.memory_mut(|m| {
            m.move_focus(FocusDirection::None);
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        Some(ModePie { id, start, key })
    } else {
        None
    }
}

pub(super) struct ModePie {
    id: NodeId,
    start: Pos2,
    key: Option<Key>,
}

impl ModePie {
    pub fn show(mut self, ui: &Ui, body: Rect, graph: &Graph, objects: &mut Objects) {
        let ctx = ui.ctx();
        let modes = Mode::available(graph, self.id);
        if modes.is_empty() || modal_cancelled(ctx) {
            ctx.request_repaint();
            return;
        }
        let count = modes.len();
        let radius = (body.size().min_elem() * 0.5 - 10.).clamp(1., 138.);
        let center = body.shrink(radius + 4.).clamp(self.start);
        let point = ctx.pointer_interact_pos().unwrap_or(self.start);
        let inner = radius * 0.215;
        let gesture = point - self.start;
        let released = self
            .key
            .is_some_and(|key| ctx.input(|i| i.key_released(key)));
        let flick = released && gesture.length() > inner * 0.8;
        if released {
            self.key = None;
        }
        // A tap leaves the menu open for a click. A directional gesture
        // selects on release, even if the pointer has passed the outer rim.
        let delta = if self.key.is_some() || flick {
            gesture
        } else {
            point - center
        };
        let hot = if delta.length() > inner * 0.8
            && (self.key.is_some() || flick || delta.length() <= radius + 6.)
        {
            modes.iter().copied().max_by(|a, b| {
                let score = |m: Mode| delta.dot(Vec2::angled(m.direction(count)));
                score(*a).total_cmp(&score(*b))
            })
        } else {
            None
        };
        let click = ctx.input(|i| i.pointer.primary_clicked());
        if click || flick {
            if let Some(choice) = hot {
                objects.set_mode(graph, self.id, choice);
            }
            ctx.request_repaint();
            return;
        }
        let p = ui.painter().with_clip_rect(body);
        p.rect_filled(body, 0, Color32::from_black_alpha(42));
        for (r, alpha) in [(9., 24), (6., 32), (3., 64)] {
            p.circle_filled(
                center + vec2(0., 3.),
                radius + r,
                Color32::from_black_alpha(alpha),
            );
        }
        p.circle(center, radius, BORDER, Stroke::new(1., LINE));
        let current = objects.mode(self.id);
        let scale = (radius / 138.).min(1.);
        for &mode in modes {
            let angle = mode.direction(count);
            let dir = Vec2::angled(angle);
            let active = current == mode;
            let hover = hot == Some(mode);
            let fill = if hover {
                ACTIVE
            } else if active {
                FIELD
            } else {
                PANEL
            };
            let accent = if hover {
                PURPLE
            } else if active {
                MINT
            } else {
                LABEL
            };
            sector(
                &p,
                center,
                angle,
                PI / count as f32,
                inner,
                radius - 1.,
                fill,
            );
            if hover || active {
                sector(
                    &p,
                    center,
                    angle,
                    PI / count as f32,
                    radius - 5.,
                    radius - 1.,
                    accent,
                );
            }
            let at = center + dir * radius * 0.605;
            mode.icon()
                .draw(&p, at - vec2(0., 11. * scale), 21. * scale, accent);
            p.text(
                at + vec2(0., 14. * scale),
                Align2::CENTER_CENTER,
                mode.name(),
                FontId::proportional(14. * scale),
                TEXT,
            );
        }
        p.circle(center, inner - 1., CANVAS, Stroke::new(1., LINE));
        if let Some(mode) = hot {
            let d = Vec2::angled(mode.direction(count));
            p.line_segment([center, center + d * (inner - 6.)], Stroke::new(2., PURPLE));
            p.circle_filled(center + d * (inner - 6.), 3., PURPLE);
        }
        p.circle_filled(center, 3.5, if hot.is_some() { PURPLE } else { MUTED });
        objects.pie = Some(self);
    }
}

// A strip of triangles leaves a true circular dead zone in the center.
fn sector(
    p: &Painter,
    center: Pos2,
    angle: f32,
    half: f32,
    inner: f32,
    outer: f32,
    color: Color32,
) {
    let mut mesh = epaint::Mesh::default();
    let steps = (half * 32.).ceil() as u32;
    let span = half - 0.007;
    for i in 0..=steps {
        let dir = Vec2::angled(angle - span + 2. * span * i as f32 / steps as f32);
        mesh.colored_vertex(center + dir * inner, color);
        mesh.colored_vertex(center + dir * outer, color);
        if i > 0 {
            let k = 2 * i;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k, k - 1, k + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}
