use super::*;

fn displayed(h: &mut Harness) -> (usize, usize, usize) {
    let scene = h.studio.graph.evaluate();
    let mesh = h
        .studio
        .objects
        .display_mesh(&scene, Some(h.studio.selected[0]), None);
    assert!(
        mesh.indices
            .iter()
            .chain(mesh.edges.iter())
            .chain(&mesh.highlights)
            .all(|&i| (i as usize) < mesh.vertices.len())
    );
    (
        mesh.vertices.len(),
        mesh.edges.len() / 2,
        mesh.indices.len() / 6,
    )
}

fn joined_cubes() -> Harness {
    let mut h = transforms::cube();
    let first = h.studio.selected[0];
    let second = h.studio.graph.add(Kind::Source(Primitive::CUBE), None);
    for (cube, x) in [(first, -1.6), (second, 1.6)] {
        h.studio.graph.add_transform(
            cube,
            Transform {
                translation: [x, 0., 0.],
                ..Default::default()
            },
            None,
        );
    }
    let join = h.studio.graph.add(Kind::JoinMesh, None);
    h.studio.selected = vec![join];
    h.frame(vec![]);
    h.key(Key::Tab, Modifiers::NONE);
    h
}

#[test]
fn linked_under_cursor_adds_one_island_and_ctrl_l_uses_every_selected_island() {
    let mut h = joined_cubes();
    let initial = h.studio.graph.clone();
    let left = pos2(230., 520.);
    let right = pos2(680., 540.);
    for (mode, count) in [(Key::Num1, 8), (Key::Num2, 12), (Key::Num3, 6)] {
        h.key(mode, Modifiers::NONE);
        h.key(Key::A, Modifiers::ALT);
        h.frame(vec![Event::PointerMoved(left)]);
        h.key(Key::L, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), count);
        h.frame(vec![Event::PointerMoved(pos2(342., 222.))]);
        h.key(Key::L, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), count);
        h.frame(vec![Event::PointerMoved(right)]);
        h.key(Key::L, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), 2 * count);
    }
    h.click(left);
    h.frame(vec![Event::PointerMoved(right)]);
    h.key(Key::L, Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 6);
    h.click(left);
    modified_click(&mut h, right, Modifiers::SHIFT);
    assert_eq!(h.studio.objects.count(), 2);
    h.key(Key::L, Modifiers::COMMAND);
    assert_eq!(h.studio.objects.count(), 12);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn hide_is_scoped_to_the_picked_join_part_and_does_not_change_graph_output() {
    let mut h = joined_cubes();
    let initial = h.studio.graph.clone();
    h.frame(vec![Event::PointerMoved(pos2(230., 520.))]);
    h.key(Key::L, Modifiers::NONE);
    h.key(Key::H, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 0);
    assert_eq!(displayed(&mut h), (8, 12, 6));
    h.key(Key::Z, Modifiers::ALT);
    h.key(Key::L, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 0);
    h.frame(vec![Event::PointerMoved(pos2(680., 540.))]);
    h.key(Key::L, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::H, Modifiers::ALT);
    assert_eq!(h.studio.objects.count(), 16);
    assert_eq!(displayed(&mut h), (16, 24, 12));
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn isolate_vertex_edge_or_face_and_reveal_even_after_hiding_everything() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    for (mode, pos, visible, n) in [
        (Key::Num1, pos2(294., 420.), (1, 0, 0), 8),
        (Key::Num2, pos2(434., 426.), (2, 1, 0), 12),
        (Key::Num3, pos2(435., 568.), (4, 4, 1), 6),
    ] {
        h.key(mode, Modifiers::NONE);
        h.click(pos);
        h.key(Key::H, Modifiers::SHIFT);
        assert_eq!(h.studio.objects.count(), 1);
        assert_eq!(h.studio.objects.hidden_count(), n - 1);
        assert_eq!(displayed(&mut h), visible);
        h.key(Key::I, Modifiers::CTRL);
        assert_eq!(h.studio.objects.count(), 0);
        h.key(Key::A, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), 1);
        h.key(Key::H, Modifiers::NONE);
        assert_eq!(displayed(&mut h), (0, 0, 0));
        h.key(Key::A, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), 0);
        h.key(Key::H, Modifiers::ALT);
        assert_eq!(h.studio.objects.count(), n);
        assert_eq!(displayed(&mut h), (8, 12, 6));
    }
}

