//! Sample the evaluated pose on a private graph. No output key can affect
//! later samples, and the editor only receives a completely verified result.
use super::*;
use crate::graph::{BakePlan, Transform};
mod dialog;
pub(super) use dialog::Dialog;
pub(crate) use dialog::request_fk_bake;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Options {
    start: i32,
    end: i32,
    step: i32,
    all: bool,
    new_take: bool,
}

impl Options {
    fn frames(self) -> impl Iterator<Item = i32> {
        (self.start..self.end)
            .step_by(self.step as usize)
            .chain([self.end])
    }

    fn count(self) -> usize {
        self.end.abs_diff(self.start).div_ceil(self.step as u32) as usize + 1
    }
}

enum Sample {
    Pose(usize, usize, usize),
    Influence,
    Mixed,
}

struct Curve {
    node: NodeId,
    channel: Channel,
    source: Sample,
    keys: Vec<Keyframe>,
}

impl Curve {
    fn write(self, graph: &mut Graph, options: Options) {
        let n = graph.get_mut(self.node).unwrap();
        let c = self.channel;
        let index = n.tracks.iter().position(|t| t.path == c.path);
        let mut track = if let Some(i) = index {
            n.tracks.remove(i)
        } else {
            Track {
                rgb: (c.rgb != (c.path == "base_color")).then_some(c.rgb),
                path: c.path,
                rest: Some(c.value),
                keys: Vec::new(),
            }
        };
        let exterior = |frame, left| {
            let mut value = if track.keys.is_empty() {
                c.value
            } else {
                track.sample(frame)
            };
            for v in &mut value[..track.components()] {
                *v = v.clamp(*c.range.start(), *c.range.end());
            }
            track.bake_exterior(frame, left, value)
        };
        let mut keys = self.keys;
        if options.start > MIN {
            let prefix = exterior(options.start - 1, true);
            let count = prefix.len();
            keys.extend(prefix);
            keys.rotate_right(count);
        }
        if options.end < MAX {
            keys.extend(exterior(options.end + 1, false));
        }
        track.keys = keys;
        n.tracks.insert(index.unwrap_or(n.tracks.len()), track);
    }
}

fn pose_component(path: &str, mask: [bool; 3]) -> Option<(usize, usize)> {
    let (property, axis) = path.rsplit_once('_')?;
    let group = ["translation", "rotation", "scale"]
        .iter()
        .position(|&s| s == property)?;
    let index = ["x", "y", "z"].iter().position(|&s| s == axis)?;
    mask[group].then_some((group, index))
}

impl Graph {
    fn prepare_fk_take(&mut self) {
        // The project timeline has no node until its first split.
        if self.timeline.active_id().is_none() {
            let original = self.add(Kind::Timeline, None);
            self.rename(original, "Original");
        }
        let source = self.timeline.active_id().unwrap();
        let id = self.add(Kind::Timeline, None);
        self.rename(id, "Baked FK");
        for node in &mut self.nodes {
            if let Some(tracks) = node.timeline_tracks.get(&source) {
                node.tracks = tracks.as_ref().clone();
            }
        }
        self.seek(self.timeline.frame);
    }

    fn bake_curves(&self, source: &Graph, plan: &BakePlan) -> Result<Vec<Curve>, String> {
        let mut curves = Vec::new();
        let indices: std::collections::BTreeMap<_, _> = plan
            .owners
            .keys()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        for n in &source.nodes {
            let owner = indices.get(&n.id);
            let influence = plan.influences.contains(&n.id);
            if owner.is_none() && !influence && n.mix.is_none() {
                continue;
            }
            let target = self.get(n.id).unwrap();
            for channel in target.keyable() {
                let key = &channel.path;
                let sample = if influence && key == "influence" {
                    if n.bindings.contains_key(key) {
                        return Err(format!(
                            "{} has driven influence. Disconnect its link or driver before baking.",
                            n.name
                        ));
                    }
                    Sample::Influence
                } else if n.bindings.contains_key(key) {
                    // A driven axis may already match. Final verification
                    // rejects a conflicting driver without breaking the link.
                    continue;
                } else if let Some(&i) = owner
                    && let Some((group, axis)) = pose_component(key, plan.owners[&n.id])
                {
                    Sample::Pose(i, group, axis)
                } else if n.mix.as_ref().is_some_and(|m| m.base.contains_key(key)) {
                    // A new take from a merge needs its animated parents,
                    // source controls, pivots and other mixed channels too.
                    Sample::Mixed
                } else {
                    continue;
                };
                curves.push(Curve {
                    node: n.id,
                    channel,
                    source: sample,
                    keys: vec![],
                });
            }
        }
        Ok(curves)
    }

