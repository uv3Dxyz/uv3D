use super::*;

impl Editor {
    pub(super) fn inspect(&mut self, ui: &mut Ui, tree: &mut Tree) -> bool {
        let Some(index) = self.active() else {
            ui.weak("Select a material node to edit its inputs.");
            return false;
        };
        properties::compact(ui);
        let spec = tree.nodes[index].spec();
        let mut delete = false;
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
            icon(&spec.category).draw(ui.painter(), r.center(), 17., accent(&spec.category));
            let title = match (self.path.is_empty(), index) {
                (false, 0) => "Group Input",
                (false, 1) => "Group Output",
                _ => &spec.name,
            };
            ui.strong(title);
            ui.weak(&spec.category);
            if (self.path.is_empty() || index > 1)
                && ui
                    .small_button(if self.selected.len() > 1 {
                        "Delete selection"
                    } else {
                        "Delete"
                    })
                    .clicked()
            {
                delete = true;
            }
        });
        ui.separator();
        if interfaces::output(&spec.id)
            && ui
                .selectable_label(tree.nodes[index].active, "Preview output")
                .clicked()
        {
            for (i, node) in tree.nodes.iter_mut().enumerate() {
                node.active = i == index;
            }
        }
        if let Some(result) = native::text_result(tree, index) {
            ui.add(Label::new(RichText::new(result).small().color(MINT)).wrap());
        }
        if spec.id != "NodeFrame" && tree.nodes.iter().any(|n| n.id == "NodeFrame") {
            let mut parent = tree.nodes[index].frame;
            ComboBox::from_id_salt(("node frame", index))
                .selected_text(parent.map_or("No frame", |i| tree.nodes[i].text.as_str()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut parent, None, "No frame");
                    for (i, node) in tree
                        .nodes
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| n.id == "NodeFrame")
                    {
                        ui.selectable_value(&mut parent, Some(i), &node.text);
                    }
                });
            tree.nodes[index].frame = parent;
        }
        let node = &mut tree.nodes[index];
        ScrollArea::vertical()
            .id_salt(("settings", &self.path, index))
            .auto_shrink([false, false])
            .show(ui, |ui| self.fields(ui, node, index, &tree.links));
        delete
    }

    fn fields(&mut self, ui: &mut Ui, node: &mut Shader, index: usize, links: &[Link]) {
        let spec = node.spec();
        match node.id.as_str() {
            "ShaderNodeGroup" => {
                if ui
                    .add_enabled(self.path.len() < 8, Button::new("Open group"))
                    .clicked()
                {
                    node.group.get_or_insert_with(|| Box::new(Tree::group()));
                    self.enter = Some(index);
                }
                ui.weak("Connect Group Input through the inner graph to Group Output.");
            }
            "ShaderNodeScript" => {
                ui.label("Surface expression");
                if ui.button("Import expression…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Expression", &["osl", "txt"])
                        .pick_file()
                {
                    match std::fs::read_to_string(path) {
                        Ok(s) if s.len() <= 65536 => node.text = s,
                        _ => self.warning = Some("Choose a UTF-8 expression up to 64 KiB".into()),
                    }
                }
                ui.add(
                    TextEdit::multiline(&mut node.text)
                        .code_editor()
                        .desired_rows(5)
                        .char_limit(16000),
                );
                ui.weak("Use Input, P, N, I, u, v and time. Supports arithmetic, color, noise, sin, mix and clamp. Full OSL programs are unavailable.");
            }
            "NodeFrame" => {
                ui.label("Frame name");
                ui.add(TextEdit::singleline(&mut node.text).char_limit(32));
            }
            "ShaderNodeOutputAOV" => {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut node.text, String::new(), "Auto");
                    ui.selectable_value(&mut node.text, "Value".into(), "Value");
                });
            }
            "GeometryNodeRepeatInput" | "GeometryNodeRepeatOutput" => {
                ui.weak("Initial passes to Value. Wire the loop body into Repeat Output. Use 0–64 iterations.");
            }
            "NodeClosureInput" | "NodeClosureOutput" | "NodeEvaluateClosure" => {
                ui.weak("Wire Argument through the graph into Result. Connect Closure to Evaluate Closure.");
            }
            "ShaderNodeAttribute" => {
                ui.weak("Use a graph attribute name or position, normal, UVMap, generated, color or index.");
            }
            "ShaderNodeVolumeInfo" => {
                ui.weak("Reads named mesh attributes color, density, flame and temperature.");
            }
            "ShaderNodeParticleInfo"
            | "ShaderNodePointInfo"
            | "ShaderNodeHairInfo"
            | "ShaderNodeUVAlongStroke"
            | "ShaderNodeBsdfRayPortal"
            | "ShaderNodeRaycast"
            | "ShaderNodeBevel" => {
                ui.weak(native::usage(spec));
            }
            "ShaderNodeTexIES" => {
                ui.weak("LM-63 Type C · TILT=NONE · normalized intensity");
            }
            _ => {}
        }
        if matches!(
            node.id.as_str(),
            "ShaderNodeTexImage" | "ShaderNodeTexEnvironment" | "ShaderNodeTexIES"
        ) {
            if let Some(path) = &node.image {
                ui.add(
                    Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate(),
                )
                .on_hover_text(path.display().to_string());
            }
            let ies = node.id == "ShaderNodeTexIES";
            ui.horizontal(|ui| {
                if ui
                    .button(if ies { "Open IES…" } else { "Open image…" })
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    node.tiled = !ies && renderer::texture::tile_number(&path).is_some();
                    node.image = Some(path);
                }
                if ui.button("Clear").clicked() {
                    node.image = None;
                    node.tiled = false;
                }
                if !ies
                    && let Some(path) = &node.image
                    && ui.button("Reload").clicked()
                {
                    native::reload(ui.ctx(), path, node.tiled);
                }
            });
            if !ies {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut node.tiled, "UDIM set");
                    ui.checkbox(&mut node.non_color, "Non-Color");
                });
            }
            ui.separator();
        }
        if !node.ramp.is_empty() {
            ramp(ui, &mut node.ramp, &mut node.interpolation);
        }
        let channels = curve_channels(&node.id);
        for (i, points) in node.curves.iter_mut().enumerate() {
            CollapsingHeader::new(format!("{} curve", channels[i]))
                .default_open(i == channels.len() - 1)
                .show(ui, |ui| {
                    curve(ui, points, if channels.len() == 3 { -1. } else { 0. });
                });
        }
        let mut fields = Parameters::begin(ui);
        for prop in &spec.settings {
            let mut value = node.settings.get(&prop.key).unwrap_or(&prop.value).clone();
            ui.push_id(&prop.key, |ui| {
                if prop.choices.is_empty() {
                    control(ui, &mut fields, &prop.name, "", &mut value, &prop.value);
                } else {
                    let rect = property_field(ui, &prop.name);
                    if reset_requested(ui, rect) {
                        value = prop.value.clone();
                    }
                    let name = &prop.choices[value.as_str().unwrap()];
                    let response = ui.place(rect, Button::new(name).truncate());
                    Popup::menu(&response).show(|ui| {
                        ScrollArea::vertical().max_height(344.).show(ui, |ui| {
                            for (key, name) in &prop.choices {
                                if ui
                                    .selectable_value(&mut value, Value::String(key.clone()), name)
                                    .clicked()
                                {
                                    ui.close();
                                }
                            }
                        });
                    });
                }
            });
            if value == prop.value {
                node.settings.remove(&prop.key);
            } else {
                node.settings.insert(prop.key.clone(), value);
            }
        }
        ui.separator();
        if spec.inputs.len() + spec.outputs.len() > 0
            && ui.checkbox(&mut self.expand, "Show all sockets").changed()
        {
            self.views.clear();
        }
        for (output, list) in [(true, &spec.outputs), (false, &spec.inputs)] {
            for (slot, s) in list.iter().enumerate() {
                if s.value.is_null() || (!self.expand && !node.visible(slot, output)) {
                    continue;
                }
                if !output
                    && let Some(link) = links.iter().find(|l| l.to == index && l.input == s.key)
                {
                    let r = property_field(ui, &s.name);
                    ui.place(
                        r,
                        Label::new(RichText::new(format!("Linked · {}", link.output)).color(MINT))
                            .truncate(),
                    );
                    continue;
                }
                let data = if output {
                    &mut node.outputs
                } else {
                    &mut node.inputs
                };
                let mut value = data.get(&s.key).unwrap_or(&s.value).clone();
                ui.push_id((output, slot), |ui| {
                    if s.kind == "MENU" {
                        let choices: &[&str] = match s.key.as_str() {
                            "Operation" => {
                                &["Equal", "Not equal", "Contains", "Starts with", "Ends with"]
                            }
                            "Mode" => &["First", "Last"],
                            "Case" => &["Uppercase", "Lowercase", "Title"],
                            _ => &["Item 0", "Item 1"],
                        };
                        let current = value.as_u64().unwrap_or_default() as usize;
                        ComboBox::from_label(&s.name)
                            .selected_text(*choices.get(current).unwrap_or(&choices[0]))
                            .show_ui(ui, |ui| {
                                for (i, &item) in choices.iter().enumerate() {
                                    ui.selectable_value(&mut value, json!(i), item);
                                }
                            });
                        return;
                    }
                    control(ui, &mut fields, &s.name, &s.kind, &mut value, &s.value)
                });
                if value == s.value {
                    data.remove(&s.key);
                } else {
                    data.insert(s.key.clone(), value);
                }
            }
        }
        fields.finish(ui);
    }
}

