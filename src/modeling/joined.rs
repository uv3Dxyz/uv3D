use super::*;

// A downstream Join may reuse this node with a different owner or slot
// prefix. Cache only the geometry in the modifier's input coordinate frame.
#[derive(Debug)]
pub(super) struct Joined {
    tracking: bool,
    pub(super) first: usize,
    pub(super) parts: Vec<(usize, Part)>,
    mask: Option<Attribute>,
    settings: Kind,
    pub(super) output: Output,
}

impl ModelCache {
    // When just one part is affected, keep its existing local frame and
    // element numbering. Collapse works per connected group by definition.
    pub fn combine_parts(
        &self,
        node: &Node,
        parts: &mut Vec<Part>,
        mask: Option<&Attribute>,
    ) -> bool {
        let mut cache = self.joined.borrow_mut();
        // An unmasked Fill caps boundaries on each part independently.
        if matches!(node.kind, Kind::Merge(ref m) if m.mode == MergeMode::Collapse)
            || (matches!(node.kind, Kind::Fill(_)) && mask.is_none())
        {
            cache.remove(&node.id);
            return false;
        }
        let indices: Vec<_> = parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                if mask.is_none() && matches!(node.kind, Kind::BridgeEdgeLoops(_)) {
                    // Closed parts contribute no edges. Keep their local
                    // transforms, materials and downstream attribute keys.
                    return paths::has_open_edges(&p.shape).then_some(i);
                }
                (p.shape.counts().0 > 0
                    && mask.is_none_or(|a| {
                        a.parts.get(&p.key).is_some_and(|s| !s.vertices.is_empty())
                    }))
                .then_some(i)
            })
            .collect();
        if indices.len() < 2 {
            cache.remove(&node.id);
            return false;
        }
        let first = indices[0];
        let tracking = self.tracking(node);
        let matches = cache.get(&node.id).is_some_and(|c| {
            c.tracking == tracking
                && c.settings == node.kind
                && c.mask.as_ref() == mask
                && c.parts.len() == indices.len()
                && c.parts.iter().zip(&indices).all(|((j, previous), &i)| {
                    let p = &parts[i];
                    *j == i
                        && previous.key == p.key
                        && previous.shape == p.shape
                        && previous.model == p.model
                        && previous.deformations == p.deformations
                })
        });
        if !matches {
            let sources: Vec<_> = indices.iter().map(|&i| (i, parts[i].clone())).collect();
            let output = combine(&sources, &node.kind, mask);
            cache.insert(
                node.id,
                Joined {
                    tracking,
                    first,
                    parts: sources,
                    settings: node.kind.clone(),
                    mask: mask.cloned(),
                    output: cached_output(output, tracking),
                },
            );
        }
        if let Ok(result) = &cache[&node.id].output {
            let base = &parts[first];
            let mut material = base.material;
            if matches!(base.shape, Primitive::Cube { .. }) {
                material.smooth = false;
            }
            parts[first] = Part::new(
                base.owner,
                node.id,
                vec![],
                Primitive::Obj(Some(result.mesh.clone())),
                material,
            );
            let mut rest = indices[1..].iter().copied().peekable();
            let mut index = 0;
            parts.retain(|_| {
                let keep = rest.next_if_eq(&index).is_none();
                index += 1;
                keep
            });
        }
        true
    }
}

// Bake and cross-part modeling use the same world-space geometry. Reverse
// mirrored boundaries and their UVs together, retaining n-gons and loose edges.
fn world_mesh(scene: &Scene, mesh: &Mesh) -> Result<ObjMesh, &'static str> {
    let mut out = OutputMesh::new(mesh.vertices.len(), mesh.faces.len(), None)?;
    let textured = scene
        .parts
        .iter()
        .any(|p| matches!(&p.shape,Primitive::Obj(Some(data)) if !data.uv_faces.is_empty()));
    for range in crate::viewport::ranges(scene) {
        let part = range.part;
        let base = out.positions.len() as u32;
        let len = range.len(Element::Vertex);
        if let Some(spline) = &part.spline {
            let controls = mesh.vertices[range.first..range.first + len]
                .iter()
                .map(|v| Vec3::from(v.position))
                .collect::<Vec<_>>();
            let mut path = spline.sample(&controls);
            // A cyclic path repeats its start for drawing. Use one shared
            // vertex at the seam in the actual mesh.
            if spline.cyclic {
                path.pop();
            }
            check_size(out.positions.len() + path.len(), mesh.faces.len())?;
            for p in path {
                let v = out.vertex(part.model.transform_point3(p));
                if v > base {
                    out.loose.push([v - 1, v]);
                }
            }
            let end = out.positions.len() as u32 - 1;
            if spline.cyclic && end > base + 1 {
                out.loose.push([end, base]);
            }
            continue;
        }
        let src = match &part.shape {
            Primitive::Obj(Some(m)) => Some(m.as_ref()),
            _ => None,
        };
        let uv_base = out.uv.len() as u32;
        let mirror = part.model.determinant() < 0.;
        check_size(out.positions.len() + len, mesh.faces.len())?;
        for v in &mesh.vertices[range.first..range.first + len] {
            out.vertex(part.model.transform_point3(v.position.into()));
        }
        if let Some(m) = src {
            out.uv.extend_from_slice(&m.uv);
            out.loose
                .extend(m.topology.loose.iter().map(|edge| edge.map(|v| base + v)));
        }
        for i in 0..range.len(Element::Face) {
            let mut face = Polygon::from_slice(mesh.faces.get(range.face + i));
            if base != range.first as u32 {
                for vertex in &mut face {
                    *vertex = *vertex - range.first as u32 + base;
                }
            }
            if mirror {
                face[1..].reverse();
            }
            out.faces.push(face);
            if textured {
                let mut uv = OutputMesh::tex_face(src, i);
                for t in uv.iter_mut().flatten() {
                    *t += uv_base;
                }
                if mirror {
                    uv[1..].reverse();
                }
                out.tex_faces.push(uv);
            }
        }
    }
    out.finish()
}

