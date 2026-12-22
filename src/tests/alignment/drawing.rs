use super::*;
use crate::modeling::Drawing;

fn setup() -> (Harness, NodeId, [Pos2; 2]) {
    let mut h = Harness::new(vec2(1540., 1060.));
    h.studio.graph = Graph::empty();
    let ids = meshes(
        &mut h.studio.graph,
        Transform {
            translation: [3., 1., -2.],
            ..Default::default()
        },
    );
    h.studio.selected = ids.to_vec();
    h.frame(vec![]);
    let p = h.add("Splines To Point Pairs");
    h.frame(vec![]);
    let node = h.studio.graph.get(p).unwrap();
    assert!(h.studio.graph.surface_splines(node));
    assert_eq!(node.inputs, ids.map(Some));
    let rect = h.rect("orbit");
    let offset = vec2(rect.width() / 4., 0.);
    (h, p, [rect.center() - offset, rect.center() + offset])
}

fn settings(g: &Graph, p: NodeId) -> &SplinePairs {
    let Kind::SplinesToPointPairs(s) = &g.get(p).unwrap().kind else {
        panic!()
    };
    s
}
fn drawing(g: &Graph, p: NodeId) -> Arc<Drawing> {
    let n = g.get(p).unwrap();
    g.models
        .surface_drawing(p, &g.pair_scenes(n), settings(g, p))
}