// Long Blender socket names need a full line in a narrow properties pane.
fn stacked(ui: &Ui, name: &str) -> bool {
    ui.available_width() < 240.
        || name.chars().count() as f32 * 7. + 24. > (ui.available_width() * 0.43).max(125.)
}

fn property_field(ui: &mut Ui, name: &str) -> Rect {
    if stacked(ui, name) {
        ui.label(name);
        ui.allocate_space(vec2(ui.available_width(), 21.)).1
    } else {
        properties::property(ui, name)
    }
}

fn number<T: emath::Numeric + std::fmt::Display>(
    ui: &mut Ui,
    fields: &mut Parameters,
    name: &str,
    v: &mut T,
    default: T,
    range: std::ops::RangeInclusive<T>,
) {
    let format = if T::INTEGRAL {
        (0.5, 0, "")
    } else {
        (0.01, 4, "")
    };
    if stacked(ui, name) {
        let field = property_field(ui, name);
        fields.number(ui, field, v, default, range, format);
    } else {
        fields.property_number(ui, name, v, default, range, format);
    }
}

fn control(
    ui: &mut Ui,
    fields: &mut Parameters,
    name: &str,
    kind: &str,
    value: &mut Value,
    default: &Value,
) {
    match value {
        Value::Bool(v) => {
            if stacked(ui, name) {
                ui.checkbox(v, name);
            } else {
                properties::property_toggle(ui, name, v, default.as_bool().unwrap_or_default());
            }
        }
        Value::String(v) => {
            ui.label(name);
            ui.text_edit_singleline(v);
        }
        Value::Number(n) => {
            if let Some(mut i) = n.as_i64() {
                let old = i;
                number(
                    ui,
                    fields,
                    name,
                    &mut i,
                    default.as_i64().unwrap_or_default(),
                    i32::MIN as i64..=i32::MAX as i64,
                );
                if old != i {
                    *n = i.into();
                }
            } else {
                let mut f = n.as_f64().unwrap();
                let old = f;
                let range = if matches!(name, "Metallic" | "Roughness" | "Alpha" | "Factor")
                    && (0.0..=1.0).contains(&f)
                {
                    0.0..=1.
                } else {
                    f64::MIN..=f64::MAX
                };
                number(
                    ui,
                    fields,
                    name,
                    &mut f,
                    default.as_f64().unwrap_or_default(),
                    range,
                );
                if f != old
                    && let Some(number) = serde_json::Number::from_f64(f)
                {
                    *n = number;
                }
            }
        }
        Value::Array(values) => {
            if kind == "RGBA" && values.len() == 4 {
                let mut c = std::array::from_fn(|i| values[i].as_f64().unwrap() as f32);
                let field = property_field(ui, name);
                let mut picker = ui.new_child(UiBuilder::new().max_rect(field));
                picker.spacing_mut().interact_size = field.size();
                if picker.color_edit_button_rgba_unmultiplied(&mut c).changed() {
                    *value = json!(c);
                } else if reset_requested(ui, field) {
                    *value = default.clone();
                }
            } else {
                ui.label(name);
                ui.horizontal_wrapped(|ui| {
                    for v in values {
                        let mut f = v.as_f64().unwrap();
                        if ui.add(DragValue::new(&mut f).speed(0.01)).changed() {
                            *v = json!(f);
                        }
                    }
                });
            }
        }
        Value::Null | Value::Object(_) => {}
    }
}

