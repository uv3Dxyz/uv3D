mod alignment;
mod attributes;
mod bone_deform;
mod weights;
pub(crate) use attributes::value_popup;
mod constraints;
mod curve;
mod modeling;
mod sculpt;
mod splines;
use eframe::egui::*;
use std::ops::RangeInclusive;

use crate::{
    geometry::Primitive,
    graph::{
        AttributeType, Element, Graph, Kind, Material, MathOperation, NodeId, Orientation, Smooth,
    },
    ui::*,
    viewport::{Brush, BrushKind, Mode, Objects},
};

// A selection change can remove the text edit before it reports lost_focus.
// Commit once after the panels run so a rename has one undo step.
#[derive(Default)]
pub struct Rename {
    draft: Option<(NodeId, String, Id)>,
}

impl Rename {
    pub fn active(&self) -> bool {
        self.draft.is_some()
    }

    pub fn finish(&mut self, ctx: &Context, graph: &mut Graph, selected: &[NodeId]) {
        let Some((id, name, field)) = &self.draft else {
            return;
        };
        let cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        if !cancel && selected.last() == Some(id) && ctx.memory(|m| m.has_focus(*field)) {
            return;
        }
        if !cancel {
            graph.rename(*id, name);
        }
        self.draft = None;
        ctx.request_repaint();
    }
}

pub fn over_curve(ui: &Ui, node: NodeId, slot: u32) -> bool {
    ui.ctx()
        .read_response(panel_id(slot, ("remap curve", node)))
        .is_some_and(|r| ui.rect_contains_pointer(r.interact_rect))
}

