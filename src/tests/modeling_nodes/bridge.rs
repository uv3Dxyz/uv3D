use super::*;
use crate::{modeling::BridgeEdgeLoops, viewport::Mode};
use Element::*;

// Different first corners and opposite winding on the two wire loops.
const RINGS: &str = "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\n\
    v 1 1 3\nv -1 1 3\nv -1 -1 3\nv 1 -1 3\nl 1 2 3 4 1\nl 5 8 7 6 5\n";

fn bridge(cuts: u32, twist: i32) -> Kind {
    Kind::BridgeEdgeLoops(BridgeEdgeLoops { cuts, twist })
}

#[test]
fn edge_menu_captures_edges_selects_the_strip_and_undoes_both_nodes() {
    let (mut h, src) = edit_edges(RINGS);
    let initial = h.studio.graph.clone();
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::E, Modifiers::CTRL);
    assert!(h.studio.objects.menu_open());
    h.label("Edge");
    h.label("Bridge Edge Loops");
    assert_eq!(h.studio.graph, initial);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    h.key(Key::E, Modifiers::CTRL);
    h.click(h.label("Bridge Edge Loops"));
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let g = &h.studio.graph;
    assert_eq!(g.nodes.len(), 3);
    let n = g.get(id).unwrap();
    assert_eq!(n.kind, bridge(0, 0));
    assert_eq!(n.inputs[0], Some(src));
    assert!(n.visible && !g.get(src).unwrap().visible);
    let mask = n.inputs[1].unwrap();
    assert_eq!(g.get(mask).unwrap().inputs, [Some(src)]);
    assert_eq!(g.attribute_domain(mask), Some(Edge));
    assert_eq!(g.attribute(mask).unwrap().count(), 8);
    assert_eq!(counts(g, id), [8, 12, 4]);
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert_eq!(h.studio.objects.domain(id), Face);
    assert_eq!(h.studio.objects.count(), 4);
    let result = g.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, initial);
    assert_eq!(h.studio.selected, [src]);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(h.studio.graph, result);
    assert_eq!(h.studio.objects.count(), 4);
}

#[test]
fn parameters_update_the_selected_faces_and_round_trip_with_the_project() {
    let (mut h, _) = edit_edges(RINGS);
    h.key(Key::E, Modifiers::CTRL);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    for (name, value) in [("Number of Cuts", "2"), ("Twist", "-1")] {
        h.click(pos2(1280., h.label(name).y));
        h.frame(vec![Event::Text(value.to_owned())]);
        h.key(Key::Enter, Modifiers::NONE);
    }
    assert_eq!(h.studio.graph.get(id).unwrap().kind, bridge(2, -1));
    assert_eq!(counts(&h.studio.graph, id), [16, 28, 12]);
    assert_eq!(h.studio.objects.count(), 12);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, bridge(2, 0));
    assert_eq!(h.studio.objects.count(), 12);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, bridge(2, -1));
    assert_eq!(h.studio.objects.count(), 12);
    let data = output(&h.studio.graph, id);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bridge.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(output(&h.studio.graph, id), data);
    assert_eq!(h.studio.objects.count(), 12);
    h.frame(vec![Event::PointerMoved(h.label("Twist"))]);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, bridge(2, 0));
}

#[test]
fn alignment_is_geometric_and_signed_twist_rotates_correspondence() {
    let mut g = Graph::empty();
    let src = imported(&mut g, RINGS);
    let id = g.add(bridge(0, 0), Some(src));
    for (twist, target) in [(0, 6), (1, 7), (-1, 5), (5, 7), (-5, 5)] {
        g.get_mut(id).unwrap().kind = bridge(0, twist);
        let out = output(&g, id);
        assert!(out.topology.loose.is_empty());
        assert!(out.topology.faces.iter().all(|f| f.len() == 4));
        let ends: Vec<_> = out
            .topology
            .edges
            .iter()
            .filter(|e| e.contains(&0))
            .flatten()
            .copied()
            .filter(|&v| v >= 4)
            .collect();
        assert_eq!(ends, [target]);
        assert!(Arc::ptr_eq(&out, &output(&g, id)));
    }
    for twist in [0, 2] {
        g.get_mut(id).unwrap().kind = bridge(1, twist);
        let data = output(&g, id);
        assert_eq!(counts(&g, id), [12, 20, 8]);
        for i in 0..4 {
            let [x, y, z] = data.positions[8 + i];
            assert_eq!(z, 1.5);
            assert_eq!([x, y], data.positions[(i + twist as usize / 2) % 4][..2]);
        }
    }
}

#[test]
fn open_and_unequal_chains_preserve_the_mask_and_only_use_triangles_at_transitions() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 4 0 0\nv 4 1 0\nl 1 2 3\nl 4 5\nl 6 7\n",
    );
    let mask = filters::attribute(&mut g, src, Edge, &[(0, 1.), (1, 1.), (2, 1.)]);
    let id = g.add(bridge(1, 0), Some(mask));
    let out = output(&g, id);
    assert_eq!(counts(&g, id), [10, 12, 4]);
    assert_eq!(out.topology.loose, [[5, 6]]);
    assert_eq!(
        out.topology.faces.iter().filter(|f| f.len() == 3).count(),
        1
    );
    assert_eq!(
        &out.positions[7..],
        &[[0., 1., 0.], [1.5, 1., 0.], [2., 1., 0.]]
    );
    g.get_mut(id).unwrap().kind = bridge(1, -3);
    assert_eq!(output(&g, id), out);
    let wrong = filters::attribute(&mut g, src, Vertex, &[(0, 1.)]);
    assert!(!g.connect(wrong, id, 1));
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(counts(&g, id), [7, 4, 0]);
}

