use super::*;
use smallvec::SmallVec;

struct Incident {
    edge: usize,
    faces: SmallVec<[usize; 2]>,
}

type Incidence = ahash::HashMap<[u32; 2], Incident>;

// For each traversed face, keep the index of the first edge, and which way
// along the face boundary its directed cut runs.
struct Slice {
    corner: usize,
    first: usize,
    opposite: Option<usize>,
    reverse: bool,
}

pub(crate) struct Ring {
    edges: Vec<[u32; 2]>,
    slices: ahash::HashMap<usize, Slice>,
}

// Sliding preserves connectivity. Interpolate from the original endpoints
// each time so repeated changes never accumulate rounding error.
#[derive(Debug)]
pub(super) struct Slide {
    edges: Vec<[u32; 2]>,
    splits: ahash::HashMap<(u32, u32, u32), u32>,
}

impl Slide {
    pub(super) fn update(&self, mesh: &mut ObjMesh, cut: LoopCut) {
        let n = cut.cuts as usize;
        let start = mesh.positions.len() - self.edges.len() * n;
        let (original, added) = mesh.positions.split_at_mut(start);
        for (&[a, b], points) in self.edges.iter().zip(added.chunks_exact_mut(n)) {
            let a = Vec3::from(original[a as usize]);
            let b = Vec3::from(original[b as usize]);
            for (j, p) in points.iter_mut().enumerate() {
                *p = a.lerp(b, cut.fraction(j as u32 + 1)).to_array();
            }
        }
        for (&(vertex, a, b), &id) in &self.splits {
            let j = (vertex as usize - start) % n;
            let a = Vec2::from(mesh.uv[a as usize]);
            let b = Vec2::from(mesh.uv[b as usize]);
            mesh.uv[id as usize] = a.lerp(b, cut.fraction(j as u32 + 1)).to_array();
        }
    }
}

pub(crate) struct Connectivity(Incidence);

impl Connectivity {
    pub fn new(mesh: &Mesh) -> Self {
        let mut incident = Incidence::default();
        incident.reserve(mesh.edges.len() / 2);
        for (edge, &[a, b]) in mesh.edges.as_chunks::<2>().0.iter().enumerate() {
            incident.insert(
                pair(a, b),
                Incident {
                    edge,
                    faces: SmallVec::new(),
                },
            );
        }
        for (i, face) in faces(mesh).enumerate() {
            for j in 0..face.len() {
                let (a, b) = (face[j], face[(j + 1) % face.len()]);
                if a != b {
                    incident.get_mut(&pair(a, b)).unwrap().faces.push(i);
                }
            }
        }
        Self(incident)
    }

    pub fn edge(&self, [a, b]: [u32; 2]) -> Option<usize> {
        self.0.get(&pair(a, b)).map(|inc| inc.edge)
    }

    pub(super) fn adjacent(&self, [a, b]: [u32; 2]) -> &[usize] {
        &self.0[&pair(a, b)].faces
    }

    pub fn ring(&self, mesh: &Mesh, edge: usize) -> Result<Ring, &'static str> {
        let seed = mesh
            .edges
            .as_chunks::<2>()
            .0
            .get(edge)
            .copied()
            .ok_or("Choose an edge on the input mesh.")?;
        let mut edges = vec![seed];
        let mut known = ahash::HashMap::default();
        known.insert(pair(seed[0], seed[1]), 0);
        let mut slices = ahash::HashMap::<usize, Slice>::default();
        let mut next = 0;
        let mut quads = 0;
        while next < edges.len() {
            let first = next;
            let [a, b] = edges[first];
            next += 1;
            let around = &self.0[&pair(a, b)].faces;
            if around.is_empty() {
                return Err("This edge has no faces.");
            }
            if around.len() > 2 {
                return Err("The ring crosses a non-manifold edge.");
            }
            for &i in around {
                if let Some(slice) = slices.get(&i) {
                    if slice.first == first || slice.opposite == Some(first) {
                        continue;
                    }
                    return Err("The ring crosses itself. Choose another edge.");
                }
                let face = mesh.faces.get(i);
                let n = face.len();
                let corner = (0..n)
                    .find(|&j| pair(face[j], face[(j + 1) % n]) == pair(a, b))
                    .unwrap();
                let reverse = face[corner] != a;
                let opposite = if n == 4 {
                    quads += 1;
                    // Across the quad, preserve the direction of slide even
                    // if neighboring faces use different winding.
                    let (c, d) = (face[(corner + 2) % 4], face[(corner + 3) % 4]);
                    let oriented = if reverse { [c, d] } else { [d, c] };
                    let other = *known.entry(pair(c, d)).or_insert_with(|| {
                        edges.push(oriented);
                        edges.len() - 1
                    });
                    if edges[other] != oriented {
                        return Err("The ring twists back on itself.");
                    }
                    Some(other)
                } else {
                    None
                };
                slices.insert(
                    i,
                    Slice {
                        corner,
                        first,
                        opposite,
                        reverse,
                    },
                );
            }
        }
        if quads == 0 {
            return Err("Loop Cut needs an edge touching a quad.");
        }
        Ok(Ring { edges, slices })
    }
}