#[test]
fn matching_drawings_follow_mesh_edits_and_drive_alignment_after_reload() {
    let (mut h, p, centers) = setup();
    for center in centers {
        for offset in [vec2(-47., 20.), vec2(0., -33.), vec2(44., 12.)] {
            h.click(center + offset);
        }
        h.key(Key::Enter, Modifiers::NONE);
    }
    let g = &h.studio.graph;
    let s = settings(g, p);
    assert_eq!(s.drawn.len(), 1);
    for line in &s.drawn[0] {
        assert_eq!(line.points.len(), 3);
        assert!(line.points.iter().all(|a| a.triangle.is_some()));
    }
    let result = drawing(g, p);
    assert!(Arc::ptr_eq(&result, &drawing(g, p)));
    assert_eq!(result.pairs.as_ref().unwrap().points[0].len(), 16);
    assert!(result.pairs.as_ref().unwrap().valid());
    assert!(result.paths[0][0].len() > 3);
    h.key(Key::D, Modifiers::NONE);
    h.label("Floating   ·   16 samples");
    h.click(centers[0]);
    assert_eq!(settings(&h.studio.graph, p).drawn.len(), 1);
    h.key(Key::D, Modifiers::NONE);
    let g = &mut h.studio.graph;
    g.validate().unwrap();
    let mut restored: Graph = serde_json::from_slice(&serde_json::to_vec(g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(settings(g, p), settings(&restored, p));
    let fixed = restored.get(p).unwrap().inputs[1].unwrap();
    let rigid = restored.add(Kind::RigidAlignment(Default::default()), Some(p));
    let soft = restored.add(Kind::SoftAlignment(Default::default()), Some(rigid));
    for id in [rigid, soft] {
        for (a, b) in points(&restored, id).iter().zip(points(&restored, fixed)) {
            assert!(a.abs_diff_eq(b, 0.001), "{a:?} {b:?}");
        }
        assert!(restored.models.error(id, 0).is_none());
    }
    let old = drawing(&restored, p);
    let Kind::Transform(t) = &mut restored.get_mut(fixed).unwrap().kind else {
        panic!()
    };
    t.translation[2] += 4.;
    let updated = drawing(&restored, p);
    assert!(!Arc::ptr_eq(&updated, &old));
    assert!((updated.paths[0][1][0] - old.paths[0][1][0]).abs_diff_eq(Vec3::Z * 4., 1e-5));
    restored.validate().unwrap();
}

#[test]
fn sketch_move_delete_cancel_and_undo_across_panes() {
    let (mut h, p, [left, right]) = setup();
    let start = left - vec2(58., 0.);
    h.drag(PointerButton::Primary, start, left + vec2(48., 0.));
    let original = settings(&h.studio.graph, p).drawn[0][0].clone();
    assert!(original.points.len() > 4);
    assert!(drawing(&h.studio.graph, p).pairs.is_err());
    h.drag(PointerButton::Primary, start, start + vec2(0., -25.));
    assert_ne!(settings(&h.studio.graph, p).drawn[0][0], original);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(settings(&h.studio.graph, p).drawn[0][0], original);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(start);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(
        settings(&h.studio.graph, p).drawn[0][0].points.len(),
        original.points.len() - 1
    );
    h.click(right);
    h.click(right + vec2(35., 20.));
    assert!(drawing(&h.studio.graph, p).pairs.is_ok());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(settings(&h.studio.graph, p).drawn[0][1].points.is_empty());
    h.drag(
        PointerButton::Primary,
        right - vec2(42., 0.),
        right + vec2(45., 0.),
    );
    assert!(drawing(&h.studio.graph, p).pairs.is_ok());
    h.click(h.label("Delete pair"));
    assert!(settings(&h.studio.graph, p).drawn.is_empty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(settings(&h.studio.graph, p).drawn.len(), 1);
    h.studio.graph.validate().unwrap();
}

#[test]
fn closed_splines_and_multiple_pairs_remain_separate() {
    let (mut h, p, centers) = setup();
    for c in centers {
        for d in [
            vec2(-34., -22.),
            vec2(35., -22.),
            vec2(0., 15.),
            vec2(-34., -22.),
        ] {
            h.click(c + d);
        }
        h.click(c + vec2(-28., 47.));
        h.click(c + vec2(32., 47.));
        h.drag(PointerButton::Secondary, c, c);
    }
    let g = &h.studio.graph;
    let s = settings(g, p);
    assert_eq!(s.drawn.len(), 2);
    assert!(s.drawn[0].iter().all(|l| l.closed && l.points.len() == 3));
    assert!(s.drawn[1].iter().all(|l| !l.closed && l.points.len() == 2));
    let d = drawing(g, p);
    assert_eq!(d.pairs.as_ref().unwrap().points[0].len(), 32);
    assert_eq!(d.paths[0][0].first(), d.paths[0][0].last());
    g.validate().unwrap();
}

#[test]
fn drag_span_inserts_and_shift_click_extends_only_the_selected_end() {
    let (mut h, p, [left, _]) = setup();
    h.click(left - vec2(50., 0.));
    h.click(left + vec2(50., 0.));
    h.key(Key::Enter, Modifiers::NONE);
    h.drag(PointerButton::Primary, left, left + vec2(0., -23.));
    let line = &settings(&h.studio.graph, p).drawn[0][0];
    assert_eq!(line.points.len(), 3);
    let original = line.clone();
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(left + vec2(50., 0.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.click(left + vec2(50., 35.));
    assert_eq!(settings(&h.studio.graph, p).drawn[0][0].points.len(), 4);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(settings(&h.studio.graph, p).drawn[0][0], original);
    h.studio.graph.validate().unwrap();
}

#[test]
fn a_span_between_distinct_faces_stays_on_the_cube_surface() {
    let mut g = Graph::empty();
    let ids = meshes(&mut g, Transform::default());
    let p = g.add_from_selection(Kind::SplinesToPointPairs(Default::default()), &ids);
    let scenes = g.pair_scenes(g.get(p).unwrap());
    let surfaces = g.models.draw_surfaces(p, &scenes);
    let surface = surfaces[0].as_ref().unwrap();
    let a = surface.hit(Vec3::new(0.1, -3., 0.), Vec3::Y).unwrap();
    let b = surface.hit(Vec3::new(3., -0.1, 0.), -Vec3::X).unwrap();
    let line = crate::modeling::SurfaceSpline {
        points: vec![a, b],
        closed: false,
    };
    let Kind::SplinesToPointPairs(s) = &mut g.get_mut(p).unwrap().kind else {
        panic!()
    };
    s.drawn.push([line.clone(), line]);
    let result = drawing(&g, p);
    for &pos in &result.paths[0][0] {
        assert!((pos.abs().max_element() - 1.).abs() < 1e-5);
    }
    for &anchor in &result.pairs.as_ref().unwrap().points[0] {
        let q = surface.position(anchor).unwrap();
        assert!((q.abs().max_element() - 1.).abs() < 1e-5);
    }
    let Kind::SplinesToPointPairs(s) = &mut g.get_mut(p).unwrap().kind else {
        panic!()
    };
    s.drawn[0][0].points[0].triangle = Some(u32::MAX);
    assert!(
        drawing(&g, p)
            .pairs
            .as_ref()
            .unwrap_err()
            .contains("topology")
    );
}
