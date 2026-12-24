//! A stackless triangle BVH in world space. An interior node stores the
//! offset immediately after its subtree. The shader needs no traversal stack.
use super::*;
use glam::{Mat4, Vec3};

type Object = (crate::graph::NodeId, Mat4);

struct Triangle {
    p: [Vec3; 3],
    center: Vec3,
    object: usize,
    slot: u32,
    corner: u32,
}
fn flatten(triangles: &mut [Triangle], data: &mut Vec<[f32; 4]>) {
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = -low;
    for t in triangles.iter() {
        for p in t.p {
            low = low.min(p);
            high = high.max(p);
        }
    }
    let at = data.len();
    let leaf = triangles.len() <= 8;
    data.push(low.extend(0.).to_array());
    data.push(
        high.extend(if leaf { triangles.len() as f32 } else { 0. })
            .to_array(),
    );
    if leaf {
        for t in triangles {
            data.extend([
                t.p[0].extend(t.object as f32).to_array(),
                t.p[1].extend(t.slot as f32).to_array(),
                t.p[2].extend(t.corner as f32).to_array(),
            ]);
        }
    } else {
        let d = high - low;
        let axis = if d.x >= d.y && d.x >= d.z {
            0
        } else if d.y >= d.z {
            1
        } else {
            2
        };
        let mid = triangles.len() / 2;
        triangles.select_nth_unstable_by(mid, |a, b| a.center[axis].total_cmp(&b.center[axis]));
        let (left, right) = triangles.split_at_mut(mid);
        flatten(left, data);
        flatten(right, data);
    }
    data[at][3] = data.len() as f32;
}

pub(super) struct Acceleration {
    mesh: Arc<Mesh>,
    objects: Vec<Object>,
    source: Arc<Program>,
    prepared: Arc<Program>,
}
impl Cache {
    pub(super) fn accelerate(
        &mut self,
        scene: &Scene,
        mesh: &Arc<Mesh>,
        source: &Arc<Program>,
        header: usize,
    ) -> Arc<Program> {
        let objects = scene.parts.iter().map(|p| (p.owner, p.model));
        let reusable = self.acceleration.as_ref().filter(|c| {
            Arc::ptr_eq(mesh, &c.mesh) && objects.clone().eq(c.objects.iter().copied())
        });
        if let Some(old) = reusable
            && Arc::ptr_eq(source, &old.source)
        {
            return old.prepared.clone();
        }
        let mut prepared = (**source).clone();
        let data = &mut prepared.values;
        let start = data.len();
        if mesh.indices.is_empty() {
            return source.clone();
        }
        // Two headers per node, three records per triangle. A non-root
        // leaf contains at least four triangles.
        if start + mesh.indices.len().div_ceil(3) * 4 + 2 > 8 * 1024 * 1024 {
            prepared.warning =
                Some("Large mesh · Using screen-space rays and approximate thickness".into());
        } else {
            if let Some(old) = reusable
                && old.source.values.len() == start
                && old.prepared.values.len() > start
            {
                data.extend_from_slice(&old.prepared.values[start..]);
            } else {
                let mut ids = ahash::HashMap::default();
                let ids: Vec<_> = scene
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| *ids.entry(p.owner).or_insert(i + 1))
                    .collect();
                let mut triangles: Vec<_> = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|indices| {
                        let first = mesh.vertices[indices[0] as usize];
                        let part = first.part as usize;
                        let transform = scene.parts[part].model;
                        let p = indices.map(|i| {
                            transform.transform_point3(mesh.vertices[i as usize].position.into())
                        });
                        Triangle {
                            p,
                            center: (p[0] + p[1] + p[2]) / 3.,
                            object: ids[part],
                            slot: first.material_part,
                            corner: indices[0],
                        }
                    })
                    .collect();
                flatten(&mut triangles, data);
            }
            data[header] = [start as f32, data.len() as f32, 0., 0.];
        }
        let prepared = Arc::new(prepared);
        self.acceleration = Some(Acceleration {
            source: source.clone(),
            mesh: mesh.clone(),
            objects: objects.collect(),
            prepared: prepared.clone(),
        });
        prepared
    }
}
