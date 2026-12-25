//! Chain constraints run after ordinary pose constraints. The result belongs
//! to one evaluation (including its viewport preview), never to saved keys.
use super::*;
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Settings {
    pub chain_length: u32,
    pub iterations: u32,
    pub pole_angle: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            chain_length: 2,
            iterations: 32,
            pole_angle: 0.,
        }
    }
}

impl Settings {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn valid(self) -> bool {
        self.chain_length <= 256
            && (1..=128).contains(&self.iterations)
            && (-360000.0..=360000.).contains(&self.pole_angle)
    }
}

pub(in crate::graph) struct PoseContext<'a> {
    pub(in crate::graph) preview: &'a [(NodeId, Transform)],
    root: Option<NodeId>,
    ik: OnceCell<HashMap<NodeId, Transform>>,
}

impl<'a> PoseContext<'a> {
    pub(in crate::graph) fn new(preview: &'a [(NodeId, Transform)], root: Option<NodeId>) -> Self {
        Self {
            preview,
            root,
            ik: OnceCell::new(),
        }
    }

    pub(super) fn overrides(&self, graph: &Graph) -> &HashMap<NodeId, Transform> {
        self.ik
            .get_or_init(|| graph.solve_ik(self.root, self.preview))
    }

    pub(in crate::graph) fn transform(&self, graph: &Graph, node: &Node) -> Transform {
        if !node.bone() && node.constraint_stack().is_none() {
            return node.preview_pose(self.preview);
        }
        let ik = self.overrides(graph);
        if let Some(t) = ik.get(&node.id) {
            return *t;
        }
        if node.constraint_stack().is_none() {
            return node.preview_pose(self.preview);
        }
        graph
            .forward_pose(node, self.preview, ik, &mut HashMap::new())
            .channels
    }
}

impl Node {
    pub(crate) fn ik(&self) -> bool {
        matches!(&self.kind, Kind::Constraint(c) if c.kind == ConstraintKind::Ik)
    }
}

struct Job<'a> {
    bones: Vec<&'a Node>,
    constraint: &'a Node,
    controls: HashSet<NodeId>,
}

