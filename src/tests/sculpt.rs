use super::*;
use crate::viewport::{MeshCache, Mode};
use glam::Vec3 as V3;
mod brushes;
mod painting;
mod refinement;

fn setup() -> (Harness, NodeId, NodeId) {
    let mut h = transforms::cube();
    let input = h.add("Subdivision");
    let Kind::Subdivision(sub) = &mut h.studio.graph.get_mut(input).unwrap().kind else {
        unreachable!()
    };
    sub.levels = 3;
    h.frame(vec![]);
    let sculpt = h.add("Sculpt");
    assert_eq!(h.studio.objects.mode(sculpt), Mode::Sculpt);
    assert_eq!(
        h.studio.graph.get(sculpt).unwrap().inputs,
        [Some(input), None, None]
    );
    (h, input, sculpt)
}

fn positions(g: &Graph, id: NodeId) -> Vec<V3> {
    MeshCache::default()
        .update(&g.evaluate_node(id), None)
        .vertices
        .iter()
        .map(|v| V3::from(v.position))
        .collect()
}

#[test]
fn inherited_sculpt_strokes_follow_the_transform_and_write_to_the_sculpt_node() {
    let (mut h, _, sculpt) = setup();
    let layer = h.add("Transform");
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(layer).unwrap().kind else {
        panic!()
    };
    t.translation[0] = 2.;
    h.frame(vec![]);
    let start = h.rect("orbit").center() + vec2(273., 0.);
    h.drag(PointerButton::Primary, start, start + vec2(15., 3.));
    assert_eq!(h.studio.selected, [layer]);
    assert!(matches!(&h.studio.graph.get(sculpt).unwrap().kind, Kind::Sculpt(s) if s.count() > 0));
    let expected = positions(&h.studio.graph, layer);
    let result = h.studio.objects.sculpt_preview();
    assert!(
        result
            .vertices
            .iter()
            .zip(expected)
            .all(|(v, p)| V3::from(v.position).abs_diff_eq(p, 1e-5))
    );
}

#[test]
fn sparse_preview_matches_full_evaluation_after_every_tool_and_cancel() {
    let (mut h, input, id) = setup();
    assert!(h.studio.graph.connect(input, id, 1));
    let start = h.rect("orbit").center() - vec2(20., 4.);
    let end = start + vec2(35., 12.);
    let check = |h: &Harness| {
        let visible = h.studio.objects.sculpt_preview();
        let expected = MeshCache::default().update(&h.studio.graph.evaluate_node(id), None);
        assert_eq!(visible.indices, expected.indices);
        assert_eq!(visible.vertices.len(), expected.vertices.len());
        for (v, w) in visible.vertices.iter().zip(&expected.vertices) {
            assert_eq!(v.position, w.position);
            assert_eq!(v.normal, w.normal);
        }
    };
    for kind in viewport::Brush::SCULPT_TOOLS {
        let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
        brush.kind = kind;
        brush.strength = 0.3;
        brush.symmetry[0] = true;
        h.drag(PointerButton::Primary, start, end);
        check(&h);
        h.pointer_button(PointerButton::Primary, end, true);
        h.frame(vec![Event::PointerMoved(start)]);
        h.key(Key::Escape, Modifiers::NONE);
        h.pointer_button(PointerButton::Primary, start, false);
        check(&h);
    }
    h.key(Key::Z, Modifiers::COMMAND);
    check(&h);
    h.key(Key::Y, Modifiers::COMMAND);
    check(&h);
}

#[test]
fn a_changed_input_pose_cancels_the_frozen_stroke_even_with_the_same_topology() {
    let (mut h, input, id) = setup();
    let pose = h
        .studio
        .graph
        .add_transform(input, Transform::default(), None);
    assert_eq!(h.studio.graph.get(id).unwrap().inputs[0], Some(pose));
    h.frame(vec![]);
    let center = h.rect("orbit").center();
    h.pointer_button(PointerButton::Primary, center, true);
    assert!(h.studio.objects.busy());
    // A background alignment can change the pose while preserving all IDs.
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(pose).unwrap().kind else {
        unreachable!()
    };
    t.translation[0] = 0.1;
    h.pointer_button(PointerButton::Primary, center, false);
    h.frame(vec![]);
    assert!(!h.studio.objects.busy());
    let edits = |h: &Harness| match &h.studio.graph.get(id).unwrap().kind {
        Kind::Sculpt(s) => s.count(),
        _ => unreachable!(),
    };
    assert_eq!(edits(&h), 0);
    h.click(center);
    assert!(edits(&h) > 0);
}

