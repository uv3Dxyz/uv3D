use super::*;
use crate::modeling::ShapeInput;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "StoredBlendShape")]
pub struct BlendShape {
    #[serde(flatten)]
    pub mix: TargetMix,
    pub pairs: BTreeMap<NodeId, WeightField>,
}

// Earlier .uv files stored just the slider values.
#[derive(Deserialize)]
struct StoredBlendShape {
    #[serde(default)]
    weights: BTreeMap<NodeId, f32>,
    #[serde(default)]
    pairs: BTreeMap<NodeId, WeightField>,
    #[serde(default)]
    muted: BTreeSet<NodeId>,
    #[serde(default)]
    solo: Option<NodeId>,
    #[serde(flatten)]
    legacy: BTreeMap<String, f32>,
}

impl TryFrom<StoredBlendShape> for BlendShape {
    type Error = &'static str;

    fn try_from(mut data: StoredBlendShape) -> Result<Self, Self::Error> {
        if !data.legacy.is_empty()
            && (!data.weights.is_empty()
                || !data.pairs.is_empty()
                || !data.muted.is_empty()
                || data.solo.is_some())
        {
            return Err("Mixed Blend Shape weight formats.");
        }
        for (key, weight) in data.legacy {
            let id = key.parse().map_err(|_| "Invalid Blend Shape target ID.")?;
            data.weights.insert(id, weight);
        }
        Ok(Self {
            mix: TargetMix {
                weights: data.weights,
                muted: data.muted,
                solo: data.solo,
            },
            pairs: data.pairs,
        })
    }
}

impl Graph {
    pub(super) fn add_blend_shape(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let mut seen = HashSet::new();
        let mut inputs: Vec<_> = selected
            .iter()
            .copied()
            .filter(|&id| {
                self.get(id).is_some_and(Node::mesh) && !self.is_curve(id) && seen.insert(id)
            })
            .map(Some)
            .collect();
        if inputs.is_empty() {
            inputs.push(
                selected
                    .iter()
                    .filter(|&&id| self.weight_input(id))
                    .find_map(|&id| self.attribute_mesh(id)),
            );
        }
        let base = inputs[0];
        let count = inputs.len();
        let id = self.add_branch(kind, inputs, count, 0);
        for &source in selected {
            // A selected target's own attributes belong to the target, not the base.
            if (Some(source) == base || !seen.contains(&source)) && self.weight_input(source) {
                self.connect(source, id, 2);
            }
        }
        id
    }

    pub(super) fn apply_shapes(&self, node: &Node, parts: &mut Vec<Part>, starts: &[usize]) {
        let Kind::BlendShape(settings) = &node.kind else {
            return;
        };
        let count = starts[1] - starts[0];
        let (base, targets) = parts.split_at_mut(count);
        // Resolve fields before borrowing the blend cache. A mask can be
        // evaluated through an upstream deformer, including another blend.
        let mut masks = HashMap::new();
        let shapes = node.inputs[1..]
            .iter()
            .zip(starts[1..].windows(2))
            .filter_map(|(&input, range)| {
                let id = input?;
                let weight = node.shape_weight(id);
                if weight == 0. {
                    return None;
                }
                let mask = settings
                    .pairs
                    .get(&id)
                    .map(|&field| {
                        masks
                            .entry(field)
                            .or_insert_with(|| {
                                let mesh =
                                    node.primary_input().ok_or("Connect the mesh to deform.")?;
                                self.vertex_weights(mesh, field)
                            })
                            .clone()
                    })
                    .transpose();
                let range = range[0] - starts[1]..range[1] - starts[1];
                Some(ShapeInput {
                    id,
                    weight,
                    parts: &targets[range],
                    mask,
                })
            })
            .collect::<Vec<_>>();
        self.models.blend_shape(node.id, base, shapes);
        parts.truncate(count);
    }
}
