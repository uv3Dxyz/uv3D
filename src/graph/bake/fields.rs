use super::*;
use crate::{geometry::Mesh, viewport::MeshCache};
type Fields = Vec<BakedAttribute>;
type Branches = HashMap<NodeId, Fields>;

pub(super) fn same_field(a: &BakedAttribute, b: &BakedAttribute) -> bool {
    a.name == b.name && a.data.domain == b.data.domain && a.curve_domain == b.curve_domain
}

fn push_unique(fields: &mut Fields, mut field: BakedAttribute) {
    let name = field.name.clone();
    let mut suffix = 1;
    while fields.iter().any(|f| same_field(f, &field)) {
        field.name = format!("{name}.{suffix:03}");
        suffix += 1;
    }
    fields.push(field);
}

fn merge_field(fields: &mut Fields, field: BakedAttribute) {
    if let Some(old) = fields.iter_mut().find(|f| same_field(f, &field)) {
        if !old.data.compatible(&field.data) {
            push_unique(fields, field);
            return;
        }
        old.data.include_range(&field.data);
        old.data.parts.extend(field.data.parts);
    } else {
        fields.push(field);
    }
}

impl Graph {
    // When multiple branches become a single field, only a shared default
    // can remain implicit. Materialize exceptions before changing mesh keys.
    fn bake_branch_defaults(
        &self,
        branches: &Branches,
        source: NodeId,
        peers: &[NodeId],
    ) -> Fields {
        let mut fields = branches[&source].clone();
        if peers.len() <= 1 {
            return fields;
        }
        let mut scene = None;
        for f in &mut fields {
            let neutral = f.data.data_type.initial();
            if f.data.settings.default_value != neutral
                && peers.iter().any(|id| {
                    !branches[id].iter().any(|g| {
                        same_field(f, g)
                            && f.data.compatible(&g.data)
                            && g.data.settings.default_value == f.data.settings.default_value
                    })
                })
            {
                f.data = f.data.rebase(
                    scene.get_or_insert_with(|| self.evaluate_node(source)),
                    neutral,
                );
            }
        }
        fields
    }