#[test]
fn grab_tracks_the_initial_patch_even_off_the_mesh_and_cancels_cleanly() {
    let (mut h, input, sculpt) = setup();
    let before = positions(&h.studio.graph, input);
    let start = h.rect("orbit").center();
    let end = start + vec2(210., 0.);
    h.click(h.label("Grab"));
    assert_eq!(h.studio.objects.brushes[&sculpt].kind.name(), "Grab");

    h.drag(PointerButton::Primary, end, start);
    assert_eq!(positions(&h.studio.graph, sculpt), before);
    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(end)]);
    h.pointer_button(PointerButton::Primary, start, false);
    assert_eq!(positions(&h.studio.graph, sculpt), before);
    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(end)]);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, end, false);
    assert_eq!(positions(&h.studio.graph, sculpt), before);

    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(start - vec2(60., 55.))]);
    h.pointer_button(PointerButton::Primary, end, false);
    let first = positions(&h.studio.graph, sculpt);
    let movement: Vec<_> = first.iter().zip(&before).map(|(a, b)| *a - *b).collect();
    assert!(movement.iter().any(|v| v.x > 1.));
    assert!(movement.iter().all(|v| v.z.abs() < 1e-5 && v.x >= 0.));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(positions(&h.studio.graph, sculpt), before);
    h.drag(PointerButton::Primary, start, end);
    assert_eq!(positions(&h.studio.graph, sculpt), first);
}

#[test]
fn mirrored_grab_reflects_the_motion_and_keeps_the_center_seam() {
    let (mut h, input, sculpt) = setup();
    let before = positions(&h.studio.graph, input);
    h.click(h.label("Grab"));
    let brush = h.studio.objects.brushes.get_mut(&sculpt).unwrap();
    brush.radius = 85.;
    brush.symmetry[0] = true;
    let start = h.rect("orbit").center() + vec2(36., 0.);
    h.drag(PointerButton::Primary, start, start + vec2(35., 0.));
    let after = positions(&h.studio.graph, sculpt);
    let mut left = false;
    let mut right = false;
    let mut seam = false;
    for (a, b) in before.iter().zip(after) {
        left |= a.x < -0.1 && b.x < a.x - 0.05;
        right |= a.x > 0.1 && b.x > a.x + 0.05;
        if a.x.abs() < 1e-5 {
            assert!(b.x.abs() < 1e-5);
            seam |= (a.y - b.y).abs() > 0.001;
        }
    }
    assert!(left && right && seam);
}

#[test]
fn mirrored_crease_keeps_vertices_on_the_center_plane() {
    let (mut h, input, sculpt) = setup();
    let before = positions(&h.studio.graph, input);
    h.click(h.label("Crease"));
    let brush = h.studio.objects.brushes.get_mut(&sculpt).unwrap();
    brush.symmetry[0] = true;
    brush.radius = 85.;
    h.click(h.rect("orbit").center() + vec2(15., 0.));
    let after = positions(&h.studio.graph, sculpt);
    let mut touched = false;
    for (p, q) in before.iter().zip(after) {
        if p.x.abs() < 1e-5 {
            assert!(q.x.abs() < 1e-5, "center moved from {p:?} to {q:?}");
            touched |= p.distance(q) > 0.001;
        }
    }
    assert!(touched);
}

#[test]
fn inflate_uses_individual_normals_and_ctrl_deflates() {
    let (mut h, input, sculpt) = setup();
    let mesh = MeshCache::default().update(&h.studio.graph.evaluate_node(input), None);
    h.studio.objects.brushes.get_mut(&sculpt).unwrap().radius = 72.;
    let center = h.rect("orbit").center();
    h.click(center);
    let draw = positions(&h.studio.graph, sculpt);
    h.key(Key::Z, Modifiers::COMMAND);
    h.click(h.label("Inflate"));
    h.click(center);
    let inflated = positions(&h.studio.graph, sculpt);
    assert_ne!(draw, inflated);
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(center);
    let deflated = positions(&h.studio.graph, sculpt);
    let mut count = 0;
    for ((a, b), vertex) in inflated.iter().zip(deflated).zip(&mesh.vertices) {
        let p = V3::from(vertex.position);
        assert!((*a + b - 2. * p).length() < 1e-5);
        if a.distance(p) > 0.001 {
            assert!((*a - p).normalize().dot(vertex.normal.into()) > 0.999);
            count += 1;
        }
    }
    assert!(count > 5);
}

