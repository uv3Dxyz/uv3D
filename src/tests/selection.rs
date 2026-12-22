use super::*;

mod linked;

#[test]
fn hiding_vertices_keeps_edge_preview_colors_and_weights() {
    let mut mesh = crate::geometry::Mesh::join(&[Primitive::CUBE]);
    mesh.hidden.vertices = vec![true];
    mesh.highlights = vec![1, 3];
    mesh.edge_weights = vec![0.4];
    mesh.edge_colors = vec![[12, 34, 56, 255]];
    let visible = mesh.visible_copy();
    assert_eq!(visible.highlights, [0, 2]);
    assert_eq!(visible.edge_colors, mesh.edge_colors);
    assert_eq!(visible.edge_weights, mesh.edge_weights);
}

#[test]
fn left_toolbar_switches_between_gizmos_and_selection_tools() {
    let mut h = transforms::cube();
    assert!(h.studio.objects.selection.gizmo().is_some());
    let graph = h.studio.graph.clone();
    h.click(pos2(30., 326.)); // Box
    assert!(h.studio.objects.selection.gizmo().is_none());
    h.drag(PointerButton::Primary, pos2(548., 535.), pos2(605., 542.));
    assert_eq!(h.studio.graph, graph);
    for (y, key) in [
        (184., Key::T),
        (216., Key::C),
        (248., Key::L),
        (184., Key::B),
    ] {
        h.click(pos2(30., y));
        assert!(h.studio.objects.selection.gizmo().is_some());
        h.frame(vec![Event::PointerMoved(pos2(320., 400.))]);
        h.key(key, Modifiers::NONE);
        assert!(h.studio.objects.selection.gizmo().is_none());
    }
    h.studio.selected = vec![graph.nodes[0].id];
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    assert_eq!(h.studio.objects.count(), 1);
    // Dragging directly over the selected control still begins a rectangle.
    h.drag(PointerButton::Primary, pos2(290., 416.), pos2(625., 480.));
    assert_eq!(h.studio.graph, graph);
    assert!(h.studio.objects.count() >= 2);
}

fn gesture(h: &mut Harness, path: &[Pos2]) {
    h.pointer_button(PointerButton::Primary, path[0], true);
    for &pos in &path[1..] {
        h.frame(vec![Event::PointerMoved(pos)]);
    }
    h.pointer_button(PointerButton::Primary, *path.last().unwrap(), false);
    h.frame(vec![]);
}

fn around(h: &mut Harness, point: Pos2) {
    gesture(
        h,
        &[
            point + vec2(-20., -22.),
            point + vec2(23., -17.),
            point + vec2(21., 24.),
            point + vec2(-18., 21.),
        ],
    );
}

#[test]
fn circle_sweeps_between_pointer_samples_and_can_add_subtract_and_cancel() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::C, Modifiers::NONE);
    let initial = h.studio.graph.clone();
    let a = pos2(294., 420.);
    let b = pos2(581., 433.);
    h.key(Key::CloseBracket, Modifiers::NONE);
    assert!(h.studio.objects.selection.radius > 32.);
    h.click(a);
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(b);
    assert_eq!(h.studio.objects.count(), 2);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(a);
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    gesture(&mut h, &[pos2(214., 413.), pos2(660., 437.)]);
    assert_eq!(h.studio.objects.count(), 2);
    h.pointer_button(PointerButton::Primary, a, true);
    h.frame(vec![Event::PointerMoved(a + vec2(20., 4.))]);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, a, false);
    h.frame(vec![]);
    assert_eq!(h.studio.objects.count(), 2);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn lasso_uses_the_drawn_shape_and_respects_visibility_in_all_domains() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::L, Modifiers::SHIFT);
    // The upper-right vertex is inside the bounds but outside this concave path.
    gesture(
        &mut h,
        &[
            pos2(254., 409.),
            pos2(345., 409.),
            pos2(345., 450.),
            pos2(620., 450.),
            pos2(620., 477.),
            pos2(254., 477.),
        ],
    );
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    around(&mut h, pos2(581., 433.));
    assert_eq!(h.studio.objects.count(), 2);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    for (key, n) in [(Key::Num1, 7), (Key::Num2, 9), (Key::Num3, 3)] {
        h.key(key, Modifiers::NONE);
        gesture(
            &mut h,
            &[
                pos2(227., 305.),
                pos2(700., 306.),
                pos2(690., 764.),
                pos2(226., 766.),
            ],
        );
        assert_eq!(h.studio.objects.count(), n);
    }
    h.key(Key::C, Modifiers::NONE);
    h.click(pos2(360., 480.));
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Num2, Modifiers::NONE);
    h.click(pos2(434., 426.));
    assert_eq!(h.studio.objects.count(), 1);
}

