use super::*;
use crate::modeling::{Delete, Dissolve, DissolveMode, Merge, MergeMode};
use Element::*;

const STRIP: &str = "v -1 -1 0\nv 0 -1 0\nv 1 -1 0\nv 1 1 0\nv 0 1 0\nv -1 1 0\n\
    vt 0 0\nvt .5 0\nvt 1 0\nvt 1 1\nvt .5 1\nvt 0 1\n\
    f 1/1 2/2 5/5 6/6\nf 2/2 3/3 4/4 5/5\n";
const SQUARE: &str =
    "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\n";

fn dissolve(g: &mut Graph, src: NodeId, domain: Element) -> NodeId {
    let (mode, values) = if domain == Edge {
        (DissolveMode::Edges, vec![(1, 1.)])
    } else {
        (DissolveMode::Faces, vec![(0, 1.), (1, 1.)])
    };
    let mask = filters::attribute(g, src, domain, &values);
    g.add(
        Kind::Dissolve(Dissolve {
            mode,
            ..Default::default()
        }),
        Some(mask),
    )
}

#[test]
fn dissolved_edge_or_faces_make_one_six_corner_face_and_round_trip_uvs() {
    for domain in [Edge, Face] {
        let mut g = Graph::empty();
        let src = imported(&mut g, STRIP);
        let id = dissolve(&mut g, src, domain);
        assert_eq!(counts(&g, id), [6, 6, 1]);
        let out = output(&g, id);
        assert_eq!(out.topology.triangles, 4);
        assert_eq!(&out.topology.faces[0][..], &[0, 1, 2, 3, 4, 5]);
        assert_eq!(out.uv_faces[0].len(), 6);
        let scene = g.evaluate_node(id);
        let mut cache = MeshCache::default();
        let mesh = cache.update(&scene, None);
        assert_eq!(mesh.faces.triangle_faces, [0; 4]);
        assert_eq!(mesh.indices.len(), 12);
        let mut objects = crate::viewport::Objects::default();
        objects.select_model_result(&g, id);
        let selected = objects.mesh(&scene, Some(id));
        assert_eq!(objects.count(), 1);
        assert_eq!(selected.highlights, *mesh.indices);
        let attr = filters::attribute(&mut g, id, Face, &[(0, 0.6)]);
        let preview = cache.preview(&scene, mesh, g.attribute(attr).unwrap(), true);
        assert_eq!(preview.faces.len(), 1);
        assert_eq!(preview.vertices.len(), 12);
        assert!(
            preview
                .indices
                .iter()
                .all(|&i| preview.vertices[i as usize].weight == 0.6)
        );
        for to in [Vertex, Edge] {
            let convert = g.add(Kind::ConvertAttribute(to), Some(attr));
            let converted = g.evaluated_attribute(convert).unwrap();
            assert_eq!(converted.count(), 6);
        }
        let save = g.add(Kind::SaveObj(None), Some(id));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hex.obj");
        g.save_obj(save, &path).unwrap();
        let text = fs::read_to_string(path).unwrap();
        assert_eq!(
            text.lines()
                .filter(|s| s.starts_with("f "))
                .collect::<Vec<_>>(),
            ["f 1/1 2/2 3/3 4/4 5/5 6/6"]
        );
        let restored = imported(&mut g, &text);
        assert_eq!(output(&g, restored).topology, out.topology);
        assert_eq!(output(&g, restored).uv_faces, out.uv_faces);
        let loaded: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
        loaded.validate().unwrap();
        assert_eq!(loaded, g);
        assert_eq!(output(&loaded, id), out);
    }
}

#[test]
fn ngon_modifiers_preserve_one_cap_or_create_one_quad_per_corner() {
    let mut g = Graph::empty();
    let src = imported(&mut g, STRIP);
    let id = dissolve(&mut g, src, Edge);
    for kind in [
        Kind::Extrude(Default::default()),
        Kind::Inset(Default::default()),
    ] {
        let op = g.add(kind, Some(id));
        assert_eq!(counts(&g, op), [12, 18, 7]);
        let mesh = output(&g, op);
        assert_eq!(mesh.topology.faces[0].len(), 6);
        assert_eq!(mesh.uv_faces[0].len(), 6);
        let cut = g.add(loop_cut(1, 0.), Some(op));
        let cut_mesh = output(&g, cut);
        assert!(cut_mesh.topology.faces.iter().any(|f| f.len() == 7));
        assert_eq!(cut_mesh.uv_faces.len(), cut_mesh.topology.faces.len());
    }
    let sub = g.add(subdivide(Method::Simple, 1), Some(id));
    assert_eq!(counts(&g, sub), [13, 18, 6]);
    assert!(output(&g, sub).topology.faces.iter().all(|f| f.len() == 4));
    let op = g.add(Kind::Delete(Delete::OnlyFaces), Some(id));
    assert_eq!(counts(&g, op), [6, 6, 0]);
    let mask = filters::attribute(&mut g, id, Vertex, &[(0, 1.), (1, 1.)]);
    let weld = g.add(Kind::Merge(Default::default()), Some(mask));
    assert_eq!(counts(&g, weld), [5, 5, 1]);
    assert_eq!(output(&g, weld).uv_faces[0].len(), 5);
}

