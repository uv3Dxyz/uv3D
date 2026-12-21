use super::*;
use glam::DVec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridFill {
    // Zero lets each boundary choose its own pair of opposite sides.
    pub span: u32,
    pub offset: i32,
}

struct Grid {
    ring: Vec<u32>,
    width: usize,
    height: usize,
    normal: DVec3,
    reverse: bool,
}

fn point(mesh: &Mesh, id: u32) -> DVec3 {
    position(mesh, id).as_dvec3()
}

// Two selected sides can describe a grid if the rest of the same boundary
// connects their ends with equal-length rails. Keep the saved mask sparse.
fn opposite_sides(
    mesh: &Mesh,
    a: &[u32],
    b: &[u32],
) -> Result<(Vec<u32>, paths::Sides), &'static str> {
    let message = "Select two equal, opposite sides of the same boundary or its whole loop.";
    if a.len() != b.len() {
        return Err(message);
    }
    let (all, sides) = paths::boundaries(mesh, None)?;
    let mut ring = all
        .loops
        .into_iter()
        .find(|r| r.contains(&a[0]))
        .ok_or(message)?;
    let half = ring.len() / 2;
    if ring.len() % 2 != 0 || a.len() > half {
        return Err(message);
    }
    let start = ring.iter().position(|&i| i == a[0]).unwrap();
    ring.rotate_left(start);
    if ring[1] != a[1] {
        ring[1..].reverse();
    }
    let opposite = &ring[half..half + b.len()];
    if opposite != b && !opposite.iter().rev().eq(b) {
        return Err(message);
    }
    Ok((ring, sides))
}

// Prefer pairs of opposite sharp corners on rectangular holes. Nearly
// uniform loops get a balanced grid with a stable starting vertex.
fn fit(mesh: &Mesh, ring: &[u32]) -> (usize, usize) {
    let n = ring.len();
    let half = n / 2;
    let bend = |i: usize| {
        let p = point(mesh, ring[i]);
        let incoming = (p - point(mesh, ring[(i + n - 1) % n])).normalize_or_zero();
        let outgoing = (point(mesh, ring[(i + 1) % n]) - p).normalize_or_zero();
        1. - incoming.dot(outgoing)
    };
    let score = |i: usize| bend(i % half) + bend(i % half + half);
    let mut start = 0;
    let mut best = score(0);
    for i in 1..half {
        let s = score(i);
        if s > best + 1e-5 {
            start = i;
            best = s;
        }
    }
    let mut span = half / 2;
    best = score(start + span);
    for i in 1..half {
        let s = score(start + i);
        if s > best + 1e-5 {
            span = i;
            best = s;
        }
    }
    (start, span)
}

