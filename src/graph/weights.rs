//! Vertex attribute bindings shared by Bone Deform and Blend Shape.
use super::*;
use std::collections::BTreeSet;

// A group may carry a transformed or joined version of the same field.
// Keep both its incoming wire and the chosen member stable across renames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WeightField {
    pub wire: NodeId,
    pub member: NodeId,
}

type Pairs = BTreeMap<NodeId, WeightField>;

/// Per-target overrides. Blend shapes start at zero and paired bones at one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetMix {
    // Target IDs keep weights stable when sockets compact or a mesh is renamed.
    pub weights: BTreeMap<NodeId, f32>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub muted: BTreeSet<NodeId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solo: Option<NodeId>,
}

impl TargetMix {
    pub fn enabled(&self, target: NodeId) -> bool {
        // Solo temporarily overrides mutes, preserving the previous mix.
        match self.solo {
            Some(id) => target == id,
            None => !self.muted.contains(&target),
        }
    }

    pub(super) fn effective_weight(&self, target: NodeId, default: f32) -> f32 {
        if self.enabled(target) {
            self.weight(target, default)
        } else {
            0.
        }
    }

    pub fn weight(&self, target: NodeId, default: f32) -> f32 {
        self.weights.get(&target).copied().unwrap_or(default)
    }

    pub(super) fn valid(&self, targets: &[Option<NodeId>]) -> bool {
        let connected = |id| targets.contains(&Some(id));
        self.weights
            .iter()
            .all(|(&id, w)| connected(id) && (0.0..=1.0).contains(w))
            && self.muted.iter().copied().all(connected)
            && self.solo.is_none_or(connected)
    }

    pub(super) fn retain_targets(&mut self, targets: &[Option<NodeId>]) {
        self.weights.retain(|id, _| targets.contains(&Some(*id)));
        self.muted.retain(|id| targets.contains(&Some(*id)));
        self.solo = self.solo.filter(|id| targets.contains(&Some(*id)));
    }

    pub(super) fn replace_target(&mut self, previous: NodeId, source: Option<NodeId>) {
        if let Some(w) = self.weights.remove(&previous)
            && let Some(id) = source
        {
            self.weights.insert(id, w);
        }
        if self.muted.remove(&previous)
            && let Some(id) = source
        {
            self.muted.insert(id);
        }
        if self.solo == Some(previous) {
            self.solo = source;
        }
    }

    // Pairings are remapped separately once all copied fields are available.
    pub(super) fn remap_targets(&mut self, remap: &HashMap<NodeId, NodeId>) {
        let copy = |id| remap.get(&id).copied().unwrap_or(id);
        self.weights = std::mem::take(&mut self.weights)
            .into_iter()
            .map(|(id, w)| (copy(id), w))
            .collect();
        self.muted = self.muted.iter().copied().map(copy).collect();
        self.solo = self.solo.map(copy);
    }
}

impl Kind {
    pub fn target_mix_mut(&mut self) -> Option<&mut TargetMix> {
        match self {
            Self::BoneDeform(s) => Some(&mut s.mix),
            Self::BlendShape(s) => Some(&mut s.mix),
            _ => None,
        }
    }

    pub fn weight_pairs(&self) -> Option<&Pairs> {
        match self {
            Self::BoneDeform(s) => Some(&s.pairs),
            Self::BlendShape(s) => Some(&s.pairs),
            _ => None,
        }
    }

    pub fn weight_pairs_mut(&mut self) -> Option<&mut Pairs> {
        match self {
            Self::BoneDeform(s) => Some(&mut s.pairs),
            Self::BlendShape(s) => Some(&mut s.pairs),
            _ => None,
        }
    }
}

impl Node {
    pub fn weight_group(&self) -> bool {
        self.kind.weight_pairs().is_some()
    }