pub fn show(
    ui: &mut Ui,
    (rect, slot): (Rect, u32),
    graph: &mut Graph,
    selected: &mut Vec<NodeId>,
    objects: &mut Objects,
    rename: &mut Rename,
    view: &mut crate::viewport::Viewport,
) {
    ui.painter().rect_filled(rect, 0, PANEL);
    let head = header(ui, rect, Icon::Sliders, "Node Properties");
    if !selected
        .last()
        .and_then(|&id| graph.get(id))
        .is_some_and(|n| matches!(n.kind, Kind::Viewer))
    {
        objects.viewer_cache = None;
    }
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
    if selected.len() > 1 && rect.width() >= 300. {
        right(
            ui.painter(),
            head.right_center() - vec2(48., 0.),
            format!("{} selected", selected.len()),
            13.,
            PURPLE,
        );
    }
    if (node.displayable() || node.kind.attribute_filter() || node.constraint())
        && !matches!(
            node.kind,
            Kind::JoinMesh
                | Kind::JoinCurve
                | Kind::Viewer
                | Kind::Reroute
                | Kind::MeshToCurve
                | Kind::Mesh(_)
                | Kind::Curve(_)
                | Kind::InvertAttribute
                | Kind::Source(Primitive::Obj(_))
        )
        && tool(
            ui,
            head.right_center() - vec2(23., 0.),
            Icon::Reset,
            "Reset node parameters",
            false,
        )
        .clicked()
    {
        let reset = node.kind.reset();
        if matches!(node.kind, Kind::Material(_))
            && let Some(tree) = &mut node.shader
        {
            std::sync::Arc::make_mut(tree).sync_surface(Material::default());
        }
        let refresh = node.kind.tracks_face_selection() && reset != node.kind;
        let length = match node.kind {
            Kind::Constraint(c) if node.ik() => Some(c.ik.chain_length),
            _ => None,
        };
        node.kind = reset;
        if let Some(previous) = length {
            graph.check_ik_length(current, previous);
        }
        graph.refresh_merge(current);
        if refresh && objects.editing(current) && objects.domain(current) == Element::Face {
            objects.select_model_result(graph, current);
        }
    }
    let body = Rect::from_min_max(head.left_bottom(), rect.max);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("properties", current))
            .max_rect(body),
    );
    child.set_clip_rect(body);
    compact(&mut child);
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            if !graph.containers.is_empty() {
                eframe::egui::Frame::new().inner_margin(Margin::symmetric(12, 4))
                    .show(ui, |ui| crate::nodes::container_properties(ui,graph,current));
            }
            let current_node = graph.get(current).unwrap();
            let mask_warning = if matches!(current_node.kind, Kind::Transform(_)) {
                graph.transform_mask(current_node).err()
            } else {
                None
            };
            let (icon, color, category) = current_node.kind.style();
            let row = line(ui, 35.);
            let at = row.left_center() + vec2(26., 0.);
            ui.painter().rect_filled(
                Rect::from_center_size(at, Vec2::splat(25.)),
                6,
                color.gamma_multiply(0.14),
            );
            icon.draw(ui.painter(), at, 18., color);
            let tag = right(
                ui.painter(),
                row.right_center() + vec2(-14., 0.),
                category,
                13.,
                MUTED,
            );

            let name_id = panel_id(slot, ("node name", current));
            let mut name = rename
                .draft
                .as_ref()
                .filter(|(id, _, _)| *id == current)
                .map(|(_, draft, _)| draft.clone())
                .unwrap_or_else(|| current_node.name.clone());
            let field = Rect::from_min_max(
                pos2(at.x + 19., at.y - 12.),
                pos2(tag.left() - 8., at.y + 12.),
            );
            let response = ui
                .place(
                    field,
                    TextEdit::singleline(&mut name)
                        .id(name_id)
                        .font(FontId::proportional(15.))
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
                rename.draft = Some((current, name, name_id));
            }
            let filter = current_node.kind.attribute_filter();
            let wired = [0, 1].map(|i| current_node.inputs.get(i).is_some_and(Option::is_some));
            let from = if matches!(current_node.kind, Kind::ConvertAttribute(_)) {
                current_node.inputs[0].and_then(|id| graph.attribute_domain(id))
            } else {
                None
            };
            let mut fields = Parameters::begin(ui);
            if !graph.timeline.muted() {
                fields.keys=crate::timeline::Buttons::new(current_node,graph);
            }
            let bone = current_node.bone();
            let show_ik = bone && !objects.pivot_edit(current)
                && graph.stack_nodes(current_node.constraint_stack()).iter().any(|c| c.ik());
            if current_node.attribute() {
                let field = property(ui, "Attribute name");
                let node = graph.get_mut(current).unwrap();
                let hint = if node.kind.curve_domain().is_some() {
                    "Use the same name and domain to combine values in Join Curve. Leave blank to use the node name."
                } else {
                    "Use the same name and domain to combine values in Join Mesh. Leave blank to use the node name."
                };
                let response=ui.place(field,TextEdit::singleline(&mut node.attribute_name)
                    .id(panel_id(slot, ("attribute name",current)))
                    .hint_text(&node.name)
                    .desired_width(field.width()))
                    .on_hover_text(hint);
                if response.changed() { graph.sync_field_name(current); }
            }
            // Put switching within reach while posing the end bone.
            if show_ik {
                constraints::stack(ui, graph, current, selected);
            }
            let capture = graph.get(current).filter(|n| n.camera()).map(|_| view.capture_camera(graph));
            let node=graph.get_mut(current).unwrap();
            match &mut node.kind {
                Kind::Render(_) | Kind::Compositor(_) => crate::render::properties(ui,graph,current,view,&mut fields),
                Kind::Addon(instance)=>crate::addons::properties(ui,&mut fields,instance),
                Kind::Timeline => crate::timeline::node_controls(ui,graph,current),
                Kind::Constraint(_) => constraints::show(ui,graph,current,selected,&mut fields),
                Kind::MergeTimeline(_) => crate::timeline::merge_controls(ui, graph, current, &mut fields.keys),
                Kind::Reroute => { ui.weak("Passes geometry through unchanged. Drag the output to branch this wire."); }
                Kind::Viewer => {
                    let cache = objects.viewer_cache.get_or_insert_default();
                    eframe::egui::Frame::new().inner_margin(Margin::symmetric(12, 5))
                        .show(ui, |ui|crate::nodes::viewer(ui,graph,current,cache));
                },
                Kind::Mesh(data) => section(ui,"Mesh data",|ui| {
                    let Some(data)=data else {
                        ui.label("Empty mesh");
                        return;
                    };
                    let mesh=&data.geometry;
                    for (title,count) in [
                        ("Vertices",mesh.positions.len()),
                        ("Edges",mesh.topology.edges.len()),
                        ("Faces",mesh.topology.faces.len()),
                        ("Triangles",mesh.topology.triangles as usize),
                        ("UV coordinates",mesh.uv.len()),
                    ] {
                        let field=property(ui,title);
                        right(ui.painter(),field.right_center(),count,14.,TEXT);
                    }
                    ui.weak("Mesh data is stored in this project.");
                }),
                Kind::Curve(_) | Kind::Spline(_) => splines::show(ui,&mut fields,graph,objects,current),
                Kind::CurvePrimitive(p) => splines::primitive(ui, &mut fields, p),
                Kind::SelectPointPairs(_) | Kind::SplinesToPointPairs(_) | Kind::RigidAlignment(_) | Kind::SoftAlignment(_) => alignment::show(ui, graph, current, selected, &mut fields,objects),
                Kind::Source(Primitive::Obj(_)) | Kind::SaveObj(_) => {
                    obj_properties(ui, graph, current, objects)
                }
                Kind::Source(Primitive::Cube { size }) => {
                    section(ui, "Geometry", |ui| {
                        fields.distance(ui, "Size", size, Primitive::CUBE_SIZE, 0.01..=50.)
                    });
                }
                Kind::Source(Primitive::Tube(shape)) => {
                    let defaults = shape.defaults();
                    section(ui, "Geometry", |ui| {
                        fields.distance(
                            ui,
                            "Radius",
                            &mut shape.radius,
                            defaults.radius,
                            0.10..=5.,
                        );
                        fields.distance(
                            ui,
                            "Tube radius",
                            &mut shape.thickness,
                            defaults.thickness,
                            0.02..=2.,
                        );
                        if shape.q > 0 {
                            fields.distance(
                                ui,
                                "Depth",
                                &mut shape.height,
                                defaults.height,
                                0.1..=4.,
                            );
                        }
                    });
                    if shape.q > 0 {
                        section(ui, "Winding", |ui| {
                            fields.integer(ui, "Turns (P)", &mut shape.p, defaults.p, 1..=12);
                            fields.integer(ui, "Twists (Q)", &mut shape.q, defaults.q, 1..=16);
                        });
                    }
                    section(ui, "Resolution", |ui| {
                        fields.integer(
                            ui,
                            "Path segments",
                            &mut shape.segments,
                            defaults.segments,
                            16..=512,
                        );
                        fields.integer(
                            ui,
                            "Radial segments",
                            &mut shape.sides,
                            defaults.sides,
                            3..=64,
                        );
                    });
                }
                Kind::BoneDeform(_) => bone_deform::show(ui,&mut fields,graph,current),
                Kind::BlendShape(_) => weights::show(ui, &mut fields, graph, current),
                Kind::AutomaticWeights => bone_deform::automatic(ui,graph,objects,current),
                Kind::Camera(camera) => {
                    let looking = view.camera_node == Some(current);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(Button::selectable(looking, "Camera View")).on_hover_text("Look through this camera in the primary viewport").clicked() {
                            view.camera_node = (!looking).then_some(current);
                        }
                        if ui.add_enabled(!looking, Button::new("Align to View")).clicked() {
                            *camera = capture.unwrap();
                        }
                    });
                    let defaults = crate::graph::Camera::default();
                    property_toggle(ui, "Orthographic", &mut camera.ortho, false);
                    if camera.ortho {
                        fields.distance(ui, "Ortho height", &mut camera.height, defaults.height, 0.001..=1e7);
                    } else {
                        fields.property_number(ui, "Field of view", &mut camera.fov, defaults.fov, 1.0..=175., (0.25, 2, "°"));
                    }
                    let mut preview = objects.preview_transform(current);
                    let t = preview.as_mut().unwrap_or(&mut camera.transform);
                    fields.location_with_default(ui, "Translation", &mut t.translation, defaults.transform.translation);
                    fields.rotation_with_default(ui, "Rotation", &mut t.rotation, defaults.transform.rotation);
                    fields.scale(ui, &mut t.scale);
                    ui.weak("Scale changes only the camera guide.");
                }
                Kind::Transform(t) | Kind::Bone(t) => {
                    let mut preview = objects.preview_transform(current);
                    let t = preview.as_mut().unwrap_or(t);
                    if let Some(message) = mask_warning {
                        ui.colored_label(PINK, message);
                    }
                    let edit = objects.pivot_edit(current);
                    if ui.add_enabled(objects.mode(current) != Mode::Sculpt,
                        Button::selectable(edit, if bone { "Edit Rest Pose" } else { "Edit Pivot" }))
                        .on_hover_text("Use G and R to move and rotate the origin and axes. Scale is disabled.")
                        .clicked() {
                        objects.toggle_pivot(current);
                    }
                    let mut pivot_fields = |ui: &mut Ui, fields: &mut Parameters| {
                        fields.location(ui, "Pivot Location", &mut t.pivot);
                        fields.rotation(ui, "Pivot Rotation", &mut t.pivot_rotation);
                    };
                    if edit {
                        pivot_fields(ui, &mut fields);
                    }
                    let rect = property(ui, "Orientation");
                    choice_shortcuts(
                        ui,
                        row_rect(ui, rect),
                        &mut t.orientation,
                        &[Orientation::Global, Orientation::Local],
                        Orientation::name,
                    );
                    let response = ui.place(rect, Button::new(t.orientation.name()));
                    Popup::menu(&response).show(|ui| {
                        for space in [Orientation::Global, Orientation::Local] {
                            ui.selectable_value(&mut t.orientation, space, space.name());
                        }
                    });
                    fields.location(ui, "Translation", &mut t.translation);
                    fields.rotation(ui, "Rotation", &mut t.rotation);
                    fields.scale(ui, &mut t.scale);
                    if !edit {
                        pivot_fields(ui, &mut fields);
                    }
                    if !show_ik {
                        constraints::stack(ui,graph,current,selected);
                    }
                }
                Kind::GetAttribute(_) => {
                    section(ui, "Interpolated attributes", |ui| {
                        let node = graph.get(current).unwrap();
                        let members = node.inputs[0]
                            .map(|id| graph.attribute_members(id))
                            .unwrap_or_default();
                        let active = graph.attribute_choice(node).ok().map(|(_, source)| source);
                        let name = active.map_or("Choose attribute", |id| graph.field_name(id));
                        let field = property(ui, "Attribute");
                        let response = ui.place(field, Button::new(name).truncate());
                        Popup::menu(&response).show(|ui| {
                            ui.set_min_width(field.width());
                            ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                                for id in members {
                                    if ui
                                            .selectable_label(active == Some(id), graph.field_label(id))
                                            .clicked()
                                    {
                                        graph.get_mut(current).unwrap().kind =
                                            Kind::GetAttribute(Some(id));
                                        ui.close();
                                    }
                                }
                            });
                        });
                    });
                }
                Kind::SmoothAttribute(s) => {
                    let defaults = Smooth::default();
                    section(ui, "Smoothing", |ui| {
                        fields.integer(
                            ui,
                            "Iterations",
                            &mut s.iterations,
                            defaults.iterations,
                            1..=Smooth::MAX_ITERATIONS,
                        );
                        fields.property_number(
                            ui,
                            "Strength",
                            &mut s.strength,
                            defaults.strength,
                            0.0..=1.,
                            (0.005, 3, ""),
                        );
                    });
                }
                Kind::ConvertAttribute(target) => {
                    section(ui, "Conversion", |ui| {
                        let field = property(ui, "Source domain");
                        right(
                            ui.painter(),
                            field.right_center(),
                            from.map_or("Unconnected", Element::name),
                            14.,
                            TEXT,
                        );
                        filter_choice(ui, "Target domain", target, &Element::ALL, Element::name);
                    });
                }
                Kind::InvertAttribute => {
                    let field = property(ui, "Operation");
                    right(ui.painter(), field.right_center(), "1 − weight", 14., TEXT);
                }
                Kind::RemapAttribute(curve) => {
                    section(ui, "Float curve", |ui| {
                        curve::editor(ui, &mut fields, panel_id(slot, ("remap curve", current)), curve)
                    });
                }
                Kind::AttributeMath(math) => {
                    let mut swap = false;
                    section(ui, "Attribute math", |ui| {
                        filter_choice(
                            ui,
                            "Operation",
                            &mut math.operation,
                            &MathOperation::ALL,
                            MathOperation::name,
                        );
                        for (i, name) in ["Value A", "Value B"].into_iter().enumerate() {
                            if !wired[i] {
                                fields.property_number(
                                    ui,
                                    name,
                                    &mut math.values[i],
                                    0.,
                                    -1e6..=1e6,
                                    (0.01, 3, ""),
                                );
                            }
                        }
                        let field = property(ui, "Input order");
                        swap = ui.place(field, Button::new("Swap A and B")).clicked();
                    });
                    if swap {
                        math.values.swap(0, 1);
                        graph.get_mut(current).unwrap().inputs.swap(0, 1);
                    }
                }
                Kind::Attribute(_) | Kind::CurveAttribute(..) => selection_properties(ui, graph, current, selected, objects),
                Kind::SaveAttribute(_) | Kind::LoadAttribute(_) => {
                    file_properties(ui, graph, current, objects);
                    if graph.attribute(current).is_some() {
                        selection_properties(ui, graph, current, selected, objects);
                    }
                }
                Kind::Material(m) => {
                    let before = *m;
                    section(ui, "Surface", |ui| {
                        let defaults = Material::default();
                        let field = property(ui, "Base color");
                        fields.keys.field(ui,"Base color",field);
                        if reset_field(ui, field) {
                            m.color = defaults.color;
                        }
                        if let Some(text) = clipboard(ui, row_rect(ui, field), || {
                            format!("#{:02X}{:02X}{:02X}", m.color[0], m.color[1], m.color[2])
                        }) {
                            let s = text.trim().trim_start_matches('#');
                            if s.len() == 6
                                && s.bytes().all(|b| b.is_ascii_hexdigit())
                                && let Ok(n) = u32::from_str_radix(s, 16)
                            {
                                let [_, r, g, b] = n.to_be_bytes();
                                m.color = [r, g, b];
                            }
                        }
                        let mut picker = ui.new_child(UiBuilder::new().max_rect(field));
                        picker.spacing_mut().interact_size = field.size();
                        picker.color_edit_button_srgb(&mut m.color);
                        for (name, value, default) in [
                            ("Roughness", &mut m.roughness, defaults.roughness),
                            ("Metallic", &mut m.metallic, defaults.metallic),
                        ] {
                            fields.property_number(
                                ui,
                                name,
                                value,
                                default,
                                0.0..=1.0,
                                (0.005, 2, ""),
                            );
                        }
                        property_toggle(ui, "Smooth shading", &mut m.smooth, defaults.smooth);
                    });
                    crate::material::controls(ui, current, &mut node.shader, *m, before);
                }
                Kind::Uv(_) => uv_properties(ui,graph,objects,current),
                Kind::Process(_) => crate::modeling::process::properties(ui,graph,current),
                Kind::Sculpt(_) => sculpt_properties(ui,graph,objects,current,&mut fields),
                Kind::TransferAttributes(_) => {
                    let members=graph.attribute_members(current);
                    let node=graph.get_mut(current).unwrap();
                    let Kind::TransferAttributes(s)=&mut node.kind else {unreachable!()};
                    section(ui,"Transfer Attributes",|ui|{
                        sampling_controls(ui,&mut fields,&mut s.sampling,&mut s.distance);
                        ui.weak("Connect the receiving mesh and one or more source attributes. Expose a transferred field from the orange output.");
                        if node.inputs[0].is_none() {ui.colored_label(PINK,"Connect a destination mesh.");}
                        ui.label(format!("{} source fields",members.len()));
                    });
                }
                Kind::LoopCut(_)
                | Kind::Subdivision(_)
                | Kind::Extrude(_)
                | Kind::Inset(_)
                | Kind::Bevel(_)
                | Kind::Delete(_)
                | Kind::Dissolve(_)
                | Kind::Fill(_)
                | Kind::GridFill(_)
                | Kind::TriangulateFaces(_)
                | Kind::TrisToQuads(_)
                | Kind::PokeFaces(_)
                | Kind::Solidify(_)
                | Kind::Subset
                | Kind::ApplySubset(_)
                | Kind::SurfaceDeform(_)
                | Kind::TransferMorphs(_)
                | Kind::MeshDeform(_)
                | Kind::Shrinkwrap(_)
                | Kind::SmoothMesh(_)
                | Kind::LaplacianSmooth(_)
                | Kind::FixSymmetry(_)
                | Kind::CorrectiveSmooth(_)
                | Kind::BridgeEdgeLoops(_)
                | Kind::Merge(_) => modeling::properties(ui, graph, current, objects, &mut fields),
                Kind::CurveToMesh { .. } | Kind::ExtrudeCurve { .. } | Kind::MeshToCurve => conversion_properties(ui, graph, current, &mut fields),
                Kind::JoinMesh | Kind::JoinCurve => {
                    let curves = matches!(node.kind, Kind::JoinCurve);
                    let inputs = node.inputs.iter().flatten().count();
                    let scene = graph.models.preview(|| graph.evaluate_node(current));
                    section(ui, if curves { "Joined curves" } else { "Joined mesh" }, |ui| {
                        if !scene.parts.is_empty() || (curves && inputs > 0) {
                            let (v, t) = scene.counts();
                            for (name, value) in [
                                if curves { ("Curve inputs", inputs.to_string()) } else { ("Meshes", scene.parts.len().to_string()) },
                                ("Attributes", graph.attribute_members(current).len().to_string()),
                                (if curves { "Control points" } else { "Vertices" }, v.to_string()),
                                if curves { ("Splines", scene.parts.len().to_string()) } else { ("Triangles", t.to_string()) },
                            ] {
                                let field = property(ui, name);
                                right(ui.painter(), field.right_center(), value, 14., TEXT);
                            }
                        } else {
                            let row = line(ui, 23.);
                            label(
                                ui.painter(),
                                row.left_center() + vec2(18., 0.),
                                if curves { "No curve connected" } else { "No mesh connected" },
                                14.,
                                MUTED,
                            );
                        }
                    });
                    if curves {
                        splines::branches(ui, &mut fields, graph, objects, current, &scene);
                    }
                }
            }
            if let Some((path,remove))=fields.keys.action.take() && graph.key_node(current,Some(&path),remove) {
                crate::timeline::reveal_key(ui.ctx(),current,Some(path),graph.key_frame(current));
            }
            fields.finish(ui);
            embedded_properties(ui,graph,objects,current);
            crate::parameter::show(ui,graph,current);
            if filter {
                section(ui, "Result", |ui| match graph.filter_output(current) {
                    Ok(crate::graph::FilterOutput::Constant(value)) => {
                        let rect = property(ui, "Constant");
                        right(
                            ui.painter(),
                            rect.right_center(),
                            value.to_string(),
                            14.,
                            TEXT,
                        );
                        ui.weak("Connect to a mask or another Math input to use this value.");
                    }
                    Ok(crate::graph::FilterOutput::Weights(data)) => {
                        for (name, value) in [
                            ("Domain", data.domain.name().to_owned()),
                            (
                                "Data type",
                                data.data_type.name()
                                .to_owned(),
                            ),
                            ("Assigned", data.count().to_string()),
                        ] {
                            let rect = property(ui, name);
                            right(ui.painter(), rect.right_center(), value, 14., TEXT);
                        }
                    }
                    Err(message) => {
                        ui.colored_label(MUTED, message);
                    }
                });
            }
            section(ui, "Connections", |ui| {
                let current_node = graph.get(current).unwrap();
                let mut found = false;
                let incoming = current_node.links().map(|link| (link, true));
                let outgoing = graph.nodes.iter().flat_map(|n| n.links())
                    .filter(|link|link.from==current || current_node.outputs.iter().any(|o|o.id == link.from))
                    .map(|link|(link,false));
                let mut disconnect = None;
                for (link, input) in incoming.chain(outgoing) {
                    let (Some(source),Some(dest)) = (graph.source_node(link.from),graph.get(link.to)) else {continue};
                    let (other, title, caption) = if input {
                        (source,dest.input_label(link).to_owned(),graph.source_label(link.from))
                    } else {
                        let name = if link.from!=current {
                            graph.field_label(link.from)
                        } else if current_node.attribute() {
                            "Attribute output".into()
                        } else if dest.is_collection_link(link) {
                            "Attributes output".into()
                        } else {"Output".into()};
                        (dest,name,format!("{} · {}",dest.name,dest.input_label(link)))
                    };
                    found = true;
                    let mut field = property(ui, &title);
                    let remove = Rect::from_center_size(field.right_center()-vec2(11.,0.),Vec2::splat(22.));
                    field.set_right(remove.left()-4.);
                    let response = hit(ui, field, ("connected",link)).on_hover_text(&caption);
                    let close = hit(ui,remove,("disconnect",link)).on_hover_text("Disconnect this wire");
                    if close.clicked() || response.secondary_clicked() {
                        disconnect=Some(link);
                    } else if response.clicked() {
                        *selected = vec![other.id];
                    }
                    let p = ui.painter();
                    p.rect_filled(field, 4, if response.hovered() { HOVER } else { FIELD });
                    let (icon, color, _) = other.kind.style();
                    icon.draw(p, field.left_center() + vec2(16., 0.), 15., color);
                    node_label(p,field.left_center() + vec2(31., 0.),&caption,13.5,field.width() - 54.);
                    Icon::Right.draw(p, field.right_center() - vec2(13., 0.), 13., MUTED);
                    let color = highlight(p,&close,false);
                    for y in [-4.,4.] {
                        let d=vec2(4.,y);
                        p.line_segment([remove.center()-d,remove.center()+d],Stroke::new(1.5,color));
                    }
                }
                if let Some(link)=disconnect {
                    graph.disconnect_link(link);
                    ui.ctx().request_repaint();
                }
                if !found {
                    let row = line(ui, 23.);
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

fn conversion_properties(ui: &mut Ui, graph: &mut Graph, id: NodeId, fields: &mut Parameters) {
    use crate::modeling::Direction;
    let node = graph.get_mut(id).unwrap();
    let connected = node.inputs.get(1).is_some_and(Option::is_some);
    let to_curve = matches!(node.kind, Kind::MeshToCurve);
    let title = node.kind.name().to_owned();
    section(ui, &title, |ui| {
        let hint = if let Kind::ExtrudeCurve {
            distance,
            direction,
            fill_caps,
        } = &mut node.kind
        {
            fields.distance(ui, "Distance", distance, 0.5, -10000.0..=10000.);
            filter_choice(
                ui,
                "Direction",
                direction,
                &[Direction::Normal, Direction::X, Direction::Y, Direction::Z],
                |d| {
                    if d == Direction::Normal {
                        "Auto"
                    } else {
                        d.name()
                    }
                },
            );
            property_toggle(ui, "Fill Caps", fill_caps, false);
            "Auto extrudes perpendicular to the curve plane. Fill Caps closes both ends of a cyclic path."
        } else if let Kind::CurveToMesh { fill_caps } = &mut node.kind {
            property_toggle(ui, "Fill Caps", fill_caps, false);
            if connected {
                "A cyclic profile can cap both ends of an open path."
            } else {
                "Connect a Profile Curve to sweep a surface. Without one, the result is loose edges."
            }
        } else if connected {
            "Edges with nonzero selection weights form polylines."
        } else {
            "All edges are included. Connect an Edge Attribute to limit the selection."
        };
        Frame::NONE
            .inner_margin(Margin::symmetric(19, 3))
            .show(ui, |ui| {
                ui.weak(hint);
            });
    });
    section(ui, "Result", |ui| {
        let scene = graph.models.preview(|| graph.evaluate_node(id));
        if let Some(message) = graph.models.error(id, 0) {
            Frame::NONE
                .inner_margin(Margin::symmetric(19, 3))
                .show(ui, |ui| {
                    ui.colored_label(PINK, message);
                });
            return;
        }
        let counts = if to_curve {
            vec![
                ("Splines", scene.parts.len()),
                ("Control points", scene.counts().0 as usize),
            ]
        } else {
            [
                ("Vertices", Element::Vertex),
                ("Edges", Element::Edge),
                ("Faces", Element::Face),
            ]
            .map(|(name, d)| {
                (
                    name,
                    crate::viewport::ranges(&scene).map(|r| r.len(d)).sum(),
                )
            })
            .into()
        };
        for (name, count) in counts {
            let rect = property(ui, name);
            right(
                ui.painter(),
                rect.right_center(),
                count.to_string(),
                14.,
                TEXT,
            );
        }
    });
}

pub(crate) fn compact(child: &mut Ui) {
    // Compact the property inspector without shrinking viewport or menu controls.
    let spacing = child.spacing_mut();
    spacing.item_spacing.y = 2.;
    spacing.interact_size.y = 21.;
    spacing.button_padding.y = 2.;
    let style = child.style_mut();
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.));
}

pub(crate) fn property_toggle(ui: &mut Ui, label: &str, value: &mut bool, default: bool) {
    let field = property(ui, label);
    toggle_shortcuts(ui, row_rect(ui, field), value, default);
    if hit(ui, field, label).clicked() {
        *value = !*value;
    }
    let toggle = Rect::from_center_size(field.left_center() + vec2(17., 0.), vec2(32., 17.));
    ui.painter()
        .rect_filled(toggle, 10, if *value { PURPLE } else { HOVER });
    ui.painter().circle_filled(
        toggle.center() + vec2(if *value { 7. } else { -7. }, 0.),
        6.,
        TEXT,
    );
}

fn filter_choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    choices: &[T],
    name: impl Fn(T) -> &'static str,
) {
    let field = property(ui, label);
    choice_shortcuts(ui, row_rect(ui, field), value, choices, &name);
    let response = ui.place(field, Button::new(name(*value)));
    Popup::menu(&response).show(|ui| {
        for &choice in choices {
            ui.selectable_value(value, choice, name(choice));
        }
    });
}

