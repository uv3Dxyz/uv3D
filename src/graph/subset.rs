use super::*;

impl Graph {
    // Trace the geometry wire, including through an incompatible modifier,
    // so Apply can report an altered topology on the intended original.
    fn extraction(&self, mut edited: NodeId) -> Option<&Node> {
        loop {
            let node = self.get(edited)?;
            match node.kind {
                Kind::Subset => return Some(node),
                Kind::Source(_) | Kind::Mesh(_) | Kind::JoinMesh => return None,
                _ => edited = node.primary_input()?,
            }
        }
    }

    pub(super) fn complete_subset_inputs(&mut self, apply: NodeId, edited: NodeId) {
        let Some(subset) = self.extraction(edited) else {
            return;
        };
        let original = subset.inputs[0];
        let mask = subset.inputs[1];
        let node = self.get_mut(apply).unwrap();
        node.inputs[0] = node.inputs[0].or(original);
        node.inputs[2] = node.inputs[2].or(mask);
    }

    pub(super) fn add_apply_subset(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let mut meshes = selected
            .iter()
            .copied()
            .filter(|&id| self.get(id).is_some_and(Node::mesh));
        let first = meshes.next();
        let second = meshes.next();
        let mask = selected
            .iter()
            .copied()
            .find(|&id| self.attribute_domain(id) == Some(Element::Face));
        let (original, edited) = match (first, second) {
            (Some(id), None) if self.extraction(id).is_some() => (None, Some(id)),
            _ => (first, second),
        };
        let original = if edited.is_none() {
            original.or_else(|| mask.and_then(|id| self.attribute_mesh(id)))
        } else {
            original
        };
        let id = self.next_id;
        self.next_id += 1;
        let mut node = Node::new(id, kind, [0.; 2], vec![original, edited, mask], true);
        node.name = self.unique_name(&node.name, None);
        self.nodes.push(node);
        if let Some(edited) = edited {
            self.complete_subset_inputs(id, edited);
        }
        let inputs = self.get(id).unwrap().inputs.clone();
        let mut position = [0.; 2];
        if let Some(bottom) = inputs
            .iter()
            .flatten()
            .filter_map(|&id| self.source_node(id))
            .max_by(|a, b| a.position[1].total_cmp(&b.position[1]))
        {
            position = [bottom.position[0], bottom.position[1] + ROW_STEP];
        }
        for &source in inputs[..2].iter().flatten() {
            if let Some(n) = self.get_mut(source) {
                n.visible = false;
            }
        }
        self.get_mut(id).unwrap().position = position;
        id
    }

    pub(super) fn check_subset_mask(
        &self,
        node: &Node,
        mask: &Attribute,
    ) -> Result<(), &'static str> {
        let Some(edited) = node.inputs[1] else {
            return Err("Connect the edited subset to the second mesh input.");
        };
        if let Some(src) = self.extraction(edited) {
            if !src.inputs[0]
                .zip(node.inputs[0])
                .is_some_and(|(a, b)| self.same_topology(a, b))
            {
                return Err("Use the original mesh that supplied the subset.");
            }
            if src.inputs[1] != node.inputs[2] {
                let Some(other) = self.modifier_mask(src)? else {
                    return Err("Connect the subset’s original face mask.");
                };
                if mask.parts.len() != other.parts.len()
                    || !mask.parts.iter().all(|(key, p)| {
                        other
                            .parts
                            .get(key)
                            .is_some_and(|q| q.elements == p.elements)
                    })
                {
                    return Err("Use the same face selection as the Subset node.");
                }
            }
        }
        Ok(())
    }
}
