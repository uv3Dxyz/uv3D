use super::*;
use eframe::egui::{self, ComboBox, DragValue, Ui};

fn choice(ui: &mut Ui, label: &str, items: &[Field], selected: &mut usize) -> bool {
    let old = *selected;
    ComboBox::from_label(label)
        .selected_text(items.get(old).map_or("Select", |v| &v.name))
        .show_ui(ui, |ui| {
            for (i, s) in items.iter().enumerate() {
                ui.selectable_value(selected, i, format!("{} · {}", s.name, s.kind));
            }
        });
    old != *selected
}
fn number(ui: &mut Ui, value: &mut Value, integer: bool) {
    if integer {
        let mut v = value.as_i64().unwrap_or_default();
        if ui
            .add(DragValue::new(&mut v).range(i32::MIN..=i32::MAX))
            .changed()
        {
            *value = Value::from(v);
        }
    } else {
        let mut v = value.as_f64().unwrap_or_default();
        if ui
            .add(DragValue::new(&mut v).speed(0.01).max_decimals(5))
            .changed()
        {
            *value = Value::from(v);
        }
    }
}
fn field(ui: &mut Ui, f: &Field, map: &mut BTreeMap<String, Value>, label: &str) {
    if f.value.is_null() {
        ui.weak(label);
        return;
    }
    let mut value = map.get(&f.key).unwrap_or(&f.value).clone();
    let integer = matches!(f.kind.as_str(), "INT" | "INT_VECTOR");
    ui.horizontal_wrapped(|ui| {
        ui.label(label)
            .on_hover_text(format!("{} · {}", f.key, f.kind));
        if value != f.value && ui.small_button("Reset").clicked() {
            value = f.value.clone();
        }
        if f.options.is_empty() {
            match &mut value {
                Value::Bool(v) => {
                    ui.checkbox(v, "");
                }
                Value::Number(_) => number(ui, &mut value, integer),
                Value::String(s) => {
                    ui.add(egui::TextEdit::singleline(s).desired_width(160.));
                }
                Value::Array(values) => {
                    if f.kind == "RGBA" && values.len() == 4 {
                        let mut rgba =
                            std::array::from_fn(|i| values[i].as_f64().unwrap_or_default() as f32);
                        if ui.color_edit_button_rgba_unmultiplied(&mut rgba).changed() {
                            *values = rgba.map(Value::from).to_vec();
                        }
                    }
                    for v in values {
                        number(ui, v, integer);
                    }
                }
                Value::Null | Value::Object(_) => (),
            }
        } else {
            ComboBox::from_id_salt("option")
                .selected_text(value.as_str().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for s in &f.options {
                        ui.selectable_value(&mut value, Value::from(s.as_str()), s);
                    }
                });
        }
    });
    if value == f.value {
        map.remove(&f.key);
    } else {
        map.insert(f.key.clone(), value);
    }
}

fn data_picker(ui: &mut Ui, c: &mut Compositor, kind: &str) {
    let (label, extensions): (&str, &[&str]) = match kind {
        "CompositorNodeGroup"
        | "CompositorNodeMask"
        | "GeometryNodeInputObject"
        | "CompositorNodeSequencerStripInfo" => ("Blender library", &["blend"]),
        "CompositorNodeImage" => (
            "Image",
            &[
                "exr", "hdr", "png", "jpg", "jpeg", "webp", "bmp", "tga", "tif", "tiff", "jp2",
                "dpx",
            ],
        ),
        "CompositorNodeCryptomatteV2" => ("Cryptomatte EXR", &["exr"]),
        "CompositorNodeMovieClip"
        | "CompositorNodeMovieDistortion"
        | "CompositorNodeStabilize"
        | "CompositorNodeTrackPos"
        | "CompositorNodeKeyingScreen"
        | "CompositorNodePlaneTrackDeform" => (
            "Movie or tracking library",
            &[
                "blend", "mov", "mp4", "mkv", "avi", "webm", "mxf", "png", "exr", "jpg",
            ],
        ),
        "GeometryNodeInputFont" => ("Font", &["ttf", "otf", "ttc"]),
        "GeometryNodeImportText" => ("Text", &["txt", "csv", "json", "md"]),
        _ => return,
    };
    if ui.button(format!("Open {label}…")).clicked()
        && let Some(path) = rfd::FileDialog::new()
            .add_filter(label, extensions)
            .pick_file()
    {
        c.path = path;
    }
    if !c.path.as_os_str().is_empty() {
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Clear").clicked() {
                c.path.clear();
            }
            ui.weak(c.path.display().to_string());
        });
    }
    if c.path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("blend"))
    {
        ui.label(if kind == "CompositorNodeSequencerStripInfo" {
            "Scene"
        } else {
            "Data block"
        });
        ui.add(
            egui::TextEdit::singleline(&mut c.blender.as_mut().unwrap().datablock)
                .hint_text("Name or first in library"),
        );
        if kind == "CompositorNodeSequencerStripInfo" {
            ui.label("Strip");
            ui.add(
                egui::TextEdit::singleline(&mut c.blender.as_mut().unwrap().strip)
                    .hint_text("Name or active strip"),
            );
        }
    } else if kind == "CompositorNodeSequencerStripInfo" {
        ui.weak("Using the project frame range and identity transform");
    }
}

