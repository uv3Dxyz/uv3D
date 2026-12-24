//! Shared vertex attribute controls for bone and shape deformations.
use super::*;
use crate::graph::{TargetMix, WeightField};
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

struct Pairings {
    targets: Vec<NodeId>,
    fields: Vec<WeightField>,
    labels: HashMap<WeightField, String>,
}

impl Pairings {
    fn header(ui: &mut Ui, graph: &mut Graph, id: NodeId) -> Self {
        let node = graph.get(id).unwrap();
        let fields = graph.weight_fields(node);
        let targets = node.inputs[1..]
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        let row = line(ui, 23.);
        let button =
            Rect::from_min_size(row.right_top() - vec2(136., 0.), vec2(122., row.height()));
        if ui
            .place(button, Button::new("Pair by Name"))
            .on_hover_text(
                "Match exact names. Unmatched or ambiguous names keep their current assignments.",
            )
            .clicked()
        {
            graph.pair_by_name(id);
        }
        let labels = field_labels(graph, &fields);
        let pairs = graph.get(id).unwrap().kind.weight_pairs().unwrap();
        let paired = pairs
            .values()
            .filter(|key| labels.contains_key(key))
            .count();
        label(
            ui.painter(),
            row.left_center() + vec2(14., 0.),
            format!("{} / {} paired", paired, targets.len()),
            13.5,
            MUTED,
        );
        Self {
            targets,
            fields,
            labels,
        }
    }

    fn picker(&self, ui: &mut Ui, field: Rect, graph: &mut Graph, id: NodeId, target: NodeId) {
        let name = &graph.get(target).unwrap().name;
        let current = graph
            .get(id)
            .unwrap()
            .kind
            .weight_pairs()
            .unwrap()
            .get(&target)
            .copied();
        let mut next = current;
        let caption = match current {
            Some(key) => self
                .labels
                .get(&key)
                .map_or("Missing attribute", String::as_str),
            None => "Unpaired",
        };
        let response = hit(ui, field, ("target weight", target))
            .on_hover_text(format!("{name}\nVertex attribute · {caption}"));
        ui.painter()
            .rect_filled(field, 4, if response.hovered() { HOVER } else { FIELD });
        node_label(
            ui.painter(),
            field.left_center() + vec2(10., 0.),
            caption,
            14.,
            field.width() - 31.,
        );
        Icon::Down.draw(
            ui.painter(),
            field.right_center() - vec2(14., 0.),
            14.,
            MUTED,
        );
        if reset_requested(ui, field) {
            next = None;
        }
        Popup::menu(&response).show(|ui| {
            ui.set_min_width(field.width().max(170.));
            ui.set_max_width(380.);
            ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                if ui.selectable_label(current.is_none(), "Unpaired").clicked() {
                    next = None;
                    ui.close();
                }
                for &key in &self.fields {
                    if ui
                        .selectable_label(current == Some(key), &self.labels[&key])
                        .clicked()
                    {
                        next = Some(key);
                        ui.close();
                    }
                }
            });
        });

        if next != current {
            let pairs = graph.get_mut(id).unwrap().kind.weight_pairs_mut().unwrap();
            if let Some(key) = next {
                pairs.insert(target, key);
            } else {
                pairs.remove(&target);
            }
        }
    }
}

// Reserve the action buttons first so the name and picker can shrink without
// moving the controls off the panel. Keep the weight adjacent to its drag label.
struct Columns {
    name: Rect,
    weight: Rect,
    attribute: Rect,
    mute: Rect,
    solo: Rect,
}

impl Columns {
    fn new(row: Rect) -> Self {
        let compact = row.width() < 450.;
        let margin = if compact { 12. } else { 14. };
        let button = if compact { 24. } else { 46. };
        let gap = if compact { 5. } else { 8. };
        let left = row.left() + margin;
        let right = row.right() - margin;
        let solo = right - button;
        let mute = solo - 4. - button;
        let available = mute - left - 3. * gap;
        let weight = left + available * 0.32 + gap;
        let attribute = weight + (available * 0.27).max(58.) + gap;
        let rect = |x, end| Rect::from_min_max(pos2(x, row.top()), pos2(end, row.bottom()));
        Self {
            name: rect(left, weight - 23.),
            weight: rect(weight, attribute - gap),
            attribute: rect(attribute, mute - gap),
            mute: rect(mute, mute + button),
            solo: rect(solo, right),
        }
    }

    fn header(ui: &mut Ui, title: &str) {
        let c = Self::new(line(ui, 18.));
        let p = ui.painter();
        label(p, c.name.left_center(), title, 13., MUTED);
        label(p, c.weight.left_center(), "Weight", 13., MUTED);
        let title = if c.attribute.width() >= 108. {
            "Vertex Attribute"
        } else {
            "Attribute"
        };
        label(p, c.attribute.left_center(), title, 13., MUTED);
    }
}

