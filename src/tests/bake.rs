use super::*;
mod preservation;
use crate::{
    geometry::splines::SplineType,
    graph::MeshData,
    viewport::{MeshCache, Mode},
};
use glam::Mat4;
use std::sync::Arc;

fn data(g: &Graph, id: NodeId) -> &MeshData {
    let Kind::Mesh(Some(mesh)) = &g.get(id).unwrap().kind else {
        panic!("expected a baked Mesh")
    };
    mesh
}

fn translate(x: f32) -> Kind {
    Kind::Transform(Transform {
        translation: [x, 0., 0.],
        ..Default::default()
    })
}

#[test]
fn branch_tips_are_baked_once_with_applied_masks_and_no_live_dependencies() {
    let mut g = Graph::empty();
    let first = g.add(Kind::Source(Primitive::CUBE), None);
    let attr = filters::attribute(&mut g, first, Element::Vertex, &[(0, 0.5)]);
    let deform = g.add(translate(4.), Some(attr));
    let moved = g.add(translate(6.), Some(deform));
    let material = Material {
        color: [252, 205, 128],
        ..Default::default()
    };
    let surface = g.add(Kind::Material(material), Some(moved));
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let second = g.add(translate(-4.), Some(other));
    let unrelated = g.add(Kind::Source(Primitive::CUBE), None);
    let mesh = g
        .bake_mesh(&[surface, first, attr, deform, second, second, other])
        .unwrap();
    let node = g.get(mesh).unwrap();
    assert!(node.inputs.is_empty() && node.visible);
    assert_eq!(node.name, "Mesh");
    assert!(g.get(unrelated).unwrap().visible);
    assert!(!g.get(surface).unwrap().visible && !g.get(second).unwrap().visible);
    assert_eq!(g.get(surface).unwrap().inputs, [Some(moved)]);
    let scene = g.evaluate_node(mesh);
    assert_eq!(scene.parts.len(), 1);
    let part = &scene.parts[0];
    assert_eq!(part.model, Mat4::IDENTITY);
    assert!(part.deformations.is_empty());
    assert_eq!(part.material.color, material.color);
    let baked = data(&g, mesh).geometry.clone();
    assert_eq!(baked.positions.len(), 16);
    assert_eq!(baked.topology.faces.len(), 12);
    assert!(baked.topology.faces.iter().all(|face| face.len() == 4));
    assert_eq!(baked.positions[0], [7., -1., -1.]);
    assert_eq!(baked.positions[8], [-5., -1., -1.]);
    g.get_mut(moved).unwrap().kind = translate(300.);
    g.remove(&[first, attr, deform, moved, surface, other, second]);
    assert_eq!(data(&g, mesh).geometry, baked);
    let copy = g.duplicate(&[mesh])[0];
    assert_eq!(g.get(copy).unwrap().name, "Mesh.001");
    let edit = filters::attribute(&mut g, copy, Element::Vertex, &[(8, 1.)]);
    let changed = g.add(translate(8.), Some(edit));
    let scene = g.evaluate_node(changed);
    let moved = MeshCache::default().update(&scene, None);
    assert_eq!(moved.vertices[8].position[0], 3.);
    assert_eq!(data(&g, mesh).geometry.positions[8][0], -5.);
    g.validate().unwrap();
}

#[test]
fn bake_preserves_mirrored_ngons_uv_corners_and_loose_edges_across_joins() {
    use crate::obj::{ObjMesh, Polygon};
    let mut g = Graph::empty();
    let source = ObjMesh::generated(
        vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 1., 0.],
            [1., 2., 0.],
            [0., 1., 0.],
            [0., 1., 1.],
        ],
        vec![Polygon::from_slice(&[0, 1, 2, 3, 4])],
        vec![[4, 5]],
        vec![[0., 0.], [0.5, 0.], [1., 1.]],
        vec![Polygon::from_slice(&[
            Some(0),
            None,
            Some(1),
            None,
            Some(2),
        ])],
    )
    .unwrap();
    let a = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(source)))), None);
    let mirrored = g.add(
        Kind::Transform(Transform {
            scale: [-1., 1., 1.],
            ..Default::default()
        }),
        Some(a),
    );
    let b = g.duplicate(&[a])[0];
    g.get_mut(b).unwrap().visible = true;
    g.get_mut(b).unwrap().position[0] = 500.;
    let joined = g.add(Kind::JoinMesh, None);
    let baked = g.bake_mesh(&[mirrored, b, joined]).unwrap();
    let geometry = &data(&g, baked).geometry;
    assert_eq!(geometry.positions[1], [-2., 0., 0.]);
    assert_eq!(&geometry.topology.faces[0][..], &[0, 4, 3, 2, 1]);
    assert_eq!(&geometry.topology.faces[1][..], &[6, 7, 8, 9, 10]);
    assert_eq!(
        &geometry.uv_faces[0][..],
        &[Some(0), Some(2), None, Some(1), None]
    );
    assert_eq!(
        &geometry.uv_faces[1][..],
        &[Some(3), None, Some(4), None, Some(5)]
    );
    assert_eq!(geometry.topology.loose, [[4, 5], [10, 11]]);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bake.obj");
    let save = g.add(Kind::SaveObj(None), Some(baked));
    g.save_obj(save, &file).unwrap();
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("l 11 12"));
    assert!(text.contains("f 1/1 5/3 4 3/2 2"));
}

