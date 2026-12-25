//! Position smoothing in each mesh part's local axes. The smoothing nodes
//! share influence validation, input caching and sparse position layers.
mod corrective;
use super::{
    deform::{self, Changes, ResultOf},
    *,
};
pub use corrective::{CorrectiveSmooth, SmoothType};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmoothMesh {
    pub factor: f32,
    pub iterations: u32,
    pub axes: [bool; 3],
}

impl SmoothMesh {
    pub const MAX_ITERATIONS: u32 = 1000;

    pub fn valid(self) -> bool {
        self.factor.is_finite() && (1..=Self::MAX_ITERATIONS).contains(&self.iterations)
    }
}

impl Default for SmoothMesh {
    fn default() -> Self {
        Self {
            factor: 0.5,
            iterations: 1,
            axes: [true; 3],
        }
    }
}

pub(super) const STALE: &str = "The Vertex Attribute no longer matches the input mesh.";

// One contiguous range per vertex. Build it only when the mesh changes,
// so editing Factor, Iterations or the influence doesn't rebuild adjacency.
#[derive(Debug)]
struct Input {
    points: Vec<Vec3>,
    offsets: Vec<usize>,
    neighbors: Vec<u32>,
}

impl Input {
    fn new(parts: &[Part]) -> Self {
        Self::from_mesh(&deform::evaluated(parts))
    }

    fn from_mesh(mesh: &Mesh) -> Self {
        let points: Vec<Vec3> = mesh.vertices.iter().map(|v| v.position.into()).collect();
        let mut offsets = vec![0usize; points.len() + 1];
        for &v in mesh.edges.iter() {
            offsets[v as usize + 1] += 1;
        }
        for i in 1..offsets.len() {
            offsets[i] += offsets[i - 1];
        }
        let mut cursor = offsets.clone();
        let mut neighbors = vec![0; mesh.edges.len()];
        for &[a, b] in mesh.edges.as_chunks::<2>().0 {
            for (v, other) in [(a, b), (b, a)] {
                let next = &mut cursor[v as usize];
                neighbors[*next] = other;
                *next += 1;
            }
        }
        Self {
            points,
            offsets,
            neighbors,
        }
    }

    fn ring(&self, index: usize) -> &[u32] {
        &self.neighbors[self.offsets[index]..self.offsets[index + 1]]
    }

    fn evaluate(
        &self,
        parts: &[Part],
        settings: SmoothMesh,
        mask: Option<&Attribute>,
    ) -> ResultOf<Changes> {
        let mut changes = Vec::new();
        let mut first = 0;
        let axes = glam::BVec3::from_array(settings.axes);
        let mut points = std::borrow::Cow::Borrowed(self.points.as_slice());
        for (index, part) in parts.iter().enumerate() {
            let count = part.shape.counts().0;
            let base = first;
            first += count as usize;
            let selection = mask.and_then(|m| m.parts.get(&part.key));
            if mask.is_some() && selection.is_none() {
                continue;
            }
            let size = selection.map_or(count as usize, |s| s.elements.len());
            let mut ids = Vec::with_capacity(size);
            let mut rates = Vec::with_capacity(size);
            for slot in 0..size {
                let id = selection.map_or(slot as u32, |s| s.elements[slot]);
                if id >= count {
                    return Err(STALE);
                }
                let degree = self.ring(base + id as usize).len();
                if degree == 0 {
                    continue;
                }
                let weight = selection
                    .and_then(|s| s.values.get(slot))
                    .copied()
                    .unwrap_or(1.)
                    .clamp(0., 1.);
                if weight == 0. {
                    continue;
                }
                ids.push(id);
                // Averaging incident edge midpoints moves halfway toward
                // the mean of the adjacent vertices at unit factor.
                rates.push(0.5 * settings.factor * weight / degree as f32);
            }
            if ids.is_empty() {
                continue;
            }
            // Stage a complete pass before committing it. Fixed vertices
            // remain neighbors, even when the mask covers only one vertex.
            let accelerated = if parts.len() == 1 {
                crate::modifiers::smooth(
                    &points,
                    &self.offsets,
                    &self.neighbors,
                    &ids,
                    &rates,
                    settings.axes,
                    settings.iterations,
                )
            } else {
                None
            };
            let mut next = accelerated.unwrap_or_else(|| Vec::with_capacity(ids.len()));
            let passes = if next.is_empty() {
                settings.iterations
            } else {
                0
            };
            for pass in 1..=passes {
                next.clear();
                let mut changed = false;
                for (&id, &rate) in ids.iter().zip(&rates) {
                    let i = base + id as usize;
                    let p = points[i];
                    let delta = self
                        .ring(i)
                        .iter()
                        .map(|&j| points[j as usize] - p)
                        .sum::<Vec3>();
                    let q = Vec3::select(axes, p + delta * rate, p);
                    if !q.length_squared().is_finite() {
                        return Err(
                            "Smoothing exceeded the coordinate range. Reduce Factor or Iterations.",
                        );
                    }
                    changed |= p != q;
                    next.push(q.to_array());
                }
                if !changed || pass == settings.iterations {
                    break;
                }
                let updated = points.to_mut();
                for (&id, &p) in ids.iter().zip(&next) {
                    updated[base + id as usize] = p.into();
                }
            }
            // Flat regions can remain fixed even at full influence. Keep the
            // replacement layer sparse and count only vertices that moved.
            let mut moved = 0;
            for i in 0..ids.len() {
                if next[i] != self.points[base + ids[i] as usize].to_array() {
                    ids[moved] = ids[i];
                    next[moved] = next[i];
                    moved += 1;
                }
            }
            if moved > 0 {
                ids.truncate(moved);
                next.truncate(moved);
                changes.push((index, Deformation::replace(ids, next)));
            }
        }
        Ok(changes)
    }
}

