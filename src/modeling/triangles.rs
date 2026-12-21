//! Face conversions leave the vertex list and loose edges intact. UV indices
//! belong to face corners, so splitting or joining faces must move them too.
use super::*;
use glam::DVec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuadMethod {
    #[default]
    Beauty,
    Fixed,
    FixedAlternate,
    Shortest,
    Longest,
}

impl QuadMethod {
    pub const OPTIONS: [Self; 5] = [
        Self::Beauty,
        Self::Fixed,
        Self::FixedAlternate,
        Self::Shortest,
        Self::Longest,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Beauty => "Beauty",
            Self::Fixed => "Fixed",
            Self::FixedAlternate => "Fixed Alternate",
            Self::Shortest => "Shortest Diagonal",
            Self::Longest => "Longest Diagonal",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NgonMethod {
    #[default]
    Beauty,
    Clip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriangulateFaces {
    pub quad_method: QuadMethod,
    pub ngon_method: NgonMethod,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrisToQuads {
    pub face_angle: f32,
    pub shape_angle: f32,
    pub compare_uvs: bool,
}

impl Default for TrisToQuads {
    fn default() -> Self {
        Self {
            face_angle: 40.,
            shape_angle: 40.,
            compare_uvs: true,
        }
    }
}

fn point(mesh: &Mesh, id: u32) -> DVec3 {
    position(mesh, id).as_dvec3()
}

// Twice the projected area divided by the sum of squared side lengths.
// The signed score also identifies diagonals outside a concave boundary.
fn quality(a: DVec3, b: DVec3, c: DVec3, axis: DVec3) -> f64 {
    let area = (b - a).cross(c - a).dot(axis);
    if area <= 0. {
        return 0.;
    }
    area / (a.distance_squared(b) + b.distance_squared(c) + c.distance_squared(a))
}

fn alternate([a, b, c, d]: [DVec3; 4], axis: DVec3, method: QuadMethod) -> bool {
    let ac = quality(a, b, c, axis).min(quality(a, c, d, axis));
    let bd = quality(a, b, d, axis).min(quality(b, c, d, axis));
    if ac == 0. || bd == 0. {
        return bd > ac;
    }
    match method {
        QuadMethod::Beauty => bd > ac * (1. + 1e-10),
        QuadMethod::Fixed => false,
        QuadMethod::FixedAlternate => true,
        QuadMethod::Shortest => b.distance_squared(d) < a.distance_squared(c),
        QuadMethod::Longest => b.distance_squared(d) > a.distance_squared(c),
    }
}

// Start with the viewport's ear clipping. Improve skinny triangles by
// flipping internal diagonals only, with bounded work for large n-gons.
fn beautify(mesh: &Mesh, tris: &mut [[u32; 3]]) {
    let axis = tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| point(mesh, v));
            (b - a).cross(c - a)
        })
        .sum::<DVec3>();
    let mut pending = ahash::HashMap::<[u32; 2], (usize, u32)>::default();
    let mut changed = vec![false; tris.len()];
    for _ in 0..4 {
        pending.clear();
        changed.fill(false);
        for i in 0..tris.len() {
            let t = tris[i];
            for k in 0..3 {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                if let Some((j, d)) = pending.remove(&[a, c]) {
                    if !changed[j]
                        && alternate(
                            [a, b, c, d].map(|v| point(mesh, v)),
                            axis,
                            QuadMethod::Beauty,
                        )
                    {
                        tris[i] = [a, b, d];
                        tris[j] = [b, c, d];
                        changed[i] = true;
                        changed[j] = true;
                        break;
                    }
                } else {
                    pending.insert([c, a], (i, b));
                }
            }
        }
        if !changed.contains(&true) {
            break;
        }
    }
}

pub(super) fn triangulate(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: TriangulateFaces,
    mask: Option<&Mask>,
) -> Output {
    let selected = region::face_mask(mesh, mask);
    let count = faces(mesh)
        .enumerate()
        .map(|(i, f)| if selected[i] { f.len() - 2 } else { 1 })
        .sum();
    let mut out = OutputMesh::new(mesh.vertices.len(), count, src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    let mut result = Vec::new();
    for (i, f) in faces(mesh).enumerate() {
        out.source_face(i);
        let tex = OutputMesh::tex_face(src, i);
        if !selected[i] {
            out.push(f, tex);
            continue;
        }
        let start = out.faces.len();
        match f {
            [_, _, _] => out.push(f, tex),
            &[a, b, c, d] => {
                let p = [a, b, c, d].map(|v| point(mesh, v));
                let axis = (p[2] - p[0]).cross(p[3] - p[1]);
                let split = if alternate(p, axis, settings.quad_method) {
                    [[1, 2, 3], [1, 3, 0]]
                } else {
                    [[0, 1, 2], [0, 2, 3]]
                };
                for tri in split {
                    out.polygon(&tri.map(|j| (f[j], tex[j])));
                }
            }
            _ => {
                let indices = &mesh.indices[mesh.faces.indices(i)];
                let mut tris = indices.as_chunks::<3>().0.to_vec();
                if settings.ngon_method == NgonMethod::Beauty {
                    beautify(mesh, &mut tris);
                }
                if out.uv.is_empty() {
                    out.faces
                        .extend(tris.iter().map(|t| Polygon::from_slice(t)));
                } else {
                    let uv: ahash::HashMap<_, _> = f.iter().copied().zip(tex).collect();
                    for t in tris {
                        out.polygon(&t.map(|v| (v, uv[&v])));
                    }
                }
            }
        }
        result.extend(start as u32..out.faces.len() as u32);
    }
    out.result(result)
}

// For triangles (a,b,c) and (c,d,a), the removed diagonal is c-a.
// Retain corner offsets so cyclically rotated faces keep their UVs.
#[derive(Clone, Copy)]
struct Join {
    left: usize,
    right: usize,
    b: usize,
    d: usize,
}

impl Join {
    fn corners(self, mesh: &Mesh, src: Option<&ObjMesh>) -> [(u32, Option<u32>); 4] {
        let f = mesh.faces.get(self.left);
        let g = mesh.faces.get(self.right);
        let first = OutputMesh::tex_face(src, self.left);
        let second = OutputMesh::tex_face(src, self.right);
        let a = (self.b + 2) % 3;
        let c = (self.b + 1) % 3;
        [
            (f[a], first[a]),
            (f[self.b], first[self.b]),
            (f[c], first[c]),
            (g[self.d], second[self.d]),
        ]
    }
}

// A valid join is convex in its average plane. Rank candidates by the
// worst corner's deviation from square and the bend across the diagonal.
fn cost([a, b, c, d]: [DVec3; 4], min_dot: f64, max_skew: f64) -> Option<f64> {
    let left = (b - a).cross(c - a).try_normalize()?;
    let right = (c - a).cross(d - a).try_normalize()?;
    let alignment = left.dot(right).clamp(-1., 1.);
    if alignment + 1e-10 < min_dot {
        return None;
    }
    let axis = left + right;
    let sides = [b - a, c - b, d - c, a - d].map(|v| v.normalize_or_zero());
    let mut skew = 0_f64;
    for i in 0..4 {
        let (u, v) = (sides[i], sides[(i + 1) % 4]);
        if u.cross(v).dot(axis) <= 0. {
            return None;
        }
        skew = skew.max(u.dot(v).abs());
    }
    (skew <= max_skew + 1e-10).then_some(skew + (1. - alignment))
}

pub(super) fn join(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: TrisToQuads,
    mask: Option<&Mask>,
) -> Output {
    let selected = region::face_mask(mesh, mask);
    let min_dot = f64::from(settings.face_angle).to_radians().cos();
    let max_skew = f64::from(settings.shape_angle).to_radians().sin();
    let links = Connectivity::new(mesh);
    let mut candidates = Vec::new();
    for &edge in mesh.edges.as_chunks::<2>().0 {
        let [left, right] = *links.adjacent(edge) else {
            continue;
        };
        if !selected[left] || !selected[right] {
            continue;
        }
        let f = mesh.faces.get(left);
        let g = mesh.faces.get(right);
        if f.len() != 3 || g.len() != 3 {
            continue;
        }
        let b = f.iter().position(|v| !edge.contains(v)).unwrap();
        let d = g.iter().position(|v| !edge.contains(v)).unwrap();
        let a = (b + 2) % 3;
        let c = (b + 1) % 3;
        if f[b] == g[d] || f[a] != g[(d + 1) % 3] || f[c] != g[(d + 2) % 3] {
            continue;
        }
        if settings.compare_uvs
            && let Some(src) = src.filter(|s| !s.uv_faces.is_empty())
        {
            let uv = |face: usize, corner: usize| {
                src.uv_faces[face][corner].map(|id| src.uv[id as usize])
            };
            if uv(left, a) != uv(right, (d + 1) % 3) || uv(left, c) != uv(right, (d + 2) % 3) {
                continue;
            }
        }
        let quad = [f[a], f[b], f[c], g[d]];
        if let Some(score) = cost(quad.map(|v| point(mesh, v)), min_dot, max_skew) {
            candidates.push((score, Join { left, right, b, d }));
        }
    }
    drop(links);
    // Decide all pairs before emitting faces. Resolve equal scores by input
    // face order, independent of hash ordering and project reloads.
    candidates.sort_unstable_by(|(x, a), (y, b)| {
        x.total_cmp(y)
            .then_with(|| (a.left, a.right).cmp(&(b.left, b.right)))
    });
    let mut paired = vec![None; selected.len()];
    let mut count = selected.len();
    for (_, join) in candidates {
        if paired[join.left].is_none() && paired[join.right].is_none() {
            paired[join.left] = Some(join);
            paired[join.right] = Some(join);
            count -= 1;
        }
    }
    let mut out = OutputMesh::new(mesh.vertices.len(), count, src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    let mut result = Vec::new();
    for (i, f) in faces(mesh).enumerate() {
        if let Some(join) = paired[i] {
            if i == join.left {
                out.source_face(join.left);
                out.transfer
                    .extra_faces
                    .push((out.faces.len() as u32, join.right as u32));
                result.push(out.faces.len() as u32);
                out.polygon(&join.corners(mesh, src));
            }
        } else {
            out.source_face(i);
            if selected[i] {
                result.push(out.faces.len() as u32);
            }
            out.push(f, OutputMesh::tex_face(src, i));
        }
    }
    out.result(result)
}
