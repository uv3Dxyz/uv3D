use super::*;
use crate::tests::filters::attribute;
use crate::{
    graph::AttributeType,
    modeling::{BridgeEdgeLoops, Delete, Merge, MergeMode},
};
use Element::*;

fn get(g: &mut Graph, op: NodeId, attr: NodeId) -> NodeId {
    let socket = g.get(op).unwrap().inputs.len();
    assert!(g.connect(attr, op, socket));
    g.add(Kind::GetAttribute(Some(attr)), Some(op))
}

fn weights(g: &Graph, get: NodeId) -> graph::SelectionPart {
    let data = g.evaluated_attribute(get).unwrap();
    let scene = g.attribute_preview(get);
    data.parts[&scene.parts[0].key].clone()
}

#[test]
fn transfer_partial_duplicates_keep_external_members_and_boolean_values() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let a = attribute(&mut g, cube, Vertex, &[(0, 1.)]);
    let sub = g.add(subdivide(Method::Simple, 1), Some(a));
    assert_eq!(g.get(sub).unwrap().attributes, [a]);
    let read = g.add(Kind::GetAttribute(None), Some(sub));
    let copy = g.duplicate(&[read, a])[0];
    assert_eq!(g.attribute_choice(g.get(copy).unwrap()), Ok((sub, a)));
    let w = weights(&g, copy);
    assert_eq!(w.elements.len(), 4);
    assert_eq!(w.value(8), 1.);
    assert_eq!(w.value(20), 0.);
    assert!(g.validate().is_ok());
}

#[test]
fn transfer_subdivision_preserves_domains_and_matches_geometry_stencils() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let mesh = MeshCache::default().update(&g.evaluate_node(cube), None);
    let values: Vec<_> = mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| (i as u32, 0.5 + v.position[0] * 0.4))
        .collect();
    let vertices = attribute(&mut g, cube, Vertex, &values);
    let faces = attribute(&mut g, cube, Face, &[(0, 1.)]);
    let edges = attribute(&mut g, cube, Edge, &[(0, 0.75)]);
    let sub = g.add(subdivide(Method::Simple, 1), Some(cube));
    let v = get(&mut g, sub, vertices);
    let e = get(&mut g, sub, edges);
    let f = get(&mut g, sub, faces);
    assert_eq!(g.attribute_members(sub), [vertices, edges, faces]);
    assert_eq!(g.attribute_mesh(f), Some(sub));
    assert_eq!(g.attribute_domain(e), Some(Edge));
    assert_eq!(
        g.evaluated_attribute(f).unwrap().data_type,
        AttributeType::Boolean
    );
    for method in [Method::Simple, Method::CatmullClark] {
        for levels in [1, 2, 0] {
            g.get_mut(sub).unwrap().kind = subdivide(method, levels);
            let scene = g.evaluate_node(sub);
            let mesh = MeshCache::default().update(&scene, None);
            let w = weights(&g, v);
            for (i, p) in mesh.vertices.iter().enumerate() {
                let x = 0.5 + 0.4 * p.position[0];
                assert!((w.value(i as u32) - x).abs() < 1e-5);
            }
            assert_eq!(weights(&g, f).elements.len(), 4usize.pow(levels));
            let ew = weights(&g, e);
            assert_eq!(ew.elements.len(), 2usize.pow(levels));
            assert!(ew.entries().all(|(_, w)| w == 0.75));
        }
    }
    assert!(g.validate().is_ok());
}