#[derive(Debug)]
enum Kernel {
    Uniform(Option<Input>),
    Laplacian(Option<laplacian::Input>),
    Corrective(Option<Box<corrective::Input>>),
}

#[derive(Debug)]
pub(super) struct Cache {
    parts: Vec<Part>,
    kernel: Kernel,
    settings: Kind,
    mask: Option<Attribute>,
    pub(super) output: ResultOf<Changes>,
}

impl Cache {
    fn update(&mut self) -> ResultOf<Changes> {
        if self.parts.is_empty() {
            return Err("Connect a mesh to smooth.");
        }
        if let Some(mask) = &self.mask {
            if mask.parts.is_empty() {
                return Ok(Vec::new());
            }
            if !self.parts.iter().any(|p| mask.parts.contains_key(&p.key)) {
                return Err(STALE);
            }
        }
        let parts = &self.parts;
        let mask = self.mask.as_ref();
        match (&mut self.kernel, &self.settings) {
            (Kernel::Uniform(input), Kind::SmoothMesh(s)) => {
                if s.factor == 0. || !s.axes.contains(&true) {
                    return Ok(Vec::new());
                }
                input
                    .get_or_insert_with(|| Input::new(parts))
                    .evaluate(parts, *s, mask)
            }
            (Kernel::Laplacian(input), Kind::LaplacianSmooth(s)) => {
                if (s.factor == 0. && s.border == 0.)
                    || !s.axes.contains(&true)
                    || s.iterations == 0
                {
                    return Ok(Vec::new());
                }
                input
                    .get_or_insert_with(|| laplacian::Input::new(parts))
                    .evaluate(parts, *s, mask)
            }
            (Kernel::Corrective(input), Kind::CorrectiveSmooth(s)) => {
                if s.factor == 0.
                    || s.iterations == 0
                    || (s.rest_identity() && parts.iter().all(|p| p.deformations.is_empty()))
                {
                    return Ok(Vec::new());
                }
                input
                    .get_or_insert_with(|| Box::new(corrective::Input::new(parts)))
                    .evaluate(parts, *s, mask)
            }
            _ => unreachable!("Smoothing kernel and node must agree"),
        }
    }
}

impl ModelCache {
    pub(crate) fn smooth_mesh(&self, node: &Node, parts: &mut [Part], mask: Option<&Attribute>) {
        let id = node.id;
        let mut caches = self.smoothing.borrow_mut();
        let changed = caches.get(&id).is_none_or(|c| {
            std::mem::discriminant(&c.settings) != std::mem::discriminant(&node.kind)
                || c.parts.len() != parts.len()
                || c.parts
                    .iter()
                    .zip(parts.iter())
                    .any(|(a, b)| a.key != b.key || a.shape != b.shape)
        });
        if changed {
            caches.insert(
                id,
                Cache {
                    parts: parts.to_vec(),
                    kernel: match node.kind {
                        Kind::SmoothMesh(_) => Kernel::Uniform(None),
                        Kind::LaplacianSmooth(_) => Kernel::Laplacian(None),
                        Kind::CorrectiveSmooth(_) => Kernel::Corrective(None),
                        _ => unreachable!(),
                    },
                    settings: node.kind.clone(),
                    mask: None,
                    output: Ok(Vec::new()),
                },
            );
        }
        let cache = caches.get_mut(&id).unwrap();
        let pose_changed = cache
            .parts
            .iter()
            .zip(parts.iter())
            .any(|(a, b)| a.deformations != b.deformations);
        if pose_changed {
            cache.parts.clone_from_slice(parts);
            // Corrective smoothing is built on undeformed coordinates.
            // New poses reuse the original topology and rest detail.
            match &mut cache.kernel {
                Kernel::Uniform(input) => *input = None,
                Kernel::Laplacian(input) => *input = None,
                Kernel::Corrective(_) => {}
            }
        }
        if changed || pose_changed || node.kind != cache.settings || mask != cache.mask.as_ref() {
            cache.settings = node.kind.clone();
            cache.mask = mask.cloned();
            cache.output = cache.update();
        }
        if let Ok(changes) = &cache.output {
            for (i, change) in changes {
                parts[*i].deformations.push(change.clone());
            }
        }
    }

    pub(crate) fn smoothed_count(&self, id: NodeId) -> usize {
        self.smoothing
            .borrow()
            .get(&id)
            .and_then(|c| c.output.as_ref().ok())
            .map_or(0, |changes| {
                changes
                    .iter()
                    .map(|(_, change)| change.vertices.len())
                    .sum()
            })
    }
}
