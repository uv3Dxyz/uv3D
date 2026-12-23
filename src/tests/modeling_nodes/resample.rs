use super::{
    surface::{close, positions},
    *,
};
use crate::{
    graph::AttributeType,
    modeling::{Sampling, TransferMorphs},
    tests::filters::attribute,
};

const BASE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
const POSE: &str = "v 0 0 0\nv 1 0 1\nv 0 1 0\nf 1 2 3\n";
const DEST: &str = "v 0.25 0.25 0.1\nv 0.5 0.25 0.1\nv 0.5 0.5 0.1\nv 0.25 0.5 0.1\nf 1 2 3 4\n";

#[test]
fn morph_preserves_destination_and_interpolates_masked_deltas() {
    let mut g = Graph::empty();
    let source = imported(&mut g, BASE);
    let target = imported(&mut g, POSE);
    let dest = imported(&mut g, DEST);
    let mask = attribute(&mut g, dest, Element::Vertex, &[(0, 1.), (1, 0.5)]);
    let mut settings = TransferMorphs {
        rotate_offset: false,
        ..Default::default()
    };
    let id = g.add_from_selection(
        Kind::TransferMorphs(settings),
        &[source, target, dest, mask],
    );
    assert_eq!(
        g.get(id).unwrap().inputs,
        [Some(source), Some(target), Some(dest), Some(mask)]
    );
    let rest = positions(&g, dest);
    let p = positions(&g, id);
    close(p[0], rest[0] + Vec3::Z * 0.25);
    close(p[1], rest[1] + Vec3::Z * 0.25);
    assert_eq!(&p[2..], &rest[2..]);
    settings.strength = -0.5;
    g.get_mut(id).unwrap().kind = Kind::TransferMorphs(settings);
    close(positions(&g, id)[0], rest[0] - Vec3::Z * 0.125);
    settings.distance = 0.05;
    g.get_mut(id).unwrap().kind = Kind::TransferMorphs(settings);
    assert_eq!(positions(&g, id), rest);
    settings.sampling = Sampling::Index;
    g.get_mut(id).unwrap().kind = Kind::TransferMorphs(settings);
    assert_eq!(positions(&g, id), rest);
    assert!(
        g.models
            .error(id, 0)
            .unwrap()
            .contains("equal element counts")
    );
}

#[test]
fn morph_turns_surface_offsets_and_rejects_mismatched_morphs() {
    let mut g = Graph::empty();
    let source = imported(&mut g, BASE);
    let target = g.add(
        Kind::Transform(Transform {
            rotation: [90., 0., 0.],
            ..Default::default()
        }),
        Some(source),
    );
    let dest = imported(&mut g, DEST);
    let id = g.add_from_selection(
        Kind::TransferMorphs(Default::default()),
        &[source, target, dest],
    );
    close(positions(&g, id)[0], Vec3::new(0.25, -0.1, 0.25));
    g.get_mut(id).unwrap().inputs[1] = Some(dest);
    assert_eq!(positions(&g, id), positions(&g, dest));
    assert!(g.models.error(id, 0).is_some());
}

#[test]
fn fields_travel_to_destination_domains_and_remain_editable() {
    let mut g = Graph::empty();
    let source = imported(&mut g, BASE);
    let dest = imported(&mut g, DEST);
    let a = attribute(&mut g, source, Element::Vertex, &[(1, 0.8)]);
    let b = attribute(&mut g, source, Element::Edge, &[(0, 1.), (1, 1.), (2, 1.)]);
    let c = attribute(&mut g, source, Element::Face, &[(0, 1.)]);
    let id = g.add_from_selection(
        Kind::TransferAttributes(Default::default()),
        &[a, b, c, dest],
    );
    assert_eq!(positions(&g, id), positions(&g, dest));
    let key = &g.evaluate_node(dest).parts[0].key;
    let v = g.expose(id, a).unwrap();
    g.validate().unwrap();
    let value = |g: &Graph, i| g.evaluated_attribute(v).unwrap().field(key, i).scalar();
    assert!((value(&g, 0) - 0.2).abs() < 1e-5);
    assert!((value(&g, 1) - 0.4).abs() < 1e-5);
    for (node, count) in [(b, 4), (c, 1)] {
        let out = g.expose(id, node).unwrap();
        let data = g.evaluated_attribute(out).unwrap();
        assert_eq!(data.data_type, AttributeType::Boolean);
        for i in 0..count {
            assert_eq!(data.field(key, i).scalar(), 1.);
        }
    }
    let Kind::TransferAttributes(ref mut s) = g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s.distance = 0.05;
    assert_eq!(value(&g, 0), 0.);
    let Kind::TransferAttributes(ref mut s) = g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s.sampling = Sampling::Index;
    assert!(g.evaluated_attribute(v).is_err());
}

#[test]
fn nearest_respects_world_transforms_and_rebinds_after_source_moves() {
    let mut g = Graph::empty();
    let base = imported(&mut g, BASE);
    let source = g.add(Kind::Transform(Default::default()), Some(base));
    let dest = imported(&mut g, DEST);
    let a = attribute(&mut g, source, Element::Vertex, &[(0, 0.25), (1, 0.75)]);
    let id = g.add_from_selection(
        Kind::TransferAttributes(crate::modeling::TransferAttributes {
            sampling: Sampling::Nearest,
            distance: 0.,
        }),
        &[a, dest],
    );
    let out = g.expose(id, a).unwrap();
    let key = &g.evaluate_node(dest).parts[0].key;
    let sample = |g: &Graph| g.evaluated_attribute(out).unwrap().field(key, 0).scalar();
    assert_eq!(sample(&g), 0.25);
    let Kind::Transform(t) = &mut g.get_mut(source).unwrap().kind else {
        panic!()
    };
    t.translation[0] = -0.7;
    assert_eq!(sample(&g), 0.75);
}

#[test]
fn transfer_nodes_menu_and_project_round_trip() {
    let mut h = transforms::cube();
    let base = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let morph = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 1.],
            ..Default::default()
        }),
        Some(base),
    );
    let dest = imported(g, DEST);
    let weight = attribute(g, base, Element::Vertex, &[(0, 0.2), (1, 0.7)]);
    h.studio.selected = vec![base, morph, dest];
    h.frame(vec![]);
    let id = h.add("Transfer Morphs");
    h.frame(vec![]);
    h.label("Mapping");
    close(
        positions(&h.studio.graph, id)[0],
        Vec3::new(0.25, 0.25, 1.1),
    );
    h.studio.selected = vec![weight, id];
    h.frame(vec![]);
    let fields = h.add("Transfer Attributes");
    h.frame(vec![]);
    h.label("Mapping");
    let out = h.studio.graph.expose(fields, weight).unwrap();
    h.studio.graph.validate().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transfer.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    assert_eq!(
        loaded.graph.evaluated_attribute(out).unwrap(),
        h.studio.graph.evaluated_attribute(out).unwrap()
    );
}
