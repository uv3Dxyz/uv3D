use super::*;
use crate::geometry::splines::ControlEdit;
use crate::graph::{BranchPosition, Scene, SplineBranch};

fn branch(
    scene: &Scene,
    parent: usize,
    child: usize,
    end: bool,
    position: BranchPosition,
) -> SplineBranch {
    SplineBranch {
        parent: (&scene.parts[parent].key).into(),
        child: (&scene.parts[child].key).into(),
        end,
        position,
    }
}

#[test]
fn branch_samples_match_the_displayed_path_including_the_seam() {
    for cyclic in [false, true] {
        for kind in SplineType::ALL {
            let mut s = Spline::new(kind);
            s.cyclic = cyclic;
            if kind == SplineType::Nurbs {
                s.expose_knot(0.375).unwrap();
                s.expose_knot(1.).unwrap();
            }
            let controls: Vec<_> = s.points.iter().map(|p| Vec3::from(p.position)).collect();
            let sample = s.path_sampler(None);
            let path = s.sample(&controls);
            for (i, &p) in path.iter().enumerate() {
                assert_eq!(sample(i), p);
            }
            if cyclic {
                assert_eq!(sample(path.len() - 1), path[0]);
            }
            let moved: Vec<_> = controls.iter().map(|p| *p + Vec3::Z).collect();
            let sample = s.path_sampler(Some(&moved));
            for (i, &p) in s.sample(&moved).iter().enumerate() {
                assert_eq!(sample(i), p);
            }
        }
    }
}

#[test]
fn refining_knots_keeps_out_of_range_attachments_on_the_last_control() {
    let mut g = Graph::empty();
    let mut curve = Curve::default();
    curve.add(SplineType::Nurbs);
    curve.add(SplineType::Polyline);
    let id = g.add(Kind::Curve(curve), None);
    let scene = g.evaluate_node(id);
    let link = branch(&scene, 0, 1, false, BranchPosition::Point(u32::MAX - 1));
    g.get_mut(id).unwrap().branches.push(link);
    g.validate().unwrap();
    g.expose_knot(&scene.parts[0].key, 0.5).unwrap();
    let scene = g.evaluate_node(id);
    let n = scene.parts[0].spline.as_ref().unwrap().points.len();
    assert_eq!(
        g.get(id).unwrap().branches[0].position,
        BranchPosition::Point(n as u32 - 1)
    );
    g.validate().unwrap();
}

#[test]
fn connecting_and_disconnecting_a_branch_updates_cached_mesh_attributes() {
    let mut g = Graph::empty();
    let mut curve = Curve::default();
    curve.add(SplineType::Polyline);
    curve.add(SplineType::Bezier);
    let id = g.add(Kind::Curve(curve), None);
    let scene = g.evaluate_node(id);
    let wire = g.add(Kind::CurveToMesh { fill_caps: false }, Some(id));
    let data = crate::tests::filters::attribute(&mut g, wire, Element::Vertex, &[]);
    let inv = g.add(Kind::InvertAttribute, Some(data));
    let count = |g: &Graph| g.evaluated_attribute(inv).unwrap().count() as u32;
    let separate = g.evaluate_node(wire).counts().0;
    assert_eq!(count(&g), separate);
    g.get_mut(id)
        .unwrap()
        .branches
        .push(branch(&scene, 0, 1, false, BranchPosition::Point(1)));
    assert_eq!(g.evaluate_node(wire).counts().0, separate - 1);
    assert_eq!(count(&g), separate - 1);
    g.get_mut(id).unwrap().branches.clear();
    assert_eq!(count(&g), separate);
}

