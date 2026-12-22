use super::*;

// A group may carry a transformed or joined version of the same field.
// Keep both its incoming wire and the chosen member stable across renames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WeightField {
    pub wire: NodeId,
    pub member: NodeId,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoneDeform {
    pub pairs: BTreeMap<NodeId, WeightField>,
    #[serde(default)]
    pub preserve_volume: bool,
}

impl BoneDeform {
    pub(super) fn valid(&self, node: &Node, next: NodeId) -> bool {
        self.pairs.iter().all(|(bone, field)| {
            node.inputs[1..].contains(&Some(*bone))
                && node.attributes.contains(&field.wire)
                && (1..next).contains(&field.member)
        })
    }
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

    pub(super) fn valid_bone_inputs(&self) -> bool {
        self.inputs.len() >= 2
            && self.inputs.last() == Some(&None)
            && self.inputs[1..self.inputs.len() - 1]
                .iter()
                .all(Option::is_some)
    }

    pub fn bones(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.inputs.iter().skip(1).flatten().copied()
    }

    pub(super) fn prune_pairs(&mut self) {
        if let Kind::BoneDeform(settings) = &mut self.kind {
            settings.pairs.retain(|bone, field| {
                self.inputs[1..].contains(&Some(*bone)) && self.attributes.contains(&field.wire)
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
        let Some(node) = self.get(id).filter(|n| n.bone_deform()) else {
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
        let matches: Vec<_> = node
            .bones()
            .filter_map(|bone| {
                Some((
                    bone,
                    fields
                        .get(self.get(bone)?.name.as_str())
                        .copied()
                        .flatten()?,
                ))
            })
            .collect();
        if let Kind::BoneDeform(settings) = &mut self.get_mut(id).unwrap().kind {
            settings.pairs.extend(matches);
        }
    }

    pub(super) fn remap_pairs(&mut self, id: NodeId, remap: &HashMap<NodeId, NodeId>) {
        let node = self.get(id).unwrap();
        let fields = self.weight_fields(node);
        let Kind::BoneDeform(settings) = &mut self.get_mut(id).unwrap().kind else {
            return;
        };
        let copied = |id| remap.get(&id).copied().unwrap_or(id);
        settings.pairs = std::mem::take(&mut settings.pairs)
            .into_iter()
            .map(|(bone, mut field)| {
                field.wire = copied(field.wire);
                let candidate = WeightField {
                    wire: field.wire,
                    member: copied(field.member),
                };
                if fields.contains(&candidate) {
                    field = candidate;
                }
                (copied(bone), field)
            })
            .collect();
    }

    fn skin_weights(&self, mesh: NodeId, field: WeightField) -> Result<Attribute, &'static str> {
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
            return Err("Use scalar vertex attributes for bone weights.");
        }
        Ok(if data.needs_projection() {
            data.projected(&self.evaluate_node(source), source)
        } else {
            data
        })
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
            match self.skin_weights(mesh, field) {
                Ok(weights) => {
                    let (rest, pose) = self.bone_frames(bone, preview, &mut frames);
                    let transform = crate::modeling::BonePose::new(rest, pose);
                    influences.push((transform, weights));
                }
                Err(message) => warning = Some(message),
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