#[test]
fn transfer_chain_is_lazy_matches_live_slide_and_persists_named_members() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let input = attribute(&mut g, cube, Vertex, &[(0, 0.2), (1, 0.8)]);
    let edge = attribute(&mut g, cube, Edge, &[(0, 1.)]);
    let cut = g.add(loop_cut(1, 0.), Some(edge));
    let read = get(&mut g, cut, input);
    let split = get(&mut g, cut, edge);
    assert_eq!(weights(&g, split).elements.len(), 2);
    assert_eq!(weights(&g, read).value(8), 0.5);
    let tri = g.add(Kind::TriangulateFaces(Default::default()), Some(cut));
    assert!(g.connect(cut, tri, 2));
    let get = g.add(Kind::GetAttribute(Some(input)), Some(tri));
    let invert = g.add(Kind::InvertAttribute, Some(get));
    assert_eq!(weights(&g, invert).value(8), 0.5);
    g.get_mut(cut).unwrap().kind = loop_cut(1, 0.5);
    assert!((weights(&g, get).value(8) - 0.65).abs() < 1e-6);
    assert!((weights(&g, invert).value(8) - 0.35).abs() < 1e-6);
    let output = g.add(
        Kind::Transform(Transform {
            translation: [1., 0., 0.],
            ..Default::default()
        }),
        Some(get),
    );
    assert_eq!(g.get(output).unwrap().inputs, [Some(tri), Some(get)]);
    assert_eq!(g.evaluate_node(output).parts[0].deformations.len(), 1);
    assert!(!g.connect(input, cut, 2));
    assert!(!g.connect(get, cut, 2));
    assert!(!g.connect(tri, cut, 2));
    assert!(!g.connect(cube, cut, 2));
    assert!(g.validate().is_ok());
    g.rename(input, "Weight");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attributes.uv");
    let mut studio = Studio {
        graph: g,
        ..Default::default()
    };
    studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, studio.graph);
    let g = &mut loaded.graph;
    assert!((weights(g, invert).value(8) - 0.35).abs() < 1e-6);
    let copies = g.duplicate(&[cube, input, edge, cut, tri, get, invert]);
    assert_eq!(g.attribute_members(copies[4]), [copies[1], copies[2]]);
    assert_eq!(g.attribute_mesh(copies[5]), Some(copies[4]));
    assert_eq!(weights(g, copies[6]), weights(g, invert));
    g.remove(&[input]);
    assert!(g.evaluated_attribute(get).is_err());
    assert!(g.evaluated_attribute(copies[5]).is_ok());
    assert!(g.validate().is_ok());
}

#[test]
fn transfer_cleanup_and_shell_keep_correct_source_indices() {
    for kind in [
        Kind::Extrude(Default::default()),
        Kind::Inset(Default::default()),
        Kind::Solidify(Default::default()),
        Kind::PokeFaces(Default::default()),
        Kind::TriangulateFaces(Default::default()),
        Kind::Delete(Delete::OnlyFaces),
    ] {
        let mut g = Graph::empty();
        let cube = g.add(Kind::Source(Primitive::CUBE), None);
        let faces = attribute(&mut g, cube, Face, &[(0, 0.25), (1, 0.75)]);
        let mask = attribute(&mut g, cube, Face, &[(0, 1.)]);
        let vertices = attribute(&mut g, cube, Vertex, &[(0, 0.8)]);
        let op = g.add(kind.clone(), Some(mask));
        let f = get(&mut g, op, faces);
        let v = get(&mut g, op, vertices);
        let fw = weights(&g, f);
        let vw = weights(&g, v);
        let count = counts(&g, op)[2];
        assert_eq!(fw.elements.len(), count - 4, "{kind:?}");
        assert_eq!(fw.entries().filter(|&(_, w)| w == 0.75).count(), 1);
        assert!(fw.entries().all(|(_, w)| w == 0.75 || w == 0.25));
        match kind {
            Kind::Delete(_) => assert_eq!(fw.value(0), 0.75),
            Kind::Solidify(_) => {
                // Neighboring faces keep the original corner. Both shell
                // surfaces use separate copies at the selected boundary.
                assert_eq!(vw.elements.len(), 3);
                assert_eq!(vw.value(0), 0.8);
                assert!(vw.entries().all(|(_, w)| w == 0.8));
            }
            Kind::PokeFaces(_) => assert!((vw.value(8) - 0.2).abs() < 1e-6),
            Kind::TriangulateFaces(_) => assert_eq!(vw.elements.len(), 1),
            _ => assert_eq!(vw.elements.len(), 2, "{kind:?}"),
        }
        assert_eq!(g.get(op).unwrap().inputs[1], Some(mask));
    }
}

