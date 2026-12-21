use super::*;
use crate::{
    modeling::{Delete, Fill},
    viewport::Mode,
};
use Element::*;

const QUAD: &str = "v 0 0 0\nv 2 1 0\nv 2 0 0\nv 0 1 0\n";

fn edit(text: &str) -> (Harness, NodeId) {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let src = imported(&mut h.studio.graph, text);
    h.studio.selected = vec![src];
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    (h, src)
}

fn fill(g: &mut Graph, source: NodeId, domain: Element, indices: &[u32]) -> NodeId {
    let entries: Vec<_> = indices.iter().map(|&i| (i, 1.)).collect();
    let mask = filters::attribute(g, source, domain, &entries);
    g.add(Kind::Fill(Default::default()), Some(mask))
}

#[test]
fn shortcut_creates_a_selected_edge_or_face_and_a_reusable_mask() {
    for (text, domain, count, result, totals) in [
        ("v -1 0 0\nv 1 0 0\n", Vertex, 2, Edge, [2, 1, 0]),
        (QUAD, Vertex, 4, Face, [4, 4, 1]),
        (&format!("{QUAD}l 1 3\nl 4 2\n"), Edge, 2, Face, [4, 4, 1]),
        (&format!("{QUAD}l 1 3 2 4 1\n"), Edge, 4, Face, [4, 4, 1]),
    ] {
        let (mut h, src) = edit(text);
        if domain == Edge {
            h.key(Key::Num2, Modifiers::NONE);
        }
        h.key(Key::A, Modifiers::NONE);
        let before = h.studio.graph.clone();
        let camera = h.studio.camera.clone();
        h.key(Key::F, Modifiers::NONE);
        let id = h.studio.selected[0];
        let g = &h.studio.graph;
        assert!(h.studio.camera == camera);
        assert_eq!(g.nodes.len(), 3);
        let node = g.get(id).unwrap();
        assert_eq!(node.kind.name(), "Fill");
        assert!(node.visible && !g.get(src).unwrap().visible);
        assert_eq!(node.inputs[0], Some(src));
        let attr = node.inputs[1].unwrap();
        assert_eq!(g.get(attr).unwrap().inputs, [Some(src)]);
        assert_eq!(g.attribute_domain(attr), Some(domain));
        assert_eq!(g.attribute(attr).unwrap().count(), count);
        assert_eq!(counts(g, id), totals);
        assert_eq!(h.studio.objects.mode(id), Mode::Edit);
        assert_eq!(h.studio.objects.domain(id), result);
        assert_eq!(h.studio.objects.count(), 1);
        let out = output(g, id);
        if result == Face {
            assert!(out.topology.loose.is_empty());
            assert_eq!(out.topology.faces[0].len(), 4);
            assert!(
                !out.topology
                    .edges
                    .iter()
                    .any(|e| e.contains(&0) && e.contains(&1))
            );
        } else {
            assert_eq!(out.topology.loose, [[0, 1]]);
        }
        let after = g.clone();
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.graph, before);
        assert_eq!(h.studio.selected, [src]);
        assert_eq!(h.studio.objects.count(), count);
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.studio.graph, after);
        assert_eq!(h.studio.selected, [id]);
        assert_eq!(h.studio.objects.count(), 1);
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("fill.uv");
        h.studio.save_project(&project).unwrap();
        h.studio.load_project(&project).unwrap();
        h.frame(vec![]);
        assert_eq!(output(&h.studio.graph, id), out);
        assert_eq!(h.studio.objects.count(), 1);
    }
}

#[test]
fn two_loops_include_a_concave_quad_with_an_interior_diagonal() {
    let (mut h, _) = edit(
        "v 0 0 0\nv 0.4 0.7 0\nv 2 2 0\nv 0 2 0\nl 1 2 3 4 1\nv 4 0 0\nv 6 0 0\nv 4 1 0\nl 5 6 7 5\n",
    );
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::F, Modifiers::NONE);
    let id = h.studio.selected[0];
    assert_eq!(counts(&h.studio.graph, id), [7, 7, 2]);
    assert_eq!(h.studio.objects.count(), 2);
    let scene = h.studio.graph.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|v| Vec3::from(mesh.vertices[v as usize].position));
        assert!((b - a).cross(c - a).z > 0.);
    }
}

#[test]
fn f_respects_active_tool_and_pointer_and_does_not_repeat() {
    let (mut h, src) = edit(QUAD);
    h.key(Key::A, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(h.node(src).center())]);
    h.key(Key::F, Modifiers::NONE);
    assert_eq!(h.studio.graph.nodes.len(), 1);
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::G, Modifiers::NONE);
    let f = |pressed| Event::Key {
        key: Key::F,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![f(true)]);
    assert!(h.studio.objects.busy());
    h.key(Key::Escape, Modifiers::NONE);
    // Keep F down across cancellation and let egui classify the repeat.
    h.frame(vec![f(true)]);
    h.frame(vec![f(false)]);
    assert_eq!(h.studio.graph.nodes.len(), 1);
    h.key(Key::Tab, Modifiers::NONE);
    let camera = h.studio.camera.clone();
    h.key(Key::F, Modifiers::NONE);
    assert!(h.studio.camera != camera);
    assert_eq!(h.studio.graph.nodes.len(), 1);
}

