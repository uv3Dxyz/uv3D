use super::*;
use crate::graph::Orientation;
use glam::Vec3;

pub(super) fn cube() -> Harness {
    let mut h = Harness::new(vec2(1440., 920.));
    h.only_cube();
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h
}

pub(super) fn result(h: &Harness) -> Transform {
    let node = h
        .studio
        .graph
        .get(
            h.studio
                .graph
                .transform_output(*h.studio.selected.last().unwrap()),
        )
        .unwrap();
    let Kind::Transform(t) = node.kind else {
        panic!("expected a Transform node")
    };
    t
}

pub(super) fn begin(h: &mut Harness, mode: Key, axis: Key, shift: bool) {
    h.key(mode, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.key(
        axis,
        if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        },
    );
}

#[test]
fn transform_expressions_keep_hotkeys_out_and_validate_each_axis() {
    let mut h = cube();
    let press = |key| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![
        press(Key::G),
        Event::Text("g".into()),
        press(Key::X),
        Event::Text("x".into()),
        Event::Text("2*(4-1)".into()),
        press(Key::Enter),
    ]);
    assert_eq!(result(&h).translation, [6., 0., 0.]);
    let mut h = cube();
    begin(&mut h, Key::S, Key::Z, true);
    h.frame(vec![Event::Paste("sqrt(4)/4".into())]);
    h.key(Key::Tab, Modifiers::NONE);
    h.frame(vec![Event::Text("1/0".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.key(Key::Backspace, Modifiers::NONE);
    h.frame(vec![Event::Text("4".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(result(&h).scale, [0.5, 0.25, 1.]);
    let mut h = cube();
    begin(&mut h, Key::R, Key::Y, false);
    number(&mut h, "degrees(pi/4)");
    assert_eq!(result(&h).rotation, [0., 45., 0.]);
}

fn number(h: &mut Harness, value: &str) {
    h.frame(vec![Event::Text(value.into())]);
    h.key(Key::Enter, Modifiers::NONE);
}

fn choose(h: &mut Harness, current: &str, choice: &str) {
    h.click(h.label(current));
    h.click(h.label(choice));
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
}

pub(super) fn toggle_pivot(h: &mut Harness) {
    let node = h
        .studio
        .graph
        .get(*h.studio.selected.last().unwrap())
        .unwrap();
    let label = if node.bone() {
        "Edit Rest Pose"
    } else {
        "Edit Pivot"
    };
    h.click(h.label(label));
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
}

fn rotated_cube() -> Harness {
    let mut h = cube();
    begin(&mut h, Key::R, Key::Z, false);
    number(&mut h, "90");
    h
}

#[test]
fn wiring_a_transform_inherits_the_input_mode_and_selection() {
    let mut h = cube();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    h.studio.selected.clear();
    let transform = h.add("Transform");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(!h.studio.objects.editing(transform));
    let dst = h.node(transform);
    let socket = dst.left_top() + vec2(dst.width() / 3., 0.);
    h.drag(PointerButton::Primary, h.node(cube).center_bottom(), socket);
    assert_eq!(
        h.studio.graph.get(transform).unwrap().primary_input(),
        Some(cube)
    );
    assert!(h.studio.objects.editing(transform));
    assert_eq!(h.studio.objects.domain(transform), Element::Edge);
    assert_eq!(h.studio.objects.count(), 12);
}

#[test]
fn transform_inherits_edit_selection_and_sculpt_mode_through_a_stack() {
    use crate::viewport::Mode;
    let mut h = cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    let layer = h.add("Transform");
    assert_eq!(h.studio.objects.mode(layer), Mode::Edit);
    assert_eq!(h.studio.objects.domain(layer), Element::Face);
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    begin(&mut h, Key::G, Key::Z, false);
    number(&mut h, "0.5");
    let masked = h.studio.selected[0];
    assert_ne!(masked, layer);
    assert_eq!(
        h.studio.graph.get(masked).unwrap().primary_input(),
        Some(layer)
    );
    assert_eq!(result(&h).translation, [0., 0., 0.5]);
    let sculpt = h.add("Sculpt");
    h.add("Transform");
    let last = h.add("Transform");
    assert_eq!(h.studio.objects.mode(last), Mode::Sculpt);
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(last), Mode::Object);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(last), Mode::Sculpt);
    assert!(h.studio.objects.brushes.contains_key(&sculpt));
    h.studio.objects.validate(&h.studio.graph).unwrap();
    h.studio.graph.disconnect(last, 0);
    h.frame(vec![]);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(last), Mode::Object);
}

#[test]
fn pivot_toggle_moves_and_rotates_without_a_mesh_selection_or_scale() {
    let mut h = cube();
    let id = h.add("Transform");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    begin(&mut h, Key::G, Key::Y, false);
    number(&mut h, "0.5");
    toggle_pivot(&mut h);
    assert!(!h.studio.objects.editing(id));
    assert!(h.studio.objects.pivot_edit(id));
    h.label("Pivot Location");
    h.label("Pivot Rotation");
    assert_eq!(h.studio.objects.count(), 0);
    begin(&mut h, Key::G, Key::X, false);
    number(&mut h, "1");
    let moved = h.studio.graph.clone();
    begin(&mut h, Key::R, Key::Z, false);
    h.frame(vec![Event::Text("90".into())]);
    assert_eq!(h.studio.graph, moved);
    assert_eq!(
        h.studio
            .objects
            .preview_transform(id)
            .unwrap()
            .pivot_rotation,
        [0., 0., 90.]
    );
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, moved);
    begin(&mut h, Key::R, Key::Z, false);
    number(&mut h, "90");
    let rotated = h.studio.graph.clone();
    assert_eq!(
        result(&h),
        Transform {
            translation: [0., 0.5, 0.],
            pivot: [1., 0., 0.],
            pivot_rotation: [0., 0., 90.],
            ..Default::default()
        }
    );
    h.key(Key::S, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    assert_eq!(h.studio.graph, rotated);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, moved);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, rotated);
    toggle_pivot(&mut h);
    // Scale along the pivot's rotated X axis, which now points along Y.
    begin(&mut h, Key::S, Key::X, false);
    h.key(Key::X, Modifiers::NONE);
    number(&mut h, "2");
    assert_eq!(result(&h).scale, [2., 1., 1.]);
    let m = h.studio.graph.evaluate().parts[0].model;
    assert!(m.transform_vector3(Vec3::Y).abs_diff_eq(Vec3::Y * 2., 1e-5));
    assert!(m.transform_vector3(Vec3::X).abs_diff_eq(Vec3::X, 1e-5));
    begin(&mut h, Key::R, Key::Z, false);
    number(&mut h, "90");
    let m = h.studio.graph.evaluate().parts[0].model;
    assert!(
        m.transform_point3(Vec3::X)
            .abs_diff_eq(Vec3::new(1., 0.5, 0.), 1e-5)
    );
    assert!(
        m.transform_point3(Vec3::ZERO)
            .abs_diff_eq(Vec3::new(1., -0.5, 0.), 1e-5)
    );
    assert_eq!(h.studio.graph.nodes.len(), 2);
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(result(&h).pivot, [1., 0., 0.]);
    assert_eq!(result(&h).pivot_rotation, [0., 0., 90.]);
}