// IK also writes the parents of its owner. These dependencies are
// invisible to the ordinary socket graph, including between two rigs.
fn schedule(jobs: &[Job<'_>]) -> Result<Vec<usize>, Vec<usize>> {
    let mut order = uv3d::dependency::DependencyGraph::default();
    let mut writers = HashMap::<NodeId, Vec<usize>>::new();
    let mut last = HashMap::new();
    for (i, job) in jobs.iter().enumerate() {
        order.add(i);
        for bone in &job.bones {
            writers.entry(bone.id).or_default().push(i);
        }
        // Keep the user's stack order if a bone has multiple IK targets.
        if let Some(previous) = last.insert(job.bones.last().unwrap().id, i) {
            order.edge(previous, i);
        }
    }
    for (i, job) in jobs.iter().enumerate() {
        for id in &job.controls {
            if let Some(sources) = writers.get(id) {
                for &source in sources {
                    order.edge(source, i);
                }
            }
        }
    }
    order.schedule()
}

impl Graph {
    fn ik_chain(&self, tip: NodeId, count: u32) -> Vec<&Node> {
        let mut bones = Vec::new();
        let mut current = Some(tip);
        while let Some(node) = current.and_then(|id| self.get(id)) {
            if !node.bone() || (count != 0 && bones.len() == count as usize) {
                break;
            }
            bones.push(node);
            current = node.inputs[0];
        }
        bones.reverse();
        bones
    }

    // A target or pole driven by one of the joints it controls is a
    // feedback loop, even if the ordinary parent links alone are acyclic.
    pub(crate) fn ik_excluded(&self, constraint: NodeId, count: u32) -> HashSet<NodeId> {
        let mut excluded = self.downstream(constraint);
        for owner in self.constraint_owners(constraint) {
            if let Some(root) = self.ik_chain(owner.id, count).first() {
                excluded.extend(self.downstream(root.id));
            }
        }
        excluded
    }

    pub(crate) fn valid_ik_links(&self) -> bool {
        self.ik_jobs(false)
            .is_some_and(|jobs| schedule(&jobs).is_ok())
    }

    // Length changes which parents the constraint writes. Edits and
    // parameter resets must preserve the same invariant as rewiring.
    pub(crate) fn check_ik_length(&mut self, id: NodeId, previous: u32) -> bool {
        if self.valid_ik_links() {
            return true;
        }
        if let Kind::Constraint(c) = &mut self.get_mut(id).unwrap().kind {
            c.ik.chain_length = previous;
        }
        false
    }

    fn ik_jobs(&self, active_only: bool) -> Option<Vec<Job<'_>>> {
        let mut jobs = Vec::new();
        if !self
            .nodes
            .iter()
            .any(|n| n.ik() && (!active_only || !n.muted))
        {
            return Some(jobs);
        }
        for tip in self.nodes.iter().filter(|n| n.constraint_stack().is_some()) {
            for node in self.stack_nodes(tip.constraint_stack()) {
                let Kind::Constraint(c) = &node.kind else {
                    continue;
                };
                if !node.ik()
                    || (active_only
                        && (node.muted || c.influence == 0. || node.inputs[1].is_none()))
                {
                    continue;
                }
                if !tip.bone() {
                    return None;
                }
                // A parameter link can change length during playback.
                // Validate its entire range, solve just the current value.
                let count = if !active_only && node.bindings.contains_key("chain_length") {
                    0
                } else {
                    c.ik.chain_length
                };
                let bones = self.ik_chain(tip.id, count);
                let mut controls = self.dependencies(node.inputs[1]);
                controls.extend(self.dependencies(node.inputs[2]));
                controls.extend(self.dependencies(bones[0].inputs[0]));
                jobs.push(Job {
                    bones,
                    constraint: node,
                    controls,
                });
            }
        }
        Some(jobs)
    }

    fn solve_ik(
        &self,
        root: Option<NodeId>,
        preview: &[(NodeId, Transform)],
    ) -> HashMap<NodeId, Transform> {
        let mut result = HashMap::new();
        let Some(mut jobs) = self.ik_jobs(true) else {
            return result;
        };
        if jobs.is_empty() {
            return result;
        }
        // A single-node request may need the IK on a descendant, even
        // when that child is hidden or the skin uses only the upper joint.
        if root.is_some() {
            let mut needed = self.dependencies(root);
            loop {
                let before = needed.len();
                for job in &jobs {
                    if job.bones.iter().any(|n| needed.contains(&n.id)) {
                        needed.extend(self.dependencies(job.bones.last().map(|n| n.id)));
                    }
                }
                if before == needed.len() {
                    break;
                }
            }
            jobs.retain(|job| needed.contains(&job.bones.last().unwrap().id));
        }
        if let Ok(order) = schedule(&jobs) {
            for index in order {
                self.solve_chain(&jobs[index], preview, &mut result);
            }
        }
        result
    }

    fn solve_chain(
        &self,
        job: &Job<'_>,
        preview: &[(NodeId, Transform)],
        result: &mut HashMap<NodeId, Transform>,
    ) {
        let Job {
            bones, constraint, ..
        } = job;
        let Kind::Constraint(c) = &constraint.kind else {
            unreachable!()
        };
        let mut poses = HashMap::new();
        self.forward_pose(bones.last().unwrap(), preview, result, &mut poses);
        let mut control = |slot: usize| {
            let n = self.get(constraint.inputs[slot]?)?;
            let frame = self.forward_pose(n, preview, result, &mut poses);
            Some(frame.world.matrix.w_axis.truncate())
        };
        let Some(target) = control(1) else { return };
        let pole = control(2);
        // Work in the frame immediately above this chain. This removes
        // even non-uniform inherited scale without modifying the rest pose.
        let parent = bones[0].inputs[0]
            .map(|id| poses[&id].world)
            .unwrap_or_default();
        if parent.matrix.determinant().abs() < 1e-12 {
            return;
        }
        let inverse = parent.matrix.inverse();
        let target = inverse.transform_point3(target);
        let pole = pole.map(|point| inverse.transform_point3(point));
        let mut joints: Vec<_> = bones.iter().map(|n| poses[&n.id].channels).collect();
        let mut frame = BoneSpace::default();
        let mut points = Vec::with_capacity(joints.len() + 1);
        for &t in &joints {
            frame = frame.child(t);
            points.push(frame.matrix.w_axis.truncate());
        }
        points.push(frame.matrix.transform_point3(Vec3::Y));
        if !target.is_finite() || points.iter().any(|p| !p.is_finite()) {
            return;
        }
        reach(&mut points, target, pole, c.ik);
        let mut frame = BoneSpace::default();
        for i in 0..joints.len() {
            let mut t = joints[i];
            let local_tip = joints.get(i + 1).map_or(Vec3::Y, |next| {
                Vec3::from(next.pivot)
                    + next.orientation.basis(next.pivot_rotation()) * Vec3::from(next.translation)
            });
            let rest = t.pivot_rotation();
            let from = rest * t.rotation() * (Vec3::from(t.scale) * local_tip);
            let origin = frame.child(t).matrix.w_axis.truncate();
            let to = frame.local_vector(points[i + 1] - origin);
            if let (Some(a), Some(b)) = (from.try_normalize(), to.try_normalize()) {
                // Preserve small motions near straight and folded poses.
                let cross = a.cross(b);
                let swing = match cross.try_normalize() {
                    Some(axis) => Quat::from_axis_angle(axis, cross.length().atan2(a.dot(b))),
                    None => Quat::from_rotation_arc(a, b),
                };
                t.rotation = degrees(rest.conjugate() * swing * rest * t.rotation());
            }
            // Limits constrain the solved joint as well as the incoming pose.
            for link in self.stack_nodes(bones[i].constraint_stack()) {
                if !link.muted
                    && let Kind::Constraint(limit) = &link.kind
                    && limit.kind == ConstraintKind::LimitRotation
                {
                    limit.apply(
                        &mut t,
                        Space {
                            parent: Some(frame),
                            input: Quat::IDENTITY,
                        },
                        None,
                    );
                }
            }
            if !t.rotation.iter().all(|v| v.is_finite()) {
                return;
            }
            frame = frame.child(t);
            joints[i] = t;
        }
        for (bone, mut t) in bones.iter().zip(joints) {
            let before = poses[&bone.id].channels;
            if c.influence < 1. {
                t.rotation = degrees(before.rotation().slerp(t.rotation(), c.influence));
            }
            result.insert(bone.id, t);
        }
    }
}