    fn bake_fk(
        &self,
        selected: &[NodeId],
        options: Options,
        mut progress: impl FnMut(f32) -> bool,
    ) -> Result<Graph, String> {
        if options.start < MIN
            || options.end > MAX
            || options.start > options.end
            || options.step < 1
        {
            return Err("Choose a valid frame range and a positive step.".into());
        }
        if self.timeline.muted() {
            return Err("Activate a timeline before baking.".into());
        }
        if self.active_merge().is_some() && !options.new_take {
            return Err("Bake the merged animation to a new FK timeline.".into());
        }
        let playhead = self.timeline.frame;
        let mut src = self.clone();
        let parked = !options.new_take && src.timeline.editing_id() != src.timeline.active_id();
        if parked {
            src.activate_timeline(src.timeline.editing_id());
        }
        src.seek(options.start);
        let plan = src.constraint_bake_plan(selected, options.all);
        if plan.owners.is_empty() {
            return Err("Choose a connected constraint, a constrained node or an IK joint.".into());
        }
        let mut baked = src.clone();
        if options.new_take {
            baked.prepare_fk_take();
        }
        let mut curves = baked.bake_curves(&src, &plan)?;
        // Allocate once per curve, including space for exterior keys and
        // the two guards. A long range can otherwise grow each buffer many times.
        for curve in &mut curves {
            let samples = if matches!(curve.source, Sample::Influence) {
                2
            } else {
                options.count()
            };
            let existing = baked
                .get(curve.node)
                .unwrap()
                .tracks
                .iter()
                .find(|t| t.path == curve.channel.path)
                .map_or(0, |t| t.keys.len());
            curve.keys.try_reserve_exact(samples + existing + 2)
                .map_err(|_| "Insufficient memory for the FK curves. Shorten the range or increase Step.")?;
        }
        let mut previous: Vec<_> = plan
            .owners
            .keys()
            .map(|&id| {
                let (Kind::Bone(t) | Kind::Transform(t)) = src.get(id).unwrap().kind else {
                    unreachable!()
                };
                t.rotation
            })
            .collect();

        let count = options.count() as f32;
        for (i, frame) in options.frames().enumerate() {
            if !progress(i as f32 / (2. * count)) {
                return Err("Bake cancelled.".into());
            }
            src.seek(frame);
            let mut poses = plan.sample(&src);
            for ((pose, _), prev) in poses.iter_mut().zip(&mut previous) {
                pose.rotation = BakePlan::continuous_rotation(*prev, pose.rotation);
                *prev = pose.rotation;
            }
            let mut mixed = std::collections::HashMap::new();
            for curve in &mut curves {
                let value = match curve.source {
                    Sample::Influence => {
                        if frame != options.start && frame != options.end {
                            continue;
                        }
                        [0.; 3]
                    }
                    Sample::Pose(i, group, axis) => {
                        let Transform {
                            translation,
                            rotation,
                            scale,
                            ..
                        } = poses[i].0;
                        [[translation, rotation, scale][group][axis], 0., 0.]
                    }
                    Sample::Mixed => {
                        let values = mixed
                            .entry(curve.node)
                            .or_insert_with(|| src.get(curve.node).unwrap().keyable());
                        values
                            .iter()
                            .find(|c| c.path == curve.channel.path)
                            .unwrap()
                            .value
                    }
                };
                if !value.iter().all(|v| v.is_finite()) {
                    return Err(format!("Invalid pose at frame {frame}."));
                }
                curve.keys.push(Keyframe {
                    frame,
                    value,
                    handles: Default::default(),
                    interpolation: if frame == options.end
                        || matches!(curve.source, Sample::Influence)
                    {
                        Interpolation::Constant
                    } else {
                        Interpolation::Linear
                    },
                });
            }
        }
        for curve in curves {
            curve.write(&mut baked, options);
        }
        baked.validate_timeline()?;

        // A driver or another rig may read an authored channel we just
        // replaced. Check world poses after reapplying all remaining links.
        for (i, frame) in options.frames().enumerate() {
            if !progress(0.5 + i as f32 / (2. * count)) {
                return Err("Bake cancelled.".into());
            }
            src.seek(frame);
            baked.seek(frame);
            for ((&id, (_, a)), (_, b)) in plan
                .owners
                .keys()
                .zip(plan.sample(&src))
                .zip(plan.sample(&baked))
            {
                if !a.matrix.abs_diff_eq(b.matrix, 1e-4)
                    || (!a.rotation.abs_diff_eq(b.rotation, 1e-4)
                        && !a.rotation.abs_diff_eq(-b.rotation, 1e-4))
                {
                    return Err(format!(
                        "{} would change pose at frame {frame}. Check its drivers and constraints.",
                        src.get(id).unwrap().name
                    ));
                }
            }
        }
        if parked {
            // Publish only the edited take. Never replace the visible pose
            // or the common base channels with the last sample.
            let mut output = self.clone();
            let id = self.timeline.editing_id().unwrap();
            for (dest, node) in output.nodes.iter_mut().zip(baked.nodes) {
                if !node.is_merge() && !node.tracks.is_empty() {
                    dest.timeline_tracks.insert(id, Arc::new(node.tracks));
                }
            }
            baked = output;
        } else {
            baked.seek(playhead);
        }
        baked.validate()?;
        Ok(baked)
    }
}
