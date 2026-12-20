use eframe::egui::*;
use std::ops::RangeInclusive;

use crate::{
    geometry::Primitive,
    graph::{AttributeType, Element, Graph, Kind, NodeId, Orientation},
    ui::*,
    viewport::{Mode, Objects},
};

// A selection change can remove the text edit before it reports lost_focus.
// Commit once after the panels run so a rename has one undo step.
#[derive(Default)]
pub struct Rename {
    draft: Option<(NodeId, String)>,
}

impl Rename {
    pub fn active(&self) -> bool {
        self.draft.is_some()
    }

    pub fn finish(&mut self, ctx: &Context, graph: &mut Graph, selected: &[NodeId]) {
        let Some((id, name)) = &self.draft else {
            return;
        };
        let cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        if !cancel
            && selected.last() == Some(id)
            && ctx.memory(|m| m.has_focus(Id::unique(("node name", *id))))
        {
            return;
        }
        if !cancel {
            graph.rename(*id, name);
        }
        self.draft = None;
        ctx.request_repaint();
    }
}

pub fn show(
    ui: &mut Ui,
    rect: Rect,
    graph: &mut Graph,
    selected: &mut Vec<NodeId>,
    objects: &mut Objects,
    rename: &mut Rename,
) {
    ui.painter().rect_filled(rect, 0, PANEL);
    let head = header(ui, rect, Icon::Sliders, "Node Properties");
    let Some(node) = selected.last().and_then(|&id| graph.get_mut(id)) else {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            if graph.nodes.is_empty() {
                "Add a node to edit its properties"
            } else {
                "Select a node to edit its properties"
            },
            FontId::proportional(14.),
            MUTED,
        );
        return;
    };
    let current = node.id;
    if selected.len() > 1 {
        right(
            ui.painter(),
            head.right_center() - vec2(48., 0.),
            format!("{} selected", selected.len()),
            13.,
            PURPLE,
        );
    }
    if node.mesh()
        && node.kind != Kind::JoinMesh
        && tool(
            ui,
            head.right_center() - vec2(23., 0.),
            Icon::Reset,
            "Reset node parameters",
            false,
        )
        .clicked()
    {
        node.kind = node.kind.reset();
    }
    let body = Rect::from_min_max(head.left_bottom(), rect.max);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("properties", current))
            .max_rect(body),
    );
    child.set_clip_rect(body);
    child.spacing_mut().item_spacing.y = 4.;
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let current_node = graph.get(current).unwrap();
            let mask_warning = if matches!(current_node.kind, Kind::Transform(_)) {
                graph.transform_mask(current_node).err()
            } else {
                None
            };
            let (icon, color, category) = current_node.kind.style();
            let row = line(ui, 48.);
            let at = row.left_center() + vec2(32., 2.);
            ui.painter().rect_filled(
                Rect::from_center_size(at, Vec2::splat(32.)),
                6,
                color.gamma_multiply(0.14),
            );
            icon.draw(ui.painter(), at, 21., color);
            let tag = right(
                ui.painter(),
                row.right_center() + vec2(-18., 2.),
                category,
                13.,
                MUTED,
            );

            let name_id = Id::unique(("node name", current));
            let mut name = rename
                .draft
                .as_ref()
                .filter(|(id, _)| *id == current)
                .map(|(_, draft)| draft.clone())
                .unwrap_or_else(|| current_node.name.clone());
            let field = Rect::from_min_max(
                pos2(at.x + 24., at.y - 14.),
                pos2(tag.left() - 8., at.y + 14.),
            );
            let response = ui
                .place(
                    field,
                    TextEdit::singleline(&mut name)
                        .id(name_id)
                        .font(FontId::proportional(16.))
                        .text_color(TEXT)
                        .frame(Frame::NONE)
                        .align(Align2::LEFT_CENTER)
                        .desired_width(field.width()),
                )
                .on_hover_text(format!(
                    "Rename {}  ·  {}",
                    current_node.kind.name(),
                    current_node.name
                ));
            if response.changed() {
                rename.draft = Some((current, name));
            }
            match &mut graph.get_mut(current).unwrap().kind {
                Kind::Source(Primitive::Cube { size }) => {
                    section(ui, "Geometry", |ui| distance(ui, "Size", size, 0.01..=50.));
                }
                Kind::Source(Primitive::Tube(shape)) => {
                    section(ui, "Geometry", |ui| {
                        distance(ui, "Radius", &mut shape.radius, 0.10..=5.);
                        distance(ui, "Tube radius", &mut shape.thickness, 0.02..=2.);
                        if shape.q > 0 {
                            distance(ui, "Depth", &mut shape.height, 0.1..=4.);
                        }
                    });
                    if shape.q > 0 {
                        section(ui, "Winding", |ui| {
                            integer(ui, "Turns (P)", &mut shape.p, 1..=12);
                            integer(ui, "Twists (Q)", &mut shape.q, 1..=16);
                        });
                    }
                    section(ui, "Resolution", |ui| {
                        integer(ui, "Path segments", &mut shape.segments, 16..=512);
                        integer(ui, "Radial segments", &mut shape.sides, 3..=64);
                    });
                }
                Kind::Transform(t) => {
                    let mut preview = objects.preview_transform(current);
                    let t = preview.as_mut().unwrap_or(t);
                    if let Some(message) = mask_warning {
                        ui.colored_label(PINK, message);
                    }
                    let edit = objects.editing(current);
                    let mut pivot_fields = |ui: &mut Ui| {
                        location(ui, "Pivot Location", &mut t.pivot);
                        rotation(ui, "Pivot Rotation", &mut t.pivot_rotation);
                    };
                    if edit {
                        pivot_fields(ui);
                    }
                    let rect = property(ui, "Orientation");
                    let response = ui.place(rect, Button::new(t.orientation.name()));
                    Popup::menu(&response).show(|ui| {
                        for space in [Orientation::Global, Orientation::Local] {
                            ui.selectable_value(&mut t.orientation, space, space.name());
                        }
                    });
                    location(ui, "Translation", &mut t.translation);
                    rotation(ui, "Rotation", &mut t.rotation);
                    section(ui, "Scale", |ui| {
                        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(&mut t.scale) {
                            number(ui, axis, value, -1000.0..=1000., 0.01, 3, "");
                        }
                    });
                    if !edit {
                        pivot_fields(ui);
                    }
                }
                Kind::Attribute(_) => selection_properties(ui, graph, current, selected, objects),
                Kind::SaveAttribute(_) | Kind::LoadAttribute(_) => {
                    file_properties(ui, graph, current, objects);
                    if graph.attribute(current).is_some() {
                        selection_properties(ui, graph, current, selected, objects);
                    }
                }
                Kind::Material(m) => {
                    section(ui, "Surface", |ui| {
                        let field = property(ui, "Base color");
                        let mut picker = ui.new_child(UiBuilder::new().max_rect(field));
                        picker.spacing_mut().interact_size = field.size();
                        picker.color_edit_button_srgb(&mut m.color);
                        for (name, value) in [
                            ("Roughness", &mut m.roughness),
                            ("Metallic", &mut m.metallic),
                        ] {
                            number(ui, name, value, 0.0..=1.0, 0.005, 2, "");
                        }
                        let field = property(ui, "Smooth shading");
                        let response = hit(ui, field, "smooth");
                        if response.clicked() {
                            m.smooth = !m.smooth;
                        }
                        let toggle = Rect::from_center_size(
                            field.left_center() + vec2(17., 0.),
                            vec2(34., 19.),
                        );
                        ui.painter()
                            .rect_filled(toggle, 10, if m.smooth { PURPLE } else { HOVER });
                        ui.painter().circle_filled(
                            toggle.center() + vec2(if m.smooth { 7. } else { -7. }, 0.),
                            6.,
                            TEXT,
                        );
                    });
                }
                Kind::JoinMesh => {
                    section(ui, "Joined mesh", |ui| {
                        let scene = graph.evaluate_node(current);
                        if !scene.parts.is_empty() {
                            let (v, t) = scene.counts();
                            for (name, value) in [
                                ("Meshes", scene.parts.len().to_string()),
                                ("Vertices", v.to_string()),
                                ("Triangles", t.to_string()),
                            ] {
                                let field = property(ui, name);
                                right(ui.painter(), field.right_center(), value, 14., TEXT);
                            }
                        } else {
                            let row = line(ui, 32.);
                            label(
                                ui.painter(),
                                row.left_center() + vec2(18., 0.),
                                "No mesh connected",
                                14.,
                                MUTED,
                            );
                        }
                    });
                }
            }
            section(ui, "Connections", |ui| {
                let current_node = graph.get(current).unwrap();
                let inputs = &current_node.inputs;
                let mut found = false;
                for other in &graph.nodes {
                    let name = match inputs.iter().position(|id| *id == Some(other.id)) {
                        Some(_) if matches!(current_node.kind, Kind::SaveAttribute(_)) => {
                            "Attribute".to_owned()
                        }
                        Some(_) if current_node.attribute() => "Mesh".to_owned(),
                        Some(i) if current_node.mask_input(i) => "Mask".to_owned(),
                        Some(_) if matches!(current_node.kind, Kind::Transform(_)) => {
                            "Geometry".to_owned()
                        }
                        Some(i) if inputs.len() > 1 => format!("Input {}", i + 1),
                        Some(_) => "Input".to_owned(),
                        None if other.inputs.contains(&Some(current)) => {
                            if current_node.attribute() {
                                "Mask output"
                            } else {
                                "Output"
                            }
                            .to_owned()
                        }
                        None => continue,
                    };
                    found = true;
                    let field = property(ui, &name);
                    let response = hit(ui, field, ("connected", other.id));
                    if response.clicked() {
                        *selected = vec![other.id];
                    }
                    let p = ui.painter();
                    p.rect_filled(field, 4, if response.hovered() { HOVER } else { FIELD });
                    let (icon, color, _) = other.kind.style();
                    icon.draw(p, field.left_center() + vec2(16., 0.), 15., color);
                    node_label(
                        p,
                        field.left_center() + vec2(31., 0.),
                        &other.name,
                        13.5,
                        field.width() - 54.,
                    );
                    Icon::Right.draw(p, field.right_center() - vec2(13., 0.), 13., MUTED);
                }
                if !found {
                    let row = line(ui, 30.);
                    label(
                        ui.painter(),
                        row.left_center() + vec2(18., 0.),
                        "No connections",
                        14.,
                        MUTED,
                    );
                }
            });
        });
}