// Exact one- and two-segment solutions avoid slow convergence near a
// straight limb. Longer chains use forward/backward reaching (FABRIK).
fn reach(points: &mut [Vec3], target: Vec3, pole: Option<Vec3>, settings: Settings) {
    let n = points.len() - 1;
    let start = points[0];
    let lengths: Vec<_> = points.windows(2).map(|p| p[0].distance(p[1])).collect();
    let total: f32 = lengths.iter().sum();
    if total < 1e-8 || !total.is_finite() {
        return;
    }
    let distance = start.distance(target);
    let axis = (target - start)
        .try_normalize()
        .or_else(|| (points[n] - start).try_normalize())
        .unwrap_or(Vec3::Y);
    if n == 1 || distance >= total {
        for i in 0..n {
            points[i + 1] = points[i] + lengths[i] * axis;
        }
        return;
    }
    let project = |point: Vec3| {
        let v = point - start;
        v - axis * v.dot(axis)
    };
    let bend = |points: &[Vec3]| {
        points[1..n]
            .iter()
            .map(|&p| project(p))
            .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
            .filter(|v| v.length() > total * 1e-5)
            .and_then(|v| v.try_normalize())
    };
    let pole_direction = pole.map(project).and_then(|p| p.try_normalize());
    let default = bend(points).unwrap_or_else(|| {
        let hint = if axis.z.abs() < 0.95 {
            Vec3::Z
        } else {
            Vec3::X
        };
        (hint - axis * hint.dot(axis)).normalize()
    });
    let angle = settings.pole_angle.to_radians();
    let direction = Quat::from_axis_angle(axis, angle) * pole_direction.unwrap_or(default);
    if n == 2 {
        let (a, b) = (lengths[0], lengths[1]);
        let d = distance.clamp((a - b).abs(), total);
        let x = if d < 1e-7 {
            0.
        } else {
            (a * a - b * b + d * d) / (2. * d)
        };
        let height = (a * a - x * x).max(0.).sqrt();
        points[1] = start + x * axis + height * direction;
        points[2] = start + d * axis;
        return;
    }
    // Seed perfectly straight chains so the iterations can fold toward a
    // collinear target. Never feed last frame's solution back into playback.
    if bend(points).is_none() {
        for (i, p) in points.iter_mut().enumerate().take(n).skip(1) {
            let phase = std::f32::consts::PI * i as f32 / n as f32;
            *p += default * (0.25 * total * phase.sin());
        }
    }
    for _ in 0..settings.iterations {
        points[n] = target;
        for i in (0..n).rev() {
            let v = (points[i] - points[i + 1]).try_normalize().unwrap_or(-axis);
            points[i] = points[i + 1] + v * lengths[i];
        }
        points[0] = start;
        for i in 0..n {
            let v = (points[i + 1] - points[i]).try_normalize().unwrap_or(axis);
            points[i + 1] = points[i] + v * lengths[i];
        }
        if points[n].distance(target) <= 1e-5 * total {
            break;
        }
    }
    if let Some(from) = bend(points) {
        let twist = pole_direction.map_or(0., |to| axis.dot(from.cross(to)).atan2(from.dot(to)));
        let rotation = Quat::from_axis_angle(axis, angle + twist);
        for p in &mut points[1..n] {
            *p = start + rotation * (*p - start);
        }
    }
}
