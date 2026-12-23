use super::*;
use crate::viewport::MeshCache;
use Element::{Edge, Face, Vertex};
use std::fs;

const MIXED: &str = "\u{feff}# Mixed mesh\n\
v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 1 1\n\
vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt .5 .5\nvn 0 0 1\n\
g front\nf 1/1/1 2/2/1 3/3/1 4/4/1\n\
g side\nf -5/-1/1 -2//1 -1/2/1 # shared edge with UV seam\n";

fn load(g: &mut Graph, dir: &std::path::Path, contents: &str) -> NodeId {
    let source = g.add(Kind::Source(Primitive::Obj(None)), None);
    assert!(g.evaluate_node(source).parts.is_empty());
    let file = dir.join("input.obj");
    fs::write(&file, contents).unwrap();
    g.load_obj(source, &file).unwrap();
    source
}

#[test]
fn vertex_only_objects_can_be_picked_and_hidden_in_a_mixed_scene() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = transforms::cube();
    h.studio.graph = Graph::empty();
    h.studio.selected.clear();
    let source = load(
        &mut h.studio.graph,
        dir.path(),
        "v 0 0 0.3\nv 1 0 1\nv 2 0 2\n",
    );
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.click(center);
    assert_eq!(h.studio.selected, [source]);
    let shape = h.studio.graph.evaluate_node(source).parts[0].shape.clone();
    let mut mesh = crate::geometry::Mesh::join(&[Primitive::CUBE, shape.clone(), shape]);
    assert_eq!(mesh.point_clouds, [8..11, 11..14]);
    mesh.hidden.vertices = vec![false; 11];
    mesh.hidden.vertices[0] = true;
    mesh.hidden.vertices[9] = true;
    assert_eq!(mesh.visible_copy().point_clouds, [7..9, 9..12]);
}

#[test]
fn high_valence_and_sparse_edges_keep_first_seen_order_and_direction() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let vertices = "v 0 0 0\n".repeat(24);
    let text = vertices + "l 2 1 3 1 4 1 5 1 6 1 7 1\nl 24 23 24\n";
    let source = load(&mut g, dir.path(), &text);
    let scene = g.evaluate_node(source);
    let Primitive::Obj(Some(data)) = &scene.parts[0].shape else {
        unreachable!()
    };
    assert_eq!(
        data.topology.edges,
        [[1, 0], [0, 2], [0, 3], [0, 4], [0, 5], [0, 6], [23, 22]]
    );
    assert_eq!(data.topology.edges, data.topology.loose);
}

#[test]
fn obj_menu_and_embedded_geometry_survive_a_missing_or_invalid_file() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.obj");
    let file = dir.path().join("portable.uv");
    let output = dir.path().join("output.obj");
    let mut h = transforms::cube();
    let source = h.add("Load OBJ");
    h.label("Load OBJ…");
    fs::write(&input, MIXED).unwrap();
    h.studio.graph.load_obj(source, &input).unwrap();
    h.frame(vec![]);
    h.label("Reload");
    let save = h.add("Save OBJ");
    h.label("Save OBJ…");
    let g = &mut h.studio.graph;
    assert_eq!(g.get(save).unwrap().inputs, [Some(source)]);
    assert!(!g.connect(save, save, 0));
    assert!(g.get(source).unwrap().visible);
    fs::write(&input, "v 0 0 0\nf 1 2 3\n").unwrap();
    assert!(g.load_obj(source, &input).unwrap_err().contains("Line 2"));
    assert_eq!(g.evaluate_node(source).counts(), (5, 3));
    fs::remove_file(input).unwrap();
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    let g = &mut h.studio.graph;
    g.save_obj(save, &output).unwrap();
    let text = fs::read_to_string(&output).unwrap();
    assert!(text.contains("f 1/1 2/2 3/3 4/4\nf 1/5 4 5/2\n"));
    assert_eq!(
        g.get(save).unwrap().kind,
        Kind::SaveObj(Some(output.clone()))
    );
    g.disconnect(save, 0);
    assert!(g.save_obj(save, &output).is_err());
    assert_eq!(fs::read_to_string(output).unwrap(), text);
}

#[test]
fn empty_geometry_cannot_replace_an_existing_obj() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let source = load(&mut g, dir.path(), MIXED);
    let deleted = g.add(Kind::Delete(crate::modeling::Delete::Auto), Some(source));
    let save = g.add(Kind::SaveObj(None), Some(deleted));
    let path = dir.path().join("output.obj");
    fs::write(&path, MIXED).unwrap();
    assert_eq!(g.evaluate_node(deleted).counts(), (0, 0));
    assert!(g.save_obj(save, &path).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), MIXED);
    assert_eq!(g.get(save).unwrap().kind, Kind::SaveObj(None));
}

