use super::*;
use remove::{Selection, compact};
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DissolveMode {
    #[default]
    Auto,
    Vertices,
    Edges,
    Faces,
    Limited,
    Loops,
}

impl DissolveMode {
    pub const OPTIONS: [Self; 6] = [
        Self::Auto,
        Self::Vertices,
        Self::Edges,
        Self::Faces,
        Self::Limited,
        Self::Loops,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Mask Domain",
            Self::Vertices => "Dissolve Vertices",
            Self::Edges => "Dissolve Edges",
            Self::Faces => "Dissolve Faces",
            Self::Limited => "Limited Dissolve",
            Self::Loops => "Edge Loops",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dissolve {
    pub mode: DissolveMode,
    pub angle: f32,
}

impl Default for Dissolve {
    fn default() -> Self {
        Self {
            mode: DissolveMode::Auto,
            angle: 5.,
        }
    }
}

type Corner = (u32, Option<u32>);
type Edges = ahash::HashSet<[u32; 2]>;

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: Dissolve,
    mask: Option<&Mask>,
) -> Output {
    let domain = mask.map_or(Element::Edge, |m| m.domain);
    let mode = if settings.mode == DissolveMode::Auto {
        match domain {
            Element::Vertex => DissolveMode::Vertices,
            Element::Edge => DissolveMode::Edges,
            Element::Face => DissolveMode::Faces,
        }
    } else {
        settings.mode
    };
    let Selection { vertices, edges } = Selection::new(mesh, mask);
    let polygons: Vec<_> = faces(mesh).collect();
    let sides = mesh.edges.as_chunks::<2>().0;
    let links = Connectivity::new(mesh);
    let selected_faces = (mode == DissolveMode::Faces
        || (mode == DissolveMode::Limited && domain == Element::Face))
        .then(|| region::face_mask(mesh, mask));
    let mut groups = Groups((0..polygons.len()).collect());
    let mut degree = vec![0; vertices.len()];
    let mut remaining = vec![0; vertices.len()];
    let mut directions = vec![Vec3::ZERO; vertices.len()];
    let mut wire = vec![false; vertices.len()];
    let mut joined = vec![false; polygons.len()];
    let mut removed_edges = Edges::default();
    for &edge @ [a, b] in sides {
        degree[a as usize] += 1;
        degree[b as usize] += 1;
        if links.adjacent(edge).is_empty() {
            wire[a as usize] = true;
            wire[b as usize] = true;
        }
    }
    let limit = settings.angle.to_radians().cos();
    for (i, &edge @ [a, b]) in sides.iter().enumerate() {
        let [left, right] = *links.adjacent(edge) else {
            continue;
        };
        let merge = if mode == DissolveMode::Vertices {
            [a, b]
                .iter()
                .any(|&v| vertices[v as usize] && degree[v as usize] > 2)
        } else if let Some(selected) = &selected_faces {
            selected[left] && selected[right]
        } else {
            edges[i]
        };
        if !merge {
            continue;
        }
        if mode == DissolveMode::Limited
            && normal(mesh, polygons[left]).dot(normal(mesh, polygons[right])) < limit - 1e-6
        {
            continue;
        }
        groups.join(left, right);
        joined[left] = true;
        joined[right] = true;
    }
    // Count surviving sides globally so a dissolved loop also removes
    // redundant two-edge vertices, without producing T junctions.
    for &edge @ [a, b] in sides {
        if let [l, r] = *links.adjacent(edge)
            && groups.root(l) == groups.root(r)
        {
            removed_edges.insert(pair(a, b));
        } else {
            remaining[a as usize] += 1;
            remaining[b as usize] += 1;
            let dir = (position(mesh, b) - position(mesh, a)).normalize_or_zero();
            directions[a as usize] += dir;
            directions[b as usize] -= dir;
        }
    }
    let mut removed = vec![false; vertices.len()];
    for (i, &n) in remaining.iter().enumerate() {
        removed[i] = if mode == DissolveMode::Vertices {
            vertices[i] || (n == 0 && degree[i] > 0)
        } else {
            // Endpoints of a dissolved diagonal are still boundary
            // corners. Only simplify a pair of straight-through sides.
            let straight = degree[i] >= 4 && directions[i].length_squared() < 1e-8;
            let loop_vertex = mode == DissolveMode::Loops && degree[i] == 4;
            n < degree[i] && !wire[i] && (n == 0 || (n == 2 && (straight || loop_vertex)))
        };
    }
    if removed_edges.is_empty() && !removed.contains(&true) && mode != DissolveMode::Limited {
        return Err("Select an interior edge, adjoining faces or vertices.");
    }
    let mut out = OutputMesh::new(vertices.len(), polygons.len(), src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    if mode == DissolveMode::Vertices && !out.loose.is_empty() {
        bridge_wires(&mut out, &removed);
    }
    let mut selected = vec![];
    let mut regions = ahash::HashMap::<usize, Vec<usize>>::default();
    for (i, &f) in polygons.iter().enumerate() {
        out.source_face(i);
        if joined[i] {
            regions.entry(groups.root(i)).or_default().push(i);
        } else if f.iter().any(|&v| removed[v as usize]) {
            let tex = OutputMesh::tex_face(src, i);
            let points: SmallVec<[Corner; 4]> = (0..f.len())
                .filter(|&j| !removed[f[j] as usize])
                .map(|j| (f[j], tex[j]))
                .collect();
            fill(&mut out, &points, &mut selected);
        } else {
            out.push(f, OutputMesh::tex_face(src, i));
        }
    }
    // Process roots in input order. Face IDs must remain stable when
    // rebuilding a saved graph even though the lookup uses a hash table.
    for root in 0..polygons.len() {
        let Some(region) = regions.get(&root) else {
            continue;
        };
        let mut next = ahash::HashMap::default();
        let mut start = None;
        for &i in region {
            let f = polygons[i];
            let tex = OutputMesh::tex_face(src, i);
            let n = f.len();
            for j in 0..n {
                let (a, b) = (f[j], f[(j + 1) % n]);
                if !removed_edges.contains(&pair(a, b)) {
                    start.get_or_insert(a);
                    if next.insert(a, (b, tex[j])).is_some() {
                        return Err(
                            "Dissolve needs a simple boundary with consistent face winding.",
                        );
                    }
                }
            }
        }
        let start = start.ok_or("A closed region has no border. Select a smaller area.")?;
        let mut points = Vec::with_capacity(next.len());
        let mut v = start;
        loop {
            let (to, uv) = next
                .remove(&v)
                .ok_or("Dissolve needs a continuous boundary.")?;
            if !removed[v as usize] {
                points.push((v, uv));
            }
            v = to;
            if v == start {
                break;
            }
        }
        if !next.is_empty() {
            return Err("Dissolve the region in smaller sections around the hole.");
        }
        if points.len() >= 3 {
            out.source_face(region[0]);
            let face = out.faces.len() as u32;
            out.transfer
                .extra_faces
                .extend(region[1..].iter().map(|&i| (face, i as u32)));
        }
        fill(&mut out, &points, &mut selected);
    }
    compact(out, &removed, Element::Face, selected)
}

fn bridge_wires(out: &mut OutputMesh, removed: &[bool]) {
    let mut groups = Groups((0..removed.len()).collect());
    for &[a, b] in &out.loose {
        if removed[a as usize] && removed[b as usize] {
            groups.join(a as usize, b as usize);
        }
    }
    let mut ends = std::collections::BTreeMap::<usize, Vec<u32>>::new();
    out.loose.retain(|&[a, b]| {
        match (removed[a as usize], removed[b as usize]) {
            (false, false) => return true,
            (true, false) => ends.entry(groups.root(a as usize)).or_default().push(b),
            (false, true) => ends.entry(groups.root(b as usize)).or_default().push(a),
            _ => {}
        }
        false
    });
    for list in ends.values() {
        if let &[a, b] = list.as_slice()
            && a != b
        {
            out.loose.push([a, b]);
        }
    }
}

// One ordered boundary is one editable face, regardless of how many
// triangles the viewport needs to draw its interior.
fn fill(out: &mut OutputMesh, points: &[Corner], selected: &mut Vec<u32>) {
    if points.len() >= 3 {
        selected.push(out.faces.len() as u32);
        out.polygon(points);
    } else if let &[a, b] = points {
        out.loose.push([a.0, b.0]);
    }
}
