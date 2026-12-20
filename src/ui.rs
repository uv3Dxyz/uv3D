use crate::graph::NodeId;
use eframe::egui::*;

mod expression;
mod parameters;
pub use expression::evaluate as evaluate_number;
pub use parameters::{
    Parameters, choice_shortcuts, clipboard, numeric_shortcuts, reset_requested, toggle_shortcuts,
};

pub fn pressed_once(input: &InputState, key: Key, mods: Modifiers) -> bool {
    input.events.iter().any(|e| {
        matches!(e, Event::Key { key: k, pressed: true, repeat: false, modifiers, .. }
            if *k == key && modifiers.matches_exact(mods))
    })
}

pub enum SelectionCommand {
    Invert,
    Deselect,
}

impl SelectionCommand {
    pub fn shortcut(ctx: &Context) -> Option<Self> {
        ctx.input(|i| {
            if pressed_once(i, Key::I, Modifiers::CTRL)
                || pressed_once(i, Key::I, Modifiers::COMMAND)
            {
                Some(Self::Invert)
            } else if pressed_once(i, Key::A, Modifiers::ALT) {
                Some(Self::Deselect)
            } else {
                None
            }
        })
    }

    pub fn apply_to_nodes(
        self,
        selected: &mut Vec<NodeId>,
        candidates: impl Iterator<Item = NodeId>,
    ) {
        match self {
            Self::Deselect => selected.clear(),
            Self::Invert => {
                *selected = candidates.filter(|id| !selected.contains(id)).collect();
                // Joined parts are emitted together under one visible node.
                selected.dedup();
            }
        }
    }
}

pub const BAR: Color32 = Color32::from_rgb(27, 28, 34);
pub const PANEL: Color32 = Color32::from_rgb(33, 35, 42);
pub const HEADER: Color32 = Color32::from_rgb(39, 41, 49);
pub const CANVAS: Color32 = Color32::from_rgb(22, 23, 29);
pub const BORDER: Color32 = Color32::from_rgb(15, 16, 20);
pub const LINE: Color32 = Color32::from_rgb(59, 62, 73);
pub const FIELD: Color32 = Color32::from_rgb(47, 49, 59);
pub const HOVER: Color32 = Color32::from_rgb(59, 62, 77);
pub const TEXT: Color32 = Color32::from_rgb(234, 235, 243);
pub const LABEL: Color32 = Color32::from_rgb(193, 196, 209);
pub const MUTED: Color32 = Color32::from_rgb(149, 154, 174);
pub const PURPLE: Color32 = Color32::from_rgb(176, 150, 255);
pub const ACTIVE: Color32 = Color32::from_rgb(65, 55, 96);
pub const MINT: Color32 = Color32::from_rgb(106, 221, 185);
pub const BLUE: Color32 = Color32::from_rgb(115, 184, 255);
pub const PINK: Color32 = Color32::from_rgb(242, 151, 196);
pub const HEADER_H: f32 = 40.0;

pub fn window_icon() -> IconData {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let dx = (x as f32 - 15.5).abs();
            let height = y as f32 + 0.67 * dx;
            let color = if dx <= 14. && height < 29. && (height > 20. || (dx > 7. && height > 12.))
            {
                if x < 16 {
                    PURPLE
                } else {
                    Color32::from_rgb(130, 100, 238)
                }
            } else {
                Color32::TRANSPARENT
            };
            rgba.extend(color.to_array());
        }
    }
    IconData {
        width: 32,
        height: 32,
        rgba,
    }
}

pub fn style(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(6., 6.);
        s.spacing.button_padding = vec2(8., 4.);
        s.spacing.interact_size.y = 25.;
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = HEADER;
        v.window_stroke = Stroke::new(1., LINE);
        v.extreme_bg_color = CANVAS;
        v.selection.bg_fill = ACTIVE;
        v.selection.stroke = Stroke::new(1., PURPLE);
        v.widgets.noninteractive.fg_stroke.color = LABEL;
        v.widgets.noninteractive.bg_stroke.color = LINE;
        for (widget, color) in [
            (&mut v.widgets.inactive, FIELD),
            (&mut v.widgets.hovered, HOVER),
            (&mut v.widgets.active, ACTIVE),
            (&mut v.widgets.open, HOVER),
        ] {
            widget.weak_bg_fill = color;
            widget.bg_fill = color;
            widget.bg_stroke = Stroke::NONE;
            widget.fg_stroke.color = TEXT;
            widget.corner_radius = 4.into();
            widget.expansion = 0.;
        }
    });
}

