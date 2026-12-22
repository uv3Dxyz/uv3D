//! Typed filter path. Keep the dense f32 evaluator for ordinary weight graphs.
use super::*;
use crate::graph::{MeshKey, Value};
use smallvec::SmallVec;

fn input<'a>(
    node: &Node,
    slot: usize,
    fields: &'a HashMap<NodeId, Attribute>,
) -> Option<&'a Attribute> {
    fields.get(&node.inputs.get(slot).copied().flatten()?)
}

fn result_type(
    node: &Node,
    fields: &HashMap<NodeId, Attribute>,
    domain: Element,
) -> Result<Attribute, &'static str> {
    let a = input(node, 0, fields);
    let b = input(node, 1, fields);
    let primary = a.or(b).unwrap();
    let mut result = primary.empty_like(domain);
    if matches!(
        node.kind,
        Kind::AttributeMath(_) | Kind::InvertAttribute | Kind::RemapAttribute(_)
    ) {
        if [a, b].into_iter().flatten().any(|f| {
            matches!(
                f.data_type,
                AttributeType::String | AttributeType::Quaternion
            )
        }) {
            return Err("Attribute Math, Remap and Invert require numeric or color values.");
        }
        if let (Some(a), Some(b)) = (a, b) {
            if a.data_type.scalar() && !b.data_type.scalar() {
                result = b.empty_like(domain);
            } else if !a.data_type.scalar() && !b.data_type.scalar() && a.data_type != b.data_type {
                return Err("Use matching component types or a scalar operand.");
            }
        }
        if result.data_type == AttributeType::Boolean {
            result = Attribute {
                domain,
                data_type: AttributeType::Float,
                ..Default::default()
            };
        }
    }
    Ok(result)
}

fn pointwise(node: &Node, output: &Attribute, args: [Value; 2]) -> Value {
    let channel = |i| {
        let v = args[0].component(i);
        match &node.kind {
            Kind::AttributeMath(s) => s.operation.unbounded(v, args[1].component(i)),
            Kind::InvertAttribute => 1. - v,
            Kind::RemapAttribute(curve) => f64::from(curve.apply(v as f32)),
            _ => unreachable!(),
        }
    };
    output.sanitize(if output.data_type.scalar() {
        Value::Number(channel(0))
    } else {
        Value::Channels(
            (0..output.data_type.width())
                .map(|i| channel(i) as f32)
                .collect(),
        )
    })
}

impl Attribute {
    pub(crate) fn filtered_fields(
        scene: &Scene,
        owner: NodeId,
        order: &[&Node],
        domains: &HashMap<NodeId, Element>,
        constants: &HashMap<NodeId, f32>,
    ) -> Result<Self, &'static str> {
        let mesh = MeshCache::default().update(scene, None);
        let mut fields = HashMap::<NodeId, Self>::new();
        let mut remaining = HashMap::<NodeId, usize>::new();
        for n in order.iter().filter(|n| n.kind.attribute_filter()) {
            for id in n.inputs.iter().flatten() {
                *remaining.entry(*id).or_default() += 1;
            }
        }
        for node in order {
            if let Some(data) = node.kind.attribute_data() {
                fields.insert(node.id, data.clone());
                continue;
            }
            let domain = domains[&node.id];
            let mut out = result_type(node, &fields, domain)?;
            let source = input(node, 0, &fields)
                .or_else(|| input(node, 1, &fields))
                .unwrap();
            let args = |key: Option<(&MeshKey, u32)>| {
                [0, 1].map(|slot| {
                    if let Some(f) = input(node, slot, &fields) {
                        return key.map_or_else(
                            || f.settings.default_value.clone(),
                            |(key, i)| f.field(key, i),
                        );
                    }
                    let fallback = if let Kind::AttributeMath(s) = &node.kind {
                        s.values[slot]
                    } else {
                        0.
                    };
                    Value::from(
                        node.inputs
                            .get(slot)
                            .copied()
                            .flatten()
                            .and_then(|id| constants.get(&id).copied())
                            .unwrap_or(fallback),
                    )
                })
            };
            if !matches!(
                node.kind,
                Kind::SmoothAttribute(_) | Kind::ConvertAttribute(_)
            ) {
                out.settings.default_value = pointwise(node, &out, args(None));
            }
            for r in ranges(scene) {
                let key = &r.part.key;
                let n = r.len(domain);
                let mut values = Vec::with_capacity(n);
                match node.kind {
                    Kind::ConvertAttribute(_) if source.domain != domain => {
                        let mut contributors = vec![SmallVec::<[(Value, f32); 4]>::new(); n];
                        incidences(r, &mesh, source.domain, domain, |a, b| {
                            contributors[b].push((source.field(key, a as u32), 1.))
                        });
                        values.extend(
                            contributors
                                .iter()
                                .map(|samples| source.interpolate(samples)),
                        );
                    }
                    Kind::SmoothAttribute(settings) => {
                        let neighbors = Neighbors::new(r, &mesh, domain);
                        values.extend((0..n as u32).map(|i| source.field(key, i)));
                        let mut scratch = Vec::with_capacity(n);
                        let mut samples = Vec::new();
                        for _ in 0..settings.iterations {
                            scratch.clear();
                            for (i, v) in values.iter().enumerate() {
                                samples.clear();
                                let ring = neighbors.ring(i);
                                let w = settings.strength / (ring.len() + 1) as f32;
                                samples.push((v.clone(), 1. - settings.strength + w));
                                samples
                                    .extend(ring.iter().map(|&j| (values[j as usize].clone(), w)));
                                scratch.push(source.interpolate(&samples));
                            }
                            if scratch == values {
                                break;
                            }
                            std::mem::swap(&mut values, &mut scratch);
                        }
                    }
                    Kind::ConvertAttribute(_) => {
                        values.extend((0..n as u32).map(|i| source.field(key, i)))
                    }
                    _ => values
                        .extend((0..n as u32).map(|i| pointwise(node, &out, args(Some((key, i)))))),
                }
                let entries = values.into_iter().enumerate().map(|(i, v)| (i as u32, v));
                if let Some(data) = SelectionPart::from_field(r, &mesh, &out, entries) {
                    out.parts.insert(key.clone(), data);
                }
            }
            if let Some(pivot) = source.individual_pivot {
                out.group_islands(scene, &mesh, owner, pivot);
            }
            for id in node.inputs.iter().flatten() {
                let uses = remaining.get_mut(id).unwrap();
                *uses -= 1;
                if *uses == 0 {
                    fields.remove(id);
                }
            }
            fields.insert(node.id, out);
        }
        Ok(fields.remove(&order.last().unwrap().id).unwrap())
    }
}