#[test]
fn all_selection_regions_can_pick_objects_and_shift_extends_the_set() {
    let mut h = transforms::cube();
    let left = h.studio.graph.add_transform(
        h.studio.selected[0],
        Transform {
            translation: [-1.6, 0., 0.],
            ..Default::default()
        },
        None,
    );
    let cube = h.studio.graph.add(Kind::Source(Primitive::CUBE), None);
    let right = h.studio.graph.add_transform(
        cube,
        Transform {
            translation: [1.6, 0., 0.],
            ..Default::default()
        },
        None,
    );
    h.studio.selected.clear();
    h.frame(vec![]);
    let graph = h.studio.graph.clone();
    gesture(&mut h, &[pos2(168., 480.), pos2(246., 562.)]);
    assert_eq!(h.studio.selected, [left]);
    h.key(Key::L, Modifiers::NONE);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    around(&mut h, pos2(682., 545.));
    assert_eq!(h.studio.selected, [left, right]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    around(&mut h, pos2(236., 523.));
    assert_eq!(h.studio.selected, [right]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.key(Key::C, Modifiers::NONE);
    gesture(&mut h, &[pos2(190., 500.), pos2(695., 525.)]);
    assert_eq!(h.studio.selected, [left, right]);
    h.key(Key::B, Modifiers::NONE);
    gesture(&mut h, &[pos2(103., 319.), pos2(123., 348.)]);
    assert!(h.studio.selected.is_empty());
    assert_eq!(h.studio.graph, graph);
}

#[test]
fn tweak_drags_create_transform_nodes_and_keep_undo_and_edit_masks() {
    let mut h = transforms::cube();
    h.click(pos2(30., 294.));
    gesture(&mut h, &[pos2(386., 601.), pos2(417., 626.)]);
    assert!(transforms::result(&h).translation[0] > 0.);
    h.key(Key::Z, Modifiers::COMMAND);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::T, Modifiers::NONE);
    gesture(&mut h, &[pos2(434., 426.), pos2(453., 397.)]);
    let graph = &h.studio.graph;
    let m = graph.get(h.studio.selected[0]).unwrap().inputs[1].unwrap();
    let a = graph.attribute(m).unwrap();
    assert_eq!(a.domain, Element::Edge);
    assert_eq!(a.count(), 1);
    // Re-enter Edit Mode to drag a different edge on the result.
    assert!(!h.studio.objects.editing(h.studio.selected[0]));
    h.key(Key::Tab, Modifiers::NONE);
    let first = h.studio.selected[0];
    let original = transforms::result(&h);
    gesture(&mut h, &[pos2(437., 701.), pos2(450., 707.)]);
    let next = h.studio.graph.get(h.studio.selected[0]).unwrap();
    assert_eq!(next.inputs[0], Some(first));
    assert!(next.inputs[1].is_some());
    assert_eq!(
        h.studio.graph.get(first).unwrap().kind,
        Kind::Transform(original)
    );
}

#[test]
fn attribute_edit_region_then_assign_and_legacy_project_defaults() {
    let mut h = transforms::cube();
    let id = h.add("Vertex Attribute");
    h.click(h.label("Edit Mode"));
    h.frame(vec![Event::PointerMoved(pos2(311., 423.))]);
    h.key(Key::L, Modifiers::SHIFT);
    around(&mut h, pos2(294., 420.));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 1);
    h.key(Key::C, Modifiers::NONE);
    h.click(pos2(581., 433.));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 2);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("selected.uv");
    h.studio.objects.selection.radius = 55.;
    h.key(Key::Z, Modifiers::ALT);
    assert!(h.studio.objects.selection.xray);
    h.studio.save_project(&file).unwrap();
    let mut other = Studio::default();
    other.load_project(&file).unwrap();
    assert!(other.objects.selection == h.studio.objects.selection);
    let old = dir.path().join("legacy.uv3d");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    value["studio"]["objects"]["selection"]
        .as_object_mut()
        .unwrap()
        .remove("xray");
    std::fs::write(&old, value.to_string()).unwrap();
    other.load_project(&old).unwrap();
    assert!(!other.objects.selection.xray);
    assert_eq!(other.objects.selection.radius, 55.);
    value["studio"]["objects"]
        .as_object_mut()
        .unwrap()
        .remove("selection");
    std::fs::write(&old, value.to_string()).unwrap();
    other.load_project(&old).unwrap();
    assert!(other.objects.selection == Default::default());
    assert_eq!(h.studio.graph, other.graph);
}
#[test]
fn circle_selects_visible_vertices_on_the_startup_knot() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.selected = vec![3];
    h.studio
        .objects
        .set_mode(&h.studio.graph, 3, viewport::Mode::Edit);
    h.studio.objects.selection.radius = 75.;
    let pos = pos2(605., 520.);
    h.frame(vec![Event::PointerMoved(pos)]);
    h.key(Key::C, Modifiers::NONE);
    h.click(pos);
    assert!(h.studio.objects.count() > 20);
}

