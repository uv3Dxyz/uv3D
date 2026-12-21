use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delete {
    #[default]
    Auto,
    Vertices,
    Edges,
    Faces,
    OnlyEdgesAndFaces,
    OnlyFaces,
}

impl Delete {
    pub const OPTIONS: [Self; 6] = [
        Self::Auto,
        Self::Vertices,
        Self::Edges,
        Self::Faces,
        Self::OnlyEdgesAndFaces,
        Self::OnlyFaces,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Mask Domain",
            Self::Vertices => "Vertices",
            Self::Edges => "Edges",
            Self::Faces => "Faces",
            Self::OnlyEdgesAndFaces => "Only Edges & Faces",
            Self::OnlyFaces => "Only Faces",
        }
    }
}

// Downward conversion includes every corner/side, upward conversion
// requires a complete boundary. Do not select diagonals of selected faces.
pub(super) struct Selection {
    pub vertices: Vec<bool>,
    pub edges: Vec<bool>,
}

impl Selection {
    pub fn new(mesh: &Mesh, mask: Option<&Mask>) -> Self {
        let edges = mesh.edges.as_chunks::<2>().0;
        let mut selected = Self {
            vertices: vec![mask.is_none(); mesh.vertices.len()],
            edges: vec![mask.is_none(); edges.len()],
        };
        let Some(mask) = mask else { return selected };
        match mask.domain {
            Element::Vertex => {
                for &i in mask.elements.iter() {
                    selected.vertices[i as usize] = true;
                }
                for (i, &[a, b]) in edges.iter().enumerate() {
                    selected.edges[i] =
                        selected.vertices[a as usize] && selected.vertices[b as usize];
                }
            }
            Element::Edge => {
                for &i in mask.elements.iter() {
                    let i = i as usize;
                    selected.edges[i] = true;
                    for v in edges[i] {
                        selected.vertices[v as usize] = true;
                    }
                }
            }
            Element::Face => {
                let mut boundary = ahash::HashSet::default();
                for &i in mask.elements.iter() {
                    let f = mesh.faces.get(i as usize);
                    for (j, &u) in f.iter().enumerate() {
                        let v = f[(j + 1) % f.len()];
                        selected.vertices[u as usize] = true;
                        if u != v {
                            boundary.insert(pair(u, v));
                        }
                    }
                }
                for (i, &[a, b]) in edges.iter().enumerate() {
                    selected.edges[i] = boundary.contains(&pair(a, b));
                }
            }
        }
        selected
    }
}

pub(super) fn compact(
    mut out: OutputMesh,
    removed: &[bool],
    domain: Element,
    selected: Vec<u32>,
) -> Output {
    let mut next = 0;
    let mut map = Vec::with_capacity(removed.len());
    out.positions.retain(|_| {
        let drop = removed[map.len()];
        map.push(if drop { u32::MAX } else { next });
        next += u32::from(!drop);
        !drop
    });
    for v in out
        .faces
        .iter_mut()
        .flatten()
        .chain(out.loose.iter_mut().flatten())
    {
        *v = map[*v as usize];
    }
    out.transfer.reindex = map;
    out.result_for(domain, selected)
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    mode: Delete,
    mask: Option<&Mask>,
) -> Output {
    let domain = mask.map_or(Element::Vertex, |m| m.domain);
    let mode = if mode == Delete::Auto {
        match domain {
            Element::Vertex => Delete::Vertices,
            Element::Edge => Delete::Edges,
            Element::Face => Delete::Faces,
        }
    } else {
        mode
    };
    if mode == Delete::Vertices
        && mask
            .is_none_or(|m| m.domain == Element::Vertex && m.elements.len() == mesh.vertices.len())
    {
        return OutputMesh::new(0, 0, None)?.result_for(domain, vec![]);
    }
    let mut out = OutputMesh::new(mesh.vertices.len(), faces(mesh).len(), src)?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    out.loose.clear();
    let mut removed = vec![false; mesh.vertices.len()];
    let edges = mesh.edges.as_chunks::<2>().0;
    let mut drop_edges = vec![false; edges.len()];
    let mut drop_faces = vec![false; faces(mesh).len()];
    let links = Connectivity::new(mesh);
    if matches!(mode, Delete::Faces | Delete::OnlyFaces) {
        drop_faces = region::face_mask(mesh, mask);
        if !drop_faces.contains(&true) {
            return Err("Select faces or complete face boundaries.");
        }
        if mode == Delete::Faces {
            for (i, &edge) in edges.iter().enumerate() {
                let adjacent = links.adjacent(edge);
                drop_edges[i] = !adjacent.is_empty() && adjacent.iter().all(|&f| drop_faces[f]);
            }
        }
    } else {
        let selection = Selection::new(mesh, mask);
        if mode == Delete::Vertices {
            removed = selection.vertices;
            for (i, &[a, b]) in edges.iter().enumerate() {
                drop_edges[i] = removed[a as usize] || removed[b as usize];
            }
        } else {
            drop_edges = selection.edges;
            if !drop_edges.contains(&true) {
                return Err("Select edges or both endpoints of an edge.");
            }
        }
        for (i, &edge) in edges.iter().enumerate() {
            if drop_edges[i] {
                for &face in links.adjacent(edge) {
                    drop_faces[face] = true;
                }
            }
        }
    }
    // Only prune vertices orphaned by this operation. Existing loose
    // geometry elsewhere on the input must survive.
    if matches!(mode, Delete::Faces | Delete::Edges) {
        for (i, &[a, b]) in edges.iter().enumerate() {
            if drop_edges[i] {
                removed[a as usize] = true;
                removed[b as usize] = true;
            }
        }
    }
    for (i, edge @ [a, b]) in edges.iter().copied().enumerate() {
        if !drop_edges[i] {
            removed[a as usize] = false;
            removed[b as usize] = false;
            if links.adjacent(edge).iter().all(|&f| drop_faces[f]) {
                out.loose.push(edge);
            }
        }
    }
    for (i, f) in faces(mesh).enumerate() {
        if !drop_faces[i] {
            out.source_face(i);
            out.push(f, OutputMesh::tex_face(src, i));
        }
    }
    compact(out, &removed, domain, vec![])
}
