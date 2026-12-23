use super::*;
use crate::{
    modeling::{Delete, Dissolve, DissolveMode, Merge, MergeMode},
    viewport::Mode,
};
use Element::*;

fn cube_mask(domain: Element, selected: &[u32]) -> (Graph, NodeId, NodeId) {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let entries: Vec<_> = selected.iter().map(|&v| (v, 1.)).collect();
    let mask = filters::attribute(&mut g, cube, domain, &entries);
    (g, cube, mask)
}

#[test]
fn edit_menus_capture_the_original_domain_and_undo_both_nodes() {
    for (key, choice, domain, point, expected) in [
        (Key::X, "Faces", Face, pos2(415., 500.), "Delete"),
        (Key::X, "Dissolve Edges", Edge, pos2(433., 426.), "Dissolve"),
        (Key::M, "At Center", Face, pos2(415., 500.), "Merge"),
    ] {
        let mut h = transforms::cube();
        let start = h.studio.graph.clone();
        let cube = h.studio.selected[0];
        h.key(key, Modifiers::NONE);
        assert!(!h.studio.objects.busy());
        h.key(Key::Tab, Modifiers::NONE);
        h.key(
            if domain == Face { Key::Num3 } else { Key::Num2 },
            Modifiers::NONE,
        );
        h.click(point);
        h.key(key, Modifiers::NONE);
        assert!(h.studio.objects.busy());
        assert_eq!(h.studio.graph, start);
        h.click(h.label(choice));
        h.frame(vec![]);
        assert!(!h.studio.objects.busy());
        let id = h.studio.selected[0];
        let g = &h.studio.graph;
        assert_eq!(g.nodes.len(), 3);
        let n = g.get(id).unwrap();
        assert_eq!(n.kind.name(), expected);
        assert_eq!(n.inputs[0], Some(cube));
        assert!(n.visible && !g.get(cube).unwrap().visible);
        let mask = n.inputs[1].unwrap();
        assert_eq!(g.get(mask).unwrap().inputs, [Some(cube)]);
        assert_eq!(g.attribute_domain(mask), Some(domain));
        assert_eq!(g.attribute(mask).unwrap().count(), 1);
        assert_eq!(h.studio.objects.mode(id), Mode::Edit);
        assert_eq!(g.models.error(id, 0), None);
        let data = output(g, id);
        match expected {
            "Delete" => {
                assert_eq!(counts(g, id), [8, 12, 5]);
                assert_eq!(h.studio.objects.count(), 0);
            }
            "Merge" => {
                assert_eq!(counts(g, id), [5, 8, 5]);
                assert_eq!(h.studio.objects.count(), 1);
                assert_eq!(h.studio.objects.domain(id), Vertex);
            }
            _ => {
                assert!(
                    !data
                        .topology
                        .edges
                        .iter()
                        .any(|e| e == &[4, 5] || e == &[5, 4])
                );
                assert!(h.studio.objects.count() > 0);
            }
        }
        let after = g.clone();
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.graph, start);
        assert_eq!(h.studio.selected, [cube]);
        assert_eq!(h.studio.objects.count(), 1);
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.studio.selected, [id]);
        assert_eq!(h.studio.graph, after);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.uv");
        h.studio.save_project(&path).unwrap();
        h.studio.load_project(&path).unwrap();
        assert_eq!(output(&h.studio.graph, id), data);
        assert_eq!(h.studio.graph, after);
    }
}

