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

#[test]
fn timeline_eyes_and_panel_picker_are_independent_through_undo() {
    let mut h = Harness::new(vec2(1440., 920.));
    let first = h.add("Timeline");
    h.studio.graph.get_mut(first).unwrap().name = "Orbit".into();
    h.studio.graph.key_node(2, Some("Rotation Z"), false);
    let second = h.add("Timeline");
    h.studio.graph.get_mut(second).unwrap().name = "Sway".into();
    assert!(h.studio.graph.key_node(2, Some("Rotation X"), false));
    h.studio.editor.reset_view();
    h.frame(vec![]);
    let picker_label = |h: &Harness, name: &str| {
        let bar = h.rect("timeline").top();
        h.labels
            .iter()
            .find(|(t, p)| t == name && p.y < bar && p.y > bar - 36. && p.x < 190.)
            .unwrap_or_else(|| panic!("missing timeline picker value {name}"))
            .1
    };
    assert_eq!(h.studio.graph.timeline.active_id(), Some(second));
    picker_label(&h, "Sway");
    let rows = |h: &Harness, name: &str| {
        h.labels
            .iter()
            .any(|(t, p)| t == name && h.rect("timeline").contains(*p) && p.x < 190.)
    };
    assert!(rows(&h, "Rotation X"));
    let eye = h.rect(("visibility", first)).center();
    h.click(eye);
    assert_eq!(h.studio.graph.timeline.active_id(), Some(first));
    assert!(rows(&h, "Rotation X"));
    assert!(!rows(&h, "Rotation Z"));
    let picker = picker_label(&h, "Sway");
    h.click(picker);
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Orbit"));
    assert_eq!(h.studio.graph.timeline.active_id(), Some(first));
    assert_eq!(h.studio.graph.timeline.editing_id(), Some(first));
    assert!(rows(&h, "Rotation Z"));
    assert!(!rows(&h, "Rotation X"));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.timeline.active_id(), Some(first));
    assert_eq!(h.studio.graph.timeline.editing_id(), Some(second));
    picker_label(&h, "Sway");
    h.click(eye);
    assert!(h.studio.graph.timeline.muted());
    assert!(rows(&h, "Rotation X"));
    picker_label(&h, "Sway");
    h.label("Base pose");
    assert!(h.studio.graph.get(3).unwrap().visible);
    h.studio.graph.validate().unwrap();
}

#[test]
fn property_diamond_targets_the_editor_when_preview_values_differ() {
    let mut h = Harness::new(vec2(1440., 920.));
    let pose = h.knot().radius;
    let g = &mut h.studio.graph;
    let first = g.add(Kind::Timeline, None);
    g.key_node(1, Some("Radius"), false);
    let second = g.add(Kind::Timeline, None);
    let Kind::Source(Primitive::Tube(tube)) = &mut g.get_mut(1).unwrap().kind else {
        unreachable!()
    };
    tube.radius = pose + 1.;
    g.key_node(1, Some("Radius"), false);
    g.activate_timeline(Some(first));
    h.frame(vec![]);
    let x = h.size.x * (1. - 0.35 * 0.57) - 13.;
    h.click(pos2(x, h.label("Radius").y));
    let g = &h.studio.graph;
    assert_eq!(g.timeline.editing_id(), Some(second));
    assert!(g.get(1).unwrap().editor_tracks(g.timeline).is_empty());
    assert_eq!(g.get(1).unwrap().tracks.len(), 1);
    assert_eq!(h.knot().radius, pose);
    g.validate().unwrap();
}

#[test]
fn timeline_multi_select_and_native_clipboard_between_edit_timelines() {
    let mut h = Harness::new(vec2(1440., 920.));
    let first = h.add("Timeline");
    h.studio.graph.get_mut(first).unwrap().name = "Orbit".into();
    for frame in [11, 31, 61] {
        h.studio.graph.seek(frame);
        let Kind::Transform(t) = &mut h.studio.graph.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.rotation[2] = frame as f32;
        h.studio.graph.key_node(2, Some("Rotation Z"), false);
    }
    let second = h.add("Timeline");
    let g = &mut h.studio.graph;
    g.get_mut(second).unwrap().name = "Sway".into();
    g.activate_timeline(Some(first));
    g.select_editor_timeline(first);
    h.frame(vec![]);
    let rect = h.rect("timeline");
    let x = |frame: i32| rect.left() + 204. + (frame - 1) as f32 * (rect.width() - 226.) / 249.;
    let y = rect.top() + 26. + 11.5;
    let key = |frame| pos2(x(frame), y);
    h.click(key(11));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(key(31));
    h.click(key(61));
    h.click(key(31)); // toggle just the middle key back off
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.label("Copy (2)");
    h.frame(vec![Event::Copy]);
    let clip = h.clipboard.clone().unwrap();
    let picker = h
        .labels
        .iter()
        .find(|(t, p)| t == "Orbit" && p.x < 190. && p.y < rect.top())
        .unwrap()
        .1;
    h.click(picker);
    h.click(h.label("Sway"));
    assert_eq!(h.studio.graph.timeline.editing_id(), Some(second));
    assert_eq!(h.studio.graph.timeline.active_id(), Some(first));
    h.click(pos2(x(81), rect.top() + 12.));
    h.frame(vec![Event::Paste(clip)]);
    h.frame(vec![]);
    h.label("Copy (2)");
    assert_eq!(h.studio.graph.timeline.frame, 81);
    assert_eq!(
        h.studio
            .graph
            .get(2)
            .unwrap()
            .editor_tracks(h.studio.graph.timeline)
            .len(),
        1
    );
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 131);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(
        h.studio
            .graph
            .get(2)
            .unwrap()
            .editor_tracks(h.studio.graph.timeline)
            .is_empty()
    );
    h.key(Key::V, Modifiers::CTRL);
    h.frame(vec![]);
    h.label("Copy (2)");
    h.key(Key::Delete, Modifiers::NONE);
    assert!(
        h.studio
            .graph
            .get(2)
            .unwrap()
            .editor_tracks(h.studio.graph.timeline)
            .is_empty()
    );
    h.studio.graph.activate_timeline(Some(second));
    h.studio.graph.select_editor_timeline(first);
    assert!(
        !h.studio
            .graph
            .get(2)
            .unwrap()
            .editor_tracks(h.studio.graph.timeline)
            .is_empty()
    );
    h.studio.graph.validate().unwrap();
}