#[test]
fn flatten_brings_both_sides_toward_one_plane() {
    let (mut h, input, sculpt) = setup();
    let before = positions(&h.studio.graph, input);
    h.click(h.label("Flatten"));
    h.studio.objects.brushes.get_mut(&sculpt).unwrap().radius = 92.;
    let center = h.rect("orbit").center();
    h.click(center);
    let after = positions(&h.studio.graph, sculpt);
    let normal = after
        .iter()
        .zip(&before)
        .map(|(a, b)| *a - *b)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap()
        .normalize();
    let mut above = 0;
    let mut below = 0;
    for (p, q) in before.iter().zip(&after) {
        let change = *q - *p;
        assert!(change.cross(normal).length() < 1e-5);
        above += usize::from(change.dot(normal) > 0.001);
        below += usize::from(change.dot(normal) < -0.001);
    }
    assert!(above > 1 && below > 1);
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(center);
    let contrast = positions(&h.studio.graph, sculpt);
    for ((p, q), r) in before.iter().zip(after).zip(contrast) {
        assert!((q + r - *p * 2.).length() < 1e-5);
    }
}

#[test]
fn crease_from_viewport_picker_pinches_with_both_grooves_and_ridges() {
    let (mut h, input, sculpt) = setup();
    let before = positions(&h.studio.graph, input);
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.key(Key::Space, Modifiers::CTRL);
    h.click(h.label("Draw"));
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Crease"));
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(h.studio.objects.brushes[&sculpt].kind.name(), "Crease");
    let start = h.rect("orbit").center() - vec2(36., 0.);
    let end = start + vec2(72., 0.);
    h.drag(PointerButton::Primary, start, end);
    let groove = positions(&h.studio.graph, sculpt);
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.drag(PointerButton::Primary, start, end);
    let ridge = positions(&h.studio.graph, sculpt);
    let mut pinched = 0;
    for ((p, q), r) in before.iter().zip(&groove).zip(&ridge) {
        let cut = (*r - *q) * 0.5;
        let pinch = (*r + *q) * 0.5 - *p;
        if cut.length() > 0.001 && pinch.length() > 0.001 {
            assert!(cut.dot(*p) > 0.);
            assert!(pinch.dot(cut).abs() < 1e-5);
            pinched += 1;
        }
    }
    assert!(pinched > 5);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crease.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(h.studio.objects.brushes[&sculpt].kind.name(), "Crease");
    assert_eq!(positions(&h.studio.graph, sculpt), ridge);
}

#[test]
fn sculpt_stroke_preview_cancel_undo_and_save() {
    let (mut h, input, sculpt) = setup();
    let original = positions(&h.studio.graph, input);
    let start = h.rect("orbit").center();
    let end = start + vec2(29., 11.);
    h.frame(vec![Event::PointerMoved(start)]);
    h.pointer_button(PointerButton::Primary, start, true);
    assert!(h.studio.objects.busy());
    h.frame(vec![Event::PointerMoved(end)]);
    h.key(Key::Space, Modifiers::CTRL);
    assert!(h.studio.maximized.is_none());
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, end, false);
    assert!(!h.studio.objects.busy());
    assert_eq!(original, positions(&h.studio.graph, sculpt));
    h.drag(PointerButton::Primary, start, end);
    let shaped = positions(&h.studio.graph, sculpt);
    let changed = original.iter().zip(&shaped).filter(|(a, b)| a != b).count();
    assert!(changed > 1 && changed < original.len());
    assert_eq!(original, positions(&h.studio.graph, input));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(original, positions(&h.studio.graph, sculpt));
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(shaped, positions(&h.studio.graph, sculpt));
    h.key(Key::Space, Modifiers::CTRL);
    assert!(h.studio.maximized.is_some());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sculpt.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert!(h.studio.maximized.is_none());
    assert_eq!(h.studio.objects.mode(sculpt), Mode::Sculpt);
    assert_eq!(shaped, positions(&h.studio.graph, sculpt));
    h.click(h.label("Clear sculpt"));
    assert_eq!(original, positions(&h.studio.graph, sculpt));
}

#[test]
fn sculpt_reverse_and_smooth_use_the_same_surface() {
    let (mut h, input, sculpt) = setup();
    let original = positions(&h.studio.graph, input);
    let center = h.rect("orbit").center();
    h.click(center);
    let raised = positions(&h.studio.graph, sculpt);
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(center);
    let carved = positions(&h.studio.graph, sculpt);
    assert_ne!(raised, carved);
    for ((a, b), c) in raised.iter().zip(&carved).zip(&original) {
        assert!((*a + *b - *c * 2.).length() < 1e-5);
    }
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(center);
    let smoothed = positions(&h.studio.graph, sculpt);
    assert_ne!(smoothed, original);
    assert_ne!(smoothed, carved);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(sculpt), Mode::Object);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(sculpt), Mode::Sculpt);
}