pub(crate) fn bake_mesh(scene: &Scene) -> Result<Arc<ObjMesh>, &'static str> {
    // The positions of an already evaluated mesh are immutable. A standalone
    // snapshot can share those buffers without retaining any graph links.
    if let [part] = scene.parts.as_slice()
        && let Primitive::Obj(Some(data)) = &part.shape
        && data.path.as_os_str().is_empty()
        && !data.positions.is_empty()
        && part.spline.is_none()
        && part.model == glam::Mat4::IDENTITY
        && part.deformations.is_empty()
    {
        return Ok(data.clone());
    }
    let count = scene
        .parts
        .iter()
        .map(|p| p.shape.counts().0 as usize)
        .sum();
    check_size(count, 0)?;
    if count == 0 {
        return Err("The selected outputs have no geometry to bake.");
    }
    let mesh = MeshCache::default().update(scene, None);
    world_mesh(scene, &mesh).map(Arc::new)
}

// Assemble one shared vertex space before connecting or welding vertices.
fn combine(parts: &[(usize, Part)], kind: &Kind, mask: Option<&Attribute>) -> Output {
    let count: usize = parts.iter().map(|(_, p)| p.shape.counts().0 as usize).sum();
    check_size(count, 0)?;
    let scene = Scene {
        parts: parts.iter().map(|(_, p)| p.clone()).collect(),
    };
    let mesh = MeshCache::default().update(&scene, None);
    let mut targets = Vec::new();
    let mut selected_edges = ahash::HashSet::default();
    let mut endpoints = [None; 2];
    for ((part_index, part), range) in parts.iter().zip(crate::viewport::ranges(&scene)) {
        let base = range.first as u32;
        let len = range.len(Element::Vertex);
        if let Some(attribute) = mask {
            let selection = &attribute.parts[&part.key];
            if matches!(kind, Kind::Fill(_) | Kind::BridgeEdgeLoops(_))
                && attribute.domain == Element::Edge
            {
                // Mirrored faces and loose edges can change edge numbering.
                for &e in selection.elements.iter() {
                    let [a, b] = range.edge_vertices(&mesh, e as usize);
                    selected_edges.insert(pair(a as u32, b as u32));
                }
            } else {
                targets.extend(selection.vertices.iter().map(|v| base + v));
            }
        }
        if let Kind::Merge(settings) = kind
            && let Some(Some(ends)) = settings.endpoints.get(*part_index)
        {
            for j in 0..2 {
                if settings
                    .endpoint_parts
                    .is_none_or(|ids| ids[j] == *part_index)
                    && (j == 1 || endpoints[j].is_none())
                    && (ends[j] as usize) < len
                {
                    endpoints[j] = Some(base + ends[j]);
                }
            }
        }
    }
    let combined = Arc::new(world_mesh(&scene, &mesh)?);
    let mesh = Mesh::join(&[Primitive::Obj(Some(combined.clone()))]);
    let domain = if selected_edges.is_empty() {
        Element::Vertex
    } else {
        for (i, &[a, b]) in combined.topology.edges.iter().enumerate() {
            if selected_edges.contains(&pair(a, b)) {
                targets.push(i as u32);
            }
        }
        Element::Edge
    };
    let mask = mask.map(|_| Mask {
        domain,
        elements: targets.into(),
    });
    let settings = match kind {
        Kind::Fill(f) => return fill::build(&mesh, Some(&combined), *f, mask.as_ref()),
        Kind::BridgeEdgeLoops(b) => {
            return bridge::build(&mesh, Some(&combined), *b, mask.as_ref());
        }
        Kind::Merge(m) => m,
        _ => unreachable!(),
    };
    let settings = Merge {
        endpoints: vec![Some(endpoints.map(|e| e.unwrap_or(u32::MAX)))],
        ..settings.clone()
    };
    merge::build(
        &mesh,
        Some(&combined),
        &settings,
        mask.as_ref(),
        glam::Mat4::IDENTITY,
        0,
    )
}
