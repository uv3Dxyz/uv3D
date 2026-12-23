//! A read-only snapshot of an evaluated sculpt input. Brushes that project
//! reuse the reference triangle index across strokes.
use super::{Mesh, Part, RigidAlignment, SculptTree, deform};
use glam::{Mat4, Vec3};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub(crate) struct SculptReference {
    parts: Vec<Part>,
    mesh: Arc<Mesh>,
    pub positions: Vec<Vec3>,
    tree: OnceLock<SculptTree>,
    validated: Mutex<(Weak<crate::geometry::Polygons>, bool)>,
}

impl SculptReference {
    pub fn display(&self) -> (crate::graph::Scene, Arc<Mesh>) {
        (
            crate::graph::Scene {
                parts: self.parts.clone(),
            },
            self.mesh.clone(),
        )
    }
    pub fn deviation(&self, point: Vec3) -> f32 {
        self.tree
            .get()
            .map_or(0., |tree| tree.deviation(point, |i| self.triangle(i)))
    }
    pub fn new(parts: Vec<Part>) -> Result<Self, &'static str> {
        let mesh = deform::evaluated(&parts);
        let positions = deform::world(&mesh, &parts)?;
        if positions.is_empty() {
            return Err("The connected sculpt input has no vertices.");
        }
        Ok(Self {
            parts,
            mesh,
            positions,
            tree: OnceLock::new(),
            validated: Default::default(),
        })
    }

    pub fn matches(&self, parts: &[Part]) -> bool {
        self.parts == parts
    }

    pub fn indexed(&self) -> bool {
        self.mesh.indices.is_empty() || self.tree.get().is_some()
    }

    pub fn checked(&self, mesh: &Mesh) -> bool {
        self.validated.lock().unwrap().0.as_ptr() == Arc::as_ptr(&mesh.faces)
    }

    pub fn validate_clone(&self, mesh: &Mesh, parts: &[Part]) -> Result<(), &'static str> {
        let mut previous = self.validated.lock().unwrap();
        if previous.0.as_ptr() != Arc::as_ptr(&mesh.faces) {
            *previous = (
                Arc::downgrade(&mesh.faces),
                deform::matching_topology(mesh, parts, &self.mesh, &self.parts),
            );
        }
        if !previous.1 {
            return Err(
                "Clone needs matching topology and vertex order. Connect a matching mesh to Clone Source or use Project.",
            );
        }
        Ok(())
    }

    pub fn validate_project(&self) -> Result<(), &'static str> {
        if self.mesh.indices.is_empty() {
            return Err("Project needs a Reference mesh with faces.");
        }
        self.tree.get_or_init(|| {
            SculptTree::new(self.mesh.indices.len() / 3, |i| self.triangle(i), false)
        });
        Ok(())
    }

    fn triangle(&self, index: usize) -> [Vec3; 3] {
        self.mesh.indices.as_chunks::<3>().0[index].map(|i| self.positions[i as usize])
    }

    // Trace in both directions. A stroke can reuse the nearest intersection
    // for several overlapping dabs with different world-space brush radii.
    pub fn project(&self, point: Vec3, normal: Vec3) -> Option<Vec3> {
        let tree = self.tree.get()?;
        let forward = tree.ray(point, normal, f32::INFINITY, |i| self.triangle(i));
        let limit = forward.map_or(f32::INFINITY, |(_, d)| d);
        if limit > 0.
            && let Some((_, d)) = tree.ray(point, -normal, limit, |i| self.triangle(i))
            && d < limit
        {
            return Some(-normal * d);
        }
        forward.map(|(_, d)| normal * d)
    }

    // Fit the patch in its current pose before transferring vertex details.
    // A very small footprint may only contain a single edge.
    pub fn clone_transform(pairs: &[[Vec3; 2]]) -> Mat4 {
        RigidAlignment::local_transform(pairs).unwrap_or_else(|| {
            let offset = pairs.iter().map(|[a, b]| *b - *a).sum::<Vec3>();
            Mat4::from_translation(offset / pairs.len().max(1) as f32)
        })
    }
}
