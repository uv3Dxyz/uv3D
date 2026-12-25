use super::*;
use crate::geometry::Primitive;

fn position(g: &Graph) -> f32 {
    g.evaluate().parts[0].model.w_axis.x
}
fn translation(g: &mut Graph) -> &mut f32 {
    let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
        panic!()
    };
    &mut t.translation[0]
}
pub(super) fn animated() -> Graph {
    let mut g = Graph::default();
    for (frame, x) in [(21, 20.), (1, 0.), (21, 8.)] {
        g.seek(frame);
        *translation(&mut g) = x;
        assert!(g.key_node(2, Some("Translation X"), false));
    }
    g
}

#[test]
fn interpolation_holds_endpoints_and_replaces_existing_keys() {
    let mut g = animated();
    assert_eq!(g.get(2).unwrap().tracks[0].keys.len(), 2);
    for (mode, x) in [
        (Interpolation::Smooth, 1.25),
        (Interpolation::Linear, 2.),
        (Interpolation::Constant, 0.),
    ] {
        g.get_mut(2).unwrap().tracks[0].keys[0].interpolation = mode;
        for (frame, value) in [(-8, 0.), (6, x), (21, 8.), (300, 8.)] {
            g.seek(frame);
            assert_eq!(position(&g), value);
        }
    }
}

#[test]
fn auto_key_only_records_changed_channels_and_ignores_scrubbing() {
    let ctx = Context::default();
    let mut studio = Studio {
        graph: animated(),
        ..Default::default()
    };
    studio.graph.timeline.auto_key = true;
    let snapshot = studio.before_keys();
    studio.jump(11);
    studio.finish_keys(&ctx, snapshot, false);
    assert_eq!(studio.graph.get(2).unwrap().tracks[0].keys.len(), 2);
    let snapshot = studio.before_keys();
    *translation(&mut studio.graph) = 5.;
    studio.finish_keys(&ctx, snapshot, false);
    let tracks = &studio.graph.get(2).unwrap().tracks;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].keys[1].value[0], 5.);
    studio.jump(10);
    studio.jump(11);
    assert_eq!(position(&studio.graph), 5.);
}

#[test]
fn scrub_does_not_change_history_or_discard_unkeyed_edits_in_comparisons() {
    let mut g = animated();
    let saved = g.clone();
    g.seek(11);
    assert_eq!(g, saved);
    *translation(&mut g) = 7.;
    assert_ne!(g, saved);
    g.seek(1);
    let mut studio = Studio {
        graph: g,
        ..Default::default()
    };
    studio.history.add_undo(&studio.graph);
    studio.jump(11);
    studio.history.add_undo(&studio.graph);
    assert!(!studio.history.has_undo(&studio.graph));
    *translation(&mut studio.graph) = 6.;
    studio.graph.key_node(2, None, false);
    studio.history.add_undo(&studio.graph);
    studio.jump(16);
    studio.history_step(false);
    assert_eq!(studio.graph.timeline.frame, 16);
    assert_eq!(position(&studio.graph), 6.75);
    studio.history_step(true);
    assert_eq!(position(&studio.graph), 7.);
}

#[test]
fn retime_copy_replace_delete_and_duplicate() {
    let mut app = Studio {
        graph: animated(),
        ..Default::default()
    };
    let first = Mark {
        node: 2,
        path: None,
        frame: 1,
    };
    app.select_key(Some(first.clone()));
    app.move_keys(Drag {
        mark: first.clone(),
        to: 12,
        copy: true,
    });
    assert_eq!(app.graph.adjacent_key(true), Some(21));
    assert_eq!(app.graph.adjacent_key(false), Some(1));
    app.select_key(Some(first.clone()));
    app.move_keys(Drag {
        mark: first,
        to: 21,
        copy: false,
    });
    let mut g = app.graph;
    assert_eq!(position(&g), 0.);
    let id = g.duplicate(&[2])[0];
    assert!(g.key_node(id, None, true));
    assert_eq!(g.get(id).unwrap().tracks[0].keys.len(), 1);
    assert_eq!(g.get(2).unwrap().tracks[0].keys.len(), 2);
    g.seek(12);
    assert!(g.key_node(id, None, true));
    assert!(g.get(id).unwrap().tracks.is_empty());
    g.validate().unwrap();
}

#[test]
fn shape_keys_follow_target_copies_and_disconnects() {
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::CUBE), None);
    let target = g.add(Kind::Source(Primitive::CUBE), None);
    let blend = g.add_from_selection(Kind::BlendShape(Default::default()), &[base, target]);
    assert!(g.key_node(blend, None, false));
    g.seek(11);
    g.get_mut(blend)
        .unwrap()
        .kind
        .target_mix_mut()
        .unwrap()
        .weights
        .insert(target, 1.);
    assert!(g.key_node(blend, None, false));
    let active = g.add(Kind::Timeline, None);
    let blank = g.add(Kind::Timeline, None);
    let ids = g.duplicate(&[target, blend]);
    g.activate_timeline(Some(active));
    g.seek(6);
    assert_eq!(g.get(blend).unwrap().shape_weight(target), 0.5);
    assert_eq!(g.get(ids[1]).unwrap().shape_weight(ids[0]), 0.5);
    g.validate().unwrap();
    g.activate_timeline(Some(blank));
    g.disconnect(blend, 1);
    g.activate_timeline(Some(active));
    assert!(g.get(blend).unwrap().tracks.is_empty());
    assert_eq!(g.get(ids[1]).unwrap().shape_weight(ids[0]), 0.5);
    g.validate().unwrap();
}