#[test]
fn grow_from_picked_point_and_disconnect_with_undo_and_save() {
    let (mut h, group) = example();
    h.studio
        .objects
        .set_mode(&h.studio.graph, group, Mode::Edit);
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.click(center);
    h.click(h.label("+ Add branch"));
    let before = h.studio.graph.clone();
    let scene = before.evaluate_node(group);
    assert_eq!(scene.parts.len(), 3);
    assert_eq!(
        before.get(group).unwrap().branches,
        [branch(&scene, 1, 0, false, BranchPosition::Point(2))]
    );
    let branch = scene.parts[0].spline_path().unwrap();
    assert_eq!(branch[0], scene.parts[1].spline_path().unwrap()[2]);
    assert!(branch[0].distance(branch[1]) > 1.);
    h.click(h.label("Disconnect"));
    assert!(h.studio.graph.get(group).unwrap().branches.is_empty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("branch.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, before);
    h.click(h.label("Remove spline"));
    assert!(h.studio.graph.get(group).unwrap().branches.is_empty());
    h.studio.graph.validate().unwrap();
}

#[test]
fn attach_existing_end_on_curve_and_join_curve() {
    let (mut h, group) = example();
    let join = h.studio.graph.add(Kind::JoinCurve, None);
    for id in [group, join] {
        h.studio.selected = vec![id];
        h.frame(vec![]);
        h.click(h.label("Connect spline"));
        h.click(h.label("End"));
        let scene = h.studio.graph.evaluate_node(id);
        assert_eq!(
            h.studio.graph.get(id).unwrap().branches,
            [branch(&scene, 0, 1, true, BranchPosition::Percent(50.))]
        );
        let path = scene.parts[1].spline_path().unwrap();
        assert_eq!(path.last(), Some(&scene.parts[0].spline_path().unwrap()[2]));
        assert!(!Scene::can_branch(&scene.parts, 1, 0));
        h.click(h.label("Disconnect"));
        assert!(h.studio.graph.get(id).unwrap().branches.is_empty());
    }
}

#[test]
fn change_attachment_to_another_endpoint_and_parent_control() {
    let (mut h, group) = example();
    h.click(h.label("Connect spline"));
    h.click(h.label("Start"));
    h.click(h.label("Edit attachment"));
    for _ in 0..12 {
        h.frame(vec![]);
    }
    h.click(h.label("Start"));
    h.click(h.label("End"));
    h.click(h.label("Point"));
    let g = &h.studio.graph;
    let scene = g.evaluate_node(group);
    assert_eq!(
        g.get(group).unwrap().branches,
        [branch(&scene, 0, 1, true, BranchPosition::Point(2))]
    );
}

#[test]
fn closing_a_child_pauses_its_link_without_permitting_a_cycle() {
    let (mut h, group) = example();
    let g = &mut h.studio.graph;
    let scene = g.evaluate_node(group);
    let child = scene.parts[1].key.source;
    let link = branch(&scene, 0, 1, false, BranchPosition::Point(1));
    g.get_mut(group).unwrap().branches.push(link);
    for cyclic in [true, false] {
        let Kind::Spline(s) = &mut g.get_mut(child).unwrap().kind else {
            unreachable!()
        };
        Arc::make_mut(s).cyclic = cyclic;
        let scene = g.evaluate_node(group);
        assert_eq!(scene.parts[1].branch.is_none(), cyclic);
        assert!(
            g.get(group)
                .unwrap()
                .branch_candidates(&scene, 1)
                .is_empty()
        );
        g.validate().unwrap();
    }
}

#[test]
fn dragging_a_junction_drives_the_parent_even_when_the_child_draws_first() {
    let (mut h, group) = example();
    h.click(h.label("+ Add branch"));
    h.studio
        .objects
        .set_mode(&h.studio.graph, group, Mode::Edit);
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.click(center);
    transforms::begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let g = &h.studio.graph;
    let scene = g.evaluate_node(g.transform_output(group));
    let mesh = MeshCache::default().update(&scene, None);
    assert_eq!(mesh.vertices[0].position, mesh.vertices[4].position);
    assert!((mesh.vertices[0].position[2] - 2.6).abs() < 0.0001);
}

#[test]
fn multiple_branches_share_a_split_edge_and_nested_children_follow_in_order() {
    let mut g = Graph::empty();
    let mut curve = Curve::default();
    curve.push(Spline::polyline([[0., 0., -1.], [1., 0., 1.]], false));
    curve.push(Spline::polyline([[0., 0., 3.], [1., 0., 0.]], false));
    curve.push(Spline::polyline([[0., 0., 0.], [0., 0., -1.]], false));
    curve.push(Spline::polyline(
        [[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        true,
    ));
    let group = g.add(Kind::Curve(curve), None);
    let scene = g.evaluate_node(group);
    g.get_mut(group).unwrap().branches = vec![
        branch(&scene, 1, 0, false, BranchPosition::Percent(50.)),
        branch(&scene, 3, 1, true, BranchPosition::Percent(87.5)),
        branch(&scene, 3, 2, false, BranchPosition::Percent(87.5)),
    ];
    let scene = g.evaluate_node(group);
    assert_eq!(
        scene.parts[0].spline_path().unwrap()[0],
        Vec3::new(0., 0.5, 1.5)
    );
    let wire = g.add(Kind::CurveToMesh { fill_caps: false }, Some(group));
    let mesh = conversion::result(&g, wire);
    assert_eq!(mesh.positions.len(), 9);
    assert_eq!(mesh.topology.loose.len(), 9);
    let degree = |point| {
        let i = mesh.positions.iter().position(|&p| p == point).unwrap() as u32;
        mesh.topology
            .loose
            .iter()
            .filter(|e| e.contains(&i))
            .count()
    };
    assert_eq!(degree([0., 1., 0.]), 4);
    assert_eq!(degree([0., 0.5, 1.5]), 3);
    assert!(Arc::ptr_eq(&mesh, &conversion::result(&g, wire)));
    g.get_mut(group).unwrap().branches.clear();
    assert_eq!(g.evaluate_node(wire).parts.len(), 4);
}

#[test]
fn transformed_nested_paths_follow_smooth_samples_and_survive_duplication() {
    for kind in SplineType::ALL {
        let mut g = Graph::empty();
        let parent = g.add(Kind::spline(kind), None);
        let moved = g.add(
            Kind::Transform(Transform {
                translation: [2., 3., 1.],
                scale: [2., 1., 0.5],
                ..Default::default()
            }),
            Some(parent),
        );
        let child = g.add(Kind::spline(SplineType::Bezier), None);
        let other = g.add(
            Kind::Transform(Transform {
                translation: [-1., 0., -2.],
                ..Default::default()
            }),
            Some(child),
        );
        let group = g.add_from_selection(Kind::Curve(Default::default()), &[moved, other]);
        let scene = g.evaluate_node(group);
        let attachment = branch(&scene, 0, 1, false, BranchPosition::Percent(37.5));
        g.get_mut(group).unwrap().branches.push(attachment);
        let outer = g.add(Kind::Curve(Default::default()), Some(group));
        let copy = g.duplicate(&[outer, group, moved, other, parent, child]);
        let partial = g.duplicate(&[group, parent]);
        assert_eq!(g.get(partial[0]).unwrap().branches[0].parent.source, parent);
        for id in [outer, copy[0]] {
            let scene = g.evaluate_node(id);
            let a = scene.parts[0].spline_path().unwrap();
            let b = scene.parts[1].spline_path().unwrap();
            let at = (a.len() - 1) as f32 * 0.375;
            let junction = a[at.floor() as usize].lerp(a[at.ceil() as usize], at.fract());
            assert!(b[0].abs_diff_eq(junction, 1e-5));
            assert_eq!(
                b.last(),
                g.evaluate_node(other).parts[0]
                    .spline_path()
                    .unwrap()
                    .last()
            );
        }
        g.disconnect(group, 0);
        assert!(g.get(group).unwrap().branches.is_empty());
        assert!(g.evaluate_node(copy[0]).parts[1].branch.is_some());
        g.disconnect(moved, 0);
        assert!(g.get(partial[0]).unwrap().branches.is_empty());
        g.validate().unwrap();
    }
}

#[test]
fn stable_slots_point_insertion_removal_and_cycle_checks() {
    let mut g = Graph::empty();
    let mut curve = Curve::default();
    for _ in 0..3 {
        curve.add(SplineType::Polyline);
    }
    let id = g.add(Kind::Curve(curve), None);
    let scene = g.evaluate_node(id);
    let link = branch(&scene, 1, 2, false, BranchPosition::Point(2));
    let cycle = branch(&scene, 2, 1, true, BranchPosition::Point(0));
    g.get_mut(id).unwrap().branches = vec![link.clone(), cycle];
    assert!(g.validate().is_err());
    g.get_mut(id).unwrap().branches = vec![link.clone(), link];
    assert!(g.validate().is_err());
    g.get_mut(id).unwrap().branches.pop();
    let Kind::Curve(c) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    c.splines.remove(0);
    g.edit_controls(id, Some(0), ControlEdit::RemoveSpline);
    let Kind::Curve(c) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    let s = Arc::make_mut(&mut c.splines[0].1);
    s.points.insert(1, s.points[0].clone());
    s.points[3].position = [1., 3., 5.];
    g.edit_controls(id, Some(1), ControlEdit::Insert(1));
    let scene = g.evaluate_node(id);
    assert_eq!(
        scene.parts[1].spline_path().unwrap()[0],
        Vec3::new(1., 3., 5.)
    );
    let Kind::Curve(c) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    Arc::make_mut(&mut c.splines[0].1).points.remove(3);
    g.edit_controls(id, Some(1), ControlEdit::Remove(3));
    assert!(g.get(id).unwrap().branches.is_empty());
    g.validate().unwrap();
}