fn sampling_controls(
    ui: &mut Ui,
    fields: &mut Parameters,
    sampling: &mut crate::modeling::Sampling,
    distance: &mut f32,
) {
    use crate::modeling::Sampling;
    filter_choice(ui, "Mapping", sampling, &Sampling::ALL, Sampling::name);
    fields.distance(ui, "Max distance", distance, 0., 0.0..=1e9);
    ui.weak("Zero distance removes the limit. By index requires matching element order.");
}

fn sculpt_properties(
    ui: &mut Ui,
    graph: &mut Graph,
    objects: &mut Objects,
    id: NodeId,
    fields: &mut Parameters,
) {
    section(ui, "Sculpt", |ui| {
        let active = objects.mode(id) == Mode::Sculpt;
        ui.horizontal(|ui| {
            ui.add_space(12.);
            if ui.selectable_label(active, "Sculpt Mode").clicked() {
                objects.set_mode(graph, id, Mode::Sculpt);
            }
            if active && ui.button("Done").clicked() {
                objects.set_mode(graph, id, Mode::Object);
            }
        });
        let brush = objects.brushes.entry(id).or_default();
        Frame::NONE
            .inner_margin(Margin::symmetric(12, 3))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(4., 4.);
                ui.spacing_mut().button_padding.x = 5.;
                ui.horizontal_wrapped(|ui| brush.sculpt_tools(ui, &mut objects.library, id));
            });
        brush_properties(ui, fields, brush, AttributeType::Float);
        if brush.kind == BrushKind::Mask {
            sculpt::mask_tools(ui, brush);
        }
        if brush.kind.color() {
            let rect = property(ui, "Paint color");
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                ui.color_edit_button_srgb(&mut brush.tip.color);
            });
        }
        if brush.kind == BrushKind::MirrorClone {
            filter_choice(ui, "Mirror axis", &mut brush.tip.axis, &[0, 1, 2], |i| {
                ["X", "Y", "Z"][i]
            });
        }
        if brush.kind == BrushKind::FaceSet {
            let rect = property(ui, "Face set");
            ui.place(
                rect,
                DragValue::new(&mut brush.tip.group).range(1..=u16::MAX),
            );
        }
        let inputs = &graph.get(id).unwrap().inputs;
        let reference = inputs[1].and_then(|source| graph.get(source));
        let source = inputs[2].and_then(|source| graph.get(source));
        if brush.kind.uses_reference(source.is_some()) || reference.is_some() {
            let rect = property(ui, "Reference");
            let name = reference.map_or("Connect a mesh", |node| node.name.as_str());
            let color = if reference.is_some() { MINT } else { PINK };
            ui.place(
                rect,
                Label::new(RichText::new(name).color(color)).truncate(),
            )
            .on_hover_text("Connect the reference mesh to the second green input.");
        }
        if brush.kind.clones() || source.is_some() {
            let rect = property(ui, "Clone Source");
            let name = source.map_or("Uses Reference", |node| node.name.as_str());
            let color = if source.is_some() { MINT } else { LABEL };
            ui.place(rect, Label::new(RichText::new(name).color(color)).truncate())
                .on_hover_text("Connect a mesh with matching topology and vertex order to the third green input. Leave it empty to clone from Reference.");
        }
        if brush.kind.clones() {
            property_toggle(ui, "Copy positions", &mut brush.clone_positions, false);
        }
        if brush.kind.projects() || brush.kind == BrushKind::SceneProject {
            fields.distance(
                ui,
                "Max distance",
                &mut brush.project_distance,
                0.,
                0.0..=1e9,
            );
        }
        let node = graph.get_mut(id).unwrap();
        let Kind::Sculpt(sculpt) = &mut node.kind else {
            return;
        };
        Frame::NONE
            .inner_margin(Margin::symmetric(16, 5))
            .show(ui, |ui| {
                if node.inputs[0].is_none() {
                    ui.colored_label(PINK, "Connect a mesh to sculpt.");
                } else if brush.kind == BrushKind::Clone && brush.clone_positions {
                    ui.weak("Copy corresponding vertex positions in world space. Turn off to align each patch locally.");
                } else if brush.kind == BrushKind::CloneProject && brush.clone_positions {
                    ui.weak("Project from the source vertices’ world positions. A distance of zero uses the brush radius.");
                } else {
                    ui.weak(brush.kind.sculpt_hint());
                }
                let count = sculpt.count();
                ui.label(format!("{count} sculpted vertices"));
                if ui
                    .add_enabled(count > 0 && !sculpt.layers().iter().any(|l|l.locked), Button::new("Clear sculpt"))
                    .on_hover_text("Clear all displacement layers. Masks, colors and face sets are kept.")
                    .clicked()
                {
                    let paint = sculpt.paint.clone();
                    *sculpt = Default::default();
                    sculpt.paint = paint;
                }
            });
    });
    sculpt::panels(ui, graph, objects, id, fields);
}

