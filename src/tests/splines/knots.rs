use super::*;
use crate::geometry::splines::ControlEdit;
use crate::graph::{BranchPosition, SplineBranch};

fn nurbs() -> (Harness, NodeId, Vec3) {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let s = Spline::new(SplineType::Nurbs);
    let center = samples(&s)[s.resolution as usize];
    let id = h.studio.graph.add(Kind::Spline(Arc::new(s)), None);
    h.studio.selected = vec![id];
    h.studio.camera = serde_json::from_value(serde_json::json!({
        "yaw":0.,"pitch":0.,"distance":10.,"target":center,"ortho":true,"grid":true,"wire":false
    }))
    .unwrap();
    h.frame(vec![]);
    (h, id, center)
}

#[test]
fn expose_in_the_viewport_and_move_a_corner_with_the_standard_point_mask() {
    let (mut h, id, at) = nurbs();
    let before = h.studio.graph.clone();
    h.click(h.label("Expose knots"));
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert!(h.studio.objects.selection.gizmo().is_none());
    let center = h.rect("orbit").center();
    h.click(center);
    assert!(h.studio.objects.selection.gizmo().is_some());
    assert_eq!(h.studio.objects.count(), 1);
    let refined = h.studio.graph.clone();
    let scene = refined.evaluate_node(id);
    assert_eq!(h.studio.objects.active_control(&scene, id).unwrap().1, 3);
    assert_eq!(scene.parts[0].spline.as_ref().unwrap().corners, [3]);
    h.label("Smooth corner");
    transforms::begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let g = &h.studio.graph;
    let result = g.evaluate_node(g.transform_output(id));
    let path = result.parts[0].spline_path().unwrap();
    assert_eq!(path.len(), 33);
    assert!(path[16].abs_diff_eq(at + 2. * Vec3::Z, 1e-5));
    assert!(
        (path[16] - path[15])
            .normalize()
            .dot((path[17] - path[16]).normalize())
            < 0.
    );
    assert_eq!(&*result.parts[0].deformations[0].vertices, &[3]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("exposed.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, refined);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn expose_tool_switches_exclusively_and_reselects_existing_corners() {
    let (mut h, id, _) = nurbs();
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(30., 436.));
    assert!(
        h.studio
            .objects
            .selection
            .hint()
            .unwrap()
            .contains("Expose")
    );
    h.frame(vec![Event::PointerMoved(center)]);
    h.key(Key::B, Modifiers::NONE);
    assert!(h.studio.objects.selection.gizmo().is_none());
    assert!(h.studio.objects.selection.hint().is_none());
    h.key(Key::K, Modifiers::NONE);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.objects.selection.hint().is_none());
    for _ in 0..2 {
        h.key(Key::K, Modifiers::NONE);
        h.click(center);
        assert_eq!(h.studio.graph.evaluate_node(id).counts().0, 7);
    }
    h.click(h.label("Smooth corner"));
    let scene = h.studio.graph.evaluate_node(id);
    assert!(scene.parts[0].spline.as_ref().unwrap().corners.is_empty());
}

