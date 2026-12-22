use super::*;
use std::sync::OnceLock;

// A bone's rest frame is relative to its parent. Keep a separate rotation
// so nonuniform parent scales don't skew the gizmo axes.
#[derive(Clone, Copy, Default)]
pub struct BoneSpace {
    pub matrix: Mat4,
    pub rotation: Quat,
    flattened: bool,
}

impl BoneSpace {
    pub fn child(self, t: Transform) -> Self {
        let rest = t.pivot_rotation();
        let offset = t.orientation.basis(rest) * Vec3::from(t.translation);
        let local = Mat4::from_scale_rotation_translation(
            t.scale.into(),
            rest * t.rotation(),
            Vec3::from(t.pivot) + offset,
        );
        Self {
            matrix: self.matrix * local,
            rotation: (self.rotation * rest * t.rotation()).normalize(),
            flattened: self.flattened || t.scale.contains(&0.),
        }
    }

    pub fn local_vector(self, world: Vec3) -> Vec3 {
        if self.flattened || self.matrix.determinant().abs() < 1e-12 {
            self.rotation.conjugate() * world
        } else {
            self.matrix.inverse().transform_vector3(world)
        }
    }
}

impl Graph {
    pub(super) fn restore_display(&mut self, previous: Option<NodeId>) {
        if let Some(id) = previous
            && !self
                .nodes
                .iter()
                .flat_map(Node::geometry_sources)
                .any(|source| source == id)
            && let Some(display) = self.get_mut(id)
        {
            display.visible = true;
        }
    }

    pub fn selected_ancestor(&self, node: &Node, selected: &[NodeId]) -> bool {
        let mut parent = node.inputs[0];
        while let Some(id) = parent {
            if selected.contains(&id) {
                return true;
            }
            parent = self.get(id).and_then(|n| n.inputs[0]);
        }
        false
    }

    pub(super) fn add_bone(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let parent = selected
            .iter()
            .rev()
            .copied()
            .find(|&id| self.get(id).is_some_and(Node::bone));
        let display = selected
            .iter()
            .rev()
            .copied()
            .find(|&id| self.get(id).is_some_and(Node::mesh) && !self.is_curve(id));
        self.add_branch(kind, vec![parent, display], 2, 1)
    }

    pub fn bone_space(
        &self,
        mut bone: Option<NodeId>,
        preview: &[(NodeId, Transform)],
    ) -> BoneSpace {
        let mut chain = Vec::new();
        while let Some(node) = bone.and_then(|id| self.get(id)) {
            let Kind::Bone(t) = node.kind else { break };
            let transform = preview
                .iter()
                .find(|(id, _)| *id == node.id)
                .map_or(t, |(_, t)| *t);
            chain.push(transform);
            bone = node.inputs[0];
        }
        chain
            .into_iter()
            .rev()
            .fold(BoneSpace::default(), BoneSpace::child)
    }

    pub(super) fn append_bone(&self, node: &Node, scene: &mut Scene, evaluation: Evaluation<'_>) {
        let preview = match evaluation {
            Evaluation::Full(p) => p,
            Evaluation::Topology => &[],
        };
        let world = self.bone_space(Some(node.id), preview);
        let start = scene.parts.len();
        if let Some(display) = node.inputs[1] {
            self.append(display, scene, evaluation);
        }
        if scene.parts.len() == start {
            let material = Material {
                color: [150, 195, 234],
                smooth: false,
                ..Default::default()
            };
            scene.parts.push(Part::new(
                node.id,
                node.id,
                vec![],
                default_shape(),
                material,
            ));
        }
        // Only this bone owns the displayed geometry. A parent contributes
        // its frame, never its mesh, even when both bones are visible.
        for part in &mut scene.parts[start..] {
            part.owner = node.id;
            part.set_model(world.matrix * part.model, world.flattened);
            part.orientation = (world.rotation * part.orientation).normalize();
        }
    }
}

fn default_shape() -> Primitive {
    static SHAPE: OnceLock<Primitive> = OnceLock::new();
    SHAPE
        .get_or_init(|| {
            let points = vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [-0.12, 0.16, -0.12],
                [0.12, 0.16, -0.12],
                [0.12, 0.16, 0.12],
                [-0.12, 0.16, 0.12],
            ];
            let mut faces = Vec::with_capacity(8);
            for i in 0..4 {
                let (a, b) = (2 + i, 2 + (i + 1) % 4);
                faces.push(smallvec::smallvec![0, a, b]);
                faces.push(smallvec::smallvec![1, b, a]);
            }
            let mesh = crate::obj::ObjMesh::generated(points, faces, vec![], vec![], vec![])
                .expect("valid octahedral bone");
            Primitive::Obj(Some(Arc::new(mesh)))
        })
        .clone()
}