fn brush_properties(
    ui: &mut Ui,
    fields: &mut Parameters,
    brush: &mut Brush,
    data_type: AttributeType,
) {
    let defaults = Brush::default();
    fields.property_number(
        ui,
        "Radius",
        &mut brush.radius,
        defaults.radius,
        2.0..=300.,
        (1., 0, " px"),
    );
    fields.property_number(
        ui,
        "Strength",
        &mut brush.strength,
        defaults.strength,
        0.0..=1.,
        (0.005, 2, ""),
    );
    let field = property(ui, "Symmetry");
    brush.symmetry_buttons(ui, field);
    if reset_field(ui, field) {
        brush.symmetry = defaults.symmetry;
    }
    if let Some(text) = clipboard(ui, row_rect(ui, field), || {
        serde_json::to_string(&brush.symmetry).unwrap()
    }) && let Ok(axes) = serde_json::from_str::<[bool; 3]>(&text)
    {
        brush.symmetry = axes;
    }
    let field = property(ui, "Falloff");
    brush.falloff.shortcuts(ui, row_rect(ui, field), data_type);
    brush.falloff.button(ui, field, data_type);
}

fn uv_properties(ui: &mut Ui, graph: &mut Graph, objects: &mut Objects, id: NodeId) {
    use crate::modeling::uv::Projection;
    section(ui, "UV mapping", |ui| {
        let Kind::Uv(settings) = &mut graph.get_mut(id).unwrap().kind else {
            return;
        };
        let old = settings.projection;
        filter_choice(
            ui,
            "Projection",
            &mut settings.projection,
            &Projection::ALL,
            Projection::name,
        );
        if settings.projection != old {
            settings.edits = None;
        }
        Frame::NONE
            .inner_margin(Margin::symmetric(16, 5))
            .show(ui, |ui| {
                ui.weak(match settings.projection {
                    Projection::Auto => "Keep imported UVs and box-project missing coordinates.",
                    Projection::Box => "Project along the nearest box side and pack the islands.",
                    Projection::Faces => "Project and pack each polygon separately.",
                    _ => "Project onto the selected plane. Opposite sides can overlap.",
                });
                if settings.edits.is_some() {
                    ui.weak("Changing projection clears UV edits.");
                }
                if ui
                    .add_enabled(settings.edits.is_some(), Button::new("Reset UV edits"))
                    .clicked()
                {
                    settings.edits = None;
                }
            });
    });
    let scene = graph.models.preview(|| graph.evaluate_node(id));
    if let Some(message) = graph.models.error(id, 0) {
        ui.colored_label(PINK, message);
    }
    let Some(atlas) = graph.models.atlas(id).filter(|a| !a.faces.is_empty()) else {
        ui.weak("Connect a mesh with polygon faces.");
        return;
    };
    if let Kind::Uv(s) = &mut graph.get_mut(id).unwrap().kind {
        objects.uv_tools(ui, id, s, &atlas, &scene);
    }
}