impl Grid {
    fn new(
        mesh: &Mesh,
        mut ring: Vec<u32>,
        sides: &paths::Sides,
        span_hint: Option<usize>,
        settings: GridFill,
    ) -> Result<Self, &'static str> {
        let n = ring.len();
        if n < 4 || !n.is_multiple_of(2) {
            return Err("Grid Fill needs a closed loop with an even number of edges.");
        }
        let mut winding = 0;
        let mut duplicate = true;
        let mut adjacent = None;
        for (i, &v) in ring.iter().enumerate() {
            if let Some((face, from)) = sides[&pair(v, ring[(i + 1) % n])].incident {
                winding += if v == from { 1 } else { -1 };
                duplicate &= *adjacent.get_or_insert(face) == face;
            } else {
                duplicate = false;
            }
        }
        if duplicate {
            return Err("A face already covers this loop. Use Only Faces to open it first.");
        }
        let (start, auto) = span_hint.map_or_else(|| fit(mesh, &ring), |w| (0, w));
        let width = if settings.span == 0 {
            auto
        } else {
            settings.span as usize
        };
        if width >= n / 2 {
            return Err("Span must be less than half the edge count. Use 0 for automatic sizing.");
        }
        let height = n / 2 - width;
        check_size((width - 1) * (height - 1), width * height)?;
        let normal = paths::boundary_normal(mesh, &ring)?;
        let reverse = winding > 0 || (winding == 0 && normal[normal.abs().max_position()] < 0.);
        ring.rotate_left((start + settings.offset.rem_euclid(n as i32) as usize) % n);
        Ok(Self {
            ring,
            width,
            height,
            normal,
            reverse,
        })
    }

    fn emit(&self, mesh: &Mesh, out: &mut OutputMesh) -> Result<(), &'static str> {
        let (w, h) = (self.width, self.height);
        let r = &self.ring;
        let p = |i| point(mesh, r[i]);
        let mut previous = Vec::with_capacity(w + 1);
        let mut current = Vec::with_capacity(w + 1);
        let textured = !out.uv.is_empty();
        for y in 0..=h {
            let v = y as f64 / h as f64;
            let left = (r.len() - y) % r.len();
            let right = w + y;
            let left_corner = p(0).lerp(p(2 * w + h), v);
            let right_corner = p(w).lerp(p(w + h), v);
            for x in 0..=w {
                let u = x as f64 / w as f64;
                let id = if y == 0 {
                    r[x]
                } else if y == h {
                    r[2 * w + h - x]
                } else if x == 0 {
                    r[left]
                } else if x == w {
                    r[right]
                } else {
                    // Coons patch: blend the two opposing pairs of
                    // boundary curves and subtract the shared bilinear part.
                    let vertical = p(x).lerp(p(2 * w + h - x), v);
                    let horizontal = p(left).lerp(p(right), u);
                    let corners = left_corner.lerp(right_corner, u);
                    let (u, v) = (u as f32, v as f32);
                    out.weighted_vertex(
                        (vertical + horizontal - corners).as_vec3(),
                        &[
                            (r[x], 1. - v),
                            (r[2 * w + h - x], v),
                            (r[left], 1. - u),
                            (r[right], u),
                            (r[0], -(1. - u) * (1. - v)),
                            (r[w], -u * (1. - v)),
                            (r[2 * w + h], -(1. - u) * v),
                            (r[w + h], -u * v),
                        ],
                    )
                };
                let uv = textured.then(|| {
                    let index = out.uv.len() as u32;
                    out.uv.push([u as f32, v as f32]);
                    index
                });
                current.push((id, uv));
                if y == 0 || x == 0 {
                    continue;
                }
                let mut cell = [previous[x - 1], previous[x], current[x], current[x - 1]];
                // The renderer splits quads along 0–2. Choose the interior
                // diagonal even when the boundary turns within one cell.
                let [a, b, c, d] =
                    cell.map(|(i, _)| DVec3::from(out.positions[i as usize].map(f64::from)));
                let area = |a: DVec3, b: DVec3, c: DVec3| (b - a).cross(c - a).dot(self.normal);
                if area(a, b, c) <= 0. || area(a, c, d) <= 0. {
                    if area(b, c, d) <= 0. || area(b, d, a) <= 0. {
                        return Err("The grid folds over itself. Try a different Span or Offset.");
                    }
                    cell.rotate_left(1);
                }
                if self.reverse {
                    cell[1..].reverse();
                }
                out.polygon(&cell);
            }
            std::mem::swap(&mut previous, &mut current);
            current.clear();
        }
        Ok(())
    }
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: GridFill,
    mask: Option<&Mask>,
) -> Output {
    let (paths::Paths { mut loops, open }, mut sides) = paths::boundaries(mesh, mask)?;
    let mut span_hint = None;
    if !open.is_empty() {
        if mask.is_none() || !loops.is_empty() || open.len() != 2 {
            return Err("Select a closed boundary or two opposite sides of one loop.");
        }
        let (ring, all) = opposite_sides(mesh, &open[0], &open[1])?;
        sides = all;
        loops.push(ring);
        span_hint = Some(open[0].len() - 1);
    }
    if loops.is_empty() {
        return Err("Select a closed edge loop to fill.");
    }
    let mut vertices = mesh.vertices.len();
    let mut face_count = mesh.faces.len();
    let mut grids = Vec::with_capacity(loops.len());
    for ring in loops {
        let grid = Grid::new(mesh, ring, &sides, span_hint, settings)?;
        vertices += (grid.width - 1) * (grid.height - 1);
        face_count += grid.width * grid.height;
        check_size(vertices, face_count)?;
        grids.push(grid);
    }
    let mut out = OutputMesh::new(vertices, face_count, src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    for (i, face) in faces(mesh).enumerate() {
        out.push(face, OutputMesh::tex_face(src, i));
    }
    for grid in &grids {
        grid.emit(mesh, &mut out)?;
    }
    let mut result = out.result((mesh.faces.len() as u32..face_count as u32).collect())?;
    if let [grid] = grids.as_slice() {
        result.details = ModelDetails::GridSize(grid.width, grid.height);
    }
    Ok(result)
}
