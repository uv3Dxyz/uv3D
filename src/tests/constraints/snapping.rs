use super::*;
use uv3d::parameters::ParameterRef;

fn channels(g: &mut Graph, id: NodeId) -> &mut Transform {
    match &mut g.get_mut(id).unwrap().kind {
        Kind::Bone(t) | Kind::Transform(t) => t,
        _ => unreachable!(),
    }
}

fn influence(g: &Graph, id: NodeId) -> f32 {
    let Kind::Constraint(c) = g.get(id).unwrap().kind else {
        unreachable!()
    };
    c.influence
}

fn same_pose(g: &Graph, before: &Graph, ids: &[NodeId]) {
    for &id in ids {
        let a = g.bone_space(Some(id), &[]).matrix;
        let b = before.bone_space(Some(id), &[]).matrix;
        assert!(
            a.abs_diff_eq(b, 1e-4),
            "bone {id}: {a:?} differs from {b:?}"
        );
    }
}

#[test]
fn round_trip_matches_all_joints_including_twist_and_preserves_rest_and_control_axes() {
    let mut g = Graph::empty();
    let base = joint(&mut g, None);
    *channels(&mut g, base) = Transform {
        pivot: [-1., 0.3, 0.4],
        rotation: [5., 37., -12.],
        scale: [1.5, 0.8, 2.],
        ..Default::default()
    };
    let arm = joint(&mut g, Some(base));
    channels(&mut g, arm).pivot_rotation = [8., 21., -35.];
    channels(&mut g, arm).rotation = [20., 39., 5.];
    let tip = joint(&mut g, Some(arm));
    channels(&mut g, tip).rotation = [-4., 25., 63.];
    let finger = joint(&mut g, Some(tip));
    let parent = joint(&mut g, None);
    channels(&mut g, parent).rotation = [12., -80., 32.];
    channels(&mut g, parent).scale = [2., 1., 0.8];
    let goal = joint(&mut g, Some(parent));
    let target = Transform {
        pivot: [0., 0.1, 0.],
        pivot_rotation: [18., 5., -20.],
        orientation: Orientation::Local,
        scale: [0.2; 3],
        rotation: [24., -15., 4.],
        ..Default::default()
    };
    *channels(&mut g, goal) = target;
    let pole = control(&mut g, Vec3::new(1.2, 0.5, -0.5));
    channels(&mut g, pole).orientation = Orientation::Active(Quat::from_rotation_x(0.7));
    let ik = add(&mut g, Ik, &[goal, pole, tip]);
    settings(&mut g, ik).ik.pole_angle = 67.;
    settings(&mut g, ik).influence = 0.;
    let before = g.clone();
    g.snap_ik(ik, SnapMode::Ik, false).unwrap();
    same_pose(&g, &before, &[base, arm, tip, finger]);
    assert_eq!(influence(&g, ik), 1.);
    let head = g.bone_space(Some(goal), &[]).matrix.w_axis.truncate();
    close(head, tail(&before, tip));
    let moved = *channels(&mut g, goal);
    assert_eq!(
        Transform {
            translation: [0.; 3],
            ..moved
        },
        target
    );
    assert_eq!(settings(&mut g, ik).ik.pole_angle, 67.);
    assert_ne!(g.get(pole).unwrap().kind, before.get(pole).unwrap().kind);
    channels(&mut g, goal).translation[1] += 0.3;
    let posed = g.clone();
    assert!(tail(&g, tip).distance(head) > 0.1);
    g.snap_ik(ik, SnapMode::Fk, false).unwrap();
    assert_eq!(influence(&g, ik), 0.);
    same_pose(&g, &posed, &[base, arm, tip, finger]);
    channels(&mut g, goal).translation[0] += 2.;
    same_pose(&g, &posed, &[arm, tip]);
    assert!(g.nodes.iter().all(|n| n.tracks.is_empty()));
    assert_eq!(channels(&mut g, arm).pivot_rotation, [8., 21., -35.]);
    g.validate().unwrap();
}