    /// Walk geometry dependencies in input order. Fields are attached to a
    /// particular branch, even when two Transform nodes share the same source.
    pub(super) fn branch_fields(&self, roots: &[NodeId]) -> Result<Branches, &'static str> {
        let mut order = Vec::new();
        let mut needed = HashSet::new();
        let mut pending = roots.iter().map(|&id| (id, false)).collect::<Vec<_>>();
        while let Some((id, visited)) = pending.pop() {
            if visited {
                order.push(id);
                continue;
            }
            if !needed.insert(id) {
                continue;
            }
            let node = self.get(id).ok_or("Missing geometry while baking.")?;
            pending.push((id, true));
            if node.group_input() || node.kind.converts_geometry() {
                pending.extend(node.geometry_sources().map(|id| (id, false)));
            } else if let Some(input) = node.primary_input() {
                pending.push((input, false));
            }
        }
        let mut attached = HashMap::<NodeId, Vec<&Node>>::new();
        for n in self
            .nodes
            .iter()
            .filter(|n| n.attribute() || n.automatic_weights())
        {
            if let Some(owner) = self.attribute_mesh(n.id)
                && needed.contains(&owner)
            {
                attached.entry(owner).or_default().push(n);
            }
        }
        let mut branches = Branches::new();
        for id in order {
            let node = self.get(id).unwrap();
            let mut fields = node.baked.clone();
            if node.kind.converts_geometry() {
                let mut scene = None;
                for (slot, input) in node.geometry_sources().enumerate() {
                    for field in &branches[&input] {
                        let output = scene.get_or_insert_with(|| self.evaluate_node(id));
                        push_unique(
                            &mut fields,
                            self.models.conversion_field(id, output, field, slot == 1)?,
                        );
                    }
                }
            } else if node.group_input() {
                let peers: Vec<_> = node.geometry_sources().collect();
                for (slot, input) in node.inputs.iter().enumerate() {
                    let Some(source) = input.filter(|i| branches.contains_key(i)) else {
                        continue;
                    };
                    for mut f in self.bake_branch_defaults(&branches, source, &peers) {
                        f.data.parts = f
                            .data
                            .parts
                            .into_iter()
                            .map(|(mut key, value)| {
                                key.slots.insert(0, slot);
                                (key, value)
                            })
                            .collect();
                        merge_field(&mut fields, f);
                    }
                }
            } else if let Some(input) = node.primary_input()
                && let Some(source) = branches.get(&input).filter(|s| !s.is_empty())
            {
                fields = source.clone();
                if node.kind.transfers_attributes() {
                    let before = self.evaluate_node(input);
                    let after = self.models.with_history(id, || self.evaluate_node(id));
                    for field in &mut fields {
                        field.data = self.models.transfer(node, &before, &after, &field.data);
                    }
                }
            }
            // Explicit group routes use the modifier's normal interpolation
            // and take priority over fields inferred from the geometry wire.
            if node.kind.transfers_attributes() && !node.attributes.is_empty() {
                for member in self.attribute_members(id) {
                    let data = self.read_group_member(id, member)?;
                    let field = BakedAttribute {
                        id: member,
                        name: self.field_name(member).to_owned(),
                        curve_domain: self.curve_field_domain(member),
                        data,
                    };
                    // A join may have only one side wired into its attributes
                    // socket. Keep values from the other islands as well.
                    if let Some(existing) = fields.iter_mut().find(|f| f.id == member) {
                        existing.data.include_range(&field.data);
                        existing.data.parts.extend(field.data.parts);
                    } else {
                        merge_field(&mut fields, field);
                    }
                }
            }
            if let Some(nodes) = attached.get(&id) {
                for n in nodes {
                    if n.automatic_weights() {
                        for member in n.bones() {
                            push_unique(
                                &mut fields,
                                BakedAttribute {
                                    id: member,
                                    name: self.field_name(member).to_owned(),
                                    curve_domain: None,
                                    data: self.automatic_field(n, member)?,
                                },
                            );
                        }
                        continue;
                    }
                    if matches!(&n.kind, Kind::LoadAttribute(load) if load.file.is_none()) {
                        continue;
                    }
                    let data = self.evaluated_attribute(n.id)?.into_owned();
                    let field = BakedAttribute {
                        id: n.id,
                        name: n.field_name().to_owned(),
                        curve_domain: n.kind.curve_domain(),
                        data,
                    };
                    // Preserve different definitions on a single branch. As
                    // in Join Mesh, matching fields across islands combine.
                    push_unique(&mut fields, field);
                }
            }
            branches.insert(id, fields);
        }
        Ok(roots
            .iter()
            .map(|&id| (id, self.bake_branch_defaults(&branches, id, roots)))
            .collect())
    }
}

fn empty_field(field: &BakedAttribute) -> BakedAttribute {
    BakedAttribute {
        id: 0,
        name: field.name.clone(),
        curve_domain: field.curve_domain,
        data: field.data.empty_like(field.data.domain),
    }
}

pub(super) fn curve_fields(scene: &Scene, branches: &Branches, id: NodeId) -> Fields {
    let mut fields = Vec::new();
    for (slot, part) in scene.parts.iter().enumerate() {
        for field in &branches[&part.owner] {
            let mut saved = empty_field(field);
            if let Some(values) = field.data.parts.get(&part.key) {
                let key = MeshKey {
                    source: id,
                    slots: vec![slot],
                    ..part.key.clone()
                };
                saved.data.parts.insert(key, values.clone());
            }
            merge_field(&mut fields, saved);
        }
    }
    fields
}

fn edge_key([a, b]: [u32; 2]) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

