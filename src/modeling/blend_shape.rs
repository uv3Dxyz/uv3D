//! Relative shape keys. Cache each evaluated offset independently so a
//! weight drag only mixes vertex deltas and never rebuilds target meshes.
use super::*;
use deform::{Changes, ResultOf, evaluated, matching_topology, world};

pub(crate) struct ShapeInput<'a> {
    pub id: NodeId,
    pub weight: f32,
    pub parts: &'a [Part],
    pub mask: ResultOf<Option<Attribute>>,
}

struct Target {
    parts: Vec<Part>,
    delta: ResultOf<Vec<Vec3>>,
    mask: ResultOf<Option<Attribute>>,
}

impl Target {
    fn error(&self) -> Option<&'static str> {
        self.delta
            .as_ref()
            .err()
            .or_else(|| self.mask.as_ref().err())
            .copied()
    }
}

pub(super) struct Cache {
    base: Vec<Part>,
    mesh: Arc<Mesh>,
    rest: ResultOf<Vec<Vec3>>,
    targets: HashMap<NodeId, Target>,
    active: Vec<(NodeId, f32)>,
    output: ResultOf<Changes>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlendShape")
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

impl Cache {
    fn new(base: &[Part]) -> Self {
        let mesh = evaluated(base);
        let rest = if mesh.vertices.is_empty() {
            Err("Connect a mesh with vertices to Deform.")
        } else {
            world(&mesh, base)
        };
        Self {
            base: base.to_vec(),
            mesh,
            rest,
            targets: HashMap::new(),
            active: Vec::new(),
            output: Ok(Vec::new()),
        }
    }

    fn offsets(&self, parts: &[Part]) -> ResultOf<Vec<Vec3>> {
        let rest = self.rest.as_ref().map_err(|&e| e)?;
        if parts.is_empty() {
            return Err("The target has no geometry.");
        }
        let mesh = evaluated(parts);
        if !matching_topology(&self.mesh, &self.base, &mesh, parts) {
            return Err("Use the same vertex indices and face connectivity as Deform.");
        }
        let mut delta = world(&mesh, parts)?;
        for (v, base) in delta.iter_mut().zip(rest) {
            *v -= *base;
        }
        Ok(delta)
    }

    fn mix(&self) -> ResultOf<Changes> {
        let rest = self.rest.as_ref().map_err(|&e| e)?;
        // Each target is independent. A bad pairing must not turn a masked
        // shape into a full-strength one or suppress other valid shapes.
        let mut combined = vec![Vec3::ZERO; rest.len()];
        for &(id, weight) in &self.active {
            let target = &self.targets[&id];
            let (Ok(offsets), Ok(mask)) = (&target.delta, &target.mask) else {
                continue;
            };
            if let Some(mask) = mask {
                let mut first = 0;
                for part in &self.base {
                    let count = part.shape.counts().0 as usize;
                    if let Some(selection) = mask.parts.get(&part.key) {
                        for (index, influence) in selection.entries() {
                            if index as usize >= count {
                                return Err("A vertex attribute no longer matches the base mesh.");
                            }
                            let i = first + index as usize;
                            combined[i] += offsets[i] * (weight * influence.clamp(0., 1.));
                        }
                    }
                    first += count;
                }
            } else {
                for (delta, offset) in combined.iter_mut().zip(offsets) {
                    *delta += *offset * weight;
                }
            }
        }
        deform::apply(&self.base, None, |i, _| {
            Ok((combined[i] != Vec3::ZERO).then(|| rest[i] + combined[i]))
        })
    }

    pub(super) fn error(&self) -> Option<&'static str> {
        self.output.as_ref().err().copied().or_else(|| {
            self.active
                .iter()
                .find_map(|(id, _)| self.targets[id].error())
        })
    }
}

impl ModelCache {
    pub fn shape_error(&self, node: NodeId, target: NodeId) -> Option<&'static str> {
        let blends = self.blends.borrow();
        let cache = blends.get(&node)?;
        cache.rest.as_ref().ok()?;
        cache.targets.get(&target)?.error()
    }

    pub(crate) fn blend_shape(&self, id: NodeId, base: &mut [Part], shapes: Vec<ShapeInput<'_>>) {
        let mut caches = self.blends.borrow_mut();
        if shapes.is_empty() {
            caches.remove(&id);
            return;
        }
        let cache = caches.entry(id).or_insert_with(|| Cache::new(base));
        if !same_geometry(&cache.base, base) {
            *cache = Cache::new(base);
        }
        let mut changed = false;
        let count = shapes.len();
        for (
            i,
            ShapeInput {
                id: target,
                weight,
                parts,
                mut mask,
            },
        ) in shapes.into_iter().enumerate()
        {
            if let Ok(Some(data)) = &mask
                && !data.parts.is_empty()
                && !base.iter().any(|part| data.parts.contains_key(&part.key))
            {
                mask = Err("The vertex attribute no longer matches the base mesh.");
            }
            if cache
                .targets
                .get(&target)
                .is_none_or(|t| !same_geometry(&t.parts, parts))
            {
                let delta = cache.offsets(parts);
                cache.targets.insert(
                    target,
                    Target {
                        parts: parts.to_vec(),
                        delta,
                        mask,
                    },
                );
                changed = true;
            } else if cache.targets[&target].mask != mask {
                cache.targets.get_mut(&target).unwrap().mask = mask;
                changed = true;
            }
            if cache.active.get(i) != Some(&(target, weight)) {
                cache.active.truncate(i);
                cache.active.push((target, weight));
                changed = true;
            }
        }
        if changed || count != cache.active.len() {
            cache.active.truncate(count);
            if cache.targets.len() > count {
                cache
                    .targets
                    .retain(|id, _| cache.active.iter().any(|(key, _)| key == id));
            }
            cache.output = cache.mix();
        }
        if let Ok(changes) = &cache.output {
            for (index, change) in changes {
                base[*index].deformations.push(change.clone());
            }
        }
    }
}
