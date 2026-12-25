use super::*;
use crate::graph::{
    Constraint, ConstraintKind, ConstraintKind::*, Orientation, SnapMode, TrackAxis,
};
mod snapping;
use glam::{Quat, Vec3};

fn add(g: &mut Graph, kind: ConstraintKind, selected: &[NodeId]) -> NodeId {
    g.add_from_selection(Kind::Constraint(Constraint::new(kind)), selected)
}

fn settings(g: &mut Graph, id: NodeId) -> &mut Constraint {
    let Kind::Constraint(c) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    c
}

fn pose(g: &Graph, id: NodeId) -> Transform {
    g.posed_transform(g.get(id).unwrap(), &[])
}

fn close(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-4), "{a:?} != {b:?}");
}

#[test]
fn constraint_stack_blends_axes_offsets_limits_and_reconnects_on_delete() {
    let mut g = Graph::default();
    let t = Transform {
        translation: [1., 2., 3.],
        ..Default::default()
    };
    g.get_mut(2).unwrap().kind = Kind::Transform(t);
    let b = g.add(
        Kind::Bone(Transform {
            translation: [8., 4., -4.],
            ..Default::default()
        }),
        None,
    );
    let copy = add(&mut g, CopyLocation, &[b, 2]);
    let c = settings(&mut g, copy);
    c.influence = 0.5;
    c.offset = true;
    c.axes[1] = false;
    let limit = add(&mut g, LimitLocation, &[2]);
    assert_eq!(g.get(2).unwrap().inputs, [Some(1), None, Some(limit)]);
    assert_eq!(g.get(limit).unwrap().inputs, [Some(copy)]);
    assert_eq!(g.get(copy).unwrap().inputs, [None, Some(b)]);
    close(
        g.evaluate_node(3).parts[0].model.w_axis.truncate(),
        Vec3::ONE,
    );
    g.toggle_mute(&[limit]);
    close(
        g.evaluate_node(3).parts[0].model.w_axis.truncate(),
        Vec3::new(5., 2., 1.),
    );
    g.remove(&[limit]);
    assert_eq!(g.get(2).unwrap().constraint_stack(), Some(copy));
    g.remove(&[b]);
    assert_eq!(g.get(copy).unwrap().inputs[1], None);
    assert_eq!(pose(&g, 2), t);
    g.disconnect(2, 2);
    assert_eq!(g.get(2).unwrap().inputs, [Some(1), None]);
    assert_eq!(g.get(2).unwrap().kind, Kind::Transform(t));
    g.validate().unwrap();
}

#[test]
fn constraints_convert_target_into_parent_and_rest_spaces_and_move_children() {
    let mut g = Graph::empty();
    let parent = g.add(
        Kind::Bone(Transform {
            rotation: [0., 0., 90.],
            scale: [2., 2., 2.],
            translation: [0., 1., 0.],
            ..Default::default()
        }),
        None,
    );
    let child = g.add(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            pivot_rotation: [0., 0., -90.],
            orientation: Orientation::Local,
            ..Default::default()
        }),
        Some(parent),
    );
    let tip = g.add(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            ..Default::default()
        }),
        Some(child),
    );
    let target = Transform {
        translation: [3., 2., 0.],
        pivot: [1., 1., 0.],
        rotation: [0., 0., 90.],
        scale: [1., 3., 1.],
        ..Default::default()
    };
    let control = g.add(Kind::Transform(target), None);
    let copy = add(&mut g, CopyTransforms, &[control, child]);
    let frame = g.bone_space(Some(child), &[]);
    close(frame.matrix.w_axis.truncate(), Vec3::new(4., 3., 0.));
    close(frame.matrix.transform_vector3(Vec3::Y), -3. * Vec3::X);
    close(
        g.evaluate_node(tip).parts[0].model.w_axis.truncate(),
        Vec3::new(1., 3., 0.),
    );
    settings(&mut g, copy).local = true;
    let local = pose(&g, child);
    assert_eq!(local.translation, target.translation);
    assert_eq!(local.rotation, target.rotation);
    assert_eq!(local.scale, target.scale);
    assert_eq!(local.pivot, [0., 1., 0.]);
    g.validate().unwrap();
}

