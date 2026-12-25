use super::{Contact, Mesh, Picker, Pos2, Scene, View};
use crate::modeling::SculptTree;
use glam::{Mat4, Vec3};
use std::sync::Arc;

// Keep one world-space index for all cameras and symmetry copies. The tree
// and vertex snapshot remain frozen until the stroke commits.
pub(in crate::viewport) struct SculptIndex {
    positions: Vec<Vec3>,
    tree: SculptTree,
}

impl SculptIndex {
    pub fn new(mesh: &Mesh, scene: &Scene) -> Self {
        let positions: Vec<_> = mesh
            .vertices
            .iter()
            .map(|v| {
                scene.parts[v.part as usize]
                    .model
                    .transform_point3(v.position.into())
            })
            .collect();
        let tree = SculptTree::new(
            mesh.indices.len() / 3,
            |i| mesh.indices.as_chunks::<3>().0[i].map(|v| positions[v as usize]),
            true,
        );
        Self { positions, tree }
    }

    pub fn refit(&mut self, mesh: &Mesh, scene: &Scene, changed: &[u32], faces: &[u32]) {
        for &v in changed {
            let vertex = mesh.vertices[v as usize];
            self.positions[v as usize] = scene.parts[vertex.part as usize]
                .model
                .transform_point3(vertex.position.into());
        }
        let triangles = faces.iter().flat_map(|&f| {
            let range = mesh.faces.indices(f as usize);
            range.start / 3..range.end / 3
        });
        self.tree.refit(triangles, |i| {
            mesh.indices.as_chunks::<3>().0[i].map(|v| self.positions[v as usize])
        });
    }
}

pub(super) struct Probe {
    index: Arc<SculptIndex>,
    reflection: Mat4,
}

impl Probe {
    pub(super) fn contact(&self, mesh: &Mesh, view: &View, pos: Pos2) -> Option<Contact> {
        if !view.rect.contains(pos) {
            return None;
        }
        let xy = (pos - view.rect.center()) * 2. / view.rect.size();
        let inverse = view.vp.inverse();
        let point = |depth| inverse.project_point3(Vec3::new(xy.x, -xy.y, depth));
        let near = point(0.);
        let forward = -view.right.cross(view.up);
        let direction = if view.vp.row(3).truncate() == Vec3::ZERO {
            forward
        } else {
            let offset = pos - view.rect.center();
            forward + (view.right * offset.x - view.up * offset.y) * view.scale
        };
        let dir = direction.try_normalize()?;
        let (i, t) = self.index.tree.ray(
            self.reflection.transform_point3(near),
            self.reflection.transform_vector3(dir),
            f32::INFINITY,
            |i| mesh.indices.as_chunks::<3>().0[i].map(|v| self.index.positions[v as usize]),
        )?;
        let world = near + dir * t;
        let z = view.vp.project_point3(world).z;
        (0.0..=1.).contains(&z).then(|| Contact {
            face: mesh.faces.triangle_faces[i] as usize,
            world,
            scale: view.scale_at(world),
        })
    }
}

impl Picker {
    pub(in crate::viewport) fn sculpt(
        view: &View,
        mesh: Arc<Mesh>,
        index: Arc<SculptIndex>,
        reflection: Mat4,
    ) -> Self {
        Self {
            camera_guides: vec![],
            paths: vec![],
            loose: vec![],
            whole_splines: false,
            view: *view,
            owners: vec![],
            mesh,
            points: vec![],
            tiles: vec![],
            rect: view.rect,
            columns: 0,
            xray: false,
            probe: Some(Probe { index, reflection }),
        }
    }

    pub(in crate::viewport::pick) fn world(&self, i: usize) -> Vec3 {
        match &self.probe {
            Some(p) if p.reflection == Mat4::IDENTITY => p.index.positions[i],
            Some(p) => p.reflection.transform_point3(p.index.positions[i]),
            None => self.points[i].world,
        }
    }

    pub(super) fn reflected_probe(&self, matrix: Mat4) -> Option<Self> {
        let p = self.probe.as_ref()?;
        Some(Self::sculpt(
            &self.view,
            self.mesh.clone(),
            p.index.clone(),
            matrix,
        ))
    }
}