#[test]
fn timeline_and_color_roundtrip_and_validate() {
    let mut studio = Studio {
        graph: animated(),
        ..Default::default()
    };
    studio.show_timeline();
    let g = &mut studio.graph;
    let timer = g.add(Kind::Timeline, Some(3));
    assert!(!g.get(timer).unwrap().displayable());
    assert!(!g.connect(timer, 2, 0));
    for (frame, color) in [(1, [255, 0, 0]), (61, [0, 0, 255])] {
        g.seek(frame);
        let Kind::Material(m) = &mut g.get_mut(3).unwrap().kind else {
            panic!()
        };
        m.color = color;
        g.key_node(3, None, false);
    }
    g.timeline.fps = 30;
    g.seek(31);
    assert_eq!(g.timeline.seconds(), 1.);
    assert_eq!(g.evaluate().parts[0].material.color, [128, 0, 128]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.uv");
    studio.save_project(&path).unwrap();
    let mut loaded = Studio::read_project(&path).unwrap();
    assert_eq!(loaded.graph.timeline.frame, 31);
    assert_eq!(loaded.graph, studio.graph);
    assert!(loaded.has_panel(crate::Editor::Timeline));
    loaded.graph.seek(61);
    assert_eq!(loaded.graph.evaluate().parts[0].material.color, [0, 0, 255]);
    assert_eq!(loaded.graph, studio.graph);
    loaded.graph.timeline.fps = 0;
    assert!(loaded.graph.validate().is_err());
    loaded.graph.timeline.fps = 60;
    loaded.graph.get_mut(3).unwrap().tracks[0].keys[0].value[0] = 500.;
    assert!(loaded.graph.validate().is_err());
    let mut g = animated();
    g.get_mut(2).unwrap().tracks[0].keys.reverse();
    assert!(g.validate().is_err());
}

#[test]
fn playback_uses_elapsed_time_loops_inclusively_and_stops() {
    let ctx = Context::default();
    let mut app = Studio::default();
    app.graph.timeline = Timeline {
        start: 3,
        end: 6,
        frame: 3,
        fps: 4,
        ..Default::default()
    };
    let tick = |time: f64, app: &mut Studio| {
        let mut output = ctx.run_ui(
            RawInput {
                time: Some(time),
                ..Default::default()
            },
            |_| {
                if time == 0. && app.playback.started.is_none() {
                    app.toggle_play(&ctx)
                }
                app.advance_timeline(&ctx);
            },
        );
        output.textures_delta.clear();
    };
    tick(0., &mut app);
    tick(0.75, &mut app);
    assert_eq!(app.graph.timeline.frame, 6);
    tick(1., &mut app);
    assert_eq!(app.graph.timeline.frame, 3);
    app.graph.timeline.looping = false;
    tick(2., &mut app);
    assert_eq!(app.graph.timeline.frame, 6);
    assert!(app.playback.started.is_none());
    app.play(&ctx, true);
    tick(2.5, &mut app);
    assert_eq!(app.graph.timeline.frame, 4);
    tick(3., &mut app);
    assert_eq!(app.graph.timeline.frame, 3);
    assert!(app.playback.started.is_none());
}

#[test]
fn graph_editor_bezier_solves_frame_coordinates_and_survives_rekey_and_save() {
    let mut g = animated();
    // At t=0.5 these four x positions give frame 8, not the midpoint.
    let track = &mut g.get_mut(2).unwrap().tracks[0];
    track.move_handle(0, 0, 1, [3., 8.], true);
    track.move_handle(1, 0, 0, [11., 8.], true);
    assert_eq!(track.keys[0].interpolation, Interpolation::Bezier);
    // x(.5) = (1 + 3*3 + 3*11 + 21)/8. y(.5) = 7.
    assert_eq!(track.segment(0, 0).value(8.), 7.);
    g.seek(8);
    assert_eq!(position(&g), 7.);
    let start = g.clone();
    g.seek(1);
    g.key_node(2, Some("Translation X"), false);
    assert_eq!(g, start);
    let mut studio = Studio {
        graph: g,
        ..Default::default()
    };
    studio.toggle_animation_panel(crate::Editor::Curves);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("curves.uv");
    studio.save_project(&path).unwrap();
    let mut loaded = Studio::read_project(&path).unwrap();
    assert!(loaded.has_panel(crate::Editor::Curves));
    loaded.graph.seek(8);
    assert_eq!(position(&loaded.graph), 7.);
    assert_eq!(loaded.graph, start);
}

#[test]
fn graph_editor_handle_modes_align_split_and_follow_neighbors() {
    use curves::Mode;
    let mut g = animated();
    g.seek(11);
    *translation(&mut g) = 6.;
    g.key_node(2, Some("Translation X"), false);
    let t = &mut g.get_mut(2).unwrap().tracks[0];
    for key in &mut t.keys {
        key.interpolation = Interpolation::Bezier;
    }
    t.change_mode(1, 0, Mode::Aligned);
    t.move_handle(1, 0, 1, [13., 9.], false);
    let [x, y] = t.segment(0, 0).points[2];
    assert!(((y - 6.) / (x - 11.) - 1.5).abs() < 1e-8);
    t.move_handle(1, 0, 1, [15., -3.], true);
    assert_eq!(t.segment(0, 0).points[2], [x, y]);
    assert_eq!(t.keys[1].handles[0].mode, Mode::Free);
    for i in 0..3 {
        t.change_mode(i, 0, Mode::Vector);
    }
    assert_eq!(t.sample(6)[0], 3.);
    assert_eq!(t.sample(16)[0], 7.);
    t.keys[1].value[0] = 10.;
    t.change_mode(1, 0, Mode::Clamped);
    assert_eq!(t.segment(1, 0).points[1][1], 10.);
    t.change_mode(1, 0, Mode::Auto);
    assert!(t.segment(1, 0).points[1][1] > 10.);
    g.validate().unwrap();
}

#[test]
fn graph_editor_clamps_bounded_values_and_rejects_malformed_handles() {
    let mut g = Graph::default();
    for frame in [1, 21] {
        g.seek(frame);
        g.key_node(3, Some("Roughness"), false);
    }
    let track = &mut g.get_mut(3).unwrap().tracks[0];
    track.move_handle(0, 0, 1, [3., 100.], false);
    g.seek(11);
    assert_eq!(g.evaluate().parts[0].material.roughness, 1.);
    g.validate().unwrap();
    let mut json = serde_json::to_value(g).unwrap();
    json["nodes"][2]["tracks"][0]["keys"][0]["handles"][0]["offsets"][1][0] =
        serde_json::json!(-2.);
    let damaged: Graph = serde_json::from_value(json).unwrap();
    assert!(damaged.validate().is_err());
}

#[test]
fn graph_editor_color_handles_are_independent_and_legacy_smooth_loads() {
    let mut g = Graph::default();
    for (frame, color) in [(1, [0, 0, 0]), (21, [200, 200, 200])] {
        g.seek(frame);
        let Kind::Material(m) = &mut g.get_mut(3).unwrap().kind else {
            unreachable!()
        };
        m.color = color;
        g.key_node(3, Some("Base color"), false);
    }
    let json = serde_json::to_string(&g).unwrap();
    assert!(!json.contains("\"handles\""));
    let mut g: Graph = serde_json::from_str(&json).unwrap();
    g.get_mut(3).unwrap().tracks[0].move_handle(0, 1, 1, [3., 210.], false);
    g.seek(11);
    let color = g.evaluate().parts[0].material.color;
    assert_eq!([color[0], color[2]], [100, 100]);
    assert!(color[1] > 100);
    g.validate().unwrap();
}

#[cfg(test)]
pub(crate) fn graph_editor_example() -> Studio {
    let mut app = Studio {
        selected: vec![2],
        ..Default::default()
    };
    app.toggle_animation_panel(crate::Editor::Curves);
    let g = &mut app.graph;
    let id = g.add(Kind::Timeline, None);
    g.get_mut(id).unwrap().position = [218., 80.];
    g.timeline.end = 121;
    g.timeline.interpolation = Interpolation::Bezier;
    for (frame, rotation) in [
        (1, [-18., 12., 32.]),
        (25, [30., -18., 9.]),
        (49, [9., 26., -28.]),
        (73, [-28., 3., 16.]),
        (97, [15., -30., -5.]),
        (121, [-18., 12., 32.]),
    ] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.rotation = rotation;
        for path in ["Rotation X", "Rotation Y", "Rotation Z"] {
            g.key_node(2, Some(path), false);
        }
    }
    g.get_mut(2).unwrap().tracks[0].move_handle(2, 0, 1, [59., -2.], false);
    let Kind::Material(m) = &mut g.get_mut(3).unwrap().kind else {
        unreachable!()
    };
    m.color = [110, 192, 238];
    g.seek(49);
    app.select_key(Some(Mark {
        node: 2,
        path: Some("rotation_x".into()),
        frame: 49,
    }));
    app
}