fn obj_properties(ui: &mut Ui, graph: &mut Graph, id: NodeId, objects: &mut Objects) {
    let node = graph.get(id).unwrap();
    let (saving, path, input) = match &node.kind {
        Kind::SaveObj(path) => (true, path.clone(), node.inputs[0]),
        Kind::Source(Primitive::Obj(data)) => {
            (false, data.as_ref().map(|d| d.path.clone()), Some(id))
        }
        _ => return,
    };
    section(ui, "Wavefront OBJ", |ui| {
        let scene = input
            .map(|src| graph.models.preview(|| graph.evaluate_node(src)))
            .unwrap_or_default();
        let ready = !saving || !scene.parts.is_empty();
        if !ready {
            ui.colored_label(MUTED, "Connect a mesh to the green input.");
        }
        if let Some(path) = &path {
            let field = property(ui, if saving { "Last saved" } else { "Loaded file" });
            ui.place(
                field,
                Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate(),
            )
            .on_hover_text(path.display().to_string());
        }
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.add_space(12.);
            let text = if saving { "Save OBJ…" } else { "Load OBJ…" };
            if ui.add_enabled(ready, Button::new(text)).clicked() {
                let mut dialog = rfd::FileDialog::new()
                    .set_title(text)
                    .add_filter("Wavefront OBJ", &["obj"]);
                if let Some(dir) = path.as_ref().and_then(|p| p.parent()) {
                    dialog = dialog.set_directory(dir);
                }
                chosen = if saving {
                    let name = path
                        .as_ref()
                        .and_then(|p| p.file_name()?.to_str())
                        .unwrap_or("mesh.obj");
                    dialog.set_file_name(name).save_file()
                } else {
                    dialog.pick_file()
                };
            }
            if !saving
                && path.is_some()
                && ui
                    .button("Reload")
                    .on_hover_text(
                        "Read the source file again. Ctrl+Z restores the previous geometry.",
                    )
                    .clicked()
            {
                chosen = path.clone();
            }
        });
        let status = ui.make_persistent_id(("obj status", id, input));
        if let Some(path) = chosen {
            let result = if saving {
                graph.save_obj(id, &path)
            } else {
                graph.load_obj(id, &path)
            };
            match result {
                Ok(()) => {
                    ui.data_mut(|d| d.remove::<String>(status));
                    if !saving {
                        objects.retain(graph);
                        ui.data_mut(|d| d.insert_temp(Id::unique("frame imported mesh"), true));
                    }
                }
                Err(message) => {
                    ui.data_mut(|d| d.insert_temp(status, message));
                }
            }
            ui.ctx().request_repaint();
        }
        if let Some(message) = ui.data(|d| d.get_temp::<String>(status)) {
            ui.colored_label(PINK, message);
        }
        if !scene.parts.is_empty() {
            let (v, t) = scene.counts();
            let faces = crate::viewport::ranges(&scene)
                .map(|p| p.len(Element::Face))
                .sum::<usize>();
            for (name, value) in [
                ("Vertices", v as usize),
                ("Faces", faces),
                ("Triangles", t as usize),
            ] {
                let field = property(ui, name);
                right(
                    ui.painter(),
                    field.right_center(),
                    value.to_string(),
                    14.,
                    TEXT,
                );
            }
        }
        if saving {
            ui.weak("Exports the input mesh with transforms and deformations applied.");
        } else {
            ui.weak("Geometry and UVs are stored in the project. Materials are ignored.");
        }
    });
}