pub fn label(p: &Painter, at: Pos2, text: impl ToString, size: f32, color: Color32) -> Rect {
    p.text(
        at,
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(size),
        color,
    )
}

// Keep numbered names readable without widening the node or covering its eye.
pub fn node_label(p: &Painter, at: Pos2, name: &str, size: f32, width: f32) {
    let mut font = FontId::proportional(size);
    let mut text = p.layout_no_wrap(name.to_owned(), font.clone(), TEXT);
    if text.size().x > width {
        font.size *= (width / text.size().x).max(0.8);
        let mut job = epaint::text::LayoutJob::simple_singleline(name.to_owned(), font, TEXT);
        job.wrap = epaint::text::TextWrapping::truncate_at_width(width);
        text = p.layout_job(job);
    }
    p.galley(at - vec2(0., text.size().y * 0.5), text, TEXT);
}

pub fn right(p: &Painter, at: Pos2, text: impl ToString, size: f32, color: Color32) -> Rect {
    p.text(
        at,
        Align2::RIGHT_CENTER,
        text,
        FontId::proportional(size),
        color,
    )
}

pub fn divider(p: &Painter, x: f32, y: f32) {
    p.vline(x, y - 9.0..=y + 9.0, Stroke::new(1., LINE));
}

pub fn hit(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
    ui.interact(rect, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

pub fn highlight(p: &Painter, response: &Response, active: bool) -> Color32 {
    if active || response.hovered() {
        p.rect_filled(response.rect, 5, if active { ACTIVE } else { HOVER });
    }
    if active {
        PURPLE
    } else if response.hovered() {
        TEXT
    } else {
        LABEL
    }
}

pub fn tool(ui: &Ui, at: Pos2, icon: Icon, help: &str, active: bool) -> Response {
    let resp = hit(ui, Rect::from_center_size(at, vec2(30., 28.)), help);
    let color = highlight(ui.painter(), &resp, active);
    icon.draw(ui.painter(), at, 17., color);
    resp.on_hover_text(help)
}

pub fn header(ui: &Ui, rect: Rect, icon: Icon, title: &str) -> Rect {
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
    let p = ui.painter();
    p.rect_filled(head, 0, HEADER);
    p.hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1., BORDER));
    icon.draw(p, head.left_center() + vec2(22., 0.), 18., LABEL);
    label(p, head.left_center() + vec2(40., 0.), title, 15., TEXT);
    head
}

#[derive(Clone, Copy)]
pub enum Icon {
    Tweak,
    SelectBox,
    SelectCircle,
    SelectLasso,
    Cube,
    Graph,
    Sliders,
    Convert,
    Math,
    Invert,
    Curve,
    Knot,
    Move,
    Rotate,
    Scale,
    Material,
    Join,
    Eye,
    Hidden,
    Magnet,
    Overlays,
    Grid,
    Xray,
    Save,
    Load,
    Solid,
    Fit,
    Undo,
    Redo,
    Reset,
    Down,
    Right,
    Plus,
    Layout,
    Mouse,
}