#[test]
fn timeline_switch_samples_only_one_take_at_the_shared_frame() {
    let mut g = Graph::default();
    for (frame, x) in [(1, 0.), (21, 8.)] {
        g.seek(frame);
        *translation(&mut g) = x;
        assert!(g.key_node(2, Some("Translation X"), false));
    }
    let first = g.add(Kind::Timeline, None);
    g.seek(11);
    assert_eq!(g.timeline.active_id(), Some(first));
    assert_eq!(position(&g), 4.);
    let second = g.add(Kind::Timeline, None);
    assert_eq!(g.timeline.active_id(), Some(second));
    assert_eq!(position(&g), 0.);
    assert_eq!(g.adjacent_key(true), None);
    for (frame, x) in [(1, -8.), (21, -4.)] {
        g.seek(frame);
        *translation(&mut g) = x;
        g.key_node(2, Some("Translation X"), false);
    }
    g.seek(11);
    let color = g.evaluate().parts[0].material.color;
    g.key_node(3, Some("Base color"), false);
    g.seek(13);
    let Kind::Material(m) = &mut g.get_mut(3).unwrap().kind else {
        unreachable!()
    };
    m.color = [255, 0, 0];
    g.key_node(3, Some("Base color"), false);
    assert!(g.activate_timeline(Some(first)));
    assert_eq!(g.evaluate().parts[0].material.color, color);
    assert!(g.activate_timeline(Some(second)));
    assert_eq!(g.evaluate().parts[0].material.color, [255, 0, 0]);
    g.seek(11);
    assert_eq!(position(&g), -6.);
    assert!(!g.activate_timeline(Some(3)));
    assert!(g.activate_timeline(Some(first)));
    assert_eq!(position(&g), 4.);
    assert_eq!(g.timeline.frame, 11);
    assert_eq!(g.timeline.editing_id(), Some(second));
    assert_eq!(g.adjacent_key(true), Some(13));
    assert!(g.select_editor_timeline(first));
    assert_eq!(g.adjacent_key(true), Some(21));
    assert!(g.activate_timeline(None));
    g.seek(12);
    assert_eq!(position(&g), 0.);
    assert!(!g.key_node(2, None, false));
    assert!(g.nodes.iter().all(|node| node.tracks.is_empty()));
    *translation(&mut g) = 2.;
    g.activate_timeline(Some(first));
    g.activate_timeline(Some(second));
    g.activate_timeline(None);
    assert_eq!(position(&g), 2.);
    g.validate().unwrap();
}

#[test]
fn timeline_copies_are_independent_and_survive_save_delete_and_mute() {
    let mut app = Studio {
        graph: animated(),
        ..Default::default()
    };
    let g = &mut app.graph;
    let first = g.add(Kind::Timeline, None);
    g.get_mut(2).unwrap().tracks[0].move_handle(0, 0, 1, [4., 7.], false);
    let original = g.get(2).unwrap().tracks.clone();
    let second = g.add(Kind::Timeline, None);
    let copy = g.duplicate(&[first])[0];
    assert_eq!(g.timeline.active_id(), Some(copy));
    assert_eq!(position(g), 8.);
    assert_eq!(g.get(2).unwrap().tracks, original);
    g.get_mut(2).unwrap().tracks[0].move_handle(0, 0, 1, [3., 1.], false);
    *translation(g) = 17.;
    g.key_node(2, Some("Translation X"), false);
    g.activate_timeline(Some(first));
    assert_eq!(g.get(2).unwrap().tracks, original);
    assert_eq!(position(g), 8.);
    g.remove(&[first]);
    assert_eq!(g.timeline.active_id(), Some(second));
    assert!(g.get(2).unwrap().tracks.is_empty());
    g.activate_timeline(None);
    g.validate().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("takes.uv");
    app.save_project(&path).unwrap();
    let mut loaded = Studio::read_project(&path).unwrap();
    let g = &mut loaded.graph;
    assert_eq!(*g, app.graph);
    assert!(g.timeline.muted());
    assert!(g.activate_timeline(Some(copy)));
    assert_eq!(position(g), 17.);
    g.remove(&[second, copy]);
    assert_eq!(g.timeline.source, Source::Project);
    assert_eq!(position(g), 17.);
    assert!(g.key_node(2, None, false));
    g.validate().unwrap();
}

#[test]
fn timeline_switch_does_not_record_hidden_or_restored_properties() {
    let mut app = Studio::default();
    let ctx = Context::default();
    let first = app.graph.add(Kind::Timeline, None);
    app.graph.timeline.auto_key = true;
    let snapshot = app.before_keys();
    *translation(&mut app.graph) = 9.;
    app.finish_keys(&ctx, snapshot, false);
    let before = app.before_keys();
    let second = app.graph.add(Kind::Timeline, None);
    app.finish_keys(&ctx, before, false);
    assert_eq!(position(&app.graph), 0.);
    assert!(app.graph.get(2).unwrap().tracks.is_empty());
    app.graph.activate_timeline(None);
    assert!(app.before_keys().is_none());
    app.graph.activate_timeline(Some(first));
    assert_eq!(position(&app.graph), 9.);
    app.graph.activate_timeline(Some(second));
    assert!(app.graph.get(2).unwrap().tracks.is_empty());
}

