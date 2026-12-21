use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SharedVertices {
    Original,
    #[default]
    Subset,
}

impl SharedVertices {
    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Subset => "Subset",
        }
    }
}

const UNUSED: u32 = u32::MAX;
const MISMATCH: &str = "The subset topology or vertex order changed. Use the original face selection and preserve connectivity.";

// Number retained vertices in ascending input order. Reconstruct the same
// mapping from a face mask on Apply, even after an OBJ round trip.
fn indices(mesh: &Mesh, selected: &[u32]) -> Result<Vec<u32>, &'static str> {
    let mut map = vec![UNUSED; mesh.vertices.len()];
    for &i in selected {
        if i as usize >= mesh.faces.len() {
            return Err(MISMATCH);
        }
        for &v in mesh.faces.get(i as usize) {
            map[v as usize] = 0;
        }
    }
    let mut next = 0;
    for value in &mut map {
        if *value != UNUSED {
            *value = next;
            next += 1;
        }
    }
    Ok(map)
}

pub(super) fn build(mesh: &Mesh, src: Option<&ObjMesh>, mask: Option<&Mask>) -> Output {
    let selected = &mask.ok_or("Select faces to extract.")?.elements;
    let map = indices(mesh, selected)?;
    let count = map.iter().filter(|&&i| i != UNUSED).count();
    let mut out = OutputMesh::new(count, selected.len(), src)?;
    out.loose.clear();
    out.positions.extend(
        mesh.vertices
            .iter()
            .zip(&map)
            .filter(|(_, v)| **v != UNUSED)
            .map(|(v, _)| v.position),
    );
    for &i in selected.iter() {
        let f = i as usize;
        let face: Polygon<u32> = mesh.faces.get(f).iter().map(|&v| map[v as usize]).collect();
        out.source_face(f);
        out.push(face, OutputMesh::tex_face(src, f));
    }
    out.transfer.reindex = map;
    out.result((0..selected.len() as u32).collect())
}

#[derive(Debug)]
pub(super) struct Applied {
    original: Vec<Part>,
    subset: Vec<Part>,
    mask: Attribute,
    shared: SharedVertices,
    pub(super) output: Result<Vec<(usize, Deformation)>, &'static str>,
}

impl ModelCache {
    pub(crate) fn apply_subset(
        &self,
        id: NodeId,
        original: &mut [Part],
        subset: &[Part],
        mask: &Attribute,
        shared: SharedVertices,
    ) {
        let mut cache = self.applied.borrow_mut();
        if !cache.get(&id).is_some_and(|last| {
            last.shared == shared
                && last.mask == *mask
                && same_geometry(&last.original, original)
                && same_geometry(&last.subset, subset)
        }) {
            let output = apply(original, subset, mask, shared);
            cache.insert(
                id,
                Applied {
                    original: original.to_vec(),
                    subset: subset.to_vec(),
                    mask: mask.clone(),
                    shared,
                    output,
                },
            );
        }
        // Validate every part before changing any of them.
        if let Ok(changes) = &cache[&id].output {
            for (index, op) in changes {
                original[*index].deformations.push(op.clone());
            }
        }
    }
}

fn apply(
    original: &[Part],
    subset: &[Part],
    mask: &Attribute,
    shared: SharedVertices,
) -> Result<Vec<(usize, Deformation)>, &'static str> {
    if subset.is_empty() {
        return Err("Connect the edited subset to the second mesh input.");
    }
    let mut parts = subset.iter();
    let mut changes = Vec::new();
    for (i, base) in original.iter().enumerate() {
        let Some(selection) = mask.parts.get(&base.key).filter(|s| !s.elements.is_empty()) else {
            continue;
        };
        let edit = parts.next().ok_or(MISMATCH)?;
        let mesh = Mesh::join(std::slice::from_ref(&base.shape));
        let selected = &selection.elements;
        let map = indices(&mesh, selected)?;
        let edited = MeshCache::default().update(
            &Scene {
                parts: vec![edit.clone()],
            },
            None,
        );
        if edited.vertices.len() != map.iter().filter(|&&v| v != UNUSED).count()
            || edited.faces.len() != selected.len()
            || matches!(&edit.shape,Primitive::Obj(Some(data)) if !data.topology.loose.is_empty())
            || selected.iter().zip(faces(&edited)).any(|(&face, other)| {
                mesh.faces
                    .get(face as usize)
                    .iter()
                    .map(|&v| map[v as usize])
                    .ne(other.iter().copied())
            })
        {
            return Err(MISMATCH);
        }

        // A vertex belongs to the boundary only if some geometry *outside*
        // the selection also uses it. Open borders alone stay editable.
        let mut fixed = vec![false; map.len()];
        if shared == SharedVertices::Original {
            let mut selected = selected.iter().copied().peekable();
            for (f, face) in faces(&mesh).enumerate() {
                if selected.next_if_eq(&(f as u32)).is_none() {
                    for &v in face {
                        fixed[v as usize] = true;
                    }
                }
            }
            if let Primitive::Obj(Some(src)) = &base.shape {
                for &v in src.topology.loose.iter().flatten() {
                    fixed[v as usize] = true;
                }
            }
        }

        let local = if base.model == edit.model {
            glam::Mat4::IDENTITY
        } else {
            base.model.inverse() * edit.model
        };
        let mut vertices = Vec::with_capacity(edited.vertices.len());
        let mut positions = Vec::with_capacity(edited.vertices.len());
        for (v, j) in map.into_iter().enumerate() {
            if j == UNUSED || fixed[v] {
                continue;
            }
            let point = local.transform_point3(position(&edited, j));
            if !point.is_finite() {
                return Err("Invalid subset vertex coordinates.");
            }
            vertices.push(v as u32);
            positions.push(point.to_array());
        }
        if !vertices.is_empty() {
            changes.push((i, Deformation::replace(vertices, positions)));
        }
    }
    if parts.next().is_some() {
        return Err(MISMATCH);
    }
    Ok(changes)
}
