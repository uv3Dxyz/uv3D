use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Solidify {
    pub thickness: f32,
    pub offset: f32,
}

impl Default for Solidify {
    fn default() -> Self {
        Self {
            thickness: 0.01,
            offset: -1.,
        }
    }
}

// The inner vertices occupy a contiguous block at the end of the mesh.
// Keep both sides relative to the input for drift-free parameter edits.
#[derive(Debug)]
pub(super) struct Point {
    source: u32,
    outer: u32,
    origin: Vec3,
    direction: Vec3,
}

pub(super) fn update(
    positions: &mut [[f32; 3]],
    points: &[Point],
    settings: Solidify,
) -> Result<(), &'static str> {
    let half = 0.5 * settings.thickness;
    let mid = half * settings.offset;
    // Negative thickness changes the side of the input without reversing
    // the winding or changing the identities of the two surfaces.
    let outer = mid + half.abs();
    let inner = mid - half.abs();
    let first = positions.len() - points.len();
    for (i, p) in points.iter().enumerate() {
        let a = p.origin + p.direction * outer;
        let b = p.origin + p.direction * inner;
        if !a.length().is_finite() || !b.length().is_finite() {
            return Err("Thickness is too large for this mesh.");
        }
        positions[p.outer as usize] = a.to_array();
        positions[first + i] = b.to_array();
    }
    Ok(())
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: Solidify,
    mask: Option<&Mask>,
) -> Output {
    let selected = region::face_mask(mesh, mask);
    let count = selected.iter().filter(|&&s| s).count();
    let (mut groups, wall, walls) = region::boundaries(mesh, &selected, FaceMode::Region)?;
    let face_count = selected.len() + count + walls;
    check_size(mesh.vertices.len(), face_count)?;

    // Unselected faces and loose edges keep their positions and indices.
    // Split the shell at those vertices and between fans touching at one point.
    let mut used = vec![false; mesh.vertices.len()];
    for (i, f) in faces(mesh).enumerate() {
        if !selected[i] {
            for &v in f {
                used[v as usize] = true;
            }
        }
    }
    if let Some(src) = src {
        for &v in src.topology.loose.iter().flatten() {
            used[v as usize] = true;
        }
    }
    let mut next = mesh.vertices.len() as u32;
    let mut points = Vec::<Point>::new();
    let mut weights = Vec::<f32>::new();
    let mut corners = vec![0usize; mesh.faces.corners.len()];
    for (i, f) in faces(mesh).enumerate().filter(|(i, _)| selected[*i]) {
        let n = normal(mesh, f);
        if n == Vec3::ZERO {
            return Err("Solidify needs faces with nonzero area.");
        }
        for (j, &v) in f.iter().enumerate() {
            let corner = mesh.faces.start(i) + j;
            let root = groups.root(corner);
            let origin = position(mesh, v);
            if root == corner {
                let outer = if std::mem::replace(&mut used[v as usize], true) {
                    next += 1;
                    next - 1
                } else {
                    v
                };
                corners[root] = points.len();
                points.push(Point {
                    source: v,
                    outer,
                    origin,
                    direction: Vec3::ZERO,
                });
                weights.push(0.);
            }
            let index = corners[root];
            corners[corner] = index;
            // Weight by corner angle so triangulating a flat side doesn't
            // pull a shared corner away from the adjacent side.
            let prev = position(mesh, f[(j + f.len() - 1) % f.len()]) - origin;
            let next_edge = position(mesh, f[(j + 1) % f.len()]) - origin;
            let angle = prev.cross(next_edge).length().atan2(prev.dot(next_edge));
            if angle == 0. {
                return Err("Solidify needs nondegenerate face corners.");
            }
            points[index].direction += n * angle;
            weights[index] += angle;
        }
    }
    for (p, weight) in points.iter_mut().zip(weights) {
        // Compensate for the normal's projection onto the incident faces.
        // On a right-angle fold both faces move by the requested thickness.
        let squared = p.direction.length_squared();
        if squared <= 1e-10 * weight * weight {
            return Err("Opposing face normals prevent a consistent solid shell.");
        }
        p.direction *= weight / squared;
    }
    let mut out = OutputMesh::new(next as usize + points.len(), face_count, src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    out.positions.resize(next as usize + points.len(), [0.; 3]);
    update(&mut out.positions, &points, settings)?;
    for (i, p) in points.iter().enumerate() {
        if p.outer != p.source {
            out.transfer.vertices.push((p.outer, p.source, 1.));
        }
        out.transfer.vertices.push((next + i as u32, p.source, 1.));
    }
    let mut shown = Vec::with_capacity(2 * count + walls);
    // Keep the original face ordering on the front, then append backs and rims.
    for (i, f) in faces(mesh).enumerate() {
        let uv = OutputMesh::tex_face(src, i);
        if selected[i] {
            let front: Polygon<u32> = corners[mesh.faces.range(i)]
                .iter()
                .map(|&c| points[c].outer)
                .collect();
            shown.push(i as u32);
            out.push(front, uv);
        } else {
            out.push(f, uv);
        }
    }
    for (i, f) in faces(mesh).enumerate().filter(|(i, _)| selected[*i]) {
        let ring = &corners[mesh.faces.range(i)];
        out.source_face(i);
        let mut back: Polygon<u32> = ring.iter().map(|&c| next + c as u32).collect();
        let mut uv = OutputMesh::tex_face(src, i);
        back[1..].reverse();
        uv[1..].reverse();
        out.push(back, uv);
        for j in 0..f.len() {
            if wall[mesh.faces.start(i) + j] {
                let a = ring[j];
                let b = ring[(j + 1) % f.len()];
                out.wall([
                    points[a].outer,
                    next + a as u32,
                    next + b as u32,
                    points[b].outer,
                ]);
            }
        }
    }
    shown.extend(selected.len() as u32..face_count as u32);
    let mut generated = out.result(shown)?;
    generated.details = ModelDetails::Shell(points);
    Ok(generated)
}