#[test]
fn framing_a_sculpted_scan_uses_the_edited_surface_away_from_the_origin() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let source = load(
        &mut g,
        dir.path(),
        "v 1000 0 0\nv 1002 0 0\nv 1000 0 2\nf 1 2 3\n",
    );
    let key = g.evaluate_node(source).parts[0].key.clone();
    let mut sculpt = crate::graph::Sculpt::default();
    sculpt.set_offsets(&key, &[(1, glam::vec3(2., 0., 0.))].into());
    let id = g.add(Kind::Sculpt(sculpt), Some(source));
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let (center, radius) = scene.bounds(&mesh).unwrap();
    assert_eq!(center, glam::vec3(1002., 0., 1.));
    assert!((radius - 5f32.sqrt()).abs() < 1e-5);
}

#[test]
fn triangle_domains_use_three_distinct_corners_and_edges() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let source = load(&mut g, dir.path(), MIXED);
    let scene = g.evaluate_node(source);
    let mesh = MeshCache::default().update(&scene, None);
    let part = viewport::ranges(&scene).next().unwrap();
    assert_eq!([Vertex, Edge, Face].map(|d| part.len(d)), [5, 6, 2]);
    assert_eq!(
        mesh.center(part.vertices(&mesh, Face, 1)),
        glam::vec3(0., 2. / 3., 1. / 3.)
    );
    for (domain, index) in [(Vertex, 4), (Edge, 5)] {
        let attr = filters::attribute(&mut g, source, domain, &[(index, 1.)]);
        let convert = g.add(Kind::ConvertAttribute(Face), Some(attr));
        let result = g.evaluated_attribute(convert).unwrap().into_owned();
        assert_eq!(result.count(), 1);
        assert_eq!(result.parts[&part.part.key].value(1), 1. / 3.);
        let path = dir.path().join("triangles.json");
        let save = g.add(Kind::save(Face), Some(convert));
        g.save_attribute(save, &path).unwrap();
        let other = g.add(Kind::load(Face), Some(source));
        g.load_attribute(other, &path).unwrap();
        assert_eq!(g.attribute(other), Some(&result));
    }
    g.validate().unwrap();
}

#[test]
fn obj_export_applies_masks_and_world_transforms_and_offsets_joined_indices() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let source = load(&mut g, dir.path(), MIXED);
    let second = g.duplicate(&[source])[0];
    let mask = filters::attribute(&mut g, source, Vertex, &[(0, 0.5)]);
    let translate = |translation| {
        Kind::Transform(Transform {
            translation,
            ..Default::default()
        })
    };
    let changed = g.add(translate([0., 0., 4.]), Some(mask));
    let world = g.add(translate([2., 0., 0.]), Some(changed));
    g.get_mut(second).unwrap().position[0] = 400.;
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(
        &g.get(join).unwrap().inputs[..2],
        &[Some(world), Some(second)]
    );
    let save = g.add(Kind::SaveObj(None), Some(join));
    let path = dir.path().join("joined.obj");
    g.save_obj(save, &path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("f 6/6 7/7 8/8 9/9\nf 6/10 9 10/7\n"),
        "{text}"
    );
    let other = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(other, &path).unwrap();
    let scene = g.evaluate_node(other);
    assert_eq!(scene.counts(), (10, 6));
    let mesh = MeshCache::default().update(&scene, None);
    assert_eq!(mesh.vertices[0].position, [2., 0., 2.]);
    assert_eq!(mesh.vertices[1].position, [3., 0., 0.]);
    assert_eq!(mesh.vertices[5].position, [0., 0., 0.]);
}

#[test]
fn concave_obj_face_triangulates_without_exterior_triangles() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let source = load(
        &mut g,
        dir.path(),
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 1 0.5 0\nv 0 2 0\nf 1 2 3 \\\n4 5",
    );
    let scene = g.evaluate_node(source);
    assert_eq!(scene.counts(), (5, 3));
    let mesh = MeshCache::default().update(&scene, None);
    let part = viewport::ranges(&scene).next().unwrap();
    assert_eq!(part.len(Face), 1);
    assert_eq!(part.len(Edge), 5);
    assert_eq!(mesh.faces.get(0), [0, 1, 2, 3, 4]);
    let mut area = 0.;
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|j| glam::Vec3::from(mesh.vertices[j as usize].position));
        let z = (b - a).cross(c - a).z;
        assert!(z > 0.);
        area += z * 0.5;
    }
    assert_eq!(area, 2.5);
}

