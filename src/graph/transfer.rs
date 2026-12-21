//! Attribute groups are lazy. Build the routes first, then evaluate just
//! the requested field. A join can have several sources for one field.
use super::*;

type Key = (NodeId, NodeId); // (output owner, attribute member)
type Routes = HashMap<NodeId, Vec<Route>>;

impl Node {
    pub fn input_label(&self, link: Connection) -> &'static str {
        if link.group || matches!(self.kind, Kind::GetAttribute(_)) {
            "Attributes"
        } else if matches!(self.kind, Kind::SurfaceDeform(_)) {
            ["Source", "Target", "Deform"][link.index]
        } else if matches!(self.kind, Kind::ApplySubset(_)) {
            ["Original mesh", "Subset mesh", "Face mask"][link.index]
        } else if matches!(self.kind, Kind::Subset) && self.mask_input(link.index) {
            "Face mask"
        } else if matches!(self.kind, Kind::AttributeMath(_)) {
            ["Input A", "Input B"][link.index]
        } else if self.kind.attribute_filter() || matches!(self.kind, Kind::SaveAttribute(_)) {
            "Attribute"
        } else if self.attribute() || self.group_input() {
            "Mesh"
        } else if self.mask_input(link.index) {
            "Mask"
        } else if self.kind.masked_modifier() || self.kind.transfers_attributes() {
            "Geometry"
        } else {
            "Input"
        }
    }

    pub fn is_collection_link(&self, link: Connection) -> bool {
        link.group || matches!(self.kind, Kind::GetAttribute(_))
    }
}

struct Route {
    member: NodeId,
    sources: Vec<Key>,
}

impl Graph {
    pub fn output(&self, id: NodeId) -> Option<(&Node, &AttributeOutput)> {
        self.nodes
            .iter()
            .find_map(|node| node.outputs.iter().find(|p| p.id == id).map(|p| (node, p)))
    }

    pub fn source_node(&self, id: NodeId) -> Option<&Node> {
        self.get(id)
            .or_else(|| self.output(id).map(|(owner, _)| owner))
    }

    pub fn source_label(&self, id: NodeId) -> String {
        if let Some(node) = self.get(id) {
            node.name.clone()
        } else if let Some((owner, _)) = self.output(id) {
            format!("{} · {}", owner.name, self.field_label(id))
        } else {
            "Missing".into()
        }
    }

    pub fn field_name(&self, id: NodeId) -> &str {
        if let Some(node) = self.get(id) {
            node.field_name()
        } else {
            self.output(id).map_or("Missing", |(_, p)| p.name.as_str())
        }
    }

    pub fn field_label(&self, id: NodeId) -> String {
        let domain = self.attribute_domain(id).map_or("No domain", Element::name);
        format!("{} · {domain}", self.field_name(id))
    }

