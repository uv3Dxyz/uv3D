use crate::{
    graph::AttributeType,
    ui::{self, Icon},
};
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Curve {
    Smooth,
    Linear,
    Sharp,
    Sphere,
    Root,
    Constant,
    Custom,
}

impl Curve {
    fn name(self) -> &'static str {
        match self {
            Self::Smooth => "Smooth",
            Self::Linear => "Linear",
            Self::Sharp => "Sharp",
            Self::Sphere => "Sphere",
            Self::Root => "Root",
            Self::Constant => "Constant",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Falloff {
    preset: Option<Curve>,
    points: [f32; 5],
}

impl Default for Falloff {
    fn default() -> Self {
        Self {
            preset: None,
            points: [1., 0.875, 0.5, 0.125, 0.],
        }
    }
}

impl Falloff {
    pub fn valid(&self) -> bool {
        self.points.iter().all(|v| (0.0..=1.).contains(v))
            && self.points.windows(2).all(|p| p[0] >= p[1])
    }

    fn curve(self, data_type: AttributeType) -> Curve {
        self.preset.unwrap_or(match data_type {
            AttributeType::Boolean => Curve::Constant,
            _ => Curve::Smooth,
        })
    }

    pub fn core(self, data_type: AttributeType) -> f32 {
        match self.curve(data_type) {
            Curve::Smooth => 0.25,
            Curve::Custom => {
                self.points[1..].iter().take_while(|&&v| v == 1.).count() as f32 * 0.25
            }
            _ => 0.,
        }
    }

    // Sample normalized distance from the center. All curves decrease toward
    // the rim so the strongest sample in a swept stroke is the closest one.
    pub fn sample(self, data_type: AttributeType, distance: f32) -> f32 {
        let x = distance.clamp(0., 1.);
        match self.curve(data_type) {
            Curve::Smooth => {
                let t = ((1. - x) / 0.75).min(1.);
                t * t * (3. - 2. * t)
            }
            Curve::Linear => 1. - x,
            Curve::Sharp => (1. - x).powi(2),
            Curve::Sphere => (1. - x * x).sqrt(),
            Curve::Root => (1. - x).sqrt(),
            Curve::Constant => 1.,
            Curve::Custom => {
                let u = x * 4.;
                let i = (u as usize).min(3);
                self.points[i] + (self.points[i + 1] - self.points[i]) * (u - i as f32)
            }
        }
    }

    fn line(self, p: &Painter, area: Rect, data_type: AttributeType) {
        let path = (0..=48)
            .map(|i| {
                let t = i as f32 / 48.;
                area.left_bottom()
                    + vec2(t * area.width(), -self.sample(data_type, t) * area.height())
            })
            .collect();
        p.line(path, Stroke::new(1.7, ui::PURPLE));
    }

    pub fn shortcuts(&mut self, ui: &Ui, field: Rect, data_type: AttributeType) {
        if ui::reset_requested(ui, field) {
            *self = Self::default();
        }
        let curve = self.curve(data_type);
        if let Some(text) = ui::clipboard(ui, field, || {
            if curve == Curve::Custom {
                serde_json::to_string(self).unwrap()
            } else {
                curve.name().to_owned()
            }
        }) {
            if let Some(preset) = [
                Curve::Smooth,
                Curve::Linear,
                Curve::Sharp,
                Curve::Sphere,
                Curve::Root,
                Curve::Constant,
            ]
            .into_iter()
            .find(|c| c.name().eq_ignore_ascii_case(text.trim()))
            {
                self.preset = Some(preset);
            } else if let Ok(custom) = serde_json::from_str::<Self>(&text)
                && custom.valid()
            {
                *self = custom;
            }
        }
    }

    pub fn button(&mut self, ui: &Ui, field: Rect, data_type: AttributeType) {
        let response =
            ui::hit(ui, field, "Brush falloff").on_hover_text("Falloff from brush center to rim");
        let p = ui.painter();
        p.rect_filled(
            field,
            4,
            if response.hovered() {
                ui::HOVER
            } else {
                ui::FIELD
            },
        );
        self.line(
            p,
            Rect::from_center_size(field.left_center() + vec2(20., 0.), vec2(23., 12.)),
            data_type,
        );
        if field.width() >= 118. {
            ui::label(
                p,
                field.left_center() + vec2(40., 0.),
                self.curve(data_type).name(),
                13.5,
                ui::TEXT,
            );
        }
        Icon::Down.draw(p, field.right_center() - vec2(13., 0.), 14., ui::MUTED);
        Popup::from_toggle_button_response(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.editor(ui, data_type));
    }

    fn editor(&mut self, ui: &mut Ui, data_type: AttributeType) {
        ui.set_width(258.);
        ui.strong("Brush falloff");
        let (rect, _) = ui.allocate_exact_size(vec2(258., 112.), Sense::hover());
        let p = ui.painter();
        let area = rect.shrink(9.);
        p.rect_filled(rect, 5, ui::CANVAS);
        for i in 0..=4 {
            let t = i as f32 * 0.25;
            p.vline(
                area.left() + t * area.width(),
                area.y_range(),
                (1., ui::FIELD),
            );
            p.hline(
                area.x_range(),
                area.top() + t * area.height(),
                (1., ui::FIELD),
            );
        }
        self.line(p, area, data_type);
        let custom = self.curve(data_type) == Curve::Custom;
        if custom {
            for i in 1..4 {
                let pos = area.left_bottom()
                    + vec2(
                        i as f32 * area.width() / 4.,
                        -self.points[i] * area.height(),
                    );
                let response = ui
                    .interact(
                        Rect::from_center_size(pos, Vec2::splat(18.)),
                        ui.make_persistent_id(("falloff handle", i)),
                        Sense::drag(),
                    )
                    .on_hover_cursor(CursorIcon::ResizeVertical);
                if response.dragged()
                    && let Some(at) = response.interact_pointer_pos()
                {
                    self.points[i] = ((area.bottom() - at.y) / area.height())
                        .clamp(self.points[i + 1], self.points[i - 1]);
                    ui.ctx().request_repaint();
                }
                let fill = if response.hovered() || response.dragged() {
                    ui::TEXT
                } else {
                    ui::PURPLE
                };
                p.circle(pos, 5., fill, (1.5, ui::BAR));
            }
        }
        let (_, row) = ui.allocate_space(vec2(258., 17.));
        ui::label(ui.painter(), row.left_center(), "Center", 12., ui::MUTED);
        ui::right(ui.painter(), row.right_center(), "Rim", 12., ui::MUTED);
        for presets in [
            [Curve::Smooth, Curve::Linear, Curve::Sharp],
            [Curve::Sphere, Curve::Root, Curve::Constant],
        ] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                for curve in presets {
                    if ui
                        .add_sized(
                            [82., 25.],
                            Button::selectable(self.curve(data_type) == curve, curve.name()),
                        )
                        .clicked()
                    {
                        self.preset = Some(curve);
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_sized([124., 25.], Button::selectable(custom, "Custom"))
                .clicked()
            {
                self.preset = Some(Curve::Custom);
            }
            if ui.add_sized([124., 25.], Button::new("Reset")).clicked() {
                *self = Self::default();
            }
        });
        if custom {
            ui.weak("Drag the points up or down.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_are_bounded_monotone_and_keep_original_defaults() {
        let mut f = Falloff::default();
        assert_eq!(f.sample(AttributeType::Boolean, 0.9), 1.);
        assert_eq!(f.sample(AttributeType::Float, 0.25), 1.);
        assert_eq!(f.sample(AttributeType::Float, 0.625), 0.5);
        for curve in [
            Curve::Smooth,
            Curve::Linear,
            Curve::Sharp,
            Curve::Root,
            Curve::Sphere,
            Curve::Constant,
            Curve::Custom,
        ] {
            f.preset = Some(curve);
            let mut last = 1.;
            for i in 0..=100 {
                let value = f.sample(AttributeType::Float, i as f32 / 100.);
                assert!((0.0..=last).contains(&value));
                last = value;
            }
            assert_eq!(last, f32::from(curve == Curve::Constant));
        }
    }
}
