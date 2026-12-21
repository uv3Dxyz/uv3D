use super::*;
use glam::DVec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeEdgeLoops {
    pub cuts: u32,
    pub twist: i32,
}

struct Row {
    ids: Vec<u32>,
    center: DVec3,
    winding: i32,
    incident: ahash::HashSet<usize>,
}

fn point(mesh: &Mesh, id: u32) -> DVec3 {
    position(mesh, id).as_dvec3()
}

fn rows(mesh: &Mesh, mask: Option<&Mask>) -> Result<(Vec<Row>, bool), &'static str> {
    let (paths::Paths { loops, open }, sides) = paths::boundaries(mesh, mask)?;
    let closed = !loops.is_empty();
    if closed && !open.is_empty() {
        return Err("Select only closed loops or only open chains.");
    }
    let paths = if closed { loops } else { open };
    if paths.len() < 2 {
        return Err("Select at least two separate edge loops or chains.");
    }
    let mut rows = Vec::with_capacity(paths.len());
    for ids in paths {
        let center = ids.iter().map(|&v| point(mesh, v)).sum::<DVec3>() / ids.len() as f64;
        let mut incident = ahash::HashSet::default();
        let mut winding = 0;
        for i in 0..ids.len() - usize::from(!closed) {
            let a = ids[i];
            let b = ids[(i + 1) % ids.len()];
            if let Some((face, from)) = sides[&pair(a, b)].incident {
                incident.insert(face);
                winding += if a == from { 1 } else { -1 };
            }
        }
        rows.push(Row {
            ids,
            center,
            winding,
            incident,
        });
    }
    if rows.len() > 2 {
        // Order a stack of loops along its longest extent, independent of
        // source vertex numbering. Interior rows receive faces on both sides.
        let low = rows
            .iter()
            .map(|r| r.center)
            .fold(DVec3::INFINITY, DVec3::min);
        let high = rows
            .iter()
            .map(|r| r.center)
            .fold(DVec3::NEG_INFINITY, DVec3::max);
        let axis = (high - low).max_position();
        rows.sort_by(|a, b| a.center[axis].total_cmp(&b.center[axis]));
        if rows[1..rows.len() - 1]
            .iter()
            .any(|r| !r.incident.is_empty())
        {
            return Err("Intermediate bridge loops must have no attached faces.");
        }
    }
    for pair in rows.windows(2) {
        if !pair[0].incident.is_disjoint(&pair[1].incident) {
            return Err("The selected edges already share a face.");
        }
    }
    Ok((rows, closed))
}

// Each column advances one vertex on the longer side. Repeated vertices
// on the shorter side collapse just the adjoining quads to triangles.
fn column(i: usize, len: usize, spans: usize, closed: bool) -> usize {
    ((i * (len - usize::from(!closed)) + spans / 2) / spans) % len
}

fn align(mesh: &Mesh, a: &Row, b: &mut Row, closed: bool) {
    let n = b.ids.len();
    let spans = a.ids.len().max(n) - usize::from(!closed);
    // Bound the work per candidate on dense rings. Evaluate both windings
    // and every possible starting vertex. Open chains keep their endpoints.
    let samples = spans.min(48);
    let anchors: Vec<_> = (0..samples + usize::from(!closed))
        .map(|k| {
            let i = k * spans / samples;
            let p = point(mesh, a.ids[column(i, a.ids.len(), spans, closed)]) - a.center;
            (p, column(i, n, spans, closed))
        })
        .collect();
    let mut best = (f64::INFINITY, false, 0);
    for reverse in [false, true] {
        for start in 0..if closed { n } else { 1 } {
            let mut cost = 0.;
            for &(p, i) in &anchors {
                let j = (start + i) % n;
                let v = b.ids[if reverse { n - 1 - j } else { j }];
                cost += p.distance_squared(point(mesh, v) - b.center);
                if cost >= best.0 {
                    break;
                }
            }
            if cost < best.0 {
                best = (cost, reverse, start);
            }
        }
    }
    if best.1 {
        b.ids.reverse();
        b.winding = -b.winding;
    }
    b.ids.rotate_left(best.2);
}

fn sample(mesh: &Mesh, ids: &[u32], index: usize, shift: f64) -> (DVec3, [(u32, f32); 2]) {
    let t = (index as f64 + shift).rem_euclid(ids.len() as f64);
    let i = t as usize % ids.len();
    let (a, b) = (ids[i], ids[(i + 1) % ids.len()]);
    let u = t.fract() as f32;
    (
        point(mesh, a).lerp(point(mesh, b), t.fract()),
        [(a, 1. - u), (b, u)],
    )
}

