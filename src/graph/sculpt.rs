use super::*;
mod paint;
mod project;
pub use paint::{PaintField, SurfacePaint};
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SculptLayer {
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub strength: f32,
    offsets: Offsets,
}

impl SculptLayer {
    fn new(index: usize) -> Self {
        Self {
            name: format!("Layer {index}"),
            visible: true,
            locked: false,
            strength: 1.,
            offsets: Offsets::default(),
        }
    }

    pub fn count(&self) -> usize {
        self.offsets.count()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "StoredSculpt")]
pub struct Sculpt {
    stack: Vec<SculptLayer>,
    active: usize,
    pub paint: Arc<Vec<SurfacePaint>>,
    #[serde(skip)]
    composite: Arc<OnceLock<Offsets>>,
}

#[derive(Default, Deserialize)]
struct StoredSculpt {
    // Older projects stored one list of per-mesh offsets.
    #[serde(default)]
    layers: Vec<Layer>,
    stack: Option<Vec<SculptLayer>>,
    #[serde(default)]
    active: usize,
    #[serde(default)]
    paint: Arc<Vec<SurfacePaint>>,
}

impl From<StoredSculpt> for Sculpt {
    fn from(file: StoredSculpt) -> Self {
        let stack = file.stack.unwrap_or_else(|| {
            let mut first = SculptLayer::new(1);
            first.offsets.layers = file.layers;
            vec![first]
        });
        Self {
            stack,
            active: file.active,
            paint: file.paint,
            composite: Default::default(),
        }
    }
}

impl Default for Sculpt {
    fn default() -> Self {
        StoredSculpt::default().into()
    }
}

impl PartialEq for Sculpt {
    fn eq(&self, other: &Self) -> bool {
        self.active == other.active
            && self.stack == other.stack
            && (Arc::ptr_eq(&self.paint, &other.paint) || self.paint == other.paint)
    }
}

