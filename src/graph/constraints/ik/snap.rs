//! Match the evaluated chain first. Only publish the edits once a fresh
//! evaluation has reproduced the pose, including any constraints and drivers.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SnapMode {
    Fk,
    Ik,
}

impl Graph {
    pub(crate) fn snap_ik(
        &mut self,
        id: NodeId,
        mode: SnapMode,
        key: bool,
    ) -> Result<Option<NodeId>, String> {
        let Some(node) = self.get(id).filter(|n| n.ik()) else {
            return Err("Select an Inverse Kinematics constraint.".into());
        };
        let Kind::Constraint(c) = node.kind else {
            unreachable!()
        };
        let Some(goal) = node.inputs[1] else {
            return Err("Connect an IK target before snapping.".into());
        };
        let mut owners = self.constraint_owners(id);
        let tip = owners
            .next()
            .ok_or("Connect the constraint to the last bone.")?;
        if owners.next().is_some() {
            return Err("Use a separate IK constraint for each chain before snapping.".into());
        }
        drop(owners);
        if node.bindings.contains_key("influence") {
            return Err(
                "Influence is driven. Disconnect its link or driver before snapping.".into(),
            );
        }
        let influence = if mode == SnapMode::Ik { 1. } else { 0. };
        if !node.muted && c.influence == influence {
            return Ok(None);
        }
        let bones = self.ik_chain(tip.id, c.ik.chain_length);
        let overrides = self.solve_ik(None, &[]);
        let mut poses = HashMap::new();
        let end = self.forward_pose(tip, &[], &overrides, &mut poses);
        let mut draft = self.clone();
        let mut channels = vec![(id, "influence")];
        let mut controls = Vec::new();
        let mut pole_angle = c.ik.pole_angle;

        // A partially blended pose can have a different twist or a different
        // shape on a long chain. Make it the new input to either endpoint.
        if !node.muted && c.influence > 0. {
            for bone in &bones {
                let solved = poses[&bone.id].channels;
                let original = bone.preview_pose(&[]);
                let rotation = nearest_angles(original.rotation, solved.rotation);
                let Kind::Bone(t) = &mut draft.get_mut(bone.id).unwrap().kind else {
                    unreachable!()
                };
                t.rotation = rotation;
                channels.push((bone.id, "rotation_"));
            }
        }

        if mode == SnapMode::Ik {
            let target = end.world.matrix.transform_point3(Vec3::Y);
            controls.push((goal, target));
            let points = joint_points(bones.iter().map(|n| poses[&n.id].channels));
            let plane = BendPlane::new(&points, *points.last().unwrap());
            if let Some(bend) = plane.bend(&points) {
                if let Some(pole) = node.inputs[2] {
                    let parent = bones[0].inputs[0]
                        .map(|p| poses[&p].world)
                        .unwrap_or_default();
                    if parent.matrix.determinant().abs() < 1e-12 {
                        return Err(
                            "The chain parent has zero scale. Restore its scale before snapping."
                                .into(),
                        );
                    }
                    let current =
                        self.forward_pose(self.get(pole).unwrap(), &[], &overrides, &mut poses);
                    let local = parent
                        .matrix
                        .inverse()
                        .transform_point3(current.world.matrix.w_axis.truncate());
                    let matched = plane.match_pole(local, bend, pole_angle);
                    controls.push((pole, parent.matrix.transform_point3(matched)));
                    // A parent control has to be placed before its child.
                    if self.dependencies(Some(goal)).contains(&pole) {
                        controls.reverse();
                    }
                } else if pole_angle != 0. {
                    // Without a pole the measured FK bend is the reference.
                    // Applying the old offset again would rotate the limb.
                    if node.bindings.contains_key("pole_angle") {
                        return Err(
                            "Connect a pole target or release the driven pole angle.".into()
                        );
                    }
                    pole_angle = 0.;
                    channels.push((id, "pole_angle"));
                }
            }
            for &(control, point) in &controls {
                draft.move_ik_control(control, point)?;
                channels.push((control, "translation_"));
            }
        }

        let constraint = draft.get_mut(id).unwrap();
        constraint.muted = false;
        let Kind::Constraint(settings) = &mut constraint.kind else {
            unreachable!()
        };
        settings.influence = influence;
        settings.ik.pole_angle = pole_angle;

        let parked = draft.record_snap(self, &channels, key)?;
        draft.refresh_parameters();
        let Kind::Constraint(settings) = draft.get(id).unwrap().kind else {
            unreachable!()
        };
        if (settings.influence - influence).abs() > 1e-6 {
            return Err("The current timeline layer cannot reach this influence. Check its weight and timing.".into());
        }

        let result = draft.solve_ik(None, &[]);
        let mut after = HashMap::new();
        draft.forward_pose(draft.get(tip.id).unwrap(), &[], &result, &mut after);
        for (control, point) in controls {
            let n = draft.get(control).unwrap();
            let world = draft.forward_pose(n, &[], &result, &mut after).world;
            if !world.matrix.w_axis.truncate().abs_diff_eq(point, 1e-4) {
                return Err(format!(
                    "Cannot position {}. Check its constraints, drivers and animation layer.",
                    n.name
                ));
            }
        }
        for bone in bones {
            let a = poses[&bone.id].world;
            let b = after[&bone.id].world;
            if !a.matrix.abs_diff_eq(b.matrix, 1e-4)
                || !a.rotation.abs_diff_eq(b.rotation, 1e-4)
                    && !a.rotation.abs_diff_eq(-b.rotation, 1e-4)
            {
                return Err(format!(
                    "Switching would move {}. Check its constraints, drivers and animation layer.",
                    bone.name
                ));
            }
        }
        self.timeline = draft.timeline;
        if parked.is_some() {
            // An unkeyed channel is shared by all takes. Publishing the
            // draft pose here would silently change the active take too.
            for (original, edited) in self.nodes.iter_mut().zip(draft.nodes) {
                original.timeline_tracks = edited.timeline_tracks;
            }
            return Ok(parked);
        }
        self.nodes = draft.nodes;
        self.parameter_cache = draft.parameter_cache;
        self.filters.clear();
        Ok(None)
    }

