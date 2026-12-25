use crate::{Graph, NodeId};
use eframe::egui::{CollapsingHeader, Color32, ComboBox, Context, DragValue, Id, Ui};
use uv3d::parameters::{ParameterRef, Value};

fn display(v: &Value) -> String {
    match v {
        Value::Float(x) => format!("{x:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned(),
        Value::Integer(x) => x.to_string(),
        Value::Bool(x) => x.to_string(),
        Value::Color([r, g, b]) => format!("#{r:02X}{g:02X}{b:02X}"),
        Value::Vector(v) => format!("{v:?}"),
        Value::Choice(s) | Value::Text(s) => s.clone(),
    }
}

fn request_id(node: NodeId) -> Id {
    Id::unique(("inspect parameter", node))
}

pub(crate) fn inspect_link(ctx: &Context, node: NodeId, key: &str) {
    ctx.data_mut(|d| d.insert_temp(request_id(node), key.to_owned()));
}

pub(crate) fn edit_base(ui: &mut Ui, field: &super::Field, base: &mut Value) {
    let number = |ui: &mut Ui, x: &mut f32| {
        let [lo, hi] = field
            .spec
            .limits
            .unwrap_or([f32::MIN.into(), f32::MAX.into()]);
        ui.add(DragValue::new(x).range(lo..=hi).speed(0.01));
    };
    match base {
        Value::Float(x) => number(ui, x),
        Value::Integer(x) => {
            let [lo, hi] = field
                .spec
                .limits
                .unwrap_or([i64::MIN as f64, i64::MAX as f64]);
            ui.add(DragValue::new(x).range(lo..=hi));
        }
        Value::Color(rgb) => {
            ui.color_edit_button_srgb(rgb);
        }
        Value::Bool(v) => {
            ui.checkbox(v, "");
        }
        Value::Choice(s) => {
            ComboBox::from_id_salt("base choice")
                .selected_text(s.clone())
                .show_ui(ui, |ui| {
                    for name in &field.spec.choices {
                        ui.selectable_value(s, name.clone(), name);
                    }
                });
        }
        Value::Text(s) => {
            ui.text_edit_singleline(s);
        }
        Value::Vector(v) => {
            for x in v {
                number(ui, x);
            }
        }
    }
}

pub(crate) fn show(ui: &mut Ui, graph: &mut Graph, current: NodeId) {
    let Some(node) = graph.get(current) else {
        return;
    };
    let fields = node.parameter_fields();
    if fields.is_empty() {
        return;
    }
    let count = node.bindings.len();
    let request = ui.data_mut(|d| d.remove_temp::<String>(request_id(current)));
    let first_link = fields
        .iter()
        .position(|f| node.bindings.contains_key(&f.spec.key));
    let title = if count == 0 {
        "Parameters".to_string()
    } else {
        format!("Parameters  ·  {count} linked")
    };
    CollapsingHeader::new(title)
        .id_salt(("parameters", current))
        .open(request.as_ref().map(|_| true))
        .show(ui, |ui| {
            let id = ui.scope_id().with(("parameter", current));
            let selected = request
                .clone()
                .or_else(|| ui.data(|d| d.get_temp::<String>(id)));
            let mut index = fields
                .iter()
                .position(|f| Some(&f.spec.key) == selected.as_ref())
                .or(first_link)
                .unwrap_or_default();
            ComboBox::from_id_salt(id)
                .width(ui.available_width())
                .show_index(ui, &mut index, fields.len(), |i| &fields[i].spec.label);
            let field = &fields[index];
            let key = &field.spec.key;
            ui.data_mut(|d| d.insert_temp(id, key.clone()));
            let target = ParameterRef::new(current, key);
            let reference = target.to_string();
            let input = graph.input(&target);
            let driver = input.and_then(|i| i.driver());
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&reference);
                if ui.small_button("Copy ID").clicked() {
                    ui.ctx().copy_text(reference.clone());
                }
                if field.spec.linkable
                    && field.value.channels() > 0
                    && ui
                        .small_button(if driver.is_some() {
                            "Edit Driver"
                        } else {
                            "Add Driver"
                        })
                        .clicked()
                {
                    crate::driver_editor::request(ui.ctx(), current, key);
                }
            });
            let node = graph.get(current).unwrap();
            let base = node.base_parameter(field);
            let animated = node
                .track_value(&field.spec, Some(graph.timeline.frame))
                .unwrap_or_else(|| base.clone());
            if let Some(d) = driver {
                if d.muted {
                    ui.weak("Driver muted");
                }
                ui.monospace(&d.expression);
                if let Some(message) = graph.parameter_cache.driver_error(&target) {
                    ui.colored_label(Color32::LIGHT_RED, message);
                }
            } else if field.spec.linkable {
                let source = input.and_then(|i| i.source().cloned());
                let mut next = source.clone();
                let own = "Use own value";
                let label = source.as_ref().and_then(|id| {
                    let n = graph.get(id.node)?;
                    let f = n
                        .parameter_fields()
                        .into_iter()
                        .find(|f| f.spec.key == id.key)?;
                    Some(format!("{} · {}", n.name, f.spec.label))
                });
                ui.label("Link from");
                ComboBox::from_id_salt(id.with("link"))
                    .width(ui.available_width())
                    .selected_text(label.as_deref().unwrap_or(own))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut next, None, own);
                        for n in &graph.nodes {
                            for f in n.parameter_fields() {
                                if !field.value.same_type(&f.value)
                                    || field.spec.choices != f.spec.choices
                                    || !f.spec.linkable
                                {
                                    continue;
                                }
                                let from = ParameterRef::new(n.id, &f.spec.key);
                                if from != target {
                                    ui.selectable_value(
                                        &mut next,
                                        Some(from),
                                        format!("{} · {}", n.name, f.spec.label),
                                    );
                                }
                            }
                        }
                    });
                let error = id.with(key);
                if next != source {
                    let message = graph
                        .bind_parameter(&target, next)
                        .err()
                        .map(|e| e.to_string());
                    ui.data_mut(|d| d.insert_temp(error, message));
                }
                if let Some(message) = ui.data(|d| d.get_temp::<Option<String>>(error)).flatten() {
                    ui.colored_label(Color32::LIGHT_RED, message);
                }
            }
            let mut edited = base.clone();
            ui.push_id(key, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Base");
                    edit_base(ui, field, &mut edited);
                })
            });
            for (name, value) in [("Animated", &animated), ("Evaluated", &field.value)] {
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.monospace(display(value));
                });
            }
            if ui
                .small_button(format!("Reset base to {}", display(&field.spec.default)))
                .clicked()
            {
                edited = field.spec.default.clone();
            }
            if edited != base {
                let _ = graph.set_parameter(&target, edited);
            }
            if request.is_some() {
                ui.scroll_to_cursor(Some(eframe::egui::Align::Max));
            }
        });
}
