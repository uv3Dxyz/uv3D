use super::{
    transforms::{begin, cube, result},
    *,
};
use glam::Vec3;

const START: Pos2 = pos2(340., 410.);
const CORNER: Pos2 = pos2(294., 420.);

fn mode(h: &mut Harness, name: &str) {
    h.click(pos2(707., 70.));
    h.click(h.label(name));
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(START)]);
    h.key(Key::Tab, Modifiers::SHIFT);
    assert!(h.studio.objects.snapping.enabled);
    assert_eq!(h.studio.objects.snapping.mode.name(), name);
}

fn pair(name: &str) -> Harness {
    let mut h = cube();
    let second = h.add("Cube");
    let moving = h.studio.graph.add_transform(
        second,
        Transform {
            translation: [-2.4, 0., 0.],
            ..Default::default()
        },
        None,
    );
    h.studio.selected = vec![moving];
    h.frame(vec![]);
    mode(&mut h, name);
    h
}

fn origin(h: &Harness) -> Vec3 {
    let scene = h.studio.graph.evaluate();
    scene
        .parts
        .iter()
        .find(|p| p.owner == h.studio.graph.transform_output(h.studio.selected[0]))
        .unwrap()
        .model
        .w_axis
        .truncate()
}

#[test]
fn shift_tab_toggles_without_changing_edit_mode_or_opening_search() {
    let mut h = cube();
    let id = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::SHIFT);
    assert!(h.studio.objects.snapping.enabled);
    assert!(!h.studio.objects.editing(id));
    assert!(!Popup::is_any_open(&h.ctx));
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Tab, Modifiers::SHIFT);
    assert!(!h.studio.objects.snapping.enabled);
    assert!(h.studio.objects.editing(id));
    h.click(pos2(681., 70.));
    assert!(h.studio.objects.snapping.enabled);
    h.frame(vec![Event::PointerMoved(h.rect("canvas").center())]);
    h.key(Key::Tab, Modifiers::SHIFT);
    assert!(h.studio.objects.snapping.enabled);
}

#[test]
fn ctrl_temporarily_inverts_both_snap_states_and_releasing_it_restores_the_preview() {
    for (enabled, release) in [(false, false), (true, false), (true, true), (false, true)] {
        let mut h = cube();
        h.studio.objects.snapping.enabled = enabled;
        begin(&mut h, Key::G, Key::X, false);
        h.frame(vec![Event::PointerMoved(START + vec2(94., 0.))]);
        h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
        if release {
            h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }
        let snapped = enabled ^ !release;
        assert_eq!(
            h.labels.iter().any(|(s, _)| s == "Snap   Increment"),
            snapped
        );
        h.click(START + vec2(94., 0.));
        let x = result(&h).translation[0];
        assert_eq!((x - 0.5).abs() < 0.0001, snapped, "{x}");
        assert_eq!(h.studio.objects.snapping.enabled, enabled);
    }
}

#[test]
fn live_toggle_snaps_all_three_tools_and_numeric_input_stays_exact() {
    for (tool, step) in [(Key::G, 0.25), (Key::R, 15.), (Key::S, 0.25)] {
        let mut h = cube();
        let s = &mut h.studio.objects.snapping;
        s.angle = 15.;
        s.distance = 0.25;
        s.scale = 0.25;
        begin(&mut h, tool, Key::X, false);
        h.frame(vec![Event::PointerMoved(pos2(455., 512.))]);
        h.key(Key::Tab, Modifiers::SHIFT);
        assert!(h.studio.objects.busy());
        assert!(h.studio.objects.snapping.enabled);
        h.key(Key::Enter, Modifiers::NONE);
        let t = result(&h);
        let value = match tool {
            Key::G => t.translation[0],
            Key::R => t.rotation[0],
            _ => t.scale[0],
        };
        assert!(((value / step).round() - value / step).abs() < 0.0001);
        begin(&mut h, tool, Key::Y, false);
        h.frame(vec![Event::Text("1.234".into())]);
        h.key(Key::Enter, Modifiers::NONE);
        let t = result(&h);
        assert_eq!(
            match tool {
                Key::G => t.translation[1],
                Key::R => t.rotation[1],
                _ => t.scale[1],
            },
            1.234
        );
    }
}