fn file_properties(ui: &mut Ui, graph: &mut Graph, id: NodeId, objects: &mut Objects) {
    let node = graph.get(id).unwrap();
    let (saving, path) = match &node.kind {
        Kind::SaveAttribute(path) => (true, path.clone()),
        Kind::LoadAttribute(loaded) => (false, loaded.as_ref().map(|l| l.path.clone())),
        _ => return,
    };
    let input = node.inputs[0];
    section(ui, "Attribute file", |ui| {
        let mut suggested = String::new();
        let warning = if saving {
            match graph.save_source(id) {
                Err(message) => Some(message),
                Ok((source, data)) => {
                    suggested = format!("selection_{source}.json");
                    let scene = graph.attribute_preview(source);
                    let count: usize = scene
                        .parts
                        .iter()
                        .filter_map(|p| data.parts.get(&p.key))
                        .map(|p| p.elements.len())
                        .sum();
                    for (title, value) in [
                        ("Domain", data.domain.name().to_owned()),
                        ("Data type", format!("{:?}", data.data_type)),
                        ("Assigned", count.to_string()),
                    ] {
                        let field = property(ui, title);
                        right(ui.painter(), field.right_center(), value, 14., TEXT);
                    }
                    if scene.parts.is_empty() {
                        Some("Connect a mesh to the source attribute.".into())
                    } else if count == 0 && data.count() > 0 {
                        Some("No saved values match this mesh and resolution.".into())
                    } else {
                        if count < data.count() {
                            ui.colored_label(
                                MUTED,
                                "Only values on the current mesh will be saved.",
                            );
                        }
                        None
                    }
                }
            }
        } else if graph.attribute_preview(id).parts.is_empty() {
            Some("Connect a mesh to the green input.".to_owned())
        } else {
            None
        };
        if let Some(message) = &warning {
            ui.colored_label(MUTED, message);
        }
        if let Some(path) = &path {
            let field = property(ui, if saving { "Last saved" } else { "Loaded file" });
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            ui.place(field, Label::new(name).truncate())
                .on_hover_text(path.display().to_string());
        }
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.add_space(12.);
            let text = if saving {
                "Save JSON…"
            } else {
                "Load JSON…"
            };
            if ui
                .add_enabled(warning.is_none(), Button::new(text))
                .clicked()
            {
                let mut dialog = rfd::FileDialog::new()
                    .set_title(if saving {
                        "Save Attribute"
                    } else {
                        "Load Attribute"
                    })
                    .add_filter("uv3D attribute", &["json"]);
                if let Some(dir) = path.as_ref().and_then(|p| p.parent()) {
                    dialog = dialog.set_directory(dir);
                }
                chosen = if saving {
                    let name = path
                        .as_ref()
                        .and_then(|p| p.file_name()?.to_str())
                        .unwrap_or(&suggested);
                    dialog.set_file_name(name).save_file()
                } else {
                    dialog.pick_file()
                };
            }
            if !saving
                && path.is_some()
                && ui
                    .add_enabled(warning.is_none(), Button::new("Reload"))
                    .on_hover_text(
                        "Replace edits with values from the loaded file. Ctrl+Z undoes the reload.",
                    )
                    .clicked()
            {
                chosen = path.clone();
            }
        });
        let status_id = ui.make_persistent_id(("attribute file status", id, input, saving));
        if let Some(chosen) = chosen {
            let result = if saving {
                graph.save_attribute(id, &chosen)
            } else {
                graph.load_attribute(id, &chosen)
            };
            match result {
                Ok(_) => {
                    objects.retain(graph);
                    ui.data_mut(|d| d.remove::<String>(status_id));
                }
                Err(message) => {
                    ui.data_mut(|d| d.insert_temp(status_id, message));
                }
            }
            ui.ctx().request_repaint();
        }
        if warning.is_none()
            && let Some(message) = ui.data_mut(|d| d.get_temp::<String>(status_id))
        {
            ui.colored_label(PINK, message);
        }
    });
}

