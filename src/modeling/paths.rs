//! Trace disjoint selected chains in stable vertex order for mesh operations.
use super::*;
use glam::{DVec2, DVec3};

// Procedural cubes and tubes are closed. Only imported or modified meshes
// can contribute boundary or loose edges to an unmasked operation.
pub(super) fn has_open_edges(shape: &Primitive) -> bool {
    matches!(shape, Primitive::Obj(Some(m)) if m.has_open_edges())
}

#[derive(Default)]
pub(super) struct Side {
    // The adjacent face and its starting vertex along this edge.
    pub incident: Option<(usize, u32)>,
    shared: bool,
}

pub(super) type Sides = ahash::HashMap<[u32; 2], Side>;

// Use only free sides by default. An explicit mask containing an occupied
// edge is an error so a modifier can't silently change its input selection.
pub(super) fn boundaries(mesh: &Mesh, mask: Option<&Mask>) -> Result<(Paths, Sides), &'static str> {
    let edges = mesh.edges.as_chunks::<2>().0;
    let mut selected = remove::Selection::new(mesh, mask).edges;
    let mut sides = ahash::HashMap::default();
    for (&[a, b], &keep) in edges.iter().zip(&selected) {
        if keep {
            sides.insert(pair(a, b), Side::default());
        }
    }
    for (i, face) in faces(mesh).enumerate() {
        for (j, &a) in face.iter().enumerate() {
            let b = face[(j + 1) % face.len()];
            if let Some(side) = sides.get_mut(&pair(a, b)) {
                side.shared = side.incident.replace((i, a)).is_some();
            }
        }
    }
    let mut marked = vec![false; mesh.vertices.len()];
    for (&[a, b], keep) in edges.iter().zip(&mut selected) {
        if !*keep {
            continue;
        }
        if sides[&pair(a, b)].shared {
            if mask.is_some() {
                return Err("Select boundary or loose edges. An edge already has two faces.");
            }
            *keep = false;
        } else {
            marked[a as usize] = true;
            marked[b as usize] = true;
        }
    }
    let vertices: Vec<_> = marked
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| v.then_some(i as u32))
        .collect();
    Ok((trace(mesh, &vertices, &selected)?, sides))
}

pub(super) struct Paths {
    pub loops: Vec<Vec<u32>>,
    pub open: Vec<Vec<u32>>,
}

pub(super) fn trace(
    mesh: &Mesh,
    vertices: &[u32],
    selected: &[bool],
) -> Result<Paths, &'static str> {
    let mut neighbors = ahash::HashMap::<u32, smallvec::SmallVec<[u32; 2]>>::default();
    for &v in vertices {
        neighbors.insert(v, Default::default());
    }
    for (&[a, b], &keep) in mesh.edges.as_chunks::<2>().0.iter().zip(selected) {
        if keep {
            for (v, w) in [(a, b), (b, a)] {
                let links = neighbors.get_mut(&v).unwrap();
                if links.len() == 2 {
                    return Err("The selection branches. Select only the boundary edges.");
                }
                links.push(w);
            }
        }
    }
    let mut loops = Vec::new();
    let mut paths = Vec::new();
    // Visit endpoints first so each open chain is walked exactly once.
    for closed in [false, true] {
        for &start in vertices {
            if !neighbors
                .get(&start)
                .is_some_and(|n| (n.len() == 2) == closed)
            {
                continue;
            }
            let mut path = vec![start];
            let mut current = start;
            while let Some(links) = neighbors.remove(&current) {
                let Some(&next) = links.iter().find(|v| neighbors.contains_key(v)) else {
                    break;
                };
                path.push(next);
                current = next;
            }
            if closed {
                loops.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    Ok(Paths { loops, open: paths })
}

// Test the boundary in the same average plane used for tessellation.
// The dominant normal gives loose polygons a deterministic front side.
pub(super) fn boundary_normal(mesh: &Mesh, ids: &[u32]) -> Result<DVec3, &'static str> {
    let origin = position(mesh, ids[0]).as_dvec3();
    let p = |v| position(mesh, v).as_dvec3() - origin;
    let area = ids[1..]
        .windows(2)
        .map(|w| p(w[0]).cross(p(w[1])))
        .sum::<DVec3>();
    let Some(n) = area.try_normalize() else {
        return Err("A face needs a nonzero area. Check for crossing edges or collinear vertices.");
    };
    let x = n.any_orthonormal_vector();
    let y = n.cross(x);
    let project = |v| DVec2::new(p(v).dot(x), p(v).dot(y));
    let mut segments = Vec::with_capacity(ids.len());
    for (i, &v) in ids.iter().enumerate() {
        let j = (i + 1) % ids.len();
        let (a, b) = (project(v), project(ids[j]));
        if a == b {
            return Err("The boundary contains a zero-length edge.");
        }
        segments.push((a.x.min(b.x), a.x.max(b.x), i, j, a, b));
    }
    segments.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for (k, &(_, right, i, j, a, b)) in segments.iter().enumerate() {
        for &(left, _, u, v, c, d) in &segments[k + 1..] {
            if left > right {
                break;
            }
            if i == v || j == u || a.y.max(b.y) < c.y.min(d.y) || c.y.max(d.y) < a.y.min(b.y) {
                continue;
            }
            let same_side = |a: DVec2, b: DVec2, c: DVec2, d: DVec2| {
                (b - a).perp_dot(c - a) * (b - a).perp_dot(d - a) > 0.
            };
            if !same_side(a, b, c, d) && !same_side(c, d, a, b) {
                return Err("Fill needs a boundary without crossing edges.");
            }
        }
    }
    Ok(n)
}