#[test]
fn constraints_copy_rotation_scale_and_follow_animated_transform_targets() {
    let mut g = Graph::default();
    let source = Transform {
        rotation: [0., 0., 120.],
        scale: [4., 2., 0.5],
        ..Default::default()
    };
    let target = g.add(Kind::Transform(source), None);
    let rotation = add(&mut g, CopyRotation, &[target, 2]);
    let scale = add(&mut g, CopyScale, &[target, 2]);
    let limit = add(&mut g, LimitRotation, &[2]);
    add(&mut g, LimitScale, &[2]);
    let result = pose(&g, 2);
    close(result.rotation() * Vec3::X, Vec3::Y);
    assert_eq!(result.scale, [1., 1., 0.5]);
    settings(&mut g, limit).axes[2] = false;
    settings(&mut g, scale).axes[2] = false;
    for (frame, value) in [(1, 0.), (21, 1.)] {
        g.seek(frame);
        settings(&mut g, rotation).influence = value;
        assert!(g.key_node(rotation, Some("influence"), false));
    }
    g.seek(11);
    close(
        g.evaluate_node(3).parts[0].model.transform_vector3(Vec3::X),
        Quat::from_rotation_z(60f32.to_radians()) * Vec3::X,
    );
    let original = g.clone();
    g.seek(21);
    assert!(g.same_animation_state(&original));
    assert_eq!(pose(&g, 2).scale, [1.; 3]);
    g.validate().unwrap();
}

#[test]
fn constraint_damped_track_and_distance_handle_parent_scale_and_coincident_targets() {
    let mut g = Graph::empty();
    let parent = g.add(
        Kind::Bone(Transform {
            scale: [2., 1., 3.],
            ..Default::default()
        }),
        None,
    );
    let b = g.add(Kind::Bone(Transform::default()), Some(parent));
    let control = g.add(
        Kind::Transform(Transform {
            translation: [3., 4., 0.],
            ..Default::default()
        }),
        None,
    );
    let distance = add(&mut g, LimitDistance, &[control, b]);
    settings(&mut g, distance).distance = 2.;
    let aim = add(&mut g, DampedTrack, &[control, b]);
    settings(&mut g, aim).track = TrackAxis::NegativeZ;
    let world = g.bone_space(Some(b), &[]).matrix;
    close(world.w_axis.truncate(), Vec3::new(1.8, 2.4, 0.));
    close(
        world.transform_vector3(-Vec3::Z).normalize(),
        Vec3::new(0.6, 0.8, 0.),
    );
    g.get_mut(control).unwrap().kind = Kind::Transform(Transform::default());
    assert_eq!(pose(&g, b), Transform::default());
    g.validate().unwrap();
}

#[test]
fn constraint_links_validate_types_cycles_curve_sources_and_duplicate_remaps() {
    use crate::geometry::splines::CurvePrimitive;
    let mut g = Graph::default();
    let curve = g.add(Kind::CurvePrimitive(CurvePrimitive::CIRCLE), None);
    let transform = g.add(Kind::Transform(Transform::default()), None);
    let b = g.add(Kind::Bone(Transform::default()), None);
    let a = add(&mut g, CopyLocation, &[transform, b]);
    let c = add(&mut g, CopyRotation, &[b]);
    assert!(g.connect(curve, transform, 0));
    for (from, to, slot) in [
        (1, a, 1),
        (3, a, 0),
        (b, a, 1),
        (c, a, 0),
        (a, transform, 2),
        (b, 2, 2),
        (c, 3, 0),
        (1, a, 5),
    ] {
        assert!(!g.connect(from, to, slot), "{from} -> {to}/{slot}");
    }
    let mut bad = g.clone();
    bad.get_mut(a).unwrap().inputs[1] = Some(b);
    assert!(bad.validate().is_err());
    let mut bad = g.clone();
    settings(&mut bad, c).influence = f32::NAN;
    assert!(bad.validate().is_err());
    let ids = g.duplicate(&[transform, b, a, c]);
    assert_eq!(g.get(ids[1]).unwrap().constraint_stack(), Some(ids[3]));
    assert_eq!(g.get(ids[2]).unwrap().inputs[1], Some(ids[0]));
    assert_eq!(g.get(ids[3]).unwrap().inputs[0], Some(ids[2]));
    g.validate().unwrap();
}