fn selected_indices(h: &mut Harness) -> Vec<u32> {
    let scene = h.studio.graph.evaluate();
    let attr = h
        .studio
        .objects
        .capture(&scene, h.studio.selected[0], false);
    assert_eq!(attr.parts.len(), 1);
    attr.parts.values().next().unwrap().elements.to_vec()
}

#[test]
fn xray_picks_rear_vertices_edges_and_face_centers_and_restores_depth_testing() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    let initial = h.studio.graph.clone();
    let vertex = pos2(381., 599.);
    h.click(vertex);
    assert_eq!(h.studio.objects.count(), 0);
    h.click(pos2(823., 70.));
    assert!(h.studio.objects.selection.xray);
    h.click(vertex);
    assert_eq!(selected_indices(&mut h), [2]);
    h.key(Key::Num2, Modifiers::NONE);
    h.click(pos2(492., 607.));
    assert_eq!(selected_indices(&mut h), [5]);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(492., 496.));
    assert_eq!(selected_indices(&mut h), [3]);
    h.key(Key::Z, Modifiers::ALT);
    assert!(!h.studio.objects.selection.xray);
    h.click(pos2(492., 496.));
    assert_eq!(selected_indices(&mut h), [2]);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn xray_box_lasso_and_circle_select_through_the_cube() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Z, Modifiers::ALT);
    for (key, n) in [(Key::Num1, 8), (Key::Num2, 12), (Key::Num3, 6)] {
        h.key(key, Modifiers::NONE);
        h.key(Key::B, Modifiers::NONE);
        gesture(&mut h, &[pos2(228., 320.), pos2(668., 763.)]);
        assert_eq!(h.studio.objects.count(), n);
        h.key(Key::I, Modifiers::CTRL);
        assert_eq!(h.studio.objects.count(), 0);
        h.key(Key::L, Modifiers::SHIFT);
        gesture(
            &mut h,
            &[
                pos2(228., 320.),
                pos2(668., 320.),
                pos2(668., 763.),
                pos2(228., 763.),
            ],
        );
        assert_eq!(h.studio.objects.count(), n);
        h.key(Key::A, Modifiers::ALT);
        assert_eq!(h.studio.objects.count(), 0);
    }
    h.key(Key::C, Modifiers::NONE);
    h.click(pos2(390., 520.));
    assert_eq!(selected_indices(&mut h), [2, 3]);
    h.key(Key::Num1, Modifiers::NONE);
    h.click(pos2(381., 599.));
    assert_eq!(selected_indices(&mut h), [2]);
    h.key(Key::I, Modifiers::COMMAND);
    assert_eq!(selected_indices(&mut h), [0, 1, 3, 4, 5, 6, 7]);
}