#[test]
fn transfer_joined_weld_averages_and_dissolve_combines_faces() {
    let mut g = Graph::empty();
    g.add(Kind::Source(Primitive::CUBE), None);
    g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, None);
    let source = attribute(&mut g, join, Vertex, &[(0, 0.8)]);
    let weld = g.add(
        Kind::Merge(Merge {
            mode: MergeMode::Distance,
            ..Default::default()
        }),
        Some(join),
    );
    let result = get(&mut g, weld, source);
    assert_eq!(weights(&g, result).value(0), 0.4);
    for kind in [
        Kind::TrisToQuads(Default::default()),
        Kind::Dissolve(Default::default()),
    ] {
        let mut g = Graph::empty();
        let src = imported(
            &mut g,
            "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3\nf 1 3 4\n",
        );
        let vals = attribute(&mut g, src, Face, &[(0, 0.25), (1, 0.75)]);
        let mask = attribute(&mut g, src, Face, &[(0, 1.), (1, 1.)]);
        let op = g.add(kind, Some(mask));
        let get = get(&mut g, op, vals);
        assert_eq!(weights(&g, get).value(0), 0.5);
    }
}

#[test]
fn transfer_bridge_interpolates_boundary_rows() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 1 1 3\nv -1 1 3\nv -1 -1 3\nv 1 -1 3\nl 1 2 3 4 1\nl 5 8 7 6 5\n",
    );
    let vals = attribute(
        &mut g,
        src,
        Vertex,
        &[(0, 0.8), (1, 0.8), (2, 0.8), (3, 0.8)],
    );
    let op = g.add(
        Kind::BridgeEdgeLoops(BridgeEdgeLoops { cuts: 1, twist: 1 }),
        Some(src),
    );
    let get = get(&mut g, op, vals);
    let result = weights(&g, get);
    for i in 8..12 {
        assert_eq!(result.value(i), 0.4);
    }
}

#[test]
fn transfer_group_socket_ui_keeps_masks_separate_and_selects_by_name() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = attribute(g, cube, Vertex, &[(0, 0.5)]);
    let b = attribute(g, cube, Face, &[(1, 1.)]);
    g.rename(a, "Tint");
    g.rename(b, "Panels");
    let op = g.add(Kind::Solidify(Default::default()), Some(b));
    g.get_mut(a).unwrap().position = [-200., 0.];
    g.get_mut(b).unwrap().position = [200., 0.];
    g.get_mut(op).unwrap().position = [0., 125.];
    h.studio.selected = vec![op];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    let group = h.node(op).right_top() - vec2(h.node(op).width() * 0.25, 0.);
    h.drag(PointerButton::Primary, h.node(a).center_bottom(), group);
    h.drag(PointerButton::Primary, group, h.node(b).center_bottom());
    assert_eq!(h.studio.graph.get(op).unwrap().attributes, [a, b]);
    assert_eq!(
        h.studio.graph.get(op).unwrap().inputs,
        [Some(cube), Some(b)]
    );
    let count = h.studio.graph.nodes.len();
    for (i, (name, domain)) in [("Tint · Vertex", Vertex), ("Panels · Face", Face)]
        .into_iter()
        .enumerate()
    {
        let attributes = h.node(op).right_bottom() - vec2(h.node(op).width() * 0.25, 0.);
        h.drag(PointerButton::Secondary, attributes, attributes);
        h.label("Expose attribute");
        h.click(h.label(name));
        let pin = h.studio.graph.get(op).unwrap().outputs[i].id;
        assert_eq!(h.studio.graph.attribute_domain(pin), Some(domain));
        assert_eq!(h.studio.graph.attribute_mesh(pin), Some(op));
        assert_eq!(h.studio.graph.nodes.len(), count);
    }
    let group = h.node(op).right_top() - vec2(h.node(op).width() * 0.25, 0.);
    h.drag(PointerButton::Secondary, group, group);
    h.label("Disconnect attributes");
    h.click(h.label("Panels"));
    assert_eq!(h.studio.graph.get(op).unwrap().attributes, [a]);
    assert_eq!(
        h.studio.graph.get(op).unwrap().inputs,
        [Some(cube), Some(b)]
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(op).unwrap().attributes, [a, b]);
}

#[test]
fn transfer_rejects_cross_mesh_values_and_invalid_project_wires() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let attr = attribute(&mut g, other, Vertex, &[(0, 1.)]);
    let op = g.add(subdivide(Method::Simple, 1), Some(cube));
    let read = get(&mut g, op, attr);
    assert!(g.evaluated_attribute(read).is_err());
    assert!(g.connect(cube, attr, 0));
    assert!(g.evaluated_attribute(read).unwrap().parts.is_empty());
    for bad in [cube, op, read, attr, 999] {
        let mut copy = g.clone();
        copy.get_mut(op).unwrap().attributes.push(bad);
        assert!(copy.validate().is_err());
    }
    g.remove(&[op]);
    assert!(g.validate().is_ok());
    assert!(g.attribute_mesh(read).is_none());
}