#[test]
fn snap_to_vertex_edge_world_midpoint_and_face() {
    for (mode, at) in [
        ("Vertex", CORNER),
        ("Edge", pos2(370., 423.)),
        ("Edge Midpoint", pos2(444., 426.)),
        ("Face", pos2(445., 510.)),
    ] {
        let mut h = pair(mode);
        h.key(Key::G, Modifiers::NONE);
        h.click(at);
        let hit = origin(&h);
        assert!((hit.y + 1.).abs() < 0.0001, "{mode} {hit}");
        if mode != "Face" {
            assert!((hit.z - 1.).abs() < 0.0001);
        }
        match mode {
            "Vertex" => assert_eq!(hit.x, -1.),
            "Edge" => assert!((-0.65..-0.35).contains(&hit.x)),
            "Edge Midpoint" => assert!(hit.x.abs() < 0.0001),
            _ => assert!(hit.z.abs() < 0.6 && hit.x.abs() < 0.5),
        }
    }
}

#[test]
fn geometry_snap_respects_axis_locks_and_cancel() {
    let mut h = pair("Vertex");
    let before = h.studio.graph.clone();
    begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::PointerMoved(CORNER)]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    begin(&mut h, Key::G, Key::X, false);
    h.click(CORNER);
    assert_eq!(origin(&h), Vec3::NEG_X);
}

#[test]
fn vertex_snap_aligns_the_starting_vertex_for_rotation_and_scale() {
    // The moving cube's upper near corner is (+1, -1, +1) relative to its
    // origin. The destination corner is (+1.4, -1, +1) from that origin.
    for (tool, axis) in [(Key::R, Key::Z), (Key::S, Key::X)] {
        let mut h = pair("Vertex");
        h.frame(vec![Event::PointerMoved(pos2(239., 417.))]);
        begin(&mut h, tool, axis, false);
        h.click(CORNER);
        let t = result(&h);
        if tool == Key::R {
            assert!((t.rotation[2] - 0.4_f32.atan2(2.4).to_degrees()).abs() < 0.001);
        } else {
            assert!((t.scale[0] - 1.4).abs() < 0.0001);
        }
    }
}