fn curves(ui: &mut Ui, p: &mut Parameters) {
    for (index, points) in p.curves.iter_mut().enumerate() {
        ui.collapsing(format!("Curve {}", index + 1), |ui| {
            let mut drop = None;
            let count = points.len();
            for (i, [x, y]) in points.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(x).prefix("X ").speed(0.01));
                    ui.add(DragValue::new(y).prefix("Y ").speed(0.01));
                    if count > 2 && ui.small_button("−").clicked() {
                        drop = Some(i);
                    }
                });
            }
            if let Some(i) = drop {
                points.remove(i);
            }
            if count < 128 && ui.small_button("Add Point").clicked() {
                let k = (count - 1) / 2;
                let [a, b] = points[k];
                let [x, y] = points[k + 1];
                points.push([(a + x) * 0.5, (b + y) * 0.5]);
            }
            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        });
    }
    if !p.ramp.is_empty() {
        let mut drop = None;
        let count = p.ramp.len();
        for (i, (position, color)) in p.ramp.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.color_edit_button_rgba_unmultiplied(color);
                ui.add(DragValue::new(position).speed(0.01).range(0.0..=1.));
                if count > 2 && ui.small_button("−").clicked() {
                    drop = Some(i);
                }
            });
        }
        if let Some(i) = drop {
            p.ramp.remove(i);
        }
        if count < 32 && ui.button("Add Color Stop").clicked() {
            p.ramp.push((0.5, [0.5, 0.5, 0.5, 1.]));
        }
        p.ramp.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
}

pub(in crate::render) fn properties(
    ui: &mut Ui,
    g: &mut Graph,
    id: NodeId,
    fields: &mut crate::ui::Parameters,
) {
    let n = g.get(id).unwrap();
    let Kind::Compositor(c) = &n.kind else {
        return;
    };
    let Some(entry) = c.op.backend() else {
        return;
    };
    let spec = entry.spec();
    ui.strong(format!("Blender 5.3   ·   {}", spec.category))
        .on_hover_text(entry.identifier());
    if !c.op.bridge() {
        return;
    }
    ui.weak("Evaluated in background Blender");
    let sources: Vec<_> = n
        .inputs
        .iter()
        .map(|link| {
            link.and_then(|id| g.get(id)).map(|source| {
                let output = if let Kind::Compositor(c) = &source.kind {
                    c.op.backend().zip(c.blender.as_ref().map(|p| p.output))
                } else {
                    None
                };
                (source.name.clone(), output)
            })
        })
        .collect();
    let Kind::Compositor(c) = &mut g.get_mut(id).unwrap().kind else {
        return;
    };
    data_picker(ui, c, &spec.id);
    let channels: Vec<_> = c.op.blender_channels().collect();
    let mut scalar = |ui: &mut Ui, slot: usize| {
        let Some((index, &(_, name, default))) = channels
            .iter()
            .enumerate()
            .find(|(_, channel)| channel.0 == slot)
        else {
            return false;
        };
        fields.property_number(
            ui,
            name,
            &mut c.scalar_inputs[index],
            default,
            f32::MIN..=f32::MAX,
            (0.01, 3, ""),
        );
        true
    };
    let params = c.blender.as_mut().unwrap();
    if spec.outputs.len() > 1 {
        choice(ui, "Output", &spec.outputs, &mut params.output);
    }
    for f in &spec.settings {
        if spec.id == "CompositorNodeCryptomatteV2" && f.key == "source" {
            continue;
        }
        ui.push_id(("setting", &f.key), |ui| {
            field(ui, f, &mut params.settings, &f.name)
        });
    }
    if spec.constant {
        for (i, f) in spec.outputs.iter().enumerate() {
            if scalar(ui, i) {
                continue;
            }
            ui.push_id(("out", &f.key), |ui| {
                field(ui, f, &mut params.outputs, &f.name)
            });
        }
    }
    curves(ui, params);
    if !spec.inputs.is_empty() {
        ui.separator();
        ui.strong("Inputs");
    }
    for (slot, f) in spec.inputs.iter().enumerate() {
        ui.push_id(("socket", slot), |ui| {
            let name = if spec.inputs.iter().filter(|s| s.name == f.name).count() > 1 {
                &f.key
            } else {
                &f.name
            };
            let label = format!("{} · {name}", slot + 1);
            if let Some((source, options)) = &sources[slot] {
                ui.label(format!("{label}  ←  {source}"));
                if let Some((up, default)) = options
                    && up.spec().outputs.len() > 1
                {
                    let mut selected = params.links.get(&slot).copied().unwrap_or(*default);
                    if choice(ui, "Source output", &up.spec().outputs, &mut selected) {
                        params.links.insert(slot, selected);
                    }
                    if params.links.contains_key(&slot)
                        && ui.small_button("Follow source").clicked()
                    {
                        params.links.remove(&slot);
                    }
                }
            } else if !scalar(ui, slot) {
                field(ui, f, &mut params.inputs, &label);
            }
        });
    }
}