impl Ring {
    pub fn new(mesh: &Mesh, edge: u32) -> Result<Self, &'static str> {
        Connectivity::new(mesh).ring(mesh, edge.saturating_sub(1) as usize)
    }

    pub fn preview(&self, mesh: &Mesh, cut: LoopCut, mut draw: impl FnMut(Vec3, Vec3)) {
        for (&i, slice) in &self.slices {
            for j in 1..=cut.cuts {
                let point = |e: usize| {
                    let [a, b] = self.edges[e];
                    position(mesh, a).lerp(position(mesh, b), cut.fraction(j))
                };
                let end = if let Some(other) = slice.opposite {
                    point(other)
                } else {
                    let tri = mesh.faces.get(i);
                    if tri.len() > 4 {
                        continue;
                    }
                    position(mesh, tri[(slice.corner + 2) % 3])
                };
                draw(point(slice.first), end);
            }
        }
    }

    pub(super) fn split(self, mesh: &Mesh, src: Option<&ObjMesh>, cut: LoopCut) -> Output {
        self.split_all(mesh, src, cut, &Default::default(), &Default::default())
    }

    fn split_all(
        self,
        mesh: &Mesh,
        src: Option<&ObjMesh>,
        cut: LoopCut,
        crossings: &ahash::HashSet<usize>,
        lookup: &ahash::HashMap<[u32; 2], usize>,
    ) -> Output {
        let n = cut.cuts as usize;
        let v = mesh.vertices.len();
        let mut out = OutputMesh::new(
            v + n * self.edges.len() + n * n * crossings.len(),
            faces(mesh).len() + n * self.slices.len() + n * (n + 1) * crossings.len(),
            src,
        )?;
        out.positions
            .extend(mesh.vertices.iter().map(|p| p.position));
        for &[a, b] in &self.edges {
            for j in 1..=cut.cuts {
                let t = cut.fraction(j);
                out.weighted_vertex(
                    position(mesh, a).lerp(position(mesh, b), t),
                    &[(a, 1. - t), (b, t)],
                );
            }
        }
        for (i, face) in faces(mesh).enumerate() {
            out.source_face(i);
            let uv = OutputMesh::tex_face(src, i);
            let Some(slice) = self.slices.get(&i) else {
                out.push(face, uv);
                continue;
            };
            // A ring ends at an n-gon. Insert its new boundary points
            // without cutting across the interior or leaving a crack.
            if face.len() > 4 {
                let mut points = Vec::with_capacity(face.len() + n);
                for (j, &corner) in face.iter().enumerate() {
                    points.push((corner, uv[j]));
                    if j == slice.corner {
                        let k = (j + 1) % face.len();
                        let (a, b) = if slice.reverse { (k, j) } else { (j, k) };
                        for step in 0..n {
                            let s = if slice.reverse { n - 1 - step } else { step };
                            let id = (v + n * slice.first + s) as u32;
                            let t = cut.fraction(s as u32 + 1);
                            points.push((id, out.uv_split(id, uv[a], uv[b], t)));
                        }
                    }
                }
                out.polygon(&points);
                continue;
            }
            if crossings.contains(&i) {
                let mut side = |from: usize, to: usize| {
                    let e = lookup[&pair(face[from], face[to])];
                    let reverse = self.edges[e][0] != face[from];
                    let (a, b) = if reverse { (to, from) } else { (from, to) };
                    let mut line = Vec::with_capacity(n + 2);
                    line.push((face[from], uv[from], 0.));
                    for step in 0..n {
                        let j = if reverse { n - 1 - step } else { step };
                        let vertex = (v + n * e + j) as u32;
                        let t = cut.fraction(j as u32 + 1);
                        let tex = out.uv_split(vertex, uv[a], uv[b], t);
                        line.push((vertex, tex, if reverse { 1. - t } else { t }));
                    }
                    line.push((face[to], uv[to], 1.));
                    line
                };
                let (bottom, top, left, right) = (side(0, 1), side(3, 2), side(0, 3), side(1, 2));
                let mut previous = bottom.clone();
                for y in 1..=n + 1 {
                    let mut row = if y == n + 1 {
                        top.clone()
                    } else {
                        Vec::with_capacity(n + 2)
                    };
                    if y <= n {
                        let t = left[y].2;
                        row.push(left[y]);
                        for x in 1..=n {
                            let (a, u, _) = bottom[x];
                            let (b, w, _) = top[x];
                            let p = Vec3::from(out.positions[a as usize])
                                .lerp(out.positions[b as usize].into(), t);
                            let vertex = out.vertex(p);
                            out.transfer.blends.push((vertex, a, b, t));
                            let tex = out.uv_split(vertex, u, w, t);
                            row.push((vertex, tex, t));
                        }
                        row.push(right[y]);
                    }
                    for x in 0..=n {
                        let quad = [previous[x], previous[x + 1], row[x + 1], row[x]];
                        out.push(quad.map(|p| p.0), quad.map(|p| p.1));
                    }
                    previous = row;
                }
                continue;
            }
            let count = if slice.opposite.is_some() { 4 } else { 3 };
            let [a, b, c, d] = [0, 1, 2, count - 1].map(|j| (slice.corner + j) % count);
            let mut left = [face[a], face[d]];
            let mut tex = [uv[a], uv[d]];
            for step in 0..=n {
                let (right, tex_right) = if step == n {
                    ([face[b], face[c]], [uv[b], uv[c]])
                } else {
                    let j = if slice.reverse { n - 1 - step } else { step };
                    let t = cut.fraction(j as u32 + 1);
                    let split = |edge: usize| (v + n * edge + j) as u32;
                    let mut tex_at = |vertex, start: usize, end: usize| {
                        let (u, v) = if slice.reverse {
                            (end, start)
                        } else {
                            (start, end)
                        };
                        out.uv_split(vertex, uv[u], uv[v], t)
                    };
                    let first = split(slice.first);
                    let opposite = slice.opposite.map_or(face[c], split);
                    let opposite_uv = if slice.opposite.is_some() {
                        tex_at(opposite, d, c)
                    } else {
                        uv[c]
                    };
                    ([first, opposite], [tex_at(first, a, b), opposite_uv])
                };
                // On an ending triangle the far endpoints coincide. Splitting
                // the triangle into a fan avoids a crack at the last edge.
                let ids = [left[0], right[0], right[1], left[1]];
                let texture = [tex[0], tex_right[0], tex_right[1], tex[1]];
                out.push(&ids[..count], &texture[..count]);
                left = right;
                tex = tex_right;
            }
        }
        // Interior grid intersections depend on two slide directions.
        if !crossings.is_empty() {
            return out.result(Vec::new());
        }
        let slide = Slide {
            edges: self.edges,
            splits: std::mem::take(&mut out.splits),
        };
        Ok(Generated {
            transfer: std::mem::take(&mut out.transfer),
            mesh: Arc::new(out.finish()?),
            selection: Default::default(),
            details: ModelDetails::Slide(slide),
        })
    }
}