#[test]
fn constraints_menu_properties_and_undo_apply_to_the_active_pose() {
    let mut h = Harness::new(vec2(1580., 1050.));
    let g = &mut h.studio.graph;
    let b = g.add(
        Kind::Bone(Transform {
            translation: [4., 0., 0.],
            ..Default::default()
        }),
        None,
    );
    h.studio.selected = vec![b, 2];
    h.frame(vec![]);
    let copy = h.add("Copy Location");
    h.frame(vec![]);
    assert_eq!(pose(&h.studio.graph, 2).translation[0], 4.);
    h.label("Influence");
    h.click(h.label("Mute"));
    assert_eq!(pose(&h.studio.graph, 2).translation[0], 0.);
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(pose(&h.studio.graph, 2).translation[0], 4.);
    assert_eq!(
        h.studio.graph.get(2).unwrap().constraint_stack(),
        Some(copy)
    );
    h.studio.graph.validate().unwrap();
}

#[test]
fn constraint_child_of_inverse_preserves_pose_and_follows_the_target_after_save() {
    let mut g = Graph::default();
    let mut parent = Transform {
        translation: [2., 0., 0.],
        ..Default::default()
    };
    let b = g.add(Kind::Bone(parent), None);
    g.get_mut(2).unwrap().kind = Kind::Transform(Transform {
        translation: [3., 0., 0.],
        ..Default::default()
    });
    let child = add(&mut g, ChildOf, &[b, 2]);
    close(
        g.evaluate_node(2).parts[0].model.w_axis.truncate(),
        Vec3::X * 5.,
    );
    let inverse = g.parent_inverse(b).unwrap();
    settings(&mut g, child).inverse = Some(inverse);
    close(
        g.evaluate_node(2).parts[0].model.w_axis.truncate(),
        Vec3::X * 3.,
    );
    parent.rotation[2] = 90.;
    parent.scale = [2.; 3];
    g.get_mut(b).unwrap().kind = Kind::Bone(parent);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("child-of.uv");
    let app = Studio {
        graph: g,
        ..Default::default()
    };
    app.write_project_copy(&path).unwrap();
    let mut g = Studio::read_project(&path).unwrap().graph;
    let matrix = g.evaluate_node(2).parts[0].model;
    close(matrix.w_axis.truncate(), Vec3::new(2., 2., 0.));
    close(matrix.transform_vector3(Vec3::X), Vec3::Y * 2.);
    parent.scale[2] = 0.;
    g.get_mut(b).unwrap().kind = Kind::Bone(parent);
    assert!(g.parent_inverse(b).is_none());
    g.disconnect(child, 1);
    assert!(settings(&mut g, child).inverse.is_none());
    g.validate().unwrap();
}

#[test]
fn constraint_bone_input_labels_and_influence_driver_follow_target_edits() {
    use uv3d::{drivers::Driver, parameters::ParameterRef};
    let mut h = Harness::new(vec2(1536., 960.));
    let g = &mut h.studio.graph;
    let b = g.add(Kind::Bone(Transform::default()), None);
    let c = add(g, CopyLocation, &[2, b]);
    g.set_driver(&ParameterRef::new(c, "influence"), Some(Driver::new("0.5")))
        .unwrap();
    g.get_mut(2).unwrap().kind = Kind::Transform(Transform {
        translation: [0., 0., 4.],
        ..Default::default()
    });
    let bone = g.get(b).unwrap();
    assert_eq!(
        bone.input_label(bone.links().find(|l| l.index == 2).unwrap()),
        "Constraints"
    );
    h.studio.selected = vec![b];
    for _ in 0..3 {
        h.frame(vec![]);
    }
    close(
        h.studio
            .graph
            .bone_space(Some(b), &[])
            .matrix
            .w_axis
            .truncate(),
        Vec3::Z * 2.,
    );
    h.studio.graph.validate().unwrap();
}

