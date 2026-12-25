use super::transforms::{begin, cube};
use super::*;
use crate::viewport::Mode;

fn apply(h: &mut Harness, mode: Key, axis: Key, value: &str) {
    begin(h, mode, axis, false);
    h.frame(vec![Event::Text(value.into())]);
    h.key(Key::Enter, Modifiers::NONE);
}

#[test]
fn different_selection_adds_a_layer_and_returning_to_the_first_edits_it_in_place() {
    let mut h = cube();
    let source = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    apply(&mut h, Key::G, Key::X, "0.25");
    let first = h.studio.graph.transform_output(source);
    let first_mask = h.studio.graph.get(first).unwrap().inputs[1].unwrap();
    let mask = h.studio.graph.attribute(first_mask).unwrap().clone();
    assert_eq!(h.studio.selected, [first]);
    assert_eq!(h.studio.objects.mode(first), Mode::Edit);
    h.click(pos2(581., 432.));
    apply(&mut h, Key::G, Key::Z, "0.5");
    let second = h.studio.graph.transform_output(source);
    assert_ne!(first, second);
    assert_eq!(h.studio.graph.get(second).unwrap().inputs[0], Some(first));
    let before = h.studio.graph.clone();
    assert_eq!(h.studio.selected, [second]);
    h.studio.objects.show_selection(second, &mask);
    h.frame(vec![]);
    begin(&mut h, Key::G, Key::X, false);
    assert_eq!(h.studio.selected, [first]);
    h.frame(vec![Event::Text("0.75".into())]);
    assert_eq!(
        h.studio
            .objects
            .preview_transform(first)
            .unwrap()
            .translation,
        [1., 0., 0.]
    );
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.selected, [second]);
    assert_eq!(h.studio.graph, before);
    apply(&mut h, Key::G, Key::X, "0.75");
    assert_eq!(h.studio.graph.nodes.len(), 5);
    assert_eq!(h.studio.graph.get(second), before.get(second));
    assert_eq!(h.studio.graph.attribute(first_mask), Some(&mask));
    let scene = h
        .studio
        .graph
        .interaction_scene(Some(source), [source], &[]);
    assert_eq!(scene.parts.len(), 1);
    let mesh = h.studio.objects.mesh(&scene, Some(source));
    assert_eq!(mesh.vertices[4].position, [0., -1., 1.]);
    assert_eq!(mesh.vertices[5].position, [1., -1., 1.5]);
    assert_eq!(h.studio.objects.count(), 1);
    assert_eq!(h.studio.selected, [first]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, [first]);
    assert_eq!(h.studio.objects.mode(first), Mode::Edit);
    h.key(Key::E, Modifiers::NONE);
    h.frame(vec![Event::Text("0.25".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let extrude = h.studio.graph.get(h.studio.selected[0]).unwrap();
    assert!(matches!(extrude.kind, Kind::Extrude(_)));
    assert_eq!(extrude.inputs[0], Some(second));
    h.studio.graph.validate().unwrap();
}

#[test]
fn manually_connected_transform_matches_exact_domain_and_membership_only() {
    let mut h = cube();
    let source = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    let mut mask = h
        .studio
        .objects
        .capture(&h.studio.graph.evaluate(), source, false);
    let field = h
        .studio
        .graph
        .add(Kind::Attribute(mask.clone()), Some(source));
    let id = h
        .studio
        .graph
        .add(Kind::Transform(Transform::default()), Some(field));
    h.frame(vec![]);
    apply(&mut h, Key::G, Key::Y, "0.5");
    apply(&mut h, Key::R, Key::X, "20");
    apply(&mut h, Key::S, Key::X, "2");
    assert_eq!(h.studio.graph.nodes.len(), 3);
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(source), Some(field)]
    );
    assert_eq!(h.studio.selected, [id]);
    let g = &mut h.studio.graph;
    assert!(g.matching_transform(source, None).is_none());
    mask.domain = Element::Edge;
    assert!(g.matching_transform(source, Some(&mask)).is_none());
    mask.domain = Element::Face;
    let a = g.attribute_mut(field).unwrap();
    a.data_type = crate::graph::AttributeType::Float;
    a.parts.values_mut().next().unwrap().values = vec![0.5].into();
    assert!(g.matching_transform(source, Some(&mask)).is_none());
    g.disconnect(field, 0);
    assert!(g.matching_transform(source, Some(&mask)).is_none());
}

#[test]
fn transform_lookup_respects_visibility_forks_and_rewiring() {
    let mut g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::CUBE), None);
    let first = g.add_transform(source, Transform::default(), None);
    let second = g.add_transform(first, Transform::default(), None);
    let last = g.add_transform(second, Transform::default(), None);
    assert_eq!(g.transform_output(source), last);
    assert_eq!(g.matching_transform(first, None).unwrap().id, last);
    g.get_mut(second).unwrap().visible = true;
    assert_eq!(g.transform_output(source), second);
    assert_eq!(g.matching_transform(first, None).unwrap().id, second);
    g.get_mut(second).unwrap().visible = false;
    let fork = g.add(Kind::Transform(Transform::default()), None);
    assert!(g.connect(first, fork, 0));
    assert_eq!(g.transform_output(source), first);
    assert_eq!(g.matching_transform(source, None).unwrap().id, first);
    assert_eq!(g.transform_output(second), last);
    g.disconnect(fork, 0);
    assert_eq!(g.transform_output(source), last);
    g.validate().unwrap();
}

#[test]
fn multiple_objects_keep_their_order_and_reuse_their_own_transforms() {
    let mut h = cube();
    let first = h.studio.selected[0];
    let other = h.add("Cube");
    h.studio.selected = vec![other, first];
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    apply(&mut h, Key::G, Key::X, "2");
    apply(&mut h, Key::G, Key::X, "3");
    let outputs = [other, first].map(|id| h.studio.graph.transform_output(id));
    assert_eq!(h.studio.selected, outputs);
    assert_eq!(h.studio.graph.nodes.len(), 4);
    let scene = h.studio.graph.evaluate();
    assert_eq!(scene.parts.len(), 2);
    for p in &scene.parts {
        assert_eq!(p.model.w_axis.x, 5.);
    }
    h.key(Key::Z, Modifiers::COMMAND);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.nodes.len(), 2);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, outputs);
    assert_eq!(h.studio.graph.nodes.len(), 4);
}

#[test]
fn saved_mask_and_active_selection_can_be_reused_after_loading() {
    let mut h = cube();
    let source = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    apply(&mut h, Key::G, Key::X, "1");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mask.uv");
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    assert_eq!(h.studio.selected, [h.studio.graph.transform_output(source)]);
    assert_eq!(h.studio.objects.count(), 8);
    apply(&mut h, Key::G, Key::X, "2");
    assert_eq!(h.studio.graph.nodes.len(), 3);
    assert_eq!(transforms::result(&h).translation, [3., 0., 0.]);
}
