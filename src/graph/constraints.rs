//! A stack is a first-class graph connection. Slot zero is the previous
//! constraint, slot one is the pose target and IK uses slot two for a pole.
//! Owners consume a stack on their third socket, keeping their authored transform.
use super::*;
mod bake;
pub(crate) use bake::BakePlan;
mod ik;
pub(super) use ik::PoseContext;
pub(crate) use ik::SnapMode;

#[derive(Clone, Copy)]
pub(super) enum OrientationSource<'a> {
    Fixed(Quat),
    Pose(&'a Node),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstraintKind {
    Ik,
    ChildOf,
    CopyLocation,
    CopyRotation,
    CopyScale,
    CopyTransforms,
    LimitLocation,
    LimitRotation,
    LimitScale,
    DampedTrack,
    LimitDistance,
}

impl ConstraintKind {
    pub(crate) const ALL: [Self; 11] = [
        Self::Ik,
        Self::ChildOf,
        Self::CopyLocation,
        Self::CopyRotation,
        Self::CopyScale,
        Self::CopyTransforms,
        Self::LimitLocation,
        Self::LimitRotation,
        Self::LimitScale,
        Self::DampedTrack,
        Self::LimitDistance,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Ik => "Inverse Kinematics",
            Self::ChildOf => "Child Of",
            Self::CopyLocation => "Copy Location",
            Self::CopyRotation => "Copy Rotation",
            Self::CopyScale => "Copy Scale",
            Self::CopyTransforms => "Copy Transforms",
            Self::LimitLocation => "Limit Location",
            Self::LimitRotation => "Limit Rotation",
            Self::LimitScale => "Limit Scale",
            Self::DampedTrack => "Damped Track",
            Self::LimitDistance => "Limit Distance",
        }
    }

    pub(crate) fn limit(self) -> bool {
        matches!(
            self,
            Self::LimitLocation | Self::LimitRotation | Self::LimitScale
        )
    }

    pub(crate) fn copy_channels(self) -> bool {
        matches!(
            self,
            Self::CopyLocation | Self::CopyRotation | Self::CopyScale | Self::CopyTransforms
        )
    }

    pub(super) fn inputs(self) -> usize {
        if self == Self::Ik {
            3
        } else if self.limit() {
            1
        } else {
            2
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TrackAxis {
    X,
    Y,
    Z,
    NegativeX,
    NegativeY,
    NegativeZ,
}

impl TrackAxis {
    pub(crate) const ALL: [Self; 6] = [
        Self::X,
        Self::Y,
        Self::Z,
        Self::NegativeX,
        Self::NegativeY,
        Self::NegativeZ,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::X => "+X",
            Self::Y => "+Y",
            Self::Z => "+Z",
            Self::NegativeX => "−X",
            Self::NegativeY => "−Y",
            Self::NegativeZ => "−Z",
        }
    }

    fn direction(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
            Self::NegativeX => -Vec3::X,
            Self::NegativeY => -Vec3::Y,
            Self::NegativeZ => -Vec3::Z,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ParentInverse {
    matrix: Mat4,
    rotation: Quat,
    scale: Vec3,
}

impl ParentInverse {
    fn valid(self) -> bool {
        self.matrix.is_finite() && self.rotation.is_normalized() && self.scale.is_finite()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    pub kind: ConstraintKind,
    pub influence: f32,
    pub axes: [bool; 3],
    pub local: bool,
    pub offset: bool,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub track: TrackAxis,
    pub distance: f32,
    #[serde(default, skip_serializing_if = "ik::Settings::is_default")]
    pub(crate) ik: ik::Settings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) inverse: Option<ParentInverse>,
}

impl Constraint {
    pub(crate) fn new(kind: ConstraintKind) -> Self {
        let (min, max) = match kind {
            ConstraintKind::LimitScale => (0., 1.),
            ConstraintKind::LimitRotation => (-90., 90.),
            _ => (-1., 1.),
        };
        Self {
            kind,
            influence: 1.,
            axes: [true; 3],
            local: false,
            offset: false,
            min: [min; 3],
            max: [max; 3],
            track: TrackAxis::Y,
            distance: 1.,
            ik: Default::default(),
            inverse: None,
        }
    }

    pub(super) fn valid(self) -> bool {
        (0.0..=1.).contains(&self.influence)
            && (0.0..=f32::MAX).contains(&self.distance)
            && self.ik.valid()
            && self.min.iter().chain(&self.max).all(|x| x.is_finite())
            && self
                .inverse
                .is_none_or(|inverse| self.kind == ConstraintKind::ChildOf && inverse.valid())
    }
}

impl Node {
    pub(crate) fn pose_node(&self) -> bool {
        matches!(self.kind, Kind::Bone(_) | Kind::Transform(_))
    }

    pub(crate) fn constraint(&self) -> bool {
        matches!(self.kind, Kind::Constraint(_))
    }

    pub(crate) fn constraint_input(&self, slot: usize) -> bool {
        (self.pose_node() && slot == 2) || (self.constraint() && slot == 0)
    }

    pub(crate) fn constraint_stack(&self) -> Option<NodeId> {
        if self.pose_node() {
            self.inputs.get(2).copied().flatten()
        } else {
            None
        }
    }

    pub(super) fn accepts_constraint_link(&self, slot: usize, source: &Node) -> bool {
        if self.constraint_input(slot) {
            source.constraint()
        } else {
            self.constraint()
                && slot > 0
                && slot < self.inputs.len()
                && source.pose_node()
                && !self
                    .inputs
                    .iter()
                    .enumerate()
                    .any(|(i, id)| i != slot && *id == Some(source.id))
        }
    }
}

impl Graph {
    pub(super) fn add_constraint(&mut self, settings: Constraint, selected: &[NodeId]) -> NodeId {
        let mut poses = selected
            .iter()
            .rev()
            .filter_map(|&id| self.get(id))
            .filter(|n| n.pose_node());
        let owner = poses
            .next()
            .filter(|n| settings.kind != ConstraintKind::Ik || n.bone());
        let mut target = poses.next().map(|n| n.id);
        let pole = if settings.kind == ConstraintKind::Ik {
            // Selection order is target, optional pole, then the end bone.
            if owner.is_none() {
                target = selected
                    .last()
                    .copied()
                    .filter(|&id| self.get(id).is_some_and(Node::pose_node));
                None
            } else {
                poses.next().and_then(|n| target.replace(n.id))
            }
        } else {
            None
        };
        let previous = owner.and_then(Node::constraint_stack).or_else(|| {
            selected
                .iter()
                .rev()
                .copied()
                .find(|&id| self.get(id).is_some_and(Node::constraint))
        });
        let anchor = previous.and_then(|id| self.get(id)).or(owner);
        let mut pos = anchor.map_or([0., 0.], |n| {
            [n.position[0] + COLUMN_STEP, n.position[1] - ROW_STEP]
        });
        let owner = owner.map(|n| n.id);
        while self
            .nodes
            .iter()
            .any(|n| (n.position[0] - pos[0]).abs() < 200. && (n.position[1] - pos[1]).abs() < 60.)
        {
            pos[0] += COLUMN_STEP;
        }
        let id = self.add_node(Kind::Constraint(settings), None, None);
        self.get_mut(id).unwrap().position = pos;
        if let Some(owner) = owner {
            self.connect(id, owner, 2);
        }
        if let Some(previous) = previous {
            self.connect(previous, id, 0);
        }
        if let Some(target) = target
            && !settings.kind.limit()
        {
            self.connect(target, id, 1);
        }
        if let Some(pole) = pole {
            self.connect(pole, id, 2);
        }
        id
    }
}

// A target's authored channels stay available for local copies. The world
// frame describes the bone head or the Transform's pivot, never a mesh center.
#[derive(Clone, Copy)]
struct Pose {
    channels: Transform,
    world: BoneSpace,
    scale: Vec3,
}

#[derive(Clone, Copy)]
struct Space {
    parent: Option<BoneSpace>,
    input: Quat,
}

fn degrees(rotation: Quat) -> [f32; 3] {
    let (x, y, z) = rotation.normalize().to_euler(EulerRot::XYZ);
    [x, y, z].map(f32::to_degrees)
}

impl Space {
    fn from_source(
        owner: &Node,
        basis: OrientationSource<'_>,
        poses: &HashMap<NodeId, Pose>,
    ) -> Self {
        match basis {
            OrientationSource::Fixed(q) => Self {
                parent: owner.bone().then(BoneSpace::default),
                input: q,
            },
            OrientationSource::Pose(parent) => {
                let world = poses[&parent.id].world;
                Self {
                    parent: owner.bone().then_some(world),
                    input: world.rotation,
                }
            }
        }
    }

    fn pose(self, t: Transform) -> Pose {
        if let Some(parent) = self.parent {
            let world = parent.child(t);
            Pose {
                channels: t,
                world,
                scale: self.scale_basis(t) * Vec3::from(t.scale),
            }
        } else {
            let basis = t.orientation.basis(self.input);
            let mut world = BoneSpace::default();
            world.rotation = (t.world_rotation(basis) * self.input).normalize();
            let origin = Vec3::from(t.pivot) + basis * Vec3::from(t.translation);
            world.matrix =
                Mat4::from_scale_rotation_translation(t.scale.into(), world.rotation, origin);
            Pose {
                channels: t,
                world,
                scale: t.scale.into(),
            }
        }
    }

    fn scale_basis(self, t: Transform) -> Vec3 {
        let Some(parent) = self.parent else {
            return Vec3::ONE;
        };
        let rotation = t.pivot_rotation() * t.rotation();
        Vec3::from_array(
            [Vec3::X, Vec3::Y, Vec3::Z]
                .map(|v| parent.matrix.transform_vector3(rotation * v).length()),
        )
    }

    fn translation_delta(self, t: Transform, world: Vec3) -> Vec3 {
        if let Some(parent) = self.parent {
            t.orientation.basis(t.pivot_rotation()).conjugate() * parent.local_vector(world)
        } else {
            t.orientation.basis(self.input).conjugate() * world
        }
    }

    fn local_rotation(self, t: Transform, world: Quat) -> Quat {
        if let Some(parent) = self.parent {
            (parent.rotation * t.pivot_rotation()).conjugate() * world
        } else {
            let axes = t.orientation.basis(self.input) * t.pivot_rotation();
            axes.conjugate() * world * self.input.conjugate() * axes
        }
    }
}

impl Constraint {
    fn mix(&self, a: Vec3, b: Vec3) -> Vec3 {
        let mut result = a;
        for i in 0..3 {
            if self.axes[i] {
                result[i] = a[i] * (1. - self.influence) + b[i] * self.influence;
            }
        }
        result
    }

    fn apply(&self, t: &mut Transform, space: Space, target: Option<Pose>) {
        use ConstraintKind::*;
        let w = self.influence;
        if w == 0. || self.kind == Ik {
            return;
        }
        if self.kind.limit() {
            let field = match self.kind {
                LimitLocation => &mut t.translation,
                LimitRotation => &mut t.rotation,
                LimitScale => &mut t.scale,
                _ => unreachable!(),
            };
            // Animated endpoints may cross. Keep both authored values valid.
            let (a, b) = (Vec3::from(self.min), Vec3::from(self.max));
            let original = Vec3::from(*field);
            *field = self
                .mix(original, original.clamp(a.min(b), a.max(b)))
                .into();
            return;
        }
        let Some(target) = target else { return };
        let current = space.pose(*t);
        let location = current.world.matrix.w_axis.truncate();
        let other = target.world.matrix.w_axis.truncate();
        let delta = other - location;
        if self.kind == ChildOf {
            // Rebase the incoming pivot through the stored parent frame.
            // Keep rotation separate from scale, as for normal bone parenting.
            let mut parent = target.world;
            let mut scale = target.scale;
            if let Some(inverse) = self.inverse {
                parent.matrix *= inverse.matrix;
                parent.rotation = (parent.rotation * inverse.rotation).normalize();
                scale *= inverse.scale;
            }
            let shift = parent.matrix.transform_point3(location) - location;
            t.translation =
                (Vec3::from(t.translation) + w * space.translation_delta(*t, shift)).into();
            let turn = Quat::IDENTITY.slerp(parent.rotation, w);
            t.rotation = degrees(space.local_rotation(*t, turn * current.world.rotation));
            t.scale = (Vec3::from(t.scale) * Vec3::ONE.lerp(scale, w)).into();
            return;
        }
        if self.kind == LimitDistance {
            let length = delta.length();
            if length > self.distance && length.is_finite() {
                let shift =
                    space.translation_delta(*t, delta * ((length - self.distance) / length));
                t.translation = (Vec3::from(t.translation) + w * shift).into();
            }
            return;
        }
        if self.kind == DampedTrack {
            // Aim in the parent's unscaled coordinate system to handle
            // nonuniformly scaled chains without adding twist.
            let axis = self.track.direction();
            let (from, direction) = match space.parent {
                Some(parent) => (
                    t.pivot_rotation() * t.rotation() * axis,
                    parent.local_vector(delta),
                ),
                None => (current.world.rotation * axis, delta),
            };
            if let Some(to) = direction.try_normalize() {
                let swing = Quat::IDENTITY.slerp(Quat::from_rotation_arc(from.normalize(), to), w);
                let world = space
                    .parent
                    .map_or(swing, |p| p.rotation * swing * p.rotation.conjugate());
                t.rotation = degrees(space.local_rotation(*t, world * current.world.rotation));
            }
            return;
        }
        if matches!(self.kind, CopyLocation | CopyTransforms) {
            let original = Vec3::from(t.translation);
            t.translation = if self.local {
                let value = Vec3::from(target.channels.translation);
                self.mix(original, if self.offset { original + value } else { value })
            } else {
                let value = if self.offset { location + other } else { other };
                original + space.translation_delta(*t, self.mix(location, value) - location)
            }
            .into();
        }
        if matches!(self.kind, CopyRotation | CopyTransforms) {
            if self.local {
                let original = Vec3::from(t.rotation);
                let value = Vec3::from(target.channels.rotation);
                t.rotation = self
                    .mix(original, if self.offset { original + value } else { value })
                    .into();
            } else if self.axes.contains(&true) {
                let from = current.world.rotation;
                let mut to = target.world.rotation;
                if self.offset {
                    to = (to * from).normalize();
                }
                if !self.axes.iter().all(|enabled| *enabled) {
                    let mut angles = degrees(from);
                    for (i, angle) in degrees(to).into_iter().enumerate() {
                        if self.axes[i] {
                            angles[i] = angle;
                        }
                    }
                    to = Transform::angles(angles);
                }
                t.rotation = degrees(space.local_rotation(*t, from.slerp(to, w)));
            }
        }
        if matches!(self.kind, CopyScale | CopyTransforms) {
            let original = Vec3::from(t.scale);
            let mut value = if self.local {
                Vec3::from(target.channels.scale)
            } else {
                target.scale
            };
            if self.offset {
                value *= original;
            } else if !self.local {
                let factor = space.scale_basis(*t);
                for i in 0..3 {
                    value[i] = if factor[i] > 1e-8 {
                        value[i] / factor[i]
                    } else {
                        original[i]
                    };
                }
            }
            t.scale = self.mix(original, value).into();
        }
    }
}

impl Node {
    fn preview_pose(&self, preview: &[(NodeId, Transform)]) -> Transform {
        let (Kind::Bone(t) | Kind::Transform(t)) = self.kind else {
            unreachable!()
        };
        preview
            .iter()
            .find(|(id, _)| *id == self.id)
            .map_or(t, |(_, value)| *value)
    }
}

impl Graph {
    pub(crate) fn constraint_owners(&self, constraint: NodeId) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |n| {
            n.constraint_stack().is_some()
                && self
                    .stack_nodes(n.constraint_stack())
                    .iter()
                    .any(|c| c.id == constraint)
        })
    }

    pub(crate) fn stack_nodes(&self, mut head: Option<NodeId>) -> Vec<&Node> {
        let mut stack = Vec::new();
        while let Some(node) = head.and_then(|id| self.get(id)) {
            if !node.constraint() || stack.len() >= self.nodes.len() {
                break;
            }
            stack.push(node);
            head = node.inputs[0];
        }
        stack.reverse();
        stack
    }

    // Only traverse poses and targets in the requested stack. The graph
    // enforces acyclic links. Use a work list so deep rigs don't recurse.
    pub(crate) fn posed_transform(
        &self,
        node: &Node,
        preview: &[(NodeId, Transform)],
    ) -> Transform {
        PoseContext::new(preview, Some(node.id)).transform(self, node)
    }

    pub(crate) fn parent_inverse(&self, id: NodeId) -> Option<ParentInverse> {
        let target = self.get(id).filter(|n| n.pose_node())?;
        let context = PoseContext::new(&[], Some(id));
        let pose = self.forward_pose(target, &[], context.overrides(self), &mut HashMap::new());
        if pose.world.matrix.determinant().abs() < 1e-12 {
            return None;
        }
        let inverse = ParentInverse {
            matrix: pose.world.matrix.inverse(),
            rotation: pose.world.rotation.conjugate(),
            scale: pose.scale.recip(),
        };
        inverse.valid().then_some(inverse)
    }

    fn pose_source(&self, owner: &Node) -> OrientationSource<'_> {
        if owner.bone() {
            owner.inputs[0].and_then(|id| self.get(id)).map_or(
                OrientationSource::Fixed(Quat::IDENTITY),
                OrientationSource::Pose,
            )
        } else {
            self.orientation_source(owner)
        }
    }

    fn forward_pose(
        &self,
        node: &Node,
        preview: &[(NodeId, Transform)],
        overrides: &HashMap<NodeId, Transform>,
        solved: &mut HashMap<NodeId, Pose>,
    ) -> Pose {
        let mut pending = vec![(node, None)];
        while let Some((owner, resolved)) = pending.pop() {
            if solved.contains_key(&owner.id) {
                continue;
            }
            let Some((basis, stack)) = resolved else {
                let stack = self.stack_nodes(owner.constraint_stack());
                let basis = self.pose_source(owner);
                let resume = pending.len();
                if let OrientationSource::Pose(input) = basis {
                    pending.push((input, None));
                }
                for c in &stack {
                    if !c.muted
                        && !c.ik()
                        && let Some(target) = c
                            .inputs
                            .get(1)
                            .copied()
                            .flatten()
                            .and_then(|id| self.get(id))
                    {
                        pending.push((target, None));
                    }
                }
                pending.insert(resume, (owner, Some((basis, stack))));
                continue;
            };
            let space = Space::from_source(owner, basis, solved);
            let mut t = owner.preview_pose(preview);
            for c in stack {
                if c.muted || c.ik() {
                    continue;
                }
                let Kind::Constraint(settings) = c.kind else {
                    continue;
                };
                let target = c
                    .inputs
                    .get(1)
                    .copied()
                    .flatten()
                    .and_then(|id| solved.get(&id))
                    .copied();
                let mut next = t;
                settings.apply(&mut next, space, target);
                if next
                    .translation
                    .iter()
                    .chain(&next.rotation)
                    .chain(&next.scale)
                    .all(|v| v.is_finite())
                {
                    t = next;
                }
            }
            solved.insert(
                owner.id,
                space.pose(overrides.get(&owner.id).copied().unwrap_or(t)),
            );
        }
        solved[&node.id]
    }
}
