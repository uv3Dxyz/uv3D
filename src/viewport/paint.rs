mod falloff;
mod symmetry;

use super::{
    elements::{Range as PartRange, Values, ranges},
    pick::Picker,
    smooth::Neighbors,
};
use crate::geometry::Mesh;
use crate::graph::{Attribute, AttributeType, MeshKey, NodeId, Scene, Value};
use crate::ui::{self, Icon, LABEL, TEXT};
use eframe::egui::*;
use falloff::Falloff;
use std::collections::BTreeMap;
use std::sync::Arc;
pub(super) use symmetry::{Dab, Mirrors};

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
    Grab,
    Inflate,
    Flatten,
    Crease,
    ClayStrips,
    Pinch,
    Scrape,
    SnakeHook,
    Clone,
    Project,
    CloneProject,
    DrawSharp,
    Clay,
    ClayThumb,
    Layer,
    Blob,
    CreaseSharp,
    Fill,
    ScrapeMultiplane,
    Plateau,
    Trim,
    Sharpen,
    Density,
    Grab2D,
    GrabSilhouette,
    ElasticGrab,
    ElasticSnake,
    PullTip,
    Thumb,
    Nudge,
    Twist,
    Pose,
    Boundary,
    RelaxSlide,
    RelaxPinch,
    SceneProject,
    RelaxProject,
    MoveProject,
    MoveSurface,
    RelaxSurface,
    MirrorClone,
    Erase,
    Mask,
    FaceSet,
    EraseDisplacement,
    SmearDisplacement,
    GrabCloth,
    GrabPlanarCloth,
    GrabRandomCloth,
    DragCloth,
    PushCloth,
    InflateCloth,
    ExpandCloth,
    PinchCloth,
    FoldsCloth,
    StretchCloth,
    BendCloth,
    BendBoundary,
    TwistBoundary,
    PaintHard,
    PaintSoft,
    PaintHardPressure,
    PaintSoftPressure,
    PaintSquare,
    PaintBlend,
    Airbrush,
    BlendHard,
    BlendSoft,
    BlendSquare,
    Blur,
    Smear,
}

