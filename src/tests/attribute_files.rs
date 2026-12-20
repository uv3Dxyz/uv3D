use super::*;
use crate::graph::AttributeType;
use crate::viewport::MeshCache;
use serde_json::json;
use std::fs;

#[test]
fn right_click_search_places_nodes_and_preserves_pan_disconnect_and_cancel() {
    let mut h = transforms::cube();
    let source = h.studio.selected[0];
    let at = h.rect("canvas").left_top() + vec2(50., 64.);
    let before = h.node(source).center();
    h.drag(PointerButton::Secondary, at, at + vec2(40., 20.));
    assert_eq!(h.node(source).center(), before + vec2(40., 20.));
    assert!(!Popup::is_any_open(&h.ctx));
    h.drag(PointerButton::Secondary, at, at);
    assert!(Popup::is_any_open(&h.ctx) && h.ctx.text_edit_focused());
    h.frame(vec![Event::Text("load attr".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.editor.placing());
    let load = h.studio.selected[0];
    assert_eq!(h.studio.graph.get(load).unwrap().inputs, [Some(source)]);
    let place = h.rect("canvas").right_bottom() - vec2(110., 65.);
    h.click(place);
    assert!(!h.studio.editor.placing());
    let port = h.node(load).center_top();
    h.drag(PointerButton::Secondary, port, port);
    assert_eq!(h.studio.graph.get(load).unwrap().inputs, [None]);
    assert!(!Popup::is_any_open(&h.ctx));
    let snapshot = h.studio.graph.clone();
    let pos = h.node(load).center();
    h.drag(PointerButton::Secondary, pos, pos);
    assert!(Popup::is_any_open(&h.ctx));
    h.frame(vec![Event::Text("save".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.editor.placing());
    h.drag(PointerButton::Secondary, at, at);
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(snapshot, h.studio.graph);
}

#[test]
fn file_nodes_accept_only_their_own_socket_types() {
    let mut graph = Graph::default();
    let attr = graph.add(Kind::Attribute(Default::default()), Some(3));
    let save = graph.add(Kind::save(Element::Vertex), Some(attr));
    let load = graph.add(Kind::load(Element::Vertex), Some(3));
    assert_eq!(graph.get(save).unwrap().inputs, [Some(attr)]);
    assert!(!graph.connect(3, save, 0));
    assert!(!graph.connect(attr, load, 0));
    assert!(!graph.connect(save, load, 0));
    assert!(!graph.connect(save, 2, 1));
    assert!(graph.connect(load, save, 0));
    assert!(graph.save_source(save).is_err());
    assert_eq!(graph.evaluate().parts.len(), 1);
    let output = graph.add(Kind::Transform(Transform::default()), Some(load));
    assert_eq!(graph.get(output).unwrap().inputs, [Some(3), Some(load)]);
    assert!(graph.transform_mask(graph.get(output).unwrap()).is_err());
    assert!(!graph.connect(output, load, 0));
    graph.remove(&[load]);
    assert_eq!(graph.get(save).unwrap().inputs, [None]);
    assert_eq!(graph.get(output).unwrap().inputs, [Some(3), None]);
}

#[test]
fn painted_weights_move_between_graphs_and_still_drive_transform() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shoulder weights ü.json");
    let mut h = transforms::cube();
    h.add("Vertex Attribute");
    h.click(h.label("Paint Mode"));
    h.click(h.label("Boolean"));
    h.click(h.label("Float"));
    let attr = h.studio.selected[0];
    h.studio.objects.brushes.get_mut(&attr).unwrap().weight = 0.25;
    h.click(pos2(581., 432.));
    let save = h.add("Save Vertex Attribute");
    h.label("Save JSON…");
    assert!(!file.exists());
    assert_eq!(h.studio.graph.save_attribute(save, &file).unwrap(), 1);
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["domain"], "vertex");
    assert_eq!(raw["data_type"], "float");
    assert_eq!(raw["parts"][0]["values"], json!([[5, 0.25]]));
    let mut other = Graph::default();
    other.add(Kind::Source(Primitive::CUBE), None);
    let cube = other.add(Kind::Source(Primitive::CUBE), None);
    let load = other.add(Kind::load(Element::Vertex), Some(cube));
    assert_eq!(other.load_attribute(load, &file).unwrap(), 1);
    let output = other.add(
        Kind::Transform(Transform {
            translation: [4., 0., 0.],
            ..Default::default()
        }),
        Some(load),
    );
    let scene = other.evaluate_node(output);
    let mesh = MeshCache::default().update(&scene, None);
    assert_eq!(mesh.vertices[5].position, [2., -1., 1.]);
    assert_eq!(mesh.vertices[4].position, [-1., -1., 1.]);
    let copies = other.duplicate(&[cube, load, output]);
    assert_eq!(
        other.evaluate_node(copies[2]).parts[0].deformations,
        scene.parts[0].deformations
    );
}

#[test]
fn joined_mesh_domains_and_individual_origins_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joined.json");
    for domain in [Element::Vertex, Element::Edge, Element::Face] {
        for data_type in [AttributeType::Boolean, AttributeType::Float] {
            let mut graph = Graph::default();
            graph.add(Kind::Source(Primitive::CUBE), None);
            let join = graph.add(Kind::JoinMesh, None);
            let scene = graph.evaluate_node(join);
            let mesh = MeshCache::default().update(&scene, None);
            let mut attr = Attribute {
                domain,
                data_type,
                individual_pivot: Some(glam::Vec3::Y),
                ..Default::default()
            };
            let value = if data_type == AttributeType::Float {
                0.12345679
            } else {
                1.
            };
            attr.write(
                &scene,
                &mesh,
                join,
                [
                    (scene.parts[0].key.clone(), [(3, value), (87, 1.)].into()),
                    (scene.parts[1].key.clone(), [(1, value)].into()),
                ]
                .into(),
            );
            let original = graph.add(Kind::Attribute(attr.clone()), Some(join));
            let save = graph.add(Kind::save(domain), Some(original));
            let load = graph.add(Kind::load(domain), Some(join));
            assert_eq!(graph.save_attribute(save, &path).unwrap(), 3);
            assert_eq!(graph.load_attribute(load, &path).unwrap(), 3);
            assert_eq!(graph.attribute(load), Some(&attr));
        }
    }
}

#[test]
fn invalid_files_and_incompatible_meshes_keep_last_good_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.json");
    let mut graph = Graph::default();
    let attr = graph.add(
        Kind::Attribute(vertex_mask(&graph.evaluate().parts[0], 5)),
        Some(3),
    );
    let save = graph.add(Kind::save(Element::Vertex), Some(attr));
    let load = graph.add(Kind::load(Element::Vertex), Some(3));
    graph.save_attribute(save, &path).unwrap();
    graph.load_attribute(load, &path).unwrap();
    let good = graph.clone();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (field, invalid) in [
        ("/parts/0/values", json!([[5, 0.5]])),
        ("/parts/0/values", json!([[5, 1.], [5, 1.]])),
        ("/parts/0/values", json!([[4294967295u32, 1.]])),
        ("/parts/0/values", json!([[5, -1.]])),
        ("/parts/0/topology/segments", json!(128)),
        ("/parts/0/slots", json!([1])),
        ("/version", json!(900)),
        ("/domain", json!("invalid")),
    ] {
        let mut bad = json.clone();
        *bad.pointer_mut(field).unwrap() = invalid;
        fs::write(&path, bad.to_string()).unwrap();
        assert!(graph.load_attribute(load, &path).is_err());
        assert_eq!(graph, good);
    }
    fs::write(&path, "{").unwrap();
    assert!(graph.load_attribute(load, &path).is_err());
    assert!(
        graph
            .load_attribute(load, &dir.path().join("missing.json"))
            .is_err()
    );
    assert_eq!(graph, good);
    graph.disconnect(save, 0);
    assert!(graph.save_attribute(save, &path).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "{");
}

#[test]
fn load_can_be_edited_reloaded_undone_and_saved_to_another_file() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.json");
    let second = dir.path().join("second.json");
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let attr = h.add("Vertex Attribute");
    let save = h.add("Save Vertex Attribute");
    h.studio.graph.save_attribute(save, &first).unwrap();
    h.click(h.node(cube).center());
    let load = h.add("Load Vertex Attribute");
    h.label("Load JSON…");
    h.studio.graph.load_attribute(load, &first).unwrap();
    h.frame(vec![]);
    h.click(h.label("Edit Mode"));
    h.click(pos2(294., 420.));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(load).unwrap().count(), 1);
    h.click(h.label("Reload"));
    assert_eq!(
        h.studio.graph.attribute(load),
        h.studio.graph.attribute(attr)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.attribute(load).unwrap().count(), 1);
    let resave = h.add("Save Vertex Attribute");
    h.studio.graph.save_attribute(resave, &second).unwrap();
    assert_ne!(fs::read(first).unwrap(), fs::read(second).unwrap());
}
