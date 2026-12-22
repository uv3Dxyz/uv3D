use super::*;

pub(super) fn show(ui: &mut Ui, fields: &mut Parameters, graph: &mut Graph, id: NodeId) {
    section(ui, "Deformation", |ui| {
        if let Kind::BoneDeform(settings) = &mut graph.get_mut(id).unwrap().kind {
            property_toggle(ui, "Preserve Volume", &mut settings.preserve_volume, false);
        }
    });
    weights::show(ui, fields, graph, id);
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
            let row = line(ui, 22.);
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