fn strip(
    mesh: &Mesh,
    out: &mut OutputMesh,
    a: &[u32],
    b: &[u32],
    closed: bool,
    reverse: bool,
    settings: BridgeEdgeLoops,
) -> Result<(), &'static str> {
    let width = a.len().max(b.len());
    let spans = width - usize::from(!closed);
    let steps = settings.cuts as usize + 1;
    let twist = if closed {
        settings.twist % b.len() as i32
    } else {
        0
    };
    let mut previous = Vec::with_capacity(width);
    let mut current = Vec::with_capacity(width);
    let textured = !out.uv.is_empty();
    let uv_start = out.uv.len();
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        for i in 0..width {
            let u = column(i, a.len(), spans, closed);
            let v = column(i, b.len(), spans, closed);
            let vertex = if step == 0 {
                a[u]
            } else if step == steps {
                b[(v as i32 + twist).rem_euclid(b.len() as i32) as usize]
            } else {
                // Distribute twist along the strip so a half turn doesn't
                // collapse every intermediate vertex onto the center line.
                let shift = t * f64::from(twist);
                let (p, left) = sample(mesh, a, u, shift * a.len() as f64 / b.len() as f64);
                let (q, right) = sample(mesh, b, v, shift);
                let id = out.vertex(p.lerp(q, t).as_vec3());
                out.transfer
                    .vertices
                    .extend(left.map(|(i, w)| (id, i, w * (1. - t as f32))));
                out.transfer
                    .vertices
                    .extend(right.map(|(i, w)| (id, i, w * t as f32)));
                id
            };
            if step > 0 && out.positions[vertex as usize] == out.positions[previous[i] as usize] {
                return Err(
                    "The bridge would create a zero-length edge. Check for coincident loops.",
                );
            }
            current.push(vertex);
        }
        // A closed strip shares mesh vertices at the seam but has two UVs.
        if textured {
            out.uv
                .extend((0..=spans).map(|i| [i as f32 / spans as f32, t as f32]));
        }
        if step > 0 {
            for i in 0..spans {
                let next = (i + 1) % width;
                let uv = |row: usize, col: usize| {
                    textured.then_some((uv_start + row * (spans + 1) + col) as u32)
                };
                let mut corners = smallvec::SmallVec::<[(u32, Option<u32>); 4]>::new();
                corners.push((previous[i], uv(step - 1, i)));
                if previous[i] != previous[next] {
                    corners.push((previous[next], uv(step - 1, i + 1)));
                }
                corners.push((current[next], uv(step, i + 1)));
                if current[i] != current[next] {
                    corners.push((current[i], uv(step, i)));
                }
                if reverse {
                    corners.reverse();
                }
                out.polygon(&corners);
            }
        }
        std::mem::swap(&mut previous, &mut current);
        current.clear();
    }
    Ok(())
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: BridgeEdgeLoops,
    mask: Option<&Mask>,
) -> Output {
    if settings.cuts > MAX_CUTS {
        return Err("Too many bridge cuts.");
    }
    let (mut rows, closed) = rows(mesh, mask)?;
    let mut vertices = mesh.vertices.len();
    let mut faces_count = mesh.faces.len();
    for pair in rows.windows(2) {
        let width = pair[0].ids.len().max(pair[1].ids.len());
        vertices += width * settings.cuts as usize;
        faces_count += (width - usize::from(!closed)) * (settings.cuts as usize + 1);
    }
    let mut out = OutputMesh::new(vertices, faces_count, src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    for (i, face) in faces(mesh).enumerate() {
        out.push(face, OutputMesh::tex_face(src, i));
    }
    for i in 1..rows.len() {
        let (before, after) = rows.split_at_mut(i);
        align(mesh, &before[i - 1], &mut after[0], closed);
    }
    // Run shared sides opposite existing faces. For bare rings choose
    // outward winding along the axis between their centers.
    let first = &rows[0];
    let last = rows.last().unwrap();
    let reverse = if first.winding != 0 {
        first.winding > 0
    } else if last.winding != 0 {
        last.winding < 0
    } else {
        closed
            && normal(mesh, &first.ids)
                .as_dvec3()
                .dot(rows[1].center - first.center)
                < 0.
    };
    for pair in rows.windows(2) {
        strip(
            mesh,
            &mut out,
            &pair[0].ids,
            &pair[1].ids,
            closed,
            reverse,
            settings,
        )?;
    }
    out.result((mesh.faces.len() as u32..faces_count as u32).collect())
}
