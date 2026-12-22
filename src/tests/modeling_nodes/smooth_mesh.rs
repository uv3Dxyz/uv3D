use super::{
    surface::{close, positions},
    *,
};
use crate::{modeling::SmoothMesh, tests::filters::attribute};

const QUAD: &str = "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nf 1 2 3 4\n";

fn smooth(g: &mut Graph, input: NodeId) -> NodeId {
    g.add(Kind::SmoothMesh(Default::default()), Some(input))
}

fn settings(g: &mut Graph, id: NodeId) -> &mut SmoothMesh {
    let Kind::SmoothMesh(s) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}

#[test]
fn polygon_midpoints_are_averaged_simultaneously_without_diagonals() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, QUAD);
    let original = positions(&g, mesh);
    let id = smooth(&mut g, mesh);
    assert_eq!(g.get(id).unwrap().inputs, [Some(mesh), None]);
    assert_eq!(counts(&g, id), [4, 4, 1]);
    let input = g.evaluate_node(mesh);
    let result = g.evaluate_node(id);
    assert_eq!(input.parts[0].key, result.parts[0].key);
    assert!(Arc::ptr_eq(
        &result.parts[0].deformations[0].positions,
        &g.evaluate_node(id).parts[0].deformations[0].positions,
    ));
    let center = Vec3::new(1., 1., 0.);
    for (p, q) in original.iter().zip(positions(&g, id)) {
        close(q, p.lerp(center, 0.25));
    }
    for (factor, iterations, inset) in [(1., 1, 0.5), (1., 2, 0.75), (-1., 1, -0.5), (2., 1, 1.)] {
        let s = settings(&mut g, id);
        s.factor = factor;
        s.iterations = iterations;
        close(positions(&g, id)[0], center * inset);
    }
    settings(&mut g, id).factor = 0.;
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    assert_eq!(positions(&g, mesh), original);
}

#[test]
fn sparse_weights_scale_every_pass_and_pinned_neighbors_still_contribute() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, QUAD);
    let mask = attribute(&mut g, mesh, Element::Vertex, &[(0, 0.5)]);
    let id = smooth(&mut g, mask);
    let node = g.get(id).unwrap();
    assert_eq!(node.inputs, [Some(mesh), Some(mask)]);
    assert_eq!(node.input_socket_count(), 2);
    assert_eq!(node.input_label(node.links().last().unwrap()), "Influence");
    let s = settings(&mut g, id);
    s.factor = 1.;
    s.iterations = 2;
    let original = positions(&g, mesh);
    let v = positions(&g, id);
    close(v[0], Vec3::new(0.4375, 0.4375, 0.));
    assert_eq!(v[1..], original[1..]);
    assert_eq!(g.models.smoothed_count(id), 1);
    let invert = g.add(Kind::InvertAttribute, Some(mask));
    assert!(g.connect(invert, id, 1));
    assert_eq!(g.evaluate_node(id).counts().0, 4);
    assert_eq!(g.models.smoothed_count(id), 4);
    assert!(g.connect(mask, id, 1));
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(positions(&g, id), original);
    let other = imported(&mut g, QUAD);
    let wrong = attribute(&mut g, other, Element::Vertex, &[(0, 1.)]);
    assert!(g.connect(wrong, id, 1));
    assert!(g.modifier_mask(g.get(id).unwrap()).is_err());
    assert_eq!(positions(&g, id), original);
    for domain in [Element::Edge, Element::Face] {
        let invalid = attribute(&mut g, mesh, domain, &[(0, 1.)]);
        assert!(!g.connect(invalid, id, 1));
    }
    g.disconnect(id, 1);
    close(positions(&g, id)[0], Vec3::new(0.75, 0.75, 0.));
    assert!(g.validate().is_ok());
}

#[test]
fn loose_edges_and_isolated_vertices_use_local_axes() {
    let mut g = Graph::empty();
    let base = imported(&mut g, "v 0 0 0\nv 2 4 2\nv 1 1 1\nl 1 2\n");
    let mesh = g.add(
        Kind::Transform(Transform {
            rotation: [0., 0., 90.],
            scale: [2., 1., 1.],
            ..Default::default()
        }),
        Some(base),
    );
    let id = smooth(&mut g, mesh);
    settings(&mut g, id).axes = [true, false, false];
    let model = g.evaluate_node(mesh).parts[0].model;
    let v = positions(&g, id);
    close(v[0], model.transform_point3(Vec3::new(0.5, 0., 0.)));
    close(v[1], model.transform_point3(Vec3::new(1.5, 4., 2.)));
    close(v[2], model.transform_point3(Vec3::ONE));
    assert_eq!(g.models.smoothed_count(id), 2);
    settings(&mut g, id).axes = [false; 3];
    assert_eq!(positions(&g, id), positions(&g, mesh));
}