fn selection_properties(
    ui: &mut Ui,
    graph: &mut Graph,
    current: NodeId,
    selected: &mut Vec<NodeId>,
    objects: &mut Objects,
) {
    let input = graph.get(current).unwrap().inputs[0];
    let mut scene = graph.attribute_preview(current);
    let available = !scene.parts.is_empty();
    section(ui, "Selection attribute", |ui| {
        let mut mode = objects.mode(current);
        ui.horizontal(|ui| {
            ui.add_space(12.);
            for option in [Mode::Edit, Mode::Paint] {
                if ui
                    .add_enabled(available, Button::selectable(mode == option, option.name()))
                    .on_disabled_hover_text("Connect a mesh to the green input.")
                    .clicked()
                {
                    mode = option;
                    objects.set_mode(graph, current, mode);
                }
            }
            if mode != Mode::Object && ui.button("Done").clicked() {
                mode = Mode::Object;
                objects.set_mode(graph, current, mode);
            }
        });
        if input.is_none() {
            ui.colored_label(MUTED, "Connect a mesh to the green input.");
        } else if !available {
            ui.colored_label(MUTED, "The input has no mesh elements.");
        }
        let attribute = graph.attribute(current).unwrap();
        let field = property(ui, "Domain");
        if attribute.parts.is_empty() {
            let response = ui.place(field, Button::new(attribute.domain.name()));
            Icon::Down.draw(
                ui.painter(),
                field.right_center() - vec2(13., 0.),
                14.,
                MUTED,
            );
            let mut domain = attribute.domain;
            Popup::menu(&response).show(|ui| {
                for d in [Element::Vertex, Element::Edge, Element::Face] {
                    ui.selectable_value(&mut domain, d, d.name());
                }
            });
            if domain != attribute.domain {
                objects.switch(graph, &scene, current, domain);
            }
        } else {
            right(
                ui.painter(),
                field.right_center(),
                attribute.domain.name(),
                14.,
                TEXT,
            );
            ui.interact(field, ui.scope_id().with("domain"), Sense::hover())
                .on_hover_text("Clear all values before changing the domain.");
        }
        let attribute = graph.attribute_mut(current).unwrap();
        let field = property(ui, "Data type");
        let response = ui.place(
            field,
            Button::new(match attribute.data_type {
                AttributeType::Boolean => "Boolean",
                AttributeType::Float => "Float",
            }),
        );
        let mut data_type = attribute.data_type;
        Icon::Down.draw(
            ui.painter(),
            field.right_center() - vec2(13., 0.),
            14.,
            MUTED,
        );
        Popup::menu(&response).show(|ui| {
            ui.selectable_value(&mut data_type, AttributeType::Boolean, "Boolean")
                .on_hover_text("All nonzero values become true");
            ui.selectable_value(&mut data_type, AttributeType::Float, "Float")
                .on_hover_text("Weights from 0 to 1");
        });
        if data_type != attribute.data_type {
            attribute.set_type(data_type);
        }
        if mode != Mode::Object && available {
            let brush = objects.brushes.entry(current).or_default();
            let value_label = if mode == Mode::Paint {
                let field = property(ui, "Brush");
                let response = ui.place(field, Button::new(brush.kind.name()));
                Icon::Down.draw(
                    ui.painter(),
                    field.right_center() - vec2(13., 0.),
                    14.,
                    MUTED,
                );
                Popup::menu(&response).show(|ui| brush.kind.choose(ui));
                brush.kind.value_label(data_type)
            } else {
                Some("Value")
            };
            match (data_type, value_label) {
                (AttributeType::Boolean, Some(title)) => {
                    let field = property(ui, title);
                    let mid = field.center().x;
                    let mut left = field;
                    left.set_right(mid - 2.);
                    let mut right = field;
                    right.set_left(mid + 2.);
                    if ui
                        .place(left, Button::selectable(brush.boolean, "True"))
                        .clicked()
                    {
                        brush.boolean = true;
                    }
                    if ui
                        .place(right, Button::selectable(!brush.boolean, "False"))
                        .clicked()
                    {
                        brush.boolean = false;
                    }
                }
                (AttributeType::Float, Some(title)) => {
                    number(ui, title, &mut brush.weight, 0.0..=1., 0.005, 3, "")
                }
                (_, None) => {}
            }
            if mode == Mode::Paint {
                number(ui, "Radius", &mut brush.radius, 2.0..=300., 1., 0, " px");
                number(ui, "Strength", &mut brush.strength, 0.0..=1., 0.005, 2, "");
                let field = property(ui, "Symmetry");
                brush.symmetry_buttons(ui, field);
                let field = property(ui, "Falloff");
                brush.falloff.button(ui, field, data_type);
            } else {
                let value = brush.value(data_type);
                let enabled = objects.can_capture(&scene, current);
                ui.horizontal(|ui| {
                    ui.add_space(12.);
                    if ui
                        .add_enabled(enabled, Button::new("Assign"))
                        .on_hover_text("Assign the value to selected elements  (Enter)")
                        .clicked()
                    {
                        objects.assign(graph, &scene, current, value);
                    }
                    if ui
                        .add_enabled(enabled, Button::new("Remove"))
                        .on_hover_text("Reset selected elements to the default  (Delete)")
                        .clicked()
                    {
                        objects.assign(graph, &scene, current, 0.);
                    }
                });
            }
        }
        let attribute = graph.attribute(current).unwrap();
        let field = property(ui, "Assigned");
        let mut clear = field;
        clear.set_left(field.right() - 78.);
        right(
            ui.painter(),
            clear.left_center() - vec2(12., 0.),
            attribute.count(),
            14.,
            TEXT,
        );
        if ui
            .add_enabled_ui(!attribute.parts.is_empty(), |ui| {
                ui.place(clear, Button::new("Clear all"))
            })
            .inner
            .on_hover_text("Reset all saved values, including other mesh resolutions")
            .clicked()
        {
            graph.attribute_mut(current).unwrap().parts.clear();
        }
    });
    let attribute = graph.attribute(current).unwrap();
    let mut captured = None;
    section(ui, "Saved values", |ui| {
        let vertices = attribute
            .parts
            .values()
            .map(|p| p.vertices.len())
            .sum::<usize>();
        let islands = attribute
            .parts
            .values()
            .map(|p| p.islands.len())
            .sum::<usize>();
        for (title, value) in [
            (
                "Default",
                if attribute.data_type == AttributeType::Boolean {
                    "False"
                } else {
                    "0.0"
                }
                .to_owned(),
            ),
            ("Masked vertices", vertices.to_string()),
        ] {
            let field = property(ui, title);
            right(ui.painter(), field.right_center(), value, 14., TEXT);
        }
        if islands > 0 {
            let field = property(ui, "Individual origins");
            right(ui.painter(), field.right_center(), islands, 14., TEXT);
        }
        let Some(input) = input else { return };
        for part in &mut scene.parts {
            part.owner = input;
        }
        let empty = attribute.parts.is_empty();
        let matches = scene
            .parts
            .iter()
            .any(|part| attribute.parts.contains_key(&part.key));
        if !matches && !empty {
            ui.colored_label(PINK, "Saved selection does not match the input mesh.");
        }
        ui.horizontal(|ui| {
            ui.add_space(12.);
            if ui
                .button(if matches {
                    "Show selection"
                } else {
                    "Edit mesh"
                })
                .clicked()
            {
                if matches {
                    objects.show_selection(input, attribute);
                } else if !objects.editing(input) {
                    objects.toggle(input);
                }
                *selected = vec![input];
            }
            if ui
                .add_enabled(
                    objects.can_capture(&scene, input),
                    Button::new("Capture selection"),
                )
                .on_hover_text("Replace the saved mask with the input mesh's Edit Mode selection")
                .on_disabled_hover_text("Select elements on the input mesh in Edit Mode first")
                .clicked()
            {
                let mut replacement =
                    objects.capture(&scene, input, attribute.individual_pivot.is_some());
                replacement.data_type = attribute.data_type;
                captured = Some(replacement);
            }
        });
    });
    if let Some(attribute) = captured {
        *graph.attribute_mut(current).unwrap() = attribute;
        objects.retain(graph);
    }
}

