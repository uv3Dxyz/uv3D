use super::*;
use crate::viewport::BrushKind;

fn select(h: &mut Harness, id: NodeId, kind: BrushKind) {
    h.click(h.label(kind.name()));
    assert_eq!(h.studio.objects.brushes[&id].kind, kind);
}

#[test]
fn clay_strips_follow_the_stroke_and_ctrl_removes_material() {
    let (mut h, input, id) = setup();
    let base = positions(&h.studio.graph, input);
    select(&mut h, id, BrushKind::ClayStrips);
    let center = h.rect("orbit").center();
    let mut stamp = |axis: Vec2, mods: Modifiers| {
        h.frame(vec![Event::ModifiersChanged(mods)]);
        h.drag(PointerButton::Primary, center - axis, center + axis);
        let result = positions(&h.studio.graph, id);
        h.key(Key::Z, Modifiers::COMMAND);
        result
    };
    let horizontal = stamp(vec2(42., 0.), Modifiers::NONE);
    let vertical = stamp(vec2(0., 42.), Modifiers::NONE);
    let cut = stamp(vec2(42., 0.), Modifiers::CTRL);
    let mut distinct = 0;
    for (i, &p) in base.iter().enumerate() {
        assert!(p.dot(horizontal[i] - p) >= -1e-5);
        assert!(p.dot(cut[i] - p) <= 1e-5);
        distinct += usize::from((horizontal[i] == p) != (vertical[i] == p));
    }
    assert_ne!(horizontal, base);
    assert_ne!(cut, base);
    assert!(distinct > 3);
}

#[test]
fn pinch_converges_and_ctrl_spreads_the_same_patch() {
    let (mut h, input, id) = setup();
    let base = positions(&h.studio.graph, input);
    select(&mut h, id, BrushKind::Pinch);
    let center = h.rect("orbit").center();
    h.click(center);
    let pinched = positions(&h.studio.graph, id);
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(center);
    let spread = positions(&h.studio.graph, id);
    let patch: Vec<_> = (0..base.len()).filter(|&i| pinched[i] != base[i]).collect();
    assert!(patch.len() > 2);
    let variance = |points: &[V3]| {
        let mean = patch.iter().map(|&i| points[i]).sum::<V3>() / patch.len() as f32;
        patch
            .iter()
            .map(|&i| points[i].distance_squared(mean))
            .sum::<f32>()
    };
    assert!(variance(&pinched) < variance(&base));
    assert!(variance(&spread) > variance(&base));
}

#[test]
fn scrape_and_fill_touch_opposite_sides_of_the_flatten_plane() {
    let (mut h, input, id) = setup();
    let base = positions(&h.studio.graph, input);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 90.;
    let center = h.rect("orbit").center();
    select(&mut h, id, BrushKind::Flatten);
    h.click(center);
    let flat = positions(&h.studio.graph, id);
    h.key(Key::Z, Modifiers::COMMAND);
    select(&mut h, id, BrushKind::Scrape);
    h.click(center);
    let scraped = positions(&h.studio.graph, id);
    h.key(Key::Z, Modifiers::COMMAND);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(center);
    let filled = positions(&h.studio.graph, id);
    assert_ne!(scraped, base);
    assert_ne!(filled, base);
    for (i, &p) in base.iter().enumerate() {
        assert!(scraped[i] == p || filled[i] == p);
        assert!(scraped[i] == flat[i] || filled[i] == flat[i]);
        assert!(p.dot(scraped[i] - p) <= 1e-5);
        assert!(p.dot(filled[i] - p) >= -1e-5);
    }
}

#[test]
fn snake_hook_follows_the_path_and_is_one_undo_step() {
    let (mut h, input, id) = setup();
    let base = positions(&h.studio.graph, input);
    select(&mut h, id, BrushKind::SnakeHook);
    let start = h.rect("orbit").center();
    let end = start + vec2(160., -100.);
    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(start + vec2(160., 0.))]);
    h.pointer_button(PointerButton::Primary, end, false);
    let curved = positions(&h.studio.graph, id);
    assert!(curved.iter().zip(&base).any(|(q, p)| q.distance(*p) > 0.8));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(positions(&h.studio.graph, id), base);
    h.drag(PointerButton::Primary, start, end);
    let straight = positions(&h.studio.graph, id);
    assert!(
        straight
            .iter()
            .zip(&curved)
            .any(|(a, b)| a.distance(*b) > 0.1)
    );
}