#[test]
fn joined_parts_follow_upstream_edits_and_retain_downstream_masks() {
    let mut g = Graph::empty();
    imported(&mut g, QUAD);
    imported(&mut g, QUAD);
    let join = g.add(Kind::JoinMesh, None);
    let mask = attribute(&mut g, join, Element::Vertex, &[(0, 1.)]);
    let edit = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 2.],
            ..Default::default()
        }),
        Some(join),
    );
    assert!(g.connect(mask, edit, 1));
    let id = smooth(&mut g, edit);
    settings(&mut g, id).axes = [false, false, true];
    let v = positions(&g, id);
    assert_eq!(v[..4], positions(&g, join)[..4]);
    assert_eq!(g.models.smoothed_count(id), 3);
    close(v[4], Vec3::Z * 1.5);
    close(v[5], Vec3::new(2., 0., 0.25));
    let Kind::Transform(t) = &mut g.get_mut(edit).unwrap().kind else {
        panic!()
    };
    t.translation[2] = 4.;
    close(positions(&g, id)[4], Vec3::Z * 3.);
    assert!(g.connect(mask, id, 1));
    close(positions(&g, id)[5], Vec3::X * 2.);
    let tr = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 1.],
            ..Default::default()
        }),
        Some(id),
    );
    assert!(g.connect(mask, tr, 1));
    close(positions(&g, tr)[4], Vec3::Z * 4.);
    assert!(!g.connect(tr, id, 0));
    g.remove(&[id]);
    assert_eq!(g.get(tr).unwrap().primary_input(), Some(edit));
    assert!(g.validate().is_ok());
}

#[test]
fn invalid_settings_are_rejected_and_unstable_passes_recover() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, QUAD);
    let id = smooth(&mut g, mesh);
    settings(&mut g, id).factor = f32::NAN;
    assert!(g.validate().is_err());
    settings(&mut g, id).factor = -10.;
    for count in [0, 1001] {
        settings(&mut g, id).iterations = count;
        assert!(g.validate().is_err());
    }
    settings(&mut g, id).iterations = 1000;
    assert!(g.validate().is_ok());
    assert_eq!(positions(&g, id), positions(&g, mesh));
    assert!(g.models.error(id, 0).is_some());
    settings(&mut g, id).factor = 1.;
    close(positions(&g, id)[0], Vec3::new(1., 1., 0.));
    assert_eq!(g.models.error(id, 0), None);
}

#[test]
fn tab_inserts_at_the_selected_mesh_and_keeps_the_weight_source_upstream() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let mask = attribute(g, mesh, Element::Vertex, &[(1, 0.3)]);
    let downstream = g.add(Kind::Material(Default::default()), Some(mesh));
    h.studio.selected = vec![mesh, mask];
    h.frame(vec![]);
    let at = h.rect("canvas").center_bottom() - vec2(0., 35.);
    h.tab_search(at, "smooth mesh");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    let id = h.studio.selected[0];
    let g = &mut h.studio.graph;
    assert_eq!(g.get(id).unwrap().inputs, [Some(mesh), Some(mask)]);
    assert_eq!(g.attribute_mesh(mask), Some(mesh));
    assert_eq!(g.get(downstream).unwrap().primary_input(), Some(id));
    assert_eq!(counts(g, downstream), [8, 12, 6]);
    assert_eq!(g.models.smoothed_count(id), 1);
    g.disconnect(id, 0);
    assert!(g.evaluate_node(downstream).parts.is_empty());
    assert!(g.modifier_mask(g.get(id).unwrap()).is_err());
    assert!(g.connect(mesh, id, 0));
    assert!(g.validate().is_ok());
}

#[test]
fn smooth_mesh_menu_controls_undo_and_save_round_trip() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let mask = attribute(&mut h.studio.graph, mesh, Element::Vertex, &[(0, 1.)]);
    h.studio.selected = vec![mask];
    h.frame(vec![]);
    let id = h.add("Smooth Mesh");
    h.frame(vec![]);
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(mesh), Some(mask)]
    );
    h.label("Smoothed vertices");
    h.label("Fixed vertices");
    let axis = h
        .labels
        .iter()
        .find(|(label, pos)| label == "Y" && pos.y == h.label("Axis").y)
        .expect("Y toggle in the Axis row")
        .1;
    h.click(axis);
    assert!(!settings(&mut h.studio.graph, id).axes[1]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(settings(&mut h.studio.graph, id).axes[1]);
    h.key(Key::Y, Modifiers::COMMAND);
    assert!(!settings(&mut h.studio.graph, id).axes[1]);
    h.key(Key::Backspace, Modifiers::NONE);
    assert!(settings(&mut h.studio.graph, id).axes[1]);
    h.click(axis);
    h.click(pos2(1280., h.label("Factor").y));
    h.frame(vec![Event::Text("0.75".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![
        Event::PointerMoved(pos2(1280., h.label("Iterations").y)),
        Event::Paste("5".into()),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smooth.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    assert_eq!(
        *settings(&mut restored.graph, id),
        SmoothMesh {
            factor: 0.75,
            iterations: 5,
            axes: [true, false, true]
        }
    );
    assert_eq!(
        positions(&restored.graph, id),
        positions(&h.studio.graph, id)
    );
}