#[test]
fn missing_cube_face_matches_neighbors_and_can_flip() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let bottom = filters::attribute(&mut g, cube, Face, &[(0, 1.)]);
    let open = g.add(Kind::Delete(Delete::OnlyFaces), Some(bottom));
    assert_eq!(counts(&g, open), [8, 12, 5]);
    let id = g.add(Kind::Fill(Default::default()), Some(open));
    for flip in [false, true] {
        g.get_mut(id).unwrap().kind = Kind::Fill(Fill { flip });
        assert_eq!(counts(&g, id), [8, 12, 6]);
        let out = output(&g, id);
        let f = out.topology.faces.last().unwrap();
        let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(out.positions[f[i] as usize]));
        assert_eq!((b - a).cross(c - a).z > 0., flip);
    }
}

#[test]
fn concave_edge_chain_closes_in_boundary_order_and_preserves_unrelated_edges() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 1 0.4 0\nv 0 2 0\nv -3 2 0\nl 3 4 5\nl 5 6\nl 3 2 1\n",
    );
    let id = fill(&mut g, src, Edge, &[0, 1, 3, 4]);
    assert_eq!(counts(&g, id), [6, 6, 1]);
    let out = output(&g, id);
    assert_eq!(&out.topology.faces[0][..], &[0, 1, 2, 3, 4]);
    assert_eq!(out.topology.loose, [[4, 5]]);
    assert_eq!(out.topology.triangles, 3);
    let save = g.add(Kind::SaveObj(None), Some(id));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("filled.obj");
    g.save_obj(save, &file).unwrap();
    let saved = fs::read_to_string(file).unwrap();
    assert!(saved.contains("f 1 2 3 4 5\n"));
    assert!(saved.contains("l 5 6\n"));
}

#[test]
fn fill_uses_neighbor_uv_corners_and_updates_after_mask_changes() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nf 1/1 2/2 3/3\nl 3 4\n",
    );
    let id = fill(&mut g, src, Vertex, &[0, 2, 3]);
    let out = output(&g, id);
    assert_eq!(&out.topology.faces[1][..], &[0, 2, 3]);
    assert_eq!(&out.uv_faces[1][..], &[Some(0), Some(2), None]);
    assert_eq!(&out.uv_faces[0][..], &[Some(0), Some(1), Some(2)]);
    let mask = g.get(id).unwrap().inputs[1].unwrap();
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(counts(&g, id), [4, 4, 1]);
    let mask = filters::attribute(&mut g, src, Vertex, &[(0, 1.), (3, 1.)]);
    assert!(g.connect(mask, id, 1));
    assert_eq!(counts(&g, id), [4, 5, 1]);
    assert_eq!(output(&g, id).topology.loose, [[2, 3], [0, 3]]);
}

#[test]
fn shortcut_rejects_bad_selections_without_mutating_the_graph_or_camera() {
    for text in [
        "v 0 0 0\nv 1 0 0\nl 1 2\n",
        "v 0 0 0\nv 1 0 0\nv 2 0 0\n",
        &format!("{QUAD}f 1 3 2 4\n"),
        &format!("{QUAD}l 1 2 3 4\n"),
        &format!("{QUAD}l 1 3 2 4 1\nl 1 2\n"),
    ] {
        let (mut h, src) = edit(text);
        let graph = h.studio.graph.clone();
        let camera = h.studio.camera.clone();
        h.key(Key::F, Modifiers::NONE);
        h.key(Key::A, Modifiers::NONE);
        let count = h.studio.objects.count();
        h.key(Key::F, Modifiers::NONE);
        assert_eq!(h.studio.selected, [src]);
        assert_eq!(h.studio.graph, graph);
        assert_eq!(h.studio.objects.count(), count);
        assert!(h.studio.camera == camera);
    }
}

#[test]
fn fill_connects_transformed_join_inputs_using_original_edge_or_vertex_masks() {
    for domain in [Vertex, Edge] {
        let mut h = Harness::new(vec2(1440., 920.));
        let mut g = Graph::empty();
        let source = if domain == Vertex {
            "v 0 0 0\n"
        } else {
            "v 0 0 0\nv 1 0 0\nl 1 2\n"
        };
        imported(&mut g, source);
        let b = imported(&mut g, source);
        g.add_transform(
            b,
            Transform {
                translation: [0., 2., 0.],
                ..Default::default()
            },
            None,
        );
        let join = g.add(Kind::JoinMesh, None);
        h.studio.graph = g;
        h.studio.selected = vec![join];
        h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
        h.key(Key::Tab, Modifiers::NONE);
        if domain == Edge {
            h.key(Key::Num2, Modifiers::NONE);
        }
        h.key(Key::A, Modifiers::NONE);
        h.key(Key::F, Modifiers::NONE);
        let id = h.studio.selected[0];
        let g = &h.studio.graph;
        assert_eq!(g.evaluate_node(id).parts.len(), 1);
        let mask = g.get(id).unwrap().inputs[1].unwrap();
        assert_eq!(g.attribute_domain(mask), Some(domain));
        assert_eq!(g.attribute(mask).unwrap().parts.len(), 2);
        assert!(output(g, id).positions.contains(&[0., 2., 0.]));
        assert_eq!(
            counts(g, id),
            if domain == Edge { [4, 4, 1] } else { [2, 1, 0] }
        );
        g.validate().unwrap();
    }
}