impl Icon {
    pub fn draw(self, p: &Painter, at: Pos2, size: f32, color: Color32) {
        let scale = size / 20.;
        let pos = |x: f32, y: f32| at + vec2(x, y) * scale;
        let stroke = Stroke::new(1.55 * scale, color);
        let path = |points: &[(f32, f32)]| {
            p.line(points.iter().map(|&(x, y)| pos(x, y)).collect(), stroke);
        };
        let circle = |x, y, r: f32| {
            p.circle_stroke(pos(x, y), r * scale, stroke);
        };
        let rect = |x, y, w, h, radius: u8| {
            p.rect_stroke(
                Rect::from_center_size(pos(x, y), vec2(w, h) * scale),
                radius,
                stroke,
                StrokeKind::Middle,
            );
        };
        match self {
            Self::Tweak => {
                path(&[
                    (-6., -9.),
                    (7., 1.),
                    (1., 2.),
                    (4., 8.),
                    (1., 9.),
                    (-2., 3.),
                    (-6., 7.),
                    (-6., -9.),
                ]);
            }
            Self::SelectBox => {
                for x in [-1., 1.] {
                    for y in [-1., 1.] {
                        path(&[(4. * x, 8. * y), (9. * x, 8. * y), (9. * x, 3. * y)]);
                    }
                    path(&[(-x, 8. * x), (x, 8. * x)]);
                }
                p.circle_filled(at, 1.7 * scale, color);
            }
            Self::SelectCircle => {
                circle(0., 0., 8.5);
                p.circle_filled(at, 2. * scale, color);
            }
            Self::SelectLasso => {
                let points = (0..=32)
                    .map(|i| {
                        let (s, c) = (std::f32::consts::TAU * i as f32 / 32.).sin_cos();
                        pos(9. * c, 6. * s - 2. - 1.8 * c)
                    })
                    .collect();
                p.line(points, stroke);
                circle(-3., 4.5, 2.);
                path(&[(-4., 6.), (-3., 8.), (2., 9.), (6., 7.)]);
            }
            Self::Overlays => {
                p.circle_filled(pos(-3., 2.), 6. * scale, color);
                p.circle_stroke(pos(3., -2.), 6. * scale, Stroke::new(4. * scale, PANEL));
                circle(3., -2., 6.);
            }
            Self::Cube => {
                path(&[
                    (0., -9.),
                    (8., -4.5),
                    (8., 4.5),
                    (0., 9.),
                    (-8., 4.5),
                    (-8., -4.5),
                    (0., -9.),
                ]);
                path(&[(-8., -4.5), (0., 0.), (8., -4.5)]);
                path(&[(0., 0.), (0., 9.)]);
            }
            Self::Graph => {
                rect(-6., -5., 6., 5., 1);
                rect(6., 5., 6., 5., 1);
                path(&[(-3., -5.), (0., -5.), (0., 5.), (3., 5.)]);
                path(&[(0., 0.), (6., 0.), (6., -3.)]);
                circle(6., -5., 2.);
            }
            Self::Convert => {
                for s in [-1., 1.] {
                    path(&[(-8. * s, -4. * s), (8. * s, -4. * s)]);
                    path(&[(4. * s, -8. * s), (8. * s, -4. * s), (4. * s, 0.)]);
                }
            }
            Self::Invert => {
                circle(0., 0., 8.);
                let arc = (0..=20)
                    .map(|i| {
                        let a = std::f32::consts::PI * (i as f32 / 20. - 0.5);
                        pos(8. * a.cos(), 8. * a.sin())
                    })
                    .collect();
                p.add(Shape::convex_polygon(arc, color, Stroke::NONE));
            }
            Self::Curve => {
                path(&[(-8., -9.), (-8., 8.), (9., 8.)]);
                path(&[
                    (-7., 6.),
                    (-3., 5.),
                    (-1., 3.),
                    (2., -4.),
                    (4., -6.),
                    (8., -7.),
                ]);
                p.circle_filled(pos(0.5, -0.5), 2.25 * scale, color);
            }
            Self::Math => {
                path(&[(-9., -5.), (-1., -5.)]);
                path(&[(-5., -9.), (-5., -1.)]);
                path(&[(1., -5.), (9., -5.)]);
                path(&[(-8., 2.), (-2., 8.)]);
                path(&[(-8., 8.), (-2., 2.)]);
                path(&[(1., 5.), (9., 5.)]);
                for y in [2., 8.] {
                    p.circle_filled(pos(5., y), scale, color);
                }
            }
            Self::Sliders => {
                for (y, x) in [(-6., -3.), (0., 4.), (6., -1.)] {
                    path(&[(-9., y), (x - 2., y)]);
                    circle(x, y, 2.);
                    path(&[(x + 2., y), (9., y)]);
                }
            }
            Self::Knot => {
                let points = (0..=80)
                    .map(|i| {
                        let t = i as f32 * std::f32::consts::TAU / 80.;
                        pos(
                            3.1 * (t.sin() + 2. * (2. * t).sin()),
                            3.1 * (t.cos() - 2. * (2. * t).cos()) - 1.,
                        )
                    })
                    .collect();
                p.line(points, Stroke::new(2. * scale, color));
            }
            Self::Rotate => {
                let points = (0..=32)
                    .map(|i| {
                        let t = 0.5 + i as f32 * 0.16;
                        pos(t.cos() * 7.8, t.sin() * 7.8)
                    })
                    .collect();
                p.line(points, stroke);
                path(&[(1., -5.), (6.6, -4.2), (6., -9.)]);
                p.circle_filled(at, 1.8 * scale, color);
            }
            Self::Scale => {
                rect(-5.5, 5.5, 6., 6., 1);
                rect(5., -5., 8., 8., 1);
                path(&[(-2.5, 2.5), (1., -1.)]);
            }
            Self::Move => {
                for a in [-1., 1.] {
                    path(&[(-3., 6. * a), (0., 9. * a), (3., 6. * a)]);
                    path(&[(6. * a, -3.), (9. * a, 0.), (6. * a, 3.)]);
                }
                Self::Plus.draw(p, at, size * 1.17, color);
            }
            Self::Solid | Self::Material => {
                circle(0., 0., 8.);
                p.add(Shape::convex_polygon(
                    (0..=24)
                        .map(|i| {
                            let a = (i as f32 / 24. - 0.25) * std::f32::consts::PI;
                            pos(8. * a.cos(), 8. * a.sin())
                        })
                        .collect(),
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Join => {
                for s in [-1., 1.] {
                    circle(s * 6., -7., 2.);
                    path(&[(s * 6., -5.), (s * 6., -2.), (0., 2.), (0., 5.)]);
                }
                circle(0., 7., 2.);
            }
            Self::Eye | Self::Hidden => {
                path(&[
                    (-9., 0.),
                    (-6., -3.5),
                    (-3., -5.3),
                    (0., -6.),
                    (3., -5.3),
                    (6., -3.5),
                    (9., 0.),
                    (6., 3.5),
                    (3., 5.3),
                    (0., 6.),
                    (-3., 5.3),
                    (-6., 3.5),
                    (-9., 0.),
                ]);
                if matches!(self, Self::Eye) {
                    circle(0., 0., 2.7);
                } else {
                    path(&[(-8., -8.), (8., 8.)]);
                }
            }
            Self::Magnet => {
                path(&[
                    (-8., -8.),
                    (-8., 1.),
                    (-7.3, 4.),
                    (-5.4, 6.6),
                    (-3., 8.),
                    (0., 8.5),
                    (3., 8.),
                    (5.4, 6.6),
                    (7.3, 4.),
                    (8., 1.),
                    (8., -8.),
                    (3., -8.),
                    (3., 1.),
                    (2., 3.),
                    (0., 3.7),
                    (-2., 3.),
                    (-3., 1.),
                    (-3., -8.),
                    (-8., -8.),
                ]);
                for s in [-1., 1.] {
                    path(&[(s * 3., -3.), (s * 8., -3.)]);
                }
            }
            Self::Grid => {
                for a in [-1., 1.] {
                    path(&[(-9., 3. * a), (9., 3. * a)]);
                    path(&[(3. * a, -9.), (3. * a, 9.)]);
                }
            }
            Self::Xray => {
                rect(-2.5, 2.5, 12., 12., 2);
                rect(2.5, -2.5, 12., 12., 2);
            }
            Self::Save | Self::Load => {
                path(&[(-8., 3.), (-8., 8.), (8., 8.), (8., 3.)]);
                let sign = if matches!(self, Self::Save) { 1. } else { -1. };
                let tip = -2. + sign * 6.;
                path(&[(0., -2. - sign * 6.), (0., tip)]);
                path(&[(-4., tip - sign * 4.), (0., tip), (4., tip - sign * 4.)]);
            }
            Self::Fit => {
                for a in [-1., 1.] {
                    for b in [-1., 1.] {
                        path(&[(3. * a, 8. * b), (8. * a, 8. * b), (8. * a, 3. * b)]);
                    }
                }
            }
            Self::Undo | Self::Redo => {
                let s = if matches!(self, Self::Undo) { 1. } else { -1. };
                path(&[(-3. * s, -8.), (-8. * s, -3.), (-3. * s, 2.)]);
                path(&[
                    (-8. * s, -3.),
                    (3. * s, -3.),
                    (6. * s, -2.),
                    (8. * s, 1.),
                    (8. * s, 7.),
                ]);
            }
            Self::Reset => {
                p.line(
                    (0..=32)
                        .map(|i| {
                            let a = i as f32 * 0.17 - 2.82;
                            pos(7.5 * a.cos(), 7.5 * a.sin())
                        })
                        .collect(),
                    stroke,
                );
                path(&[(-8., -8.), (-8., -2.), (-2., -2.)]);
            }
            Self::Down => path(&[(-5., -2.), (0., 3.), (5., -2.)]),
            Self::Right => path(&[(-2., -5.), (3., 0.), (-2., 5.)]),
            Self::Plus => {
                path(&[(-7.5, 0.), (7.5, 0.)]);
                path(&[(0., -7.5), (0., 7.5)]);
            }
            Self::Layout => {
                rect(0., 0., 18., 15., 2);
                path(&[(3., -7.5), (3., 7.5)]);
                path(&[(3., 0.), (9., 0.)]);
            }
            Self::Mouse => {
                rect(0., 0., 12., 18., 6);
                path(&[(0., -5.), (0., -1.)]);
            }
        }
    }
}