#[test]
fn modal_menus_cancel_and_never_delete_without_a_selection() {
    let mut h = transforms::cube();
    let start = h.studio.graph.clone();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    h.label("Select elements first");
    h.click(h.label("Vertices"));
    assert!(!h.studio.objects.busy());
    h.click(pos2(294., 420.));
    for (key, cancel) in [(Key::X, 0), (Key::M, 1), (Key::X, 2)] {
        h.key(key, Modifiers::NONE);
        assert!(h.studio.objects.busy());
        match cancel {
            0 => h.key(Key::Escape, Modifiers::NONE),
            1 => h.drag(PointerButton::Secondary, pos2(350., 450.), pos2(350., 450.)),
            _ => h.click(pos2(140., 180.)),
        }
        assert!(!h.studio.objects.busy());
        assert_eq!(h.studio.objects.count(), 1);
        assert_eq!(h.studio.graph, start);
    }
    h.key(Key::X, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    let id = h.studio.selected[0];
    assert_eq!(counts(&h.studio.graph, id), [7, 9, 3]);
    assert_eq!(h.studio.objects.domain(id), Vertex);
}

#[test]
fn menu_key_choices_can_delete_everything_and_undo_after_framing() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    h.key(Key::Num1, Modifiers::NONE);
    let id = h.studio.selected[0];
    assert_eq!(counts(&h.studio.graph, id), [0, 0, 0]);
    h.key(Key::F, Modifiers::NONE);
    h.studio.camera.validate().unwrap();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, [cube]);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::M, Modifiers::NONE);
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    let merged = h.studio.selected[0];
    assert!(
        matches!(&h.studio.graph.get(merged).unwrap().kind,Kind::Merge(m) if m.mode==MergeMode::Cursor)
    );
    assert_eq!(counts(&h.studio.graph, merged), [1, 0, 0]);
    assert_eq!(h.studio.objects.count(), 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("point.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.objects.count(), 1);
}

#[test]
fn edit_menu_does_not_intercept_a_transform_or_painting() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    h.key(Key::G, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    assert!(!h.studio.objects.menu_open());
    h.key(Key::Escape, Modifiers::NONE);
    let attr = h.add("Vertex Attribute");
    h.click(h.label("Paint Mode"));
    h.frame(vec![Event::PointerMoved(pos2(415., 500.))]);
    for key in [Key::M, Key::X] {
        h.key(key, Modifiers::NONE);
        assert!(!h.studio.objects.menu_open());
        assert_eq!(h.studio.objects.mode(attr), Mode::Paint);
    }
}

#[test]
fn merge_menu_remembers_click_order_and_captures_the_cursor() {
    for (choice, p) in [
        ("At First", [1., -1., 1.]),
        ("At Last", [-1., -1., 1.]),
        ("At Center", [0., -1., 1.]),
        ("At Cursor", [2., 3., 4.]),
    ] {
        let mut h = transforms::cube();
        h.studio.objects.settings.cursor = Vec3::new(2., 3., 4.);
        h.key(Key::Tab, Modifiers::NONE);
        h.click(pos2(581., 432.));
        h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
        h.click(pos2(294., 420.));
        h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        h.key(Key::M, Modifiers::NONE);
        h.click(h.label(choice));
        h.studio.objects.settings.cursor = Vec3::ZERO;
        let id = h.studio.selected[0];
        let g = &h.studio.graph;
        let mask = g.get(id).unwrap().inputs[1].unwrap();
        assert_eq!(g.attribute(mask).unwrap().count(), 2);
        assert_eq!(counts(g, id), [7, 11, 6]);
        assert_eq!(output(g, id).positions[4], p);
    }
}

#[test]
fn delete_modes_preserve_wires_and_handle_wholly_empty_results() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 5 5 5\nf 1 2 3 4\n",
    );
    let mask = filters::attribute(&mut g, src, Face, &[(0, 1.)]);
    let op = g.add(Kind::Delete(Delete::Auto), Some(mask));
    for (mode, expected) in [
        (Delete::Auto, [1, 0, 0]),
        (Delete::OnlyFaces, [5, 4, 0]),
        (Delete::OnlyEdgesAndFaces, [5, 0, 0]),
        (Delete::Edges, [1, 0, 0]),
        (Delete::Vertices, [1, 0, 0]),
    ] {
        g.get_mut(op).unwrap().kind = Kind::Delete(mode);
        assert_eq!(counts(&g, op), expected);
        assert_eq!(*output(&g, op).positions.last().unwrap(), [5.; 3]);
    }
    g.disconnect(op, 1);
    assert_eq!(counts(&g, op), [0, 0, 0]);
    let scene = g.evaluate();
    assert_eq!(
        scene.bounds(&MeshCache::default().update(&scene, None)),
        None
    );
    let sub = g.add(Kind::Subdivision(Default::default()), Some(op));
    assert_eq!(counts(&g, sub), [0, 0, 0]);
    let (mut g, _, mask) = cube_mask(Edge, &[0]);
    let op = g.add(Kind::Delete(Delete::Edges), Some(mask));
    assert_eq!(counts(&g, op), [8, 11, 4]);
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(counts(&g, op), [8, 12, 6]);
}

#[test]
fn dissolve_shared_sides_and_coplanar_faces_preserves_corner_uvs() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    );
    for (mode, domain, values) in [
        (DissolveMode::Edges, Edge, vec![(2, 1.)]),
        (DissolveMode::Faces, Face, vec![(0, 1.), (1, 1.)]),
        (DissolveMode::Limited, Vertex, vec![(0, 1.), (2, 1.)]),
    ] {
        let mask = filters::attribute(&mut g, src, domain, &values);
        let op = g.add(
            Kind::Dissolve(Dissolve {
                mode,
                ..Default::default()
            }),
            Some(mask),
        );
        assert_eq!(counts(&g, op), [4, 4, 1]);
        let mesh = output(&g, op);
        assert!(
            mesh.uv_faces[0]
                .iter()
                .copied()
                .eq(mesh.topology.faces[0].iter().copied().map(Some))
        );
    }
    let (mut g, _, mask) = cube_mask(Edge, &[0]);
    let op = g.add(
        Kind::Dissolve(Dissolve {
            mode: DissolveMode::Limited,
            ..Default::default()
        }),
        Some(mask),
    );
    assert_eq!(counts(&g, op), [8, 12, 6]);
    assert!(output(&g, op).topology.edges.contains(&[1, 0]));
}

