use super::{
    operation::{NAMES, Pivot, Settings},
    pick::View,
    snap::{SnapMode, Snapping},
};
use crate::keymap::Action as Shortcut;
use crate::{graph::Orientation, ui::*};
use eframe::egui::*;
use glam::Vec3;
use std::f32::consts::TAU;

pub(super) fn dropdown(ui: &Ui, at: Pos2, help: &'static str) -> Popup<'static> {
    let response = hit(
        ui,
        Rect::from_center_size(at + vec2(26., 0.), vec2(20., 28.)),
        help,
    )
    .on_hover_text(help);
    let color = highlight(ui.painter(), &response, false);
    Icon::Down.draw(ui.painter(), response.rect.center(), 14., color);
    Popup::from_toggle_button_response(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
}

impl Snapping {
    pub fn menu(&mut self, ui: &Ui, at: Pos2, busy: bool) {
        let enabled = self
            .effective(busy && ui.input(|i| i.modifiers.ctrl))
            .enabled;
        if tool(
            ui,
            at,
            Icon::Magnet,
            &Shortcut::Snap.tooltip(ui.ctx(), "Toggle snapping"),
            enabled,
        )
        .clicked()
        {
            self.enabled = !self.enabled;
        }
        dropdown(ui, at, "Viewport snapping options").show(|ui| {
            ui.set_min_width(196.);
            ui.strong("Snap To");
            for mode in [
                SnapMode::Increment,
                SnapMode::Vertex,
                SnapMode::Edge,
                SnapMode::Midpoint,
                SnapMode::Face,
            ] {
                ui.radio_value(&mut self.mode, mode, mode.name());
            }
            ui.separator();
            if self.mode == SnapMode::Increment {
                ui.strong("Increments");
                let defaults = Self::default();
                let mut fields = Parameters::begin(ui);
                for (title, value, default, step, unit, max) in [
                    (
                        "Move",
                        &mut self.distance,
                        defaults.distance,
                        0.01,
                        " m",
                        10000.,
                    ),
                    ("Rotate", &mut self.angle, defaults.angle, 0.5, "°", 180.),
                    ("Scale", &mut self.scale, defaults.scale, 0.01, "×", 1000.),
                ] {
                    ui.horizontal(|ui| {
                        ui.add_sized([74., 24.], Label::new(title));
                        let (_, rect) = ui.allocate_space(vec2(108., 24.));
                        fields.number(ui, rect, value, default, 0.001..=max, (step, 3, unit));
                    });
                }
                fields.finish(ui);
                ui.separator();
            }
            ui.weak("Hold Ctrl to invert snapping");
        });
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Overlays {
    pub enabled: bool,
    pub general: bool,
    pub statistics: bool,
    performance: bool,
    #[serde(skip)]
    sample_start: Option<f64>,
    #[serde(skip)]
    frames: u32,
    #[serde(skip)]
    last_frame: u64,
    #[serde(skip)]
    frame_ms: Option<f64>,
}

impl Default for Overlays {
    fn default() -> Self {
        Self {
            enabled: true,
            general: true,
            statistics: true,
            performance: false,
            sample_start: None,
            frames: 0,
            last_frame: 0,
            frame_ms: None,
        }
    }
}

impl Overlays {
    pub fn flags(&self) -> [bool; 4] {
        [
            self.enabled,
            self.general,
            self.statistics,
            self.performance,
        ]
    }

    pub fn menu(&mut self, ui: &Ui, at: Pos2) {
        if tool(ui, at, Icon::Overlays, "Show Overlays", self.enabled).clicked() {
            self.enabled = !self.enabled;
        }
        dropdown(ui, at, "Viewport overlays").show(|ui| {
            ui.set_min_width(161.);
            ui.strong("Viewport Overlays");
            let defaults = Self::default();
            for (name, value, default) in [
                ("General Info", &mut self.general, defaults.general),
                ("Statistics", &mut self.statistics, defaults.statistics),
                ("Performance", &mut self.performance, defaults.performance),
            ] {
                let check = ui.checkbox(value, name);
                toggle_shortcuts(ui, check.rect, value, default);
            }
        });
    }

    pub fn performance(&mut self, p: &Painter, body: Rect) {
        if !self.enabled || !self.performance {
            self.sample_start = None;
            self.frame_ms = None;
            self.frames = 0;
            return;
        }
        // egui normally sleeps while idle. Sample real frame intervals while
        // this overlay is visible, without counting idle time as rendering.
        let ctx = p.ctx();
        ctx.request_repaint();
        let now = ctx.input(|i| i.time);
        if let Some(start) = self.sample_start {
            let frame = ctx.cumulative_frame_nr();
            if self.last_frame != frame {
                self.frames += 1;
                self.last_frame = frame;
            }
            let elapsed = now - start;
            if elapsed >= 0.35 {
                self.frame_ms = (elapsed < 1.).then(|| 1000. * elapsed / self.frames as f64);
                self.frames = 0;
                self.sample_start = Some(now);
            }
        } else {
            self.sample_start = Some(now);
        }
        let text = self.frame_ms.map_or_else(
            || "FPS  …".to_owned(),
            |ms| format!("{:.0} FPS    {:.2} ms", 1000. / ms, ms),
        );
        right(p, body.right_bottom() - vec2(16., 18.), text, 13., MINT);
    }
}

impl Settings {
    pub fn menus(&mut self, ui: &Ui, at: Pos2) {
        let button = |x, width, name: &str, help: &'static str| {
            let rect = Rect::from_center_size(at + vec2(x + width * 0.5, 0.), vec2(width, 27.));
            let response = hit(ui, rect, help).on_hover_text(help);
            let p = ui.painter();
            p.rect_filled(rect, 5, if response.hovered() { HOVER } else { PANEL });
            label(p, rect.left_center() + vec2(10., 0.), name, 13.5, LABEL);
            Icon::Down.draw(p, rect.right_center() - vec2(13., 0.), 14., LABEL);
            response
        };
        let orientation = button(0., 77., self.orientation.name(), "Transform orientation");
        choice_shortcuts(
            ui,
            orientation.rect,
            &mut self.orientation,
            &[Orientation::Global, Orientation::Local],
            Orientation::name,
        );
        Popup::menu(&orientation).show(|ui| {
            ui.strong("Transform orientation");
            for mode in [Orientation::Global, Orientation::Local] {
                ui.selectable_value(&mut self.orientation, mode, mode.name());
            }
        });
        let pivot = button(81., 130., self.pivot.name(), "Transform pivot point");
        choice_shortcuts(
            ui,
            pivot.rect,
            &mut self.pivot,
            &[
                Pivot::Median,
                Pivot::Individual,
                Pivot::Active,
                Pivot::Cursor,
            ],
            Pivot::name,
        );
        Popup::menu(&pivot)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(182.);
                ui.strong("Pivot point");
                for mode in [
                    Pivot::Median,
                    Pivot::Individual,
                    Pivot::Active,
                    Pivot::Cursor,
                ] {
                    if ui
                        .selectable_value(&mut self.pivot, mode, mode.name())
                        .clicked()
                    {
                        ui.close();
                    }
                }
                ui.separator();
                ui.strong("Cursor position");
                ui.label("Shift + right-click to place");
                let mut fields = Parameters::begin(ui);
                for (i, label) in NAMES.into_iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_sized([22., 24.], Label::new(label));
                        let (_, rect) = ui.allocate_space(vec2(144., 24.));
                        fields.number(
                            ui,
                            rect,
                            &mut self.cursor[i],
                            0.,
                            -10000.0..=10000.,
                            (0.01, 3, " m"),
                        );
                    });
                }
                fields.finish(ui);
                if ui.button("Reset cursor to origin").clicked() {
                    self.cursor = Vec3::ZERO;
                }
            });
    }

    pub fn draw_cursor(&self, p: &Painter, view: &View) {
        if view.scale_at(self.cursor) <= 0. {
            return;
        }
        let center = view.screen(self.cursor);
        if !view.rect.expand(18.).contains(center) {
            return;
        }
        let shadow = Stroke::new(3.5, Color32::from_black_alpha(180));
        for dir in [Vec2::X, Vec2::Y] {
            for sign in [-1., 1.] {
                let line = [center + dir * (sign * 6.), center + dir * (sign * 17.)];
                p.line_segment(line, shadow);
                p.line_segment(line, Stroke::new(1., TEXT));
            }
        }
        p.circle_stroke(center, 11., shadow);
        for i in 0..8 {
            let arc = (0..=6)
                .map(|j| center + Vec2::angled((i * 6 + j) as f32 * TAU / 48.) * 11.)
                .collect();
            let color = if i % 2 == 0 {
                Color32::from_rgb(255, 88, 98)
            } else {
                TEXT
            };
            p.line(arc, Stroke::new(2., color));
        }
        p.circle_filled(center, 1.5, TEXT);
    }
}
