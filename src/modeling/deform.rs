//! Common input validation, automatic rebinding, and sparse vertex influence
//! for Surface Deform and Mesh Deform. Only Deform contributes output parts.
use super::*;

const TOPOLOGY: &str = "Source and Target need matching vertex indices and face connectivity.";
pub(super) type ResultOf<T> = Result<T, &'static str>;
pub(super) type Changes = Vec<(usize, Deformation)>;
const STALE_MASK: &str = "The Vertex Attribute no longer matches the Deform mesh.";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Settings {
    Morph(TransferMorphs),
    Surface(SurfaceDeform),
    Mesh(MeshDeform),
}

impl Settings {
    fn strength(self) -> f32 {
        match self {
            Self::Morph(s) => s.strength,
            Self::Surface(s) => s.strength,
            Self::Mesh(s) => s.strength,
        }
    }

    fn bind(self, source: &Mesh, rest: &[Vec3], points: Vec<Vec3>) -> ResultOf<Binding> {
        match self {
            Self::Morph(s) => {
                resample::MorphBinding::new(source, rest, points, s).map(Binding::Morph)
            }
            Self::Surface(_) => surface::Binding::new(source, rest, points).map(Binding::Surface),
            Self::Mesh(_) => cage::Binding::new(source, rest, points).map(Binding::Mesh),
        }
    }
}

enum Binding {
    Morph(resample::MorphBinding),
    Surface(surface::Binding),
    Mesh(cage::Binding),
}

impl Binding {
    fn evaluate(
        &self,
        rest: &[Vec3],
        target: &[Vec3],
        deform: &[Part],
        settings: Settings,
        mask: Option<&Attribute>,
    ) -> ResultOf<Changes> {
        apply(deform, mask, |index, influence| match (self, settings) {
            (Self::Morph(binding), Settings::Morph(s)) => {
                binding.point(index, rest, target, s, influence)
            }
            (Self::Surface(binding), Settings::Surface(s)) => {
                binding.point(index, target, s, influence).map(Some)
            }
            (Self::Mesh(binding), Settings::Mesh(s)) => {
                Ok(binding.point(index, rest, target, s.strength * influence))
            }
            _ => unreachable!("binding and settings must describe the same deformer"),
        })
    }
}

// All three deformers replace only the local coordinates that actually moved.
// The callback receives a world-space vertex index across the joined parts.
pub(super) fn apply(
    deform: &[Part],
    mask: Option<&Attribute>,
    point: impl Fn(usize, f32) -> ResultOf<Option<Vec3>>,
) -> ResultOf<Changes> {
    let mut output = Vec::with_capacity(deform.len());
    let mut base = 0;
    for (part_index, part) in deform.iter().enumerate() {
        let count = part.shape.counts().0;
        let first = base;
        base += count as usize;
        // Missing entries in a connected field have zero influence.
        // Only emit replacements for the affected local vertex IDs.
        let (indices, weights): (Arc<[u32]>, &[f32]) = match mask {
            Some(mask) => {
                let Some(data) = mask.parts.get(&part.key) else {
                    continue;
                };
                if data.elements.last().is_some_and(|&i| i >= count) {
                    return Err(STALE_MASK);
                }
                (data.elements.clone(), &data.values)
            }
            None => ((0..count).collect(), &[]),
        };
        let inverse = part.model.inverse();
        let mut positions = Vec::with_capacity(indices.len());
        let mut active = None;
        for (slot, &local_index) in indices.iter().enumerate() {
            let index = first + local_index as usize;
            let influence = weights.get(slot).copied().unwrap_or(1.).clamp(0., 1.);
            let Some(world) = point(index, influence)? else {
                active.get_or_insert_with(|| indices[..slot].to_vec());
                continue;
            };
            if let Some(ids) = &mut active {
                ids.push(local_index);
            }
            let local = inverse.transform_point3(world);
            if !local.is_finite() {
                return Err("Deformation produced invalid coordinates.");
            }
            positions.push(local.to_array());
        }
        if !positions.is_empty() {
            output.push((
                part_index,
                Deformation::replace(active.map_or(indices, Arc::from), positions),
            ));
        }
    }
    Ok(output)
}