#[test]
fn invert_and_clear_follow_the_panel_under_the_pointer() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.frame(vec![Event::PointerMoved(h.node(1).center())]);
    h.key(Key::Z, Modifiers::ALT);
    assert!(!h.studio.objects.selection.xray);
    h.key(Key::I, Modifiers::CTRL);
    assert_eq!(h.studio.selected, [2, 3]);
    h.key(Key::A, Modifiers::ALT);
    assert!(h.studio.selected.is_empty());
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::I, Modifiers::CTRL);
    assert_eq!(h.studio.selected, [3]);
    h.key(Key::A, Modifiers::ALT);
    assert!(h.studio.selected.is_empty());
}

#[test]
fn xray_region_finds_overlapping_objects_even_away_from_vertices() {
    let mut h = transforms::cube();
    let a = h.studio.selected[0];
    let b = h.studio.graph.add(Kind::Source(Primitive::CUBE), None);
    h.frame(vec![]);
    let path = [pos2(365., 490.), pos2(390., 510.)];
    gesture(&mut h, &path);
    assert_eq!(h.studio.selected.len(), 1);
    h.key(Key::Z, Modifiers::ALT);
    gesture(&mut h, &path);
    assert_eq!(h.studio.selected, [a, b]);
}

#[test]
fn xray_circle_ignores_a_second_visible_copy_of_the_edited_mesh() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    h.studio.graph.add_transform(
        cube,
        Transform {
            translation: [2., 0., 0.],
            ..Default::default()
        },
        None,
    );
    h.studio.graph.get_mut(cube).unwrap().visible = true;
    h.frame(vec![]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Z, Modifiers::ALT);
    h.key(Key::C, Modifiers::NONE);
    // The copy's vertex 4 coincides with vertex 5 on the edited cube.
    h.click(pos2(581., 433.));
    assert_eq!(selected_indices(&mut h), [5]);
}

#[test]
fn paint_mode_stays_on_the_surface_with_xray_enabled() {
    let mut h = transforms::cube();
    h.key(Key::Z, Modifiers::ALT);
    let id = h.add("Vertex Attribute");
    h.click(h.label("Paint Mode"));
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 18.;
    h.click(pos2(381., 599.));
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 0);
    h.key(Key::Z, Modifiers::ALT);
    assert!(h.studio.objects.selection.xray);
    h.click(pos2(294., 420.));
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 1);
}

fn modified_click(h: &mut Harness, p: Pos2, modifiers: Modifiers) {
    h.frame(vec![Event::ModifiersChanged(modifiers)]);
    h.click(p);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
}

fn alt_click(h: &mut Harness, p: Pos2, extend: bool) {
    let mods = if extend {
        Modifiers::ALT | Modifiers::SHIFT
    } else {
        Modifiers::ALT
    };
    modified_click(h, p, mods);
}

