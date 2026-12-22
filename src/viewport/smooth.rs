use super::elements::Range as PartRange;
use crate::{
    geometry::Mesh,
    graph::{Attribute, AttributeType, Element, MeshKey, Smooth, Value},
};
use smallvec::SmallVec;

// Build one ring per element in the mesh's own index space. Join inputs never
// share neighbors, even when their positions are identical.
pub(super) struct Neighbors(Vec<SmallVec<[u32; 4]>>);

impl Neighbors {
    pub(super) fn new(part: PartRange<'_>, mesh: &Mesh, domain: Element) -> Self {
        let mut neighbors = vec![SmallVec::<[u32; 4]>::new(); part.len(domain)];
        let mut connect = |a: usize, b: usize| {
            neighbors[a].push(b as u32);
            neighbors[b].push(a as u32);
        };
        match domain {
            Element::Vertex => {
                for i in 0..part.len(Element::Edge) {
                    let [a, b] = part.edge_vertices(mesh, i);
                    connect(a - part.first, b - part.first);
                }
            }
            Element::Edge => {
                let mut incident = vec![SmallVec::<[usize; 4]>::new(); part.len(Element::Vertex)];
                for i in 0..part.len(domain) {
                    let [a, b] = part.edge_vertices(mesh, i);
                    for v in [a, b] {
                        let edges = &mut incident[v - part.first];
                        for &other in edges.iter() {
                            connect(i, other);
                        }
                        edges.push(i);
                    }
                }
            }
            Element::Face => {
                let mut borders = ahash::HashMap::<_, SmallVec<[usize; 2]>>::default();
                borders.reserve(part.len(Element::Edge));
                for i in 0..part.len(domain) {
                    let face = mesh.faces.get(part.face + i);
                    for j in 0..face.len() {
                        let (u, v) = (face[j], face[(j + 1) % face.len()]);
                        // A non-manifold edge may have more than two faces.
                        let faces = borders.entry((u.min(v), u.max(v))).or_default();
                        for &other in faces.iter() {
                            connect(i, other);
                        }
                        faces.push(i);
                    }
                }
                // A pair sharing multiple edges still counts as one neighbor.
                for ring in &mut neighbors {
                    ring.sort_unstable();
                    ring.dedup();
                }
            }
        }
        Self(neighbors)
    }

    pub(super) fn ring(&self, index: usize) -> &[u32] {
        &self.0[index]
    }

    pub(super) fn average(
        &self,
        index: u32,
        field: &Attribute,
        key: &MeshKey,
        base: &Value,
    ) -> Value {
        let ring = &self.0[index as usize];
        if field.data_type == AttributeType::Boolean {
            let sum = ring
                .iter()
                .map(|&i| field.field(key, i).scalar())
                .sum::<f32>();
            let half = ring.len() as f32 * 0.5;
            return if sum == half {
                base.clone()
            } else {
                Value::Number(f64::from(sum > half))
            };
        }
        let samples = std::iter::once((base.clone(), 1.))
            .chain(ring.iter().map(|&i| (field.field(key, i), 1.)))
            .collect::<Vec<_>>();
        field.interpolate(&samples)
    }

    pub(super) fn smooth(&self, values: &mut Vec<f32>, settings: Smooth) {
        // Read a frozen prior pass so element ordering cannot bias diffusion.
        if settings.strength == 0. {
            return;
        }
        let mut next = vec![0.; values.len()];
        for _ in 0..settings.iterations {
            for (i, ring) in self.0.iter().enumerate() {
                let sum = ring.iter().map(|&j| values[j as usize]).sum::<f32>();
                let mean = (sum + values[i]) / (ring.len() + 1) as f32;
                next[i] = values[i] + settings.strength * (mean - values[i]);
            }
            if next == *values {
                break;
            }
            std::mem::swap(&mut next, values);
        }
    }
}