impl Sculpt {
    pub fn layers(&self) -> &[SculptLayer] {
        &self.stack
    }
    pub fn active(&self) -> usize {
        self.active
    }
    pub fn select(&mut self, index: usize) {
        if index < self.stack.len() {
            self.active = index;
        }
    }
    pub fn edit(&mut self, index: usize, edit: impl FnOnce(&mut SculptLayer)) {
        let layer = &mut self.stack[index];
        let old = (layer.visible, layer.strength);
        edit(layer);
        if old != (layer.visible, layer.strength) {
            self.invalidate();
        }
    }
    pub fn add(&mut self, duplicate: bool) {
        let layer = if duplicate {
            let mut copy = self.stack[self.active].clone();
            copy.name.push_str(" copy");
            copy
        } else {
            SculptLayer::new(self.stack.len() + 1)
        };
        self.active += 1;
        self.stack.insert(self.active, layer);
        self.invalidate();
    }
    pub fn reorder(&mut self, target: usize) {
        if target < self.stack.len() {
            self.stack.swap(self.active, target);
            self.active = target;
            self.invalidate();
        }
    }
    pub fn remove(&mut self, clear_only: bool) {
        if self.stack[self.active].locked {
            return;
        }
        if clear_only || self.stack.len() == 1 {
            self.stack[self.active].offsets = Default::default();
        } else {
            self.stack.remove(self.active);
            self.active = self.active.saturating_sub(1);
        }
        self.invalidate();
    }
    pub fn can_merge(&self) -> bool {
        self.active > 0
            && self.stack[self.active - 1..=self.active]
                .iter()
                .all(|l| l.visible && !l.locked)
    }
    pub fn merge_down(&mut self) {
        if self.can_merge() {
            let merged = Self::combine(&self.stack[self.active - 1..=self.active]);
            self.remove(false);
            self.stack[self.active].offsets = merged;
            self.stack[self.active].strength = 1.;
        }
    }
    pub fn influence(&self) -> f32 {
        let l = &self.stack[self.active];
        if l.visible && !l.locked {
            l.strength
        } else {
            0.
        }
    }
    pub fn active_delta(&self, key: &MeshKey, i: u32) -> Vec3 {
        self.stack[self.active].offsets.get(key, i)
    }
    pub fn count(&self) -> usize {
        self.stack.iter().map(SculptLayer::count).sum()
    }
    pub fn inactive_count(&self, parts: &[Part]) -> usize {
        self.stack
            .iter()
            .map(|l| l.offsets.inactive_count(parts))
            .sum()
    }
    pub(super) fn valid(&self) -> bool {
        let mut keys = std::collections::BTreeSet::new();
        self.active < self.stack.len()
            && self
                .stack
                .iter()
                .all(|l| (-2.0..=2.).contains(&l.strength) && l.offsets.valid())
            && self.paint.iter().all(|p| keys.insert(&p.key) && p.valid())
    }
    pub(super) fn remap(&mut self, sources: &HashMap<NodeId, NodeId>) {
        for layer in &mut self.stack {
            layer.offsets.remap(sources);
        }
        for p in Arc::make_mut(&mut self.paint) {
            if let Some(&id) = sources.get(&p.key.source) {
                p.key.source = id;
            }
        }
        self.invalidate();
    }
    fn invalidate(&mut self) {
        self.composite = Default::default();
    }
    fn combine(layers: &[SculptLayer]) -> Offsets {
        let mut result = Offsets::default();
        for layer in layers.iter().filter(|l| l.visible && l.strength != 0.) {
            if result.layers.is_empty() && layer.strength == 1. {
                result = layer.offsets.clone();
                continue;
            }
            for part in &layer.offsets.layers {
                let mut deltas: Vec<_> = part
                    .vertices
                    .iter()
                    .zip(part.offsets.iter())
                    .map(|(&i, &d)| (i, Vec3::from(d) * layer.strength))
                    .collect();
                result.accumulate(&part.key, &mut deltas);
            }
        }
        result
    }
    fn result(&self) -> &Offsets {
        self.composite.get_or_init(|| Self::combine(&self.stack))
    }
    pub fn apply(&self, parts: &mut [Part]) {
        self.result().apply(parts);
        for part in parts {
            if let Some(p) = self.surface(&part.key)
                && !p.colors.empty()
            {
                part.paint = p.colors.clone();
            }
        }
    }
    pub fn strip(&self, parts: &mut [Part]) {
        self.result().strip(parts);
    }
    pub fn accumulate(&mut self, key: &MeshKey, changes: &mut [(u32, Vec3)]) {
        if changes.is_empty() || self.influence() == 0. {
            return;
        }
        self.stack[self.active].offsets.accumulate(key, changes);
        self.invalidate();
        if self.stack.len() > 1 || self.influence() != 1. {
            let offsets = self.result();
            for (i, d) in changes {
                *d = offsets.get(key, *i);
            }
        }
    }
    #[cfg(test)]
    pub fn set_offsets(&mut self, key: &MeshKey, values: &BTreeMap<u32, Vec3>) {
        self.stack[self.active].offsets.set_offsets(key, values);
        self.invalidate();
    }
}

// Each mesh in a join has its own local vertex indices. Keeping the topology
// with the offsets lets edits go dormant when the input changes resolution.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Offsets {
    layers: Vec<Layer>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Layer {
    key: MeshKey,
    vertices: Arc<[u32]>,
    offsets: Arc<[[f32; 3]]>,
    #[serde(skip)]
    checked: TopologyCheck,
}

impl Layer {
    fn matches(&self, key: &MeshKey) -> bool {
        self.checked.matches(&self.key, key)
    }
}

#[derive(Clone, Debug, Default)]
struct TopologyCheck(Arc<std::sync::Mutex<(std::sync::Weak<crate::obj::ObjTopology>, bool)>>);

impl TopologyCheck {
    // Saving a project serializes the layer and its source independently.
    // Compare their connectivity once, even when the loaded Arcs differ.
    fn matches(&self, stored: &MeshKey, key: &MeshKey) -> bool {
        let (Some(a), Some(b)) = (&stored.obj, &key.obj) else {
            return *stored == *key;
        };
        if stored.source != key.source
            || stored.slots != key.slots
            || stored.resolution != key.resolution
        {
            return false;
        }
        if Arc::ptr_eq(a, b) {
            return true;
        }
        let mut memo = self.0.lock().unwrap();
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

impl Offsets {
    fn get(&self, key: &MeshKey, i: u32) -> Vec3 {
        self.layers
            .iter()
            .find(|l| l.matches(key))
            .and_then(|l| {
                l.vertices
                    .binary_search(&i)
                    .ok()
                    .map(|j| Vec3::from(l.offsets[j]))
            })
            .unwrap_or_default()
    }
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