    pub(super) fn valid_pairs(&self, next: NodeId) -> bool {
        self.kind.weight_pairs().is_some_and(|pairs| {
            pairs.iter().all(|(target, field)| {
                self.inputs[1..].contains(&Some(*target))
                    && self.attributes.contains(&field.wire)
                    && (1..next).contains(&field.member)
            })
        })
    }

    pub(super) fn prune_pairs(&mut self) {
        if let Some(pairs) = self.kind.weight_pairs_mut() {
            pairs.retain(|target, field| {
                self.inputs[1..].contains(&Some(*target)) && self.attributes.contains(&field.wire)
            });
        }
    }
}

impl Graph {
    pub(super) fn weight_input(&self, id: NodeId) -> bool {
        !self.is_curve(id)
            && !self.get(id).is_some_and(Node::bone)
            && (self.get(id).is_some_and(Node::attribute_output)
                || self.attribute_domain(id) == Some(Element::Vertex))
    }

    pub fn weight_fields(&self, node: &Node) -> Vec<WeightField> {
        let mut fields = Vec::new();
        for &wire in &node.attributes {
            if self.get(wire).is_some_and(Node::attribute_output) {
                for member in self.attribute_members(wire) {
                    if self.attribute_domain(member) == Some(Element::Vertex) {
                        fields.push(WeightField { wire, member });
                    }
                }
            } else if self.weight_input(wire) {
                fields.push(WeightField { wire, member: wire });
            }
        }
        fields
    }

    pub fn pair_by_name(&mut self, id: NodeId) {
        let Some(node) = self.get(id).filter(|n| n.weight_group()) else {
            return;
        };
        let mut fields = HashMap::new();
        for field in self.weight_fields(node) {
            // Duplicate names on different wires require an explicit choice.
            fields
                .entry(self.field_name(field.member))
                .and_modify(|f| *f = None)
                .or_insert(Some(field));
        }
        let matches: Vec<_> = node.inputs[1..]
            .iter()
            .flatten()
            .filter_map(|&target| {
                let name = &self.get(target)?.name;
                Some((target, fields.get(name.as_str()).copied().flatten()?))
            })
            .collect();
        if let Some(pairs) = self.get_mut(id).unwrap().kind.weight_pairs_mut() {
            pairs.extend(matches);
        }
    }

    pub(super) fn remap_pairs(&mut self, id: NodeId, remap: &HashMap<NodeId, NodeId>) {
        let node = self.get(id).unwrap();
        let fields = self.weight_fields(node);
        let Some(pairs) = self.get_mut(id).unwrap().kind.weight_pairs_mut() else {
            return;
        };
        let copied = |id| remap.get(&id).copied().unwrap_or(id);
        *pairs = std::mem::take(pairs)
            .into_iter()
            .map(|(target, mut field)| {
                field.wire = copied(field.wire);
                let candidate = WeightField {
                    wire: field.wire,
                    member: copied(field.member),
                };
                if fields.contains(&candidate) {
                    field = candidate;
                }
                (copied(target), field)
            })
            .collect();
    }

    pub(super) fn vertex_weights(
        &self,
        mesh: NodeId,
        field: WeightField,
    ) -> Result<Attribute, &'static str> {
        let (source, data) = if field.wire == field.member {
            let source = self
                .attribute_mesh(field.wire)
                .ok_or("Connect the vertex attribute to a mesh.")?;
            (source, self.evaluated_attribute(field.wire)?.into_owned())
        } else {
            (
                self.get(field.wire)
                    .and_then(Node::field_mesh)
                    .ok_or("Connect a mesh to the weight generator.")?,
                self.read_group_member(field.wire, field.member)?,
            )
        };
        if !self.same_topology(source, mesh) || data.domain != Element::Vertex {
            return Err("Use vertex attributes from the input mesh.");
        }
        if !data.data_type.scalar() {
            return Err("Weights require Boolean, Integer or Float vertex attributes.");
        }
        Ok(if data.needs_projection() {
            data.projected(&self.evaluate_node(source), source)
        } else {
            data
        })
    }
}
