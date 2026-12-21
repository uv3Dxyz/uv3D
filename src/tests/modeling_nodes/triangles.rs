use super::*;
use crate::{
    modeling::{NgonMethod, QuadMethod, TriangulateFaces, TrisToQuads},
    viewport::Mode,
};
use Element::*;

fn split() -> Kind {
    Kind::TriangulateFaces(Default::default())
}

fn join() -> Kind {
    Kind::TrisToQuads(Default::default())
}

fn check_mask(h: &Harness, source: NodeId, kind: Kind, count: usize) -> NodeId {
    let id = h.studio.selected[0];
    let g = &h.studio.graph;
    let node = g.get(id).unwrap();
    assert_eq!(node.kind, kind);
    assert_eq!(node.inputs[0], Some(source));
    assert!(node.visible && !g.get(source).unwrap().visible);
    let attr = node.inputs[1].unwrap();
    assert_eq!(g.get(attr).unwrap().inputs, [Some(source)]);
    assert_eq!(g.attribute_domain(attr), Some(Face));
    assert_eq!(g.attribute(attr).unwrap().count(), count);
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert_eq!(h.studio.objects.domain(id), Face);
    id
}

#[test]
fn shortcuts_keep_one_face_selected_through_conversion_undo_and_save() {
    let mut h = transforms::cube();
    let before = h.studio.graph.clone();
    let cube = h.studio.selected[0];
    h.key(Key::T, Modifiers::CTRL);
    h.key(Key::J, Modifiers::ALT);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::T, Modifiers::CTRL);
    assert_eq!(h.studio.graph, before);
    h.click(pos2(415., 500.));
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::T, Modifiers::CTRL);
    let split_id = check_mask(&h, cube, split(), 1);
    assert_eq!(h.studio.objects.count(), 2);
    assert_eq!(counts(&h.studio.graph, split_id), [8, 13, 7]);
    h.label("Quad Method");
    let middle = h.studio.graph.clone();
    h.key(Key::J, Modifiers::ALT);
    let joined = check_mask(&h, split_id, join(), 2);
    assert_eq!(counts(&h.studio.graph, joined), [8, 12, 6]);
    assert_eq!(h.studio.objects.count(), 1);
    h.label("Compare UVs");
    let after = h.studio.graph.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, middle);
    assert_eq!(h.studio.objects.count(), 2);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Y, Modifiers::COMMAND);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("converted.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.graph, after);
    assert_eq!(h.studio.objects.count(), 1);
    assert_eq!(counts(&h.studio.graph, joined), [8, 12, 6]);
}

#[test]
fn face_menu_converts_the_whole_cube_and_tab_finds_both_nodes() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::F, Modifiers::CTRL);
    h.label("Ctrl+T");
    h.label("Alt+J");
    h.click(h.label("Triangulate Faces"));
    h.frame(vec![]);
    let split_id = check_mask(&h, cube, split(), 6);
    assert_eq!(counts(&h.studio.graph, split_id), [8, 18, 12]);
    assert_eq!(h.studio.objects.count(), 12);
    h.key(Key::F, Modifiers::CTRL);
    h.click(h.label("Tris to Quads"));
    h.frame(vec![]);
    let joined = check_mask(&h, split_id, join(), 12);
    assert_eq!(counts(&h.studio.graph, joined), [8, 12, 6]);
    assert_eq!(h.studio.objects.count(), 6);
    for kind in [split(), join()] {
        let mut h = transforms::cube();
        let mask = h.add("Face Attribute");
        h.tab_search(pos2(1280., 370.), kind.name());
        h.key(Key::Enter, Modifiers::NONE);
        h.click(pos2(1200., 340.));
        let n = h.studio.graph.get(h.studio.selected[0]).unwrap();
        assert_eq!(n.kind, kind);
        assert_eq!(n.inputs[1], Some(mask));
    }
}

