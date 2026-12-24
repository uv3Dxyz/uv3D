//! Compact indexed geometry by object in Rust. Keep per-object triangle order
//! identical to the UV baker, including UV seams and interleaved object parts.
use super::{Frame, Slice, Vec3, material};
use std::collections::HashMap;

#[repr(C)]
pub(super) struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    generated: [f32; 3],
    uv: [f32; 2],
    color: [u8; 4],
}
#[repr(C)]
struct Triangle {
    index: [u32; 3],
    material: u32,
    smooth: u32,
}

#[derive(Default)]
struct Batch {
    vertices: Vec<u32>,
    triangles: Vec<Triangle>,
    materials: Vec<u32>,
}

#[repr(C)]
pub(super) struct Shape {
    vertices: Slice<u32>,
    triangles: Slice<Triangle>,
    materials: Slice<u32>,
}

pub(super) struct Geometry {
    pub vertices: Vec<Vertex>,
    batches: Vec<Batch>,
}

impl Geometry {
    pub fn shapes(&self) -> Vec<Shape> {
        self.batches
            .iter()
            .map(|b| Shape {
                vertices: Slice::of(&b.vertices),
                triangles: Slice::of(&b.triangles),
                materials: Slice::of(&b.materials),
            })
            .collect()
    }

    pub fn check_target(&self, part: i32) -> Result<(), String> {
        if self
            .batches
            .get(part as usize)
            .is_none_or(|b| b.triangles.is_empty())
        {
            return Err("Invalid Cycles bake target".into());
        }
        Ok(())
    }
}

impl Frame {
    pub(super) fn geometry(&self) -> Result<Geometry, String> {
        let mesh = &self.mesh;
        if mesh.vertices.len() > i32::MAX as usize
            || mesh.indices.len() > i32::MAX as usize
            || self.parts.len() > i32::MAX as usize
            || self.surfaces.len() > i32::MAX as usize
        {
            return Err("Mesh exceeds Cycles index capacity".into());
        }
        let mut bounds =
            vec![(Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)); self.parts.len()];
        for v in &mesh.vertices {
            let p = Vec3::from(v.position);
            let (lo, hi) = bounds
                .get_mut(v.part as usize)
                .ok_or("Missing Cycles part")?;
            *lo = lo.min(p);
            *hi = hi.max(p);
        }
        if self
            .parts
            .iter()
            .flat_map(|p| p.matrix)
            .any(|x| !x.is_finite())
        {
            return Err("Non-finite Cycles transform".into());
        }
        let mut vertices = Vec::with_capacity(mesh.vertices.len());
        for v in &mesh.vertices {
            let i = v.part as usize;
            let (lo, hi) = bounds[i];
            let local = Vec3::from(v.position);
            let generated = (local - lo) / (hi - lo).max(Vec3::splat(1e-8));
            if !local.is_finite() || !generated.is_finite() {
                return Err("Non-finite Cycles vertex".into());
            }
            let uv = if (self.has_uv || self.surfaces[i].proxy != material::cycles::Proxy::Mesh)
                && v.texture_uv() != [-1.; 2]
            {
                v.texture_uv()
            } else {
                [generated.x, generated.y]
            };
            vertices.push(Vertex {
                position: v.position,
                normal: Vec3::from(v.normal).normalize_or_zero().to_array(),
                color: if mesh.uv_preview { [0; 4] } else { v.preview },
                generated: generated.to_array(),
                uv,
            });
        }
        if mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
            return Err("Cycles requires a visible triangle mesh".into());
        }
        let mut batches = Vec::with_capacity(self.parts.len());
        batches.resize_with(self.parts.len(), Batch::default);
        let mut local = vec![u32::MAX; vertices.len()];
        let mut slots = HashMap::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            if tri.iter().any(|&v| v as usize >= mesh.vertices.len()) {
                return Err("Invalid triangle vertex".into());
            }
            let [a, b, c] = *tri;
            let v = &mesh.vertices[a as usize];
            let slot = v.material_part as usize;
            let mat = self
                .surfaces
                .get(slot)
                .ok_or("Missing Cycles material slot")?;
            if mesh.vertices[b as usize].part != v.part || mesh.vertices[c as usize].part != v.part
            {
                return Err("Triangle spans multiple Cycles objects".into());
            }
            let batch = &mut batches[v.part as usize];
            let material = *slots.entry((v.part, slot)).or_insert_with(|| {
                batch.materials.push(slot as u32);
                (batch.materials.len() - 1) as u32
            });
            let index = tri.map(|id| {
                let key = &mut local[id as usize];
                if *key == u32::MAX {
                    *key = batch.vertices.len() as u32;
                    batch.vertices.push(id);
                }
                *key
            });
            batch.triangles.push(Triangle {
                index,
                material,
                smooth: mat.base.smooth.into(),
            });
        }
        Ok(Geometry { vertices, batches })
    }
}
