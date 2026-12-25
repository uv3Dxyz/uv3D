//! Shared, immutable world-space triangle queries for scan tools.
use super::*;
use rayon::prelude::*;

pub(crate) struct Surface {
    pub mesh: Arc<Mesh>,
    pub points: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tree: SculptTree,
}

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    pub tri: [u32; 3],
    pub weights: [f32; 3],
    pub signed: f32,
    pub face: u32,
}

impl Sample {
    pub fn blend(&self, get: impl Fn(u32) -> Vec3) -> Vec3 {
        self.tri
            .into_iter()
            .zip(self.weights)
            .map(|(i, w)| get(i) * w)
            .sum()
    }
    pub fn point(&self, source: &Surface) -> Vec3 {
        self.blend(|i| source.points[i as usize])
    }
    pub fn normal(&self, source: &Surface) -> Vec3 {
        self.blend(|i| source.normals[i as usize])
            .normalize_or_zero()
    }
}

pub(crate) fn normals(parts: &[Part], mesh: &Mesh) -> Vec<Vec3> {
    let matrices: Vec<_> = parts
        .iter()
        .map(|p| p.model.inverse().transpose())
        .collect();
    mesh.vertices
        .par_iter()
        .map(|v| {
            matrices[v.part as usize]
                .transform_vector3(v.normal.into())
                .normalize_or_zero()
        })
        .collect()
}

impl Surface {
    pub fn new(parts: &[Part]) -> Result<Self, &'static str> {
        let mesh = deform::evaluated(parts);
        if mesh.indices.is_empty() {
            return Err("The reference needs triangle or polygon faces.");
        }
        let points = deform::world(&mesh, parts)?;
        let normals = normals(parts, &mesh);
        let faces = mesh.indices.as_chunks::<3>().0;
        let tree = SculptTree::new(faces.len(), |i| faces[i].map(|v| points[v as usize]), false);
        Ok(Self {
            mesh,
            points,
            normals,
            tree,
        })
    }
    pub fn closest(&self, p: Vec3) -> Option<Sample> {
        let faces = self.mesh.indices.as_chunks::<3>().0;
        let (id, uv, signed) = self
            .tree
            .nearest(p, |i| faces[i].map(|v| self.points[v as usize]))?;
        Some(Sample {
            tri: faces[id],
            weights: [1. - uv.x - uv.y, uv.x, uv.y],
            signed,
            face: self.mesh.faces.triangle_faces[id],
        })
    }
    pub fn ray(&self, p: Vec3, dir: Vec3, limit: f32) -> Option<(usize, f32)> {
        let tris = self.mesh.indices.as_chunks::<3>().0;
        self.tree
            .ray(p, dir, limit, |i| tris[i].map(|v| self.points[v as usize]))
    }
}

pub(crate) fn evaluated(parts: &[Part]) -> Result<(Arc<Mesh>, Vec<Vec3>), &'static str> {
    let mesh = deform::evaluated(parts);
    let points = deform::world(&mesh, parts)?;
    if points.is_empty() {
        return Err("Connect a mesh with vertices.");
    }
    Ok((mesh, points))
}

// Renderer material slots put joined islands after the primary part entries.
pub(crate) fn colors(parts: &[Part], mesh: &Mesh) -> Vec<[u8; 4]> {
    let materials: Vec<_> = parts
        .iter()
        .map(|p| p.material.color)
        .chain(
            parts
                .iter()
                .flat_map(|p| p.material_ranges.iter().map(|r| r.material.color)),
        )
        .collect();
    mesh.vertices
        .par_iter()
        .map(|v| {
            let [r, g, b, a] = v.preview;
            let base = materials[v.material_part as usize];
            let [r, g, b] = std::array::from_fn(|i| {
                ((base[i] as u32 * (255 - a as u32) + [r, g, b][i] as u32 * a as u32 + 127) / 255)
                    as u8
            });
            [r, g, b, 255]
        })
        .collect()
}

// UV indices are per corner. In a join each part starts its own UV namespace.
pub(crate) fn coordinates(
    parts: &[Part],
    mesh: &Mesh,
) -> (Vec<[f32; 2]>, Vec<Polygon<Option<u32>>>) {
    if !parts
        .iter()
        .any(|p| matches!(&p.shape,Primitive::Obj(Some(o)) if !o.uv.is_empty()))
    {
        return Default::default();
    }
    let mut uv = Vec::new();
    let mut rings = Vec::with_capacity(mesh.faces.len());
    for p in parts {
        if let Primitive::Obj(Some(o)) = &p.shape
            && !o.uv_faces.is_empty()
        {
            let base = uv.len() as u32;
            uv.extend_from_slice(&o.uv);
            rings.extend(o.uv_faces.iter().map(|f| {
                f.iter()
                    .map(|j| j.map(|i| i + base))
                    .collect::<Polygon<_>>()
            }));
        } else {
            let n = match &p.shape {
                Primitive::Obj(Some(o)) => o.topology.faces.len(),
                _ => p.shape.counts().1 as usize / 2,
            };
            for _ in 0..n {
                rings.push(mesh.faces.get(rings.len()).iter().map(|_| None).collect());
            }
        }
    }
    (uv, rings)
}

pub(crate) fn obj(parts: &[Part], mesh: &Mesh, points: &[Vec3]) -> Result<ObjMesh, &'static str> {
    let (uv, rings) = coordinates(parts, mesh);
    let loose = mesh
        .loose
        .iter()
        .map(|&i| mesh.edges.as_chunks::<2>().0[i])
        .collect();
    ObjMesh::generated(
        points.iter().map(|p| p.to_array()).collect(),
        mesh.faces.iter().map(Polygon::from_slice).collect(),
        loose,
        uv,
        rings,
    )
}

pub(crate) struct SplitCorners {
    pub vertices: Vec<(u32, Option<u32>)>,
    pub indices: Vec<u32>,
}

// GLB and attribute-aware simplification use one index for all attributes.
// Only split a geometric vertex where polygon corners disagree about its UV.
pub(crate) fn split_corners(mesh: &Mesh, rings: &[Polygon<Option<u32>>]) -> SplitCorners {
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    let mut indices = Vec::with_capacity(mesh.indices.len());
    let mut seen = ahash::HashMap::default();
    // Resolve each polygon corner once. The triangles for this face can
    // then look up its seam-split vertex directly, even on large n-gons.
    let mut corner = vec![0u32; mesh.vertices.len()];
    for (f, face) in mesh.faces.iter().enumerate() {
        for (&v, &uv) in face.iter().zip(&rings[f]) {
            let key = (v, uv);
            corner[v as usize] = *seen.entry(key).or_insert_with(|| {
                vertices.push(key);
                vertices.len() as u32 - 1
            });
        }
        indices.extend(
            mesh.indices[mesh.faces.indices(f)]
                .iter()
                .map(|&v| corner[v as usize]),
        );
    }
    SplitCorners { vertices, indices }
}