pub(super) fn mesh_fields(
    scene: &Scene,
    branches: &Branches,
    result: &MeshData,
    id: NodeId,
) -> Result<Fields, &'static str> {
    if scene.parts.iter().all(|p| branches[&p.owner].is_empty()) {
        return Ok(vec![]);
    }
    let shape = Primitive::Obj(Some(result.geometry.clone()));
    let output = Scene {
        parts: vec![Part::new(id, id, vec![], shape, result.material)],
    };
    let range = ranges(&output).next().unwrap();
    let mut fields = Vec::<(BakedAttribute, Vec<(u32, Value)>)>::new();
    let mut source_mesh = None;
    let mut edges = None;
    let mut base = 0u32;
    for r in ranges(scene) {
        let part = r.part;
        let count = part.baked_vertex_count();
        for field in &branches[&part.owner] {
            let mut template = empty_field(field);
            if let Some(domain) = template.curve_domain.take() {
                template.data.domain = match domain {
                    CurveDomain::Point => Element::Vertex,
                    CurveDomain::Spline => Element::Edge,
                };
            }
            let index = fields
                .iter()
                .position(|(f, _)| same_field(f, &template) && f.data.compatible(&template.data))
                .unwrap_or_else(|| {
                    let name = template.name.clone();
                    let mut suffix = 1;
                    while fields.iter().any(|(f, _)| same_field(f, &template)) {
                        template.name = format!("{name}.{suffix:03}");
                        suffix += 1;
                    }
                    fields.push((template, Vec::new()));
                    fields.len() - 1
                });
            let (saved, values) = &mut fields[index];
            saved.data.include_range(&field.data);
            let Some(data) = field.data.parts.get(&part.key) else {
                continue;
            };
            match saved.data.domain {
                Element::Face => {
                    values.extend(data.typed_entries().map(|(i, w)| (r.face as u32 + i, w)))
                }
                Element::Vertex => {
                    if let Some(s) = &part.spline {
                        let sampled = field.data.sample_spline(&part.key, s);
                        values.extend(
                            sampled
                                .into_iter()
                                .take(count as usize)
                                .enumerate()
                                .map(|(i, w)| (base + i as u32, w)),
                        );
                    } else {
                        values.extend(data.typed_entries().map(|(i, w)| (base + i, w)));
                    }
                }
                Element::Edge => {
                    // Reflection changes the order of boundary edges, and
                    // loose edges follow the polygon edges in the new mesh.
                    let lookup = edges.get_or_insert_with(|| {
                        result
                            .geometry
                            .topology
                            .edges
                            .iter()
                            .enumerate()
                            .map(|(i, &edge)| (edge_key(edge), i as u32))
                            .collect::<ahash::AHashMap<_, _>>()
                    });
                    let mut push = |pair, w| {
                        let index = *lookup
                            .get(&edge_key(pair))
                            .ok_or("Cannot match a baked edge attribute.")?;
                        values.push((index, w));
                        Ok::<_, &'static str>(())
                    };
                    if let Some(s) = &part.spline {
                        let w = field.data.field(&part.key, 0);
                        for i in 1..count {
                            push([base + i - 1, base + i], w.clone())?;
                        }
                        if s.cyclic && count > 2 {
                            push([base + count - 1, base], w)?;
                        }
                    } else {
                        let mesh = source_mesh
                            .get_or_insert_with(|| MeshCache::default().update(scene, None));
                        for (i, w) in data.typed_entries() {
                            let pair = r
                                .edge_vertices(mesh, i as usize)
                                .map(|v| base + (v - r.first) as u32);
                            push(pair, w)?;
                        }
                    }
                }
            }
        }
        base += count;
    }
    let output_mesh = if fields.iter().any(|(f, _)| f.data.domain != Element::Vertex) {
        MeshCache::default().update(&output, None)
    } else {
        Arc::new(Mesh::default())
    };
    Ok(fields
        .into_iter()
        .map(|(mut field, mut values)| {
            if field.data.domain == Element::Edge {
                values.sort_unstable_by_key(|v| v.0);
            }
            if let Some(part) =
                SelectionPart::from_field(range, &output_mesh, &field.data, values.into_iter())
            {
                field.data.parts.insert(range.part.key.clone(), part);
            }
            field
        })
        .collect())
}
