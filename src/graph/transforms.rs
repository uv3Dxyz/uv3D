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

// Build the lookup once per traversal, and only if a hidden branch needs
// following. Keeping it local means rewiring, undo and visibility changes
// are reflected immediately. None marks a fork with no unique continuation.
#[derive(Default)]
struct TransformLinks<'a> {
    children: std::cell::OnceCell<ahash::HashMap<NodeId, Option<&'a Node>>>,
}

impl<'a> TransformLinks<'a> {
    fn child(&self, graph: &'a Graph, node: &Node) -> Option<&'a Node> {
        if node.visible || !node.mesh() {
            return None;
        }
        let children = self.children.get_or_init(|| {
            let mut links = ahash::HashMap::default();
            for n in &graph.nodes {
                if matches!(n.kind, Kind::Transform(_))
                    && let Some(input) = n.primary_input()
                {
                    links
                        .entry(input)
                        .and_modify(|v| *v = None)
                        .or_insert(Some(n));
                }
            }
            links
        });
        *children.get(&node.id)?
    }

    fn output(&self, graph: &'a Graph, mut node: &'a Node) -> &'a Node {
        while let Some(next) = self.child(graph, node) {
            node = next;
        }
        node
    }
}

impl Graph {
    pub fn transform_output(&self, source: NodeId) -> NodeId {
        self.get(source)
            .map_or(source, |n| TransformLinks::default().output(self, n).id)
    }

    pub fn matching_transform(&self, source: NodeId, mask: Option<&Attribute>) -> Option<&Node> {
        // Search from the output back so the last matching layer wins, even
        // when starting in the middle. Never cross a visible parent or fork.
        let links = TransformLinks::default();
        let mut node = links.output(self, self.get(source)?);
        while let Kind::Transform(_) = node.kind {
            let matches = match (node.inputs[1], mask) {
                (None, None) => true,
                (Some(id), Some(selection)) => self.get(id).is_some_and(|field| {
                    matches!(
                        field.kind,
                        Kind::Attribute(_) | Kind::CurveAttribute(CurveDomain::Point, _)
                    ) && self
                        .attribute(id)
                        .is_some_and(|a| a.matches_selection(selection))
                        && field.inputs[0].is_some_and(|input| self.same_topology(source, input))
                }),
                _ => false,
            };
            if matches {
                return Some(node);
            }
            let parent = self.get(node.primary_input()?)?;
            if !matches!(parent.kind, Kind::Transform(_))
                || links.child(self, parent)?.id != node.id
            {
                break;
            }
            node = parent;
        }
        None
    }

    // Keep picking and edit keys on the active layer, even when a later
    // layer supplies the visible geometry.
    pub fn interaction_scene(
        &self,
        edit: Option<NodeId>,
        selected: impl IntoIterator<Item = NodeId>,
        preview: &[(NodeId, Transform)],
    ) -> Scene {
        if let Some(id) = edit {
            let output = self.transform_output(id);
            let mut scene = self.viewport_scene(Some(output), preview);
            if output != id && selected.into_iter().any(|s| s == id) {
                for part in scene.parts.iter_mut().filter(|p| p.owner == output) {
                    part.owner = id;
                }
            }
            return scene;
        }
        let mut scene = self.viewport_scene(None, preview);
        let links = TransformLinks::default();
        let mut owners = ahash::HashMap::default();
        for node in selected.into_iter().filter_map(|id| self.get(id)) {
            let output = links.output(self, node).id;
            if output != node.id {
                owners.entry(output).or_insert(node.id);
            }
        }
        if !owners.is_empty() {
            for part in &mut scene.parts {
                if let Some(&id) = owners.get(&part.owner) {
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
