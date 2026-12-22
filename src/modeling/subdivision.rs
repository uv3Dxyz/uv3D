use super::transfer::Sample;
use super::*;

#[derive(Debug)]
pub(super) struct Creases {
    vertices: Arc<[f32]>,
    edges: Vec<f32>,
}

// Each split edge joins an old endpoint to its original edge's midpoint.
// The new spokes from midpoints to face centers have no parent edge.
fn parent_edge([a, b]: [u32; 2], vertices: usize, edges: usize) -> Option<usize> {
    let [a, b] = pair(a, b).map(|p| p as usize);
    if a < vertices && (vertices..vertices + edges).contains(&b) {
        Some(b - vertices)
    } else {
        None
    }
}

impl Creases {
    pub(super) fn new(mesh: &Mesh, [vertex, edge]: [Option<&SelectionPart>; 2]) -> Self {
        let dense = |part: Option<&SelectionPart>, len| {
            let Some(part) = part else { return Vec::new() };
            let mut values = vec![0.; len];
            for (i, w) in part.entries() {
                values[i as usize] = w.clamp(0., 1.);
            }
            values
        };
        Self {
            vertices: dense(vertex, mesh.vertices.len()).into(),
            edges: dense(edge, mesh.edges.len() / 2),
        }
    }

    pub(super) fn refined(&self, vertices: usize, output: &ObjMesh) -> Self {
        // Old vertices keep their indices at every level.
        let edges = if self.edges.is_empty() {
            Vec::new()
        } else {
            output
                .topology
                .edges
                .iter()
                .map(|&pair| {
                    parent_edge(pair, vertices, self.edges.len()).map_or(0., |i| self.edges[i])
                })
                .collect()
        };
        Self {
            vertices: self.vertices.clone(),
            edges,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct SharpNeighbors([(f32, u32); 3]);

impl SharpNeighbors {
    fn add(&mut self, strength: f32, neighbor: u32) {
        let mut next = (strength, neighbor);
        for entry in &mut self.0 {
            if entry.0 < next.0 {
                std::mem::swap(entry, &mut next);
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct VertexRing<T = Vec3> {
    neighbors: T,
    centers: T,
    boundary: T,
    edges: u32,
    faces: u32,
    borders: u32,
    irregular: bool,
}

impl<T: Sample> VertexRing<T> {
    fn smooth(self, p: T) -> T {
        if self.irregular {
            return p;
        }
        if self.borders == 2 {
            return (p * 6. + self.boundary) * 0.125;
        }
        if self.borders != 0 || self.faces != self.edges || self.edges < 3 {
            return p;
        }
        // Catmull–Clark (F + 2R + (n-3)P) / n, using neighbor sums
        // to avoid a second pass over the edge midpoints.
        let n = self.edges as f32;
        ((self.centers + self.neighbors) / n + p * (n - 2.)) / n
    }
}

#[derive(Default, Clone, Copy)]
struct Edge<T = Vec3> {
    centers: T,
    faces: u32,
}

// Geometry and transferred vertex fields must use identical weights, even
// at fractional creases and intersections with an open mesh boundary.
fn refine_points<T: Sample>(
    mesh: &Mesh,
    mut rings: Vec<VertexRing<T>>,
    adjacent: &[Edge<T>],
    creases: Option<&Creases>,
    get: impl Fn(usize) -> T,
    mut set: impl FnMut(usize, T),
) {
    let v = mesh.vertices.len();
    let weights = creases.map_or(&[][..], |c| c.edges.as_slice());
    let mut sharp = vec![SharpNeighbors::default(); if weights.is_empty() { 0 } else { v }];
    for (i, &[a, b]) in mesh.edges.as_chunks::<2>().0.iter().enumerate() {
        let sum = get(a as usize) + get(b as usize);
        let mut value = sum.clone() * 0.5;
        if let Some(edge) = adjacent.get(i) {
            let w = weights.get(i).copied().unwrap_or(0.);
            if edge.faces == 2 && w < 1. {
                let smooth = (sum + edge.centers.clone()) * 0.25;
                value = if w == 0. {
                    smooth
                } else {
                    smooth * (1. - w) + value * w
                };
            }
            for (p, q) in [(a, b), (b, a)] {
                let r = &mut rings[p as usize];
                let neighbor = get(q as usize);
                r.neighbors += neighbor.clone();
                r.edges += 1;
                if edge.faces == 1 {
                    r.boundary += neighbor;
                    r.borders += 1;
                }
                r.irregular |= edge.faces > 2;
                if let Some(row) = sharp.get_mut(p as usize) {
                    row.add(if edge.faces == 1 { 1. } else { w }, q);
                }
            }
        }
        set(v + i, value);
    }
    if rings.is_empty() {
        for i in 0..v {
            set(i, get(i));
        }
        return;
    }
    for (i, r) in rings.into_iter().enumerate() {
        let p = get(i);
        let pin = creases
            .and_then(|c| c.vertices.get(i))
            .copied()
            .unwrap_or(0.);
        let [(_, a), (line, b), (corner, _)] = sharp.get(i).copied().unwrap_or_default().0;
        if r.irregular || r.faces == 0 || pin == 1. || corner == 1. {
            set(i, p);
            continue;
        }
        // A single sharp edge ends smoothly. Two form a cubic crease and
        // three meet at a corner. Blend those rules by incident strengths.
        let mut value = r.smooth(p.clone());
        if line > 0. {
            let along = (p.clone() * 6. + get(a as usize) + get(b as usize)) * 0.125;
            value = value * (1. - line) + along * (line - corner) + p.clone() * corner;
        }
        if pin > 0. {
            value = value * (1. - pin) + p * pin;
        }
        set(i, value);
    }
}

pub(super) fn step(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    method: Method,
    creases: Option<&Creases>,
) -> Result<ObjMesh, &'static str> {
    let edges = mesh.edges.as_chunks::<2>().0;
    let v = mesh.vertices.len();
    let f = faces(mesh).len();
    let quads = mesh.faces.corners.len();
    let mut out = OutputMesh::new(v + edges.len() + f, quads, src)?;
    let smooth = method == Method::CatmullClark;
    let mut ring = if smooth {
        vec![VertexRing::<Vec3>::default(); v]
    } else {
        Vec::new()
    };
    let mut adjacent = if smooth {
        vec![Edge::<Vec3>::default(); edges.len()]
    } else {
        Vec::new()
    };
    let mut by_pair = ahash::HashMap::default();
    by_pair.reserve(edges.len());
    for (i, &[a, b]) in edges.iter().enumerate() {
        by_pair.insert(pair(a, b), i);
    }
    // Subdivide loose edges using the same edge midpoint indices as faces.
    for [a, b] in std::mem::take(&mut out.loose) {
        let middle = (v + by_pair[&pair(a, b)]) as u32;
        out.loose.extend([[a, middle], [middle, b]]);
    }
    // Keep original vertices first, then one vertex per edge and one per face.
    // This ordering is independent of positions and smoothing settings.
    out.positions.resize(v + edges.len(), [0.; 3]);
    for (i, face) in faces(mesh).enumerate() {
        let n = face.len();
        let center = face[..n].iter().map(|&a| position(mesh, a)).sum::<Vec3>() / n as f32;
        let center_id = out.positions.len() as u32;
        out.positions.push(center.to_array());
        let tex = OutputMesh::tex_face(src, i);
        let center_uv = if tex[..n].iter().all(Option::is_some) {
            let avg = tex[..n]
                .iter()
                .flatten()
                .map(|&t| Vec2::from(out.uv[t as usize]))
                .sum::<Vec2>()
                / n as f32;
            out.uv.push(avg.to_array());
            Some(out.uv.len() as u32 - 1)
        } else {
            None
        };
        let mut mid: Polygon<u32> = smallvec::smallvec![0;n];
        let mut uv_mid: TexFace = smallvec::smallvec![None;n];
        for j in 0..n {
            let next = (j + 1) % n;
            let a = face[j];
            let e = by_pair[&pair(a, face[next])];
            mid[j] = (v + e) as u32;
            let (start, end) = if edges[e][0] == a {
                (j, next)
            } else {
                (next, j)
            };
            uv_mid[j] = out.uv_split(mid[j], tex[start], tex[end], 0.5);
            if smooth {
                let r = &mut ring[a as usize];
                r.centers += center;
                r.faces += 1;
                adjacent[e].centers += center;
                adjacent[e].faces += 1;
            }
        }
        for j in 0..n {
            let prev = (j + n - 1) % n;
            out.push(
                [face[j], mid[j], center_id, mid[prev]],
                [tex[j], uv_mid[j], center_uv, uv_mid[prev]],
            );
        }
    }
    refine_points(
        mesh,
        ring,
        &adjacent,
        creases,
        |i| Vec3::from(mesh.vertices[i].position),
        |i, p| out.positions[i] = p.into(),
    );
    out.finish()
}

// Use the same point ordering, boundary rules and Catmull-Clark stencil
// as step(). Intermediate levels stay continuous even for Boolean inputs.
pub(super) fn interpolate<T: Sample>(
    mesh: &Mesh,
    output: &ObjMesh,
    method: Method,
    domain: Element,
    input: &[T],
    creases: Option<&Creases>,
) -> Vec<T> {
    let edges = mesh.edges.as_chunks::<2>().0;
    let v = mesh.vertices.len();
    if domain == Element::Face {
        return faces(mesh)
            .zip(input)
            .flat_map(|(f, w)| std::iter::repeat_n(w.clone(), f.len()))
            .collect();
    }
    if domain == Element::Edge {
        return output
            .topology
            .edges
            .iter()
            .map(|&e| {
                parent_edge(e, v, edges.len())
                    .map(|i| input[i].clone())
                    .unwrap_or_default()
            })
            .collect();
    }
    let smooth = method == Method::CatmullClark;
    let mut result = input.to_vec();
    result.resize(v + edges.len(), T::default());
    let mut rings = vec![VertexRing::<T>::default(); if smooth { v } else { 0 }];
    let mut adjacent = vec![Edge::<T>::default(); if smooth { edges.len() } else { 0 }];
    let mut indices = ahash::HashMap::default();
    if smooth {
        for (i, &[a, b]) in edges.iter().enumerate() {
            indices.insert(pair(a, b), i);
        }
    }
    for face in faces(mesh) {
        let avg = face.iter().map(|&i| input[i as usize].clone()).sum::<T>() / face.len() as f32;
        result.push(avg.clone());
        if smooth {
            for (i, &a) in face.iter().enumerate() {
                let r = &mut rings[a as usize];
                r.centers += avg.clone();
                r.faces += 1;
                let e = &mut adjacent[indices[&pair(a, face[(i + 1) % face.len()])]];
                e.centers += avg.clone();
                e.faces += 1;
            }
        }
    }
    refine_points(
        mesh,
        rings,
        &adjacent,
        creases,
        |i| input[i].clone(),
        |i, p| result[i] = p,
    );
    result
}
