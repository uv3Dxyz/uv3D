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
    #[serde(skip)]
    checked: Arc<std::sync::Mutex<(std::sync::Weak<crate::obj::ObjTopology>, bool)>>,
}

impl Layer {
    // Saving a project serializes the layer and its source independently.
    // Compare their connectivity once, even when the loaded Arcs differ.
    fn matches(&self, key: &MeshKey) -> bool {
        let (Some(a), Some(b)) = (&self.key.obj, &key.obj) else {
            return self.key == *key;
        };
        if self.key.source != key.source
            || self.key.slots != key.slots
            || self.key.resolution != key.resolution
        {
            return false;
        }
        if Arc::ptr_eq(a, b) {
            return true;
        }
        let mut memo = self.checked.lock().unwrap();
        if memo.0.as_ptr() != Arc::as_ptr(b) {
            *memo = (Arc::downgrade(b), a == b);
        }
        memo.1
    }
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
            .filter(|layer| !parts.iter().any(|p| layer.matches(&p.key)))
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

    // The active Sculpt node is the last operation on each of its parts.
    // Preserve upstream sculpt layers when recovering its input geometry.
    pub fn strip(&self, parts: &mut [Part]) {
        for p in parts {
            if let Some(last) = p.deformations.last()
                && self
                    .layers
                    .iter()
                    .any(|l| Arc::ptr_eq(&l.offsets, &last.positions) && l.matches(&p.key))
            {
                p.deformations.pop();
            }
        }
    }

    // Merge sorted changes with the immutable undo snapshot in one pass.
    // Return the new totals, including vertices that returned to zero.
    pub fn accumulate(&mut self, key: &MeshKey, changes: &mut [(u32, Vec3)]) {
        if changes.is_empty() {
            return;
        }
        let old = self.layers.iter().find(|l| l.matches(key));
        let count = old.map_or(0, |l| l.vertices.len());
        let mut vertices = Vec::with_capacity(count + changes.len());
        let mut offsets = Vec::with_capacity(count + changes.len());
        let mut cursor = 0;
        for (i, d) in changes {
            if let Some(l) = old {
                let start = cursor;
                while cursor < count && l.vertices[cursor] < *i {
                    cursor += 1;
                }
                vertices.extend_from_slice(&l.vertices[start..cursor]);
                offsets.extend_from_slice(&l.offsets[start..cursor]);
                if l.vertices.get(cursor) == Some(i) {
                    let before = Vec3::from(l.offsets[cursor]);
                    let sum = before + *d;
                    *d = if sum.length_squared().is_finite() {
                        sum
                    } else {
                        before
                    };
                    cursor += 1;
                }
            }
            if *d != Vec3::ZERO {
                vertices.push(*i);
                offsets.push(d.to_array());
            }
        }
        if let Some(l) = old {
            vertices.extend_from_slice(&l.vertices[cursor..]);
            offsets.extend_from_slice(&l.offsets[cursor..]);
        }
        self.layers.retain(|l| !l.matches(key));
        if !vertices.is_empty() {
            self.layers.push(Layer {
                checked: Default::default(),
                key: key.clone(),
                vertices: vertices.into(),
                offsets: offsets.into(),
            });
        }
    }

    #[cfg(test)]
    pub fn set_offsets(&mut self, key: &MeshKey, values: &BTreeMap<u32, Vec3>) {
        self.layers.retain(|l| !l.matches(key));
        self.accumulate(
            key,
            &mut values.iter().map(|(&i, &v)| (i, v)).collect::<Vec<_>>(),
        );
    }

    pub fn apply(&self, parts: &mut [Part]) {
        for part in parts {
            let Some(layer) = self.layers.iter().find(|l| l.matches(&part.key)) else {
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