fn joint(g: &mut Graph, parent: Option<NodeId>) -> NodeId {
    let pivot = if parent.is_some() {
        [0., 1., 0.]
    } else {
        [0.; 3]
    };
    g.add(
        Kind::Bone(Transform {
            pivot,
            ..Default::default()
        }),
        parent,
    )
}

fn control(g: &mut Graph, point: Vec3) -> NodeId {
    g.add(
        Kind::Transform(Transform {
            translation: point.into(),
            ..Default::default()
        }),
        None,
    )
}

fn tail(g: &Graph, bone: NodeId) -> Vec3 {
    g.bone_space(Some(bone), &[])
        .matrix
        .transform_point3(Vec3::Y)
}

#[test]
fn constraint_ik_reaches_with_pole_and_moves_parent_siblings_and_other_constraints() {
    let mut g = Graph::empty();
    let upper = joint(&mut g, None);
    let end = joint(&mut g, Some(upper));
    let sibling = joint(&mut g, Some(upper));
    let goal = control(&mut g, Vec3::X + Vec3::Y);
    let pole = control(&mut g, Vec3::X * 3.);
    let ik = add(&mut g, Ik, &[goal, pole, end]);
    assert_eq!(g.get(ik).unwrap().inputs, [None, Some(goal), Some(pole)]);
    let follower = control(&mut g, Vec3::ZERO);
    add(&mut g, CopyLocation, &[end, follower]);
    close(tail(&g, end), Vec3::X + Vec3::Y);
    close(tail(&g, upper), Vec3::X);
    close(
        g.evaluate_node(upper).parts[0]
            .model
            .transform_point3(Vec3::Y),
        Vec3::X,
    );
    close(
        g.bone_space(Some(sibling), &[]).matrix.w_axis.truncate(),
        Vec3::X,
    );
    close(pose(&g, follower).translation.into(), Vec3::X);
    settings(&mut g, ik).ik.pole_angle = 180.;
    close(tail(&g, upper), Vec3::Y);
    close(tail(&g, end), Vec3::X + Vec3::Y);
    g.toggle_mute(&[ik]);
    close(tail(&g, end), Vec3::Y * 2.);
    assert_eq!(g.get(upper).unwrap().kind, Kind::Bone(Transform::default()));
    g.validate().unwrap();
}

#[test]
fn constraint_ik_limits_chain_and_handles_unreachable_coincident_and_preview_targets() {
    let mut g = Graph::empty();
    let root = joint(&mut g, None);
    let tip = joint(&mut g, Some(root));
    let goal = control(&mut g, Vec3::X * 5.);
    let ik = add(&mut g, Ik, &[goal, tip]);
    close(tail(&g, tip), Vec3::X * 2.);
    let preview = Transform {
        translation: [0., 0., 1.5],
        ..Default::default()
    };
    let scene = g.viewport_scene(None, &[(goal, preview)]);
    let drawn = &scene.parts.iter().find(|p| p.owner == tip).unwrap().model;
    close(drawn.transform_point3(Vec3::Y), Vec3::Z * 1.5);
    close(tail(&g, tip), Vec3::X * 2.);
    settings(&mut g, ik).ik.chain_length = 1;
    close(tail(&g, root), Vec3::Y);
    close(
        tail(&g, tip),
        Vec3::Y + (Vec3::X * 5. - Vec3::Y).normalize(),
    );
    settings(&mut g, ik).ik.chain_length = 0;
    g.get_mut(goal).unwrap().kind = Kind::Transform(Transform::default());
    close(tail(&g, tip), Vec3::ZERO);
    g.disconnect(ik, 1);
    close(tail(&g, tip), Vec3::Y * 2.);
    g.validate().unwrap();
}