#[test]
fn incomplete_edge_selection_is_ignored_and_ctrl_t_keeps_the_selection_tool() {
    let mut h = transforms::cube();
    let id = h.studio.selected[0];
    let scene = h.studio.graph.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let mut selected = Attribute {
        domain: Edge,
        ..Default::default()
    };
    // Two opposite edges contain all four vertices of the bottom face.
    let key = scene.parts[0].key.clone();
    selected.write(
        &scene,
        &mesh,
        id,
        [(key.clone(), [(0, 1.), (5, 1.)].into())].into(),
    );
    h.studio.objects.show_selection(id, &selected);
    h.frame(vec![]);
    let before = h.studio.graph.clone();
    h.key(Key::T, Modifiers::CTRL);
    assert_eq!(h.studio.graph, before);
    selected.write(&scene, &mesh, id, [(key, [(1, 1.), (3, 1.)].into())].into());
    h.studio.objects.show_selection(id, &selected);
    let tool = h.studio.objects.selection;
    // Releasing Ctrl in the same frame leaves no global modifier held.
    h.frame(vec![Event::Key {
        key: Key::T,
        physical_key: Some(Key::T),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL,
    }]);
    assert!(h.studio.objects.selection == tool);
    check_mask(&h, id, split(), 1);
}

#[test]
fn adjusting_join_limits_and_resetting_the_node_refreshes_selected_faces() {
    let (mut h, src) = edit_edges("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 1\nf 1 2 3\nf 1 3 4\n");
    h.key(Key::J, Modifiers::ALT);
    let joined = check_mask(&h, src, join(), 2);
    assert_eq!(h.studio.objects.count(), 2);
    h.click(pos2(1280., h.label("Face Angle").y));
    h.frame(vec![Event::Text("60".to_owned())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert_eq!(counts(&h.studio.graph, joined), [4, 4, 1]);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.objects.count(), 2);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.objects.count(), 1);
    h.click(pos2(1417., h.label("Node Properties").y));
    assert_eq!(h.studio.graph.get(joined).unwrap().kind, join());
    assert_eq!(h.studio.objects.count(), 2);
}

#[test]
fn diagonal_methods_preserve_winding_uvs_and_ignore_unselected_neighbors() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 3 1 0\nv 0 1 0\nv 0 2 0\nv 3 2 0\nv 0 3 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\nf 4 3 6 5\nl 5 7\n",
    );
    let original = output(&g, src);
    let mask = filters::attribute(&mut g, src, Face, &[(0, 1.)]);
    let id = g.add(split(), Some(mask));
    let back = g.add(
        Kind::TrisToQuads(TrisToQuads {
            shape_angle: 60.,
            ..Default::default()
        }),
        Some(id),
    );
    for (method, diagonal) in [
        (QuadMethod::Beauty, [1, 3]),
        (QuadMethod::Fixed, [0, 2]),
        (QuadMethod::FixedAlternate, [1, 3]),
        (QuadMethod::Shortest, [1, 3]),
        (QuadMethod::Longest, [0, 2]),
    ] {
        g.get_mut(id).unwrap().kind = Kind::TriangulateFaces(TriangulateFaces {
            quad_method: method,
            ..Default::default()
        });
        let data = output(&g, id);
        assert!(Arc::ptr_eq(&data, &output(&g, id)));
        assert_eq!(data.positions, original.positions);
        assert_eq!(data.topology.loose, original.topology.loose);
        assert_eq!(data.topology.faces.len(), 3);
        assert_eq!(data.topology.faces[2], original.topology.faces[1]);
        assert_eq!(data.uv_faces[2], original.uv_faces[1]);
        for tri in &data.topology.faces[..2] {
            assert!(diagonal.iter().all(|v| tri.contains(v)));
        }
        let restored = output(&g, back);
        assert_eq!(restored.topology.faces.len(), 2);
        for m in [&data, &restored] {
            for (f, uv) in m
                .topology
                .faces
                .iter()
                .zip(&m.uv_faces)
                .take(m.topology.faces.len() - 1)
            {
                let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(m.positions[f[i] as usize]));
                assert!((b - a).cross(c - a).z > 0.);
                for (i, &v) in f.iter().enumerate() {
                    assert_eq!(uv[i], Some(v));
                }
            }
        }
    }
}