#[test]
fn reference_socket_auto_connects_and_old_projects_gain_an_empty_socket() {
    let (mut h, input, id) = setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old-sculpt.uv");
    h.studio.save_project(&path).unwrap();
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let studio = &mut file["studio"];
    let node = studio["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == id)
        .unwrap();
    node["inputs"].as_array_mut().unwrap().truncate(1);
    let brush = studio["objects"]["brushes"][id.to_string()]
        .as_object_mut()
        .unwrap();
    brush.remove("project_distance");
    brush.remove("clone_positions");
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    h.studio.load_project(&path).unwrap();
    let g = &mut h.studio.graph;
    assert_eq!(g.get(id).unwrap().inputs, [Some(input), None, None]);
    let reference = g.add(Kind::Source(Primitive::CUBE), None);
    let sculpt = g.add_from_selection(Kind::Sculpt(Default::default()), &[id, reference]);
    let node = g.get(sculpt).unwrap();
    assert_eq!(node.inputs, [Some(id), Some(reference), None]);
    assert_eq!(node.input_label(node.links().nth(1).unwrap()), "Reference");
    assert_eq!(positions(g, sculpt), positions(g, id));
    assert!(!g.get(reference).unwrap().visible);
    let combined = g.add_from_selection(Kind::Sculpt(Default::default()), &[id, reference, input]);
    let node = g.get(combined).unwrap();
    assert_eq!(node.inputs, [Some(id), Some(reference), Some(input)]);
    assert_eq!(
        node.input_label(node.links().nth(2).unwrap()),
        "Clone Source"
    );
    assert_eq!(positions(g, combined), positions(g, id));
    let downstream = g.add(Kind::Material(Default::default()), Some(sculpt));
    assert!(!g.connect(downstream, sculpt, 1));
    g.remove(&[sculpt]);
    assert_eq!(g.get(downstream).unwrap().inputs, [Some(id)]);
    g.validate().unwrap();
}

#[test]
fn project_uses_the_nearest_surface_within_reach_on_a_different_topology() {
    let (mut h, input, id) = setup();
    let base = positions(&h.studio.graph, input);
    let center = h.rect("orbit").center();
    select(&mut h, id, BrushKind::Project);
    h.click(center);
    assert_eq!(positions(&h.studio.graph, id), base);
    let g = &mut h.studio.graph;
    let reference = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(g.connect(reference, id, 1));
    let original = positions(g, reference);
    h.studio
        .objects
        .brushes
        .get_mut(&id)
        .unwrap()
        .project_distance = 0.01;
    h.click(center);
    assert_eq!(positions(&h.studio.graph, id), base);
    assert!(
        h.labels
            .iter()
            .any(|(s, _)| s.contains("No reference surface within reach"))
    );
    h.studio
        .objects
        .brushes
        .get_mut(&id)
        .unwrap()
        .project_distance = 2.;
    h.click(center);
    let after = positions(&h.studio.graph, id);
    assert!(
        !h.labels
            .iter()
            .any(|(s, _)| s.contains("No reference surface within reach"))
    );
    assert!(after.iter().any(|q| (q.y + 1.).abs() < 1e-5));
    assert!(after.iter().all(|p| p.abs().max_element() < 1.0001));
    assert!(after.iter().zip(&base).any(|(q, p)| q == p));
    assert_eq!(positions(&h.studio.graph, reference), original);
    h.key(Key::Z, Modifiers::COMMAND);
    select(&mut h, id, BrushKind::Clone);
    h.click(center);
    assert_eq!(positions(&h.studio.graph, id), base);
    assert!(
        h.labels
            .iter()
            .any(|(s, _)| s.contains("Clone needs matching topology"))
    );
}

#[test]
fn clone_can_restore_a_single_vertex_using_its_neighbors_for_alignment() {
    let (mut h, input, id) = setup();
    let center = h.rect("orbit").center();
    let base = positions(&h.studio.graph, input);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 6.;
    h.click(center);
    let raised = positions(&h.studio.graph, id);
    assert_eq!(raised.iter().zip(&base).filter(|(p, q)| p != q).count(), 1);
    assert!(h.studio.graph.connect(input, id, 1));
    select(&mut h, id, BrushKind::Clone);
    h.click(center);
    let restored = positions(&h.studio.graph, id);
    assert!(restored.iter().zip(base).all(|(p, q)| p.distance(q) < 1e-5));
}

#[test]
fn clone_transfers_local_detail_and_can_copy_world_positions() {
    let (mut h, input, id) = setup();
    let center = h.rect("orbit").center();
    let base = positions(&h.studio.graph, input);
    h.click(center);
    let g = &mut h.studio.graph;
    let copy = g.duplicate(&[id])[0];
    let reference = g.add(
        Kind::Transform(Transform {
            translation: [2., 0., 0.],
            ..Default::default()
        }),
        Some(copy),
    );
    assert!(g.connect(reference, id, 1));
    g.get_mut(id).unwrap().kind = Kind::Sculpt(Default::default());
    h.frame(vec![]);
    select(&mut h, id, BrushKind::Clone);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 84.;
    h.click(center);
    let local = positions(&h.studio.graph, id);
    let max_change = |after: &[V3]| {
        after
            .iter()
            .zip(&base)
            .map(|(q, p)| q.distance(*p))
            .fold(0., f32::max)
    };
    assert!((0.01..0.25).contains(&max_change(&local)));
    h.key(Key::Z, Modifiers::COMMAND);
    h.studio
        .objects
        .brushes
        .get_mut(&id)
        .unwrap()
        .clone_positions = true;
    h.click(center);
    let exact = positions(&h.studio.graph, id);
    assert!(max_change(&exact) > 1.9);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reference.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(h.studio.graph.get(id).unwrap().inputs[1], Some(reference));
    assert_eq!(positions(&h.studio.graph, id), exact);
    assert!(h.studio.objects.brushes[&id].clone_positions);
}

#[test]
fn clone_project_transfers_local_shape_then_projects_with_one_undo() {
    let (mut h, input, id) = setup();
    let center = h.rect("orbit").center();
    let base = positions(&h.studio.graph, input);
    // Move one vertex sideways on the source. Only Clone can supply the
    // sideways movement, and only Project can put it on the cube face.
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 6.;
    select(&mut h, id, BrushKind::Grab);
    h.drag(PointerButton::Primary, center, center + vec2(10., 0.));
    let g = &mut h.studio.graph;
    let source = g.duplicate(&[id])[0];
    let copy = positions(g, source);
    let i = (0..base.len()).find(|&i| copy[i] != base[i]).unwrap();
    assert!(copy[i].x > base[i].x + 0.01);
    g.get_mut(id).unwrap().kind = Kind::Sculpt(Default::default());
    let reference = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(g.connect(reference, id, 1));
    assert!(g.connect(source, id, 2));
    h.frame(vec![]);
    select(&mut h, id, BrushKind::CloneProject);
    h.studio
        .objects
        .brushes
        .get_mut(&id)
        .unwrap()
        .project_distance = 0.01;
    h.click(center);
    assert_eq!(positions(&h.studio.graph, id), base);
    let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
    brush.project_distance = 1.;
    brush.strength = 0.5;
    h.click(center);
    let half = positions(&h.studio.graph, id);
    let mesh = MeshCache::default().update(&h.studio.graph.evaluate_node(input), None);
    let normal = V3::from(mesh.vertices[i].normal);
    let on_face = |p: V3| p + normal * ((-1. - p.y) / normal.y);
    let goal = on_face(copy[i]);
    assert!(goal.distance(on_face(base[i])) > 0.01);
    assert!(
        half[i].distance(base[i].lerp(goal, 0.5)) < 1e-5,
        "original {:?}, goal {goal:?}, got {:?}",
        base[i],
        half[i]
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(positions(&h.studio.graph, id), base);
    h.studio.objects.brushes.get_mut(&id).unwrap().strength = 1.;
    h.click(center);
    let result = positions(&h.studio.graph, id);
    assert!(result[i].distance(goal) < 1e-5);
    assert_eq!(result.iter().zip(&base).filter(|(p, q)| p != q).count(), 1);
    assert_eq!(positions(&h.studio.graph, source), copy);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clone-project.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(h.studio.objects.brushes[&id].kind, BrushKind::CloneProject);
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(input), Some(reference), Some(source)]
    );
    assert_eq!(positions(&h.studio.graph, id), result);
}