#[test]
fn constraint_ik_long_chain_uses_parent_space_and_unbends_without_stretching() {
    let mut g = Graph::empty();
    let base = g.add(
        Kind::Bone(Transform {
            pivot: [1., 2., 3.],
            scale: [2., 1.5, 0.5],
            rotation: [0., 0., 35.],
            ..Default::default()
        }),
        None,
    );
    let a = joint(&mut g, Some(base));
    let b = joint(&mut g, Some(a));
    let tip = joint(&mut g, Some(b));
    let frame = g.bone_space(Some(base), &[]).matrix;
    let goal = control(&mut g, frame.transform_point3(Vec3::new(0., 2.2, 0.)));
    let ik = add(&mut g, Ik, &[goal, tip]);
    settings(&mut g, ik).ik.chain_length = 3;
    close(
        tail(&g, tip),
        frame.transform_point3(Vec3::new(0., 2.2, 0.)),
    );
    for bone in [a, b, tip] {
        let local = frame.inverse() * g.bone_space(Some(bone), &[]).matrix;
        assert!((local.transform_vector3(Vec3::Y).length() - 1.).abs() < 1e-4);
    }
    assert_eq!(frame, g.bone_space(Some(base), &[]).matrix);
    g.validate().unwrap();
}

#[test]
fn constraint_ik_animated_influence_persists_and_invalid_targets_are_rejected() {
    let mut g = Graph::empty();
    let a = joint(&mut g, None);
    let b = joint(&mut g, Some(a));
    let other = joint(&mut g, Some(a));
    let goal = g.add(
        Kind::Bone(Transform {
            translation: [2., 0., 0.],
            ..Default::default()
        }),
        None,
    );
    let ik = add(&mut g, Ik, &[goal, b]);
    let transform = control(&mut g, Vec3::Z);
    assert!(!g.connect(ik, transform, 2));
    assert!(!g.connect(goal, ik, 2));
    assert!(!g.connect(a, ik, 1));
    assert!(!g.connect(other, ik, 2));
    assert!(!g.connect(a, goal, 0));
    assert_eq!(g.get(ik).unwrap().inputs[1], Some(goal));
    for (frame, weight) in [(1, 0.), (21, 1.)] {
        g.seek(frame);
        settings(&mut g, ik).influence = weight;
        assert!(g.key_node(ik, Some("influence"), false));
    }
    g.seek(11);
    close(tail(&g, b), (Vec3::X + Vec3::Y).normalize() * 2.);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ik.uv");
    let app = Studio {
        graph: g,
        ..Default::default()
    };
    app.write_project_copy(&path).unwrap();
    let mut g = Studio::read_project(&path).unwrap().graph;
    assert_eq!(app.graph, g);
    g.seek(1);
    close(tail(&g, b), Vec3::Y * 2.);
    g.seek(21);
    close(tail(&g, b), Vec3::X * 2.);
    settings(&mut g, ik).ik.iterations = 0;
    assert!(g.validate().is_err());
}

#[test]
fn constraint_ik_orders_rigs_by_solved_controls_and_rejects_indirect_cycles() {
    let mut g = Graph::empty();
    // The following rig is created first, but needs the second rig's solved elbow.
    let a = joint(&mut g, None);
    let hand_a = joint(&mut g, Some(a));
    let b = joint(&mut g, None);
    let hand_b = joint(&mut g, Some(b));
    let elbow_b = joint(&mut g, Some(b));
    let goal = control(&mut g, Vec3::X * 2.);
    add(&mut g, Ik, &[elbow_b, hand_a]);
    let drive_b = add(&mut g, Ik, &[goal, hand_b]);
    close(tail(&g, hand_a), Vec3::X);
    assert!(!g.connect(a, drive_b, 1));
    assert!(!g.connect(a, drive_b, 2));
    assert_eq!(g.get(drive_b).unwrap().inputs, [None, Some(goal), None]);
    g.validate().unwrap();
    g.get_mut(drive_b).unwrap().inputs[1] = Some(a);
    assert!(g.validate().is_err());
}

