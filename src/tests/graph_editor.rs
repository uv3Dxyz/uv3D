use super::*;

fn graph() -> Harness {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio = crate::timeline::tests::graph_editor_example();
    h.frame(vec![]);
    h.frame(vec![]);
    h
}

fn point(h: &Harness, frame: f32, value: f32) -> Pos2 {
    let mut plot = h.rect("curve plot");
    plot.min.y += 25.;
    plot.min
        + plot.size()
            * vec2(
                ((frame - 1.) / 120. + 0.065) / 1.13,
                ((32. - value) / 62. + 0.16) / 1.32,
            )
}
fn angle(h: &Harness) -> f32 {
    let Kind::Transform(t) = h.studio.graph.get(2).unwrap().kind else {
        unreachable!()
    };
    t.rotation[0]
}

#[test]
fn timeline_graph_editor_changes_hidden_handles_without_changing_the_viewport() {
    let mut h = graph();
    let first = h.studio.graph.timeline.active_id().unwrap();
    let second = h.studio.graph.duplicate(&[first])[0];
    h.studio.graph.activate_timeline(Some(first));
    h.studio.graph.seek(60);
    h.frame(vec![]);
    let pose = angle(&h);
    let visible = h.studio.graph.get(2).unwrap().tracks.clone();
    h.drag(
        PointerButton::Primary,
        point(&h, 59., -2.),
        point(&h, 61., 19.),
    );
    let g = &mut h.studio.graph;
    assert_eq!(g.timeline.editing_id(), Some(second));
    assert_eq!(g.timeline.active_id(), Some(first));
    assert_eq!(g.get(2).unwrap().tracks, visible);
    assert_ne!(g.get(2).unwrap().editor_tracks(g.timeline), visible);
    assert_eq!(angle(&h), pose);
    h.studio.graph.activate_timeline(Some(second));
    assert!(angle(&h) > pose + 5.);
}

#[test]
fn graph_editor_drag_handle_changes_pose_and_undo_restores_curve() {
    let mut h = graph();
    h.studio.graph.seek(60);
    let pose = angle(&h);
    let before = h.studio.graph.clone();
    h.drag(
        PointerButton::Primary,
        point(&h, 59., -2.),
        point(&h, 61., 19.),
    );
    assert_eq!(h.studio.graph.timeline.frame, 60);
    assert!(angle(&h) > pose + 5., "{} {pose}", angle(&h));
    let after = h.studio.graph.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
}

#[test]
fn graph_editor_move_select_interpolate_delete_and_switch_panels() {
    let mut h = graph();
    h.drag(
        PointerButton::Primary,
        point(&h, 49., 9.),
        point(&h, 55., 18.),
    );
    assert_eq!(h.studio.graph.timeline.frame, 55);
    assert!((angle(&h) - 18.).abs() < 0.01);
    h.click(h.label("Bézier"));
    h.click(h.label("Constant"));
    h.studio.graph.seek(65);
    assert!((angle(&h) - 18.).abs() < 0.01);
    h.frame(vec![Event::PointerMoved(point(&h, 55., 18.))]);
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.studio.graph.nodes.len(), 4);
    assert_ne!(angle(&h), 18.);
    let at = h.rect("graph editor").right_top() + vec2(-24., -20.);
    h.click(at);
    assert!(h.studio.has_panel(Editor::Timeline));
    assert!(!h.studio.has_panel(Editor::Curves));
    h.click(h.rect("timeline").right_top() + vec2(-24., -20.));
    assert!(h.studio.has_panel(Editor::Curves));
    h.studio.graph.validate().unwrap();
}

#[test]
fn graph_editor_escape_cancels_an_edit_and_shortcut_opens_from_layout() {
    let mut h = graph();
    let before = h.studio.graph.clone();
    let start = point(&h, 49., 9.);
    let end = point(&h, 65., 11.);
    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(end)]);
    assert_ne!(before, h.studio.graph);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, end, false);
    assert_eq!(before, h.studio.graph);
    h.key(Key::F6, Modifiers::SHIFT);
    assert!(!h.studio.has_panel(Editor::Curves));
    h.key(Key::F6, Modifiers::SHIFT);
    assert!(h.studio.has_panel(Editor::Curves));
}