#[test]
fn gizmo_drag_can_invert_increment_snap_until_mouse_release() {
    let mut h = cube();
    let from = pos2(548., 535.);
    let to = from + vec2(94., 0.);
    h.pointer_button(PointerButton::Primary, from, true);
    h.frame(vec![Event::PointerMoved(to)]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.pointer_button(PointerButton::Primary, to, false);
    assert_eq!(result(&h).translation, [0.5, 0., 0.]);
    assert!(!h.studio.objects.snapping.enabled);
}

#[test]
fn numeric_input_overrides_a_face_hit_and_local_locks_project_onto_rotated_axes() {
    let mut h = pair("Face");
    begin(&mut h, Key::G, Key::Y, false);
    h.frame(vec![
        Event::PointerMoved(pos2(445., 510.)),
        Event::Text("0.25".into()),
    ]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(result(&h).translation, [-2.4, 0.25, 0.]);
    let mut h = pair("Vertex");
    let id = h.studio.selected[0];
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    t.rotation[2] = 90.;
    begin(&mut h, Key::G, Key::X, false);
    h.key(Key::X, Modifiers::NONE);
    h.click(CORNER);
    assert!(origin(&h).abs_diff_eq(Vec3::new(-2.4, -1., 0.), 0.0001));
}

#[test]
fn face_snap_ignores_the_moving_object_and_uses_the_front_orthographic_surface() {
    let mut h = pair("Face");
    h.click(h.label("Perspective"));
    h.click(h.label("Orthographic"));
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.key(Key::G, Modifiers::NONE);
    h.click(center);
    let hit = origin(&h);
    assert!((hit.y + 1.).abs() < 0.0001);
    assert!(hit.x.abs() < 1. && hit.z.abs() < 1.);
    let mut h = cube();
    mode(&mut h, "Face");
    h.key(Key::G, Modifiers::NONE);
    h.click(START);
    assert_eq!(origin(&h), Vec3::ZERO);
}

#[test]
fn pivot_can_snap_to_a_vertex_of_its_own_mesh() {
    let mut h = cube();
    let id = h.add("Transform");
    mode(&mut h, "Vertex");
    transforms::toggle_pivot(&mut h);
    h.key(Key::G, Modifiers::NONE);
    h.click(CORNER);
    assert_eq!(result(&h).pivot, [-1., -1., 1.]);
    assert_eq!(result(&h).translation, [0.; 3]);
    assert_eq!(h.studio.selected, [id]);
}

#[test]
fn edit_vertex_snaps_to_an_unselected_vertex_of_the_same_mesh() {
    let mut h = cube();
    mode(&mut h, "Vertex");
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(581., 432.));
    h.key(Key::G, Modifiers::NONE);
    h.click(CORNER);
    let scene = h.studio.graph.evaluate();
    assert_eq!(&*scene.parts[0].deformations[0].vertices, &[5]);
    let mesh = h.studio.objects.mesh(&scene, None);
    assert_eq!(mesh.vertices[4].position, mesh.vertices[5].position);
    assert_eq!(h.studio.graph.nodes.len(), 3);
}

#[test]
fn hidden_vertices_are_excluded_from_snapping_and_preserve_transform_indices() {
    let mut h = cube();
    mode(&mut h, "Vertex");
    h.key(Key::Tab, Modifiers::NONE);
    h.click(CORNER);
    h.key(Key::H, Modifiers::NONE);
    h.click(pos2(581., 432.));
    h.key(Key::G, Modifiers::NONE);
    h.click(CORNER);
    let source = h.studio.selected[0];
    let scene = h
        .studio
        .graph
        .interaction_scene(Some(source), [source], &[]);
    assert_eq!(&*scene.parts[0].deformations[0].vertices, &[5]);
    let mesh = h.studio.objects.mesh(&scene, Some(h.studio.selected[0]));
    assert_eq!(mesh.vertices[4].position, [-1., -1., 1.]);
    assert_ne!(mesh.vertices[4].position, mesh.vertices[5].position);
    assert!(h.studio.objects.editing(source));
    assert_eq!(h.studio.objects.hidden_count(), 1);
}

#[test]
fn overlay_master_remembers_each_option_and_performance_measures_frames() {
    let mut h = cube();
    let visible = |h: &Harness, text: &str| h.labels.iter().any(|(s, _)| s == text);
    let fps = |h: &Harness| {
        h.labels
            .iter()
            .any(|(s, _)| s.contains(" FPS ") && s.ends_with(" ms"))
    };
    let stats = "Vertices  8";
    assert!(visible(&h, stats));
    assert!(!fps(&h));
    h.click(pos2(762., 70.));
    h.click(h.label("General Info"));
    h.click(h.label("Performance"));
    h.key(Key::Escape, Modifiers::NONE);
    for _ in 0..28 {
        h.frame(vec![]);
    }
    assert!(!h.studio.objects.overlays.general);
    assert!(fps(&h));
    assert!(visible(&h, stats));
    h.click(pos2(736., 70.));
    assert!(!h.studio.objects.overlays.enabled);
    assert!(!visible(&h, stats) && !fps(&h));
    h.click(pos2(736., 70.));
    assert!(!h.studio.objects.overlays.general);
    assert!(visible(&h, stats));
    h.click(pos2(762., 70.));
    h.click(h.label("Statistics"));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!visible(&h, stats));
}
