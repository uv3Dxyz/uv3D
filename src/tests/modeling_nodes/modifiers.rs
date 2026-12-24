use super::*;
use crate::{
    graph::Smooth,
    modeling::{Bevel, Direction, Extrude, FaceMode, Inset},
};
use Element::*;

fn cube_mask(domain: Element, indices: &[u32]) -> (Graph, NodeId, NodeId) {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let data: Vec<_> = indices.iter().map(|&i| (i, 1.)).collect();
    let mask = filters::attribute(&mut g, cube, domain, &data);
    (g, cube, mask)
}

pub(super) fn closed(data: &crate::obj::ObjMesh) {
    let mut edges = std::collections::BTreeMap::new();
    let mut used = std::collections::BTreeSet::new();
    for f in &data.topology.faces {
        for (i, &u) in f.iter().enumerate() {
            let v = f[(i + 1) % f.len()];
            used.insert(u);
            *edges.entry((u, v)).or_insert(0) += 1;
        }
    }
    let mesh = crate::geometry::Mesh::join(&[Primitive::Obj(Some(Arc::new(data.clone())))]);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| Vec3::from(data.positions[i as usize]));
        assert!(
            (b - a).cross(c - a).length_squared() > 1e-14,
            "collapsed triangle {a:?} {b:?} {c:?}"
        );
    }
    assert_eq!(used.len(), data.positions.len());
    for (&(a, b), &count) in &edges {
        assert_eq!(count, 1, "edge {a} to {b}");
        assert_eq!(edges.get(&(b, a)), Some(&1), "border at {a} to {b}");
    }
}

#[test]
fn edit_shortcuts_capture_masks_select_the_result_and_undo_both_nodes() {
    for (key, mods, name, domain, point) in [
        (Key::E, Modifiers::NONE, "Extrude", Face, pos2(415., 500.)),
        (Key::I, Modifiers::NONE, "Inset", Face, pos2(415., 500.)),
        (Key::B, Modifiers::CTRL, "Bevel", Edge, pos2(433., 426.)),
    ] {
        let mut h = transforms::cube();
        let cube = h.studio.selected[0];
        let before = h.studio.graph.clone();
        h.key(key, mods);
        if key == Key::I {
            // In Object Mode I now keys the cube. Return to the original
            // layout before picking mesh elements at fixed screen positions.
            let transform = h.studio.graph.transform_output(cube);
            assert_eq!(h.studio.graph.get(transform).unwrap().tracks.len(), 9);
            h.key(Key::Z, Modifiers::COMMAND);
            h.studio.toggle_timeline();
            h.frame(vec![]);
        }
        h.key(Key::Tab, Modifiers::NONE);
        h.key(key, mods);
        assert_eq!(before, h.studio.graph);
        h.key(
            if domain == Face { Key::Num3 } else { Key::Num2 },
            Modifiers::NONE,
        );
        h.click(point);
        assert_eq!(h.studio.objects.count(), 1);
        h.key(key, mods);
        assert!(h.studio.objects.busy());
        assert_eq!(h.studio.graph, before);
        h.click(point + vec2(32., -4.));
        let id = h.studio.selected[0];
        let g = &h.studio.graph;
        assert_eq!(g.nodes.len(), 3);
        let out = g.get(id).unwrap();
        assert_eq!(out.kind.name(), name);
        assert_eq!(out.inputs[0], Some(cube));
        let mask = out.inputs[1].unwrap();
        assert_eq!(g.get(mask).unwrap().inputs, [Some(cube)]);
        assert_eq!(g.attribute_domain(mask), Some(domain));
        assert_eq!(g.attribute(mask).unwrap().count(), 1);
        assert!(out.visible && !g.get(cube).unwrap().visible);
        assert!(h.studio.objects.editing(id));
        assert_eq!(h.studio.objects.domain(id), Face);
        assert_eq!(h.studio.objects.count(), 1);
        closed(&output(g, id));
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.graph, before);
        assert_eq!(h.studio.selected, [cube]);
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.studio.selected, [id]);
        assert_eq!(h.studio.objects.count(), 1);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mask.uv");
        h.studio.save_project(&file).unwrap();
        let graph = h.studio.graph.clone();
        h.studio.load_project(&file).unwrap();
        assert_eq!(h.studio.graph, graph);
        closed(&output(&h.studio.graph, id));
    }
}

