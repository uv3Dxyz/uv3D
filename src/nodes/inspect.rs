use super::*;
use crate::viewport::{MaterialPreview, MeshCache};
use std::time::{Duration, Instant};

fn timing(duration: Duration) -> String {
    if duration.as_millis() == 0 {
        format!("{:.1} µs", duration.as_secs_f64() * 1e6)
    } else {
        format!("{:.2} ms", duration.as_secs_f64() * 1e3)
    }
}

pub(super) fn extra_height(n: &Node) -> f32 {
    (if n.thumbnail || matches!(n.kind, Kind::Viewer) {
        94.
    } else {
        0.
    }) + if n.profile { 21. } else { 0. }
}

fn memory(mesh: &crate::geometry::Mesh) -> usize {
    // Logical buffer sizes, independent of allocator capacity and sharing.
    std::mem::size_of_val(mesh.vertices.as_slice())
        + std::mem::size_of_val(mesh.indices.as_slice())
        + std::mem::size_of_val(mesh.edges.as_slice())
}

fn bytes(n: usize) -> String {
    if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{:.1} MiB", n as f64 / 1048576.)
    }
}

pub(super) fn draw(
    cache: &mut MeshCache,
    p: &Painter,
    area: Rect,
    z: f32,
    graph: &Graph,
    node: &Node,
) {
    let start = Instant::now();
    if node.attribute() {
        let result = graph.evaluated_attribute(node.id);
        let duration = timing(start.elapsed());
        let summary = result
            .map(|a| bytes(a.buffer_bytes()))
            .unwrap_or_else(|e| e.to_string());
        p.text(
            area.center(),
            Align2::CENTER_CENTER,
            format!("{duration} · {summary}"),
            FontId::proportional(10. * z),
            MUTED,
        );
        return;
    }
    let scene = graph.evaluate_node(node.id);
    let elapsed = start.elapsed();
    let mesh = cache.update(&scene, None);
    if node.profile {
        let at = area.center_bottom() - vec2(0., 11. * z);
        p.text(
            at,
            Align2::CENTER_CENTER,
            format!("{}  ·  {}", timing(elapsed), bytes(memory(&mesh))),
            FontId::monospace(10. * z),
            MINT,
        );
    }
    if node.thumbnail || matches!(node.kind, Kind::Viewer) {
        let preview = Rect::from_min_size(
            area.min + vec2(6., 0.) * z,
            vec2(area.width() - 12. * z, 88. * z),
        );
        p.rect_filled(preview, 4., CANVAS);
        if mesh.vertices.is_empty() {
            p.text(
                preview.center(),
                Align2::CENTER_CENTER,
                "No geometry",
                FontId::proportional(12. * z),
                MUTED,
            );
        } else {
            MaterialPreview::thumbnail(cache, p, preview, &scene, graph, mesh);
        }
    }
}

pub(crate) fn viewer(ui: &mut Ui, graph: &Graph, current: NodeId, cache: &mut MeshCache) {
    let Some(source) = graph.get(current).and_then(Node::primary_input) else {
        ui.weak("Connect geometry to inspect its evaluated output.");
        return;
    };
    let scene = graph.evaluate_node(current);
    let mesh = cache.update(&scene, None);
    ui.strong(graph.source_label(source));
    ui.label(format!(
        "{} part{}   ·   {} vertices   ·   {} edges",
        scene.parts.len(),
        if scene.parts.len() == 1 { "" } else { "s" },
        mesh.vertices.len(),
        mesh.edges.len() / 2
    ));
    ui.label(format!(
        "{} faces   ·   {} triangles   ·   {}",
        mesh.faces.len(),
        mesh.indices.len() / 3,
        bytes(memory(&mesh))
    ));
    if let Some((center, radius)) = scene.bounds(&mesh) {
        ui.weak(format!(
            "Center   {:.3}   {:.3}   {:.3}     Radius   {:.3}",
            center.x, center.y, center.z, radius
        ));
    }
    ui.collapsing("Vertex positions in world space", |ui| {
        ScrollArea::vertical()
            .id_salt("points")
            .max_height(172.)
            .show_rows(ui, 17., mesh.vertices.len(), |ui, range| {
                for i in range {
                    let v = &mesh.vertices[i];
                    let pos = scene.parts[v.part as usize]
                        .model
                        .transform_point3(v.position.into());
                    ui.monospace(format!(
                        "{i:>5}   {:>8.3} {:>8.3} {:>8.3}",
                        pos.x, pos.y, pos.z
                    ));
                }
            });
    });
    let mut ids = std::collections::BTreeSet::new();
    let mut path = Some(source);
    while let Some(n) = path.and_then(|id| graph.get(id)) {
        ids.extend(
            graph
                .nodes
                .iter()
                .filter(|a| a.attribute() && a.primary_input() == Some(n.id))
                .map(|a| a.id),
        );
        ids.extend(n.outputs.iter().map(|o| o.id));
        ids.extend(n.attributes.iter().copied());
        ids.extend(n.embedded.iter().map(|f| f.id));
        if !matches!(
            n.kind,
            Kind::Transform(_) | Kind::Material(_) | Kind::Reroute | Kind::Viewer
        ) && !n.muted
        {
            break;
        }
        path = n.primary_input();
    }
    ui.strong("Attributes");
    if ids.is_empty() {
        ui.weak("No linked attributes on this geometry.");
    }
    for id in ids {
        ui.push_id(id, |ui| {
            let name = graph.source_label(id);
            if let Some((_, field)) = graph.embedded_field(id) {
                values(ui, &field.name, &field.data);
            } else if let Ok(a) = graph.evaluated_attribute(id) {
                values(ui, &name, &a);
            } else {
                ui.weak(name);
            }
        });
    }
}

fn values(ui: &mut Ui, name: &str, a: &crate::graph::Attribute) {
    ui.collapsing(
        format!(
            "{} · {} · {} · {}",
            name,
            a.domain.name(),
            a.data_type.name(),
            a.count()
        ),
        |ui| {
            // Avoid allocating an entire table for a multi-million vertex field.
            let page_id = ui.scope_id().with("value page");
            let mut page = ui.data(|d| d.get_temp::<usize>(page_id)).unwrap_or(0);
            let last = a.count().saturating_sub(1) / 32;
            page = page.min(last);
            if last > 0 {
                ui.horizontal(|ui| {
                    if ui.button("Previous").clicked() {
                        page = page.saturating_sub(1);
                    }
                    ui.label(format!("{} / {}", page + 1, last + 1));
                    if ui.button("Next").clicked() {
                        page = (page + 1).min(last);
                    }
                });
                ui.data_mut(|d| d.insert_temp(page_id, page));
            }
            use crate::graph::{AttributeType, Value};
            ui.weak("Part    Element    Value");
            let mut start = 32 * page;
            let mut remaining = 32;
            for (part, data) in a.parts.values().enumerate() {
                if start >= data.elements.len() {
                    start -= data.elements.len();
                    continue;
                }
                for (offset, i) in data.elements.iter().enumerate().skip(start).take(remaining) {
                    let value = match data.at(offset) {
                        Value::Number(x) if a.data_type == AttributeType::Boolean => {
                            (x != 0.).to_string()
                        }
                        Value::Number(x) => x.to_string(),
                        Value::Channels(v) => format!("{v:?}"),
                        Value::Text(s) => s.to_string(),
                    };
                    ui.monospace(format!("{part:>4}   {i:>7}    {value}"));
                    remaining -= 1;
                }
                if remaining == 0 {
                    break;
                }
                start = 0;
            }
        },
    );
}
