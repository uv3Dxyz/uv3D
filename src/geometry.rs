mod polygons;
pub mod splines;
use crate::obj::ObjMesh;
use glam::{Vec2, Vec3};
use polygons::{Polygons, triangulate};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Primitive {
    Obj(Option<Arc<ObjMesh>>),
    Tube(Tube),
    Cube { size: f32 },
}

impl Primitive {
    pub const CUBE_SIZE: f32 = 2.;
    pub const CUBE: Self = Self::Cube {
        size: Self::CUBE_SIZE,
    };

    // Rebuild connectivity for a saved selection even if its source was deleted.
    pub fn from_resolution(resolution: (u32, u32)) -> Result<Self, &'static str> {
        let shape = match resolution {
            (0, 0) => Self::CUBE,
            (segments, sides) => Self::Tube(Tube {
                segments,
                sides,
                ..Tube::TORUS
            }),
        };
        shape.validate()?;
        Ok(shape)
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let valid = match self {
            Self::Obj(Some(data)) => return data.validate(),
            Self::Obj(None) => true,
            Self::Cube { size } => size.is_finite() && *size > 0.,
            Self::Tube(t) => {
                (3..=512).contains(&t.segments)
                    && (3..=64).contains(&t.sides)
                    && t.p > 0
                    && t.p <= 12
                    && t.q <= 16
                    && t.radius.is_finite()
                    && t.radius > 0.
                    && t.thickness.is_finite()
                    && t.thickness > 0.
                    && t.height.is_finite()
            }
        };
        valid
            .then_some(())
            .ok_or("Invalid mesh dimensions or resolution.")
    }

    pub fn counts(&self) -> (u32, u32) {
        match self {
            Self::Obj(Some(data)) => (data.topology.vertices, data.topology.triangles),
            Self::Obj(None) => (0, 0),
            Self::Tube(tube) => tube.counts(),
            Self::Cube { .. } => (8, 12),
        }
    }

    pub fn radius(&self) -> f32 {
        match self {
            Self::Obj(Some(data)) => data
                .positions
                .iter()
                .map(|&v| Vec3::from(v).length())
                .fold(0., f32::max),
            Self::Obj(None) => 0.,
            Self::Tube(tube) => {
                let width = if tube.q == 0 {
                    tube.radius
                } else {
                    tube.radius * 1.58
                };
                width.hypot(tube.height) + tube.thickness
            }
            Self::Cube { size } => size * 0.5 * 3f32.sqrt(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tube {
    pub radius: f32,
    pub thickness: f32,
    pub height: f32,
    pub p: u32,
    pub q: u32,
    pub segments: u32,
    pub sides: u32,
}

impl Tube {
    pub fn defaults(self) -> Self {
        if self.q == 0 { Self::TORUS } else { Self::KNOT }
    }

    pub const KNOT: Self = Self {
        radius: 1.40,
        thickness: 0.44,
        height: 0.78,
        p: 2,
        q: 3,
        segments: 256,
        sides: 32,
    };

    pub const TORUS: Self = Self {
        height: 0.0,
        p: 1,
        q: 0,
        segments: 96,
        ..Self::KNOT
    };

    pub fn counts(self) -> (u32, u32) {
        let vertices = self.segments * self.sides;
        (vertices, vertices * 2)
    }

    fn center(self, t: f32) -> Vec3 {
        if self.q == 0 {
            return self.radius * Vec3::new(t.cos(), t.sin(), 0.0);
        }
        let a = self.p as f32 * t;
        let b = self.q as f32 * t;
        let radial = Vec2::from_angle(a) + 0.58 * Vec2::from_angle(a - b);
        Vec3::new(
            radial.y * self.radius,
            self.height * b.sin(),
            radial.x * self.radius,
        )
    }

    // Sample the rest of the tube as small spheres to approximate ambient
    // occlusion in the folds. This only runs when the source mesh changes.
    pub fn mesh(mut self) -> Mesh {
        // For a single closed path, reduce winding ratios such as 4:6 to
        // 2:3 so we don't draw coincident surfaces over the same curve.
        let (mut a, mut b) = (self.p, self.q);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        self.p /= a;
        self.q /= a;
        let (vertices, triangles) = self.counts();
        let mut mesh = Mesh {
            vertices: Vec::with_capacity(vertices as usize),
            indices: Arc::new(Vec::with_capacity(triangles as usize * 3)),
            edges: Arc::new(Vec::with_capacity(vertices as usize * 4)),
            ..Default::default()
        };
        let faces = Arc::make_mut(&mut mesh.faces);
        let indices = Arc::make_mut(&mut mesh.indices);
        let edges = Arc::make_mut(&mut mesh.edges);
        let samples: [_; 64] = std::array::from_fn(|i| self.center(TAU * i as f32 / 64.0));
        let axis = if self.q == 0 { Vec3::Z } else { Vec3::Y };
        for ring in 0..self.segments {
            let t = TAU * ring as f32 / self.segments as f32;
            let center = self.center(t);
            let tangent = (self.center(t + 0.001) - self.center(t - 0.001)).normalize_or_zero();
            let u = tangent.cross(axis).try_normalize().unwrap_or(Vec3::X);
            let v = u.cross(tangent);
            for side in 0..self.sides {
                let (s, c) = (TAU * side as f32 / self.sides as f32).sin_cos();
                let normal = u * c + v * s;
                let position = center + normal * self.thickness;
                let mut occlusion = 0.0;
                for &sample in &samples {
                    let d = sample - position;
                    let r2 = d.length_squared().max(0.001);
                    occlusion += normal.dot(d).max(0.0) / (r2 * r2.sqrt());
                }
                let ao = 1.0 / (1.0 + occlusion * self.thickness.powi(2) * 0.45);
                mesh.vertices.push(Vertex {
                    position: position.to_array(),
                    normal: normal.to_array(),
                    ao,
                    part: 0,
                    material_part: 0,
                    selected: 0,
                    weight: -1.,
                    preview: [0; 4],
                });

                let next_ring = (ring + 1) % self.segments;
                let next_side = (side + 1) % self.sides;
                let a = ring * self.sides + side;
                let b = next_ring * self.sides + side;
                let c = next_ring * self.sides + next_side;
                let d = ring * self.sides + next_side;
                faces.push(&[a, b, c, d]);
                indices.extend([a, b, c, a, c, d]);
                edges.extend([a, b, a, d]);
            }
        }
        mesh
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub(crate) normal: [f32; 3],
    ao: f32,
    // The shader reads a material slot at location 3. CPU operations keep
    // using the geometry part, even when its islands have different materials.
    pub material_part: u32,
    pub selected: u32,
    pub weight: f32,
    pub preview: [u8; 4],
    pub part: u32,
}

impl Vertex {
    // UV preview meshes are expanded per corner. Reuse the two scalar
    // channels so ordinary viewport buffers need no additional storage.
    pub(crate) fn uv_corner(mut self, [u, v]: [f32; 2], selected: bool) -> Self {
        self.ao = u;
        self.weight = v;
        self.preview = [if selected { 255 } else { 0 }, 0, 0, 0];
        self
    }
}

// Edit visibility never renumbers the mesh used by evaluation or picking.
// Empty masks mean the whole mesh is visible.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hidden {
    pub vertices: Vec<bool>,
    pub edges: Vec<bool>,
    pub faces: Vec<bool>,
}

#[derive(Default, Clone)]
pub struct Mesh {
    pub uv_preview: bool,
    pub vertices: Vec<Vertex>,
    // Vertex edits and weight previews normally share the base topology.
    pub indices: Arc<Vec<u32>>,
    pub faces: Arc<Polygons>,
    pub edges: Arc<Vec<u32>>,
    // Edge indices without incident faces, for solid-view drawing and picking.
    pub loose: Arc<Vec<usize>>,
    // Vertex-only parts have no triangle or edge draw to make them visible.
    pub point_clouds: Vec<std::ops::Range<u32>>,
    pub highlights: Vec<u32>,
    pub edge_weights: Vec<f32>,
    pub edge_colors: Vec<[u8; 4]>,
    pub hidden: Hidden,
}

pub fn element_center(indices: &[usize], point: impl Fn(usize) -> Vec3) -> Vec3 {
    indices.iter().map(|&i| point(i)).sum::<Vec3>() / indices.len() as f32
}

impl Mesh {
    pub fn recompute_normals(&mut self, changed: impl Fn(usize) -> bool) {
        if self.faces.has_ngons {
            let indices = Arc::make_mut(&mut self.indices);
            let mut tris = Vec::new();
            for (i, f) in self.faces.iter().enumerate() {
                if f.len() > 4 && changed(self.vertices[f[0] as usize].part as usize) {
                    tris.clear();
                    triangulate(f, &self.vertices, &mut tris);
                    indices[self.faces.indices(i)].copy_from_slice(&tris);
                }
            }
        }
        self.update_vertex_normals(changed);
    }

    fn update_vertex_normals(&mut self, changed: impl Fn(usize) -> bool) {
        if self.indices.is_empty() {
            return;
        }
        let mut normals = vec![Vec3::ZERO; self.vertices.len()];
        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            if !changed(self.vertices[a as usize].part as usize) {
                continue;
            }
            let [p, q, r] = [a, b, c].map(|i| Vec3::from(self.vertices[i as usize].position));
            let face = (q - p).cross(r - p);
            for i in [a, b, c] {
                normals[i as usize] += face;
            }
        }
        for (v, normal) in self.vertices.iter_mut().zip(normals) {
            if let Some(n) = normal.try_normalize() {
                v.normal = n.to_array();
            }
        }
    }

    fn obj(data: &ObjMesh) -> Self {
        let mut mesh = Self {
            faces: Arc::new(Polygons::with_capacity(
                data.topology.faces.len(),
                data.topology.triangles as usize,
            )),
            vertices: Vec::with_capacity(data.topology.vertices as usize),
            indices: Arc::new(Vec::with_capacity(data.topology.triangles as usize * 3)),
            edges: Arc::new(Vec::with_capacity(data.topology.edges.len() * 2)),
            loose: Arc::new(
                (data.topology.edges.len() - data.topology.loose.len()..data.topology.edges.len())
                    .collect(),
            ),
            ..Default::default()
        };
        for i in 0..data.topology.vertices as usize {
            mesh.vertices.push(Vertex {
                position: data.positions.get(i).copied().unwrap_or([0.; 3]),
                normal: [0., 0., 1.],
                ao: 1.,
                part: 0,
                material_part: 0,
                selected: 0,
                weight: -1.,
                preview: [0; 4],
            });
        }
        if data.topology.edges.is_empty() && data.topology.vertices > 0 {
            mesh.point_clouds.push(0..data.topology.vertices);
        }
        Arc::make_mut(&mut mesh.edges).extend(data.topology.edges.iter().flatten().copied());
        let indices = Arc::make_mut(&mut mesh.indices);
        let faces = Arc::make_mut(&mut mesh.faces);
        for f in &data.topology.faces {
            faces.push(f);
            triangulate(f, &mesh.vertices, indices);
        }
        mesh.update_vertex_normals(|_| true);
        mesh
    }

    // Position-only edits (e.g. sliding a cut) keep the same polygon and
    // edge buffers. Ngons can need new triangles even with unchanged faces.
    pub(crate) fn update_positions(&mut self, positions: &[[f32; 3]]) {
        debug_assert_eq!(positions.len(), self.vertices.len());
        for (v, &p) in self.vertices.iter_mut().zip(positions) {
            v.position = p;
            v.normal = [0., 0., 1.];
        }
        self.recompute_normals(|_| true);
    }

    pub fn center(&self, indices: impl AsRef<[usize]>) -> Vec3 {
        element_center(indices.as_ref(), |i| self.vertices[i].position.into())
    }

    fn cube(size: f32) -> Self {
        let mut mesh = Self::default();
        for z in [-1., 1.] {
            for y in [-1., 1.] {
                for x in [-1., 1.] {
                    let corner = Vec3::new(x, y, z);
                    mesh.vertices.push(Vertex {
                        position: (corner * (size * 0.5)).to_array(),
                        normal: corner.normalize().to_array(),
                        ao: 1.,
                        part: 0,
                        material_part: 0,
                        selected: 0,
                        weight: -1.,
                        preview: [0; 4],
                    });
                }
            }
        }
        for [a, b, c, d] in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            Arc::make_mut(&mut mesh.faces).push(&[a, b, c, d]);
            Arc::make_mut(&mut mesh.indices).extend([a, b, c, a, c, d]);
        }
        // Opposite corners along one axis differ by exactly one bit.
        for i in 0..8 {
            for axis in [1, 2, 4] {
                if i & axis == 0 {
                    Arc::make_mut(&mut mesh.edges).extend([i, i | axis]);
                }
            }
        }
        mesh
    }

    // Keep vertices in local space. The part index selects the transform
    // and material so those can change without rebuilding the joined mesh.
    pub fn join(shapes: &[Primitive]) -> Self {
        let mut result = Self::default();
        for (index, shape) in shapes.iter().enumerate() {
            let mut mesh = match *shape {
                Primitive::Obj(Some(ref data)) => Self::obj(data),
                Primitive::Obj(None) => continue,
                Primitive::Tube(tube) => tube.mesh(),
                Primitive::Cube { size } => Self::cube(size),
            };
            if index == 0 {
                result = mesh;
                continue;
            }
            let offset = result.vertices.len() as u32;
            for v in &mut mesh.vertices {
                v.part = index as u32;
                v.material_part = v.part;
            }
            result.vertices.append(&mut mesh.vertices);
            result.point_clouds.extend(
                mesh.point_clouds
                    .iter()
                    .map(|r| r.start + offset..r.end + offset),
            );
            Arc::make_mut(&mut result.faces).append(&mesh.faces, offset);
            Arc::make_mut(&mut result.indices).extend(mesh.indices.iter().map(|i| i + offset));
            let edge_start = result.edges.len() / 2;
            Arc::make_mut(&mut result.loose).extend(mesh.loose.iter().map(|&i| i + edge_start));
            Arc::make_mut(&mut result.edges).extend(mesh.edges.iter().map(|i| i + offset));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn joined_cubes_have_outward_faces_and_separate_indices() {
        let mesh = Mesh::join(&[Primitive::CUBE, Primitive::Cube { size: 4. }]);
        assert_eq!(mesh.vertices.len(), 16);
        assert_eq!(mesh.indices.len(), 72);
        assert_eq!(mesh.edges.len(), 48);
        for (part, triangles) in mesh.indices.as_chunks::<36>().0.iter().enumerate() {
            for tri in triangles.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| {
                    let vertex = mesh.vertices[i as usize];
                    assert_eq!(vertex.part, part as u32);
                    let p = Vec3::from(vertex.position);
                    assert_eq!(p.abs(), Vec3::splat(1. + part as f32));
                    p
                });
                assert!((b - a).cross(c - a).dot(a) > 0.);
            }
            for &i in &mesh.edges[part * 24..(part + 1) * 24] {
                assert_eq!(i / 8, part as u32);
            }
        }
    }

    #[test]
    fn tubes_are_closed_and_normals_point_out() {
        for tube in [Tube::KNOT, Tube::TORUS] {
            let mesh = tube.mesh();
            let (v, t) = tube.counts();
            assert_eq!(mesh.vertices.len(), v as usize);
            assert_eq!(mesh.indices.len(), 3 * t as usize);
            let mut edges = HashMap::new();
            for tri in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
                let p = Vec3::from(a.position);
                let face = (Vec3::from(b.position) - p).cross(Vec3::from(c.position) - p);
                assert!(face.dot(Vec3::from(a.normal)) > 0.0);
                assert!((0.0..=1.0).contains(&a.ao));
                for (i, j) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    *edges.entry((i.min(j), i.max(j))).or_insert(0) += 1;
                }
            }
            assert!(edges.values().all(|&count| count == 2));
        }
    }
}