fn curve(ui: &mut Ui, points: &mut Vec<[f32; 2]>, min: f32) {
    let (plot, click) = ui.allocate_exact_size(vec2(ui.available_width(), 118.), Sense::click());
    let p = ui.painter();
    p.rect_filled(plot, 5, CANVAS);
    let at = |[x, y]: [f32; 2]| {
        plot.left_bottom() + vec2((x - min) * plot.width(), -(y - min) * plot.height()) / (1. - min)
    };
    for pair in points.windows(2) {
        p.line_segment([at(pair[0]), at(pair[1])], Stroke::new(1.5, PURPLE));
    }
    for &point in points.iter() {
        p.circle_filled(at(point), 3.5, TEXT);
    }
    if click.clicked()
        && points.len() < 64
        && let Some(cursor) = click.interact_pointer_pos()
    {
        let x = min + (cursor.x - plot.left()) / plot.width() * (1. - min);
        let y = min + (plot.bottom() - cursor.y) / plot.height() * (1. - min);
        let j = points.partition_point(|p| p[0] < x);
        if j > 0 && j < points.len() && x > points[j - 1][0] + 0.001 && x < points[j][0] - 0.001 {
            points.insert(j, [x, y]);
        }
    }
    ui.weak("Click the graph to add a control point.");
    let mut remove = None;
    for i in 0..points.len() {
        ui.horizontal(|ui| {
            let ends = i == 0 || i == points.len() - 1;
            let range = if ends {
                min..=1.
            } else {
                points[i - 1][0] + 0.001..=points[i + 1][0] - 0.001
            };
            ui.add_enabled(
                !ends,
                DragValue::new(&mut points[i][0])
                    .range(range)
                    .speed(0.005)
                    .prefix("X  "),
            );
            ui.add(
                DragValue::new(&mut points[i][1])
                    .range(min..=1.)
                    .speed(0.005)
                    .prefix("Y  "),
            );
            if !ends && ui.small_button("×").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        points.remove(i);
    }
}

pub(super) fn gradient(
    p: &Painter,
    rect: Rect,
    stops: &[(f32, [f32; 4])],
    interpolation: Interpolation,
) {
    let mut sorted = stops.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let width = rect.width().ceil() as usize;
    for i in 0..width {
        let x = i as f32 / width as f32;
        let [r, g, b, alpha] = crate::material::ramp_color(&sorted, interpolation, x);
        let color = Color32::from(Rgba::from_rgba_unmultiplied(r, g, b, alpha));
        p.rect_filled(
            Rect::from_min_size(rect.min + vec2(i as f32, 0.), vec2(1., rect.height())),
            0,
            color,
        );
    }
}

fn ramp(ui: &mut Ui, stops: &mut Vec<(f32, [f32; 4])>, interpolation: &mut Interpolation) {
    let mut remove = None;
    let count = stops.len();
    ui.strong("Color stops");
    ComboBox::from_id_salt("interpolation")
        .selected_text(format!("{interpolation:?}"))
        .show_ui(ui, |ui| {
            for mode in [
                Interpolation::Linear,
                Interpolation::Constant,
                Interpolation::Ease,
                Interpolation::Cardinal,
                Interpolation::BSpline,
            ] {
                ui.selectable_value(interpolation, mode, format!("{mode:?}"));
            }
        });
    let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
    gradient(ui.painter(), band, stops, *interpolation);
    for (i, (position, color)) in stops.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.color_edit_button_rgba_unmultiplied(color);
            ui.add(
                DragValue::new(position)
                    .speed(0.005)
                    .range(0.0..=1.)
                    .prefix("Position  "),
            );
            if count > 2 && ui.small_button("×").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        stops.remove(i);
    }
    if count < 32 && ui.button("Add stop").clicked() {
        stops.push((0.5, [0.5, 0.5, 0.5, 1.]));
    }
}
