use super::*;
use crate::{
    graph::Sculpt,
    viewport::{Brush, BrushKind},
};

fn sculpt(h: &mut Harness, id: NodeId) -> &mut Sculpt {
    let Kind::Sculpt(s) = &mut h.studio.graph.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}
fn tool(h: &mut Harness, id: NodeId, kind: BrushKind) {
    let b = h.studio.objects.brushes.get_mut(&id).unwrap();
    b.kind = kind;
    b.radius = 72.;
}

#[test]
fn masking_preserves_geometry_and_survives_undo_reopen_and_cancel() {
    let (mut h, input, id) = setup();
    let before = positions(&h.studio.graph, input);
    let at = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::M, Modifiers::NONE);
    assert_eq!(h.studio.objects.brushes[&id].kind, BrushKind::Mask);
    h.pointer_button(PointerButton::Primary, at, true);
    assert!(
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .any(|v| v.weight < -1.)
    );
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, at, false);
    assert!(
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .all(|v| v.weight == -1.)
    );
    h.click(at);
    let masked = h.studio.objects.sculpt_preview();
    assert!(masked.vertices.iter().any(|v| v.weight <= -1.8));
    assert_eq!(before, positions(&h.studio.graph, id));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mask.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![Event::PointerMoved(at)]);
    for (a, b) in h
        .studio
        .objects
        .sculpt_preview()
        .vertices
        .iter()
        .zip(&masked.vertices)
    {
        assert_eq!(a.weight, b.weight);
    }
    h.key(Key::M, Modifiers::ALT);
    assert!(
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .all(|v| v.weight == -1.)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![]);
    assert!(
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .any(|v| v.weight < -1.)
    );
    h.key(Key::M, Modifiers::ALT);
    h.key(Key::I, Modifiers::CTRL);
    assert!(
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .all(|v| v.weight == -2.)
    );
    for kind in [
        BrushKind::Grab,
        BrushKind::Clay,
        BrushKind::PaintHard,
        BrushKind::InflateCloth,
    ] {
        tool(&mut h, id, kind);
        h.drag(PointerButton::Primary, at, at + vec2(23., 5.));
        assert_eq!(before, positions(&h.studio.graph, id));
        assert!(
            h.studio
                .objects
                .sculpt_preview()
                .vertices
                .iter()
                .all(|v| v.preview == [0; 4])
        );
    }
    tool(&mut h, id, BrushKind::Mask);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(at);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    tool(&mut h, id, BrushKind::Grab);
    h.drag(PointerButton::Primary, at, at + vec2(23., 5.));
    assert_ne!(before, positions(&h.studio.graph, id));
}

