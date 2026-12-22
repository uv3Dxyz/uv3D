use super::*;
use crate::tests::filters::attribute;
use Element::{Edge, Face, Vertex};

#[test]
fn vertex_and_edge_creases_blend_independently_and_invalidate_cached_geometry() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let vertex = attribute(&mut g, cube, Vertex, &[(0, 0.5)]);
    let edge = attribute(&mut g, cube, Edge, &[(0, 0.25)]);
    let face = attribute(&mut g, cube, Face, &[(0, 1.)]);
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(cube));
    let smooth = output(&g, sub);
    assert!(!g.connect(edge, sub, 1));
    assert!(!g.connect(vertex, sub, 2));
    assert!(!g.connect(face, sub, 1));
    assert!(!g.connect(face, sub, 2));
    assert!(g.connect(vertex, sub, 1));
    assert!(g.connect(edge, sub, 2));
    assert!(g.connect(face, sub, 3));
    let n = g.get(sub).unwrap();
    assert_eq!(n.input_socket_count(), 4);
    assert_eq!(
        n.links().map(|l| n.input_label(l)).collect::<Vec<_>>(),
        ["Mesh", "Vertex Crease", "Edge Crease", "Attributes"]
    );
    let partial = output(&g, sub);
    assert_eq!(smooth.topology, partial.topology);
    assert!(Vec3::from(partial.positions[0]).abs_diff_eq(Vec3::splat(-7. / 9.), 1e-6));
    assert_eq!(partial.positions[8], [0., -0.8125, -0.8125]);
    assert_eq!(partial.positions[1..8], smooth.positions[1..8]);
    assert!(Arc::ptr_eq(&partial, &output(&g, sub)));
    let full = attribute(&mut g, cube, Edge, &[(0, 1.)]);
    *g.attribute_mut(edge).unwrap() = g.attribute(full).unwrap().clone();
    assert_eq!(output(&g, sub).positions[8], [0., -1., -1.]);
    g.attribute_mut(vertex).unwrap().parts.clear();
    assert_eq!(output(&g, sub).positions[0], smooth.positions[0]);
    g.disconnect(sub, 2);
    assert_eq!(output(&g, sub).positions, smooth.positions);
    g.validate().unwrap();
}

#[test]
fn sharp_chains_round_corners_and_pin_junctions_across_levels() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let mesh = MeshCache::default().update(&g.evaluate_node(cube), None);
    let mut incident: Vec<_> = mesh
        .edges
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.contains(&0).then_some((i as u32, 1.)))
        .collect();
    assert_eq!(incident.len(), 3);
    let junction = attribute(&mut g, cube, Edge, &incident);
    incident.pop();
    let chain = attribute(&mut g, cube, Edge, &incident);
    let pin = attribute(&mut g, cube, Vertex, &[(1, 1.)]);
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(cube));
    assert!(g.connect(chain, sub, 2));
    let p = output(&g, sub).positions[0];
    let mut sorted = p;
    sorted.sort_by(f32::total_cmp);
    assert_eq!(sorted, [-1., -0.75, -0.75]);
    assert!(g.connect(junction, sub, 2));
    assert!(g.connect(pin, sub, 1));
    g.get_mut(sub).unwrap().kind = subdivide(Method::CatmullClark, 3);
    let sharp = output(&g, sub);
    assert_eq!(sharp.positions[0], [-1.; 3]);
    assert_eq!(sharp.positions[1], mesh.vertices[1].position);
    assert_eq!(sharp.positions[8], [0., -1., -1.]);
    assert_eq!(
        sharp
            .positions
            .iter()
            .filter(|p| p[1] == -1. && p[2] == -1.)
            .count(),
        9
    );
    g.get_mut(sub).unwrap().kind = subdivide(Method::Simple, 1);
    let simple = output(&g, sub);
    g.disconnect(sub, 1);
    g.disconnect(sub, 2);
    assert_eq!(output(&g, sub).positions, simple.positions);
    g.validate().unwrap();
}

#[test]
fn crease_stencils_follow_the_geometry_when_transferring_fields() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let mesh = MeshCache::default().update(&g.evaluate_node(cube), None);
    let values: Vec<_> = mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, p)| (i as u32, 0.5 + 0.25 * p.position[2]))
        .collect();
    let z = attribute(&mut g, cube, Vertex, &values);
    let edge = attribute(&mut g, cube, Edge, &[(0, 1.), (1, 0.7), (2, 1.)]);
    let vertex = attribute(&mut g, cube, Vertex, &[(0, 0.8)]);
    let sub = g.add(subdivide(Method::CatmullClark, 3), Some(cube));
    assert!(g.connect(z, sub, 3));
    assert!(g.connect(edge, sub, 3));
    assert!(g.connect(edge, sub, 2));
    assert!(g.connect(vertex, sub, 1));
    let field = g.expose(sub, z).unwrap();
    let scene = g.evaluate_node(sub);
    let result = output(&g, sub);
    let data = g.evaluated_attribute(field).unwrap();
    let weights = &data.parts[&scene.parts[0].key];
    for (i, p) in result.positions.iter().enumerate() {
        assert!((weights.value(i as u32) - (0.5 + 0.25 * p[2])).abs() < 1e-5);
    }
    let edge_field = g.expose(sub, edge).unwrap();
    assert_eq!(g.evaluated_attribute(edge_field).unwrap().count(), 24);
    g.validate().unwrap();
}