fn line(ui: &mut Ui, height: f32) -> Rect {
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), height));
    r
}

fn section(ui: &mut Ui, name: &str, body: impl FnOnce(&mut Ui)) {
    let r = line(ui, 25.);
    let response = hit(ui, r, name);
    let id = response.id;
    let mut expanded = ui.data_mut(|d| *d.get_temp_mut_or(id, true));
    if response.clicked() {
        expanded = !expanded;
        ui.data_mut(|d| d.insert_temp(id, expanded));
    }
    let p = ui.painter();
    p.hline(r.x_range(), r.top(), Stroke::new(1., LINE));
    let arrow = if expanded { Icon::Down } else { Icon::Right };
    arrow.draw(p, r.left_center() + vec2(21., 2.), 15., MUTED);
    label(
        p,
        r.left_center() + vec2(39., 2.),
        name,
        14.5,
        if response.hovered() { PURPLE } else { TEXT },
    );
    if expanded {
        ui.push_id(name, body);
        ui.add_space(5.);
    }
}

fn property(ui: &mut Ui, title: &str) -> Rect {
    let row = line(ui, 25.);
    label(
        ui.painter(),
        row.left_center() + vec2(19., 0.),
        title,
        14.,
        LABEL,
    );
    Rect::from_min_max(
        row.min + vec2((row.width() * 0.43).max(125.), 0.),
        row.max - vec2(18., 0.),
    )
}