#[test]
fn transfer_bevel_preserves_uniform_weights_and_filter_edits_invalidate_cache() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let a = attribute(
        &mut g,
        cube,
        Vertex,
        &(0..8).map(|i| (i, 0.25)).collect::<Vec<_>>(),
    );
    let b = attribute(
        &mut g,
        cube,
        Face,
        &(0..6).map(|i| (i, 0.75)).collect::<Vec<_>>(),
    );
    let inv = g.add(Kind::InvertAttribute, Some(a));
    let bevel = g.add(
        Kind::Bevel(crate::modeling::Bevel {
            segments: 3,
            width: 0.1,
        }),
        Some(cube),
    );
    let vertex = get(&mut g, bevel, inv);
    let face = get(&mut g, bevel, b);
    for (i, id) in [(0, vertex), (2, face)] {
        let w = weights(&g, id);
        assert_eq!(w.elements.len(), counts(&g, bevel)[i]);
        assert!(w.entries().all(|(_, v)| (v - 0.75).abs() < 1e-5));
    }
    let mesh = output(&g, bevel);
    g.attribute_mut(a).unwrap().parts.clear();
    assert!(
        weights(&g, vertex)
            .entries()
            .all(|(_, v)| (v - 1.).abs() < 1e-5)
    );
    assert!(Arc::ptr_eq(&mesh, &output(&g, bevel)));
}

#[test]
fn transfer_fills_keep_existing_edges_and_interpolate_grid_interior() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 2 1 0\nv 2 2 0\nv 1 2 0\nv 0 2 0\nv 0 1 0\nl 1 2 3 4 5 6 7 8 1\n",
    );
    let a = attribute(
        &mut g,
        src,
        Vertex,
        &[(1, 0.5), (2, 1.), (3, 1.), (4, 1.), (5, 0.5)],
    );
    let b = attribute(&mut g, src, Edge, &[(0, 0.6)]);
    let fill = g.add(Kind::Fill(Default::default()), Some(src));
    let read = get(&mut g, fill, b);
    assert_eq!(weights(&g, read).entries().next().unwrap().1, 0.6);
    g.get_mut(fill).unwrap().kind = Kind::GridFill(Default::default());
    let read = get(&mut g, fill, a);
    assert_eq!(weights(&g, read).value(8), 0.5);
}

#[test]
fn transfer_output_can_feed_one_mask_or_save_input_and_undo_the_socket() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = attribute(g, cube, Vertex, &[(0, 0.3)]);
    let b = attribute(g, cube, Face, &[(0, 0.7)]);
    let sub = g.add(subdivide(Method::Simple, 1), Some(cube));
    assert!(g.connect(a, sub, 1));
    assert!(g.connect(b, sub, 1));
    let target = g.add(Kind::PokeFaces(Default::default()), Some(sub));
    g.get_mut(sub).unwrap().position = [0., 160.];
    g.get_mut(target).unwrap().position = [0., 260.];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    let before = h.studio.graph.clone();
    let attr = h.node(sub).right_bottom() - vec2(h.node(sub).width() / 3., 0.);
    h.drag(PointerButton::Primary, attr, h.node(target).center_top());
    let g = &mut h.studio.graph;
    let reader = g.get(target).unwrap().inputs[1].unwrap();
    assert_eq!(g.output(reader).unwrap().1.member, b);
    assert_eq!(g.nodes.len(), before.nodes.len());
    assert_eq!(
        g.modifier_mask(g.get(target).unwrap())
            .unwrap()
            .unwrap()
            .count(),
        4
    );
    assert!(g.validate().is_ok());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    let g = &mut h.studio.graph;
    let save = g.add(Kind::save(Vertex), None);
    g.connect_member(sub, save, 0);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mapped.json");
    assert_eq!(g.save_attribute(save, &path).unwrap(), 7);
    let loaded = g.add(Kind::load(Vertex), Some(sub));
    g.load_attribute(loaded, &path).unwrap();
    assert_eq!(
        g.attribute(loaded).unwrap(),
        g.save_source(save).unwrap().1.as_ref()
    );
}
