use super::*;

fn position(g: &Graph) -> f32 {
    g.evaluate().parts[0].model.w_axis.x
}
fn translation(g: &mut Graph) -> &mut f32 {
    let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
        panic!()
    };
    &mut t.translation[0]
}
fn animated() -> Graph {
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
    let mut g = animated();
    let first = Mark {
        node: 2,
        path: None,
        frame: 1,
    };
    assert!(g.edit_mark(&first, Some(12), true));
    assert_eq!(g.adjacent_key(true), Some(21));
    assert_eq!(g.adjacent_key(false), Some(1));
    assert!(g.edit_mark(&first, Some(21), false));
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
    let ids = g.duplicate(&[target, blend]);
    g.seek(6);
    assert_eq!(g.get(blend).unwrap().shape_weight(target), 0.5);
    assert_eq!(g.get(ids[1]).unwrap().shape_weight(ids[0]), 0.5);
    g.validate().unwrap();
    g.disconnect(blend, 1);
    assert!(g.get(blend).unwrap().tracks.is_empty());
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