#[test]
fn extrude_and_inset_distance_caps_regions_and_shared_edges() {
    let (mut g, cube, mask) = cube_mask(Face, &[1]);
    let op = g.add(Kind::Extrude(Default::default()), Some(mask));
    assert_eq!(counts(&g, op), [12, 20, 10]);
    let data = output(&g, op);
    closed(&data);
    assert!(data.positions[8..].iter().all(|p| p[2] == 1.5));
    assert!(Arc::ptr_eq(&data, &output(&g, op)));
    g.get_mut(op).unwrap().kind = Kind::Inset(Inset {
        depth: 0.1,
        ..Default::default()
    });
    let inset = output(&g, op);
    closed(&inset);
    for p in &inset.positions[8..] {
        assert_eq!([p[0].abs(), p[1].abs(), p[2]], [0.8, 0.8, 1.1]);
    }
    let adjacent = filters::attribute(&mut g, cube, Face, &[(1, 0.2), (2, 0.9)]);
    assert!(g.connect(adjacent, op, 1));
    assert_eq!(counts(&g, op), [14, 24, 12]);
    closed(&output(&g, op));
    g.get_mut(op).unwrap().kind = Kind::Extrude(Extrude {
        mode: FaceMode::Individual,
        ..Default::default()
    });
    assert_eq!(counts(&g, op), [16, 28, 14]);
    // Individual extrusions of adjacent faces share their original base edge.
    g.get_mut(op).unwrap().kind = Kind::Extrude(Default::default());
    closed(&output(&g, op));
    g.attribute_mut(adjacent).unwrap().parts.clear();
    assert_eq!(counts(&g, op), [8, 12, 6]);
    assert!(g.modifier_mask(g.get(op).unwrap()).is_err());
    g.disconnect(op, 1);
    assert_eq!(counts(&g, op), [32, 60, 30]);
}

#[test]
fn bevel_keeps_single_edges_corners_and_entire_cubes_watertight() {
    for (domain, indices) in [
        (Edge, vec![0]),
        (Edge, vec![0, 1]),
        (Edge, vec![0, 1, 2]),
        (Face, vec![1]),
        (Vertex, vec![1]),
        (Edge, (0..12).collect()),
    ] {
        let (mut g, _, mask) = cube_mask(domain, &indices);
        let id = g.add(Kind::Bevel(Default::default()), Some(mask));
        if indices.len() == 12 {
            assert_eq!(counts(&g, id), [24, 48, 26]);
            let p = Vec3::from(output(&g, id).positions[0]).abs();
            assert_eq!(p, [0.9, 0.9, 1.].into());
        }
        for segments in [1, 2, 4] {
            g.get_mut(id).unwrap().kind = Kind::Bevel(Bevel {
                width: 0.15,
                segments,
            });
            let mesh = output(&g, id);
            closed(&mesh);
            for f in &mesh.topology.faces {
                let [a, b, c] = [f[0], f[1], f[2]];
                let [a, b, c] = [a, b, c].map(|v| Vec3::from(mesh.positions[v as usize]));
                assert!((b - a).cross(c - a).dot(a) > 0.);
            }
        }
    }
}