#[test]
fn timeline_migrates_legacy_keys_and_rejects_bad_hidden_data() {
    let mut g = animated();
    let first = g.add(Kind::Timeline, None);
    let mut json = serde_json::to_value(g).unwrap();
    json["timeline"].as_object_mut().unwrap().remove("source");
    json["timeline"].as_object_mut().unwrap().remove("editor");
    json["nodes"][1]["tracks"][0]
        .as_object_mut()
        .unwrap()
        .remove("rest");
    let mut g: Graph = serde_json::from_value(json).unwrap();
    g.validate().unwrap();
    g.normalize_after_load();
    assert_eq!(g.timeline.active_id(), Some(first));
    assert_eq!(g.timeline.editing_id(), Some(first));
    g.seek(11);
    assert_eq!(position(&g), 4.);
    let second = g.add(Kind::Timeline, None);
    assert_eq!(position(&g), 0.);
    g.validate().unwrap();
    let mut invalid = g.clone();
    invalid.timeline.source = Source::Timeline(3);
    assert!(invalid.validate().is_err());
    invalid.timeline.source = Source::Timeline(second);
    invalid.timeline.editor = Some(3);
    assert!(invalid.validate().is_err());
    let keys = g
        .get_mut(2)
        .unwrap()
        .timeline_tracks
        .get_mut(&first)
        .unwrap();
    Arc::make_mut(keys)[0].keys.reverse();
    assert!(g.validate().is_err());
    g.remove(&[first]);
    assert_eq!(g.timeline.active_id(), Some(second));
    g.validate().unwrap();
}

#[test]
fn timeline_edits_only_touch_the_displayed_keys_and_survive_reload() {
    let mut app = Studio {
        graph: animated(),
        ..Default::default()
    };
    let g = &mut app.graph;
    let first = g.add(Kind::Timeline, None);
    let second = g.add(Kind::Timeline, None);
    assert!(g.activate_timeline(Some(first)));
    assert!(!g.select_editor_timeline(2));
    g.seek(11);
    assert_eq!(position(g), 4.);
    let visible = g.get(2).unwrap().tracks.clone();
    assert!(g.key_node(2, Some("Translation X"), false));
    let mark = Mark {
        node: 2,
        frame: 11,
        path: None,
    };
    app.select_key(Some(mark.clone()));
    app.move_keys(Drag {
        mark,
        to: 21,
        copy: false,
    });
    let g = &app.graph;
    assert_eq!(position(g), 8.);
    assert_eq!(g.get(2).unwrap().tracks, visible);
    assert_eq!(
        g.get(2).unwrap().editor_tracks(g.timeline)[0].sample(21)[0],
        4.
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("editor-and-viewport.uv");
    app.save_project(&path).unwrap();
    let mut loaded = Studio::read_project(&path).unwrap();
    let g = &mut loaded.graph;
    assert_eq!(g.timeline.active_id(), Some(first));
    assert_eq!(g.timeline.editing_id(), Some(second));
    assert_eq!(position(g), 8.);
    assert!(g.key_node(2, None, true));
    assert!(g.get(2).unwrap().editor_tracks(g.timeline).is_empty());
    assert_eq!(g.get(2).unwrap().tracks, visible);
    g.validate().unwrap();
    g.remove(&[second]);
    assert_eq!(g.timeline.active_id(), Some(first));
    assert_eq!(g.timeline.editing_id(), Some(first));
    g.validate().unwrap();
}

#[test]
fn timeline_auto_key_records_on_editor_timeline_and_scrubs_the_viewport_timeline() {
    let mut app = Studio {
        graph: animated(),
        ..Default::default()
    };
    let first = app.graph.add(Kind::Timeline, None);
    let second = app.graph.add(Kind::Timeline, None);
    app.graph.activate_timeline(Some(first));
    app.graph.timeline.auto_key = true;
    app.graph.seek(11);
    let snapshot = app.before_keys();
    *translation(&mut app.graph) = 17.;
    app.finish_keys(&Context::default(), snapshot, false);
    let g = &mut app.graph;
    g.seek(11);
    assert_eq!(position(g), 4.);
    assert_eq!(
        g.get(2).unwrap().editor_tracks(g.timeline)[0].sample(11)[0],
        17.
    );
    g.activate_timeline(Some(second));
    assert_eq!(position(g), 17.);
    g.select_editor_timeline(first);
    g.remove(&[second]);
    assert_eq!(g.timeline.editing_id(), Some(first));
    assert_eq!(position(g), 4.);
    g.validate().unwrap();
}

#[test]
fn timeline_clipboard_preserves_handles_rgb_and_spacing_and_only_replaces_collisions() {
    let mut app = Studio {
        graph: animated(),
        ..Default::default()
    };
    let source = app.graph.add(Kind::Timeline, None);
    let g = &mut app.graph;
    let track = &mut g.get_mut(2).unwrap().tracks[0];
    track.move_handle(0, 0, 1, [3., 8.], true);
    track.move_handle(1, 0, 0, [11., 8.], true);
    let expected = track.keys.clone();
    for (frame, color) in [(6, [16, 120, 213]), (21, [42, 140, 50])] {
        g.seek(frame);
        let Kind::Material(m) = &mut g.get_mut(3).unwrap().kind else {
            unreachable!()
        };
        m.color = color;
        g.key_node(3, Some("Base color"), false);
    }
    let track = &mut g.get_mut(3).unwrap().tracks[0];
    track.move_handle(0, 1, 1, [8., 85.], true);
    let color = track.keys[0];
    let destination = g.add(Kind::Timeline, None);
    g.seek(101);
    *translation(g) = 123.;
    g.key_node(2, Some("Translation X"), false);
    g.seek(108);
    *translation(g) = 99.;
    g.key_node(2, Some("Translation X"), false);
    g.activate_timeline(Some(source));
    g.select_editor_timeline(source);
    for (node, frame) in [(2, 1), (2, 21), (3, 6)] {
        app.playback.selection.add(
            g,
            Mark {
                node,
                path: None,
                frame,
            },
            false,
        );
    }
    app.copy_keys(&Context::default());
    app.playback.clear_editor_selection();
    app.graph.select_editor_timeline(destination);
    app.graph.seek(101);
    let pose = position(&app.graph);
    app.paste_keys();
    let g = &app.graph;
    assert_eq!(position(g), pose);
    assert_eq!(g.get(2).unwrap().tracks[0].keys, expected);
    let track = &g.get(2).unwrap().editor_tracks(g.timeline)[0];
    assert_eq!(track.keys.len(), 3);
    assert_eq!(
        track.keys[0],
        Keyframe {
            frame: 101,
            ..expected[0]
        }
    );
    assert_eq!(track.keys[1].frame, 108);
    assert_eq!(track.keys[1].value[0], 99.);
    assert_eq!(
        track.keys[2],
        Keyframe {
            frame: 121,
            ..expected[1]
        }
    );
    assert_eq!(
        g.get(3).unwrap().editor_tracks(g.timeline)[0].keys,
        [Keyframe {
            frame: 106,
            ..color
        }]
    );
    app.playback
        .selection
        .set_interpolation(&mut app.graph, Interpolation::Constant);
    let track = &app.graph.get(2).unwrap().editor_tracks(app.graph.timeline)[0];
    assert_eq!(track.keys[0].interpolation, Interpolation::Constant);
    assert_eq!(track.keys[1].interpolation, Interpolation::Smooth);
    app.delete_keys();
    let g = &app.graph;
    assert_eq!(g.get(2).unwrap().editor_tracks(g.timeline)[0].keys.len(), 1);
    assert!(g.get(3).unwrap().editor_tracks(g.timeline).is_empty());
    assert_eq!(g.get(2).unwrap().tracks[0].keys, expected);
    g.validate().unwrap();
}

#[test]
fn timeline_clipboard_handles_overlapping_paste_limits_and_removed_nodes() {
    let mut app = Studio {
        graph: animated(),
        ..Default::default()
    };
    for frame in [1, 21] {
        app.playback.selection.add(
            &app.graph,
            Mark {
                node: 2,
                frame,
                path: None,
            },
            false,
        );
    }
    app.copy_keys(&Context::default());
    app.graph.seek(21);
    app.paste_keys();
    let t = &app.graph.get(2).unwrap().tracks[0];
    assert_eq!(t.keys.len(), 3);
    assert_eq!(t.sample(21)[0], 0.);
    assert_eq!(t.sample(41)[0], 8.);
    app.graph.seek(MAX - 1);
    let before = app.graph.clone();
    app.paste_keys();
    assert_eq!(app.graph, before);
    app.graph.remove(&[2]);
    app.graph.seek(1);
    app.paste_keys();
    app.graph.validate().unwrap();
    assert!(app.graph.nodes.iter().all(|n| n.tracks.is_empty()));
}

fn layered() -> (Graph, NodeId, NodeId, NodeId) {
    let mut g = Graph::default();
    let mut sources = vec![];
    for end in [8., 4.] {
        sources.push(g.add(Kind::Timeline, None));
        for (frame, x) in [(1, 0.), (21, end)] {
            g.seek(frame);
            *translation(&mut g) = x;
            assert!(g.key_node(2, Some("translation_x"), false));
            let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
                unreachable!()
            };
            t.scale[0] = 1. + x / 4.;
            assert!(g.key_node(2, Some("scale_x"), false));
        }
    }
    let merge = g.add_from_selection(Kind::MergeTimeline(vec![]), &sources);
    g.seek(11);
    (g, sources[0], sources[1], merge)
}

