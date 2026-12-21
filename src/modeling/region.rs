use super::*;

// A region shares a cap vertex across selected edges. Faces that only touch
// at a point need separate caps to avoid pinching the extrusion together.
#[derive(Default)]
struct Point {
    normal: Vec3,
    inward: Vec3,
    sides: u32,
    limit: f32,
    top: Option<u32>,
}

pub(super) fn face_mask(mesh: &Mesh, mask: Option<&Mask>) -> Vec<bool> {
    let Some(mask) = mask else {
        return vec![true; faces(mesh).len()];
    };
    if mask.domain == Element::Face {
        let mut selected = vec![false; faces(mesh).len()];
        for &face in mask.elements.iter() {
            selected[face as usize] = true;
        }
        return selected;
    }
    if mask.domain == Element::Vertex {
        let mut marked = vec![false; mesh.vertices.len()];
        for &i in mask.elements.iter() {
            marked[i as usize] = true
        }
        return faces(mesh)
            .map(|f| f.iter().all(|&v| marked[v as usize]))
            .collect();
    }
    let edges = mesh.edges.as_chunks::<2>().0;
    let selected: ahash::HashSet<_> = mask
        .elements
        .iter()
        .map(|&i| {
            let [a, b] = edges[i as usize];
            pair(a, b)
        })
        .collect();
    faces(mesh)
        .map(|f| {
            let n = f.len();
            (0..n).all(|j| selected.contains(&pair(f[j], f[(j + 1) % n])))
        })
        .collect()
}

// Join corners only across selected shared edges. A true wall entry marks
// the boundary edge from this corner to the next corner of the face.
pub(super) fn boundaries(
    mesh: &Mesh,
    selected: &[bool],
    mode: FaceMode,
) -> Result<(Groups, Vec<bool>, usize), &'static str> {
    let total = mesh.faces.corners.len();
    let mut groups = Groups((0..total).collect());
    let mut wall = vec![false; total];
    let mut shared = ahash::HashMap::<[u32; 2], (usize, usize, u32)>::default();
    let mut sides = 0;
    for (i, f) in faces(mesh).enumerate().filter(|(i, _)| selected[*i]) {
        let n = f.len();
        for j in 0..n {
            let k = (j + 1) % n;
            let (a, b) = (mesh.faces.start(i) + j, mesh.faces.start(i) + k);
            sides += 1;
            wall[a] = true;
            if mode == FaceMode::Individual {
                continue;
            }
            let key = pair(f[j], f[k]);
            if let Some(&(c, d, first)) = shared.get(&key) {
                if !wall[c] {
                    return Err("The region crosses a non-manifold edge.");
                }
                if first == f[j] {
                    return Err("Adjacent faces have inconsistent winding.");
                }
                wall[c] = false;
                wall[a] = false;
                groups.join(a, d);
                groups.join(b, c);
            } else {
                shared.insert(key, (a, b, f[j]));
            }
        }
    }
    let mut walls = wall.iter().filter(|&&b| b).count();
    // A fully selected closed shell has no perimeter. Auto gives each
    // polygon its own rim so even an unmasked cube has an editable result.
    if walls == 0 && mode == FaceMode::Auto {
        for (i, f) in faces(mesh).enumerate().filter(|(i, _)| selected[*i]) {
            for j in 0..f.len() {
                wall[mesh.faces.start(i) + j] = true;
                groups.0[mesh.faces.start(i) + j] = mesh.faces.start(i) + j;
            }
        }
        walls = sides;
    }
    Ok((groups, wall, walls))
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    kind: &Kind,
    mask: Option<&Mask>,
) -> Output {
    let (mode, direction, distance, thickness) = match *kind {
        Kind::Extrude(e) => (e.mode, e.direction, e.distance, 0.),
        Kind::Inset(i) => (i.mode, Direction::Normal, i.depth, i.thickness),
        _ => unreachable!(),
    };
    let selected = face_mask(mesh, mask);
    if !selected.iter().any(|&v| v) {
        if let (Kind::Extrude(e), Some(mask)) = (kind, mask) {
            let mut out = OutputMesh::new(mesh.vertices.len(), faces(mesh).len(), src)?;
            out.positions
                .extend(mesh.vertices.iter().map(|v| v.position));
            for (i, f) in faces(mesh).enumerate() {
                out.push(f, OutputMesh::tex_face(src, i));
            }
            return extrude_edges(mesh, *e, mask, out, &selected, &[]);
        }
        return Err("Select faces or complete face boundaries to inset.");
    }
    let count = selected.len();
    let total = mesh.faces.corners.len();
    let (mut groups, wall, walls) = boundaries(mesh, &selected, mode)?;
    if walls == 0 && thickness > 0. {
        return Err("A closed region has no border. Choose Individual or select fewer faces.");
    }
    let mut points = vec![0usize; total];
    let mut offsets = Vec::<Point>::new();
    for (i, f) in faces(mesh).enumerate().filter(|(i, _)| selected[*i]) {
        let n = f.len();
        let normal = normal(mesh, f);
        if normal == Vec3::ZERO {
            return Err("A selected face has zero area.");
        }
        for j in 0..n {
            let root = groups.root(mesh.faces.start(i) + j);
            if root == mesh.faces.start(i) + j {
                points[root] = offsets.len();
                offsets.push(Point {
                    limit: f32::MAX,
                    ..Default::default()
                });
            }
            points[mesh.faces.start(i) + j] = points[root];
            offsets[points[root]].normal += normal;
        }
        for j in 0..n {
            if !wall[mesh.faces.start(i) + j] {
                continue;
            }
            let k = (j + 1) % n;
            let edge = position(mesh, f[k]) - position(mesh, f[j]);
            let inward = normal.cross(edge).normalize_or_zero();
            if inward == Vec3::ZERO {
                return Err("A selected edge has zero length.");
            }
            for corner in [j, k] {
                let v = &mut offsets[points[mesh.faces.start(i) + corner]];
                v.sides += 1;
                v.inward += inward;
                v.limit = v.limit.min(edge.length() * 0.49);
            }
        }
    }
    let mut out = OutputMesh::new(
        mesh.vertices.len() + offsets.iter().filter(|v| v.sides > 0).count(),
        count + walls,
        src,
    )?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    let mut shown = Vec::new();
    for (i, f) in faces(mesh).enumerate() {
        out.source_face(i);
        let uv = OutputMesh::tex_face(src, i);
        if !selected[i] {
            out.push(f, uv);
            continue;
        }
        let n = f.len();
        let mut cap = Polygon::from_slice(f);
        for j in 0..n {
            let offset = &mut offsets[points[mesh.faces.start(i) + j]];
            cap[j] = *offset.top.get_or_insert_with(|| {
                let mut p = position(mesh, f[j])
                    + direction.axis(offset.normal.normalize_or_zero()) * distance;
                if offset.sides == 0 {
                    out.positions[f[j] as usize] = p.to_array();
                    return f[j];
                }
                // Intersection of the two inward offset lines at a corner.
                if thickness > 0. {
                    let inward = offset.inward;
                    let shift = inward
                        * (thickness * offset.sides as f32 / inward.length_squared().max(1e-10));
                    p += shift.clamp_length_max(offset.limit);
                }
                out.copy_vertex(p, f[j])
            });
        }
        shown.push(out.faces.len() as u32);
        out.push(&cap, uv);
        for j in 0..n {
            if wall[mesh.faces.start(i) + j] {
                let k = (j + 1) % n;
                out.wall([f[j], f[k], cap[k], cap[j]]);
            }
        }
    }
    if let (Kind::Extrude(e), Some(mask)) = (kind, mask)
        && mask.domain != Element::Face
    {
        return extrude_edges(mesh, *e, mask, out, &selected, &shown);
    }
    out.result(shown)
}