// Use polygon boundaries, not rendering diagonals, to compare connectivity.
// Rotating a face's first corner, reversing winding or reordering faces does
// not change which vertices the source triangle addresses.
fn canonical_faces(mesh: &Mesh) -> Vec<Polygon<u32>> {
    let mut result: Vec<_> = faces(mesh)
        .map(|face| {
            let mut f = Polygon::from_slice(face);
            let first = f.iter().enumerate().min_by_key(|(_, v)| *v).unwrap().0;
            f.rotate_left(first);
            if f[1] > f[f.len() - 1] {
                f[1..].reverse();
            }
            f
        })
        .collect();
    result.sort_unstable();
    result
}

fn loose(parts: &[Part]) -> Vec<[u32; 2]> {
    let mut edges = Vec::new();
    let mut offset = 0;
    for part in parts {
        if let Primitive::Obj(Some(data)) = &part.shape {
            edges.extend(
                data.topology
                    .loose
                    .iter()
                    .map(|&[a, b]| pair(a + offset, b + offset)),
            );
        }
        offset += part.shape.counts().0;
    }
    edges.sort_unstable();
    edges
}

pub(super) fn matching_topology(
    source: &Mesh,
    base: &[Part],
    mesh: &Mesh,
    target: &[Part],
) -> bool {
    source.vertices.len() == mesh.vertices.len()
        && source.faces.len() == mesh.faces.len()
        && loose(base) == loose(target)
        && (faces(source).eq(faces(mesh)) || canonical_faces(source) == canonical_faces(mesh))
}

pub(super) fn world(mesh: &Mesh, parts: &[Part]) -> ResultOf<Vec<Vec3>> {
    mesh.vertices
        .iter()
        .map(|v| {
            let p = parts[v.part as usize]
                .model
                .transform_point3(v.position.into());
            p.is_finite()
                .then_some(p)
                .ok_or("Deformation needs finite coordinates.")
        })
        .collect()
}

pub(super) fn evaluated(parts: &[Part]) -> Arc<Mesh> {
    MeshCache::default().update(
        &Scene {
            parts: parts.to_vec(),
        },
        None,
    )
}

pub(super) struct Cache {
    source: Vec<Part>,
    deform: Vec<Part>,
    source_mesh: Arc<Mesh>,
    rest: ResultOf<Vec<Vec3>>,
    binding: Option<ResultOf<Binding>>,
    target: Vec<Part>,
    target_mesh: Arc<Mesh>,
    topology: ResultOf<()>,
    settings: Settings,
    mask: Option<Attribute>,
    pub(super) output: ResultOf<Changes>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deformer")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl Cache {
    fn new(source: &[Part], deform: &[Part], settings: Settings) -> Self {
        let source_mesh = evaluated(source);
        Self {
            source: source.to_vec(),
            deform: deform.to_vec(),
            rest: world(&source_mesh, source),
            source_mesh,
            binding: None,
            target: vec![],
            target_mesh: Arc::default(),
            topology: Ok(()),
            settings,
            mask: None,
            output: Ok(vec![]),
        }
    }

    fn set_target(&mut self, target: &[Part]) {
        if target.len() != self.target.len()
            || target
                .iter()
                .zip(&self.target)
                .any(|(a, b)| a.shape != b.shape || a.deformations != b.deformations)
        {
            self.target_mesh = evaluated(target);
            let source = &self.source_mesh;
            let mesh = &self.target_mesh;
            self.topology = if matching_topology(source, &self.source, mesh, target) {
                Ok(())
            } else {
                Err(TOPOLOGY)
            };
        }
        self.target = target.to_vec();
    }