#[test]
fn sculpt_controls_adjust_the_brush_without_moving_the_view_or_painting() {
    let (mut h, input, sculpt) = setup();
    let original = positions(&h.studio.graph, input);
    let center = h.rect("orbit").center();
    let radius = h.studio.objects.brushes[&sculpt].radius;
    h.frame(vec![Event::PointerMoved(center)]);
    h.key(Key::F, Modifiers::NONE);
    h.click(center + vec2(12., 0.));
    assert_eq!(h.studio.objects.brushes[&sculpt].radius, radius + 12.);
    h.key(Key::F, Modifiers::SHIFT);
    h.frame(vec![Event::PointerMoved(center - vec2(63., 0.))]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.objects.brushes[&sculpt].strength, 0.5);
    assert!(h.studio.camera == Viewport::default());
    let row = h.label("Symmetry").y;
    let button = h
        .labels
        .iter()
        .find(|(t, p)| t == "X" && (p.y - row).abs() < 3.)
        .unwrap()
        .1;
    h.click(button);
    assert_eq!(
        h.studio.objects.brushes[&sculpt].symmetry,
        [true, false, false]
    );
    assert_eq!(positions(&h.studio.graph, sculpt), original);
    h.click(center + vec2(48., 0.));
    let shaped = positions(&h.studio.graph, sculpt);
    let changed: Vec<_> = original
        .iter()
        .zip(&shaped)
        .filter(|(a, b)| a != b)
        .collect();
    assert!(changed.iter().any(|(p, _)| p.x > 0.3));
    assert!(changed.iter().any(|(p, _)| p.x < -0.3));
}

#[test]
fn sculpt_offsets_follow_the_input_and_require_matching_topology() {
    let mut g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::Tube(Tube::TORUS)), None);
    let id = g.add(Kind::Sculpt(Default::default()), Some(source));
    let key = g.evaluate_node(source).parts[0].key.clone();
    let Kind::Sculpt(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.set_offsets(&key, &[(5, V3::Z)].into());
    let original = positions(&g, source);
    let mut tube = Tube::TORUS;
    tube.radius *= 1.5;
    g.get_mut(source).unwrap().kind = Kind::Source(Primitive::Tube(tube));
    let upstream = positions(&g, source);
    assert_ne!(original[5], upstream[5]);
    let result = positions(&g, id);
    assert_eq!(result[5], upstream[5] + V3::Z);
    let copies = g.duplicate(&[source, id]);
    assert_eq!(result, positions(&g, copies[1]));
    tube.sides -= 1;
    g.get_mut(source).unwrap().kind = Kind::Source(Primitive::Tube(tube));
    assert_eq!(positions(&g, source), positions(&g, id));
    let Kind::Sculpt(s) = &g.get(id).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(s.inactive_count(&g.evaluate_node(id).parts), 1);
    g.get_mut(source).unwrap().kind = Kind::Source(Primitive::Tube(Tube::TORUS));
    assert_eq!(positions(&g, id)[5], original[5] + V3::Z);
    g.validate().unwrap();
    let Kind::Sculpt(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.set_offsets(&key, &[(u32::MAX, V3::X)].into());
    assert!(g.validate().is_err());
}

#[test]
fn sculpt_keeps_repeated_join_inputs_separate_and_stacks_with_other_nodes() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    g.add(Kind::Transform(Transform::default()), Some(cube));
    g.get_mut(cube).unwrap().visible = true;
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(g.evaluate_node(join).parts.len(), 2);
    let sculpt = g.add(Kind::Sculpt(Default::default()), Some(join));
    let before = positions(&g, join);
    let key = g.evaluate_node(join).parts[1].key.clone();
    let Kind::Sculpt(s) = &mut g.get_mut(sculpt).unwrap().kind else {
        unreachable!()
    };
    s.set_offsets(&key, &[(0, V3::Y)].into());
    let after = positions(&g, sculpt);
    assert_eq!(&after[..8], &before[..8]);
    assert_eq!(after[8], before[8] + V3::Y);
    let uv = g.add(Kind::Uv(Default::default()), Some(sculpt));
    assert_eq!(positions(&g, uv), after);
    let more = g.add(Kind::Sculpt(Default::default()), Some(uv));
    let new_key = g.evaluate_node(uv).parts[1].key.clone();
    let Kind::Sculpt(s) = &mut g.get_mut(more).unwrap().kind else {
        unreachable!()
    };
    s.set_offsets(&new_key, &[(0, V3::X)].into());
    assert_eq!(positions(&g, more)[8], after[8] + V3::X);
    g.validate().unwrap();
}