#[test]
fn obj_edit_selection_and_masks_follow_connectivity_across_reload_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.obj");
    let project = dir.path().join("edits.uv");
    let mut h = transforms::cube();
    h.studio.graph = Graph::empty();
    let source = load(&mut h.studio.graph, dir.path(), MIXED);
    h.studio.selected = vec![source];
    let mask = filters::attribute(&mut h.studio.graph, source, Face, &[(1, 0.5)]);
    let invert = h.studio.graph.add(Kind::InvertAttribute, Some(mask));
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    for (mode, n) in [(Key::Num1, 5), (Key::Num2, 6), (Key::Num3, 2)] {
        h.key(mode, Modifiers::NONE);
        h.key(Key::A, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), n);
    }
    let weight = |g: &Graph| {
        g.evaluated_attribute(invert)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .value(1)
    };
    // Moving vertices keeps all indices intact.
    fs::write(&path, MIXED.replace("v 1 1 0", "v 2 2 0")).unwrap();
    h.studio.graph.load_obj(source, &path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.objects.count(), 2);
    assert_eq!(weight(&h.studio.graph), 0.5);
    // Same vertex and face counts, different connectivity.
    fs::write(&path, MIXED.replace("-5/-1/1", "-4/-1/1")).unwrap();
    h.studio.graph.load_obj(source, &path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.objects.count(), 0);
    assert_eq!(weight(&h.studio.graph), 1.);
    h.studio.save_project(&project).unwrap();
    h.studio.load_project(&project).unwrap();
    fs::write(&path, MIXED).unwrap();
    h.studio.graph.load_obj(source, &path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.objects.count(), 2);
    assert_eq!(weight(&h.studio.graph), 0.5);
    h.key(Key::H, Modifiers::NONE);
    assert_eq!(h.studio.objects.hidden_count(), 2);
    h.key(Key::H, Modifiers::ALT);
    assert_eq!(h.studio.objects.count(), 2);
}

#[test]
fn invalid_obj_records_do_not_replace_the_last_successful_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let source = load(&mut g, dir.path(), MIXED);
    let valid = g.clone();
    let path = dir.path().join("input.obj");
    for invalid in [
        "v 0 0 NaN",
        "f 1 2",
        "f 0 2 3",
        "f 1 2 9",
        "f -6 -3 -1",
        "f 1/6 2 3",
        "f 1//2 2 3",
        "f 1 1 2",
        "f 1 2 3 3",
        "l 1/9 2/1",
        "l 1/2/3 2/1",
        "f 1 2 3 \\",
    ] {
        fs::write(&path, format!("{MIXED}{invalid}")).unwrap();
        assert!(g.load_obj(source, &path).is_err(), "{invalid}");
        assert_eq!(g, valid);
    }
    assert!(
        serde_json::from_str::<crate::obj::ObjTopology>(
            r#"{"vertices":4294967295,"faces":[[0,1,2,2]]}"#
        )
        .is_err()
    );
}

#[test]
fn smooth_counts_each_face_once_on_non_manifold_edges() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    // Four faces meet at the bottom edge. The first pair shares three edges.
    let source = load(
        &mut g,
        dir.path(),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nv 0 -1 0\nf 1 2 3\nf 3 2 1\nf 1 2 4\nf 2 1 5\n",
    );
    let mask = filters::attribute(&mut g, source, Face, &[(0, 1.)]);
    let smooth = g.add(
        Kind::SmoothAttribute(crate::graph::Smooth {
            strength: 1.,
            iterations: 1,
        }),
        Some(mask),
    );
    let data = g.evaluated_attribute(smooth).unwrap();
    let part = data.parts.values().next().unwrap();
    assert_eq!([0, 1, 2, 3].map(|i| part.value(i)), [0.25; 4]);
}

#[test]
fn import_handles_legacy_comment_encoding_and_uvs_starting_mid_mesh() {
    let dir = tempfile::tempdir().unwrap();
    let mut g = Graph::empty();
    let obj = dir.path().join("legacy.obj");
    std::fs::write(
        &obj,
        b"# Caf\xe9\r\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\nvt .5 .5\nf 4/1 1/1 3/1\n",
    )
    .unwrap();
    let source = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(source, &obj).unwrap();
    let save = g.add(Kind::SaveObj(None), Some(source));
    g.save_obj(save, &obj).unwrap();
    assert!(
        std::fs::read_to_string(&obj)
            .unwrap()
            .contains("f 1 2 3\nf 4/1 1/1 3/1")
    );
}