#[test]
fn hidden_vertex_cannot_be_picked_or_added_with_xray_or_selection_tools() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    let point = pos2(294., 420.);
    h.click(point);
    h.key(Key::H, Modifiers::NONE);
    assert_eq!(displayed(&mut h), (7, 9, 3));
    h.key(Key::Z, Modifiers::ALT);
    h.click(point);
    assert_eq!(h.studio.objects.count(), 0);
    h.key(Key::C, Modifiers::NONE);
    h.click(point);
    assert_eq!(h.studio.objects.count(), 0);
    h.key(Key::L, Modifiers::SHIFT);
    around(&mut h, point);
    assert_eq!(h.studio.objects.count(), 0);
    h.key(Key::B, Modifiers::NONE);
    gesture(&mut h, &[pos2(228., 320.), pos2(668., 763.)]);
    assert_eq!(selected_indices(&mut h), [0, 1, 2, 3, 5, 6, 7]);
    h.key(Key::Plus, Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 7);
    h.key(Key::A, Modifiers::ALT);
    h.key(Key::H, Modifiers::ALT);
    assert_eq!(selected_indices(&mut h), [4]);
}

#[test]
fn hidden_edges_break_connectivity_across_selection_modes() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    modified_click(&mut h, pos2(434., 426.), Modifiers::CTRL | Modifiers::ALT);
    h.key(Key::H, Modifiers::NONE);
    assert_eq!(displayed(&mut h), (8, 8, 2));
    h.key(Key::Num1, Modifiers::NONE);
    let left = pos2(294., 420.);
    h.click(left);
    h.key(Key::L, Modifiers::CTRL);
    assert_eq!(selected_indices(&mut h), [0, 2, 4, 6]);
    modified_click(&mut h, pos2(582., 433.), Modifiers::CTRL);
    assert_eq!(selected_indices(&mut h), [0, 2, 4, 6]);
    h.key(Key::Plus, Modifiers::CTRL);
    assert_eq!(selected_indices(&mut h), [0, 2, 4, 6]);
    h.key(Key::H, Modifiers::ALT);
    h.key(Key::L, Modifiers::CTRL);
    assert_eq!(h.studio.objects.count(), 8);
}

#[test]
fn hiding_a_face_exposes_the_back_face_and_round_trips_in_edit_mode() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    let front = pos2(435., 568.);
    h.click(front);
    h.key(Key::H, Modifiers::NONE);
    assert_eq!(displayed(&mut h), (8, 12, 5));
    h.click(front);
    assert_eq!(selected_indices(&mut h), [3]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidden.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(displayed(&mut h), (8, 12, 5));
    h.key(Key::H, Modifiers::ALT);
    assert_eq!(selected_indices(&mut h), [2, 3]);
    h.key(Key::H, Modifiers::NONE);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(displayed(&mut h), (8, 12, 6));
}

#[test]
fn invalid_hidden_connections_are_rejected_on_load() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    h.key(Key::H, Modifiers::NONE);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mask.uv");
    h.studio.save_project(&path).unwrap();
    let mut project: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let edit = project["studio"]["objects"]["editing"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    // Edge 8 cannot be visible when its endpoint 4 is hidden.
    edit["hidden"][0][1]["edges"][8] = serde_json::Value::Bool(false);
    std::fs::write(&path, project.to_string()).unwrap();
    assert!(h.studio.load_project(&path).is_err());
    assert_eq!(displayed(&mut h), (7, 9, 3));
}

#[test]
fn attribute_edit_hides_assigned_geometry_without_erasing_values() {
    let mut h = transforms::cube();
    let id = h.add("Face Attribute");
    h.click(h.label("Edit Mode"));
    h.frame(vec![Event::PointerMoved(pos2(435., 568.))]);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::L, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 6);
    h.click(pos2(435., 568.));
    h.key(Key::H, Modifiers::SHIFT);
    let scene = h.studio.graph.attribute_preview(id);
    let a = h.studio.graph.attribute(id).unwrap();
    let mesh = h.studio.objects.display_mesh(&scene, Some(id), Some(a));
    assert_eq!(mesh.indices.len(), 6);
    assert_eq!(mesh.highlights, *mesh.indices);
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 5);
    h.key(Key::H, Modifiers::ALT);
    assert_eq!(h.studio.objects.count(), 6);
}