#[test]
fn concave_polygons_choose_interior_diagonals_and_preserve_every_corner() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 3 0 0\nv 3 1 0\nv 1 1 0\nv 1 3 0\nv 0 3 0\nvt 0 0\nvt 1 0\nvt 1 .3\nvt .3 .3\nvt .3 1\nvt 0 1\nf 1/1 2/2 3/3 4/4 5/5 6/6\n",
    );
    let id = g.add(split(), Some(src));
    for ngon_method in [NgonMethod::Clip, NgonMethod::Beauty] {
        g.get_mut(id).unwrap().kind = Kind::TriangulateFaces(TriangulateFaces {
            ngon_method,
            ..Default::default()
        });
        let data = output(&g, id);
        assert_eq!(counts(&g, id), [6, 9, 4]);
        let mut area = 0.;
        for (f, uv) in data.topology.faces.iter().zip(&data.uv_faces) {
            assert_eq!(f.len(), 3);
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(data.positions[f[i] as usize]));
            let twice = (b - a).cross(c - a).z;
            assert!(twice > 0.);
            area += twice / 2.;
            for (i, &v) in f.iter().enumerate() {
                assert_eq!(uv[i], Some(v));
            }
        }
        assert_eq!(area, 5.);
    }
    let src = imported(&mut g, "v 0 0 0\nv 3 0 0\nv 1 1 0\nv 0 3 0\nf 2 3 4 1\n");
    let id = g.add(split(), Some(src));
    for method in QuadMethod::OPTIONS {
        g.get_mut(id).unwrap().kind = Kind::TriangulateFaces(TriangulateFaces {
            quad_method: method,
            ..Default::default()
        });
        let data = output(&g, id);
        assert!(
            data.topology
                .faces
                .iter()
                .all(|f| f.contains(&0) && f.contains(&2))
        );
    }
}

#[test]
fn join_requires_two_selected_faces_and_compares_uvs_in_corner_order() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt 0.1 0\nf 2/2 3/3 1/1\nf 4/4 1/5 3/3\n",
    );
    let one = filters::attribute(&mut g, src, Face, &[(0, 1.)]);
    let both = filters::attribute(&mut g, src, Face, &[(0, 1.), (1, 0.2)]);
    let edges = filters::attribute(&mut g, src, Edge, &[(0, 1.)]);
    let id = g.add(join(), Some(both));
    assert!(!g.connect(edges, id, 1));
    let tri = g.add(split(), Some(id));
    assert!(!g.connect(edges, tri, 1));
    assert_eq!(output(&g, id).topology, output(&g, src).topology);
    g.get_mut(id).unwrap().kind = Kind::TrisToQuads(TrisToQuads {
        compare_uvs: false,
        ..Default::default()
    });
    let quad = output(&g, id);
    assert_eq!(&quad.topology.faces[0][..], &[0, 1, 2, 3]);
    assert_eq!(&quad.uv_faces[0][..], &[Some(0), Some(1), Some(2), Some(3)]);
    assert!(g.connect(one, id, 1));
    assert_eq!(counts(&g, id), [4, 5, 2]);
    assert_eq!(output(&g, id).uv_faces, output(&g, src).uv_faces);
}

#[test]
fn face_angle_and_shape_angle_filter_pairs_independently() {
    for (last, face_angle, shape_angle) in [("0 1 1", 30., 90.), ("0.5 1 0", 180., 20.)] {
        let mut g = Graph::empty();
        let src = imported(
            &mut g,
            &format!("v 0 0 0\nv 1 0 0\nv 1 1 0\nv {last}\nf 1 2 3\nf 1 3 4\n"),
        );
        let id = g.add(
            Kind::TrisToQuads(TrisToQuads {
                face_angle,
                shape_angle,
                compare_uvs: true,
            }),
            Some(src),
        );
        assert_eq!(counts(&g, id), [4, 5, 2]);
        g.get_mut(id).unwrap().kind = Kind::TrisToQuads(TrisToQuads {
            face_angle: 60.,
            shape_angle: 45.,
            compare_uvs: true,
        });
        assert_eq!(counts(&g, id), [4, 4, 1]);
        assert_eq!(output(&g, id), output(&g.clone(), id));
    }
}

#[test]
fn join_rejects_nonmanifold_reversed_concave_and_degenerate_pairs() {
    for extra in [
        "v 0 1 0\nf 1 3 4\nv 0 1 1\nf 1 3 5",
        "v 0 1 0\nf 1 4 3",
        "v -1 -0.5 0\nf 1 3 4",
        "v 0.5 0.5 0\nf 1 3 4",
    ] {
        let mut g = Graph::empty();
        let src = imported(
            &mut g,
            &format!("v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3\n{extra}\n"),
        );
        let id = g.add(
            Kind::TrisToQuads(TrisToQuads {
                face_angle: 180.,
                shape_angle: 90.,
                compare_uvs: true,
            }),
            Some(src),
        );
        assert_eq!(output(&g, id).topology, output(&g, src).topology);
        assert!(g.models.error(id, 0).is_none());
    }
}