fn file_properties(ui: &mut Ui, graph: &mut Graph, id: NodeId, objects: &mut Objects) {
    let node = graph.get(id).unwrap();
    let (saving, path) = match &node.kind {
        Kind::SaveAttribute(node) => (true, node.file.clone()),
        Kind::LoadAttribute(loaded) => (false, loaded.file.as_ref().map(|l| l.path.clone())),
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

fn embedded_properties(ui: &mut Ui, graph: &mut Graph, objects: &mut Objects, id: NodeId) {
    let node = graph.get(id).unwrap();
    let mut materials = Vec::new();
    match &node.kind {
        Kind::Mesh(Some(m)) => {
            materials.push(m.material);
            for r in m.ranges.iter() {
                if !materials.contains(&r.material) {
                    materials.push(r.material);
                }
            }
        }
        Kind::Curve(c) => materials.extend(c.materials.values().copied()),
        _ => return,
    }
    if !materials.is_empty() {
        section(ui, "Materials", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(12.);
                for (i, m) in materials.iter().enumerate() {
                    let [r, g, b] = m.color;
                    let (rect, response) = ui.allocate_exact_size(vec2(32., 20.), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, 4, Color32::from_rgb(r, g, b));
                    response.on_hover_text(format!(
                        "{}   ·   RGB {r}, {g}, {b}\nMetallic {:.2}   ·   Roughness {:.2}",
                        i + 1,
                        m.metallic,
                        m.roughness
                    ));
                }
            });
        });
    }
    if node.embedded.is_empty() {
        return;
    }
    let mut expose = None;
    section(ui, "Attributes", |ui| {
        for field in &node.embedded {
            let rect = property(ui, &graph.field_label(field.id));
            let ty = field.data.data_type.name();
            if ui
                .place(rect, Button::new(format!("{ty}   ·   Preview")))
                .on_hover_text("Expose this field as an output and toggle its preview")
                .clicked()
            {
                expose = Some(field.id);
            }
        }
    });
    if let Some(pin) = expose.and_then(|member| graph.expose(id, member)) {
        objects.preview_output = (objects.preview_output != Some(pin)).then_some(pin);
        ui.ctx().request_repaint();
    }
}

