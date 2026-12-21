//! Evaluated weights are shared by the inspector, viewport and mask consumers.
//! Snapshot only dependencies. Attribute names affect joins. All large
//! buffers in Kind are Arc-backed.
use super::{Attribute, Graph, Node, NodeId};
use std::cell::RefCell;

#[derive(Default, Debug)]
pub(super) struct FilterCache(RefCell<Vec<Entry>>);

#[derive(Debug)]
struct Entry {
    root: NodeId,
    inputs: Vec<(usize, Node)>,
    weights: Attribute,
}

impl Entry {
    fn valid(&self, graph: &Graph) -> bool {
        self.inputs.iter().all(|(index, source)| {
            graph.nodes.get(*index).is_some_and(|node| {
                node.id == source.id
                    && node.inputs == source.inputs
                    && node.attributes == source.attributes
                    && node.outputs == source.outputs
                    && (!node.attribute() || node.field_name() == source.field_name())
                    && node.kind == source.kind
            })
        })
    }
}

impl FilterCache {
    pub fn get(&self, graph: &Graph, root: NodeId) -> Option<Attribute> {
        let entries = self.0.borrow();
        let entry = entries.iter().find(|e| e.root == root)?;
        entry.valid(graph).then(|| entry.weights.clone())
    }

    pub fn store(&self, graph: &Graph, root: NodeId, weights: &Attribute) {
        let dependencies = graph.dependencies(Some(root));
        let inputs = graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| dependencies.contains(&n.id))
            .map(|(i, n)| (i, n.clone()))
            .collect();
        let mut entries = self.0.borrow_mut();
        entries.retain(|e| e.root != root);
        // Keep only recent filter roots, never an intermediate per operation.
        if entries.len() == 8 {
            entries.remove(0);
        }
        entries.push(Entry {
            root,
            inputs,
            weights: weights.clone(),
        });
    }

    pub fn clear(&mut self) {
        self.0.get_mut().clear();
    }
}

// History snapshots and project comparisons are purely graph state.
impl Clone for Graph {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            next_id: self.next_id,
            filters: FilterCache::default(),
            models: Default::default(),
        }
    }
}

impl PartialEq for Graph {
    fn eq(&self, other: &Self) -> bool {
        self.next_id == other.next_id && self.nodes == other.nodes
    }
}
