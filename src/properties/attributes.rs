use super::*;
use crate::graph::{Attribute, AttributeSettings, Interpolation, Preset, Value, Visualization};

pub(super) fn schema(ui: &mut Ui, attribute: &mut Attribute) {
    let ty = attribute.data_type;
    let active = Preset::ALL.into_iter().find(|p| {
        let (kind, settings) = p.spec();
        kind == ty && settings == attribute.settings
    });
    let field = property(ui, "Preset");
    let response = ui.place(field, Button::new(active.map_or("Custom", Preset::name)))
        .on_hover_text("Apply a type, default, limits and display settings. Existing values are converted. Ctrl+Z undoes the change.");
    Icon::Down.draw(
        ui.painter(),
        field.right_center() - vec2(13., 0.),
        14.,
        MUTED,
    );
    Popup::menu(&response).show(|ui| {
        for p in Preset::ALL {
            if ui.selectable_label(Some(p) == active, p.name()).clicked() {
                let (ty, settings) = p.spec();
                attribute.configure(ty, settings);
                ui.close();
            }
        }
    });
    let mut next = attribute.data_type;
    filter_choice(
        ui,
        "Data type",
        &mut next,
        &AttributeType::ALL,
        AttributeType::name,
    );
    if next != attribute.data_type {
        attribute.configure(next, next.settings());
    }
}

pub(super) fn bool_default(ui: &mut Ui, attribute: &mut Attribute) {
    let mut value = attribute.settings.default_value.scalar() != 0.;
    let field = property(ui, "Default");
    toggle_shortcuts(ui, row_rect(ui, field), &mut value, false);
    if ui
        .place(field, Button::new(if value { "True" } else { "False" }))
        .clicked()
    {
        value = !value;
    }
    if value != (attribute.settings.default_value.scalar() != 0.) {
        let mut settings = attribute.settings.clone();
        settings.default_value = Value::Number(f64::from(value));
        attribute.configure(attribute.data_type, settings);
    }
}

pub(super) fn settings(ui: &mut Ui, attribute: &mut Attribute) {
    section(ui, "Attribute settings", |ui| {
        let ty = attribute.data_type;
        let mut settings = attribute.settings.clone();
        let defaults = ty.settings();
        let mut fields = Parameters::begin(ui);
        if ty != AttributeType::Boolean {
            let mut value = settings.default_value.clone();
            editor(ui, &mut fields, "Default", &mut value, ty, &settings);
            settings.default_value = value;
        }
        if ty.ranged() {
            property_toggle(ui, "Clamp", &mut settings.clamp, defaults.clamp);
            if ty == AttributeType::Integer {
                let (mut min, mut max) = (settings.min as i32, settings.max as i32);
                fields.property_number(
                    ui,
                    "Minimum",
                    &mut min,
                    defaults.min as i32,
                    i32::MIN..=max,
                    (1., 0, ""),
                );
                fields.property_number(
                    ui,
                    "Maximum",
                    &mut max,
                    defaults.max as i32,
                    min..=i32::MAX,
                    (1., 0, ""),
                );
                settings.min = min.into();
                settings.max = max.into();
            } else {
                fields.property_number(
                    ui,
                    "Minimum",
                    &mut settings.min,
                    defaults.min,
                    -(f32::MAX as f64)..=settings.max,
                    (0.01, 4, ""),
                );
                fields.property_number(
                    ui,
                    "Maximum",
                    &mut settings.max,
                    defaults.max,
                    settings.min..=f32::MAX as f64,
                    (0.01, 4, ""),
                );
            }
        }
        fields.finish(ui);
        filter_choice(
            ui,
            "Interpolation",
            &mut settings.interpolation,
            ty.interpolations(),
            Interpolation::name,
        );
        filter_choice(
            ui,
            "Visualization",
            &mut settings.visualization,
            ty.visualizations(),
            Visualization::name,
        );
        if settings != attribute.settings {
            attribute.configure(ty, settings);
        }
    });
}

pub(super) fn editor(
    ui: &mut Ui,
    fields: &mut Parameters,
    title: &str,
    value: &mut Value,
    ty: AttributeType,
    s: &AttributeSettings,
) {
    let limits = s.limits(ty);
    match value {
        Value::Text(text) => {
            let rect = property(ui, title);
            let mut draft = text.to_string();
            if ui
                .place(
                    rect,
                    TextEdit::singleline(&mut draft).desired_width(rect.width()),
                )
                .changed()
            {
                *text = draft.into();
            } else if reset_field(ui, rect) {
                *text = "".into();
            }
        }
        Value::Number(n) if ty == AttributeType::Integer => {
            let mut v = *n as i32;
            let range = if s.clamp {
                s.min as i32..=s.max as i32
            } else {
                i32::MIN..=i32::MAX
            };
            fields.property_number(ui, title, &mut v, 0, range, (1., 0, ""));
            *n = v.into();
        }
        Value::Number(n) => {
            let mut v = *n as f32;
            fields.property_number(ui, title, &mut v, 0., limits, (0.01, 4, ""));
            *n = v.into();
        }
        Value::Channels(values) => {
            if ty == AttributeType::Color {
                let rect = property(ui, title);
                let mut color = [values[0], values[1], values[2], values[3]];
                {
                    let mut row = ui.new_child(UiBuilder::new().max_rect(rect));
                    let ui = &mut row;
                    ui.spacing_mut().interact_size.x = rect.width();
                    if ui.color_edit_button_rgba_unmultiplied(&mut color).changed() {
                        values.copy_from_slice(&color);
                    }
                }
            }
            let initial = ty.initial();
            for (row, group) in values.chunks_mut(4).enumerate() {
                let caption = if ty == AttributeType::Matrix {
                    format!("{title} {}", row + 1)
                } else if ty == AttributeType::Color {
                    "RGBA".to_string()
                } else {
                    title.to_string()
                };
                let rect = property(ui, &caption);
                let width = rect.width() / group.len() as f32;
                for (col, v) in group.iter_mut().enumerate() {
                    let x = rect.left() + col as f32 * width;
                    let field =
                        Rect::from_min_size(pos2(x, rect.top()), vec2(width - 2., rect.height()));
                    let name = if ty == AttributeType::Matrix {
                        ["C1", "C2", "C3", "C4"][col]
                    } else if ty == AttributeType::Color {
                        ["R", "G", "B", "A"][col]
                    } else {
                        ["X", "Y", "Z", "W"][col]
                    };
                    let mut cell = ui.new_child(UiBuilder::new().max_rect(field));
                    fields
                        .number(
                            &mut cell,
                            field,
                            v,
                            initial.component(row * 4 + col) as f32,
                            limits.clone(),
                            (0.01, 3, ""),
                        )
                        .on_hover_text(name);
                }
            }
        }
    }
}

pub(crate) fn value_popup(ui: &mut Ui, attribute: &Attribute, value: &mut Value) {
    ui.set_min_width(300.);
    let mut fields = Parameters::begin(ui);
    editor(
        ui,
        &mut fields,
        "Value",
        value,
        attribute.data_type,
        &attribute.settings,
    );
    fields.finish(ui);
}