#[test]
fn click_between_knots_to_insert_and_transform_a_corner() {
    let (mut h, id, _) = nurbs();
    let mut source = Spline::new(SplineType::Nurbs);
    let path = samples(&source);
    // Click one quarter of the way along a displayed edge in perspective.
    // A denser evaluation supplies the true rational point at that parameter.
    let target = path[8].lerp(path[9], 0.25);
    source.resolution = 64;
    let at = samples(&source)[33];
    h.studio.camera = serde_json::from_value(serde_json::json!({
        "yaw":0.65,"pitch":0.2,"distance":10.,"target":target,"ortho":false,"grid":true,"wire":false
    }))
    .unwrap();
    h.click(h.label("Expose knots"));
    h.click(h.rect("orbit").center());
    let scene = h.studio.graph.evaluate_node(id);
    let s = scene.parts[0].spline.as_ref().unwrap();
    assert_eq!(s.corners, [3]);
    assert_eq!(s.points.len(), 8);
    assert!((s.breaks[1] - 33. / 64.).abs() < 1e-5);
    assert_eq!(h.studio.objects.active_control(&scene, id).unwrap().1, 3);
    transforms::begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("1".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let g = &h.studio.graph;
    let result = g.evaluate_node(g.transform_output(id));
    assert!(result.parts[0].spline_path().unwrap()[16].abs_diff_eq(at + Vec3::Z, 1e-4));
    let loaded: Graph = serde_json::from_slice(&serde_json::to_vec(g).unwrap()).unwrap();
    loaded.validate().unwrap();
    assert_eq!(&loaded, g);
}

#[test]
fn nonuniform_insertions_preserve_weighted_spans_and_closed_seams() {
    for cyclic in [false, true] {
        for degree in 1..=Spline::MAX_DEGREE {
            let mut s = Spline::new(SplineType::Nurbs);
            s.cyclic = cyclic;
            s.degree = degree;
            s.points.extend_from_within(0..3);
            let original = samples(&s);
            let end = s.period();
            for t in [end - 0.25, 0.5, 1., 0.25, 0., end - 0.5] {
                let (i, _) = s.expose_knot(t).unwrap();
                assert!(s.valid(), "{degree} {cyclic} {t} {:?}", s.corners);
                assert_eq!(s.expose_knot(t).unwrap().0, i);
                assert!(
                    Vec3::from(s.points[i as usize].position)
                        .abs_diff_eq(original[(t * 16.) as usize], 1e-5)
                );
                let path = samples(&s);
                for (j, point) in original.iter().enumerate() {
                    let at = s.sample_span(j as f64 / 16.) * 16.;
                    if at.fract() == 0. {
                        assert!(
                            point.abs_diff_eq(path[at as usize], 1e-5),
                            "{degree} {cyclic} t={t} j={j}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn exposing_after_a_viewport_move_refines_the_translation_mask() {
    let (mut h, id, _) = nurbs();
    let g = &mut h.studio.graph;
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let mut mask = Attribute::default();
    mask.write(
        &scene,
        &mesh,
        id,
        [(scene.parts[0].key.clone(), [(2, 1.)].into())].into(),
    );
    let moved = g.add_transform(
        id,
        Transform {
            translation: [0., 0., 2.],
            ..Default::default()
        },
        Some(mask),
    );
    g.get_mut(moved).unwrap().viewport_transform = true;
    let before = g.evaluate_node(moved).parts[0].spline_path().unwrap();
    g.expose_knot(&scene.parts[0].key, 1.).unwrap();
    let after = g.evaluate_node(moved).parts[0].spline_path().unwrap();
    assert!(
        before
            .iter()
            .zip(after)
            .all(|(a, b)| a.abs_diff_eq(b, 1e-5))
    );
    g.validate().unwrap();
    let loaded: Graph = serde_json::from_slice(&serde_json::to_vec(g).unwrap()).unwrap();
    assert_eq!(&loaded, g);
}

#[test]
fn exposing_a_local_knot_through_a_join_keeps_the_branch_and_attributes() {
    let mut g = Graph::empty();
    let mut c = Curve::default();
    c.add(SplineType::Nurbs);
    c.add(SplineType::Polyline);
    let source = g.add(Kind::Curve(c), None);
    let before = g.evaluate_node(source);
    g.get_mut(source).unwrap().branches.push(SplineBranch {
        parent: (&before.parts[0].key).into(),
        child: (&before.parts[1].key).into(),
        position: BranchPosition::Point(2),
        end: false,
    });
    let join = g.add(Kind::JoinCurve, None);
    let field = curve_field(&mut g, join, CurveDomain::Spline, 0.75);
    let before = g.evaluate_node(join);
    let point = g.expose_knot(&before.parts[0].key, 1.).unwrap();
    let after = g.evaluate_node(join);
    assert_eq!(
        g.get(source).unwrap().branches[0].position,
        BranchPosition::Point(point)
    );
    assert_eq!(g.attribute(field).unwrap().count(), 12);
    assert!(
        after.parts[1].spline_path().unwrap()[0]
            .abs_diff_eq(before.parts[1].spline_path().unwrap()[0], 1e-5)
    );
    let Kind::Curve(c) = &mut g.get_mut(source).unwrap().kind else {
        unreachable!()
    };
    let s = Arc::make_mut(&mut c.splines[0].1);
    s.points[point as usize].position = [1., 3., 2.];
    s.resolution = 9;
    let after = g.evaluate_node(join);
    assert!(after.parts[1].spline_path().unwrap()[0].abs_diff_eq(Vec3::new(1., 3., 2.), 1e-5));
    assert_eq!(after.parts[0].spline_path().unwrap().len(), 19);
    g.validate().unwrap();
}

#[test]
fn manual_edits_remap_corners_and_reject_invalid_knot_layouts() {
    let mut s = Spline::new(SplineType::Nurbs);
    let (point, _) = s.expose_knot(1.).unwrap();
    s.points.insert(1, s.points[0].clone());
    s.update_corners(Some(ControlEdit::Insert(1)));
    assert_eq!(s.corners, [point + 1]);
    assert!(s.valid());
    s.corners.push(point + 2);
    assert!(!s.valid());
    s.update_corners(None);
    s.points.remove((point + 1) as usize);
    s.update_corners(Some(ControlEdit::Remove(point + 1)));
    assert!(s.corners.is_empty() && s.valid());
    s.points.resize(Spline::MAX_POINTS, s.points[0].clone());
    assert!(s.expose_knot(1.).is_err());
    assert_eq!(s.points.len(), Spline::MAX_POINTS);
    assert!(s.corners.is_empty());
}

#[test]
fn knot_insertion_preserves_rational_paths_and_periodic_seams() {
    for cyclic in [false, true] {
        for degree in 1..=Spline::MAX_DEGREE {
            let mut s = Spline::new(SplineType::Nurbs);
            s.cyclic = cyclic;
            s.degree = degree;
            for i in 0..4 {
                let mut point = s.points[i].clone();
                point.position[1] = 2.;
                point.weight = i as f32 + 0.125;
                s.points.push(point);
            }
            let expected = samples(&s);
            let spans = s.spans();
            let steps = s.resolution as usize;
            let mut order: Vec<_> = (0..spans + usize::from(!cyclic)).collect();
            order.rotate_right(2);
            for knot in order {
                let (point, _) = s.expose_knot(knot as f32).unwrap();
                assert!(s.valid(), "{degree} {cyclic} {knot} {:?}", s.corners);
                assert_eq!(s.spans(), spans);
                assert_eq!(s.expose_knot(knot as f32).unwrap().0, point);
                assert_eq!(s.control_parameter(point as usize), knot as f64);
                assert!(
                    Vec3::from(s.points[point as usize].position)
                        .abs_diff_eq(expected[knot * steps], 1e-5)
                );
                let actual = samples(&s);
                assert_eq!(actual.len(), expected.len());
                for (i, (&a, &b)) in actual.iter().zip(&expected).enumerate() {
                    assert!(
                        a.abs_diff_eq(b, 1e-5),
                        "{degree} {cyclic} knot {knot} sample {i} {a} {b}"
                    );
                }
            }
        }
    }
}
