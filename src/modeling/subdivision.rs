use super::*;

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

impl<T: super::transfer::Sample> VertexRing<T> {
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

pub(super) fn step(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    method: Method,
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
    for (e, &[a, b]) in edges.iter().enumerate() {
        let sum = position(mesh, a) + position(mesh, b);
        let mut value = sum * 0.5;
        if smooth {
            let edge = adjacent[e];
            if edge.faces == 2 {
                value = (sum + edge.centers) * 0.25;
            }
            for (p, q) in [(a, b), (b, a)] {
                let r = &mut ring[p as usize];
                let neighbor = position(mesh, q);
                r.neighbors += neighbor;
                r.edges += 1;
                if edge.faces == 1 {
                    r.boundary += neighbor;
                    r.borders += 1;
                }
                if edge.faces > 2 {
                    r.irregular = true;
                }
            }
        }
        out.positions[v + e] = value.to_array();
    }
    for (i, vertex) in mesh.vertices.iter().enumerate() {
        out.positions[i] = if smooth {
            ring[i].smooth(vertex.position.into()).to_array()
        } else {
            vertex.position
        };
    }
    out.finish()
}

// Use the same point ordering, boundary rules and Catmull-Clark stencil
// as step(). Intermediate levels stay continuous even for Boolean inputs.
pub(super) fn interpolate<T: super::transfer::Sample>(
    mesh: &Mesh,
    output: &ObjMesh,
    method: Method,
    domain: Element,
    input: &[T],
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
            .map(|&[a, b]| {
                let [a, b] = pair(a, b).map(|p| p as usize);
                if a < v && (v..v + edges.len()).contains(&b) {
                    input[b - v].clone()
                } else {
                    T::default()
                }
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
    for (i, &[a, b]) in edges.iter().enumerate() {
        let sum = input[a as usize].clone() + input[b as usize].clone();
        result[v + i] = sum.clone() * 0.5;
        if smooth {
            let e = &adjacent[i];
            if e.faces == 2 {
                result[v + i] = (sum + e.centers.clone()) * 0.25;
            }
            for (p, q) in [(a, b), (b, a)] {
                let r = &mut rings[p as usize];
                r.edges += 1;
                r.neighbors += input[q as usize].clone();
                if e.faces == 1 {
                    r.boundary += input[q as usize].clone();
                    r.borders += 1;
                }
                r.irregular |= e.faces > 2;
            }
        }
    }
    for (i, r) in rings.into_iter().enumerate() {
        result[i] = r.smooth(input[i].clone());
    }
    result
}