#[test]
fn transform_shortcuts_work_through_a_visible_consumer_and_keep_the_node_and_wires() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.node(2).center());
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    let mut expected = h.studio.graph.clone();
    for (mode, axis, n) in [
        (Key::G, Key::X, "2"),
        (Key::G, Key::X, "-1"),
        (Key::R, Key::Z, "30"),
        (Key::R, Key::Z, "60"),
        // After the quarter turn, world Y stretches the node's X axis.
        (Key::S, Key::Y, "2"),
        (Key::S, Key::X, "3"),
    ] {
        begin(&mut h, mode, axis, false);
        number(&mut h, n);
    }
    let transform = Transform {
        translation: [1., 0., 0.],
        rotation: [0., 0., 90.],
        scale: [2., 3., 1.],
        ..Default::default()
    };
    expected.get_mut(2).unwrap().kind = Kind::Transform(transform);
    assert_eq!(h.studio.graph, expected);
    assert_eq!(h.studio.selected, [2]);
    let model = h.studio.graph.evaluate().parts[0].model;
    assert!(
        model
            .transform_point3(Vec3::X)
            .abs_diff_eq(Vec3::new(1., 2., 0.), 1e-5)
    );
    begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("5".into())]);
    h.drag(PointerButton::Secondary, pos2(400., 410.), pos2(400., 410.));
    assert_eq!(h.studio.graph, expected);
    toggle_pivot(&mut h);
    begin(&mut h, Key::G, Key::X, false);
    number(&mut h, "1");
    expected.get_mut(2).unwrap().kind = Kind::Transform(Transform {
        pivot: [1., 0., 0.],
        ..transform
    });
    assert_eq!(h.studio.graph, expected);
    let model = h.studio.graph.evaluate().parts[0].model;
    assert!(
        model
            .transform_point3(Vec3::X)
            .abs_diff_eq(Vec3::X * 2., 1e-5)
    );
}