fn set_layer(g: &mut Graph, id: NodeId, slot: usize, weight: f32, mute: bool, solo: bool) {
    let Kind::MergeTimeline(layers) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    layers[slot].weight = weight;
    layers[slot].mute = mute;
    layers[slot].solo = solo;
    g.refresh_merge(id);
}

fn retime(g: &mut Graph, id: NodeId, slot: usize, offset: i32, scale: f64) {
    let Kind::MergeTimeline(layers) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    layers[slot].timing = merge::Timing { offset, scale };
    g.refresh_merge(id);
}

#[test]
fn merge_timeline_retimes_each_source_at_fractional_frames_without_editing_keys() {
    let (mut g, a, b, merge) = layered();
    for tracks in g.get_mut(2).unwrap().timeline_tracks.values_mut() {
        for track in Arc::make_mut(tracks) {
            track.keys[0].interpolation = Interpolation::Linear;
        }
    }
    let original = g.get(2).unwrap().timeline_tracks.clone();
    retime(&mut g, merge, 0, 5, 2.);
    retime(&mut g, merge, 1, -2, 0.5);
    // At 11, take A samples 3.5 and B holds its last pose at 25.
    assert_eq!(position(&g), 5.);
    assert_eq!(g.evaluate().parts[0].model.x_axis.x, 2.25);
    let before = g.clone();
    for (frame, x) in [(-10, 0.), (1, 0.8), (6, 2.8), (7, 3.4), (46, 12.)] {
        g.seek(frame);
        assert!((position(&g) - x).abs() < 1e-5);
        assert!(before.same_animation_state(&g));
    }
    g.timeline.start = 7;
    g.seek(11);
    assert_eq!(position(&g), 5.);
    set_layer(&mut g, merge, 0, 1., false, true);
    assert_eq!(position(&g), 1.);
    set_layer(&mut g, merge, 0, 1., true, false);
    assert_eq!(position(&g), 4.);
    assert_eq!(g.get(2).unwrap().timeline_tracks, original);
    g.activate_timeline(Some(a));
    assert_eq!(position(&g), 4.);
    g.activate_timeline(Some(b));
    assert_eq!(position(&g), 2.);
    g.validate().unwrap();
}