#[test]
fn edge_strips_and_joined_masks_follow_the_input_path() {
    let (mut g, cube, mask) = cube_mask(Edge, &[0, 1]);
    let ext = g.add(
        Kind::Extrude(Extrude {
            distance: 2.,
            direction: Direction::Z,
            ..Default::default()
        }),
        Some(mask),
    );
    assert_eq!(counts(&g, ext), [11, 17, 8]);
    assert_eq!(output(&g, ext).positions[8][2], 1.);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    g.get_mut(other).unwrap().position[0] = 500.;
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(counts(&g, join), [19, 29, 14]);
    let mask = filters::attribute(&mut g, join, Face, &[(0, 1.)]);
    let op = g.add(Kind::Inset(Default::default()), Some(mask));
    let scene = g.evaluate_node(op);
    assert_eq!(scene.parts[0].shape.counts().0, 11);
    assert_eq!(scene.parts[1].shape.counts().0, 12);
    let other_mask = filters::attribute(&mut g, cube, Face, &[(0, 1.)]);
    assert!(g.connect(other_mask, op, 1));
    assert_eq!(counts(&g, op), counts(&g, join));
    assert!(g.modifier_mask(g.get(op).unwrap()).is_err());
    assert!(g.validate().is_ok());
}

#[test]
fn loop_attribute_deduplicates_rings_and_grids_crossings() {
    let (mut g, cube, mask) = cube_mask(Edge, &[0, 5]);
    let id = g.add(loop_cut(1, 0.), Some(mask));
    assert_eq!(g.get(id).unwrap().inputs, [Some(cube), Some(mask)]);
    assert_eq!(counts(&g, id), [12, 20, 10]);
    let manual = g.add(loop_cut(1, 0.), None);
    assert!(g.connect(cube, manual, 0));
    assert_eq!(output(&g, id), output(&g, manual));
    let all: Vec<_> = (0..12).map(|i| (i, 1.)).collect();
    let all = filters::attribute(&mut g, cube, Edge, &all);
    assert!(g.connect(all, id, 1));
    assert_eq!(counts(&g, id), [26, 48, 24]);
    closed(&output(&g, id));
    g.get_mut(id).unwrap().kind = loop_cut(2, -0.4);
    assert_eq!(counts(&g, id), [56, 108, 54]);
    closed(&output(&g, id));
    let faces = filters::attribute(&mut g, cube, Face, &[(1, 1.)]);
    assert!(!g.connect(faces, id, 1));
    assert!(!g.connect(cube, id, 1));
    g.disconnect(id, 1);
    assert_eq!(counts(&g, id), [16, 28, 14]);
    g.get_mut(id).unwrap().inputs.pop();
    assert!(g.validate().is_ok());
    g.normalize_after_load();
    assert_eq!(g.get(id).unwrap().inputs, [Some(cube), None]);
}

#[test]
fn vertex_mask_may_include_a_face_and_a_dangling_edge() {
    let (mut g, _, mask) = cube_mask(Vertex, &[0, 4, 5, 6, 7]);
    // The mask also selects edge 0--4. Its strip shares the new cap corner.
    let op = g.add(Kind::Extrude(Default::default()), Some(mask));
    let mesh = output(&g, op);
    assert_eq!(mesh.positions.len(), 13);
    assert_eq!(mesh.topology.faces.len(), 11);
    assert!(mesh.topology.loose.is_empty());
}