    fn move_ik_control(&mut self, id: NodeId, point: Vec3) -> Result<(), String> {
        let n = self.get(id).unwrap();
        let overrides = self.solve_ik(Some(id), &[]);
        let mut poses = HashMap::new();
        let current = self.forward_pose(n, &[], &overrides, &mut poses);
        let mut delta = point - current.world.matrix.w_axis.truncate();
        // A control may follow a second rig through Child Of. Undo the
        // linear part of each parent in reverse order, including Set Inverse
        // and partial influence. Translation cancels when matching a delta.
        for link in self.stack_nodes(n.constraint_stack()).into_iter().rev() {
            if !link.muted
                && let Kind::Constraint(c) = link.kind
                && c.kind == ConstraintKind::ChildOf
                && let Some(parent) = link.inputs[1]
            {
                let mut matrix = poses[&parent].world.matrix;
                if let Some(inverse) = c.inverse {
                    matrix *= inverse.matrix;
                }
                let blended = matrix * c.influence + Mat4::IDENTITY * (1. - c.influence);
                if blended.determinant().abs() >= 1e-12 {
                    delta = blended.inverse().transform_vector3(delta);
                }
            }
        }
        let space = Space::from_source(n, self.pose_source(n), &poses);
        let t = n.preview_pose(&[]);
        let shift = space.translation_delta(t, delta);
        let mut translation = t.translation;
        for (i, key) in ["translation_x", "translation_y", "translation_z"]
            .into_iter()
            .enumerate()
        {
            if n.bindings.contains_key(key) {
                if shift[i].abs() > 1e-5 {
                    return Err(format!(
                        "{} has a driven translation. Release the link or driver before snapping.",
                        n.name
                    ));
                }
                continue;
            }
            translation[i] += shift[i];
            if !translation[i].is_finite() {
                return Err(format!(
                    "Cannot position {}. Check the control's parent scale.",
                    n.name
                ));
            }
        }
        match &mut self.get_mut(id).unwrap().kind {
            Kind::Bone(t) | Kind::Transform(t) => t.translation = translation,
            _ => unreachable!(),
        }
        Ok(())
    }
}

impl BendPlane {
    fn match_pole(&self, current: Vec3, bend: Vec3, angle: f32) -> Vec3 {
        // Keep the pole's distance along and away from the limb axis when
        // possible. A pole on the axis needs a usable radius to steer it.
        let along = (current - self.start).dot(self.axis);
        let radius = self.project(current).length();
        let radius = if radius > self.length * 1e-5 {
            radius
        } else {
            self.length * 0.5
        };
        let direction = Quat::from_axis_angle(self.axis, -angle.to_radians()) * bend;
        self.start + self.axis * along + radius * direction
    }
}

// Pick the equivalent XYZ representation nearest the authored channels so
// crossing a wrap boundary doesn't introduce a full turn into the curves.
pub(in crate::graph::constraints) fn nearest_angles(
    original: [f32; 3],
    solved: [f32; 3],
) -> [f32; 3] {
    let [x, y, z] = solved;
    let base = Vec3::from(original);
    let near = |angles: [f32; 3]| {
        let value = Vec3::from(angles);
        value + ((base - value) / 360.).round() * 360.
    };
    let a = near(solved);
    let b = near([x + 180., 180. - y, z + 180.]);
    if a.distance_squared(base) <= b.distance_squared(base) {
        a.into()
    } else {
        b.into()
    }
}
