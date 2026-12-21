use super::*;
use smallvec::SmallVec;

type Corner = (u32, Option<u32>);

impl OutputMesh {
    fn texture(&mut self, value: Vec2) -> Option<u32> {
        if self.uv.is_empty() {
            return None;
        }
        self.uv.push(value.to_array());
        Some(self.uv.len() as u32 - 1)
    }
}

// One side of a chamfer, in the winding of the original face.
struct Side {
    face: u32,
    start: u32,
    trimmed: [u32; 2],
}

#[derive(Default)]
struct Edge {
    selected: bool,
    count: u32,
    first: Option<Side>,
    // Each endpoint on a non-beveled edge has a single shared setback.
    anchors: [Option<u32>; 2],
}

type Links = SmallVec<[(u32, u32); 4]>;

fn edges(mesh: &Mesh, mask: Option<&Mask>) -> (Vec<bool>, ahash::HashMap<[u32; 2], Edge>) {
    let mut touched = vec![false; mesh.vertices.len()];
    let mut edges = ahash::HashMap::<_, Edge>::default();
    let pairs = mesh.edges.as_chunks::<2>().0;
    edges.reserve(pairs.len());
    for (i, f) in faces(mesh).enumerate() {
        let n = f.len();
        let choose = mask.is_none_or(|m| {
            m.domain == Element::Face && m.elements.binary_search(&(i as u32)).is_ok()
        });
        for j in 0..n {
            let edge = edges.entry(pair(f[j], f[(j + 1) % n])).or_default();
            edge.count += 1;
            edge.selected |= choose;
        }
    }
    if let Some(m) = mask {
        for &idx in m.elements.iter() {
            match m.domain {
                Element::Vertex => touched[idx as usize] = true,
                Element::Edge => {
                    let [a, b] = pairs[idx as usize];
                    if let Some(edge) = edges.get_mut(&pair(a, b)) {
                        edge.selected = true;
                    }
                }
                Element::Face => {}
            }
        }
    }
    for (&[a, b], edge) in &mut edges {
        if edge.selected {
            touched[a as usize] = true;
            touched[b as usize] = true;
            // Border edges only have one supporting plane. Trim the end
            // corners there instead of inventing a second face.
            edge.selected = edge.count > 1;
        }
    }
    (touched, edges)
}

