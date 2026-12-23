//! An axis locates the seam on the rest mesh. Across that seam, match
//! polygon rings in reverse order, independently of vertex numbering and
//! the current pose. Never fall back to projecting onto a nearby surface.
use super::*;
mod search;
pub(in crate::modeling::alignment) use search::{Reflection, detect, match_shells};

const NONE: u32 = u32::MAX;
const UNMATCHED: &str = "No matching topology here. Try another axis or turn off Topology.";
type Corner = (u32, usize);
type Edges = HashMap<(u32, u32), Corner>;

pub(super) struct Mapping {
    vertices: Vec<u32>,
    faces: Vec<u32>,
}

fn ring_edges(ring: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

impl Mapping {
    pub(super) fn indices(self) -> Vec<u32> {
        self.vertices
    }
    pub(super) fn build(mesh: &Mesh, rest: &[Vec3], axis: usize) -> Self {
        let faces = &mesh.faces;
        let mut map = Self {
            vertices: vec![NONE; rest.len()],
            faces: vec![NONE; faces.len()],
        };
        let mut edges = Edges::with_capacity(faces.corners.len());
        for (f, ring) in faces.iter().enumerate() {
            for (i, key) in ring_edges(ring).enumerate() {
                if edges.insert(key, (f as u32, i)).is_some() {
                    // A directed edge needs one unambiguous owner.
                    return map;
                }
            }
        }

        let mut visited = vec![false; faces.len()];
        let mut component = Vec::new();
        let mut seeds = Vec::new();
        for first in 0..faces.len() {
            if visited[first] {
                continue;
            }
            component.clear();
            seeds.clear();
            component.push(first);
            visited[first] = true;
            let mut cursor = 0;
            let mut low = f32::INFINITY;
            let mut high = f32::NEG_INFINITY;
            while cursor < component.len() {
                let f = component[cursor];
                cursor += 1;
                let ring = faces.get(f);
                for (i, (a, b)) in ring_edges(ring).enumerate() {
                    let p = rest[a as usize];
                    let q = rest[b as usize];
                    low = low.min(p[axis]);
                    high = high.max(p[axis]);
                    let src = (f as u32, i);
                    let length = p.distance_squared(q).max(f32::MIN_POSITIVE);
                    // A seam can also cut diagonally across a polygon. Its
                    // fixed corner then swaps the two adjacent edges.
                    let prev = (i + ring.len() - 1) % ring.len();
                    let r = rest[ring[prev] as usize];
                    if r[axis] * q[axis] < 0. {
                        let mut reflected = q;
                        reflected[axis] *= -1.;
                        let error = (reflected.distance_squared(r) + 4. * p[axis].powi(2)) / length;
                        if error < 0.5 {
                            seeds.push((error, src, (f as u32, prev)));
                        }
                    }
                    if let Some(&dst) = edges.get(&(b, a)) {
                        if !std::mem::replace(&mut visited[dst.0 as usize], true) {
                            component.push(dst.0 as usize);
                        }
                        if a > b {
                            continue;
                        }
                        // A seam edge keeps its endpoints and swaps faces.
                        let error = (p[axis] * p[axis] + q[axis] * q[axis]) / length;
                        if error < 0.5 {
                            seeds.push((error, src, dst));
                        }
                    }
                    // An edge crossing the seam swaps endpoints within
                    // the same polygon (e.g. the middle of a quad strip).
                    if p[axis] * q[axis] < 0. {
                        let mut reflected = p;
                        reflected[axis] *= -1.;
                        seeds.push((reflected.distance_squared(q) / length, src, src));
                    }
                }
            }
            if low == 0. && high == 0. {
                for &f in &component {
                    map.faces[f] = f as u32;
                    for &v in faces.get(f) {
                        map.vertices[v as usize] = v;
                    }
                }
                continue;
            }
            if low >= 0. || high <= 0. {
                continue;
            }
            seeds.sort_by(|a, b| a.0.total_cmp(&b.0));
            // An asymmetric pose can put a different edge closer to the
            // plane. Bound retries on meshes without reflection symmetry.
            for &(_, src, dst) in seeds.iter().take(8) {
                if map.trace(mesh, &edges, src, dst)
                    && component.iter().all(|&f| {
                        let other = map.faces[f];
                        other != NONE
                            && map.faces[other as usize] == f as u32
                            && faces.get(f).iter().all(|&v| {
                                let w = map.vertices[v as usize];
                                w != NONE && map.vertices[w as usize] == v
                            })
                    })
                {
                    break;
                }
                for &f in &component {
                    map.faces[f] = NONE;
                    for &v in faces.get(f) {
                        map.vertices[v as usize] = NONE;
                    }
                }
            }
        }
        map
    }

    fn trace(&mut self, mesh: &Mesh, edges: &Edges, src: Corner, dst: Corner) -> bool {
        self.trace_into(mesh, edges, mesh, edges, src, dst)
    }

    fn trace_into(
        &mut self,
        mesh: &Mesh,
        edges: &Edges,
        target: &Mesh,
        target_edges: &Edges,
        src: Corner,
        dst: Corner,
    ) -> bool {
        let mut pending = vec![(src, dst)];
        while let Some(((f, i), (other, j))) = pending.pop() {
            let ring = mesh.faces.get(f as usize);
            let opposite = target.faces.get(other as usize);
            let n = ring.len();
            if n != opposite.len() {
                return false;
            }
            let paired = &mut self.faces[f as usize];
            if *paired != NONE {
                if *paired != other || self.vertices[ring[i] as usize] != opposite[(j + 1) % n] {
                    return false;
                }
                continue;
            }
            *paired = other;
            for k in 0..n {
                let a = ring[(i + k) % n];
                let b = ring[(i + k + 1) % n];
                let ma = opposite[(j + 1 + n - k) % n];
                let mb = opposite[(j + n - k) % n];
                let v = &mut self.vertices[a as usize];
                if *v != NONE && *v != ma {
                    return false;
                }
                *v = ma;
                match (edges.get(&(b, a)), target_edges.get(&(ma, mb))) {
                    (Some(&s), Some(&t)) => pending.push((s, t)),
                    (None, None) => (),
                    _ => return false,
                }
            }
        }
        true
    }

    pub(super) fn mirror(&self, mesh: &Mesh, a: Anchor) -> ResultOf<Anchor> {
        let mapped = a.indices.map(|i| self.vertices[i as usize]);
        if mapped.contains(&NONE) {
            return Err(UNMATCHED);
        }
        let Some(tri) = a.triangle else {
            return Ok(Anchor::vertex(mapped[0]));
        };
        let face = self.faces[mesh.faces.triangle_faces[tri as usize] as usize];
        if face == NONE {
            return Err(UNMATCHED);
        }
        let range = mesh.faces.indices(face as usize);
        let first = range.start / 3;
        let triangles = mesh.indices[range].as_chunks::<3>().0;
        for (i, &ids) in triangles.iter().enumerate() {
            if ids.iter().all(|v| mapped.contains(v)) {
                let weights =
                    ids.map(|id| a.weights[mapped.iter().position(|&i| i == id).unwrap()]);
                return Ok(Anchor {
                    triangle: Some((first + i) as u32),
                    indices: ids,
                    weights,
                });
            }
        }
        // Opposite diagonals need a change of barycentric basis. A regular
        // polygon gives both rings the same coordinates regardless of pose.
        let ring = mesh.faces.get(face as usize);
        let coord = |id| {
            let i = ring.iter().position(|&v| v == id).unwrap();
            Vec2::from_angle(std::f32::consts::TAU * i as f32 / ring.len() as f32).extend(0.)
        };
        let target = Anchor {
            indices: mapped,
            ..a
        }
        .position(|v| Some(coord(v)))
        .unwrap();
        triangles
            .iter()
            .enumerate()
            .map(|(i, &ids)| {
                let h = spatial::closest(ids.map(coord), target);
                (h.distance_sq, Anchor::on_face(first + i, ids, h.bary))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, a)| a)
            .ok_or(UNMATCHED)
    }
}
