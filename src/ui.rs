use crate::graph::NodeId;
use crate::keymap::Action as Shortcut;
use eframe::egui::*;

mod brand;
mod expression;
mod logo;
pub use logo::{draw_logo, window_icon};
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
        if Shortcut::Invert.take(ctx) {
            Some(Self::Invert)
        } else if Shortcut::Deselect.take(ctx) {
            Some(Self::Deselect)
        } else {
            None
        }
    }

    pub fn apply_to_nodes(
        self,
        selected: &mut Vec<NodeId>,
        candidates: impl Iterator<Item = NodeId>,
    ) {
        match self {
            Self::Deselect => selected.clear(),
            Self::Invert => {
                // Multiple parts may share an owner. Keep encounter order
                // while excluding both previous selections and duplicates.
                let mut seen: ahash::AHashSet<_> = selected.drain(..).collect();
                selected.extend(candidates.filter(|&id| seen.insert(id)));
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
pub const PURPLE: Color32 = {
    let [r, g, b] = brand::ACCENT;
    Color32::from_rgb(r, g, b)
};
pub const ACTIVE: Color32 = Color32::from_rgb(65, 55, 96);
pub const MINT: Color32 = Color32::from_rgb(106, 221, 185);
pub const BLUE: Color32 = Color32::from_rgb(115, 184, 255);
pub const PINK: Color32 = Color32::from_rgb(242, 151, 196);
pub const GOLD: Color32 = Color32::from_rgb(242, 184, 97);
pub const HEADER_H: f32 = 40.0;

pub fn axis_buttons(
    ui: &Ui,
    field: Rect,
    id: &str,
    axes: &mut [bool; 3],
    defaults: [bool; 3],
    tooltip: impl Fn(&str) -> String,
) {
    let width = (field.width() - 6.) / 3.;
    for (i, name) in ["X", "Y", "Z"].into_iter().enumerate() {
        let rect = Rect::from_min_size(
            field.min + vec2(i as f32 * (width + 3.), 0.),
            vec2(width, field.height()),
        );
        let response = hit(ui, rect, (id, name)).on_hover_text(tooltip(name));
        toggle_shortcuts(ui, rect, &mut axes[i], defaults[i]);
        if response.clicked() {
            axes[i] ^= true;
            ui.ctx().request_repaint();
        }
        let col = [PINK, MINT, BLUE][i];
        let active = axes[i];
        let bg = if active {
            col
        } else if response.hovered() {
            HOVER
        } else {
            FIELD
        };
        ui.painter().rect_filled(rect, 4, bg);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(14.),
            if active { BAR } else { col },
        );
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

// Keep the primary widgets addressable from the app's global shortcuts.
pub fn panel_id(slot: u32, key: impl std::hash::Hash + std::fmt::Debug) -> Id {
    let id = Id::unique(key);
    if slot == 0 { id } else { id.with(slot) }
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

pub fn header_height(icon: Icon) -> f32 {
    if matches!(icon, Icon::Sliders) {
        32.
    } else {
        HEADER_H
    }
}

pub fn header(ui: &Ui, rect: Rect, icon: Icon, title: &str) -> Rect {
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), header_height(icon)));
    let p = ui.painter();
    p.rect_filled(head, 0, HEADER);
    p.hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1., BORDER));
    // The panel picker occupies the first 40 points of every header.
    label(p, head.left_center() + vec2(44., 0.), title, 15., TEXT);
    head
}