#[test]
fn graph_editor_empty_panel_insert_scrub_and_remove() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.key(Key::F6, Modifiers::SHIFT);
    h.frame(vec![]);
    let rect = h.rect("curve plot");
    h.frame(vec![Event::PointerMoved(rect.center())]);
    h.key(Key::I, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(1).unwrap().tracks.len(), 3);
    h.click(rect.center_top() + vec2(0., 8.));
    assert!((125..=126).contains(&h.studio.graph.timeline.frame));
    h.key(Key::I, Modifiers::NONE);
    h.key(Key::I, Modifiers::ALT);
    h.key(Key::ArrowLeft, Modifiers::SHIFT);
    h.key(Key::I, Modifiers::ALT);
    assert_eq!(h.studio.graph.get(1).unwrap().tracks.len(), 2);
    assert!(!h.studio.has_panel(Editor::Timeline));
}

#[test]
fn graph_editor_shortcuts_change_handle_type_and_interpolation() {
    let mut h = graph();
    h.frame(vec![Event::PointerMoved(point(&h, 43., 10.))]);
    h.key(Key::V, Modifiers::NONE);
    h.frame(vec![]);
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Free"));
    assert!(!Popup::is_any_open(&h.ctx));
    h.label("Free");
    h.click(point(&h, 59., -2.));
    h.label("Right handle");
    let field = h.label("-2.00");
    let before = h.studio.graph.clone();
    h.drag(PointerButton::Primary, field, field + vec2(54., 0.));
    assert_ne!(before, h.studio.graph);
    h.frame(vec![Event::PointerMoved(point(&h, 43., 10.))]);
    h.key(Key::T, Modifiers::NONE);
    h.frame(vec![]);
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Linear"));
    h.studio.graph.seek(61);
    assert_eq!(angle(&h), -9.5);
}