impl BrushKind {
    fn choices(ty: AttributeType) -> &'static [Self] {
        match ty {
            AttributeType::String | AttributeType::Quaternion => &[Self::Draw, Self::Smooth],
            _ => &[Self::Draw, Self::Add, Self::Subtract, Self::Smooth],
        }
    }

    pub fn shortcuts(&mut self, ui: &Ui, rect: Rect, ty: AttributeType) {
        let options = Self::choices(ty);
        if !options.contains(self) {
            *self = Self::Draw;
        }
        ui::choice_shortcuts(ui, rect, self, options, Self::name);
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Draw => "Draw",
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Smooth => "Smooth",
            Self::Grab => "Grab",
            Self::Inflate => "Inflate",
            Self::Flatten => "Flatten",
            Self::Crease => "Crease",
            Self::ClayStrips => "Clay Strips",
            Self::Pinch => "Pinch",
            Self::Scrape => "Scrape",
            Self::SnakeHook => "Snake Hook",
            Self::Clone => "Clone",
            Self::Project => "Project",
            Self::CloneProject => "CloneProject",
            Self::DrawSharp => "Draw Sharp",
            Self::Clay => "Clay",
            Self::ClayThumb => "Clay Thumb",
            Self::Layer => "Layer",
            Self::Blob => "Blob",
            Self::CreaseSharp => "Crease Sharp",
            Self::Fill => "Fill",
            Self::ScrapeMultiplane => "Scrape Multiplane",
            Self::Plateau => "Plateau",
            Self::Trim => "Trim",
            Self::Sharpen => "Sharpen",
            Self::Density => "Density (redistribute)",
            Self::Grab2D => "Grab 2D",
            Self::GrabSilhouette => "Grab Silhouette",
            Self::ElasticGrab => "Elastic Grab",
            Self::ElasticSnake => "Elastic Snake Hook",
            Self::PullTip => "Pull",
            Self::Thumb => "Thumb",
            Self::Nudge => "Nudge",
            Self::Twist => "Twist",
            Self::Pose => "Pose",
            Self::Boundary => "Boundary",
            Self::RelaxSlide => "Relax Slide",
            Self::RelaxPinch => "Relax Pinch",
            Self::SceneProject => "Scene Project",
            Self::RelaxProject => "Relax Project",
            Self::MoveProject => "Move Project",
            Self::MoveSurface => "Move Surface",
            Self::RelaxSurface => "Relax Surface",
            Self::MirrorClone => "Mirror Clone",
            Self::Erase => "Erase",
            Self::Mask => "Mask",
            Self::FaceSet => "Face Set Paint",
            Self::EraseDisplacement => "Erase Displacement",
            Self::SmearDisplacement => "Smear Displacement",
            Self::GrabCloth => "Grab Cloth",
            Self::GrabPlanarCloth => "Grab Planar Cloth",
            Self::GrabRandomCloth => "Grab Random Cloth",
            Self::DragCloth => "Drag Cloth",
            Self::PushCloth => "Push Cloth",
            Self::InflateCloth => "Inflate Cloth",
            Self::ExpandCloth => "Expand / Contract Cloth",
            Self::PinchCloth => "Pinch Point Cloth",
            Self::FoldsCloth => "Pinch Folds Cloth",
            Self::StretchCloth => "Stretch / Move Cloth",
            Self::BendCloth => "Bend / Twist Cloth",
            Self::BendBoundary => "Bend Boundary Cloth",
            Self::TwistBoundary => "Twist Boundary Cloth",
            Self::PaintHard => "Paint Hard",
            Self::PaintSoft => "Paint Soft",
            Self::PaintHardPressure => "Paint Hard Pressure",
            Self::PaintSoftPressure => "Paint Soft Pressure",
            Self::PaintSquare => "Paint Square",
            Self::PaintBlend => "Paint Blend",
            Self::Airbrush => "Airbrush",
            Self::BlendHard => "Blend Hard",
            Self::BlendSoft => "Blend Soft",
            Self::BlendSquare => "Blend Square",
            Self::Blur => "Blur",
            Self::Smear => "Smear",
        }
    }

    pub fn choose(&mut self, ui: &mut Ui, ty: AttributeType) {
        ui.set_min_width(125.);
        for (kind, hint) in [
            (Self::Draw, "Blend toward a value"),
            (Self::Add, "Increase weights or set elements to true"),
            (Self::Subtract, "Decrease weights or set elements to false"),
            (Self::Smooth, "Average connected elements  (hold Shift)"),
        ] {
            if !Self::choices(ty).contains(&kind) {
                continue;
            }
            ui.selectable_value(self, kind, kind.name())
                .on_hover_text(hint);
        }
    }

    pub fn value_label(self, data_type: AttributeType) -> Option<&'static str> {
        match self {
            Self::Draw => Some("Value"),
            Self::Add | Self::Subtract if data_type.ranged() => Some("Amount"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Draw,
    Erase,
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
    #[serde(default)]
    pub project_distance: f32,
    #[serde(default)]
    pub clone_positions: bool,
    #[serde(default)]
    pub tip: super::sculpt::Tip,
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
            project_distance: 0.,
            clone_positions: false,
            tip: Default::default(),
        }
    }
}