#[test]
fn masked_transform_keeps_its_attribute_and_selection_when_editing_the_pivot() {
    let mut h = cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    begin(&mut h, Key::G, Key::X, false);
    number(&mut h, "1");
    let id = h.studio.graph.transform_output(h.studio.selected[0]);
    h.studio.selected = vec![id];
    h.frame(vec![]);
    let mut expected = h.studio.graph.clone();
    assert!(expected.get(id).unwrap().inputs[1].is_some());
    assert!(h.studio.objects.editing(id));
    toggle_pivot(&mut h);
    begin(&mut h, Key::G, Key::Y, false);
    number(&mut h, "2");
    begin(&mut h, Key::R, Key::X, false);
    number(&mut h, "30");
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Tab, Modifiers::NONE);
    begin(&mut h, Key::G, Key::X, false);
    number(&mut h, "0.5");
    expected.get_mut(id).unwrap().kind = Kind::Transform(Transform {
        translation: [1.5, 0., 0.],
        pivot: [-1., 1., 1.],
        pivot_rotation: [30., 0., 0.],
        ..Default::default()
    });
    assert_eq!(h.studio.graph, expected);
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    assert_eq!(mesh.vertices[4].position, [0.5, -1., 1.]);
    assert_eq!(mesh.vertices[5].position, [1., -1., 1.]);
}