fn rim_selection(out: OutputMesh, domain: Element, vertices: ahash::HashSet<u32>) -> Output {
    let mut result = out.result(Vec::new())?;
    let selected: Vec<_> = if domain == Element::Vertex {
        let mut ids: Vec<_> = vertices.into_iter().collect();
        ids.sort_unstable();
        ids
    } else {
        result
            .mesh
            .topology
            .edges
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.iter().all(|index| vertices.contains(index)))
            .map(|(i, _)| i as u32)
            .collect()
    };
    result.selection = (domain, selected.into());
    Ok(result)
}

// A vertex or edge selection may contain complete faces as well as
// isolated vertices and edges. Share the cap endpoints with any extra strips.
fn extrude_edges(
    mesh: &Mesh,
    e: Extrude,
    mask: &Mask,
    mut out: OutputMesh,
    selected: &[bool],
    caps: &[u32],
) -> Output {
    let edges = mesh.edges.as_chunks::<2>().0;
    let mut chosen = vec![false; edges.len()];
    match mask.domain {
        Element::Edge => {
            for &id in mask.elements.iter() {
                chosen[id as usize] = true;
            }
        }
        Element::Vertex => {
            let mut selected = vec![false; mesh.vertices.len()];
            for &id in mask.elements.iter() {
                selected[id as usize] = true;
            }
            for (i, &[a, b]) in edges.iter().enumerate() {
                chosen[i] = selected[a as usize] && selected[b as usize];
            }
        }
        _ => {}
    }
    let mut directed = ahash::HashMap::default();
    let mut tops = vec![None; mesh.vertices.len()];
    let mut cap_iter = caps.iter();
    for (i, f) in faces(mesh).enumerate() {
        let n = f.len();
        let cap = selected[i].then(|| &out.faces[*cap_iter.next().unwrap() as usize]);
        for j in 0..n {
            let (a, b) = (f[j], f[(j + 1) % n]);
            if let Some(cap) = cap {
                directed.insert(pair(a, b), None);
                tops[a as usize] = Some(cap[j]);
            } else {
                directed.entry(pair(a, b)).or_insert(Some([b, a]));
            }
        }
    }
    let top = |out: &mut OutputMesh, p: u32| {
        let vertex = &mesh.vertices[p as usize];
        out.copy_vertex(
            position(mesh, p) + e.direction.axis(vertex.normal.into()) * e.distance,
            p,
        )
    };
    out.source_face(usize::MAX);
    for (_, &[u, v]) in edges.iter().enumerate().filter(|(i, _)| chosen[*i]) {
        let Some([a, b]) = directed.get(&pair(u, v)).copied().unwrap_or(Some([u, v])) else {
            continue;
        };
        let [c, d] = [b, a].map(|p| *tops[p as usize].get_or_insert_with(|| top(&mut out, p)));
        out.wall([a, b, c, d]);
    }
    if mask.domain == Element::Vertex {
        for &id in mask.elements.iter() {
            if tops[id as usize].is_none() {
                let new = top(&mut out, id);
                tops[id as usize] = Some(new);
                out.loose.push([id, new]);
            }
        }
    }
    let mut vertices: ahash::HashSet<_> = tops.into_iter().flatten().collect();
    for &cap in caps {
        vertices.extend(out.faces[cap as usize].iter().copied());
    }
    rim_selection(out, mask.domain, vertices)
}