// An edge attribute may contain several seeds from one ring. Trace each
// ring once, then split all marked faces against the original edge indices.
pub(super) fn masked(mesh: &Mesh, src: Option<&ObjMesh>, cut: LoopCut, indices: &[u32]) -> Output {
    let connectivity = Connectivity::new(mesh);
    let mut result = Ring {
        edges: Vec::new(),
        slices: Default::default(),
    };
    let mut lookup = ahash::HashMap::default();
    let mut crossings = ahash::HashSet::default();
    for &edge in indices {
        let [a, b] = mesh.edges.as_chunks::<2>().0[edge as usize];
        if lookup.contains_key(&pair(a, b)) {
            continue;
        }
        let ring = connectivity.ring(mesh, edge as usize)?;
        let base = result.edges.len();
        for [a, b] in ring.edges {
            lookup.insert(pair(a, b), result.edges.len());
            result.edges.push([a, b]);
        }
        for (i, mut slice) in ring.slices {
            slice.first += base;
            slice.opposite = slice.opposite.map(|idx| idx + base);
            if result.slices.insert(i, slice).is_some() {
                if result.slices[&i].opposite.is_none() {
                    return Err("Two cuts end on the same triangle. Choose separate rings.");
                }
                crossings.insert(i);
            }
        }
    }
    result.split_all(mesh, src, cut, &crossings, &lookup)
}
