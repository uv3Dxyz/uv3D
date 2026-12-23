//! A read-only snapshot of an evaluated sculpt input. Brushes that project
//! reuse the reference triangle index across strokes.
use super::{Mesh, Part, RigidAlignment, deform, spatial};
use glam::{Mat4, Vec3};
use std::sync::{Arc, OnceLock};

pub(crate) struct SculptReference {
    parts: Vec<Part>,
    mesh: Arc<Mesh>,
    pub positions: Vec<Vec3>,
    tree: OnceLock<spatial::Tree>,
}

impl SculptReference {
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
        })
    }

    pub fn matches(&self, parts: &[Part]) -> bool {
        self.parts == parts
    }

    pub fn validate_clone(&self, mesh: &Mesh, parts: &[Part]) -> Result<(), &'static str> {
        deform::matching_topology(mesh, parts, &self.mesh, &self.parts)
            .then_some(())
            .ok_or(
                "Clone needs matching topology and vertex order. Connect a matching mesh to Clone Source or use Project.",
            )
    }

    pub fn validate_project(&self) -> Result<(), &'static str> {
        if self.mesh.indices.is_empty() {
            return Err("Project needs a Reference mesh with faces.");
        }
        self.tree
            .get_or_init(|| spatial::Tree::new(self.mesh.indices.len() / 3, |i| self.triangle(i)));
        Ok(())
    }

    fn triangle(&self, index: usize) -> [Vec3; 3] {
        self.mesh.indices.as_chunks::<3>().0[index].map(|i| self.positions[i as usize])
    }

    // Trace in both directions. A stroke can reuse the nearest intersection
    // for several overlapping dabs with different world-space brush radii.
    pub fn project(&self, point: Vec3, normal: Vec3) -> Option<Vec3> {
        let tree = self.tree.get()?;
        [normal, -normal]
            .into_iter()
            .filter_map(|dir| {
                let (_, distance) = tree.ray(point, dir, |i| {
                    let (t, _) = spatial::ray_triangle(self.triangle(i), point, dir)?;
                    Some((t, t))
                })?;
                Some(dir * distance)
            })
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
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