#[test]
fn merge_timeline_retiming_preserves_project_weight_keys_and_driver_samples() {
    let (mut g, a, b, merge) = layered();
    g.timeline.interpolation = Interpolation::Linear;
    for (frame, x, y) in [(1, 1., 0.), (21, 0., 1.)] {
        g.seek(frame);
        animate_weight(&mut g, merge, a, x);
        animate_weight(&mut g, merge, b, y);
    }
    let curves = g.get(merge).unwrap().tracks.clone();
    retime(&mut g, merge, 0, 5, 1.);
    retime(&mut g, merge, 1, 0, 2.);
    let node = g.get(2).unwrap();
    let spec = node
        .parameter_fields()
        .into_iter()
        .find(|f| f.spec.key == "translation_x")
        .unwrap()
        .spec;
    // At project frame 11 both weights are 0.5 and both smooth curves
    // are at source frame 6. The plot query leaves the playhead at 21.
    let weights = g.mix_weights_at(Some(11)).unwrap();
    assert_eq!(
        node.track_value_with_weights(&spec, Some(11), Some(&weights)),
        Some(uv3d::parameters::Value::Float(0.9375))
    );
    assert_eq!(g.timeline.frame, 21);
    assert_eq!(position(&g), 2.);
    g.seek(11);
    assert_eq!(position(&g), 0.9375);
    assert_eq!(g.get(merge).unwrap().tracks, curves);
    let app = Studio {
        graph: g,
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retimed.uv");
    app.write_project_copy(&path).unwrap();
    let mut loaded = Studio::read_project(&path).unwrap();
    assert_eq!(loaded.graph, app.graph);
    loaded.graph.seek(21);
    assert_eq!(position(&loaded.graph), 2.);
    assert!(app.graph.same_animation_state(&loaded.graph));
}

#[test]
fn merge_timeline_records_properties_at_source_time_and_weights_at_project_time() {
    let (mut g, a, b, merge) = layered();
    retime(&mut g, merge, 1, 2, 2.);
    let other = g.get(2).unwrap().timeline_tracks[&a].clone();
    set_layer(&mut g, merge, 1, 0.5, false, false);
    assert_eq!(g.key_frame(2), 5);
    assert_eq!(g.key_frame(merge), 11);
    *translation(&mut g) = 7.;
    assert!(g.key_node(2, Some("translation_x"), false));
    assert_eq!(position(&g), 7.);
    let t = &g.get(2).unwrap().timeline_tracks[&b][0];
    assert_eq!(t.keys[1].frame, 5);
    assert!((t.keys[1].value[0] - 6.).abs() < 1e-5);
    assert!(g.key_node(2, Some("translation_x"), true));
    assert_eq!(g.get(2).unwrap().timeline_tracks[&b][0].keys.len(), 2);
    g.timeline.auto_key = true;
    let mut app = Studio {
        graph: g,
        ..Default::default()
    };
    let before = app.before_keys();
    *translation(&mut app.graph) = 6.;
    app.finish_keys(&Context::default(), before, false);
    assert_eq!(position(&app.graph), 6.);
    assert_eq!(
        app.graph.get(2).unwrap().timeline_tracks[&b][0].keys[1].frame,
        5
    );
    assert_eq!(app.graph.get(2).unwrap().timeline_tracks[&a], other);
    app.graph.validate().unwrap();
}

#[test]
fn merge_timeline_stretches_bezier_curves_without_moving_handles() {
    let (mut g, a, _, merge) = layered();
    let tracks = g.get_mut(2).unwrap().timeline_tracks.get_mut(&a).unwrap();
    let t = &mut Arc::make_mut(tracks)[0];
    t.move_handle(0, 0, 1, [5., 8.], true);
    t.move_handle(1, 0, 0, [18., 7.], true);
    let curve = t.clone();
    set_layer(&mut g, merge, 0, 1., false, true);
    retime(&mut g, merge, 0, -1, 2.);
    let expected = curve.segment(0, 0).value(6.5) as f32;
    assert_eq!(position(&g), expected);
    assert!(curve.sample(6)[0] < expected && expected < curve.sample(7)[0]);
    assert_eq!(g.get(2).unwrap().timeline_tracks[&a][0], curve);
}

#[test]
fn merge_timeline_retiming_handles_stepped_keys_and_rejects_bad_settings() {
    let (mut g, a, _, merge) = layered();
    let tracks = g.get_mut(2).unwrap().timeline_tracks.get_mut(&a).unwrap();
    let track = &mut Arc::make_mut(tracks)[0];
    track.keys[0].interpolation = Interpolation::Constant;
    track.keys[1].frame = 51;
    set_layer(&mut g, merge, 0, 1., false, true);
    retime(&mut g, merge, 0, 0, 2.2);
    g.seek(110);
    assert_eq!(position(&g), 0.);
    g.seek(111);
    assert_eq!(position(&g), 8.);
    for scale in [0., -1., f64::NAN, f64::INFINITY, 101.] {
        let Kind::MergeTimeline(layers) = &mut g.get_mut(merge).unwrap().kind else {
            unreachable!()
        };
        layers[0].timing.scale = scale;
        assert!(g.validate().is_err());
    }
}

#[test]
fn merge_timeline_adds_deltas_and_keeps_source_curves_independent() {
    let (mut g, a, b, merge) = layered();
    assert_eq!(g.timeline.active_id(), Some(merge));
    assert_eq!(g.timeline.editing_id(), Some(b));
    assert_eq!(position(&g), 6.);
    assert_eq!(g.evaluate().parts[0].model.x_axis.x, 2.5);
    assert!(!g.select_editor_timeline(merge));
    let before = g.get(2).unwrap().timeline_tracks.clone();
    set_layer(&mut g, merge, 1, 0.5, false, false);
    assert_eq!(position(&g), 5.);
    set_layer(&mut g, merge, 1, -1., false, false);
    assert_eq!(position(&g), 2.);
    set_layer(&mut g, merge, 1, 1., false, true);
    assert_eq!(position(&g), 2.);
    set_layer(&mut g, merge, 1, 1., true, true);
    assert_eq!(position(&g), 4.);
    set_layer(&mut g, merge, 0, 0., false, false);
    assert_eq!(position(&g), 0.);
    assert_eq!(g.get(2).unwrap().timeline_tracks, before);
    assert!(g.activate_timeline(Some(a)));
    assert_eq!(position(&g), 4.);
    assert!(g.activate_timeline(Some(b)));
    assert_eq!(position(&g), 2.);
    assert!(g.activate_timeline(None));
    assert_eq!(position(&g), 0.);
    g.validate().unwrap();
}

#[test]
fn merge_timeline_keying_inverts_weight_and_restores_base_on_disconnect() {
    let (mut g, a, b, merge) = layered();
    set_layer(&mut g, merge, 1, 0.5, false, false);
    *translation(&mut g) = 7.;
    assert!(g.key_node(2, Some("translation_x"), false));
    assert_eq!(position(&g), 7.);
    let n = g.get(2).unwrap();
    assert_eq!(n.editor_tracks(g.timeline)[0].sample(11)[0], 6.);
    assert_eq!(n.timeline_tracks[&a][0].keys.len(), 2);
    assert!(!g.connect(2, merge, 2));
    assert!(!g.connect(a, merge, 2));
    assert!(!g.connect(merge, 2, 0));
    assert!(!g.connect(a, 2, 0));
    g.disconnect(merge, 1);
    assert_eq!(position(&g), 4.);
    g.disconnect(merge, 0);
    assert_eq!(position(&g), 0.);
    assert!(g.connect(b, merge, 1));
    assert_eq!(position(&g), 3.);
    assert!(g.connect(a, merge, 0));
    assert_eq!(position(&g), 7.);
    assert!(g.key_node(2, Some("translation_x"), true));
    assert_eq!(position(&g), 5.);
    g.validate().unwrap();
}

#[test]
fn merge_timeline_file_drivers_and_deletion() {
    use uv3d::{drivers::Driver, parameters::ParameterRef};
    let (mut g, a, b, merge) = layered();
    g.set_driver(
        &ParameterRef::new(2, "translation_y"),
        Some(Driver::new("x * 2").with_variable("x", ParameterRef::new(2, "translation_x"))),
    )
    .unwrap();
    assert_eq!(g.evaluate().parts[0].model.w_axis.y, 12.);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merge.uv");
    let app = Studio {
        graph: g,
        ..Default::default()
    };
    app.write_project_copy(&path).unwrap();
    let mut g = Studio::read_project(&path).unwrap().graph;
    assert_eq!(g, app.graph);
    g.seek(21);
    assert_eq!(position(&g), 12.);
    assert_eq!(g.evaluate().parts[0].model.w_axis.y, 24.);
    assert!(g.same_animation_state(&app.graph));
    g.remove(&[b]);
    assert_eq!(g.timeline.active_id(), Some(merge));
    assert_eq!(g.timeline.editing_id(), Some(a));
    assert_eq!(position(&g), 8.);
    g.validate().unwrap();
    g.remove(&[merge]);
    assert_eq!(g.timeline.active_id(), Some(a));
    assert_eq!(position(&g), 8.);
    g.validate().unwrap();
}

#[test]
fn merge_timeline_remaps_clipboard_and_rejects_invalid_wires() {
    let (mut g, a, b, merge) = layered();
    let mut paste = Graph::empty();
    let fragment = g.fragment(&[1, 2, 3, a, b, merge]).unwrap();
    paste.paste(fragment).unwrap();
    paste.seek(11);
    assert_eq!(position(&paste), 6.);
    let mut invalid = g.clone();
    invalid.get_mut(merge).unwrap().inputs[0] = Some(2);
    assert!(invalid.validate().is_err());
    set_layer(&mut invalid, merge, 0, 10., false, false);
    invalid.get_mut(merge).unwrap().inputs[0] = Some(a);
    assert!(invalid.validate().is_err());
    g.remove(&[a, b]);
    g.validate().unwrap();
    assert_eq!(g.timeline.source, Source::Project);
    assert!(g.get(2).unwrap().mix.is_none());
}

#[test]
fn merge_timeline_auto_key_captures_new_channel_at_half_weight() {
    let (graph, _, b, merge) = layered();
    let mut app = Studio {
        graph,
        ..Default::default()
    };
    set_layer(&mut app.graph, merge, 1, 0.5, false, false);
    app.graph.timeline.auto_key = true;
    let before = app.before_keys();
    let Kind::Transform(t) = &mut app.graph.get_mut(2).unwrap().kind else {
        unreachable!()
    };
    t.translation[1] = 3.;
    app.finish_keys(&Context::default(), before, false);
    assert_eq!(app.graph.evaluate().parts[0].model.w_axis.y, 3.);
    set_layer(&mut app.graph, merge, 1, 0.5, true, false);
    assert_eq!(app.graph.evaluate().parts[0].model.w_axis.y, 0.);
    app.graph.activate_timeline(Some(b));
    assert_eq!(app.graph.evaluate().parts[0].model.w_axis.y, 6.);
    app.graph.activate_timeline(None);
    assert_eq!(app.graph.evaluate().parts[0].model.w_axis.y, 0.);
}

#[test]
fn merge_timeline_duplicate_preserves_sources_and_retargets_copied_layers() {
    let (mut g, a, b, merge) = layered();
    let ids = g.duplicate(&[a, b, merge]);
    assert_eq!(g.timeline.active_id(), Some(ids[2]));
    assert_eq!(
        g.get(ids[2]).unwrap().inputs,
        [Some(ids[0]), Some(ids[1]), None]
    );
    assert_eq!(position(&g), 6.);
    set_layer(&mut g, ids[2], 1, 1., true, false);
    assert_eq!(position(&g), 4.);
    assert!(g.activate_timeline(Some(merge)));
    assert_eq!(position(&g), 6.);
    g.validate().unwrap();
}

fn animate_weight(g: &mut Graph, merge: NodeId, source: NodeId, value: f32) {
    let node = g.get_mut(merge).unwrap();
    let index = node.inputs.iter().position(|&i| i == Some(source)).unwrap();
    let Kind::MergeTimeline(layers) = &mut node.kind else {
        unreachable!()
    };
    layers[index].weight = value;
    assert!(g.key_node(merge, Some(&format!("weight_{source}")), false));
}

#[test]
fn merge_timeline_crossfade_samples_before_motion_and_survives_source_switching() {
    let (mut g, a, b, merge) = layered();
    let original = g.get(2).unwrap().timeline_tracks.clone();
    g.timeline.interpolation = Interpolation::Linear;
    for (frame, x, y) in [(21, 1., 0.), (41, 0., 1.)] {
        g.seek(frame);
        animate_weight(&mut g, merge, a, x);
        g.select_editor_timeline(a);
        animate_weight(&mut g, merge, b, y);
    }
    let before = g.clone();
    let node = g.get(2).unwrap();
    let descriptor = node
        .parameter_fields()
        .into_iter()
        .find(|f| f.spec.key == "translation_x")
        .unwrap()
        .spec;
    let weights = g.mix_weights_at(Some(26)).unwrap();
    assert_eq!(
        node.track_value_with_weights(&descriptor, Some(26), Some(&weights)),
        Some(uv3d::parameters::Value::Float(7.))
    );
    for (frame, x) in [(21, 8.), (26, 7.), (31, 6.), (36, 5.), (41, 4.)] {
        g.seek(frame);
        assert_eq!(position(&g), x);
        assert_eq!(g.get(merge).unwrap().editor_tracks(g.timeline).len(), 2);
        assert!(g.same_animation_state(&before));
    }
    assert_eq!(g.get(2).unwrap().timeline_tracks, original);
    g.seek(31);
    g.activate_timeline(Some(a));
    assert_eq!(position(&g), 8.);
    g.activate_timeline(Some(b));
    assert_eq!(position(&g), 4.);
    g.activate_timeline(None);
    g.validate().unwrap();
    assert_eq!(position(&g), 0.);
    g.activate_timeline(Some(merge));
    assert_eq!(position(&g), 6.);
    assert_eq!(g.get(merge).unwrap().tracks.len(), 2);
    assert!(g.get(merge).unwrap().timeline_tracks.is_empty());
    assert_eq!(g.get(2).unwrap().timeline_tracks, original);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blend.uv");
    let app = Studio {
        graph: g,
        ..Default::default()
    };
    app.write_project_copy(&path).unwrap();
    let mut loaded = Studio::read_project(&path).unwrap();
    assert_eq!(loaded.graph, app.graph);
    loaded.graph.seek(36);
    assert_eq!(position(&loaded.graph), 5.);
}

#[test]
fn merge_timeline_weight_handles_mute_solo_and_key_removal() {
    let (mut g, a, b, merge) = layered();
    for (frame, w) in [(21, 0.), (41, 1.)] {
        g.seek(frame);
        animate_weight(&mut g, merge, a, w);
    }
    let t = &mut g.get_mut(merge).unwrap().tracks[0];
    t.move_handle(0, 0, 1, [26., 1.], true);
    t.move_handle(1, 0, 0, [36., 1.], true);
    g.seek(31);
    assert!((position(&g) - 11.).abs() < 1e-4);
    set_layer(&mut g, merge, 0, 0., true, false);
    assert_eq!(position(&g), 4.);
    set_layer(&mut g, merge, 0, 0., false, true);
    assert!((position(&g) - 7.).abs() < 1e-4);
    assert_eq!(g.timeline.editing_id(), Some(b));
    g.seek(41);
    assert!(g.key_node(merge, Some(&format!("weight_{a}")), true));
    assert_eq!(position(&g), 0.);
    g.validate().unwrap();
}

#[test]
fn merge_timeline_weight_edits_remap_on_copy_and_prune_on_unwire() {
    let (mut g, a, b, merge) = layered();
    g.seek(21);
    animate_weight(&mut g, merge, a, 0.5);
    animate_weight(&mut g, merge, b, -0.5);
    assert_eq!(position(&g), 2.);
    let fragment = g.fragment(&[1, 2, 3, a, b, merge]).unwrap();
    let mut other = Graph::default();
    let pasted = other.paste(fragment).unwrap();
    let copy = *pasted.last().unwrap();
    other.seek(21);
    assert_eq!(other.get(copy).unwrap().tracks[0].target(), Some(pasted[3]));
    assert_eq!(other.get(copy).unwrap().tracks.len(), 2);
    other.validate().unwrap();
    let copies = g.duplicate(&[a, b, merge]);
    let c = copies[2];
    assert_eq!(position(&g), 2.);
    assert_eq!(g.get(c).unwrap().tracks[0].target(), Some(copies[0]));
    assert!(g.connect(a, c, 0));
    assert_eq!(g.get(c).unwrap().tracks[0].target(), Some(a));
    g.disconnect(c, 0);
    assert_eq!(g.get(c).unwrap().tracks.len(), 1);
    assert_eq!(position(&g), -2.);
    g.remove(&[copies[1]]);
    assert!(g.get(c).unwrap().tracks.is_empty());
    assert_eq!(g.get(merge).unwrap().tracks.len(), 2);
    g.validate().unwrap();
}

#[test]
fn merge_timeline_weight_auto_key_does_not_record_mixed_motion() {
    let (graph, a, _, merge) = layered();
    let mut app = Studio {
        graph,
        ..Default::default()
    };
    app.graph.timeline.auto_key = true;
    let original = app.graph.get(2).unwrap().timeline_tracks.clone();
    for (frame, weight) in [(21, 1.), (41, 0.), (21, 0.5)] {
        app.jump(frame);
        let before = app.before_keys();
        let Kind::MergeTimeline(layers) = &mut app.graph.get_mut(merge).unwrap().kind else {
            unreachable!()
        };
        layers[0].weight = weight;
        app.finish_keys(&Context::default(), before, false);
    }
    let t = &app.graph.get(merge).unwrap().tracks[0];
    assert_eq!(t.target(), Some(a));
    assert_eq!(t.keys.len(), 2);
    app.jump(31);
    assert_eq!(position(&app.graph), 6.);
    assert_eq!(app.graph.get(2).unwrap().timeline_tracks, original);
    app.graph.validate().unwrap();
}

#[test]
fn constraint_ik_auto_key_records_one_switch_on_the_editing_timeline() {
    use crate::graph::SnapMode;
    let mut app = Studio::read_project(std::path::Path::new("examples/IK.uv")).unwrap();
    let ik = app.graph.nodes.iter().find(|n| n.ik()).unwrap().id;
    let first = app.graph.add(Kind::Timeline, None);
    let second = app.graph.add(Kind::Timeline, None);
    app.graph.activate_timeline(Some(first));
    app.graph.timeline.auto_key = true;
    app.graph.seek(17);
    let originals = app.graph.get(2).unwrap().tracks.clone();
    let snapshot = app.before_keys();
    assert_eq!(
        app.graph.snap_ik(ik, SnapMode::Fk, false).unwrap(),
        Some(second)
    );
    app.finish_keys(&Context::default(), snapshot, false);
    let g = &mut app.graph;
    assert_eq!(g.get(2).unwrap().tracks, originals);
    assert!(g.get(ik).unwrap().tracks.is_empty());
    assert_eq!(g.timeline.editing_id(), Some(second));
    let track = &g.get(ik).unwrap().editor_tracks(g.timeline)[0];
    assert_eq!(track.path, "influence");
    assert_eq!(track.keys.len(), 2);
    assert_eq!(track.sample(16)[0], 1.);
    assert_eq!(track.sample(17)[0], 0.);
    assert_eq!(track.keys[0].interpolation, Interpolation::Constant);
    g.seek(17);
    let Kind::Constraint(c) = g.get(ik).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(c.influence, 1.);
    g.activate_timeline(Some(second));
    let Kind::Constraint(c) = g.get(ik).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(c.influence, 0.);
    g.validate().unwrap();
}

#[test]
fn constraint_ik_keyed_switch_respects_retiming_and_rejects_an_unreachable_layer_mix() {
    use crate::graph::SnapMode;
    let mut g = Studio::read_project(std::path::Path::new("examples/IK.uv"))
        .unwrap()
        .graph;
    let ik = g.nodes.iter().find(|n| n.ik()).unwrap().id;
    let source = g.add(Kind::Timeline, None);
    let merged = g.add_from_selection(Kind::MergeTimeline(vec![]), &[source]);
    retime(&mut g, merged, 0, 2, 2.);
    g.seek(11);
    set_layer(&mut g, merged, 0, 0.5, false, false);
    let old = g.clone();
    assert!(g.snap_ik(ik, SnapMode::Fk, true).is_err());
    assert_eq!(g, old);
    set_layer(&mut g, merged, 0, 1., false, false);
    g.snap_ik(ik, SnapMode::Fk, true).unwrap();
    let track = &g.get(ik).unwrap().timeline_tracks[&source][0];
    assert_eq!(track.keys.last().unwrap().frame, 5);
    assert_eq!(track.sample(5)[0], 0.);
    g.validate().unwrap();
}