fn number<T: emath::Numeric>(
    ui: &mut Ui,
    title: &str,
    value: &mut T,
    range: RangeInclusive<T>,
    speed: f64,
    decimals: usize,
    unit: &str,
) {
    let rect = property(ui, title);
    let previous = *value;
    let widget = DragValue::new(value)
        .speed(speed)
        .fixed_decimals(decimals)
        .range(range.clone())
        .suffix(unit)
        .clip_text(true)
        .update_while_editing(false);
    let res = ui.place(rect, widget);
    if !value.to_f64().is_finite() {
        *value = previous;
    }
    if !res.has_focus() {
        for sign in [-1., 1.] {
            let pos = rect.center() + vec2(sign * (rect.width() / 2. - 11.), 0.);
            let arrow = hit(
                ui,
                Rect::from_center_size(pos, vec2(22., rect.height())),
                (title, sign > 0.),
            );
            let col = if arrow.hovered() { PURPLE } else { MUTED };
            if arrow.clicked() {
                let step = if T::INTEGRAL { 1. } else { speed.max(0.01) };
                let adjusted = value.to_f64() + sign as f64 * step;
                *value = T::from_f64(adjusted.clamp(range.start().to_f64(), range.end().to_f64()));
            }
            let d = vec2(2.5 * sign, 0.);
            ui.painter().line(
                vec![pos - d - vec2(0., 3.5), pos + d, pos - d + vec2(0., 3.5)],
                Stroke::new(1., col),
            );
        }
    }
    res.on_hover_text("Drag to adjust or click to type");
}

fn distance(ui: &mut Ui, title: &str, value: &mut f32, range: RangeInclusive<f32>) {
    number(ui, title, value, range, 0.01, 2, " m");
}

fn location(ui: &mut Ui, title: &str, values: &mut [f32; 3]) {
    section(ui, title, |ui| {
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values) {
            distance(ui, axis, value, -10000.0..=10000.);
        }
    });
}

fn rotation(ui: &mut Ui, title: &str, values: &mut [f32; 3]) {
    section(ui, title, |ui| {
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values) {
            number(ui, axis, value, -360000.0..=360000.0, 0.5, 2, "°");
        }
    });
}

fn integer(ui: &mut Ui, title: &str, value: &mut u32, range: RangeInclusive<u32>) {
    number(ui, title, value, range, 0.2, 0, "");
}