#[test]
fn timeline_box_selection_moves_and_duplicates_keys_together() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.show_timeline();
    for frame in [11, 31, 81] {
        h.studio.graph.seek(frame);
        h.studio.graph.key_node(2, Some("Rotation Z"), false);
    }
    h.frame(vec![]);
    h.frame(vec![]);
    let rect = h.rect("timeline");
    let key = |frame: i32| {
        pos2(
            rect.left() + 204. + (frame - 1) as f32 * (rect.width() - 226.) / 249.,
            rect.top() + 37.5,
        )
    };
    // Includes both summary and property diamonds for each of the first two keys.
    h.drag(
        PointerButton::Primary,
        key(4) - vec2(0., 8.),
        key(38) + vec2(0., 31.),
    );
    h.frame(vec![]);
    h.label("Copy (2)");
    h.drag(PointerButton::Primary, key(11), key(31));
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 51);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.drag(PointerButton::Primary, key(31), key(101));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![]);
    h.label("Copy (5)");
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    h.label("Copy");
    h.studio.graph.validate().unwrap();
}

fn modal_keys() -> Harness {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.show_timeline();
    for frame in [11, 31, 81] {
        h.studio.graph.seek(frame);
        let Kind::Transform(t) = &mut h.studio.graph.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.rotation[2] = frame as f32;
        for path in ["Rotation Z", "Scale X"] {
            h.studio.graph.key_node(2, Some(path), false);
        }
    }
    h.studio.graph.seek(1);
    h.frame(vec![]);
    let rect = h.rect("timeline");
    h.frame(vec![Event::PointerMoved(rect.center())]);
    h.key(Key::A, Modifiers::NONE);
    h.label("Copy (6)");
    h
}

#[test]
fn timeline_g_move_and_s_scale_use_one_undo_and_keep_the_playhead() {
    let mut h = modal_keys();
    let before = h.studio.graph.clone();
    h.key(Key::G, Modifiers::NONE);
    assert!(h.studio.transforming_keys());
    h.frame(vec![Event::Text("10".into())]);
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert_ne!(h.studio.graph, before);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(!h.studio.transforming_keys());
    assert_eq!(h.studio.graph.timeline.frame, 1);
    let moved = h.studio.graph.clone();
    h.key(Key::S, Modifiers::NONE);
    assert!(h.studio.transforming_keys());
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.label("Copy (6)");
    for expected in [41, 81, 181] {
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(h.studio.graph.timeline.frame, expected);
    }
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, moved);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, moved);
    h.studio.graph.validate().unwrap();
}

#[test]
fn timeline_mouse_move_across_existing_keys_cancel_and_scale_confirm() {
    let mut h = modal_keys();
    let r = h.rect("timeline");
    let at = |f: i32| {
        pos2(
            r.left() + 204. + (f - 1) as f32 * (r.width() - 226.) / 249.,
            r.top() + 37.5,
        )
    };
    h.click(at(11));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(at(31));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.label("Copy (4)");
    let before = h.studio.graph.clone();
    h.key(Key::G, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(at(81))]);
    assert_ne!(h.studio.graph, before);
    h.frame(vec![Event::PointerMoved(at(41))]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    h.label("Copy (4)");
    h.key(Key::S, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(at(51))]);
    h.click(at(51));
    assert!(!h.studio.transforming_keys());
    assert_eq!(h.studio.graph.timeline.frame, 31);
    h.label("Copy (4)");
    h.key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, -9);
    h.key(Key::ArrowUp, Modifiers::NONE);
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 81);
    h.studio.graph.validate().unwrap();
}

#[test]
fn timeline_modal_shortcuts_leave_viewport_source_alone() {
    let mut h = modal_keys();
    let first = h.studio.graph.add(Kind::Timeline, None);
    let second = h.studio.graph.duplicate(&[first])[0];
    h.studio.graph.activate_timeline(Some(first));
    h.studio.graph.seek(31);
    h.frame(vec![]);
    h.key(Key::A, Modifiers::NONE);
    let visible = h.studio.graph.get(2).unwrap().tracks.clone();
    h.key(Key::G, Modifiers::NONE);
    h.frame(vec![Event::Text("-5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let g = &h.studio.graph;
    assert_eq!(g.timeline.editing_id(), Some(second));
    assert_eq!(g.timeline.active_id(), Some(first));
    assert_ne!(g.get(2).unwrap().editor_tracks(g.timeline), visible);
    assert_eq!(g.get(2).unwrap().tracks, visible);
    let Kind::Transform(t) = &g.get(2).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(t.rotation[2], 31.);
    h.key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 26);
    h.studio.graph.validate().unwrap();
}
