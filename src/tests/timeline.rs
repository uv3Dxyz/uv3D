use super::*;

#[test]
fn timeline_node_opens_panel_and_transport_respects_keyboard_focus() {
    let mut h = Harness::new(vec2(1440., 920.));
    let id = h.add("Timeline");
    assert!(matches!(
        h.studio.graph.get(id).unwrap().kind,
        Kind::Timeline
    ));
    assert!(h.studio.has_panel(Editor::Timeline));
    h.frame(vec![]);
    let rect = h.rect("timeline");
    h.frame(vec![Event::PointerMoved(rect.center())]);
    h.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 2);
    h.key(Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(h.studio.graph.timeline.frame, 250);
    h.key(Key::Space, Modifiers::NONE);
    for _ in 0..8 {
        h.frame(vec![])
    }
    h.key(Key::Space, Modifiers::NONE);
    let frame = h.studio.graph.timeline.frame;
    assert!((2..=10).contains(&frame));
    for _ in 0..8 {
        h.frame(vec![])
    }
    assert_eq!(h.studio.graph.timeline.frame, frame);
    h.studio.graph.validate().unwrap();
}

#[test]
fn key_hovered_property_scrub_drag_delete_and_undo() {
    let mut h = Harness::new(vec2(1440., 920.));
    let at = pos2(1280., h.label("Radius").y);
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::I, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(1).unwrap().tracks.len(), 1);
    h.frame(vec![]);
    let r = h.rect("timeline");
    let x = |frame: i32| r.left() + 204. + (frame - 1) as f32 * (r.width() - 226.) / 249.;
    let y = r.top() + 26. + 11.5;
    h.click(pos2(x(31), r.top() + 10.));
    assert_eq!(h.studio.graph.timeline.frame, 31);
    h.drag(PointerButton::Primary, pos2(x(1), y), pos2(x(47), y));
    assert_eq!(h.studio.graph.timeline.frame, 47);
    h.key(Key::Delete, Modifiers::NONE);
    assert!(h.studio.graph.get(1).unwrap().tracks.is_empty());
    assert_eq!(h.studio.graph.nodes.len(), 3);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(1).unwrap().tracks.len(), 1);
    h.key(Key::ArrowLeft, Modifiers::SHIFT);
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 47);
    h.key(Key::I, Modifiers::ALT);
    assert!(h.studio.graph.get(1).unwrap().tracks.is_empty());
}

#[test]
fn viewport_keys_match_gizmo_transforms() {
    let mut h = transforms::cube();
    let source = h.studio.selected[0];
    h.key(Key::I, Modifiers::NONE);
    let output = h.studio.graph.transform_output(source);
    assert_ne!(source, output);
    h.studio.graph.seek(21);
    transforms::begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.key(Key::I, Modifiers::NONE);
    assert_eq!(h.studio.graph.transform_output(source), output);
    h.studio.graph.seek(11);
    assert_eq!(transforms::result(&h).translation, [1., 0., 0.]);
    h.studio.graph.validate().unwrap();
}

#[test]
fn diamond_and_auto_key_record_only_the_edited_field() {
    let mut h = Harness::new(vec2(1440., 920.));
    let x = h.size.x * (1. - 0.35 * 0.57) - 13.;
    h.click(pos2(x, h.label("Radius").y));
    assert_eq!(h.studio.graph.get(1).unwrap().tracks.len(), 1);
    assert!(h.studio.has_panel(Editor::Timeline));
    let start = h.knot();
    h.frame(vec![]);
    let record = h.label("Loop") - vec2(43., 0.);
    h.click(record);
    assert!(h.studio.before_keys().is_some());
    h.studio.graph.seek(21);
    h.frame(vec![]);
    let at = pos2(
        1280.,
        h.labels
            .iter()
            .find(|(t, p)| t == "Radius" && p.x > 900.)
            .unwrap()
            .1
            .y,
    );
    h.drag(PointerButton::Primary, at, at + vec2(45., 0.));
    let end = h.knot();
    assert_ne!(start.radius, end.radius);
    assert_eq!(h.studio.graph.get(1).unwrap().tracks.len(), 1);
    h.studio.graph.seek(1);
    assert_eq!(h.knot().radius, start.radius);
    h.studio.graph.seek(11);
    assert!((h.knot().radius - (start.radius + end.radius) * 0.5).abs() < 0.00001);
    h.studio.graph.seek(21);
    h.frame(vec![]);
    h.click(pos2(
        x,
        h.labels
            .iter()
            .find(|(t, p)| t == "Radius" && p.x > 900.)
            .unwrap()
            .1
            .y,
    ));
    assert_eq!(h.knot().radius, start.radius);
}