#[test]
fn empty_mesh_is_a_reusable_destination_and_errors_are_atomic() {
    let mut g = Graph::empty();
    let blank = g.add(Kind::Mesh(None), None);
    let other = g.add(Kind::Mesh(None), None);
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let missing = g.add(Kind::Source(Primitive::Obj(None)), None);
    let output = g.add(translate(2.), Some(blank));
    g.rename(blank, "Baked geometry");
    let before = g.clone();
    for selection in [
        vec![],
        vec![blank],
        vec![cube, blank, other],
        vec![blank, cube, missing],
        vec![blank, output],
    ] {
        assert!(g.bake_mesh(&selection).is_err());
        assert_eq!(g, before);
    }
    assert!(g.evaluate_node(output).parts.is_empty());
    assert_eq!(g.bake_mesh(&[blank, cube]), Ok(blank));
    assert_eq!(g.nodes.len(), before.nodes.len());
    assert_eq!(g.get(blank).unwrap().name, "Baked geometry");
    assert_eq!(
        g.get(blank).unwrap().position,
        before.get(blank).unwrap().position
    );
    assert_eq!(g.evaluate_node(output).counts(), (8, 12));
    let newer = g.bake_mesh(&[blank]).unwrap();
    assert_ne!(blank, newer);
    g.validate().unwrap();
}

#[test]
fn curves_bake_at_resolution_with_closed_seams_and_correct_mesh_offsets() {
    let mut g = Graph::empty();
    let mut bezier = crate::geometry::splines::Spline::new(SplineType::Bezier);
    bezier.resolution = 4;
    bezier.cyclic = true;
    let id = g.add(Kind::Spline(Arc::new(bezier)), None);
    let moved = g.add(translate(3.), Some(id));
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let result = g.bake_mesh(&[id, moved, cube]).unwrap();
    assert!(!g.is_curve(result));
    let mesh = &data(&g, result).geometry;
    assert_eq!(mesh.positions.len(), 28);
    assert_eq!(mesh.positions[0], [0.5, 0., 1.8]);
    assert_eq!(mesh.topology.loose.len(), 20);
    assert_eq!(mesh.topology.loose[19], [19, 0]);
    assert!(
        mesh.topology
            .faces
            .iter()
            .flatten()
            .all(|&v| (20..28).contains(&v))
    );
    let scene = g.evaluate_node(result);
    let display = MeshCache::default().update(&scene, None);
    assert_eq!(display.loose.len(), 20);
    g.validate().unwrap();
}

#[test]
fn editor_bake_fills_selected_mesh_undo_redo_and_project_roundtrip() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let blank = h.add("Mesh");
    h.label("Empty mesh");
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(h.node(cube).center());
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let before = h.studio.graph.clone();
    h.click(h.label("Bake"));
    assert_eq!(h.studio.selected, [blank]);
    h.label("Mesh data");
    assert_eq!(data(&h.studio.graph, blank).geometry.positions.len(), 8);
    let after = h.studio.graph.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
    h.frame(vec![Event::PointerMoved(h.rect("canvas").center())]);
    h.key(Key::B, Modifiers::CTRL);
    let next = h.studio.selected[0];
    assert_ne!(blank, next);
    assert_eq!(h.studio.graph.get(next).unwrap().name, "Mesh.001");
    assert_eq!(h.studio.objects.mode(next), Mode::Object);
    assert_eq!(h.studio.graph.evaluate().counts(), (8, 12));
    h.studio.graph.remove(&[cube, blank]);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("baked.uv");
    h.studio.save_project(&file).unwrap();
    let mut saved = Studio::default();
    saved.load_project(&file).unwrap();
    assert_eq!(saved.graph, h.studio.graph);
    assert_eq!(saved.graph.evaluate().counts(), (8, 12));
}

#[test]
fn baked_edge_path_is_pickable_in_solid_view() {
    let mut h = transforms::cube();
    h.studio.graph.clear();
    let line = h.studio.graph.add(Kind::spline(SplineType::Polyline), None);
    let baked = h.studio.graph.bake_mesh(&[line]).unwrap();
    h.studio.camera=serde_json::from_str(r#"{"yaw":0.0,"pitch":0.0,"distance":10.0,"target":[0.0,0.0,0.6],"ortho":true,"grid":true,"wire":false}"#).unwrap();
    h.studio.selected.clear();
    h.frame(vec![]);
    let point = h.rect("orbit").center() + vec2(40., 40. * 0.52 / 1.25);
    h.click(point);
    assert_eq!(h.studio.selected, [baked]);
}
