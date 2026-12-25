//! Evaluated weights are shared by the inspector, viewport and mask consumers.
//! Snapshot only dependencies. Attribute names affect joins. All large
//! buffers in Kind are Arc-backed.
use super::{Attribute, CurvePrimitive, Graph, Node, NodeId, Primitive, Spline};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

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
                    && node.branches == source.branches
                    && node.outputs == source.outputs
                    && node.embedded == source.embedded
                    && (!(node.attribute() || node.bone())
                        || node.field_name() == source.field_name())
                    && node.muted == source.muted
                    && node.kind == source.kind
            })
        })
    }
}

impl FilterCache {
    pub(crate) fn trim(&mut self, limit: u64) -> u64 {
        let entries = self.0.get_mut();
        let bytes = |e: &Entry| {
            e.weights
                .values()
                .map(|a| a.buffer_bytes() as u64)
                .sum::<u64>()
        };
        let mut used = entries.iter().map(bytes).sum::<u64>();
        while used > limit {
            used -= bytes(&entries.remove(0));
        }
        used
    }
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
        if graph.models.preview_incomplete() {
            return;
        }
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
        if graph.models.preview_incomplete() {
            return;
        }
        let mut entries = self.0.borrow_mut();
        let mut dependencies = graph.dependencies(Some(root));
        // A weighted parent can move when an unweighted child has IK.
        if graph
            .nodes
            .iter()
            .any(|n| n.bone() && dependencies.contains(&n.id))
        {
            for ik in graph.nodes.iter().filter(|n| n.ik()) {
                for owner in graph.constraint_owners(ik.id) {
                    dependencies.extend(graph.dependencies(Some(owner.id)));
                }
            }
        }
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
    controls: RefCell<HashMap<(NodeId, Option<usize>), ControlCage>>,
    generated: RefCell<HashMap<NodeId, GeneratedSpline>>,
}

#[derive(Debug)]
struct ControlCage {
    source: Weak<Spline>,
    shape: Primitive,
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

    pub fn controls(&self, id: NodeId, slot: Option<usize>, s: &Arc<Spline>) -> Primitive {
        let mut entries = self.controls.borrow_mut();
        if let Some(cage) = entries.get_mut(&(id, slot)) {
            // Arc::make_mut detaches weak references, even for an otherwise
            // unique spline. An unchanged allocation can skip the point scan.
            if cage.source.as_ptr() == Arc::as_ptr(s) {
                return cage.shape.clone();
            }
            if let Primitive::Obj(Some(data)) = &mut cage.shape
                && data.positions.len() == s.points.len()
            {
                // The cage is a chain of loose edges determined by count alone.
                if !data
                    .positions
                    .iter()
                    .copied()
                    .eq(s.points.iter().map(|p| p.position))
                {
                    for (dst, p) in Arc::make_mut(data).positions.iter_mut().zip(&s.points) {
                        *dst = p.position;
                    }
                }
                cage.source = Arc::downgrade(s);
                return cage.shape.clone();
            }
        }
        let shape = s.controls();
        entries.insert(
            (id, slot),
            ControlCage {
                source: Arc::downgrade(s),
                shape: shape.clone(),
            },
        );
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
            containers: self.containers.clone(),
            nodes: self.nodes.clone(),
            timeline: self.timeline,
            next_id: self.next_id,
            filters: FilterCache::default(),
            splines: Default::default(),
            models: Default::default(),
            parameter_cache: Default::default(),
        }
    }
}

impl PartialEq for Graph {
    fn eq(&self, other: &Self) -> bool {
        self.next_id == other.next_id && self.same_animation_state(other)
    }
}