#[test]
fn gizmo_drags_with_edit_pivot_enabled_control_only_the_pivot() {
    let mut h = cube();
    let id = h.add("Transform");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    toggle_pivot(&mut h);
    h.drag(PointerButton::Primary, pos2(548., 535.), pos2(605., 542.));
    let t = result(&h);
    assert!(t.pivot[0] > 0.);
    assert_eq!(t.pivot[1..], [0., 0.]);
    assert_eq!(t.translation, [0.; 3]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(result(&h), Transform::default());
    h.click(pos2(30., 216.));
    h.drag(PointerButton::Primary, pos2(515., 516.), pos2(460., 513.));
    let t = result(&h);
    assert_ne!(t.pivot_rotation, [0.; 3]);
    assert_eq!(t.rotation, [0.; 3]);
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(h.studio.graph.nodes.len(), 2);
}

#[test]
fn local_node_keeps_following_its_upstream_rotation_after_an_in_place_move() {
    let mut h = rotated_cube();
    let parent = h.studio.graph.transform_output(h.studio.selected[0]);
    let id = h.studio.graph.add_transform(
        parent,
        Transform {
            orientation: Orientation::Local,
            ..Default::default()
        },
        None,
    );
    h.studio.selected = vec![id];
    h.frame(vec![]);
    begin(&mut h, Key::G, Key::X, false);
    h.key(Key::X, Modifiers::NONE);
    number(&mut h, "2");
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(result(&h).orientation, Orientation::Local);
    let position = |h: &Harness| h.studio.graph.evaluate().parts[0].model.w_axis.truncate();
    assert!(position(&h).abs_diff_eq(Vec3::Y * 2., 1e-5));
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(parent).unwrap().kind else {
        unreachable!()
    };
    t.rotation[2] = 0.;
    assert!(position(&h).abs_diff_eq(Vec3::X * 2., 1e-5));
}

#[test]
fn repeated_axis_uses_the_rotated_object_frame_for_all_three_tools() {
    for mode in [Key::G, Key::R, Key::S] {
        let mut h = rotated_cube();
        let id = h.studio.selected[0];
        begin(&mut h, mode, Key::X, false);
        h.key(Key::X, Modifiers::NONE);
        assert!(h.labels.iter().any(|(label, _)| label.contains("Local X")));
        number(&mut h, if mode == Key::R { "90" } else { "2" });
        assert_eq!(h.studio.selected, [id]);
        assert_eq!(result(&h).orientation, Orientation::Global);
        let model = h.studio.graph.evaluate().parts[0].model;
        match mode {
            Key::G => {
                assert!(
                    model
                        .transform_point3(Vec3::ZERO)
                        .abs_diff_eq(Vec3::Y * 2., 0.0001)
                );
                // The existing node stores the local gesture in its original space.
                assert_eq!(result(&h).rotation, [0., 0., 90.]);
                assert!(Vec3::from(result(&h).translation).abs_diff_eq(Vec3::Y * 2., 0.0001));
            }
            Key::R => assert!(
                model
                    .transform_vector3(Vec3::Y)
                    .abs_diff_eq(Vec3::Z, 0.0001)
            ),
            _ => {
                assert!(
                    model
                        .transform_vector3(Vec3::X)
                        .abs_diff_eq(Vec3::Y * 2., 0.0001)
                );
                assert!(
                    model
                        .transform_vector3(Vec3::Y)
                        .abs_diff_eq(-Vec3::X, 0.0001)
                );
            }
        }
    }
}

#[test]
fn local_toolbar_rotates_the_move_gizmo_and_global_mode_can_be_restored() {
    let mut h = rotated_cube();
    choose(&mut h, "Global", "Local");
    assert_eq!(h.studio.objects.settings.orientation, Orientation::Local);
    let camera = h.studio.camera.clone();
    // At 90 degrees about Z, the local red arrow points along world Y.
    h.drag(PointerButton::Primary, pos2(501., 485.), pos2(535., 440.));
    let t = result(&h);
    assert_eq!(t.orientation, Orientation::Global);
    assert!(t.translation[1] > 0.);
    assert!(t.translation[0].abs() < 0.0001);
    assert_eq!(t.translation[2], 0.);
    assert!(h.studio.camera == camera);
    choose(&mut h, "Local", "Global");
    begin(&mut h, Key::G, Key::X, false);
    number(&mut h, "1");
    assert_eq!(result(&h).orientation, Orientation::Global);
    assert!((h.studio.graph.evaluate().parts[0].model.w_axis.x - 1.).abs() < 0.0001);
}

#[test]
fn local_plane_transform_only_deforms_the_mask_in_edit_mode() {
    let mut h = rotated_cube();
    h.add("Material");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    begin(&mut h, Key::G, Key::Y, true);
    h.key(Key::Y, Modifiers::SHIFT);
    number(&mut h, "3");
    let scene = h.studio.graph.evaluate();
    let part = &scene.parts[0];
    assert_eq!(part.deformations.len(), 1);
    assert_eq!(&*part.deformations[0].vertices, &[0, 2, 4, 6]);
    let mesh = h.studio.objects.mesh(&scene, None);
    let position = |i: usize| {
        part.model
            .transform_point3(mesh.vertices[i].position.into())
    };
    assert!(position(0).abs_diff_eq(Vec3::new(1., 2., -1.), 0.0001));
    assert!(position(1).abs_diff_eq(Vec3::new(1., 1., -1.), 0.0001));
}

#[test]
fn shared_local_axes_follow_the_active_object_and_individual_axes_follow_each_object() {
    for individual in [false, true] {
        let mut h = rotated_cube();
        let active = h.studio.selected[0];
        let other = h.add("Cube");
        h.studio.selected = vec![other, active];
        h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
        if individual {
            choose(&mut h, "Median Point", "Individual Origins");
        }
        begin(&mut h, Key::G, Key::X, false);
        h.key(Key::X, Modifiers::NONE);
        number(&mut h, "2");
        let scene = h.studio.graph.evaluate();
        let origin = |i: usize| {
            scene
                .parts
                .iter()
                .find(|p| p.owner == h.studio.graph.transform_output(h.studio.selected[i]))
                .unwrap()
                .model
                .w_axis
                .truncate()
        };
        let expected = if individual { Vec3::X } else { Vec3::Y };
        assert!(origin(0).abs_diff_eq(expected * 2., 0.0001));
        assert!(origin(1).abs_diff_eq(Vec3::Y * 2., 0.0001));
    }
}

#[test]
fn a_join_has_one_local_frame_even_when_its_inputs_are_rotated() {
    let mut h = rotated_cube();
    h.add("Cube");
    h.add("Join Mesh");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    begin(&mut h, Key::R, Key::Y, false);
    number(&mut h, "90");
    begin(&mut h, Key::G, Key::Z, false);
    h.key(Key::Z, Modifiers::NONE);
    number(&mut h, "2");
    let scene = h.studio.graph.evaluate();
    assert_eq!(scene.parts.len(), 2);
    for part in scene.parts {
        assert!(
            part.model
                .w_axis
                .truncate()
                .abs_diff_eq(Vec3::X * 2., 0.0001)
        );
    }
}

#[test]
fn object_pivots_distinguish_median_active_origin_and_cursor() {
    for (mode, expected) in [
        ("Median Point", [-2., 6.]),
        ("Individual Origins", [0., 4.]),
        ("Active Element", [-4., 4.]),
        ("3D Cursor", [0., 8.]),
    ] {
        let mut h = cube();
        let first = h.studio.selected[0];
        let other = h.add("Cube");
        let second = h.studio.graph.add_transform(
            other,
            Transform {
                translation: [4., 0., 0.],
                ..Default::default()
            },
            None,
        );
        h.studio.selected = vec![first, second];
        h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
        if mode != "Median Point" {
            choose(&mut h, "Median Point", mode);
        }
        begin(&mut h, Key::S, Key::X, false);
        number(&mut h, "2");
        let scene = h.studio.graph.evaluate();
        assert_eq!(scene.parts.len(), 2);
        for (&id, x) in h.studio.selected.iter().zip(expected) {
            let part = scene
                .parts
                .iter()
                .find(|p| p.owner == h.studio.graph.transform_output(id))
                .unwrap();
            assert_eq!(part.model.w_axis.x, x, "{mode}");
        }
    }
}

#[test]
fn active_element_uses_last_clicked_vertex_even_if_its_index_is_lower() {
    let mut h = cube();
    choose(&mut h, "Median Point", "Active Element");
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(581., 432.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos2(294., 420.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(h.studio.objects.count(), 2);
    begin(&mut h, Key::S, Key::X, false);
    number(&mut h, "2");
    assert_eq!(result(&h).pivot, [-1., -1., 1.]);
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    assert_eq!(mesh.vertices[4].position, [-1., -1., 1.]);
    assert_eq!(mesh.vertices[5].position, [3., -1., 1.]);
}

#[test]
fn individual_origins_partition_disconnected_edges_in_one_attribute() {
    let mut h = cube();
    choose(&mut h, "Median Point", "Individual Origins");
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.click(pos2(433., 426.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos2(437., 701.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    begin(&mut h, Key::S, Key::X, false);
    h.key(Key::X, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    number(&mut h, "2");
    let scene = h.studio.graph.evaluate();
    assert_eq!(scene.parts[0].deformations.len(), 2);
    assert_eq!(h.studio.graph.nodes.len(), 3);
    let mesh = h.studio.objects.mesh(&scene, None);
    assert_eq!(mesh.vertices[0].position, [-2., -1., -1.]);
    assert_eq!(mesh.vertices[5].position, [2., -1., 1.]);
    assert_eq!(mesh.vertices[6].position, [-1., 1., 1.]);
}

#[test]
fn shift_right_click_places_a_surface_cursor_and_reset_preserves_the_node() {
    let mut h = cube();
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    let hit = pos2(415., 500.);
    h.drag(PointerButton::Secondary, hit, hit);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let cursor = h.studio.objects.settings.cursor;
    assert!((cursor.y + 1.).abs() < 0.001, "{cursor:?}");
    choose(&mut h, "Median Point", "3D Cursor");
    begin(&mut h, Key::R, Key::Z, false);
    number(&mut h, "90");
    let model = h.studio.graph.evaluate().parts[0].model;
    assert!(model.transform_point3(cursor).abs_diff_eq(cursor, 0.0001));
    h.click(h.label("3D Cursor"));
    h.click(h.label("Reset cursor to origin"));
    assert_eq!(h.studio.objects.settings.cursor, Vec3::ZERO);
    assert_eq!(result(&h).pivot, cursor.to_array());
}

#[test]
fn edit_mode_middle_drag_and_wheel_navigate_without_editing() {
    let mut h = cube();
    h.key(Key::Tab, Modifiers::NONE);
    let graph = h.studio.graph.clone();
    let from = pos2(415., 500.);
    let to = pos2(485., 460.);
    h.drag(PointerButton::Middle, from, to);
    let orbit = h.studio.camera.clone();
    assert!(orbit != Viewport::default());
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.drag(PointerButton::Middle, from, to);
    let pan = h.studio.camera.clone();
    assert!(pan != orbit);
    h.frame(vec![
        Event::ModifiersChanged(Modifiers::NONE),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., 30.),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!(h.studio.camera != pan);
    assert_eq!(h.studio.graph, graph);
    assert_eq!(h.studio.objects.count(), 0);
}

#[test]
fn signed_distances_degrees_and_scales_lock_to_each_axis() {
    for (i, key) in [Key::X, Key::Y, Key::Z].into_iter().enumerate() {
        for mode in [Key::G, Key::R, Key::S] {
            let mut h = cube();
            begin(&mut h, mode, key, false);
            h.frame(vec![Event::Text("-2.25".into())]);
            h.frame(vec![Event::PointerMoved(pos2(580., 620.))]);
            h.key(Key::Enter, Modifiers::NONE);
            let t = result(&h);
            let mut expected = Transform::default();
            match mode {
                Key::G => expected.translation[i] = -2.25,
                Key::R => expected.rotation[i] = -2.25,
                Key::S => expected.scale[i] = -2.25,
                _ => unreachable!(),
            }
            assert_eq!(t, expected);
            assert_eq!(h.studio.graph.nodes.len(), 2);
        }
    }
}

#[test]
fn plane_constraints_keep_the_excluded_component_unchanged() {
    for (axis, key) in [Key::X, Key::Y, Key::Z].into_iter().enumerate() {
        for mode in [Key::G, Key::R, Key::S] {
            let mut h = cube();
            begin(&mut h, mode, key, true);
            h.frame(vec![Event::PointerMoved(pos2(400., 420.))]);
            h.click(pos2(465., 490.));
            let t = result(&h);
            assert_eq!(t.translation[axis], 0.);
            assert_eq!(t.rotation[axis], 0.);
            assert_eq!(t.scale[axis], 1.);
            assert_ne!(t, Transform::default());
            h.key(Key::Z, Modifiers::COMMAND);
            begin(&mut h, mode, key, true);
            h.frame(vec![Event::Text("2".into())]);
            h.key(Key::Tab, Modifiers::NONE);
            h.frame(vec![Event::Text("-3".into())]);
            h.key(Key::Enter, Modifiers::NONE);
            let t = result(&h);
            let values = match mode {
                Key::G => t.translation,
                Key::R => t.rotation,
                _ => t.scale,
            };
            let mut expected = [if mode == Key::S { 1. } else { 0. }; 3];
            for (i, v) in (0..3).filter(|&i| i != axis).zip([2., -3.]) {
                expected[i] = v;
            }
            assert_eq!(values, expected);
        }
    }
}

#[test]
fn editing_numeric_input_does_not_duplicate_native_key_and_text_events() {
    let mut h = cube();
    begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![
        Event::Key {
            key: Key::Num2,
            physical_key: Some(Key::Num2),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text("2".into()),
    ]);
    h.key(Key::Period, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::Backspace, Modifiers::NONE);
    h.key(Key::Num5, Modifiers::NONE);
    h.key(Key::Minus, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(result(&h).translation, [-2.5, 0., 0.]);
}

#[test]
fn invalid_entry_can_be_edited_and_escape_never_commits() {
    let mut h = cube();
    let before = h.studio.graph.clone();
    begin(&mut h, Key::S, Key::Z, true);
    h.frame(vec![Event::Text("-".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.frame(vec![Event::Text("0,25".into())]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    begin(&mut h, Key::S, Key::Z, true);
    h.frame(vec![Event::Text("0,25".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(result(&h).scale, [0.25, 0.25, 1.]);
}

#[test]
fn zero_scale_allows_subsequent_masked_edits_and_nonuniform_bounds_fit_all_axes() {
    let mut h = cube();
    begin(&mut h, Key::S, Key::Z, false);
    h.key(Key::Num0, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    let output = h.studio.graph.transform_output(h.studio.selected[0]);
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    assert!(mesh.vertices.iter().all(|v| v.position[2] == 0.));
    let mask = vertex_mask(&scene.parts[0], 0);
    h.studio.graph.add_transform(
        output,
        Transform {
            translation: [0., 0., 1.],
            ..Default::default()
        },
        Some(mask),
    );
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    assert_eq!(mesh.vertices[0].position, [-1., -1., 1.]);
    assert!(scene.parts[0].model.is_finite());
    let mut h = cube();
    begin(&mut h, Key::S, Key::Y, false);
    h.frame(vec![Event::Text("10".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    assert!(scene.bounds(&mesh).unwrap().1 >= 10.);
}

#[test]
fn viewport_handles_move_rotate_and_scale_without_orbiting() {
    for (button, start, end) in [
        (None, pos2(548., 535.), pos2(605., 542.)),
        (Some(216.), pos2(515., 516.), pos2(460., 513.)),
        (Some(248.), pos2(561., 536.), pos2(632., 541.)),
    ] {
        let mut h = cube();
        if let Some(y) = button {
            h.click(pos2(30., y));
        }
        let camera = h.studio.camera.clone();
        h.drag(PointerButton::Primary, start, end);
        assert!(h.studio.camera == camera);
        let t = result(&h);
        match button {
            None => {
                assert!(t.translation[0] > 0.);
                assert_eq!(&t.translation[1..], &[0., 0.]);
            }
            Some(216.) => {
                assert!(t.rotation[2].abs() > 1.);
                assert_eq!(&t.rotation[..2], &[0., 0.]);
            }
            _ => {
                assert!(t.scale[0] > 1.);
                assert_eq!(&t.scale[1..], &[1., 1.]);
            }
        }
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.graph.nodes.len(), 1);
    }
}

#[test]
fn gizmo_and_typed_transform_use_the_same_vertex_mask() {
    for typed in [true, false] {
        let mut h = cube();
        h.key(Key::Tab, Modifiers::NONE);
        h.click(pos2(294., 420.));
        if typed {
            begin(&mut h, Key::G, Key::X, false);
            h.frame(vec![Event::Text("1.5".into())]);
            h.key(Key::Enter, Modifiers::NONE);
        } else {
            h.drag(PointerButton::Primary, pos2(364., 426.), pos2(390., 434.));
        }
        let t = result(&h);
        assert!(t.translation[0] > 0.);
        assert_eq!(t.translation[1], 0.);
        assert_eq!(t.translation[2], 0.);
        assert_eq!(h.studio.graph.nodes.len(), 3);
        let scene = h.studio.graph.evaluate();
        assert_eq!(&*scene.parts[0].deformations[0].vertices, &[4]);
        let mesh = h.studio.objects.mesh(&scene, None);
        assert!(
            Vec3::from(mesh.vertices[4].position)
                .abs_diff_eq(Vec3::new(t.translation[0] - 1., -1., 1.), 0.0001)
        );
        assert_eq!(mesh.vertices[5].position, [1., -1., 1.]);
    }
}

#[test]
fn top_view_scale_along_the_view_axis_and_unlock_with_a_third_press() {
    let mut h = cube();
    h.click(h.label("Z"));
    h.frame(vec![Event::PointerMoved(pos2(580., 490.))]);
    begin(&mut h, Key::S, Key::Z, false);
    h.click(pos2(690., 490.));
    let t = result(&h);
    assert_eq!(t.scale[..2], [1., 1.]);
    assert!(t.scale[2] > 1.8);
    begin(&mut h, Key::S, Key::X, true);
    h.key(Key::X, Modifiers::SHIFT);
    h.key(Key::X, Modifiers::SHIFT);
    h.frame(vec![Event::PointerGone, Event::Text("0.5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(result(&h).scale, [0.5, 0.5, t.scale[2] * 0.5]);
}

#[test]
fn plane_grips_use_both_axes_and_cancelled_drags_leave_no_node() {
    let grip = pos2(508., 510.);
    let end = pos2(580., 470.);
    let mut h = cube();
    let before = h.studio.graph.clone();
    for cancel in [Key::Escape, Key::Minus] {
        h.pointer_button(PointerButton::Primary, grip, true);
        h.frame(vec![Event::PointerMoved(end)]);
        assert!(h.studio.objects.busy());
        h.key(cancel, Modifiers::NONE);
        h.pointer_button(PointerButton::Primary, end, false);
        h.frame(vec![]);
        assert!(!h.studio.objects.busy());
        assert_eq!(h.studio.graph, before);
    }
    h.drag(PointerButton::Primary, grip, end);
    let t = result(&h);
    assert_ne!(t.translation[0], 0.);
    assert_ne!(t.translation[1], 0.);
    assert_eq!(t.translation[2], 0.);
}

#[test]
fn rotating_a_face_uses_the_average_of_its_four_vertices() {
    let mut h = cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    begin(&mut h, Key::R, Key::Z, false);
    h.frame(vec![Event::Text("90".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let t = result(&h);
    assert_eq!(t.pivot, [0., -1., 0.]);
    assert_eq!(t.rotation, [0., 0., 90.]);
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    let rotated = Vec3::from(mesh.vertices[4].position);
    assert!(rotated.abs_diff_eq(Vec3::new(0., -2., 1.), 0.0001));
}

#[test]
fn fast_numeric_entry_keeps_the_vertex_selection() {
    let mut h = cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    let press = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![
        press(Key::G),
        press(Key::Y),
        press(Key::Num2),
        Event::Text("2".into()),
        press(Key::Enter),
    ]);
    assert_eq!(result(&h).translation, [0., 2., 0.]);
    assert_eq!(
        h.studio.objects.domain(h.studio.selected[0]),
        Element::Vertex
    );
}