// A quadratic rational arc tangent to each supporting plane.
fn arc(a: Vec3, b: Vec3, corner: Vec3, t: f32) -> Vec3 {
    let cosine = (a - corner)
        .normalize_or_zero()
        .dot((b - corner).normalize_or_zero());
    let weight = ((1. - cosine) * 0.5).clamp(0., 1.).sqrt();
    let x = (1. - t).powi(2);
    let y = 2. * (1. - t) * t * weight;
    let z = t * t;
    (x * a + y * corner + z * b) / (x + y + z)
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: Bevel,
    mask: Option<&Mask>,
) -> Output {
    let (touched, mut edges) = edges(mesh, mask);
    let segments = settings.segments as usize;
    let mut extra = 0;
    let mut strips = 0;
    for (&[a, b], edge) in &edges {
        if !touched[a as usize] && !touched[b as usize] {
            continue;
        }
        if edge.count > 2 {
            return Err("Bevel needs manifold edges at the selected corners.");
        }
        if edge.selected {
            strips += segments;
            extra += 2 * (segments - 1)
        }
    }
    // Test the size of the strips before expanding any high segment counts.
    let mut out = OutputMesh::new(mesh.vertices.len() + extra, faces(mesh).len() + strips, src)?;
    let mut kept = vec![0; mesh.vertices.len()];
    let mut links = vec![Links::new(); mesh.vertices.len()];
    for (i, &remove) in touched.iter().enumerate() {
        if !remove {
            kept[i] = out.copy_vertex(position(mesh, i as u32), i as u32);
        }
    }
    for endpoints in &mut out.loose {
        for v in endpoints {
            if touched[*v as usize] {
                return Err("A selected bevel corner has a loose edge attached.");
            }
            *v = kept[*v as usize];
        }
    }
    // Two selected edges meeting at a three-way corner share their
    // complete arc, including all intermediate vertices.
    let mut arcs = ahash::HashMap::default();
    let mut selected = Vec::new();
    for (i, f) in faces(mesh).enumerate() {
        let n = f.len();
        let uv = OutputMesh::tex_face(src, i);
        let mut polygon = SmallVec::<[Corner; 8]>::new();
        let mut ends: SmallVec<[[u32; 2]; 4]> = smallvec::smallvec![[0u32;2];n];
        for j in 0..n {
            let v = f[j];
            let start = polygon.len();
            if !touched[v as usize] {
                polygon.push((kept[v as usize], uv[j]));
            } else {
                let prev = (j + n - 1) % n;
                let next = (j + 1) % n;
                let p = position(mesh, v);
                let [a, b] = [prev, next].map(|k| position(mesh, f[k]) - p);
                let [left, right] = [prev, next].map(|k| edges[&pair(v, f[k])].selected);
                if a.length_squared() == 0. || b.length_squared() == 0. {
                    return Err("A beveled corner has a zero-length edge.");
                }
                if left && right {
                    // Intersect the two parallel offset lines in this face.
                    let sin = a.normalize().cross(b.normalize()).length();
                    let d = (settings.width / sin.max(1e-6)).min(0.49 * a.length().min(b.length()));
                    let (u, w) = (d / a.length(), d / b.length());
                    let id = out.weighted_vertex(
                        p + u * a + w * b,
                        &[(v, 1. - u - w), (f[prev], u), (f[next], w)],
                    );
                    let tex = match (uv[j], uv[prev], uv[next]) {
                        (Some(t), Some(l), Some(r)) => {
                            let base = Vec2::from(out.uv[t as usize]);
                            let l = Vec2::from(out.uv[l as usize]);
                            let r = Vec2::from(out.uv[r as usize]);
                            out.texture(base + u * (l - base) + w * (r - base))
                        }
                        _ => None,
                    };
                    polygon.push((id, tex));
                } else {
                    for (k, delta, selected) in [(prev, a, left), (next, b, right)] {
                        if selected {
                            continue;
                        }
                        let key = pair(v, f[k]);
                        let t = (settings.width / delta.length()).min(0.49);
                        let edge = edges.get_mut(&key).unwrap();
                        let id = *edge.anchors[usize::from(v == key[1])].get_or_insert_with(|| {
                            out.weighted_vertex(p + t * delta, &[(v, 1. - t), (f[k], t)])
                        });
                        let tex = out.uv_split(id, uv[j], uv[k], t);
                        polygon.push((id, tex));
                    }
                }
            }
            let incoming = polygon[start].0;
            let outgoing = polygon.last().unwrap().0;
            if incoming != outgoing {
                links[v as usize].push((outgoing, incoming));
            }
            ends[j] = [incoming, outgoing];
        }
        out.source_face(i);
        out.polygon(&polygon);
        for j in 0..n {
            let k = (j + 1) % n;
            let (a, b) = (f[j], f[k]);
            let edge = edges.get_mut(&pair(a, b)).unwrap();
            if !edge.selected {
                continue;
            }
            let end = [ends[j][1], ends[k][0]];
            let Some(other) = edge.first.take() else {
                edge.first = Some(Side {
                    face: i as u32,
                    start: a,
                    trimmed: end,
                });
                continue;
            };
            if other.start == a {
                return Err("Adjacent faces have inconsistent winding.");
            }
            let begin = [other.trimmed[1], other.trimmed[0]];
            let mut last = end;
            for step in 1..=segments {
                let next = if step == segments {
                    begin
                } else {
                    [0, 1].map(|j| {
                        let key = if end[j] < begin[j] {
                            (end[j], begin[j], step)
                        } else {
                            (begin[j], end[j], segments - step)
                        };
                        *arcs.entry(key).or_insert_with(|| {
                            let p = out.positions[end[j] as usize].into();
                            let q = out.positions[begin[j] as usize].into();
                            let id = out.vertex(arc(
                                p,
                                q,
                                position(mesh, [a, b][j]),
                                step as f32 / segments as f32,
                            ));
                            out.transfer.blends.push((
                                id,
                                end[j],
                                begin[j],
                                step as f32 / segments as f32,
                            ));
                            id
                        })
                    })
                };
                selected.push(out.faces.len() as u32);
                out.transfer
                    .extra_faces
                    .push((out.faces.len() as u32, other.face));
                out.wall([last[1], last[0], next[0], next[1]]);
                for (vertex, x, y) in [(a, next[0], last[0]), (b, last[1], next[1])] {
                    let ring = &mut links[vertex as usize];
                    if let Some(index) = ring.iter().position(|&e| e == (y, x)) {
                        ring.swap_remove(index);
                    } else {
                        ring.push((x, y));
                    }
                }
                last = next;
            }
        }
    }
    // Walk the directed hole boundary at each original vertex. Two
    // opposing edges already meet. An open chain ends at a mesh boundary.
    let mut incident = vec![SmallVec::<[u32; 4]>::new(); links.len()];
    for (i, f) in faces(mesh).enumerate() {
        for &v in f {
            if links[v as usize].len() >= 3 {
                incident[v as usize].push(i as u32);
            }
        }
    }
    for (i, ring) in links.iter_mut().enumerate() {
        if ring.len() < 3 {
            continue;
        }
        let (first, mut next) = ring.pop().unwrap();
        let mut boundary = vec![first];
        while next != first {
            let Some(k) = ring.iter().position(|&(v, _)| v == next) else {
                break;
            };
            boundary.push(next);
            next = ring.swap_remove(k).1;
        }
        if next != first {
            continue;
        }
        if !ring.is_empty() {
            return Err("Bevel cannot join disconnected fans at a vertex.");
        }
        let n = boundary.len();
        if n < 3 {
            continue;
        }
        let start = out.faces.len() as u32;
        out.source_face(incident[i][0] as usize);
        let points: Vec<_> = boundary
            .iter()
            .enumerate()
            .map(|(j, &id)| {
                let uv = Vec2::from_angle(std::f32::consts::TAU * j as f32 / n as f32) * 0.5
                    + Vec2::splat(0.5);
                (id, out.texture(uv))
            })
            .collect();
        if n <= 4 {
            out.polygon(&points);
        } else {
            let avg = boundary
                .iter()
                .map(|&v| Vec3::from(out.positions[v as usize]))
                .sum::<Vec3>()
                / n as f32;
            // Round a segmented multi-edge junction towards its old vertex.
            let p = if segments > 1 && n >= segments * 3 {
                avg.lerp(position(mesh, i as u32), 0.2)
            } else {
                avg
            };
            let center = (out.copy_vertex(p, i as u32), out.texture(Vec2::splat(0.5)));
            for j in 0..n {
                out.polygon(&[points[j], points[(j + 1) % n], center]);
            }
        }
        for face in start..out.faces.len() as u32 {
            out.transfer
                .extra_faces
                .extend(incident[i][1..].iter().map(|&src| (face, src)));
            selected.push(face);
        }
    }
    if !touched.iter().any(|&v| v) {
        return Err("Select vertices, edges or faces to bevel.");
    }
    out.result(selected)
}
