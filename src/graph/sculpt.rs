use super::*;

// Each mesh in a join has its own local vertex indices. Keeping the topology
// with the offsets lets edits go dormant when the input changes resolution.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sculpt {
    layers: Vec<Layer>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Layer {
    key: MeshKey,
    vertices: Arc<[u32]>,
    offsets: Arc<[[f32; 3]]>,
}

impl PartialEq for Layer {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && same_buffer(&self.vertices, &other.vertices)
            && same_buffer(&self.offsets, &other.offsets)
    }
}

impl Sculpt {
    pub fn count(&self) -> usize {
        self.layers.iter().map(|layer| layer.vertices.len()).sum()
    }

    pub fn inactive_count(&self, parts: &[Part]) -> usize {
        self.layers
            .iter()
            .filter(|layer| !parts.iter().any(|p| p.key == layer.key))
            .map(|layer| layer.vertices.len())
            .sum()
    }

    pub(super) fn valid(&self) -> bool {
        let mut keys = std::collections::BTreeSet::new();
        self.layers.iter().all(|l| {
            keys.insert(&l.key)
                && l.vertices.len() == l.offsets.len()
                && l.vertices.windows(2).all(|pair| pair[0] < pair[1])
                && l.key
                    .shape()
                    .is_ok_and(|s| l.vertices.last().is_some_and(|&i| i < s.counts().0))
                && l.offsets
                    .iter()
                    .all(|&d| Vec3::from(d).length_squared().is_finite())
        })
    }

    pub(super) fn remap(&mut self, sources: &HashMap<NodeId, NodeId>) {
        for layer in &mut self.layers {
            if let Some(&id) = sources.get(&layer.key.source) {
                layer.key.source = id;
            }
        }
    }

    pub fn offsets(&self, key: &MeshKey) -> BTreeMap<u32, Vec3> {
        self.layers
            .iter()
            .find(|l| l.key == *key)
            .map(|l| {
                l.vertices
                    .iter()
                    .copied()
                    .zip(l.offsets.iter().copied().map(Vec3::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_offsets(&mut self, key: &MeshKey, values: &BTreeMap<u32, Vec3>) {
        let (vertices, offsets): (Vec<_>, Vec<_>) = values
            .iter()
            .filter(|&(_, &v)| v != Vec3::ZERO)
            .map(|(&i, &v)| (i, v.to_array()))
            .unzip();
        self.layers.retain(|l| l.key != *key);
        if !vertices.is_empty() {
            self.layers.push(Layer {
                key: key.clone(),
                vertices: vertices.into(),
                offsets: offsets.into(),
            });
        }
    }

    pub fn apply(&self, parts: &mut [Part]) {
        for part in parts {
            let Some(layer) = self.layers.iter().find(|l| l.key == part.key) else {
                continue;
            };
            part.deformations.push(Deformation {
                vertices: layer.vertices.clone(),
                weights: Arc::default(),
                matrix: Mat4::IDENTITY,
                positions: layer.offsets.clone(),
                additive: true,
            });
        }
    }
}