fn toggle(
    ui: &mut Ui,
    rect: Rect,
    active: bool,
    captions: (&str, &str),
    tint: Color32,
    hint: &str,
) -> bool {
    let caption = if rect.width() < 40. {
        captions.1
    } else {
        captions.0
    };
    let text = RichText::new(caption)
        .size(12.5)
        .color(if active { CANVAS } else { LABEL });
    let mut button = Button::new(text).selected(active);
    if active {
        button = button.fill(tint);
    }
    let mut next = active;
    toggle_shortcuts(ui, rect, &mut next, false);
    if ui.place(rect, button).on_hover_text(hint).clicked() {
        next = !next;
    }
    next
}

fn controls(
    ui: &mut Ui,
    fields: &mut Parameters,
    c: &Columns,
    s: &mut TargetMix,
    target: NodeId,
    default: f32,
) {
    let old = s.weight(target, default);
    let mut value = old;
    fields.number(ui, c.weight, &mut value, default, 0.0..=1., (0.005, 3, ""));
    fields.keys.field(ui, &format!("Weight {target}"), c.weight);
    if value != old {
        if value == default {
            s.weights.remove(&target);
        } else {
            s.weights.insert(target, value);
        }
    }
    if value > 0. {
        let left = c.weight.left_bottom() + vec2(1., -1.);
        let width = (c.weight.width() - 2.) * value;
        let color = if s.enabled(target) { MINT } else { MUTED };
        ui.painter()
            .line_segment([left, left + vec2(width, 0.)], Stroke::new(2., color));
    }

    let muted = s.muted.contains(&target);
    if toggle(
        ui,
        c.mute,
        muted,
        ("Mute", "M"),
        PINK,
        "Mute this contribution. Solo temporarily overrides mute.",
    ) != muted
    {
        if muted {
            s.muted.remove(&target);
        } else {
            s.muted.insert(target);
        }
    }
    let solo = s.solo == Some(target);
    if toggle(
        ui,
        c.solo,
        solo,
        ("Solo", "S"),
        MINT,
        "Isolate this contribution at its current weight and mask. Click again to restore the mix.",
    ) != solo
    {
        s.solo = (!solo).then_some(target);
    }
}

pub(super) fn show(ui: &mut Ui, fields: &mut Parameters, graph: &mut Graph, id: NodeId) {
    let bone = graph.get(id).unwrap().bone_deform();
    let (heading, title, icon, tint, default) = if bone {
        ("Bone Pairings", "Bone", Icon::Bone, BLUE, 1.)
    } else {
        ("Blend Shapes", "Shape", Icon::BlendShape, MINT, 0.)
    };
    section(ui, heading, |ui| {
        let node = graph.get(id).unwrap();
        if node.primary_input().is_none() {
            ui.weak("Connect the mesh to deform to the left socket.");
        }
        if node.inputs[1].is_none() {
            ui.weak(if bone {
                "Connect bones to the wide blue socket and vertex attributes to the orange socket."
            } else {
                "Connect target meshes to the wide middle socket. Each target needs the same vertex order as the base mesh."
            });
            return;
        }
        let pairings = Pairings::header(ui, graph, id);
        if pairings.fields.is_empty() {
            ui.weak(if bone {
                "Connect vertex attributes to the orange socket. Unpaired bones have no direct influence."
            } else {
                "Connect vertex attributes from the base mesh to the orange socket. Unpaired shapes affect the whole mesh."
            });
        }
        Columns::header(ui, title);
        let mut warned = false;
        for &target in &pairings.targets {
            let row = line(ui, 22.);
            let c = Columns::new(row);
            let mut cell = ui.new_child(UiBuilder::new().id_salt(target).max_rect(row));
            let mix = graph.get_mut(id).unwrap().kind.target_mix_mut().unwrap();
            controls(&mut cell, fields, &c, mix, target, default);
            let mut at = c.name.left_center();
            if c.name.width() >= 99. {
                icon.draw(
                    cell.painter(),
                    at + vec2(8., 0.),
                    16.,
                    if mix.enabled(target) { tint } else { MUTED },
                );
                at.x += 22.;
            }
            let name = &graph.get(target).unwrap().name;
            node_label(cell.painter(), at, name, 14., c.name.right() - at.x);
            cell.interact(c.name, cell.scope_id().with("name"), Sense::hover())
                .on_hover_text(name);
            pairings.picker(&mut cell, c.attribute, graph, id, target);
            if !bone && let Some(message) = graph.models.shape_error(id, target) {
                ui.colored_label(PINK, message);
                warned = true;
            }
        }
        if !warned && let Some(message) = graph.models.error(id, 0) {
            ui.colored_label(PINK, message);
        }
    });
}
