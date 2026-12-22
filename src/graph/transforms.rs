use super::*;

impl Attribute {
    // Match membership, independent of click order or the pivot used to
    // capture the mask. A painted fractional weight isn't a selection.
    fn matches_selection(&self, selection: &Self) -> bool {
        !self.needs_projection()
            && self.domain == selection.domain
            && self.parts.len() == selection.parts.len()
            && self.parts.iter().all(|(key, part)| {
                selection.parts.get(key).is_some_and(|other| {
                    same_buffer(&part.elements, &other.elements)
                        && part.values.iter().all(|&v| v == 1.)
                        && part.weights.iter().all(|&v| v == 1.)
                })
            })
    }
}

impl Graph {
    // Follow only the uninterrupted transform stack on the selected branch.
    // Stop at a visible result or an ambiguous fork, never at an unrelated
    // transform that happens to use the same vertex indices.
    fn transform_stack(&self, source: NodeId) -> impl Iterator<Item = &Node> {
        let mut current = self
            .get(source)
            .filter(|n| n.mesh() && !matches!(n.kind, Kind::Transform(_)));
        std::iter::from_fn(move || {
            let input = current.take().filter(|n| !n.visible)?;
            let mut children = self
                .nodes
                .iter()
                .filter(|n| matches!(n.kind, Kind::Transform(_)) && n.inputs[0] == Some(input.id));
            let first = children.next()?;
            if children.next().is_some() {
                return None;
            }
            current = Some(first);
            current
        })
    }

    pub fn transform_output(&self, source: NodeId) -> NodeId {
        self.transform_stack(source).last().map_or(source, |n| n.id)
    }

    pub fn matching_transform(&self, source: NodeId, mask: Option<&Attribute>) -> Option<&Node> {
        self.transform_stack(source)
            .filter(|node| match (node.inputs[1], mask) {
                (None, None) => true,
                (Some(id), Some(selection)) => {
                    let Some(field) = self.get(id) else {
                        return false;
                    };
                    matches!(
                        field.kind,
                        Kind::Attribute(_) | Kind::CurveAttribute(CurveDomain::Point, _)
                    ) && field.inputs[0].is_some_and(|input| self.same_topology(source, input))
                        && self
                            .attribute(id)
                            .is_some_and(|a| a.matches_selection(selection))
                }
                _ => false,
            })
            .last()
    }

    // The node editor keeps the source active. Picking and edit-state keys
    // refer to it even when a downstream transform supplies the geometry.
    pub fn interaction_scene(
        &self,
        edit: Option<NodeId>,
        selected: impl IntoIterator<Item = NodeId>,
        preview: &[(NodeId, Transform)],
    ) -> Scene {
        let mut scene = self.viewport_scene(edit.map(|id| self.transform_output(id)), preview);
        for id in selected {
            if edit.is_some_and(|e| e != id) {
                continue;
            }
            let output = self.transform_output(id);
            if output != id {
                for part in scene.parts.iter_mut().filter(|p| p.owner == output) {
                    part.owner = id;
                }
            }
        }
        scene
    }

    pub fn edit_input(&self, id: NodeId) -> (NodeId, Scene) {
        let output = self.transform_output(id);
        let mut scene = self.evaluate_node(output);
        for part in &mut scene.parts {
            part.owner = id;
        }
        (output, scene)
    }
}