#[test]
fn vertex_extrusion_keeps_loose_edges_in_projects_and_obj_files() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    h.key(Key::E, Modifiers::NONE);
    h.frame(vec![Event::Text("0.5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let id = h.studio.selected[0];
    let original = output(&h.studio.graph, id);
    assert_eq!(original.topology.loose.len(), 1);
    assert_eq!(counts(&h.studio.graph, id), [9, 13, 6]);
    assert_eq!(h.studio.objects.domain(id), Vertex);
    assert_eq!(h.studio.objects.count(), 1);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wire.uv");
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    let g = &mut h.studio.graph;
    assert_eq!(original, output(g, id));
    let save = g.add(Kind::SaveObj(None), Some(id));
    let path = dir.path().join("loose.obj");
    g.save_obj(save, &path).unwrap();
    let load = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(load, &path).unwrap();
    assert_eq!(original.topology, output(g, load).topology);
    let sub = g.add(subdivide(Method::Simple, 1), Some(load));
    assert_eq!(output(g, sub).topology.loose.len(), 2);
    let edge = filters::attribute(g, id, Edge, &[(12, 1.)]);
    let strip = g.add(
        Kind::Extrude(Extrude {
            direction: Direction::X,
            ..Default::default()
        }),
        Some(edge),
    );
    assert!(output(g, strip).topology.loose.is_empty());
    assert_eq!(counts(g, strip), [11, 16, 7]);
}

#[test]
fn shortcut_chain_models_the_selected_cap_and_keeps_masks_independent() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    for (key, mods, text) in [
        (Key::I, Modifiers::NONE, "0.2"),
        (Key::E, Modifiers::NONE, ".5"),
        (Key::B, Modifiers::CTRL, "1/10"),
    ] {
        h.key(key, mods);
        h.frame(vec![Event::Text(text.into())]);
        h.key(Key::Enter, Modifiers::NONE);
    }
    let graph = &h.studio.graph;
    let id = h.studio.selected[0];
    assert_eq!(graph.nodes.len(), 7);
    assert!(graph.validate().is_ok());
    closed(&output(graph, id));
    for modifier in graph.nodes.iter().filter(|n| n.kind.masked_modifier()) {
        let attr = modifier.inputs[1].unwrap();
        assert_eq!(graph.attribute_mesh(attr), modifier.inputs[0]);
        assert_eq!(graph.attribute(attr).unwrap().count(), 1);
    }
}

#[test]
fn masks_work_across_obj_uv_seams_and_parameter_edits() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt 0.2 0.5\nvt 0.6 0.5\nf 1/1 2/2 3/3 4/4\nf 4/5 3/6 5/1",
    );
    let attr = filters::attribute(&mut g, src, Face, &[(1, 1.)]);
    let node = g.add(Kind::Inset(Default::default()), Some(attr));
    for kind in [
        Kind::Inset(Default::default()),
        Kind::Extrude(Default::default()),
        Kind::Bevel(Default::default()),
    ] {
        g.get_mut(node).unwrap().kind = kind;
        let out = output(&g, node);
        assert!(out.positions.len() > 5);
        assert_eq!(out.uv_faces.len(), out.topology.faces.len());
        assert!(out.uv_faces.iter().flatten().all(Option::is_some));
        out.validate().unwrap();
    }
}

#[test]
fn menu_modifiers_expose_parameters_and_smooth_supports_a_thousand_passes() {
    for (name, property) in [
        ("Extrude", "Distance"),
        ("Inset", "Thickness"),
        ("Bevel", "Width"),
    ] {
        let mut h = transforms::cube();
        let cube = h.studio.selected[0];
        let id = h.add(name);
        assert_eq!(h.studio.graph.get(id).unwrap().inputs, [Some(cube), None]);
        h.label(property);
        assert!(counts(&h.studio.graph, id)[0] > 8);
    }
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let mask = filters::attribute(&mut h.studio.graph, cube, Vertex, &[(0, 1.)]);
    h.studio.selected = vec![mask];
    h.frame(vec![]);
    let id = h.add("Smooth Attribute");
    h.frame(vec![
        Event::PointerMoved(pos2(1280., h.label("Iterations").y)),
        Event::Paste("1000".into()),
    ]);
    assert!(matches!(
        h.studio.graph.get(id).unwrap().kind,
        Kind::SmoothAttribute(Smooth {
            iterations: 1000,
            ..
        })
    ));
    assert_eq!(h.studio.graph.evaluated_attribute(id).unwrap().count(), 8);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("smooth.uv");
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    let Kind::SmoothAttribute(s) = &mut h.studio.graph.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(s.iterations, 1000);
    s.iterations = 1001;
    assert!(h.studio.graph.validate().is_err());
}