fn squares(g: &mut Graph, offset: f32) -> (NodeId, NodeId) {
    imported(g, SQUARE);
    let right = imported(g, SQUARE);
    let t = g.add_transform(
        right,
        Transform {
            translation: [offset, 0., 0.],
            ..Default::default()
        },
        None,
    );
    let join = g.add(Kind::JoinMesh, None);
    (join, t)
}

#[test]
fn merge_by_distance_stitches_independent_transformed_boundaries_for_dissolve() {
    let mut g = Graph::empty();
    let (join, t) = squares(&mut g, 1.);
    let merge = g.add(
        Kind::Merge(Merge {
            mode: MergeMode::Distance,
            ..Default::default()
        }),
        Some(join),
    );
    let scene = g.evaluate_node(merge);
    assert_eq!(scene.parts.len(), 1);
    assert_eq!(counts(&g, merge), [6, 7, 2]);
    let out = output(&g, merge);
    assert!(Arc::ptr_eq(&out, &output(&g, merge)));
    assert_eq!(out.uv.len(), 8);
    assert_eq!(out.uv_faces[0][1], Some(1));
    assert_eq!(out.uv_faces[1][0], Some(4));
    let id = dissolve(&mut g, merge, Face);
    assert_eq!(counts(&g, id), [6, 6, 1]);
    g.get_mut(t).unwrap().kind = Kind::Transform(Transform {
        translation: [1.1, 0., 0.],
        ..Default::default()
    });
    assert_eq!(counts(&g, merge), [8, 8, 2]);
    g.get_mut(merge).unwrap().kind = Kind::Merge(Merge {
        mode: MergeMode::Distance,
        distance: 0.11,
        ..Default::default()
    });
    assert_eq!(counts(&g, merge), [6, 7, 2]);
    assert_eq!(counts(&g, id), [6, 6, 1]);
    let attr = filters::attribute(&mut g, merge, Face, &[(0, 1.)]);
    let convert = g.add(Kind::ConvertAttribute(Vertex), Some(attr));
    assert_eq!(g.evaluated_attribute(convert).unwrap().count(), 4);
}

fn select_parts(g: &mut Graph, join: NodeId, domain: Element, indices: &[(usize, u32)]) -> NodeId {
    let scene = g.evaluate_node(join);
    let mesh = MeshCache::default().update(&scene, None);
    let mut mask = Attribute {
        domain,
        ..Default::default()
    };
    let mut values = std::collections::BTreeMap::new();
    for &(i, v) in indices {
        values
            .entry(scene.parts[i].key.clone())
            .or_insert_with(std::collections::BTreeMap::new)
            .insert(v, 1.);
    }
    mask.write(&scene, &mesh, join, values);
    g.add(Kind::Attribute(mask), Some(join))
}

#[test]
fn cross_part_mask_uses_world_space_anchor_order_and_keeps_unselected_geometry() {
    let mut g = Graph::empty();
    let (join, _) = squares(&mut g, 3.);
    let mask = select_parts(&mut g, join, Vertex, &[(0, 1), (1, 0)]);
    let id = g.add(Kind::Merge(Default::default()), Some(mask));
    for (mode, expected) in [
        (MergeMode::Center, [2., 0., 0.]),
        (MergeMode::First, [3., 0., 0.]),
        (MergeMode::Last, [1., 0., 0.]),
        (MergeMode::Cursor, [2., 2., 1.]),
    ] {
        g.get_mut(id).unwrap().kind = Kind::Merge(Merge {
            mode,
            cursor: [2., 2., 1.],
            endpoints: vec![Some([1, 1]), Some([0, 0])],
            endpoint_parts: Some([1, 0]),
            ..Default::default()
        });
        let data = output(&g, id);
        assert_eq!(data.positions.len(), 7);
        assert_eq!(data.positions[1], expected);
        assert!(data.positions.contains(&[4., 1., 0.]));
        assert!(data.topology.faces.iter().all(|f| f.contains(&1)));
        let mut objects = crate::viewport::Objects::default();
        objects.select_model_result(&g, id);
        objects.mesh(&g.evaluate_node(id), Some(id));
        assert_eq!(objects.count(), 1);
    }
    let serialized = serde_json::to_vec(&g).unwrap();
    let loaded: Graph = serde_json::from_slice(&serialized).unwrap();
    loaded.validate().unwrap();
    assert_eq!(output(&loaded, id), output(&g, id));
    let attr = filters::attribute(&mut g, id, Vertex, &[(1, 1.)]);
    let moved = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 1.],
            ..Default::default()
        }),
        Some(attr),
    );
    let nested = g.add(Kind::Source(Primitive::CUBE), None);
    let joined = g.add(Kind::JoinMesh, None);
    let scene = g.evaluate_node(joined);
    assert_eq!(scene.parts.len(), 2);
    assert_eq!(scene.parts[0].key.source, id);
    assert_eq!(scene.parts[1].key.source, nested);
    let mesh = MeshCache::default().update(&scene, None);
    assert_eq!(mesh.vertices[1].position, [2., 2., 2.]);
    assert_eq!(counts(&g, moved)[0], 7);
}