#[test]
fn graph_editor_click_insert_and_shift_drag_copy() {
    let mut h = graph();
    let pos = point(&h, 65., 22.);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(pos);
    assert_eq!(h.studio.graph.timeline.frame, 65);
    assert!((angle(&h) - 22.).abs() < 0.01);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.drag(PointerButton::Primary, pos, point(&h, 69., 23.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(h.studio.graph.timeline.frame, 69);
    h.key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(h.studio.graph.timeline.frame, 65);
    h.studio.graph.validate().unwrap();
}

#[test]
fn graph_editor_shift_click_and_copy_into_an_empty_timeline() {
    let mut h = graph();
    let first = h.studio.graph.timeline.active_id().unwrap();
    h.click(point(&h, 49., 9.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(point(&h, 25., 30.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.label("Copy (2)");
    h.key(Key::C, Modifiers::COMMAND);
    let second = h.studio.graph.add(Kind::Timeline, None);
    h.studio.graph.activate_timeline(Some(first));
    h.studio.graph.seek(60);
    h.frame(vec![]);
    let pose = angle(&h);
    h.click(h.label("Paste (2)"));
    h.frame(vec![]);
    h.label("Copy (2)");
    assert_eq!(angle(&h), pose);
    assert_eq!(h.studio.graph.timeline.editing_id(), Some(second));
    assert_eq!(h.studio.graph.timeline.active_id(), Some(first));
    h.studio.graph.activate_timeline(Some(second));
    assert_eq!(angle(&h), 30.);
    h.studio.graph.seek(84);
    assert_eq!(angle(&h), 9.);
    h.studio.graph.validate().unwrap();
}

#[test]
fn graph_editor_modal_move_and_scale_lock_to_time_or_values() {
    let mut h = graph();
    h.click(point(&h, 49., 9.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(point(&h, 25., 30.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.label("Copy (2)");
    for (tool, axis, amount) in [
        (Key::G, Key::Y, "3"),
        (Key::S, Key::Y, "2"),
        (Key::S, Key::X, "2"),
        (Key::G, Key::X, "-4"),
    ] {
        h.key(tool, Modifiers::NONE);
        assert!(h.studio.transforming_keys());
        h.key(axis, Modifiers::NONE);
        h.frame(vec![Event::Text(amount.into())]);
        h.key(Key::Enter, Modifiers::NONE);
        assert!(!h.studio.transforming_keys());
        h.label("Copy (2)");
    }
    assert_eq!(h.studio.graph.timeline.frame, 25);
    for (frame, value) in [(9, 43.5), (57, 1.5), (73, -28.)] {
        h.studio.graph.seek(frame);
        assert_eq!(angle(&h), value);
    }
    h.studio.graph.validate().unwrap();
}

#[test]
fn graph_editor_modal_mouse_transform_cancels_with_right_click() {
    let mut h = graph();
    h.click(point(&h, 49., 9.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(point(&h, 25., 30.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let before = h.studio.graph.clone();
    h.key(Key::G, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(point(&h, 32., 25.))]);
    assert_ne!(h.studio.graph, before);
    h.pointer_button(PointerButton::Secondary, point(&h, 32., 25.), true);
    h.pointer_button(PointerButton::Secondary, point(&h, 32., 25.), false);
    assert!(!h.studio.transforming_keys());
    assert_eq!(h.studio.graph, before);
    h.label("Copy (2)");
    h.key(Key::G, Modifiers::NONE);
    let at = point(&h, 37., 20.);
    h.frame(vec![Event::PointerMoved(at)]);
    h.click(at);
    assert!(!h.studio.transforming_keys());
    h.studio.graph.seek(30);
    assert!((angle(&h) - 25.).abs() < 0.01);
    h.studio.graph.seek(54);
    assert!((angle(&h) - 4.).abs() < 0.01);
    h.studio.graph.validate().unwrap();
}

#[test]
fn merge_timeline_menu_controls_and_undo() {
    let mut h = Harness::new(vec2(1580., 1050.));
    let g = &mut h.studio.graph;
    let a = g.add(Kind::Timeline, None);
    let b = g.add(Kind::Timeline, None);
    h.studio.selected = vec![a, b];
    h.frame(vec![]);
    let merge = h.add("Merge Timeline");
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.studio.graph.timeline.active_id(), Some(merge));
    assert_eq!(h.studio.graph.timeline.editing_id(), Some(b));
    h.label("Additive layers");
    h.click(h.label("Hide in viewport"));
    assert!(h.studio.graph.timeline.muted());
    h.click(h.label("Show in viewport"));
    h.click(h.label("+ New timeline"));
    let c = h.studio.graph.timeline.editing_id().unwrap();
    assert_ne!(b, c);
    assert_eq!(h.studio.graph.timeline.active_id(), Some(merge));
    assert_eq!(
        h.studio.graph.get(merge).unwrap().inputs,
        [Some(a), Some(b), Some(c), None]
    );
    h.studio.graph.validate().unwrap();
    for _ in 0..3 {
        h.frame(vec![]);
    }
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(h.studio.graph.timeline.editing_id(), Some(b));
    assert_eq!(
        h.studio.graph.get(merge).unwrap().inputs,
        [Some(a), Some(b), None]
    );
    h.studio.graph.validate().unwrap();
}

#[test]
fn merge_timeline_graph_edits_update_the_composite_only() {
    let mut h = graph();
    let a = h.studio.graph.timeline.active_id().unwrap();
    let b = h.studio.graph.duplicate(&[a])[0];
    let merge = h
        .studio
        .graph
        .add_from_selection(Kind::MergeTimeline(vec![]), &[a, b]);
    h.studio.graph.seek(60);
    h.frame(vec![]);
    let before = angle(&h);
    let original = h.studio.graph.get(2).unwrap().timeline_tracks[&a].clone();
    h.drag(
        PointerButton::Primary,
        point(&h, 59., -2.),
        point(&h, 61., 19.),
    );
    assert!(angle(&h) > before + 5.);
    assert_eq!(h.studio.graph.timeline.active_id(), Some(merge));
    assert_eq!(h.studio.graph.get(2).unwrap().timeline_tracks[&a], original);
}

#[test]
fn merge_timeline_retime_drag_and_reset_are_undoable_without_auto_keying_motion() {
    let mut h = Harness::new(vec2(1536., 960.));
    h.studio =
        Studio::read_project(std::path::Path::new("examples/Timeline-Crossfade.uv")).unwrap();
    let merge = h.studio.graph.timeline.active_id().unwrap();
    h.studio.selected = vec![merge];
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let timing = |h: &Harness, slot: usize| {
        let Kind::MergeTimeline(layers) = &h.studio.graph.get(merge).unwrap().kind else {
            unreachable!()
        };
        layers[slot].timing
    };
    let original = h.studio.graph.get(2).unwrap().timeline_tracks.clone();
    let weights = h.studio.graph.get(merge).unwrap().tracks.clone();
    assert_eq!(timing(&h, 1), Default::default());
    assert_eq!(angle(&h), 20.);
    h.click(h.label("Loop") - vec2(43., 0.));
    assert!(h.studio.before_keys().is_some());
    let at = h.label("Offset") + vec2(45., 0.);
    h.frame(vec![Event::PointerMoved(at)]);
    h.drag(PointerButton::Primary, at, at + vec2(12., 0.));
    let delayed = timing(&h, 1);
    assert!(delayed.offset > 0);
    let after_offset = angle(&h);
    assert!(after_offset < 20.);
    let at = h.label("1.00");
    h.frame(vec![Event::PointerMoved(at)]);
    h.drag(PointerButton::Primary, at, at + vec2(50., 0.));
    let stretched = timing(&h, 1);
    assert!(stretched.scale > 1.);
    assert!(angle(&h) < after_offset);
    assert_eq!(timing(&h, 0), Default::default());
    h.click(h.label("Reset Timing"));
    assert_eq!(timing(&h, 1), Default::default());
    assert_eq!(angle(&h), 20.);
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(timing(&h, 1), stretched);
    assert_eq!(h.studio.graph.get(2).unwrap().timeline_tracks, original);
    assert_eq!(h.studio.graph.get(merge).unwrap().tracks, weights);
    h.studio.graph.validate().unwrap();
}

#[test]
fn merge_timeline_weight_diamonds_slider_and_shortcuts() {
    let mut h = Harness::new(vec2(1536., 960.));
    let g = &mut h.studio.graph;
    let a = g.add(Kind::Timeline, None);
    g.rename(a, "Orbit");
    let b = g.add(Kind::Timeline, None);
    g.rename(b, "Sway");
    let merge = g.add_from_selection(Kind::MergeTimeline(vec![]), &[a, b]);
    h.studio.selected = vec![merge];
    h.studio.show_timeline();
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let count = |h: &Harness| h.studio.graph.get(merge).unwrap().tracks.len();
    let diamond = |h: &Harness| h.label("Solo") + vec2(35., 0.);
    h.click(diamond(&h));
    assert_eq!(count(&h), 1);
    h.label("Weight · Sway");
    h.studio.jump(21);
    h.frame(vec![]);
    let at = diamond(&h);
    h.click(at + vec2(57., 0.));
    let weight = |h: &Harness| {
        let Kind::MergeTimeline(layers) = &h.studio.graph.get(merge).unwrap().kind else {
            unreachable!()
        };
        layers[1].weight
    };
    assert!(weight(&h).abs() < 0.1);
    h.frame(vec![Event::PointerMoved(h.label("Weight"))]);
    h.key(Key::I, Modifiers::NONE);
    assert_eq!(count(&h), 1);
    h.studio.jump(11);
    assert!((weight(&h) - 0.5).abs() < 0.06);
    h.studio.jump(21);
    h.frame(vec![]);
    h.click(diamond(&h));
    assert_eq!(count(&h), 1);
    assert_eq!(weight(&h), 1.);
    h.studio.jump(1);
    h.frame(vec![]);
    h.click(diamond(&h));
    assert_eq!(count(&h), 0);
    h.studio.graph.validate().unwrap();
}