#[test]
fn alt_click_traces_both_torus_directions_in_a_join_and_toggles_complete_loops() {
    let mut h = transforms::cube();
    h.studio
        .graph
        .add(Kind::Source(Primitive::Tube(Tube::TORUS)), None);
    let join = h.studio.graph.add(Kind::JoinMesh, None);
    h.studio.selected = vec![join];
    h.frame(vec![]);
    let initial = h.studio.graph.clone();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    // Two perpendicular front edges at ring 75, side 4.
    let along = pos2(469., 557.);
    let around = pos2(460., 551.);
    alt_click(&mut h, along, false);
    assert_eq!(
        selected_indices(&mut h),
        (0..96).map(|i| (32 * i + 4) * 2).collect::<Vec<_>>()
    );
    alt_click(&mut h, around, true);
    assert_eq!(h.studio.objects.count(), 128);
    alt_click(&mut h, along, true);
    assert_eq!(
        selected_indices(&mut h),
        (0..32).map(|j| (75 * 32 + j) * 2 + 1).collect::<Vec<_>>()
    );
    h.key(Key::I, Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 12 + 96 * 64 - 32);
    h.key(Key::Num1, Modifiers::NONE);
    h.key(Key::C, Modifiers::NONE);
    alt_click(&mut h, around, false);
    assert_eq!(h.studio.objects.count(), 32);
    h.key(Key::Num3, Modifiers::NONE);
    alt_click(&mut h, around, false);
    assert_eq!(h.studio.objects.count(), 96);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn loops_stop_at_cube_corners_and_attribute_face_strips_can_be_assigned() {
    let mut h = transforms::cube();
    let edge = pos2(434., 426.);
    for (domain, count) in [(Element::Vertex, 2), (Element::Edge, 1)] {
        let mut h = transforms::cube();
        h.add(domain.attribute_name());
        h.click(h.label("Edit Mode"));
        alt_click(&mut h, edge, false);
        assert_eq!(h.studio.objects.count(), count);
    }
    let id = h.add("Face Attribute");
    h.click(h.label("Edit Mode"));
    alt_click(&mut h, edge, false);
    assert_eq!(h.studio.objects.count(), 4);
    h.key(Key::I, Modifiers::CTRL);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 2);
    h.key(Key::A, Modifiers::ALT);
    assert_eq!(h.studio.objects.count(), 0);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 2);
}

#[test]
fn edge_ring_crosses_opposite_edges_and_shift_toggles_the_whole_ring() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    let initial = h.studio.graph.clone();
    let ring = Modifiers::CTRL | Modifiers::ALT;
    let front = pos2(434., 426.);
    let left = pos2(299., 558.);
    modified_click(&mut h, front, ring);
    assert_eq!(selected_indices(&mut h), [0, 5, 8, 11]);
    modified_click(&mut h, left, ring | Modifiers::SHIFT);
    assert_eq!(selected_indices(&mut h), [0, 2, 4, 5, 6, 7, 8, 11]);
    modified_click(&mut h, front, ring | Modifiers::SHIFT);
    assert_eq!(selected_indices(&mut h), [2, 4, 6, 7]);
    h.key(Key::Num1, Modifiers::NONE);
    modified_click(&mut h, left, ring);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::Num3, Modifiers::NONE);
    modified_click(&mut h, front, ring);
    assert_eq!(selected_indices(&mut h), [0, 1, 2, 3]);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn ring_on_a_join_wraps_around_the_tube_and_paths_cannot_jump_parts() {
    let mut h = transforms::cube();
    h.studio
        .graph
        .add(Kind::Source(Primitive::Tube(Tube::TORUS)), None);
    let join = h.studio.graph.add(Kind::JoinMesh, None);
    h.studio.selected = vec![join];
    h.frame(vec![]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::C, Modifiers::NONE);
    let along = pos2(469., 557.);
    let around = pos2(460., 551.);
    let ring = Modifiers::CTRL | Modifiers::ALT;
    modified_click(&mut h, along, ring);
    let expected = (0..32).map(|j| (75 * 32 + j) * 2).collect::<Vec<_>>();
    assert_eq!(selected_indices(&mut h), expected);
    h.key(Key::Z, Modifiers::ALT);
    modified_click(&mut h, pos2(434., 426.), Modifiers::CTRL);
    assert_eq!(selected_indices(&mut h), expected);
    modified_click(&mut h, around, ring);
    assert_eq!(
        selected_indices(&mut h),
        (0..96).map(|i| (32 * i + 4) * 2 + 1).collect::<Vec<_>>()
    );
    h.key(Key::Plus, Modifiers::CTRL);
    let scene = h.studio.graph.evaluate();
    let attr = h.studio.objects.capture(&scene, join, false);
    assert_eq!(attr.parts.len(), 1);
    assert!(attr.count() > 96);
}