#[test]
fn independent_layers_preview_lock_erase_and_merge_at_visible_strength() {
    let (mut h, input, id) = setup();
    let at = h.rect("orbit").center();
    h.click(at);
    let first = positions(&h.studio.graph, id);
    assert_ne!(first, positions(&h.studio.graph, input));
    h.click(h.label("New layer"));
    assert_eq!(sculpt(&mut h, id).active(), 1);
    sculpt(&mut h, id).edit(1, |l| {
        l.name = "Wrinkles".into();
        l.strength = 0.4;
    });
    tool(&mut h, id, BrushKind::Grab);
    h.drag(PointerButton::Primary, at, at + vec2(21., 6.));
    let both = positions(&h.studio.graph, id);
    assert_ne!(both, first);
    for (v, p) in h.studio.objects.sculpt_preview().vertices.iter().zip(&both) {
        assert_eq!(v.position, p.to_array());
    }
    sculpt(&mut h, id).edit(1, |l| l.visible = false);
    h.click(at);
    assert_eq!(first, positions(&h.studio.graph, id));
    sculpt(&mut h, id).edit(1, |l| {
        l.visible = true;
        l.locked = true;
    });
    tool(&mut h, id, BrushKind::Draw);
    h.click(at);
    assert_eq!(both, positions(&h.studio.graph, id));
    sculpt(&mut h, id).edit(1, |l| l.locked = false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layers.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(sculpt(&mut h, id).layers()[1].name, "Wrinkles");
    assert_eq!(both, positions(&h.studio.graph, id));
    h.frame(vec![]);
    tool(&mut h, id, BrushKind::Erase);
    h.click(at);
    assert_ne!(both, positions(&h.studio.graph, id));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(both, positions(&h.studio.graph, id));
    sculpt(&mut h, id).merge_down();
    assert_eq!(sculpt(&mut h, id).layers().len(), 1);
    assert_eq!(both, positions(&h.studio.graph, id));
}

#[test]
fn sculpt_color_face_sets_and_custom_presets_roundtrip() {
    let (mut h, input, id) = setup();
    let base = positions(&h.studio.graph, input);
    h.size.y = 2100.;
    h.frame(vec![]);
    h.frame(vec![]);
    let at = h.rect("orbit").center();
    tool(&mut h, id, BrushKind::PaintHard);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 150.;
    h.studio.objects.brushes.get_mut(&id).unwrap().tip.color = [12, 231, 124];
    h.click(at);
    let visible = h.studio.objects.sculpt_preview();
    assert!(
        visible.vertices.iter().any(|v| v.preview[3] != 0),
        "no colors at {at:?} {:?}",
        h.rect("orbit")
    );
    assert!(
        visible
            .vertices
            .iter()
            .any(|v| v.preview == [12, 231, 124, 255])
    );
    assert_eq!(positions(&h.studio.graph, id), base);
    h.click(h.label("Sculpt layers"));
    h.click(h.label("Save as new"));
    tool(&mut h, id, BrushKind::FaceSet);
    h.click(at);
    let scene = h.studio.graph.evaluate_node(id);
    assert!(
        !sculpt(&mut h, id)
            .surface(&scene.parts[0].key)
            .unwrap()
            .sets
            .empty()
    );
    h.click(h.label("Mask this set"));
    assert!(
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .any(|v| v.weight == -2.)
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("color.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.labels.iter().any(|(s, _)| s == "Project brushes"));
    // The text box below also contains the preset name.
    let press = h
        .labels
        .iter()
        .find(|(name, _)| name == "Paint Hard")
        .unwrap()
        .1;
    h.click(press);
    assert_eq!(h.studio.objects.brushes[&id].kind, BrushKind::PaintHard);
    let object = MeshCache::default().update(&h.studio.graph.evaluate_node(id), None);
    assert!(
        object
            .vertices
            .iter()
            .any(|v| v.preview == [12, 231, 124, 255])
    );
}

#[test]
fn extra_brush_strokes_are_finite_reversible_and_match_the_renderer() {
    let (mut h, input, id) = setup();
    assert!(h.studio.graph.connect(input, id, 1));
    let at = h.rect("orbit").center();
    let end = at + vec2(21., -12.);
    let mut names = std::collections::BTreeSet::new();
    for &(_, kinds) in Brush::EXTRA {
        for &kind in kinds {
            assert!(names.insert(kind.name()));
            tool(&mut h, id, kind);
            h.studio.objects.brushes.get_mut(&id).unwrap().strength = 0.35;
            let initial = h.studio.graph.get(id).unwrap().kind.clone();
            h.pointer_button(PointerButton::Primary, at, true);
            h.frame(vec![Event::PointerMoved(end)]);
            h.key(Key::Escape, Modifiers::NONE);
            h.pointer_button(PointerButton::Primary, end, false);
            assert!(h.studio.graph.get(id).unwrap().kind == initial, "{kind:?}");
            h.drag(PointerButton::Primary, at, end);
            h.studio.graph.validate().unwrap();
            let live = h.studio.objects.sculpt_preview();
            let evaluated = positions(&h.studio.graph, id);
            for (p, v) in evaluated.iter().zip(live.vertices) {
                assert!(p.is_finite());
                assert_eq!(p.to_array(), v.position, "{kind:?}");
            }
            if h.studio.graph.get(id).unwrap().kind != initial {
                h.key(Key::Z, Modifiers::COMMAND);
                h.frame(vec![]);
                assert!(h.studio.graph.get(id).unwrap().kind == initial, "{kind:?}");
            }
        }
    }
    assert_eq!(names.len(), 60);
}

#[test]
fn legacy_sculpt_and_invalid_metadata() {
    let old: Sculpt = serde_json::from_str(r#"{"layers":[]}"#).unwrap();
    assert_eq!(old, Sculpt::default());
    let (mut h, _, id) = setup();
    let mut data = serde_json::to_value(sculpt(&mut h, id)).unwrap();
    data["active"] = serde_json::json!(12);
    *sculpt(&mut h, id) = serde_json::from_value(data).unwrap();
    assert!(h.studio.graph.validate().is_err());
}

#[test]
fn keyboard_palette_search_selects_new_tools() {
    let (mut h, _, id) = setup();
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::B, Modifiers::NONE);
    assert!(Popup::is_any_open(&h.ctx));
    assert!(h.ctx.text_edit_focused());
    h.frame(vec![Event::Text("Mirror Clone".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.objects.brushes[&id].kind, BrushKind::MirrorClone);
    assert!(!Popup::is_any_open(&h.ctx));
}

#[test]
fn mirror_clone_transfers_an_asymmetric_edit_across_local_x() {
    let (mut h, input, id) = setup();
    let at = h.rect("orbit").center();
    let base = positions(&h.studio.graph, input);
    let mesh = MeshCache::default().update(&h.studio.graph.evaluate_node(input), None);
    let mirror = crate::modeling::mirror_indices(&mesh, 0);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 24.;
    h.click(at + vec2(34., 0.));
    let one = positions(&h.studio.graph, id);
    assert_ne!(base, one);
    tool(&mut h, id, BrushKind::MirrorClone);
    h.click(at - vec2(34., 0.));
    let both = positions(&h.studio.graph, id);
    let mut copied = false;
    for (i, p) in base.iter().enumerate() {
        if one[i].distance(*p) < 0.001 {
            continue;
        }
        let j = mirror[i] as usize;
        if j == i {
            continue;
        }
        let target = one[i] * V3::new(-1., 1., 1.);
        // The camera is oblique. Mirrored vertices receive different
        // falloff weights, but each must move toward its own reflected pair.
        let line = target - one[j];
        let delta = both[j] - one[j];
        if delta.length() > 0.001 {
            let t = delta.dot(line) / line.length_squared();
            assert!(t > 0. && t <= 1.00001);
            assert!((delta - t * line).length() < 1e-5);
            copied = true;
        }
    }
    assert!(copied);
}

#[test]
fn wrap_and_scene_projection_target_the_intended_mesh() {
    for kind in [
        BrushKind::SceneProject,
        BrushKind::MoveProject,
        BrushKind::RelaxProject,
    ] {
        let (mut h, input, id) = setup();
        let at = h.rect("orbit").center();
        let g = &mut h.studio.graph;
        let cube = g.add(Kind::Source(Primitive::CUBE), None);
        if kind != BrushKind::SceneProject {
            assert!(g.connect(cube, id, 1));
        }
        let original = positions(g, cube);
        let base = positions(g, input);
        h.frame(vec![]);
        let b = h.studio.objects.brushes.get_mut(&id).unwrap();
        b.kind = kind;
        b.radius = 6.;
        b.project_distance = 2.;
        h.drag(
            PointerButton::Primary,
            at,
            if kind == BrushKind::MoveProject {
                at + vec2(9., 0.)
            } else {
                at
            },
        );
        let result = positions(&h.studio.graph, id);
        assert!(
            base.iter()
                .zip(&result)
                .any(|(a, b)| a.distance(*b) > 0.01 && (b.y + 1.).abs() < 1e-5),
            "{kind:?}"
        );
        assert_eq!(original, positions(&h.studio.graph, cube));
    }
}

#[test]
fn drag_dot_and_line_replace_tentative_positions_on_motion() {
    use crate::viewport::StrokeMethod;
    for kind in [BrushKind::Mask, BrushKind::Draw, BrushKind::PaintHard] {
        let (mut h, _, id) = setup();
        let at = h.rect("orbit").center();
        let a = at - vec2(34., 0.);
        let b = at + vec2(34., 0.);
        let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
        brush.kind = kind;
        brush.radius = 30.;
        brush.tip.method = StrokeMethod::DragDot;
        h.drag(PointerButton::Primary, a, b);
        let moved = h.studio.graph.get(id).unwrap().kind.clone();
        let preview = h.studio.objects.sculpt_preview();
        h.key(Key::Z, Modifiers::COMMAND);
        h.frame(vec![]);
        h.click(b);
        assert!(h.studio.graph.get(id).unwrap().kind == moved);
        for (u, v) in preview
            .vertices
            .iter()
            .zip(h.studio.objects.sculpt_preview().vertices)
        {
            assert_eq!(u.position, v.position);
            assert_eq!(u.weight, v.weight);
            assert_eq!(u.preview, v.preview);
        }
        h.key(Key::Z, Modifiers::COMMAND);
        h.frame(vec![]);
        h.studio.objects.brushes.get_mut(&id).unwrap().tip.method = StrokeMethod::Line;
        h.drag(PointerButton::Primary, a, b);
        let direct = h.studio.graph.get(id).unwrap().kind.clone();
        h.key(Key::Z, Modifiers::COMMAND);
        h.frame(vec![]);
        h.pointer_button(PointerButton::Primary, a, true);
        h.frame(vec![Event::PointerMoved(at - vec2(0., 39.))]);
        h.pointer_button(PointerButton::Primary, b, false);
        assert!(h.studio.graph.get(id).unwrap().kind == direct);
    }
}