fn selection_properties(
    ui: &mut Ui,
    graph: &mut Graph,
    current: NodeId,
    selected: &mut Vec<NodeId>,
    objects: &mut Objects,
) {
    let input = graph.get(current).unwrap().inputs[0];
    let curve = graph.is_curve(current);
    let spline = graph.get(current).unwrap().kind.spline_field();
    let hint = if curve {
        "Connect a curve to the input."
    } else {
        "Connect a mesh to the green input."
    };
    let mut scene = graph.attribute_preview(current);
    let available = !scene.parts.is_empty();
    section(ui, "Attribute", |ui| {
        let mut mode = objects.mode(current);
        ui.horizontal(|ui| {
            ui.add_space(12.);
            for option in [Mode::Edit, Mode::Paint] {
                if ui
                    .add_enabled(available, Button::selectable(mode == option, option.name()))
                    .on_disabled_hover_text(hint)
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
            ui.colored_label(MUTED, hint);
        } else if !available {
            ui.colored_label(
                MUTED,
                if curve {
                    "The curve has no splines."
                } else {
                    "The input has no mesh elements."
                },
            );
        }
        let attribute = graph.attribute(current).unwrap();
        let field = property(ui, "Domain");
        right(
            ui.painter(),
            field.right_center(),
            graph
                .get(current)
                .unwrap()
                .kind
                .curve_domain()
                .map_or(attribute.domain.name(), |d| d.name()),
            14.,
            TEXT,
        );
        let attribute = graph.attribute_mut(current).unwrap();
        attributes::schema(ui, attribute);
        let data_type = attribute.data_type;
        if data_type == AttributeType::Boolean {
            attributes::bool_default(ui, attribute);
        }
        if mode != Mode::Object && available {
            let brush = objects.brushes.entry(current).or_default();
            let defaults = Brush::default();
            let mut fields = Parameters::begin(ui);
            let value_label = if mode == Mode::Paint {
                let field = property(ui, "Brush");
                brush.kind.shortcuts(ui, row_rect(ui, field), data_type);
                let response = ui.place(field, Button::new(brush.kind.name()));
                Icon::Down.draw(
                    ui.painter(),
                    field.right_center() - vec2(13., 0.),
                    14.,
                    MUTED,
                );
                Popup::menu(&response).show(|ui| brush.kind.choose(ui, data_type));
                brush.kind.value_label(data_type)
            } else {
                Some("Value")
            };
            match (data_type, value_label) {
                (AttributeType::Boolean, Some(title)) => {
                    let field = property(ui, title);
                    toggle_shortcuts(
                        ui,
                        row_rect(ui, field),
                        &mut brush.boolean,
                        defaults.boolean,
                    );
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
                (AttributeType::Float, Some(title)) => fields.property_number(
                    ui,
                    title,
                    &mut brush.weight,
                    defaults.weight,
                    attribute.settings.limits(data_type),
                    (0.005, 3, ""),
                ),
                (_, Some(title)) => {
                    let value = Objects::typed_value(&mut objects.typed_values, current, data_type);
                    attributes::editor(
                        ui,
                        &mut fields,
                        title,
                        value,
                        data_type,
                        &attribute.settings,
                    );
                }
                (_, None) => {}
            }
            if mode == Mode::Paint {
                brush_properties(ui, &mut fields, brush, data_type);
            } else {
                let value = objects.assignment(current, attribute);
                let default_value = attribute.settings.default_value.clone();
                let enabled = objects.can_capture(&scene, current);
                ui.horizontal(|ui| {
                    ui.add_space(12.);
                    if ui
                        .add_enabled(enabled, Button::new("Assign"))
                        .on_hover_text("Assign the value to selected elements  (Enter)")
                        .clicked()
                    {
                        objects.assign_field(graph, &scene, current, value);
                    }
                    if ui
                        .add_enabled(enabled, Button::new("Remove"))
                        .on_hover_text("Reset selected elements to the default  (Delete)")
                        .clicked()
                    {
                        objects.assign_field(graph, &scene, current, default_value);
                    }
                });
            }
            fields.finish(ui);
        }
        let attribute = graph.attribute(current).unwrap();
        let field = property(ui, "Assigned");
        let mut clear = field;
        clear.set_left(field.right() - 78.);
        right(
            ui.painter(),
            clear.left_center() - vec2(12., 0.),
            if spline {
                attribute.parts.len()
            } else {
                attribute.count()
            },
            14.,
            TEXT,
        );
        if ui
            .add_enabled_ui(!attribute.parts.is_empty(), |ui| {
                ui.place(clear, Button::new("Clear all"))
            })
            .inner
            .on_hover_text("Reset all saved values, including other resolutions")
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
        let field = property(
            ui,
            if curve {
                "Assigned points"
            } else {
                "Affected vertices"
            },
        );
        right(
            ui.painter(),
            field.right_center(),
            vertices.to_string(),
            14.,
            TEXT,
        );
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
            ui.colored_label(PINK, "Saved values do not match the input geometry.");
        }
        ui.horizontal(|ui| {
            ui.add_space(12.);
            if ui
                .button(if matches {
                    "Show selection"
                } else if curve {
                    "Edit curve"
                } else {
                    "Edit mesh"
                })
                .clicked()
            {
                if matches {
                    objects.show_selection(input, attribute);
                } else {
                    objects.set_mode(graph, input, Mode::Edit);
                    objects.switch(graph, &scene, input, attribute.domain);
                }
                *selected = vec![input];
            }
            if ui
                .add_enabled(
                    objects.domain(input) == attribute.domain && objects.can_capture(&scene, input),
                    Button::new("Capture selection"),
                )
                .on_hover_text(if spline {
                    "Capture every spline with selected control points"
                } else {
                    "Replace the saved mask with the input geometry’s Edit Mode selection"
                })
                .on_disabled_hover_text(format!(
                    "Select {} elements on the input geometry in Edit Mode first",
                    if curve {
                        "point".to_owned()
                    } else {
                        attribute.domain.name().to_lowercase()
                    }
                ))
                .clicked()
            {
                let mut replacement =
                    objects.capture(&scene, input, attribute.individual_pivot.is_some());
                if spline {
                    replacement.select_splines(&scene);
                }
                replacement.configure(attribute.data_type, attribute.settings.clone());
                captured = Some(replacement);
            }
        });
    });
    if let Some(attribute) = captured {
        *graph.attribute_mut(current).unwrap() = attribute;
        objects.retain(graph);
    }
    attributes::settings(ui, graph.attribute_mut(current).unwrap());
}

fn line(ui: &mut Ui, height: f32) -> Rect {
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), height));
    r
}