#[test]
fn crease_sockets_pick_the_right_group_member_and_ignore_foreign_fields() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let edge = attribute(&mut g, cube, Edge, &[(0, 1.)]);
    let vertex = attribute(&mut g, cube, Vertex, &[(0, 1.)]);
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(edge, join, 1));
    assert!(g.connect(vertex, join, 1));
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(join));
    g.connect_member(join, sub, 1);
    g.connect_member(join, sub, 2);
    let node = g.get(sub).unwrap();
    assert_eq!(g.attribute_domain(node.inputs[1].unwrap()), Some(Vertex));
    assert_eq!(g.attribute_domain(node.inputs[2].unwrap()), Some(Edge));
    let result = output(&g, sub);
    assert_eq!(result.positions[0], [-1.; 3]);
    let original = MeshCache::default().update(&g.evaluate_node(join), None);
    let data = g.subdivision_crease(node, 2).unwrap().unwrap();
    let edge_id = data.parts.values().next().unwrap().elements[0] as usize;
    let [a, b] = original.edges.as_chunks::<2>().0[edge_id];
    let mid = (Vec3::from(original.vertices[a as usize].position)
        + Vec3::from(original.vertices[b as usize].position))
        * 0.5;
    assert_eq!(result.positions[8 + edge_id], mid.to_array());
    assert!(g.connect(vertex, sub, 1));
    assert!(g.subdivision_crease(g.get(sub).unwrap(), 1).is_err());
    assert_ne!(output(&g, sub).positions[0], [-1.; 3]);
    assert_eq!(output(&g, sub).positions[8 + edge_id], mid.to_array());
    g.validate().unwrap();
}

#[test]
fn empty_and_default_weights_and_open_edges_obey_crease_rules() {
    let mut g = Graph::empty();
    let source = imported(&mut g, "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nf 1 2 3 4");
    let empty = attribute(&mut g, source, Vertex, &[]);
    let edge = attribute(&mut g, source, Edge, &[(0, 1.)]);
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(source));
    let smooth = output(&g, sub);
    assert!(g.connect(empty, sub, 1));
    assert!(g.connect(edge, sub, 2));
    assert_eq!(output(&g, sub).positions, smooth.positions);
    let data = g.attribute_mut(empty).unwrap();
    data.data_type = graph::AttributeType::Float;
    data.settings.default_value = graph::Value::Number(0.5);
    assert_eq!(output(&g, sub).positions[0], [0.125, 0.125, 0.]);
    let inv = g.add(Kind::InvertAttribute, Some(edge));
    assert!(g.connect(inv, sub, 2));
    assert_eq!(output(&g, sub).positions[0], [0.125, 0.125, 0.]);
    g.validate().unwrap();
}

#[test]
fn wire_crease_sockets_in_editor_undo_and_reopen_legacy_projects() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let vertex = attribute(g, cube, Vertex, &[(0, 1.)]);
    let edge = attribute(g, cube, Edge, &[(0, 1.)]);
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(cube));
    g.get_mut(vertex).unwrap().position = [-110., 110.];
    g.get_mut(edge).unwrap().position = [110., 110.];
    g.get_mut(sub).unwrap().position = [0., 240.];
    h.studio.selected = vec![sub];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    let rect = h.node(sub);
    for (i, attr) in [vertex, edge].into_iter().enumerate() {
        let socket = rect.left_top() + vec2(rect.width() * (2 + i) as f32 / 5., 0.);
        h.drag(PointerButton::Primary, h.node(attr).center_bottom(), socket);
        assert_eq!(h.studio.graph.get(sub).unwrap().inputs[i + 1], Some(attr));
    }
    h.label("Vertex Crease");
    h.label("Edge Crease");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(
        h.studio.graph.get(sub).unwrap().inputs,
        [Some(cube), Some(vertex), None]
    );
    h.key(Key::Y, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("creases.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    assert_eq!(output(&loaded.graph, sub).positions[8], [0., -1., -1.]);
    let g = &mut loaded.graph;
    assert!(g.connect(vertex, sub, 3));
    g.get_mut(sub).unwrap().inputs.truncate(1);
    g.validate().unwrap();
    g.normalize_after_load();
    assert_eq!(g.get(sub).unwrap().inputs, [Some(cube), None, None]);
    assert_eq!(g.get(sub).unwrap().attributes, [vertex]);
    assert_eq!(output(g, sub).positions[8], [0., -0.75, -0.75]);
}