#[test]
fn constraint_ik_length_edits_and_bone_deletion_cannot_pull_a_goal_into_its_chain() {
    use uv3d::parameters::{ParameterRef, Value};
    let mut g = Graph::empty();
    let base = joint(&mut g, None);
    let middle = joint(&mut g, Some(base));
    let tip = joint(&mut g, Some(middle));
    let ik = add(&mut g, Ik, &[base, tip]);
    let length = ParameterRef::new(ik, "chain_length");
    assert!(g.set_parameter(&length, Value::Integer(0)).is_err());
    assert_eq!(settings(&mut g, ik).ik.chain_length, 2);
    let source = ParameterRef::new(ik, "iterations");
    assert!(g.bind_parameter(&length, Some(source.clone())).is_err());
    assert!(g.input(&length).is_none());
    g.validate().unwrap();
    g.remove(&[middle]);
    assert_eq!(g.get(tip).unwrap().inputs[0], None);
    assert_eq!(g.get(ik).unwrap().inputs[1], Some(base));
    g.bind_parameter(&length, Some(source)).unwrap();
    assert_eq!(settings(&mut g, ik).ik.chain_length, 32);
    g.validate().unwrap();
}

#[test]
fn constraint_ik_obeys_joint_limits_and_reaches_nearly_straight_targets() {
    let mut g = Graph::empty();
    let tip = joint(&mut g, None);
    let goal = control(&mut g, Vec3::X);
    let limit = add(&mut g, LimitRotation, &[tip]);
    settings(&mut g, limit).min[2] = -30.;
    add(&mut g, Ik, &[goal, tip]);
    close(tail(&g, tip), Vec3::new(0.5, 0.75f32.sqrt(), 0.));
    let near = Vec3::new(0.0005, 1., 0.).normalize();
    g.get_mut(goal).unwrap().kind = Kind::Transform(Transform {
        translation: near.into(),
        ..Default::default()
    });
    close(tail(&g, tip), near);
}

#[test]
fn constraint_ik_menu_shows_pole_and_chain_settings_for_an_end_bone() {
    let mut h = Harness::new(vec2(1580., 1050.));
    let g = &mut h.studio.graph;
    let root = joint(g, None);
    let tip = joint(g, Some(root));
    let goal = control(g, Vec3::X * 2.);
    h.studio.selected = vec![goal, tip];
    h.frame(vec![]);
    let ik = h.add("Inverse Kinematics");
    h.frame(vec![]);
    assert_eq!(
        h.studio.graph.get(tip).unwrap().constraint_stack(),
        Some(ik)
    );
    for name in [
        "Chain length",
        "Pole target",
        "Pole angle",
        "Iterations",
        "Influence",
    ] {
        h.label(name);
    }
    close(tail(&h.studio.graph, tip), Vec3::X * 2.);
    h.key(Key::Z, Modifiers::CTRL);
    close(tail(&h.studio.graph, tip), Vec3::Y * 2.);
}

#[test]
fn constraint_bake_dialog_cancel_and_undo_apply_as_one_edit() {
    let mut h = Harness::new(vec2(1550., 1100.));
    let g = &mut h.studio.graph;
    let a = joint(g, None);
    let b = joint(g, Some(a));
    let goal = control(g, Vec3::new(1., 1., 0.));
    let ik = add(g, Ik, &[goal, b]);
    g.timeline.start = 5;
    g.timeline.end = 12;
    g.seek(7);
    h.studio.selected = vec![ik];
    let before = g.clone();
    for _ in 0..3 {
        h.frame(vec![]);
    }
    h.click(h.label("Bake to FK…"));
    h.label("8 samples");
    h.click(h.label("Cancel"));
    assert_eq!(h.studio.graph, before);
    h.click(h.label("Bake to FK…"));
    h.click(h.label("Bake FK keyframes"));
    for _ in 0..60 {
        h.frame(vec![]);
        if !h.studio.playback.baking_fk() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!h.studio.playback.baking_fk());
    assert_eq!(h.studio.graph.timeline.frame, 7);
    assert_eq!(settings(&mut h.studio.graph, ik).influence, 0.);
    close(tail(&h.studio.graph, b), Vec3::new(1., 1., 0.));
    h.frame(vec![Event::PointerMoved(pos2(285., 318.))]);
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(h.studio.graph, before);
}