pub(crate) fn section(ui: &mut Ui, name: &str, body: impl FnOnce(&mut Ui)) {
    let r = line(ui, 21.);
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
    arrow.draw(p, r.left_center() + vec2(16., 1.), 14., MUTED);
    label(
        p,
        r.left_center() + vec2(31., 1.),
        name,
        13.5,
        if response.hovered() { PURPLE } else { TEXT },
    );
    if expanded {
        ui.push_id(name, body);
        ui.add_space(2.);
    }
}

pub(crate) fn property(ui: &mut Ui, title: &str) -> Rect {
    let row = line(ui, 21.);
    label(
        ui.painter(),
        row.left_center() + vec2(14., 0.),
        title,
        13.5,
        LABEL,
    );
    Rect::from_min_max(
        row.min + vec2((row.width() * 0.43).max(125.), 0.),
        row.max - vec2(14., 0.),
    )
}

fn row_rect(ui: &Ui, mut field: Rect) -> Rect {
    field.set_left(ui.max_rect().left());
    field
}

pub(crate) fn reset_field(ui: &Ui, field: Rect) -> bool {
    reset_requested(ui, row_rect(ui, field))
}

impl Parameters {
    pub(crate) fn property_number<T: emath::Numeric + std::fmt::Display>(
        &mut self,
        ui: &mut Ui,
        title: &str,
        value: &mut T,
        default: T,
        range: RangeInclusive<T>,
        format: (f64, usize, &str),
    ) {
        let rect = property(ui, title);
        let res = self.number(ui, rect, value, default, range.clone(), format);
        // Register the diamond after the full-width numeric label drag.
        self.keys.field(ui, title, rect);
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
                    let step = if T::INTEGRAL { 1. } else { format.0.max(0.01) };
                    let adjusted = value.to_f64() + sign as f64 * step;
                    *value =
                        T::from_f64(adjusted.clamp(range.start().to_f64(), range.end().to_f64()));
                }
                let d = vec2(2.5 * sign, 0.);
                ui.painter().line(
                    vec![pos - d - vec2(0., 3.5), pos + d, pos - d + vec2(0., 3.5)],
                    Stroke::new(1., col),
                );
            }
        }
    }

    fn distance(
        &mut self,
        ui: &mut Ui,
        title: &str,
        value: &mut f32,
        default: f32,
        range: RangeInclusive<f32>,
    ) {
        self.property_number(ui, title, value, default, range, (0.01, 2, " m"));
    }

    fn location(&mut self, ui: &mut Ui, title: &str, values: &mut [f32; 3]) {
        self.location_with_default(ui, title, values, [0.; 3]);
    }

    fn location_with_default(
        &mut self,
        ui: &mut Ui,
        title: &str,
        values: &mut [f32; 3],
        defaults: [f32; 3],
    ) {
        self.keys.group = title.to_owned();
        section(ui, title, |ui| {
            for ((axis, value), default) in ["X", "Y", "Z"].into_iter().zip(values).zip(defaults) {
                self.distance(ui, axis, value, default, -10000.0..=10000.);
            }
        });
        self.keys.group.clear();
    }

    fn rotation(&mut self, ui: &mut Ui, title: &str, values: &mut [f32; 3]) {
        self.rotation_with_default(ui, title, values, [0.; 3]);
    }

    fn rotation_with_default(
        &mut self,
        ui: &mut Ui,
        title: &str,
        values: &mut [f32; 3],
        defaults: [f32; 3],
    ) {
        self.keys.group = title.to_owned();
        section(ui, title, |ui| {
            for ((axis, value), default) in ["X", "Y", "Z"].into_iter().zip(values).zip(defaults) {
                self.property_number(
                    ui,
                    axis,
                    value,
                    default,
                    -360000.0..=360000.0,
                    (0.5, 2, "°"),
                );
            }
        });
        self.keys.group.clear();
    }

    fn scale(&mut self, ui: &mut Ui, values: &mut [f32; 3]) {
        self.keys.group = "Scale".into();
        section(ui, "Scale", |ui| {
            for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values) {
                self.property_number(ui, axis, value, 1., -1000.0..=1000., (0.01, 3, ""));
            }
        });
        self.keys.group.clear();
    }

    fn integer(
        &mut self,
        ui: &mut Ui,
        title: &str,
        value: &mut u32,
        default: u32,
        range: RangeInclusive<u32>,
    ) {
        self.property_number(ui, title, value, default, range, (0.2, 0, ""));
    }
}
