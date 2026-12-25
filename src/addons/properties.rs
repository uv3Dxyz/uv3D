use super::Instance;
use crate::properties::reset_field;
use crate::{
    properties::{property, property_toggle, section},
    ui::*,
};
use eframe::egui::*;
use uv3d::addons::Value;

pub(crate) fn properties(ui: &mut Ui, fields: &mut Parameters, instance: &mut Instance) {
    if let Some(message) = instance.problem() {
        ui.colored_label(PINK, message);
        ui.weak(if instance.generator() {
            "No geometry until the generator is available."
        } else {
            "The input passes through unchanged."
        });
        if ui.button("Manage Add-ons…").clicked() {
            super::open(ui.ctx());
        }
    }
    section(ui, &instance.spec.label, |ui| {
        if !instance.spec.description.is_empty() {
            ui.weak(&instance.spec.description);
        }
        for spec in &instance.spec.parameters {
            let Some(value) = instance.values.get_mut(&spec.key) else {
                continue;
            };
            let title = spec.label.as_str();
            match (value, &spec.default) {
                (Value::Float(x), Value::Float(d)) => {
                    let [lo, hi] = spec.limits.unwrap_or([f32::MIN.into(), f32::MAX.into()]);
                    fields.property_number(ui, title, x, *d, lo as f32..=hi as f32, (0.01, 4, ""));
                }
                (Value::Integer(x), Value::Integer(d)) => {
                    let [lo, hi] = spec.limits.unwrap_or([i64::MIN as f64, i64::MAX as f64]);
                    fields.property_number(
                        ui,
                        title,
                        x,
                        *d,
                        lo.ceil() as i64..=hi.floor() as i64,
                        (0.2, 0, ""),
                    );
                }
                (Value::Bool(x), Value::Bool(d)) => property_toggle(ui, title, x, *d),
                (Value::Color(x), Value::Color(d)) => {
                    let rect = property(ui, title);
                    fields.keys.field(ui, title, rect);
                    if reset_field(ui, rect) {
                        *x = *d;
                    }
                    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                        ui.color_edit_button_srgb(x);
                    });
                }
                (Value::Choice(x), Value::Choice(d)) => {
                    let rect = property(ui, title);
                    if reset_field(ui, rect) {
                        x.clone_from(d);
                    }
                    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                        ComboBox::from_id_salt(&spec.key)
                            .width(rect.width())
                            .selected_text(x.as_str())
                            .show_ui(ui, |ui| {
                                for option in &spec.choices {
                                    ui.selectable_value(x, option.clone(), option);
                                }
                            });
                    });
                }
                (Value::Text(x), Value::Text(d)) => {
                    let rect = property(ui, title);
                    if reset_field(ui, rect) {
                        x.clone_from(d);
                    }
                    ui.place(rect, TextEdit::singleline(x).id_salt(&spec.key));
                }
                (Value::Vector(v), Value::Vector(d)) => {
                    let [lo, hi] = spec.limits.unwrap_or([f32::MIN.into(), f32::MAX.into()]);
                    for (i, (x, &default)) in v.iter_mut().zip(d).enumerate() {
                        fields.property_number(
                            ui,
                            &format!("{} {}", title, ["X", "Y", "Z", "W"][i]),
                            x,
                            default,
                            lo as f32..=hi as f32,
                            (0.01, 4, ""),
                        );
                    }
                }
                _ => {}
            }
        }
        ui.weak(format!("{} · {}", instance.addon, instance.spec.key));
    });
}