#[test]
fn mirrored_edge_weld_keeps_uv_winding_and_skips_an_unmasked_middle_part() {
    let mut g = Graph::empty();
    imported(&mut g, SQUARE);
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let moved = g.add_transform(
        cube,
        Transform {
            translation: [5., 2., 0.],
            ..Default::default()
        },
        None,
    );
    let material = Material {
        color: [30, 50, 90],
        ..Default::default()
    };
    g.add(Kind::Material(material), Some(moved));
    let right = imported(&mut g, SQUARE);
    g.add_transform(
        right,
        Transform {
            scale: [-1., 1., 1.],
            ..Default::default()
        },
        None,
    );
    let join = g.add(Kind::JoinMesh, None);
    let before = g.evaluate_node(join);
    let mask = select_parts(&mut g, join, Edge, &[(0, 3), (2, 3)]);
    let merge = g.add(
        Kind::Merge(Merge {
            mode: MergeMode::Distance,
            ..Default::default()
        }),
        Some(mask),
    );
    let scene = g.evaluate_node(merge);
    assert_eq!(scene.parts.len(), 2);
    assert_eq!(scene.parts[1].key, before.parts[1].key);
    assert_eq!(scene.parts[1].model, before.parts[1].model);
    assert_eq!(scene.parts[1].material, material);
    let mesh = output(&g, merge);
    assert_eq!(mesh.positions.len(), 6);
    assert_eq!(&mesh.topology.faces[1][..], &[0, 3, 5, 4]);
    assert_eq!(&mesh.uv_faces[1][..], &[Some(4), Some(7), Some(6), Some(5)]);
    let faces = select_parts(&mut g, merge, Face, &[(0, 0), (0, 1)]);
    let id = g.add(Kind::Dissolve(Default::default()), Some(faces));
    assert_eq!(counts(&g, id), [14, 18, 7]);
}

#[test]
fn joined_edit_menu_weld_and_dissolve_survive_undo_and_project_reload() {
    let mut h = Harness::new(vec2(1440., 920.));
    let mut g = Graph::empty();
    let (join, _) = squares(&mut g, 1.);
    h.studio.graph = g;
    h.studio.selected = vec![join];
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::M, Modifiers::NONE);
    h.click(h.label("By Distance"));
    h.frame(vec![]);
    let merge = h.studio.selected[0];
    let g = &h.studio.graph;
    let mask = g.get(merge).unwrap().inputs[1].unwrap();
    assert_eq!(g.attribute(mask).unwrap().parts.len(), 2);
    assert_eq!(g.evaluate_node(merge).parts.len(), 1);
    assert_eq!(counts(g, merge), [6, 7, 2]);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    h.click(h.label("Dissolve Faces"));
    h.frame(vec![]);
    let id = h.studio.selected[0];
    assert_eq!(counts(&h.studio.graph, id), [6, 6, 1]);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, [merge]);
    assert_eq!(h.studio.objects.count(), 2);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, [id]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("weld.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(counts(&h.studio.graph, id), [6, 6, 1]);
    assert_eq!(h.studio.objects.count(), 1);
}

#[test]
fn legacy_padded_triangles_still_load() {
    let data: crate::obj::ObjTopology =
        serde_json::from_str(r#"{"vertices":3,"faces":[[0,1,2,2]]}"#).unwrap();
    assert_eq!(&data.faces[0][..], &[0, 1, 2]);
    assert_eq!(data.triangles, 1);
    for bad in [
        r#"{"vertices":5,"faces":[[0,1,2,1,4]]}"#,
        r#"{"vertices":5,"faces":[[0,1,2,3,7]]}"#,
    ] {
        assert!(serde_json::from_str::<crate::obj::ObjTopology>(bad).is_err());
    }
}
