use super::*;
use glam::DVec3;
use remove::Selection;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill {
    pub flip: bool,
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: Fill,
    mask: Option<&Mask>,
) -> Output {
    let edges = mesh.edges.as_chunks::<2>().0;
    let mut selection = Selection::new(mesh, mask);
    if mask.is_none() && mesh.faces.len() > 0 {
        // A node added directly to a surface caps its open borders.
        let links = Connectivity::new(mesh);
        selection.vertices.fill(false);
        for (&edge, keep) in edges.iter().zip(&mut selection.edges) {
            *keep = links.adjacent(edge).len() == 1;
            if *keep {
                for v in edge {
                    selection.vertices[v as usize] = true;
                }
            }
        }
    }
    let vertices: Vec<_> = selection
        .vertices
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| v.then_some(i as u32))
        .collect();
    if vertices.len() < 2 {
        return Err("Select two vertices or an open boundary to fill.");
    }
    let mut out = OutputMesh::new(mesh.vertices.len(), mesh.faces.len(), src)?;
    if let &[a, b] = vertices.as_slice() {
        if selection.edges.contains(&true) {
            return Err("These vertices already share an edge.");
        }
        if position(mesh, a) == position(mesh, b) {
            return Err("The selected vertices are coincident.");
        }
        copy_input(mesh, src, &mut out, &mut []);
        out.loose.push([a, b]);
        return out.result_for(Element::Edge, vec![edges.len() as u32]);
    }

    let mut boundaries = boundaries(mesh, &vertices, &selection.edges)?;
    copy_input(mesh, src, &mut out, &mut boundaries);
    let mut selected = Vec::new();
    for mut border in boundaries {
        if border.duplicate {
            continue;
        }
        let n = paths::boundary_normal(mesh, &border.ids)?;
        // Quads are rendered with the diagonal from corner 0 to corner 2.
        // Put a concave corner on that diagonal to keep it inside the face.
        if border.ids.len() == 4
            && [1, 3].iter().any(|&i| {
                let [a, b, c] = [i - 1, i, (i + 1) % 4].map(|j| point(mesh, border.ids[j]));
                (b - a).cross(c - b).dot(n) <= 0.
            })
        {
            border.ids.rotate_left(1);
            border.uv.rotate_left(1);
        }
        // Shared edges should run the opposite way around the new face.
        let reverse = if border.winding == 0 {
            n[n.abs().max_position()] < 0.
        } else {
            border.winding > 0
        };
        if reverse != settings.flip {
            border.ids[1..].reverse();
            border.uv[1..].reverse();
        }
        selected.push(out.faces.len() as u32);
        out.push(border.ids, border.uv);
    }
    if selected.is_empty() {
        return Err("A face already exists on this boundary.");
    }
    // ObjTopology removes loose edges that now belong to a face.
    out.result(selected)
}

struct Boundary {
    ids: Vec<u32>,
    uv: Vec<Option<u32>>,
    winding: i32,
    duplicate: bool,
}

impl Boundary {
    fn new(ids: Vec<u32>) -> Self {
        Self {
            uv: vec![None; ids.len()],
            ids,
            winding: 0,
            duplicate: false,
        }
    }
}

fn copy_input(mesh: &Mesh, src: Option<&ObjMesh>, out: &mut OutputMesh, borders: &mut [Boundary]) {
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    // Only index the proposed borders. One pass over the existing faces
    // preserves their UVs and finds the neighboring corners for each cap.
    let mut sides = ahash::HashMap::default();
    for (index, border) in borders.iter().enumerate() {
        for (i, &v) in border.ids.iter().enumerate() {
            let next = border.ids[(i + 1) % border.ids.len()];
            sides.insert(pair(v, next), (index, i));
        }
    }
    for (i, face) in faces(mesh).enumerate() {
        let tex = OutputMesh::tex_face(src, i);
        if !sides.is_empty() {
            let mut matching = 0;
            for (j, &a) in face.iter().enumerate() {
                let k = (j + 1) % face.len();
                let Some(&(index, u)) = sides.get(&pair(a, face[k])) else {
                    continue;
                };
                let border = &mut borders[index];
                let v = (u + 1) % border.ids.len();
                let same = a == border.ids[u];
                border.winding += if same { 1 } else { -1 };
                let (from, to) = if same { (u, v) } else { (v, u) };
                border.uv[from] = tex[j].or(border.uv[from]);
                border.uv[to] = tex[k].or(border.uv[to]);
                matching += 1;
                // Different loops share no vertices. A whole matching
                // cycle is a duplicate regardless of its start or winding.
                if matching == face.len() {
                    border.duplicate = true;
                }
            }
        }
        out.push(face, tex);
    }
}

// Follow existing sides first. This preserves concavities and also works
// for masks created by box selection, which have no click order.
fn boundaries(
    mesh: &Mesh,
    vertices: &[u32],
    selected: &[bool],
) -> Result<Vec<Boundary>, &'static str> {
    let paths::Paths {
        loops,
        open: mut paths,
    } = paths::trace(mesh, vertices, selected)?;
    if paths.is_empty() {
        return Ok(loops.into_iter().map(Boundary::new).collect());
    }
    if !loops.is_empty() {
        return Err("Select closed loops separately from open edges or loose vertices.");
    }
    let ids = match paths.len() {
        1 => paths.pop().unwrap(),
        2 => {
            // Choose the shorter pair of bridges between two open chains.
            let mut b = paths.pop().unwrap();
            let mut a = paths.pop().unwrap();
            let gap = |u, v| point(mesh, u).distance(point(mesh, v));
            let (a0, a1) = (a[0], a[a.len() - 1]);
            let (b0, b1) = (b[0], b[b.len() - 1]);
            if gap(a1, b1) + gap(a0, b0) < gap(a1, b0) + gap(a0, b1) {
                b.reverse();
            }
            a.extend(b);
            a
        }
        _ => order_paths(mesh, vertices, paths)?,
    };
    Ok(vec![Boundary::new(ids)])
}

fn point(mesh: &Mesh, v: u32) -> DVec3 {
    position(mesh, v).as_dvec3()
}

// Disconnected vertices have no topological order. Project onto a plane
// spanned by the selection and sort around its center, keeping chains intact.
fn order_paths(
    mesh: &Mesh,
    vertices: &[u32],
    paths: Vec<Vec<u32>>,
) -> Result<Vec<u32>, &'static str> {
    let center = vertices.iter().map(|&v| point(mesh, v)).sum::<DVec3>() / vertices.len() as f64;
    let radial = |&v: &u32| point(mesh, v) - center;
    let longest = |a: &DVec3, b: &DVec3| a.length_squared().total_cmp(&b.length_squared());
    let x = vertices.iter().map(radial).max_by(longest).unwrap();
    let z = vertices
        .iter()
        .map(|v| x.cross(radial(v)))
        .max_by(longest)
        .unwrap();
    let Some(normal) = z.try_normalize() else {
        return Err("A face needs three non-collinear vertices.");
    };
    let y = normal.cross(x);
    let mut ordered: Vec<_> = paths
        .into_iter()
        .map(|mut path| {
            let p = path.iter().map(radial).sum::<DVec3>() / path.len() as f64;
            let tangent = normal.cross(p);
            if tangent.dot(radial(&path[0])) > tangent.dot(radial(path.last().unwrap())) {
                path.reverse();
            }
            (p.dot(y).atan2(p.dot(x)), p.length_squared(), path)
        })
        .collect();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    Ok(ordered.into_iter().flat_map(|(_, _, path)| path).collect())
}