#[test]
fn dissolving_interior_vertices_and_loops_restores_the_boundary() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv .5 .5 0\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\n",
    );
    let mask = filters::attribute(&mut g, src, Vertex, &[(4, 1.)]);
    let op = g.add(Kind::Dissolve(Default::default()), Some(mask));
    assert_eq!(counts(&g, op), [4, 4, 1]);
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let cut = g.add(loop_cut(1, 0.), Some(cube));
    let cut_data = output(&g, cut);
    let ring: Vec<_> = cut_data
        .topology
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e[0] >= 8 && e[1] >= 8)
        .map(|(i, _)| (i as u32, 1.))
        .collect();
    assert_eq!(ring.len(), 4);
    let mask = filters::attribute(&mut g, cut, Edge, &ring);
    let op = g.add(Kind::Dissolve(Default::default()), Some(mask));
    assert_eq!(counts(&g, op), [8, 12, 6]);
    // A scaled loop is no longer collinear with the original cube edges.
    let vertices = filters::attribute(&mut g, cut, Vertex, &[(8, 1.), (9, 1.), (10, 1.), (11, 1.)]);
    let scaled = g.add(
        Kind::Transform(Transform {
            scale: [0.6; 3],
            ..Default::default()
        }),
        Some(vertices),
    );
    let curved = filters::attribute(&mut g, scaled, Edge, &ring);
    let loops = g.add(
        Kind::Dissolve(Dissolve {
            mode: DissolveMode::Loops,
            ..Default::default()
        }),
        Some(curved),
    );
    assert_eq!(counts(&g, loops), [8, 12, 6]);
}

#[test]
fn distance_and_collapse_affect_only_selected_groups() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v -0.02 0 0\nv 0.02 0 0\nv 1 0 0\nv 1 0 0\nv 0 0 0\nl 1 2 3 4 5\n",
    );
    let mask = filters::attribute(&mut g, src, Vertex, &[(0, 1.), (1, 1.), (2, 1.), (3, 1.)]);
    let op = g.add(
        Kind::Merge(Merge {
            mode: MergeMode::Distance,
            distance: 0.,
            ..Default::default()
        }),
        Some(mask),
    );
    assert_eq!(counts(&g, op), [4, 3, 0]);
    g.get_mut(op).unwrap().kind = Kind::Merge(Merge {
        mode: MergeMode::Distance,
        distance: 0.05,
        ..Default::default()
    });
    assert_eq!(counts(&g, op), [3, 2, 0]);
    assert_eq!(output(&g, op).positions[2], [0.; 3]);
    let edges = filters::attribute(&mut g, src, Edge, &[(0, 1.), (2, 1.)]);
    assert!(g.connect(edges, op, 1));
    g.get_mut(op).unwrap().kind = Kind::Merge(Merge {
        mode: MergeMode::Collapse,
        ..Default::default()
    });
    assert_eq!(counts(&g, op), [3, 2, 0]);
    assert_eq!(output(&g, op).positions[0], [0.; 3]);
    let op = g.add(Kind::Merge(Default::default()), Some(src));
    assert_eq!(counts(&g, op), [1, 0, 0]);
    let mask = filters::attribute(&mut g, op, Vertex, &[(0, 1.)]);
    assert_eq!(g.attribute(mask).unwrap().count(), 1);
    g.validate().unwrap();
}

#[test]
fn cursor_merge_tracks_upstream_matrices_and_keeps_joined_parts_separate() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let t = g.add_transform(cube, Transform::default(), None);
    let op = g.add(
        Kind::Merge(Merge {
            mode: MergeMode::Cursor,
            cursor: [3., 4., 5.],
            ..Default::default()
        }),
        Some(t),
    );
    assert_eq!(output(&g, op).positions, [[3., 4., 5.]]);
    g.get_mut(t).unwrap().kind = Kind::Transform(Transform {
        translation: [2., 1., 0.],
        ..Default::default()
    });
    assert_eq!(output(&g, op).positions, [[1., 3., 5.]]);
    g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, None);
    let mask = filters::attribute(&mut g, join, Vertex, &[(0, 1.), (1, 1.)]);
    let merged = g.add(Kind::Merge(Default::default()), Some(mask));
    assert_eq!(counts(&g, merged)[0], 8);
}

#[test]
fn new_nodes_are_searchable_and_connect_to_attributes() {
    for name in [
        "Delete",
        "Dissolve",
        "Merge",
        "Fill",
        "Grid Fill",
        "Bridge Edge Loops",
    ] {
        let mut h = transforms::cube();
        let attr = h.add("Edge Attribute");
        h.tab_search(pos2(1280., 370.), name);
        h.key(Key::Enter, Modifiers::NONE);
        h.click(pos2(1200., 340.));
        let id = h.studio.selected[0];
        let node = h.studio.graph.get(id).unwrap();
        assert_eq!(node.kind.name(), name);
        assert_eq!(node.inputs[1], Some(attr));
        h.studio.graph.validate().unwrap();
    }
}
