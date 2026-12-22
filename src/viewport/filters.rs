//! Evaluate attribute nodes per mesh part. Only the final result needs
//! sparse storage, derived vertex weights and individual pivot groups.
mod fields;
use super::{MeshCache, elements::Range, ranges, smooth::Neighbors, topology::face_edges};
use crate::{
    geometry::Mesh,
    graph::{Attribute, AttributeType, Element, Kind, Node, NodeId, Scene, SelectionPart},
};
use std::collections::HashMap;

fn convert(part: Range<'_>, mesh: &Mesh, values: Vec<f32>, from: Element, to: Element) -> Vec<f32> {
    if from == to {
        return values;
    }
    let mut totals = vec![0.; part.len(to)];
    let mut counts = vec![0u32; part.len(to)];
    incidences(part, mesh, from, to, |source, target| {
        totals[target] += values[source];
        counts[target] += 1;
    });
    for (total, count) in totals.iter_mut().zip(counts) {
        *total /= count.max(1) as f32;
    }
    totals
}

fn incidences(
    part: Range<'_>,
    mesh: &Mesh,
    from: Element,
    to: Element,
    mut visit: impl FnMut(usize, usize),
) {
    use Element::{Edge, Face, Vertex};
    let mut pair = |first, i: usize, j: usize| {
        if from == first {
            visit(i, j)
        } else {
            visit(j, i)
        }
    };
    match (from, to) {
        (Vertex, Edge) | (Edge, Vertex) => {
            for i in 0..part.len(Edge) {
                let [a, b] = part.edge_vertices(mesh, i);
                pair(Vertex, a - part.first, i);
                pair(Vertex, b - part.first, i);
            }
        }
        (Vertex, Face) | (Face, Vertex) => {
            for i in 0..part.len(Face) {
                let corners = part.vertices(mesh, Face, i);
                for vertex in corners {
                    pair(Vertex, vertex - part.first, i);
                }
            }
        }
        (Edge, Face) | (Face, Edge) => {
            for (i, edges) in face_edges(part, mesh).into_iter().enumerate() {
                for edge in edges {
                    pair(Edge, edge, i);
                }
            }
        }
        _ => unreachable!(),
    }
}

impl Attribute {
    pub(crate) fn uniform(scene: &Scene, owner: NodeId, value: f32) -> Self {
        let mut data = Self {
            data_type: AttributeType::Float,
            ..Default::default()
        };
        if value > 0. {
            for r in ranges(scene).filter(|r| r.part.owner == owner) {
                let vertices: std::sync::Arc<[u32]> = (0..r.len(Element::Vertex) as u32).collect();
                let weights: std::sync::Arc<[f32]> = if value < 1. {
                    vec![value; vertices.len()].into()
                } else {
                    Default::default()
                };
                data.parts.insert(
                    r.part.key.clone(),
                    SelectionPart {
                        elements: vertices.clone(),
                        vertices,
                        values: weights.clone(),
                        weights,
                        ..Default::default()
                    },
                );
            }
        }
        data
    }

    pub(crate) fn filtered(
        &self,
        scene: &Scene,
        owner: NodeId,
        order: &[&Node],
        domains: &HashMap<NodeId, Element>,
        constants: &HashMap<NodeId, f32>,
    ) -> Self {
        let output = order.last().unwrap().id;
        let mut result = Self {
            domain: domains[&output],
            data_type: AttributeType::Float,
            individual_pivot: self.individual_pivot,
            ..Default::default()
        };
        result.settings.visualization = self.settings.visualization;
        let mut uses = HashMap::<NodeId, usize>::new();
        for node in order.iter().filter(|n| n.kind.attribute_filter()) {
            for id in node.inputs.iter().flatten() {
                *uses.entry(*id).or_default() += 1;
            }
        }
        // Pointwise vertex filters don't need to rebuild the input geometry.
        let needs_mesh = result.domain != Element::Vertex
            || result.individual_pivot.is_some()
            || order.iter().any(|n| {
                matches!(
                    &n.kind,
                    Kind::SmoothAttribute(_) | Kind::ConvertAttribute(_)
                )
            });
        let mesh = if needs_mesh {
            MeshCache::default().update(scene, None)
        } else {
            Default::default()
        };
        for part in ranges(scene) {
            let key = &part.part.key;
            // Invert, remap and numeric operands can assign nonzero weights
            // to parts that had no sparse entries in any source.
            let mut remaining = uses.clone();
            let mut buffers = HashMap::<NodeId, Vec<f32>>::new();
            let mut rings = HashMap::new();
            for node in order {
                let domain = domains[&node.id];
                // Reuse a buffer at its last consumer. A shared branch must
                // keep its original values until all other wires have read it.
                let mut take = |id| {
                    let count = remaining.get_mut(&id).unwrap();
                    *count -= 1;
                    if *count == 0 {
                        buffers.remove(&id).unwrap()
                    } else {
                        buffers[&id].clone()
                    }
                };
                let values = match node.kind {
                    Kind::ConvertAttribute(target) => {
                        let source = node.inputs[0].unwrap();
                        convert(part, &mesh, take(source), domains[&source], target)
                    }
                    Kind::SmoothAttribute(settings) => {
                        let mut values = take(node.inputs[0].unwrap());
                        if settings.strength > 0. {
                            rings
                                .entry(domain)
                                .or_insert_with(|| Neighbors::new(part, &mesh, domain))
                                .smooth(&mut values, settings);
                        }
                        values
                    }
                    Kind::InvertAttribute => {
                        let mut values = take(node.inputs[0].unwrap());
                        for value in &mut values {
                            *value = 1. - *value;
                        }
                        values
                    }
                    Kind::RemapAttribute(ref curve) => {
                        let mut values = take(node.inputs[0].unwrap());
                        curve.apply_slice(&mut values);
                        values
                    }
                    Kind::AttributeMath(s) => {
                        // Only allocate buffers for mesh-backed operands. A
                        // constant can be applied directly on either side.
                        let number = |i: usize| match node.inputs[i] {
                            Some(id) => constants.get(&id).copied(),
                            None => Some(s.values[i]),
                        };
                        if let Some(left) = number(0) {
                            let mut values = take(node.inputs[1].unwrap());
                            for v in &mut values {
                                *v = s.operation.apply(left, *v);
                            }
                            values
                        } else {
                            let mut values = take(node.inputs[0].unwrap());
                            if let Some(right) = number(1) {
                                for v in &mut values {
                                    *v = s.operation.apply(*v, right);
                                }
                            } else {
                                for (left, right) in
                                    values.iter_mut().zip(take(node.inputs[1].unwrap()))
                                {
                                    *left = s.operation.apply(*left, right);
                                }
                            }
                            values
                        }
                    }
                    _ => {
                        let mut data = vec![0.; part.len(domain)];
                        if let Some(source) = node.kind.attribute_data().unwrap().parts.get(key) {
                            for (i, weight) in source.entries() {
                                data[i as usize] = weight;
                            }
                        }
                        data
                    }
                };
                buffers.insert(node.id, values);
            }
            let entries = buffers
                .remove(&output)
                .unwrap()
                .into_iter()
                .enumerate()
                .map(|(i, v)| (i as u32, v.clamp(0., 1.)));
            if let Some(data) = SelectionPart::from_sorted(part, &mesh, result.domain, entries) {
                result.parts.insert(key.clone(), data);
            }
        }
        if let Some(pivot) = result.individual_pivot {
            result.group_islands(scene, &mesh, owner, pivot);
        }
        result
    }
}