#[test]
fn clone_project_measures_reach_from_copied_positions_and_cancels_cleanly() {
    let (mut h, input, id) = setup();
    let center = h.rect("orbit").center();
    let g = &mut h.studio.graph;
    let base = positions(g, input);
    let copy = g.duplicate(&[input])[0];
    let source = g.add(
        Kind::Transform(Transform {
            translation: [0.1, -0.28, 0.],
            ..Default::default()
        }),
        Some(copy),
    );
    assert!(g.connect(source, id, 2));
    h.frame(vec![]);
    select(&mut h, id, BrushKind::CloneProject);
    let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
    brush.radius = 6.;
    brush.clone_positions = true;
    brush.project_distance = 0.03;
    h.click(center);
    assert_eq!(positions(&h.studio.graph, id), base);
    assert!(
        h.labels
            .iter()
            .any(|(s, _)| s.contains("Connect a Reference mesh"))
    );
    let g = &mut h.studio.graph;
    let reference = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(g.connect(reference, id, 1));
    h.pointer_button(PointerButton::Primary, center, true);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, center, false);
    assert_eq!(positions(&h.studio.graph, id), base);
    h.click(center);
    let result = positions(&h.studio.graph, id);
    let i = (0..base.len()).find(|&i| result[i] != base[i]).unwrap();
    assert!((base[i].y + 1.).abs() > 0.25);
    assert!((result[i].y + 1.).abs() < 1e-5);
    assert!(result[i].x - base[i].x > 0.08);
}

#[test]
fn clone_project_uses_reference_as_source_for_two_input_projects() {
    let (mut h, input, id) = setup();
    let center = h.rect("orbit").center();
    let base = positions(&h.studio.graph, input);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 6.;
    h.click(center);
    assert_ne!(positions(&h.studio.graph, id), base);
    assert!(h.studio.graph.connect(input, id, 1));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two-input.uv");
    h.studio.save_project(&path).unwrap();
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let node = file["studio"]["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == id)
        .unwrap();
    node["inputs"].as_array_mut().unwrap().truncate(2);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(input), Some(input), None]
    );
    h.frame(vec![]);
    select(&mut h, id, BrushKind::CloneProject);
    h.click(center);
    let restored = positions(&h.studio.graph, id);
    assert!(restored.iter().zip(base).all(|(p, q)| p.distance(q) < 1e-5));
}
