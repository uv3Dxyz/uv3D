//! Geometry conversions consume evaluated inputs in world space. Cache their
//! topology independently of downstream transforms, joins and preview owners.
use super::*;
use crate::geometry::splines::Spline;
use glam::Quat;

mod fields;
mod sweep;

type ResultOf<T> = Result<T, &'static str>;

#[derive(Debug)]
pub(super) struct Cache {
    inputs: Vec<Part>,
    kind: Kind,
    profile_start: Option<usize>,
    mask: ResultOf<Option<Attribute>>,
    result: ResultOf<Vec<OutputPart>>,
}

#[derive(Debug)]
struct OutputPart {
    part: Part,
    // Source indices for transferring fields when the result is baked.
    source: usize,
    mapping: Mapping,
}

#[derive(Debug)]
enum Mapping {
    Chain(Vec<u32>),
    Sweep {
        profile: Option<usize>,
        width: usize,
    },
}

impl Cache {
    pub(super) fn error(&self) -> Option<&'static str> {
        self.result.as_ref().err().copied()
    }
}

impl ModelCache {
    pub(crate) fn convert_geometry(
        &self,
        node: &Node,
        owner: NodeId,
        inputs: Vec<Part>,
        path_count: usize,
        mask: ResultOf<Option<&Attribute>>,
    ) -> Vec<Part> {
        let profile_start = (matches!(node.kind, Kind::CurveToMesh { .. })
            && node.inputs[1].is_some())
        .then_some(path_count);
        let mut caches = self.conversions.borrow_mut();
        if !caches.get(&node.id).is_some_and(|c| {
            c.kind == node.kind
                && c.profile_start == profile_start
                && c.mask.as_ref().map(|m| m.as_ref()).map_err(|&e| e) == mask
                && same_geometry(&c.inputs, &inputs)
                && c.inputs.iter().zip(&inputs).all(|(a, b)| {
                    a.spline == b.spline
                        && a.material == b.material
                        && a.material_ranges == b.material_ranges
                })
        }) {
            let result = match node.kind {
                Kind::MeshToCurve => mask.and_then(|m| trace(node.id, &inputs, m)),
                Kind::CurveToMesh { fill_caps } => {
                    sweep::build(node.id, &inputs, profile_start, fill_caps)
                }
                _ => unreachable!(),
            };
            caches.insert(
                node.id,
                Cache {
                    inputs,
                    kind: node.kind.clone(),
                    profile_start,
                    mask: mask.map(|m| m.cloned()),
                    result,
                },
            );
        }
        let Ok(result) = &caches[&node.id].result else {
            return Vec::new();
        };
        result
            .iter()
            .map(|out| {
                let mut p = out.part.clone();
                p.owner = owner;
                p
            })
            .collect()
    }
}

fn trace(id: NodeId, inputs: &[Part], mask: Option<&Attribute>) -> ResultOf<Vec<OutputPart>> {
    if inputs.is_empty() {
        return Err("Connect a mesh to convert its edges.");
    }
    let mut output = Vec::new();
    let mut count = 0;
    for (index, part) in inputs.iter().enumerate() {
        let selected = match mask {
            None => None,
            Some(a) => match a.parts.get(&part.key) {
                Some(part) => Some(&*part.elements),
                None => continue,
            },
        };
        // Use the same edge numbering as the viewport, including loose edges.
        let generated;
        let (mut positions, edges) = if let Primitive::Obj(Some(data)) = &part.shape {
            (data.positions.clone(), data.topology.edges.as_slice())
        } else {
            generated = Mesh::join(std::slice::from_ref(&part.shape));
            (
                generated.vertices.iter().map(|v| v.position).collect(),
                generated.edges.as_chunks::<2>().0,
            )
        };
        for d in &part.deformations {
            d.apply(&mut positions, |p| p);
        }
        let mut incident = vec![smallvec::SmallVec::<[usize; 2]>::new(); positions.len()];
        let mut used = vec![false; edges.len()];
        let mut include = |i: usize| {
            let [a, b] = edges[i];
            incident[a as usize].push(i);
            incident[b as usize].push(i);
        };
        if let Some(selected) = selected {
            for &i in selected {
                if i as usize >= edges.len() {
                    return Err("The edge selection no longer matches the mesh.");
                }
                include(i as usize);
            }
        } else {
            for i in 0..edges.len() {
                include(i);
            }
        }
        // Walk endpoints and junctions first. Every unused edge left in the
        // second pass belongs to a closed component with degree two throughout.
        for loops in [false, true] {
            for (start, links) in incident.iter().enumerate() {
                if (links.len() == 2) != loops {
                    continue;
                }
                for &first in links {
                    if used[first] {
                        continue;
                    }
                    let mut edge = first;
                    let mut v = start as u32;
                    let mut vertices = vec![v];
                    let cyclic = loop {
                        used[edge] = true;
                        let [a, b] = edges[edge];
                        v = if a == v { b } else { a };
                        if v == start as u32 {
                            break true;
                        }
                        vertices.push(v);
                        let next = &incident[v as usize];
                        if next.len() != 2 {
                            break false;
                        }
                        edge = if next[0] == edge { next[1] } else { next[0] };
                    };
                    count += vertices.len();
                    check_size(count, 0)?;
                    let spline = Spline::polyline(
                        vertices.iter().map(|&v| {
                            part.model
                                .transform_point3(positions[v as usize].into())
                                .into()
                        }),
                        cyclic,
                    );
                    if !spline.valid() {
                        return Err("The edge chain contains invalid control points.");
                    }
                    let material = match part
                        .material_ranges
                        .partition_point(|r| r.start <= start as u32)
                    {
                        0 => part.material,
                        i => part.material_ranges[i - 1].material,
                    };
                    let mut curve =
                        Part::new(id, id, vec![index, first], spline.controls(), material);
                    curve.spline = Some(Arc::new(spline));
                    output.push(OutputPart {
                        part: curve,
                        source: index,
                        mapping: Mapping::Chain(vertices),
                    });
                }
            }
        }
    }
    Ok(output)
}