    fn update(&mut self) -> ResultOf<Changes> {
        if matches!(self.settings, Settings::Morph(_))
            && (self.source.is_empty() || self.target.is_empty() || self.deform.is_empty())
        {
            return Err("Connect Base, Morph and Destination meshes.");
        }
        if self.source.is_empty() {
            return Err("Connect a mesh to Source.");
        }
        if self.target.is_empty() {
            return Err("Connect a mesh to Target.");
        }
        if self.deform.is_empty() {
            return Err("Connect the mesh to move to Deform.");
        }
        if matches!(self.settings, Settings::Morph(_)) && self.topology.is_err() {
            return Err("Base and Morph need matching vertex order and polygon connectivity.");
        }
        self.topology?;
        if let Some(mask) = &self.mask
            && !mask.parts.is_empty()
            && !self
                .deform
                .iter()
                .any(|part| mask.parts.contains_key(&part.key))
        {
            return Err(STALE_MASK);
        }
        let rest = self.rest.as_ref().map_err(|&message| message)?;
        let points = world(&self.target_mesh, &self.target)?;
        // Delay binding until all three inputs are usable.
        let binding = self
            .binding
            .get_or_insert_with(|| {
                self.settings.bind(
                    &self.source_mesh,
                    rest,
                    world(&evaluated(&self.deform), &self.deform)?,
                )
            })
            .as_ref()
            .map_err(|&message| message)?;
        if self.settings.strength() == 0. || *rest == points {
            return Ok(vec![]);
        }
        binding.evaluate(
            rest,
            &points,
            &self.deform,
            self.settings,
            self.mask.as_ref(),
        )
    }
}

impl ModelCache {
    pub(crate) fn morph_count(&self, id: NodeId) -> usize {
        self.deformers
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

    pub(crate) fn cage_bound_count(&self, id: NodeId) -> Option<usize> {
        let caches = self.deformers.borrow();
        match caches.get(&id)?.binding.as_ref()? {
            Ok(Binding::Mesh(binding)) => Some(binding.bound_count),
            _ => None,
        }
    }

    pub(crate) fn deform(
        &self,
        node: &Node,
        source: &[Part],
        target: &[Part],
        deform: &mut [Part],
        mask: Option<&Attribute>,
    ) {
        let id = node.id;
        let settings = match node.kind {
            Kind::TransferMorphs(s) => Settings::Morph(s),
            Kind::SurfaceDeform(s) => Settings::Surface(s),
            Kind::MeshDeform(s) => Settings::Mesh(s),
            _ => unreachable!("expected a deform node"),
        };
        let mut caches = self.deformers.borrow_mut();
        let rebind = !caches.get(&id).is_some_and(|c| {
            std::mem::discriminant(&settings) == std::mem::discriminant(&c.settings)
                && !matches!((settings,c.settings),(Settings::Morph(a),Settings::Morph(b)) if a.sampling!=b.sampling)
                && same_geometry(source, &c.source)
                && same_geometry(deform, &c.deform)
        });
        let mut initialize = rebind;
        if rebind && !source.is_empty() && !target.is_empty() && !deform.is_empty() {
            let result = self.background.run(
                id,
                &node.kind,
                &[source, target, deform],
                None,
                move |job| {
                    let mut c = Cache::new(&job.meshes[0], &job.meshes[2], settings);
                    c.set_target(&job.meshes[1]);
                    c.output = c.update();
                    Outcome::Deform(Box::new(c))
                },
            );
            match result {
                Outcome::Pending => return,
                Outcome::Deform(c) => {
                    caches.insert(id, *c);
                    initialize = false;
                }
                Outcome::Local => {}
                _ => unreachable!(),
            }
        }
        if initialize {
            caches.insert(id, Cache::new(source, deform, settings));
        }
        let c = caches.get_mut(&id).unwrap();
        let target_changed = !same_geometry(target, &c.target);
        if target_changed {
            c.set_target(target);
        }
        let mask_changed = c.mask.as_ref() != mask;
        if mask_changed {
            c.mask = mask.cloned();
        }
        if initialize || target_changed || mask_changed || c.settings != settings {
            c.settings = settings;
            c.output = c.update();
        }
        if let Ok(result) = &c.output {
            for (index, change) in result {
                deform[*index].deformations.push(change.clone());
            }
        }
    }
}
