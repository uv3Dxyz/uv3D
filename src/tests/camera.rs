use super::*;
use crate::viewport::Mode;

#[test]
fn camera_captures_the_view_and_moves_without_changing_the_mesh() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let scene = h.studio.graph.evaluate();
    let initial = h.studio.camera.capture_camera(&h.studio.graph);
    let id = h.add("Camera");
    let node = h.studio.graph.get(id).unwrap();
    assert_eq!(node.kind, Kind::Camera(initial));
    assert!(node.inputs.is_empty() && !node.mesh() && !node.has_output_port());
    assert!(!h.studio.graph.connect(id, cube, 0));
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(id), Mode::Object);
    transforms::begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let Kind::Camera(c) = h.studio.graph.get(id).unwrap().kind else {
        panic!()
    };
    assert_eq!(
        c.transform.translation[0],
        initial.transform.translation[0] + 2.
    );
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(h.studio.graph.evaluate().parts, scene.parts);
    h.click(h.label("Camera View"));
    assert_eq!(h.studio.camera.camera_node, Some(id));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("camera.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(h.studio.camera.camera_node, Some(id));
    assert_eq!(h.studio.graph.get(id).unwrap().kind, Kind::Camera(c));
    h.frame(vec![]);
    h.drag(PointerButton::Middle, pos2(307., 402.), pos2(364., 457.));
    assert!(h.studio.camera.camera_node.is_none());
    assert_eq!(h.studio.graph.get(id).unwrap().kind, Kind::Camera(c));
}

#[test]
fn camera_guide_can_be_picked_and_hidden_without_hiding_geometry() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let id = h.add("Camera");
    // The camera apex projects to the center of the viewport.
    let center = h.rect("orbit").center();
    let Kind::Camera(camera) = &mut h.studio.graph.get_mut(id).unwrap().kind else {
        panic!()
    };
    camera.transform.translation = [0., 0., 0.3];
    h.studio.selected.clear();
    h.frame(vec![]);
    h.click(center);
    assert_eq!(h.studio.selected, [id]);
    h.click(h.rect(("visibility", id)).center());
    h.studio.selected.clear();
    h.frame(vec![]);
    h.click(center);
    assert_eq!(h.studio.selected, [cube]);
}

#[test]
fn camera_picker_and_node_properties_switch_views_without_moving_the_free_view() {
    let mut h = transforms::cube();
    let view = h.studio.camera.clone();
    let id = h.add("Camera");
    h.studio.graph.get_mut(id).unwrap().name = "Side view".to_owned();
    h.click(h.label("Perspective"));
    h.click(h.label("Side view"));
    assert_eq!(h.studio.camera.camera_node, Some(id));
    h.click(h.label("Camera View"));
    assert!(h.studio.camera == view);
}

#[test]
fn camera_shortcuts_work_at_the_eye_and_key_the_camera_itself() {
    let mut h = transforms::cube();
    let id = h.add("Camera");
    h.click(h.label("Camera View"));
    let start = h.rect("orbit").center() + vec2(80., 30.);
    h.frame(vec![Event::PointerMoved(start)]);
    for key in [Key::G, Key::R, Key::S] {
        h.key(key, Modifiers::NONE);
        h.frame(vec![Event::PointerMoved(start + vec2(64., -30.))]);
        let preview = h.studio.objects.preview_transform(id).unwrap();
        let Kind::Camera(camera) = h.studio.graph.get(id).unwrap().kind else {
            panic!()
        };
        assert_ne!(preview, camera.transform);
        h.key(Key::Enter, Modifiers::NONE);
        h.studio.graph.validate().unwrap();
        h.frame(vec![Event::PointerMoved(start)]);
    }
    h.key(Key::I, Modifiers::NONE);
    let node = h.studio.graph.get(id).unwrap();
    for key in ["translation_x", "field_of_view"] {
        let field = node
            .parameter_fields()
            .into_iter()
            .find(|f| f.spec.key == key)
            .unwrap();
        assert!(node.track_value(&field.spec, Some(1)).is_some());
    }
    assert_eq!(h.studio.graph.nodes.len(), 2);
}