#[derive(Clone, Copy)]
pub enum Icon {
    Camera,
    Pivot,
    Timeline,
    Curves,
    Tweak,
    Brush,
    SelectBox,
    SelectCircle,
    SelectLasso,
    ExposeKnots,
    Cube,
    Graph,
    Sliders,
    Convert,
    Math,
    Invert,
    Curve,
    Spline,
    CurveCircle,
    CurveLine,
    Bone,
    Knot,
    Move,
    Rotate,
    Scale,
    Material,
    Join,
    Subdivision,
    LoopCut,
    Extrude,
    Inset,
    Bevel,
    Delete,
    Dissolve,
    Fill,
    GridFill,
    Triangulate,
    TrisToQuads,
    PokeFaces,
    Solidify,
    Subset,
    ApplySubset,
    SurfaceDeform,
    MeshDeform,
    BlendShape,
    Shrinkwrap,
    SmoothMesh,
    FixSymmetry,
    LaplacianSmooth,
    CorrectiveSmooth,
    Bridge,
    Merge,
    Eye,
    Hidden,
    Magnet,
    Proportional,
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
            Self::Camera => {
                rect(-2., 0., 14., 12., 2);
                path(&[(5., -2.), (10., -6.), (10., 6.), (5., 2.)]);
            }
            Self::Pivot => {
                circle(0., 0., 6.);
                circle(0., 0., 1.5);
                for (x, y) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                    path(&[(x * 5., y * 5.), (x * 10., y * 10.)]);
                }
            }
            Self::Curves => {
                path(&[
                    (-9., 6.),
                    (-6., 5.),
                    (-4., 3.),
                    (-2., -2.),
                    (0., -5.),
                    (2., -6.),
                    (4., -5.),
                    (7., 0.),
                    (9., 1.),
                ]);
                for (x, y) in [(-8., 6.), (2., -6.), (8., 1.)] {
                    p.circle_filled(pos(x, y), 2.1 * scale, color);
                }
            }
            Self::Timeline => {
                circle(0., 0., 8.);
                path(&[(0., -5.), (0., 0.), (4., 2.)]);
            }
            Self::Proportional => {
                circle(0., 0., 9.);
                circle(0., 0., 5.5);
                p.circle_filled(at, 2.4 * scale, color);
            }
            Self::Brush => {
                path(&[(-5., 1.), (6., -9.), (9., -6.), (-1., 5.), (-5., 1.)]);
                path(&[
                    (-5., 1.),
                    (-7., 2.),
                    (-8., 6.),
                    (-10., 8.),
                    (-5., 8.),
                    (-2., 7.),
                    (-1., 5.),
                ]);
                path(&[(-2., -1.), (1., 2.)]);
            }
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
            Self::ExposeKnots => {
                path(&[(-9., 7.), (-2., -4.)]);
                path(&[(2., -4.), (9., 7.)]);
                path(&[(0., -10.), (4., -6.), (0., -2.), (-4., -6.), (0., -10.)]);
                circle(-9., 7., 1.8);
                circle(9., 7., 1.8);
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
            Self::Bone => {
                circle(-7., 7., 2.);
                circle(7., -7., 1.8);
                path(&[
                    (-7., 5.),
                    (-7., 1.),
                    (5., -7.),
                    (7., -5.),
                    (-1., 7.),
                    (-5., 7.),
                ]);
                path(&[(-7., 1.), (-1., 7.)]);
            }
            Self::CurveCircle => {
                circle(0., 0., 8.);
                for (x, y) in [(-8., 0.), (0., -8.), (8., 0.), (0., 8.)] {
                    p.circle_filled(pos(x, y), 2. * scale, color);
                }
            }
            Self::CurveLine => {
                let ends = [(-7., 7.), (7., -7.)];
                path(&ends);
                for (x, y) in ends {
                    p.circle_filled(pos(x, y), 2.5 * scale, color);
                }
            }
            Self::Spline => {
                path(&[
                    (-9., 5.),
                    (-7., 0.),
                    (-5., -3.),
                    (-3., -4.),
                    (-1., -3.),
                    (2., 2.),
                    (4., 3.),
                    (6., 2.),
                    (9., -5.),
                ]);
                for (x, y) in [(-9., 5.), (-3., -4.), (4., 3.), (9., -5.)] {
                    p.circle_filled(pos(x, y), 2.2 * scale, color);
                }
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
            Self::Subdivision => {
                rect(0., 0., 16., 16., 5);
                path(&[(-8., 0.), (8., 0.)]);
                path(&[(0., -8.), (0., 8.)]);
                p.circle_filled(at, 2. * scale, color);
            }
            Self::Extrude => {
                path(&[
                    (-8., -5.),
                    (0., -9.),
                    (8., -5.),
                    (0., -1.),
                    (-8., -5.),
                    (-8., 5.),
                    (0., 9.),
                    (8., 5.),
                    (8., -5.),
                ]);
                path(&[(0., -1.), (0., 9.)]);
                path(&[(-8., 1.), (0., 5.), (8., 1.)]);
            }
            Self::Inset => {
                rect(0., 0., 16., 16., 1);
                rect(0., 0., 8., 8., 1);
                for x in [-1., 1.] {
                    for y in [-1., 1.] {
                        path(&[(4. * x, 4. * y), (8. * x, 8. * y)]);
                    }
                }
            }
            Self::Bevel => {
                path(&[
                    (-8., 8.),
                    (-8., -8.),
                    (2., -8.),
                    (8., -2.),
                    (8., 8.),
                    (-8., 8.),
                ]);
                path(&[(-3., -8.), (8., 3.)]);
            }
            Self::Delete => {
                path(&[(-6., -4.), (-5., 8.), (5., 8.), (6., -4.)]);
                path(&[(-8., -6.), (8., -6.)]);
                path(&[(-3., -6.), (-2., -9.), (2., -9.), (3., -6.)]);
                for x in [-2., 2.] {
                    path(&[(x, -2.), (x, 5.)]);
                }
            }
            Self::Dissolve => {
                rect(0., 0., 17., 14., 1);
                for y in [-5., 0., 5.] {
                    path(&[(0., y - 1.), (0., y + 1.)]);
                }
            }
            Self::Bridge => {
                for y in [-6., 6.] {
                    path(&[(-8., y), (0., y + 2.), (8., y)]);
                    for (x, dy) in [(-8., 0.), (0., 2.), (8., 0.)] {
                        p.circle_filled(pos(x, y + dy), 1.65 * scale, color);
                    }
                }
                for (x, dy) in [(-8., 0.), (0., 2.), (8., 0.)] {
                    path(&[(x, -6. + dy), (x, 6. + dy)]);
                }
            }
            Self::FixSymmetry => {
                path(&[(0., -9.), (0., 9.)]);
                for sign in [-1., 1.] {
                    path(&[
                        (3. * sign, -6.),
                        (9. * sign, -2.),
                        (7. * sign, 5.),
                        (3. * sign, 7.),
                        (3. * sign, -6.),
                    ]);
                }
            }
            Self::CorrectiveSmooth => {
                path(&[(-9., 7.), (-5., 1.), (0., -1.), (5., 1.), (9., 7.)]);
                path(&[(-9., -2.), (-5., -4.), (0., -9.), (5., -4.), (9., -2.)]);
                path(&[(0., 8.), (0., 2.)]);
                path(&[(-3., 5.), (0., 2.), (3., 5.)]);
            }
            Self::LaplacianSmooth => {
                let ring = [
                    (-9., 0.),
                    (-4.5, -8.),
                    (4.5, -8.),
                    (9., 0.),
                    (4.5, 8.),
                    (-4.5, 8.),
                    (-9., 0.),
                ];
                path(&ring);
                for &(x, y) in &ring[..6] {
                    path(&[(x, y), (0., 0.)]);
                }
                p.circle_filled(pos(0., 0.), 2.5 * scale, color);
            }
            Self::SmoothMesh => {
                path(&[(-9., 0.), (-6., -7.), (0., -2.), (6., -7.), (9., 0.)]);
                path(&[
                    (-9., 7.),
                    (-6., 4.),
                    (-3., 2.5),
                    (0., 2.),
                    (3., 2.5),
                    (6., 4.),
                    (9., 7.),
                ]);
                for (x, y) in [(-9., 7.), (0., 2.), (9., 7.)] {
                    p.circle_filled(pos(x, y), 1.5 * scale, color);
                }
            }
            Self::Shrinkwrap => {
                path(&[(-9., 7.), (-5., 3.), (0., 2.), (5., 3.), (9., 7.)]);
                path(&[(-9., -7.), (9., -7.)]);
                for x in [-6., 0., 6.] {
                    let y = if x == 0. { -1. } else { 1. };
                    path(&[(x, -7.), (x, y)]);
                    path(&[(x - 2., y - 2.), (x, y), (x + 2., y - 2.)]);
                }
            }
            Self::BlendShape => {
                path(&[(-9., -5.), (1., -5.), (1., 5.), (-9., 5.), (-9., -5.)]);
                path(&[(-2., 6.), (4., -7.), (10., 6.), (-2., 6.)]);
                for (x, y) in [(-9., -5.), (4., -7.), (10., 6.)] {
                    p.circle_filled(pos(x, y), 1.4 * scale, color);
                }
            }
            Self::MeshDeform => {
                let corners = [
                    (0., -9.),
                    (8., -5.),
                    (8., 5.),
                    (0., 9.),
                    (-8., 5.),
                    (-8., -5.),
                ];
                path(&[
                    corners[0], corners[1], corners[2], corners[3], corners[4], corners[5],
                    corners[0],
                ]);
                path(&[corners[5], (0., -1.), corners[1]]);
                path(&[(0., -1.), corners[3]]);
                for (x, y) in corners {
                    p.circle_filled(pos(x, y), 1.45 * scale, color);
                }
            }
            Self::SurfaceDeform => {
                for y in [-5., 0., 5.] {
                    path(&[(-9., y + 2.), (-3., y + 2.), (3., y - 2.), (9., y - 2.)]);
                }
                for (x, y) in [(-9., 2.), (-3., 2.), (3., -2.), (9., -2.)] {
                    path(&[(x, y - 5.), (x, y + 5.)]);
                }
            }
            Self::Subset | Self::ApplySubset => {
                path(&[
                    (-8., -8.),
                    (0., -8.),
                    (0., 0.),
                    (8., 0.),
                    (8., 8.),
                    (-8., 8.),
                    (-8., -8.),
                ]);
                path(&[(-8., 0.), (0., 0.), (0., 8.)]);
                let offset = if matches!(self, Self::Subset) { 2. } else { 0. };
                p.rect_filled(
                    Rect::from_center_size(pos(4. + offset, -4. - offset), vec2(7., 7.) * scale),
                    1,
                    color,
                );
            }
            Self::Solidify => {
                path(&[
                    (-9., -3.),
                    (0., -8.),
                    (9., -3.),
                    (0., 2.),
                    (-9., -3.),
                    (-9., 3.),
                    (0., 8.),
                    (9., 3.),
                    (9., -3.),
                ]);
                path(&[(0., 2.), (0., 8.)]);
                p.add(Shape::convex_polygon(
                    vec![pos(-9., -3.), pos(0., 2.), pos(0., 8.), pos(-9., 3.)],
                    color.gamma_multiply(0.45),
                    Stroke::NONE,
                ));
            }
            Self::PokeFaces => {
                rect(0., 0., 16., 16., 1);
                for x in [-8., 8.] {
                    path(&[(x, -8.), (0., -2.), (x, 8.)]);
                }
                p.circle_filled(pos(0., -2.), 2.5 * scale, color);
            }
            Self::Triangulate | Self::TrisToQuads => {
                rect(0., 0., 16., 16., 1);
                if matches!(self, Self::Triangulate) {
                    path(&[(-8., 8.), (8., -8.)]);
                    p.add(Shape::convex_polygon(
                        vec![pos(-8., -8.), pos(8., -8.), pos(-8., 8.)],
                        color.gamma_multiply(0.35),
                        Stroke::NONE,
                    ));
                } else {
                    for x in [-8., 8.] {
                        for y in [-8., 8.] {
                            p.circle_filled(pos(x, y), 2. * scale, color);
                        }
                    }
                    path(&[(-4., 4.), (-3., 3.)]);
                    path(&[(3., -3.), (4., -4.)]);
                }
            }
            Self::GridFill => {
                rect(0., 0., 16., 16., 2);
                for d in [-2.7, 2.7] {
                    path(&[(d, -8.), (d, 8.)]);
                    path(&[(-8., d), (8., d)]);
                }
                p.rect_filled(
                    Rect::from_center_size(at, Vec2::splat(5.4 * scale)),
                    0,
                    color,
                );
            }
            Self::Fill => {
                let points = [(-8., 6.), (-5., -6.), (7., -7.), (6., 6.)];
                p.add(Shape::convex_polygon(
                    points.iter().map(|&(x, y)| pos(x, y)).collect(),
                    color.gamma_multiply(0.35),
                    Stroke::new(1.5 * scale, color),
                ));
                for (x, y) in points {
                    p.circle_filled(pos(x, y), 2. * scale, color);
                }
            }
            Self::Merge => {
                for s in [-1., 1.] {
                    circle(s * 7., -7., 2.);
                    circle(s * 7., 7., 2.);
                    path(&[(s * 6., -5.), (0., 0.), (s * 6., 5.)]);
                }
                p.circle_filled(at, 2.7 * scale, color);
            }
            Self::LoopCut => {
                path(&[(-8., -6.), (8., -6.), (8., 6.), (-8., 6.), (-8., -6.)]);
                path(&[(0., -9.), (0., 9.)]);
                for y in [-6., 6.] {
                    p.circle_filled(pos(0., y), 2. * scale, color);
                }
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
