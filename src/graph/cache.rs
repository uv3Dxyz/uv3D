//! Evaluated weights are shared by the inspector, viewport and mask consumers.
//! Snapshot only dependencies. Attribute names affect joins. All large
//! buffers in Kind are Arc-backed.
use super::{Attribute, CurvePrimitive, Graph, Node, NodeId, Primitive, Spline};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default, Debug)]
pub(super) struct FilterCache(RefCell<Vec<Entry>>);

#[derive(Debug)]
struct Entry {
    root: NodeId,
    inputs: Vec<(usize, Node)>,
    // A group shares one dependency snapshot across all of its fields.
    weights: HashMap<NodeId, Attribute>,
}

impl Entry {
    fn valid(&self, graph: &Graph) -> bool {
        self.inputs.iter().all(|(index, source)| {
            graph.nodes.get(*index).is_some_and(|node| {
                node.id == source.id
                    && node.inputs == source.inputs
                    && node.attributes == source.attributes
                    && node.outputs == source.outputs
                    && node.baked == source.baked
                    && (!(node.attribute() || node.bone())
                        || node.field_name() == source.field_name())
                    && node.kind == source.kind
            })
        })
    }
}

impl FilterCache {
    pub fn get(&self, graph: &Graph, root: NodeId) -> Option<Attribute> {
        self.get_member(graph, root, root)
    }

    pub fn get_member(&self, graph: &Graph, root: NodeId, member: NodeId) -> Option<Attribute> {
        let entries = self.0.borrow();
        let entry = entries.iter().find(|e| e.root == root)?;
        let weights = entry.weights.get(&member)?;
        entry.valid(graph).then(|| weights.clone())
    }

    pub fn store(&self, graph: &Graph, root: NodeId, weights: &Attribute) {
        self.store_member(graph, root, root, weights);
    }

    pub fn store_member(&self, graph: &Graph, root: NodeId, member: NodeId, weights: &Attribute) {
        let mut entries = self.0.borrow_mut();
        if let Some(entry) = entries.iter_mut().find(|e| e.root == root)
            && entry.valid(graph)
        {
            entry.weights.insert(member, weights.clone());
            return;
        }
        drop(entries);
        self.store_fields(graph, root, [(member, weights.clone())].into());
    }

    pub fn store_fields(&self, graph: &Graph, root: NodeId, weights: HashMap<NodeId, Attribute>) {
        let mut entries = self.0.borrow_mut();
        let dependencies = graph.dependencies(Some(root));
        let inputs = graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| dependencies.contains(&n.id))
            .map(|(i, n)| (i, n.clone()))
            .collect();
        entries.retain(|e| e.root != root);
        // Keep only recent filter roots, never an intermediate per operation.
        if entries.len() == 8 {
            entries.remove(0);
        }
        entries.push(Entry {
            root,
            inputs,
            weights,
        });
    }

    pub fn clear(&mut self) {
        self.0.get_mut().clear();
    }
}

// Avoid rebuilding loose-edge connectivity every time the viewport evaluates
// an unchanged curve. Each source and local slot shares a single control cage.
#[derive(Debug, Default)]
pub(super) struct SplineCache {
    controls: RefCell<HashMap<(NodeId, Option<usize>), Primitive>>,
    generated: RefCell<HashMap<NodeId, GeneratedSpline>>,
}

#[derive(Debug)]
struct GeneratedSpline {
    parameters: CurvePrimitive,
    spline: Arc<Spline>,
    shape: Primitive,
}

impl SplineCache {
    pub fn generated(&self, id: NodeId, parameters: CurvePrimitive) -> (Arc<Spline>, Primitive) {
        let mut entries = self.generated.borrow_mut();
        if let Some(entry) = entries.get(&id)
            && entry.parameters == parameters
        {
            return (entry.spline.clone(), entry.shape.clone());
        }
        let spline = Arc::new(parameters.spline());
        let shape = spline.controls();
        entries.insert(
            id,
            GeneratedSpline {
                parameters,
                spline: spline.clone(),
                shape: shape.clone(),
            },
        );
        (spline, shape)
    }

    pub fn controls(&self, id: NodeId, slot: Option<usize>, s: &Spline) -> Primitive {
        let mut entries = self.controls.borrow_mut();
        if let Some(shape @ Primitive::Obj(Some(data))) = entries.get(&(id, slot))
            && data
                .positions
                .iter()
                .copied()
                .eq(s.points.iter().map(|p| p.position))
        {
            return shape.clone();
        }
        let shape = s.controls();
        entries.insert((id, slot), shape.clone());
        shape
    }

    pub fn remove(&self, id: NodeId) {
        self.controls
            .borrow_mut()
            .retain(|(source, _), _| *source != id);
        self.generated.borrow_mut().remove(&id);
    }
}

// History snapshots and project comparisons are purely graph state.
impl Clone for Graph {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            next_id: self.next_id,
            filters: FilterCache::default(),
            splines: Default::default(),
            models: Default::default(),
        }
    }
}

impl PartialEq for Graph {
    fn eq(&self, other: &Self) -> bool {
        self.next_id == other.next_id && self.nodes == other.nodes
    }
}