#[test]
fn shortest_path_chains_from_the_last_endpoint_across_real_edges() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    let initial = h.studio.graph.clone();
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    // The top face has a render diagonal 4-7 which is not an editable edge.
    modified_click(&mut h, pos2(294., 420.), ctrl);
    assert_eq!(selected_indices(&mut h), [4]);
    modified_click(&mut h, pos2(614., 383.), ctrl);
    assert_eq!(selected_indices(&mut h), [4, 5, 7]);
    modified_click(&mut h, pos2(607., 616.), ctrl);
    assert_eq!(selected_indices(&mut h), [3, 4, 5, 7]);
    h.key(Key::Z, Modifiers::ALT);
    modified_click(&mut h, pos2(381., 599.), ctrl);
    assert_eq!(selected_indices(&mut h), [2, 3, 4, 5, 7]);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn shortest_paths_work_in_edge_and_face_mode_and_ctrl_drag_still_subtracts() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    let top = pos2(434., 426.);
    let bottom = pos2(436., 701.);
    h.click(top);
    h.key(Key::C, Modifiers::NONE);
    modified_click(&mut h, bottom, Modifiers::CTRL);
    assert_eq!(selected_indices(&mut h), [0, 2, 8]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    gesture(&mut h, &[pos2(361., 426.), pos2(500., 430.)]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(selected_indices(&mut h), [0, 2]);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::Z, Modifiers::ALT);
    h.key(Key::L, Modifiers::SHIFT);
    h.click(pos2(435., 568.));
    modified_click(&mut h, pos2(492., 496.), Modifiers::CTRL);
    assert_eq!(selected_indices(&mut h), [0, 2, 3]);
}

#[test]
fn numpad_shortcuts_change_one_layer_and_leave_ui_zoom_alone() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    let initial = h.studio.graph.clone();
    let zoom = h.ctx.zoom_factor();
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    for (mode, pos, seed, grown) in [
        (Key::Num1, pos2(294., 420.), 4, vec![0, 4, 5, 6]),
        (Key::Num2, pos2(434., 426.), 8, vec![2, 4, 8, 9, 10]),
        (Key::Num3, pos2(435., 568.), 2, vec![0, 1, 2, 4, 5]),
    ] {
        h.key(mode, Modifiers::NONE);
        h.click(pos);
        h.key(Key::Plus, ctrl);
        assert_eq!(h.ctx.zoom_factor(), zoom);
        assert_eq!(selected_indices(&mut h), grown);
        h.key(Key::Minus, ctrl);
        assert_eq!(h.ctx.zoom_factor(), zoom);
        assert_eq!(selected_indices(&mut h), [seed]);
        h.key(Key::Minus, ctrl);
        h.key(Key::Plus, ctrl);
        assert_eq!(h.studio.objects.count(), 0);
    }
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn attribute_edit_paths_and_steps_only_write_on_assignment() {
    let mut h = transforms::cube();
    let id = h.add("Vertex Attribute");
    h.click(h.label("Edit Mode"));
    h.click(pos2(294., 420.));
    modified_click(&mut h, pos2(614., 383.), Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 3);
    h.key(Key::Plus, Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 7);
    h.key(Key::Minus, Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 4);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 0);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 4);
}