#[test]
fn joined_caps_use_transformed_positions_consistent_normals_and_a_uv_strip() {
    let mut g = Graph::empty();
    let square = "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 4/4 3/3 2/2\n";
    imported(&mut g, square);
    let other = imported(&mut g, square);
    let t = g.add_transform(
        other,
        Transform {
            scale: [-1., 1., 1.],
            translation: [0., 0., 4.],
            ..Default::default()
        },
        None,
    );
    let join = g.add(Kind::JoinMesh, None);
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = g;
    h.studio.selected = vec![join];
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::E, Modifiers::CTRL);
    h.key(Key::Num1, Modifiers::NONE);
    let id = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let attr = g.get(id).unwrap().inputs[1].unwrap();
    assert_eq!(g.attribute_domain(attr), Some(Edge));
    assert_eq!(g.attribute(attr).unwrap().parts.len(), 2);
    g.get_mut(id).unwrap().kind = bridge(1, 0);
    assert_eq!(g.evaluate_node(id).parts.len(), 1);
    assert_eq!(counts(g, id), [12, 20, 10]);
    let out = output(g, id);
    assert_eq!(out.uv_faces.len(), 10);
    assert_eq!(out.uv.len(), 8 + 3 * 5);
    assert!(out.uv_faces.iter().flatten().all(Option::is_some));
    assert_eq!(&out.uv_faces[0][..], &[Some(0), Some(3), Some(2), Some(1)]);
    assert!(out.positions[8..].iter().all(|p| p[2] == 2.));
    for f in &out.topology.faces[2..] {
        let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(out.positions[f[i] as usize]));
        assert!((b - a).cross(c - a).dot(a) > 0.);
    }
    let Kind::Transform(t) = &mut g.get_mut(t).unwrap().kind else {
        unreachable!()
    };
    t.translation[2] = 6.;
    assert!(output(g, id).positions[8..].iter().all(|p| p[2] == 3.));
    g.validate().unwrap();
}

#[test]
fn unmasked_bridge_orders_a_stack_and_keeps_closed_parts_independent() {
    let mut g = Graph::empty();
    for z in [4, 0, 2] {
        imported(
            &mut g,
            &format!("v 0 0 {z}\nv 1 0 {z}\nv 0 1 {z}\nl 1 2 3 1\n"),
        );
    }
    let solid = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 2 3 4\nf 3 1 4\n",
    );
    let join = g.add(Kind::JoinMesh, None);
    let id = g.add(bridge(1, 0), Some(join));
    let scene = g.evaluate_node(id);
    assert_eq!(scene.parts.len(), 2);
    assert_eq!(scene.parts[1].key.source, solid);
    let out = output(&g, id);
    assert_eq!(out.topology.faces.len(), 12);
    assert!(out.positions[9..12].iter().all(|p| p[2] == 1.));
    assert!(out.positions[12..15].iter().all(|p| p[2] == 3.));
}

#[test]
fn closed_loops_with_different_counts_join_without_seam_duplicates() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v -1 -1 0\nv 1 -1 0\nv 0 1 0\nv -1 -1 3\nv 1 -1 3\nv 1 1 3\nv -1 1 3\nl 1 2 3 1\nl 4 5 6 7 4\n",
    );
    let id = g.add(bridge(2, -1), Some(src));
    let out = output(&g, id);
    assert_eq!(counts(&g, id), [15, 27, 12]);
    assert_eq!(
        out.topology.faces.iter().filter(|f| f.len() == 3).count(),
        1
    );
    // Only the two original rings should be open. Each other edge must
    // occur once per direction on the two adjacent bridge faces.
    for &[a, b] in &out.topology.edges {
        let directed_count = |u, v| {
            out.topology
                .faces
                .iter()
                .filter(|f| {
                    f.iter()
                        .enumerate()
                        .any(|(i, &p)| p == u && f[(i + 1) % f.len()] == v)
                })
                .count()
        };
        let (forward, backward) = (directed_count(a, b), directed_count(b, a));
        if a < 7 && b < 7 {
            assert_eq!(forward + backward, 1);
        } else {
            assert_eq!((forward, backward), (1, 1));
        }
    }
}

#[test]
fn invalid_bridge_requests_preserve_graph_and_original_selection() {
    for text in [
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nl 1 2 3 1\n",
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nl 1 2 3\nl 2 4\n",
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 2 0 0\nl 1 2 3 1\nl 4 5\n",
        "v 0 0 0\nv 1 0 0\nv 0 0 0\nv 1 0 0\nl 1 2\nl 3 4\n",
    ] {
        let (mut h, id) = edit_edges(text);
        let count = h.studio.objects.count();
        let before = h.studio.graph.clone();
        h.key(Key::E, Modifiers::CTRL);
        h.key(Key::Enter, Modifiers::NONE);
        assert!(!h.studio.objects.busy());
        assert_eq!(h.studio.selected, [id]);
        assert_eq!(h.studio.graph, before);
        assert_eq!(h.studio.objects.count(), count);
    }
}