#[test]
fn snap_matches_a_transform_target_with_local_axes_and_child_of_inverse() {
    let mut g = Graph::empty();
    let a = joint(&mut g, None);
    let b = joint(&mut g, Some(a));
    channels(&mut g, b).rotation = [34., -22., 51.];
    let source = control(&mut g, Vec3::ZERO);
    channels(&mut g, source).rotation = [0., 0., -25.];
    let goal = g.add(
        Kind::Transform(Transform {
            pivot: [1., 2., 3.],
            orientation: Orientation::Local,
            ..Default::default()
        }),
        Some(source),
    );
    let parent = control(&mut g, Vec3::new(1., 3., -2.));
    channels(&mut g, parent).rotation = [50., 34., 21.];
    let child = add(&mut g, ChildOf, &[parent, goal]);
    settings(&mut g, child).inverse = g.parent_inverse(parent);
    settings(&mut g, child).influence = 0.8;
    channels(&mut g, parent).scale = [1.25, 0.5, 2.];
    channels(&mut g, parent).rotation = [-12., 47., -22.];
    let ik = add(&mut g, Ik, &[goal, b]);
    settings(&mut g, ik).influence = 0.;
    let before = g.clone();
    g.snap_ik(ik, SnapMode::Ik, false).unwrap();
    same_pose(&g, &before, &[a, b]);
    let t = pose(&g, goal);
    close(
        Vec3::from(t.pivot) + g.input_orientation(g.get(goal).unwrap()) * Vec3::from(t.translation),
        tail(&before, b),
    );
    g.validate().unwrap();
}

#[test]
fn partial_influence_long_chain_and_unreachable_goals_snap_both_ways() {
    for count in [1, 2, 5] {
        let mut g = Graph::empty();
        let mut bones = vec![];
        for i in 0..count {
            let b = joint(&mut g, bones.last().copied());
            channels(&mut g, b).rotation = [i as f32 * -14., 37., 20.];
            bones.push(b);
        }
        let tip = *bones.last().unwrap();
        let goal = control(&mut g, Vec3::new(4., -3., 12.));
        let ik = add(&mut g, Ik, &[goal, tip]);
        settings(&mut g, ik).ik.chain_length = 0;
        settings(&mut g, ik).ik.pole_angle = -52.;
        settings(&mut g, ik).influence = 0.44;
        for mode in [SnapMode::Ik, SnapMode::Fk] {
            let mut switched = g.clone();
            switched.snap_ik(ik, mode, false).unwrap();
            same_pose(&switched, &g, &bones);
            if mode == SnapMode::Ik {
                close(pose(&switched, goal).translation.into(), tail(&g, tip));
                assert_eq!(influence(&switched, ik), 1.);
            } else {
                assert_eq!(influence(&switched, ik), 0.);
            }
            switched.validate().unwrap();
        }
    }
}

#[test]
fn switching_preserves_straight_and_folded_limbs_and_parented_poles() {
    for angle in [0., 180., 110.] {
        let mut g = Graph::empty();
        let root = joint(&mut g, None);
        let tip = joint(&mut g, Some(root));
        channels(&mut g, root).rotation = [40., 10., 28.];
        channels(&mut g, tip).rotation[2] = angle;
        let pole = joint(&mut g, None);
        let goal = joint(&mut g, Some(pole));
        let ik = add(&mut g, Ik, &[goal, pole, tip]);
        g.toggle_mute(&[ik]);
        let before = g.clone();
        g.snap_ik(ik, SnapMode::Ik, false).unwrap();
        assert!(!g.get(ik).unwrap().muted);
        same_pose(&g, &before, &[root, tip]);
        close(
            g.bone_space(Some(goal), &[]).matrix.w_axis.truncate(),
            tail(&before, tip),
        );
        g.validate().unwrap();
    }
}