    // A disconnected or deleted contributor can be replaced by another
    // with the same name and domain. Future renames must follow that one.
    pub(super) fn rebind_outputs(&mut self) {
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if node.outputs.is_empty() {
                continue;
            }
            let members = self.attribute_members(node.id);
            let bindings: Vec<_> = node
                .outputs
                .iter()
                .map(|o| self.output_member(o, &members))
                .collect();
            for (output, member) in self.nodes[i].outputs.iter_mut().zip(bindings) {
                if let Some(member) = member {
                    output.member = member;
                }
            }
        }
    }

    pub fn sync_field_name(&mut self, id: NodeId) {
        let name = self.field_name(id).to_owned();
        let mut pending = vec![id];
        while let Some(source) = pending.pop() {
            for pin in self.nodes.iter_mut().flat_map(|node| &mut node.outputs) {
                if pin.member == source && pin.name != name {
                    pin.name.clone_from(&name);
                    pending.push(pin.id);
                }
            }
        }
    }

    // Keep wires intact if a join loses the first of several matching inputs.
    pub fn output_member(&self, output: &AttributeOutput, members: &[NodeId]) -> Option<NodeId> {
        members
            .iter()
            .copied()
            .find(|&id| id == output.member && self.attribute_domain(id) == Some(output.domain))
            .or_else(|| {
                members.iter().copied().find(|&id| {
                    self.field_name(id) == output.name
                        && self.attribute_domain(id) == Some(output.domain)
                })
            })
    }

    pub fn expose(&mut self, owner: NodeId, member: NodeId) -> Option<NodeId> {
        let node = self.get(owner)?;
        let members = self.attribute_members(owner);
        if !node.kind.transfers_attributes() || !members.contains(&member) {
            return None;
        }
        let domain = self.attribute_domain(member)?;
        let name = self.field_name(member).to_owned();
        if let Some(existing) = node
            .outputs
            .iter()
            .find(|p| self.output_member(p, &members) == Some(member))
        {
            return Some(existing.id);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.get_mut(owner)?.outputs.push(AttributeOutput {
            id,
            member,
            name,
            domain,
        });
        Some(id)
    }

    pub fn remove_output(&mut self, id: NodeId) {
        if self.output(id).is_none() {
            return;
        }
        for node in &mut self.nodes {
            node.outputs.retain(|p| p.id != id);
            node.attributes.retain(|&wire| wire != id);
            for input in &mut node.inputs {
                if *input == Some(id) {
                    *input = None;
                }
            }
        }
        self.rebind_outputs();
    }

    // Dragging a whole group onto a single input is a shortcut for
    // exposing and connecting the first compatible member.
    pub fn connect_member(&mut self, from: NodeId, to: NodeId, socket: usize) {
        let Some(target) = self.get(to) else { return };
        if !target.mask_input(socket)
            || socket >= target.inputs.len()
            || matches!(target.kind, Kind::GetAttribute(_))
            || self.downstream(to).contains(&from)
        {
            return;
        }
        let domain = match &target.kind {
            Kind::SaveAttribute(save) => save.domain,
            _ => target.kind.mask_domain(),
        };
        let member = self.attribute_members(from).into_iter().find(|&id| {
            self.attribute_domain(id).is_some_and(|d| {
                domain.is_none_or(|expected| expected == d)
                    && !(matches!(target.kind, Kind::Fill(_)) && d == Element::Face)
            })
        });
        if let Some(member) = member
            && let Some(output) = self.expose(from, member)
        {
            self.connect(output, to, socket);
        }
    }

    fn routes(&self, root: NodeId) -> Routes {
        let mut routes = Routes::new();
        let mut pending = vec![(root, false)];
        while let Some((id, visited)) = pending.pop() {
            if routes.contains_key(&id) {
                continue;
            }
            let Some(node) = self.get(id).filter(|n| n.kind.transfers_attributes()) else {
                routes.insert(
                    id,
                    vec![Route {
                        member: id,
                        sources: Vec::new(),
                    }],
                );
                continue;
            };
            if !visited {
                pending.push((id, true));
                pending.extend(node.attributes.iter().map(|&id| (id, false)));
                continue;
            }
            let mut fields: Vec<Route> = Vec::new();
            let mut joined = HashMap::new();
            let mut seen = HashSet::new();
            for &input in &node.attributes {
                for item in &routes[&input] {
                    let member = item.member;
                    if node.group_input() {
                        let key = (self.field_name(member), self.attribute_domain(member));
                        let index = *joined.entry(key).or_insert(fields.len());
                        if index < fields.len() {
                            fields[index].sources.push((input, member));
                            continue;
                        }
                    } else if !seen.insert(member) {
                        continue;
                    }
                    fields.push(Route {
                        member,
                        sources: vec![(input, member)],
                    });
                }
            }
            routes.insert(id, fields);
        }
        routes
    }

    pub fn attribute_members(&self, modifier: NodeId) -> Vec<NodeId> {
        self.routes(modifier)[&modifier]
            .iter()
            .map(|r| r.member)
            .collect()
    }

    // Read existing version-one Get Attribute nodes without adding more
    // to the catalog. Named sockets use the same evaluation path.
    pub fn attribute_choice(&self, node: &Node) -> Result<(NodeId, NodeId), &'static str> {
        let Kind::GetAttribute(choice) = node.kind else {
            return Err("Select an attribute.");
        };
        let modifier = node.inputs[0].ok_or("Connect a modifier’s attributes output.")?;
        let members = self.attribute_members(modifier);
        let source = choice
            .or_else(|| members.first().copied())
            .ok_or("Connect attributes to the modifier’s wide orange input.")?;
        if !members.contains(&source) {
            return Err("The selected attribute is missing. Choose another attribute.");
        }
        Ok((modifier, source))
    }

    pub(super) fn read_attribute(&self, node: &Node) -> Result<Attribute, &'static str> {
        let (modifier, source) = self.attribute_choice(node)?;
        self.read_member(modifier, source, &self.routes(modifier))
    }

    pub(super) fn read_output(
        &self,
        owner: &Node,
        output: &AttributeOutput,
    ) -> Result<Attribute, &'static str> {
        let routes = self.routes(owner.id);
        let members: Vec<_> = routes[&owner.id].iter().map(|r| r.member).collect();
        let member = self
            .output_member(output, &members)
            .ok_or("The attribute is missing from this group.")?;
        self.read_member(owner.id, member, &routes)
    }

    fn read_member(
        &self,
        root: NodeId,
        member: NodeId,
        routes: &Routes,
    ) -> Result<Attribute, &'static str> {
        let mut values = HashMap::<Key, (NodeId, Attribute)>::new();
        let mut pending = vec![((root, member), None)];
        while let Some((key @ (id, source), resolved)) = pending.pop() {
            if values.contains_key(&key) {
                continue;
            }
            let sources = &routes[&id]
                .iter()
                .find(|r| r.member == source)
                .ok_or("Missing attribute connection.")?
                .sources;
            if sources.is_empty() {
                let mesh = self
                    .attribute_mesh(id)
                    .ok_or("Connect the attribute’s mesh input.")?;
                values.insert(key, (mesh, self.evaluated_attribute(id)?.into_owned()));
                continue;
            }
            let op = self.get(id).ok_or("Missing modifier.")?;
            let Some(inputs): Option<Vec<(usize, Key)>> = resolved else {
                if op.group_input() {
                    let inputs = self.join_parts(op, sources);
                    pending.push((key, Some(inputs.clone())));
                    pending.extend(inputs.into_iter().map(|(_, k)| (k, None)));
                } else {
                    pending.push((key, Some(Vec::new())));
                    pending.push((sources[0], None));
                }
                continue;
            };
            let data = if op.group_input() {
                let mut result = Attribute {
                    domain: self
                        .attribute_domain(source)
                        .ok_or("Connect a mesh attribute.")?,
                    ..Default::default()
                };
                // Sparse attributes already treat every missing part/element as zero.
                for (slot, k) in inputs {
                    let data = &values[&k].1;
                    if data.data_type == AttributeType::Float {
                        result.data_type = AttributeType::Float;
                    }
                    for (key, part) in &data.parts {
                        let mut joined = key.clone();
                        joined.slots.insert(0, slot);
                        result.parts.insert(joined, part.clone());
                    }
                }
                result
            } else {
                let (mesh, data) = &values[&sources[0]];
                let geometry = op.inputs[0].ok_or("Connect a mesh to the modifier.")?;
                if !self.same_topology(*mesh, geometry) {
                    return Err("The attributes and geometry inputs need the same mesh.");
                }
                self.models.transfer(
                    op,
                    &self.evaluate_node(geometry),
                    &self.evaluate_node(op.id),
                    data,
                )
            };
            values.insert(key, (id, data));
        }
        Ok(values.remove(&(root, member)).unwrap().1)
    }

    // Follow each mesh wire back through topology-preserving nodes. The
    // closest definition wins, so siblings transformed from a common mesh
    // can still carry different values. Ignore unconnected mesh branches.
    fn join_parts(&self, join: &Node, sources: &[Key]) -> Vec<(usize, Key)> {
        let mut fields = HashMap::new();
        for &key @ (id, _) in sources {
            let mesh = if self.get(id).is_some_and(|node| node.mesh()) {
                Some(id)
            } else {
                self.attribute_mesh(id)
            };
            if let Some(mesh) = mesh {
                fields.entry(mesh).or_insert(key);
            }
        }
        join.inputs
            .iter()
            .enumerate()
            .filter_map(|(slot, &input)| {
                let mut id = input?;
                loop {
                    if let Some(&key) = fields.get(&id) {
                        return Some((slot, key));
                    }
                    let node = self.get(id)?;
                    if !matches!(
                        node.kind,
                        Kind::Transform(_)
                            | Kind::Material(_)
                            | Kind::ApplySubset(_)
                            | Kind::SurfaceDeform(_)
                    ) {
                        return None;
                    }
                    id = node.primary_input()?;
                }
            })
            .collect()
    }
}
