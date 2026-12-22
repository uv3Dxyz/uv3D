use super::*;
use crate::graph::WeightField;
use std::collections::HashMap;

fn field_labels(graph: &Graph, fields: &[WeightField]) -> HashMap<WeightField, String> {
    let mut counts = HashMap::new();
    for field in fields {
        *counts.entry(graph.field_name(field.member)).or_insert(0) += 1;
    }
    fields
        .iter()
        .map(|&field| {
            let name = graph.field_name(field.member);
            let label = if counts[name] == 1 {
                name.to_owned()
            } else {
                let source = graph.source_label(field.wire);
                if field.member != field.wire
                    && let Some(n) = graph.get(field.member)
                {
                    format!("{name} · {source} / {}", n.name)
                } else {
                    format!("{name} · {source}")
                }
            };
            (field, label)
        })
        .collect()
}

pub(super) fn show(ui: &mut Ui, graph: &mut Graph, id: NodeId) {
    section(ui, "Deformation", |ui| {
        if let Kind::BoneDeform(settings) = &mut graph.get_mut(id).unwrap().kind {
            property_toggle(ui, "Preserve Volume", &mut settings.preserve_volume, false);
        }
    });
    section(ui, "Bone Pairings", |ui| {
        let node = graph.get(id).unwrap();
        let fields = graph.weight_fields(node);
        let bones = node.bones().collect::<Vec<_>>();
        let row = line(ui, 27.);
        let button =
            Rect::from_min_size(row.right_top() - vec2(140., 0.), vec2(122., row.height()));
        let response = ui.place(button, Button::new("Pair by Name"))
            .on_hover_text("Match exact bone and attribute names. Unmatched or ambiguous names keep their current assignments.");
        if response.clicked() {
            graph.pair_by_name(id);
        }

        let node = graph.get(id).unwrap();
        let Kind::BoneDeform(settings) = &node.kind else {
            return;
        };
        let labels = field_labels(graph, &fields);
        let paired = settings
            .pairs
            .values()
            .filter(|key| labels.contains_key(key))
            .count();
        label(
            ui.painter(),
            row.left_center() + vec2(18., 0.),
            format!("{} / {} paired", paired, bones.len()),
            14.,
            MUTED,
        );

        if node.inputs[0].is_none() {
            ui.colored_label(PINK, "Connect the mesh to deform.");
        }
        if bones.is_empty() || fields.is_empty() {
            ui.weak("Connect bones to the blue group socket and vertex attributes to the orange group socket.");
        }
        if bones.is_empty() {
            return;
        }

        let header = line(ui, 22.);
        let split = header.left() + header.width() * 0.43;
        label(
            ui.painter(),
            header.left_center() + vec2(18., 0.),
            "Bone",
            13.,
            MUTED,
        );
        label(
            ui.painter(),
            pos2(split, header.center().y),
            "Vertex Attribute",
            13.,
            MUTED,
        );
        let mut change = None;
        for bone in bones {
            let name = &graph.get(bone).unwrap().name;
            let row = line(ui, 26.);
            let left = row.left_center();
            Icon::Bone.draw(ui.painter(), left + vec2(26., 0.), 16., BLUE);
            node_label(
                ui.painter(),
                left + vec2(42., 0.),
                name,
                14.,
                split - left.x - 50.,
            );
            let field =
                Rect::from_min_max(pos2(split, row.top()), row.right_bottom() - vec2(18., 0.));
            let current = settings.pairs.get(&bone).copied();
            let caption = match current {
                Some(key) => labels.get(&key).map_or("Missing attribute", String::as_str),
                None => "Unpaired",
            };
            let response =
                hit(ui, field, ("bone weight", bone)).on_hover_text(format!("{name} → {caption}"));
            ui.painter()
                .rect_filled(field, 4, if response.hovered() { HOVER } else { FIELD });
            node_label(
                ui.painter(),
                field.left_center() + vec2(10., 0.),
                caption,
                14.,
                field.width() - 36.,
            );
            Icon::Down.draw(
                ui.painter(),
                field.right_center() - vec2(14., 0.),
                14.,
                MUTED,
            );
            if reset_requested(ui, field) {
                change = Some((bone, None));
            }
            Popup::menu(&response).show(|ui| {
                ui.set_min_width(field.width().max(170.));
                ui.set_max_width(380.);
                ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                    if ui.selectable_label(current.is_none(), "Unpaired").clicked() {
                        change = Some((bone, None));
                        ui.close();
                    }
                    for &key in &fields {
                        if ui
                            .selectable_label(current == Some(key), &labels[&key])
                            .clicked()
                        {
                            change = Some((bone, Some(key)));
                            ui.close();
                        }
                    }
                });
            });
        }
        if let Some((bone, field)) = change {
            set_pair(graph, id, bone, field);
        }
        if let Some(message) = graph.models.error(id, 0) {
            ui.colored_label(PINK, message);
        }
    });
}

pub(super) fn automatic(ui: &mut Ui, graph: &mut Graph, objects: &mut Objects, id: NodeId) {
    let node = graph.get(id).unwrap();
    let mut expose = None;
    section(ui, "Vertex Attributes", |ui| {
        if node.primary_input().is_none() {
            ui.colored_label(PINK, "Connect the mesh to weight.");
        }
        if node.bones().next().is_none() {
            ui.weak("Connect bones to the wide blue input.");
            return;
        }
        ui.weak("Weights follow the rest pose. Connect the orange output to Bone Deform and click Pair by Name.");
        for bone in node.bones() {
            let row = line(ui, 26.);
            let field = Rect::from_min_max(
                row.left_top() + vec2((row.width() * 0.43).max(125.), 0.),
                row.right_bottom() - vec2(18., 0.),
            );
            let label = row.left_center() + vec2(19., 0.);
            node_label(
                ui.painter(),
                label,
                graph.field_name(bone),
                14.,
                field.left() - label.x - 8.,
            );
            let preview = node
                .outputs
                .iter()
                .any(|o| o.member == bone && Some(o.id) == objects.preview_output);
            if ui
                .place(field, Button::new("Float   ·   Preview").selected(preview))
                .on_hover_text(format!(
                    "Preview the vertex weights for {}",
                    graph.field_name(bone)
                ))
                .clicked()
            {
                expose = Some(bone);
            }
        }
        if let Some(output) = objects.preview_output
            && node.outputs.iter().any(|o| o.id == output)
            && let Err(message) = graph.evaluated_attribute(output)
        {
            ui.colored_label(PINK, message);
        }
    });
    if let Some(pin) = expose.and_then(|member| graph.expose(id, member)) {
        objects.preview_output = (objects.preview_output != Some(pin)).then_some(pin);
        ui.ctx().request_repaint();
    }
}

fn set_pair(graph: &mut Graph, id: NodeId, bone: NodeId, field: Option<WeightField>) {
    if let Kind::BoneDeform(settings) = &mut graph.get_mut(id).unwrap().kind {
        if let Some(key) = field {
            settings.pairs.insert(bone, key);
        } else {
            settings.pairs.remove(&bone);
        }
    }
}
