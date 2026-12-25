//! A bake covers complete stacks. A shared influence must be disabled on
//! every owner together, including joints written indirectly by IK.
use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(crate) struct BakePlan {
    // Translation, rotation and scale channels affected by each stack.
    pub owners: BTreeMap<NodeId, [bool; 3]>,
    pub influences: BTreeSet<NodeId>,
}

impl Graph {
    pub(crate) fn constraint_bake_plan(&self, selected: &[NodeId], all: bool) -> BakePlan {
        use ConstraintKind::*;
        let mut edges = Vec::new();
        for owner in self.nodes.iter().filter(|n| n.constraint_stack().is_some()) {
            for link in self.stack_nodes(owner.constraint_stack()) {
                let Kind::Constraint(c) = link.kind else {
                    continue;
                };
                if link.muted || (!c.kind.limit() && link.inputs[1].is_none()) {
                    continue;
                }
                let mask = match c.kind {
                    ChildOf | CopyTransforms => [true; 3],
                    CopyLocation | LimitLocation | LimitDistance => [true, false, false],
                    Ik | CopyRotation | LimitRotation | DampedTrack => [false, true, false],
                    CopyScale | LimitScale => [false, false, true],
                };
                if c.kind == Ik {
                    let count = if link.bindings.contains_key("chain_length") {
                        0
                    } else {
                        c.ik.chain_length
                    };
                    for joint in self.ik_chain(owner.id, count) {
                        edges.push((joint.id, link.id, mask));
                    }
                } else {
                    edges.push((owner.id, link.id, mask));
                }
            }
        }

        let mut plan = BakePlan::default();
        let mut included: HashSet<_> = selected.iter().copied().collect();
        loop {
            let previous = included.len();
            edges.retain(|&(owner, link, mask)| {
                if !all && !included.contains(&owner) && !included.contains(&link) {
                    return true;
                }
                included.extend([owner, link]);
                plan.influences.insert(link);
                let channels = plan.owners.entry(owner).or_default();
                for (enabled, affected) in channels.iter_mut().zip(mask) {
                    *enabled |= affected;
                }
                false
            });
            if edges.is_empty() || included.len() == previous {
                return plan;
            }
        }
    }
}

impl BakePlan {
    // Sample all owners from one solve, without evaluating any mesh branches.
    pub(crate) fn sample(&self, graph: &Graph) -> Vec<(Transform, BoneSpace)> {
        let context = PoseContext::new(&[], None);
        let overrides = context.overrides(graph);
        let mut poses = HashMap::new();
        self.owners
            .keys()
            .map(|&id| {
                let pose = graph.forward_pose(graph.get(id).unwrap(), &[], overrides, &mut poses);
                (pose.channels, pose.world)
            })
            .collect()
    }

    pub(crate) fn continuous_rotation(previous: [f32; 3], current: [f32; 3]) -> [f32; 3] {
        ik::nearest_angles(previous, current)
    }
}