#[test]
fn blocked_switch_leaves_pose_drivers_and_animation_untouched() {
    let mut g = Graph::empty();
    let a = joint(&mut g, None);
    let b = joint(&mut g, Some(a));
    let goal = control(&mut g, Vec3::X);
    let pole = control(&mut g, Vec3::Z);
    let ik = add(&mut g, Ik, &[goal, pole, b]);
    settings(&mut g, ik).influence = 0.;
    channels(&mut g, b).rotation[2] = 45.;
    let link = ParameterRef::new(pole, "translation_x");
    g.bind_parameter(&link, Some(ParameterRef::new(a, "translation_x")))
        .unwrap();
    let before = g.clone();
    assert!(g.snap_ik(ik, SnapMode::Ik, true).is_err());
    assert_eq!(g, before);
    g.bind_parameter(&link, None).unwrap();
    let influence = ParameterRef::new(ik, "influence");
    g.bind_parameter(&influence, Some(ParameterRef::new(goal, "translation_y")))
        .unwrap();
    let before = g.clone();
    assert!(
        g.snap_ik(ik, SnapMode::Ik, true)
            .unwrap_err()
            .contains("driven")
    );
    assert_eq!(g, before);
    g.bind_parameter(&influence, None).unwrap();
    let limit = add(&mut g, LimitLocation, &[goal]);
    settings(&mut g, limit).max = [0.; 3];
    let before = g.clone();
    assert!(g.snap_ik(ik, SnapMode::Ik, true).is_err());
    assert_eq!(g, before);
    g.disconnect(ik, 1);
    assert!(
        g.snap_ik(ik, SnapMode::Ik, false)
            .unwrap_err()
            .contains("target")
    );
    g.validate().unwrap();
}

#[test]
fn switching_in_the_inspector_is_undoable_and_shift_click_records() {
    let mut h = Harness::new(vec2(1580., 1260.));
    let g = &mut h.studio.graph;
    let arm = joint(g, None);
    let hand = joint(g, Some(arm));
    let goal = control(g, Vec3::new(1., 1., 0.));
    let ik = add(g, Ik, &[goal, hand]);
    g.seek(15);
    let original = g.clone();
    h.studio.selected = vec![ik];
    for _ in 0..3 {
        h.frame(vec![]);
    }
    h.click(h.label("Snap to FK"));
    same_pose(&h.studio.graph, &original, &[arm, hand]);
    assert_eq!(influence(&h.studio.graph, ik), 0.);
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(h.studio.graph, original);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(h.label("Snap to FK"));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(!h.studio.graph.get(ik).unwrap().tracks.is_empty());
    h.studio.graph.seek(14);
    assert_eq!(influence(&h.studio.graph, ik), 1.);
    h.studio.graph.seek(15);
    assert_eq!(influence(&h.studio.graph, ik), 0.);
    same_pose(&h.studio.graph, &original, &[arm, hand]);
    h.studio.selected = vec![hand];
    for _ in 0..3 {
        h.frame(vec![]);
    }
    h.click(h.label("Snap to IK"));
    assert_eq!(influence(&h.studio.graph, ik), 1.);
    same_pose(&h.studio.graph, &original, &[arm, hand]);
}

#[test]
fn animated_limb_survives_an_ik_fk_round_trip_at_every_frame() {
    let mut g = Studio::read_project(std::path::Path::new("examples/IK.uv"))
        .unwrap()
        .graph;
    let ik = g.nodes.iter().find(|n| n.ik()).unwrap().id;
    let tip = g.constraint_owners(ik).next().unwrap();
    let bones = [tip.inputs[0].unwrap(), tip.id];
    for frame in g.timeline.start..=g.timeline.end {
        g.seek(frame);
        let mut candidate = g.clone();
        for mode in [SnapMode::Fk, SnapMode::Ik] {
            candidate.snap_ik(ik, mode, false).unwrap();
            same_pose(&candidate, &g, &bones);
        }
    }
}

#[test]
fn snapping_uses_the_nearest_euler_turn_and_rejects_shared_stacks() {
    let mut g = Graph::empty();
    let bone = joint(&mut g, None);
    channels(&mut g, bone).rotation[2] = 359.;
    let goal = control(&mut g, Quat::from_rotation_z(2f32.to_radians()) * Vec3::Y);
    let ik = add(&mut g, Ik, &[goal, bone]);
    g.snap_ik(ik, SnapMode::Fk, false).unwrap();
    assert!((channels(&mut g, bone).rotation[2] - 362.).abs() < 1e-4);
    let other = joint(&mut g, None);
    assert!(g.connect(ik, other, 2));
    let before = g.clone();
    assert!(g.snap_ik(ik, SnapMode::Ik, true).is_err());
    assert_eq!(g, before);
}