impl Brush {
    fn action(self, data_type: AttributeType, mods: Modifiers) -> Action {
        if mods.shift {
            return Action::Smooth;
        }
        if mods.ctrl || mods.command {
            return Action::Erase;
        }
        match self.kind {
            BrushKind::Smooth => Action::Smooth,
            _ if matches!(data_type, AttributeType::String | AttributeType::Quaternion) => {
                Action::Draw
            }
            BrushKind::Add => Action::Add(1.),
            BrushKind::Subtract => Action::Add(-1.),
            _ => Action::Draw,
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
            _ => self.weight,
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

    pub fn menu(
        &mut self,
        ui: &Ui,
        at: Pos2,
        attribute: &Attribute,
        painting: bool,
        targets: &mut BTreeMap<NodeId, (AttributeType, Value)>,
        id: NodeId,
    ) {
        let data_type = attribute.data_type;
        let limits = attribute.settings.limits(data_type);
        let available = ui.clip_rect().right() - at.x - 8.;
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
            self.kind.shortcuts(ui, button.rect, data_type);
            Popup::menu(&button).show(|ui| self.kind.choose(ui, data_type));
            ui::divider(ui.painter(), at.x + 91., at.y);
        }
        let x = if painting { 94. } else { 0. };
        if let Some(title) = kind.value_label(data_type) {
            let value = match data_type {
                AttributeType::Boolean => if self.boolean { "True" } else { "False" }.to_owned(),
                AttributeType::Float => format!("{:.3}", self.weight),
                _ => data_type.name().to_owned(),
            };
            let width = (available - x).min(114.);
            let text = if width < 114. {
                value
            } else {
                format!("{title} {value}")
            };
            let button = control(x, width, "Attribute value", &text);
            match data_type {
                AttributeType::Boolean => {
                    ui::toggle_shortcuts(ui, button.rect, &mut self.boolean, true)
                }
                AttributeType::Float => {
                    ui::numeric_shortcuts(ui, button.rect, &mut self.weight, 1., limits.clone())
                }
                _ => {}
            }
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
                            let slider = ui.add(
                                Slider::new(
                                    &mut self.weight,
                                    attribute.settings.min as f32..=attribute.settings.max as f32,
                                )
                                .clamping(if attribute.settings.clamp {
                                    SliderClamping::Always
                                } else {
                                    SliderClamping::Never
                                })
                                .custom_parser(ui::evaluate_number)
                                .text(title),
                            );
                            ui::numeric_shortcuts(
                                ui,
                                slider.rect,
                                &mut self.weight,
                                Self::default().weight,
                                limits,
                            );
                        }
                        _ => crate::properties::value_popup(
                            ui,
                            attribute,
                            super::Objects::typed_value(targets, id, data_type),
                        ),
                    }
                });
        } else {
            let text = format!("Strength  {:.2}", self.strength);
            let label = ui::label(ui.painter(), at + vec2(x + 8., 0.), text, 14., LABEL);
            ui::numeric_shortcuts(
                ui,
                label,
                &mut self.strength,
                Self::default().strength,
                0.0..=1.,
            );
        }
        if available >= x + 117. {
            ui::divider(ui.painter(), at.x + x + 117., at.y);
        }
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
        let button = if available < 293. {
            // Share the wrapped row with the viewport overlay controls.
            ui::tool(
                ui,
                at + vec2(132., 34.),
                Icon::Sliders,
                "Brush settings",
                false,
            )
        } else {
            control(
                214.,
                79.,
                "Brush settings",
                &format!("{:.0} px", self.radius),
            )
        }
        .on_hover_text("Radius  (F)\nStrength  (Shift+F)");
        self.settings_popup(ui, button, data_type, "Shift to smooth   •   Ctrl to erase");
    }

    pub(super) fn settings_popup(
        &mut self,
        ui: &Ui,
        button: Response,
        data_type: AttributeType,
        hint: &str,
    ) {
        ui::numeric_shortcuts(
            ui,
            button.rect,
            &mut self.radius,
            Self::default().radius,
            2.0..=300.,
        );
        Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.strong("Brush settings");
                if self.kind == BrushKind::Mask {
                    ui.set_width(286.);
                    self.mask_options(ui);
                }
                if !self.area_mask() {
                    let radius = ui.add(
                        Slider::new(&mut self.radius, 2.0..=300.)
                            .custom_parser(ui::evaluate_number)
                            .integer()
                            .suffix(" px")
                            .text("Radius"),
                    );
                    ui::numeric_shortcuts(
                        ui,
                        radius.rect,
                        &mut self.radius,
                        Self::default().radius,
                        2.0..=300.,
                    );
                }
                let strength = ui.add(
                    Slider::new(&mut self.strength, 0.0..=1.)
                        .custom_parser(ui::evaluate_number)
                        .text("Strength"),
                );
                ui::numeric_shortcuts(
                    ui,
                    strength.rect,
                    &mut self.strength,
                    Self::default().strength,
                    0.0..=1.,
                );
                if data_type == AttributeType::Boolean {
                    ui.weak("Strength controls mask coverage");
                }
                if !self.area_mask() {
                    ui.weak(hint);
                }
            });
    }

    pub fn cursor(
        self,
        p: &Painter,
        response: &Response,
        data_type: AttributeType,
        active: bool,
        sculpt: bool,
        contact: Option<Pos2>,
    ) {
        let ctx = &response.ctx;
        if !(over_canvas(response) || active) {
            return;
        }
        let Some(pos) = contact
            .or_else(|| ctx.pointer_interact_pos())
            .filter(|&pos| response.rect.contains(pos))
        else {
            return;
        };
        if sculpt && self.area_mask() {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            return;
        }
        ctx.set_cursor_icon(CursorIcon::None);
        let mods = ctx.input(|i| i.modifiers);
        let action = if sculpt && active && self.kind.pulls() {
            // A grab stays anchored until release, even if Shift changes.
            Action::Draw
        } else if sculpt {
            match self.sculpt_action(mods) {
                (BrushKind::Smooth, _) => Action::Smooth,
                (_, true) => Action::Add(-1.),
                _ => Action::Draw,
            }
        } else {
            self.action(data_type, mods)
        };
        let color = match action {
            Action::Smooth => ui::MINT,
            Action::Erase => ui::PINK,
            Action::Add(v) if v < 0. => ui::PINK,
            Action::Add(_) => ui::BLUE,
            _ => Color32::WHITE,
        };
        let square = sculpt && matches!(self.kind, BrushKind::PaintSquare | BrushKind::BlendSquare);
        for line in [(3., Color32::from_black_alpha(155)), (1.3, color)] {
            if square {
                let area = Rect::from_center_size(
                    pos,
                    Vec2::splat(self.radius * std::f32::consts::SQRT_2),
                );
                p.rect_stroke(area, 1., line, StrokeKind::Middle);
            } else {
                p.circle_stroke(pos, self.radius, line);
            }
        }
        let mut core = self.falloff.core(data_type);
        if sculpt {
            core += self.tip.hardness * (1. - core);
        }
        if !square && core > 0. && core < 1. {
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

pub fn legend(p: &Painter, at: Pos2, field: &Attribute) {
    use crate::graph::Visualization::*;
    let mode = field.visualization();
    if matches!(mode, Color | Categories | Direction | Off) {
        ui::right(p, at, mode.name(), 13., LABEL);
        return;
    }
    // Keep these stops in sync with weight_color in viewport.wgsl.
    let blue = Color32::from_rgb(10, 18, 255);
    let red = Color32::from_rgb(255, 18, 10);
    if field.data_type == AttributeType::Boolean && mode == Weight {
        for (offset, color, name) in [(0., red, "True"), (64., blue, "False")] {
            let end = at - vec2(offset, 0.);
            ui::right(p, end, name, 13., LABEL);
            p.circle_filled(end - vec2(42., 0.), 5., color);
        }
    } else {
        let hi = ui::right(p, at, field.settings.max.to_string(), 13., LABEL);
        let at = hi.left_center() + vec2(8., 0.);
        ui::right(
            p,
            at - vec2(134., 0.),
            field.settings.min.to_string(),
            13.,
            LABEL,
        );
        let mut ramp = epaint::Mesh::default();
        let colors = if matches!(mode, Grayscale | Signed) {
            std::array::from_fn(|i| {
                let v =
                    field.settings.min + (field.settings.max - field.settings.min) * i as f64 / 4.;
                let [r, g, b, _] = field.display_sample(&Value::Number(v)).1;
                Color32::from_rgb(r, g, b)
            })
        } else {
            [
                blue,
                Color32::from_rgb(10, 255, 255),
                Color32::from_rgb(10, 255, 10),
                Color32::from_rgb(255, 255, 10),
                red,
            ]
        };
        for (i, color) in colors.into_iter().enumerate() {
            let pos = at - vec2(126. - i as f32 * 27.5, 0.);
            ramp.colored_vertex(pos - vec2(0., 4.), color);
            ramp.colored_vertex(pos + vec2(0., 4.), color);
            if i > 0 {
                let v = i as u32 * 2;
                ramp.add_triangle(v - 2, v - 1, v);
                ramp.add_triangle(v - 1, v, v + 1);
            }
        }
        p.add(ramp);
    }
}

// Keep the input projection fixed and read all values from the same snapshot
// until the action changes. Each element uses its strongest sample only once.
pub struct Stroke {
    target: Value,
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
    pub fn new(
        attribute: &Attribute,
        brush: Brush,
        target: Value,
        mirrors: Mirrors,
        picker: Arc<Picker>,
    ) -> Self {
        Self {
            target: attribute.sanitize(target),
            before: attribute.clone(),
            baseline: attribute.clone(),
            action: None,
            neighbors: BTreeMap::new(),
            brush,
            mirrors,
            picker,
            previous: None,
            applied: Values::new(),
        }
    }

    pub fn update(
        &mut self,
        ctx: &Context,
        view: &super::pick::View,
        scene: &Scene,
        attribute: &mut Attribute,
        id: NodeId,
    ) -> bool {
        if super::modal_cancelled(ctx) || !self.picker.matches(view) || !self.mirrors.matches(scene)
        {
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
            let mut hits = self.mirrors.sample(
                &self.picker,
                scene,
                attribute.domain,
                start,
                end,
                self.brush.radius,
            );
            let action = self.action.unwrap();
            let mut changes = super::FieldChanges::new();
            for part in ranges(scene) {
                let key = &part.part.key;
                let Some(values) = hits.get_mut(key).filter(|v| !v.is_empty()) else {
                    continue;
                };
                let neighbors = (action == Action::Smooth).then(|| {
                    self.neighbors.entry(key.clone()).or_insert_with(|| {
                        Neighbors::new(part, self.picker.mesh(), attribute.domain)
                    })
                });
                let applied = self.applied.entry(key.clone()).or_default();
                for (i, value) in values.iter() {
                    let coverage_key = if self.picker.whole_splines {
                        0
                    } else if attribute.data_type == AttributeType::Boolean {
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
                        continue;
                    }
                    *strongest = alpha;
                    let base = self.baseline.field(key, *i);
                    let value = match action {
                        Action::Add(sign) => {
                            let mut result = base.clone();
                            match &mut result {
                                Value::Number(v) => {
                                    let amount = if attribute.data_type == AttributeType::Boolean {
                                        1.
                                    } else {
                                        self.target.component(0)
                                    };
                                    *v += amount * f64::from(sign * alpha);
                                    if attribute.data_type == AttributeType::Boolean {
                                        *v = v.clamp(0., 1.);
                                    }
                                }
                                Value::Channels(c) => {
                                    for (k, v) in c.iter_mut().enumerate() {
                                        *v += self.target.component(k) as f32 * sign * alpha;
                                    }
                                }
                                Value::Text(_) => {}
                            }
                            attribute.sanitize(result)
                        }
                        _ => {
                            let target = match action {
                                Action::Erase => attribute.settings.default_value.clone(),
                                Action::Smooth => neighbors.as_ref().unwrap().average(
                                    *i,
                                    &self.baseline,
                                    key,
                                    &base,
                                ),
                                _ => self.target.clone(),
                            };
                            if alpha >= 1. {
                                target
                            } else {
                                attribute
                                    .interpolate(&[(base.clone(), 1. - alpha), (target, alpha)])
                            }
                        }
                    };
                    if value != base {
                        changes.entry(key.clone()).or_default().insert(*i, value);
                    }
                }
            }
            if !changes.is_empty() {
                attribute.write_values(scene, self.picker.mesh(), id, changes);
                ctx.request_repaint();
            }
        }
        if !down {
            ctx.request_repaint();
        }
        !down
    }
}
