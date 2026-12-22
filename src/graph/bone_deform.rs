use super::*;
use crate::modeling::{BoneInfluence, BonePose};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoneDeform {
    pub pairs: BTreeMap<NodeId, WeightField>,
    #[serde(default)]
    pub mix: TargetMix,
    #[serde(default)]
    pub preserve_volume: bool,
}

impl Node {
    pub fn bone_deform(&self) -> bool {
        matches!(self.kind, Kind::BoneDeform(_))
    }

    pub fn automatic_weights(&self) -> bool {
        matches!(self.kind, Kind::AutomaticWeights)
    }

    pub fn bone_group(&self) -> bool {
        self.bone_deform() || self.automatic_weights()
    }

    pub fn bones(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.inputs.iter().skip(1).flatten().copied()
    }
}

impl Graph {
    pub(super) fn add_rig_node(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let mesh = selected
            .iter()
            .copied()
            .find(|&id| self.get(id).is_some_and(Node::mesh) && !self.is_curve(id))
            .or_else(|| {
                selected
                    .iter()
                    .filter(|&&id| self.weight_input(id))
                    .find_map(|&id| self.attribute_mesh(id))
            });
        let deform = matches!(kind, Kind::BoneDeform(_));
        let id = self.add_branch(kind, vec![mesh], usize::from(deform), 0);
        for &source in selected {
            if self.get(source).is_some_and(Node::bone) {
                self.connect(source, id, 1);
            } else if deform && self.weight_input(source) {
                self.connect(source, id, 2);
                // Adding Bone Deform after Automatic Weights reuses the rig.
                if let Some(weights) = self.get(source).filter(|n| n.automatic_weights()) {
                    for bone in weights.bones().collect::<Vec<_>>() {
                        self.connect(bone, id, 1);
                    }
                }
            }
        }
        id
    }

    pub(super) fn apply_bones(
        &self,
        node: &Node,
        parts: &mut [Part],
        preview: &[(NodeId, Transform)],
    ) {
        let Kind::BoneDeform(settings) = &node.kind else {
            return;
        };
        let Some(mesh) = node.inputs[0] else { return };
        let mut influences = Vec::new();
        let mut warning = None;
        let mut frames = HashMap::new();
        for (&bone, &field) in &settings.pairs {
            let strength = settings.mix.effective_weight(bone, 1.);
            // Keep the mask in the normalization total, even for a muted bone.
            match self.vertex_weights(mesh, field) {
                Ok(weights) => {
                    let pose = if strength == 0. {
                        BonePose::IDENTITY
                    } else {
                        let (rest, pose) = self.bone_frames(bone, preview, &mut frames);
                        BonePose::new(rest, pose)
                    };
                    influences.push(BoneInfluence {
                        pose,
                        weights,
                        strength,
                    });
                }
                Err(message) if strength > 0. => warning = Some(message),
                Err(_) => {}
            }
        }
        self.models.skin(
            node.id,
            parts,
            influences,
            warning,
            settings.preserve_volume,
        );
    }

    pub(super) fn automatic_field(
        &self,
        node: &Node,
        member: NodeId,
    ) -> Result<Attribute, &'static str> {
        if let Some(field) = self.filters.get_member(self, node.id, member) {
            return Ok(field);
        }
        let mesh = node.inputs[0].ok_or("Connect a mesh to Automatic Weights.")?;
        let mut frames = HashMap::new();
        let segments = node
            .bones()
            .map(|bone| {
                let (rest, _) = self.bone_frames(bone, &[], &mut frames);
                let segment = [Vec3::ZERO, Vec3::Y].map(|p| rest.matrix.transform_point3(p));
                (bone, segment)
            })
            .collect();
        let fields = self
            .models
            .automatic_weights(node.id, self.evaluate_node(mesh), segments)?;
        let result = fields
            .get(&member)
            .cloned()
            .ok_or("The bone is missing from Automatic Weights.")?;
        self.filters.store_fields(self, node.id, fields);
        Ok(result)
    }

    // Visit each ancestor once, including unpaired parents. The rest frame
    // only depends on the pivots, independent of poses and display meshes.
    fn bone_frames(
        &self,
        id: NodeId,
        preview: &[(NodeId, Transform)],
        frames: &mut HashMap<NodeId, (BoneSpace, BoneSpace)>,
    ) -> (BoneSpace, BoneSpace) {
        let mut chain = Vec::new();
        let mut cursor = Some(id);
        let mut parent = (BoneSpace::default(), BoneSpace::default());
        while let Some(bone) = cursor {
            if let Some(&known) = frames.get(&bone) {
                parent = known;
                break;
            }
            let node = self.get(bone).unwrap();
            let Kind::Bone(t) = node.kind else {
                unreachable!()
            };
            let t = preview
                .iter()
                .find(|(target, _)| *target == bone)
                .map_or(t, |&(_, t)| t);
            chain.push((bone, t));
            cursor = node.inputs[0];
        }
        for (bone, t) in chain.into_iter().rev() {
            let rest = Transform {
                pivot: t.pivot,
                pivot_rotation: t.pivot_rotation,
                ..Default::default()
            };
            parent = (parent.0.child(rest), parent.1.child(t));
            frames.insert(bone, parent);
        }
        parent
    }
}
