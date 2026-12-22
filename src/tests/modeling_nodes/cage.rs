use super::{
    surface::{close, positions},
    *,
};
use crate::{modeling::MeshDeform, tests::filters::attribute};

fn cage(g: &mut Graph, source: NodeId, target: NodeId, deform: NodeId) -> NodeId {
    g.add_from_selection(
        Kind::MeshDeform(Default::default()),
        &[source, target, deform],
    )
}

fn shift(g: &mut Graph, source: NodeId, z: f32) -> NodeId {
    g.add(
        Kind::Transform(Transform {
            translation: [0., 0., z],
            ..Default::default()
        }),
        Some(source),
    )
}

#[test]
fn cage_reproduces_affine_motion_inside_and_on_boundary_and_pins_exterior() {
    let mut g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::CUBE), None);
    let target = g.add(
        Kind::Transform(Transform {
            translation: [1., -2., 3.],
            rotation: [60., -15., 90.],
            scale: [1.75, 0.5, 2.25],
            ..Default::default()
        }),
        Some(source),
    );
    let deform = imported(
        &mut g,
        "v 0.1 0.3 -0.5\nv 1 1 1\nv 0.4 1 1\nv 0.2 0.6 -1\nv 1.01 0 0\nv -0.99999 0 0\nf 1 2 3\nf 4 5 6\n",
    );
    let before = positions(&g, deform);
    let matrix = g.evaluate_node(target).parts[0].model;
    let id = cage(&mut g, source, target, deform);
    let result = positions(&g, id);
    assert_eq!(g.models.error(id, 0), None);
    assert_eq!(g.models.cage_bound_count(id), Some(5));
    assert_eq!(g.evaluate().parts.len(), 1);
    assert_eq!(counts(&g, id), counts(&g, deform));
    for (i, &v) in before.iter().enumerate() {
        close(
            result[i],
            if i == 4 {
                v
            } else {
                matrix.transform_point3(v)
            },
        );
    }
    let scene = g.evaluate_node(id);
    assert_eq!(scene.parts[0].key, g.evaluate_node(deform).parts[0].key);
    assert!(Arc::ptr_eq(
        &scene.parts[0].deformations[0].positions,
        &g.evaluate_node(id).parts[0].deformations[0].positions
    ));
    g.get_mut(id).unwrap().kind = Kind::MeshDeform(MeshDeform { strength: 0. });
    assert_eq!(positions(&g, id), before);
    assert!(g.validate().is_ok());
}

#[test]
fn cube_corner_bends_interior_symmetrically_and_weights_multiply_strength() {
    let mut g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::CUBE), None);
    let corner = attribute(&mut g, source, Element::Vertex, &[(7, 1.)]);
    let target = shift(&mut g, corner, 2.);
    let deform = imported(&mut g, "v 0 0 0\nv 0 0 1\nv 1 1 1\nf 1 2 3\n");
    let mask = attribute(&mut g, deform, Element::Vertex, &[(0, 0.5), (2, 1.)]);
    let id = cage(&mut g, source, target, mask);
    assert_eq!(
        g.get(id).unwrap().inputs,
        [Some(source), Some(target), Some(deform), Some(mask)]
    );
    let result = positions(&g, id);
    close(result[0], Vec3::Z * 0.125);
    close(result[1], Vec3::Z);
    close(result[2], Vec3::new(1., 1., 3.));
    g.disconnect(id, 3);
    close(positions(&g, id)[0], Vec3::Z * 0.25);
    close(positions(&g, id)[1], Vec3::Z * 1.5);
    assert!(g.connect(mask, id, 3));
    g.get_mut(id).unwrap().kind = Kind::MeshDeform(MeshDeform { strength: -0.5 });
    close(positions(&g, id)[0], Vec3::NEG_Z * 0.0625);
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(positions(&g, id), positions(&g, deform));
    assert!(g.connect(corner, id, 3));
    assert!(g.modifier_mask(g.get(id).unwrap()).is_err());
    assert_eq!(positions(&g, id), positions(&g, deform));
    let face = attribute(&mut g, deform, Element::Face, &[(0, 1.)]);
    assert!(!g.connect(face, id, 3));
    assert!(g.validate().is_ok());
}

#[test]
fn tetrahedron_uses_volume_coordinates_and_rebinds_after_input_edits() {
    let mut g = Graph::empty();
    let source = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 2 3 4\nf 1 4 3\n",
    );
    let top = attribute(&mut g, source, Element::Vertex, &[(3, 1.)]);
    let target = shift(&mut g, top, 2.);
    let base = imported(
        &mut g,
        "v 0.1 0.2 0.3\nv 0.5 0.2 0.3\nv 0.5 0.5 0.5\nf 1 2 3\n",
    );
    let deform = shift(&mut g, base, 0.);
    let id = cage(&mut g, source, target, deform);
    let moved = positions(&g, id);
    assert_eq!(g.models.error(id, 0), None);
    close(moved[0], Vec3::new(0.1, 0.2, 0.9));
    close(moved[1], Vec3::new(0.5, 0.2, 0.9));
    // Outside the tetrahedron but inside its bounding box.
    close(moved[2], Vec3::splat(0.5));
    let Kind::Transform(t) = &mut g.get_mut(target).unwrap().kind else {
        panic!()
    };
    t.translation[2] = 3.;
    close(positions(&g, id)[0], Vec3::new(0.1, 0.2, 1.2));
    let Kind::Transform(t) = &mut g.get_mut(deform).unwrap().kind else {
        panic!()
    };
    t.translation[2] = 0.2;
    close(positions(&g, id)[0], Vec3::new(0.1, 0.2, 2.));
    assert_eq!(g.models.cage_bound_count(id), Some(1));
}

#[test]
fn open_or_incompatible_cage_reports_and_passes_through_until_fixed() {
    let mut g = Graph::empty();
    let open = imported(&mut g, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
    let target = shift(&mut g, open, 1.);
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let edit = shift(&mut g, cube, 2.);
    let deform = g.add(Kind::Source(Primitive::Cube { size: 0.5 }), None);
    let original = positions(&g, deform);
    let id = cage(&mut g, open, target, deform);
    assert_eq!(positions(&g, id), original);
    assert!(g.models.error(id, 0).unwrap().contains("closed"));
    assert!(g.connect(cube, id, 0));
    assert_eq!(positions(&g, id), original);
    assert!(g.models.error(id, 0).unwrap().contains("connectivity"));
    assert!(g.connect(edit, id, 1));
    close(positions(&g, id)[0], original[0] + 2. * Vec3::Z);
    assert_eq!(g.models.error(id, 0), None);
    g.disconnect(id, 0);
    assert_eq!(positions(&g, id), original);
    assert!(g.models.error(id, 0).unwrap().contains("Source"));
    assert!(g.connect(cube, id, 0));
    let next = shift(&mut g, id, 1.);
    g.remove(&[id]);
    assert_eq!(g.get(next).unwrap().primary_input(), Some(deform));
    assert!(g.validate().is_ok());
}

#[test]
fn concave_cage_pins_the_notch_and_preserves_affine_motion() {
    let mut g = Graph::empty();
    let source = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 1 0\nv 1 1 0\nv 1 2 0\nv 0 2 0\n\
         v 0 0 1\nv 2 0 1\nv 2 1 1\nv 1 1 1\nv 1 2 1\nv 0 2 1\n\
         f 6 5 4 3 2 1\nf 7 8 9 10 11 12\nf 1 2 8 7\nf 2 3 9 8\n\
         f 3 4 10 9\nf 4 5 11 10\nf 5 6 12 11\nf 6 1 7 12\n",
    );
    let target = g.add(
        Kind::Transform(Transform {
            scale: [0.5, 1.8, 1.],
            rotation: [25., 45., 12.],
            ..Default::default()
        }),
        Some(source),
    );
    let deform = imported(
        &mut g,
        "v 1.5 0.4 0.5\nv 0.5 1.5 0.2\nv 1.5 1.5 0.5\nf 1 2 3\n",
    );
    let id = cage(&mut g, source, target, deform);
    let matrix = g.evaluate_node(target).parts[0].model;
    let before = positions(&g, deform);
    let result = positions(&g, id);
    assert_eq!(g.models.error(id, 0), None);
    assert_eq!(g.models.cage_bound_count(id), Some(2));
    close(result[0], matrix.transform_point3(before[0]));
    close(result[1], matrix.transform_point3(before[1]));
    close(result[2], before[2]);
}

#[test]
fn separate_cage_components_and_joined_deform_parts_stay_independent() {
    let mut g = Graph::empty();
    let left = g.add(Kind::Source(Primitive::CUBE), None);
    let right = g.add(Kind::Source(Primitive::CUBE), None);
    let moved = shift(&mut g, right, 4.);
    let source = g.add(Kind::JoinMesh, None);
    assert_eq!(
        g.get(source).unwrap().inputs,
        [Some(left), Some(moved), None]
    );
    let mask = attribute(&mut g, source, Element::Vertex, &[(7, 1.)]);
    let target = shift(&mut g, mask, 2.);
    g.get_mut(target).unwrap().visible = false;
    let a = g.add(Kind::Source(Primitive::Cube { size: 0.25 }), None);
    let b = g.add(Kind::Source(Primitive::Cube { size: 0.25 }), None);
    let shifted = shift(&mut g, b, 4.);
    let deform = g.add(Kind::JoinMesh, None);
    assert_eq!(
        g.get(deform).unwrap().inputs,
        [Some(a), Some(shifted), None]
    );
    let id = cage(&mut g, source, target, deform);
    let rest = positions(&g, deform);
    let moved = positions(&g, id);
    assert_eq!(g.models.error(id, 0), None);
    assert_eq!(g.models.cage_bound_count(id), Some(16));
    assert_eq!(moved[..8], rest[..8]);
    assert!(moved[8..].iter().zip(&rest[8..]).all(|(m, r)| m.z > r.z));
    let influence = attribute(&mut g, deform, Element::Vertex, &[(0, 0.5)]);
    assert!(g.connect(influence, id, 3));
    let weighted = positions(&g, id);
    assert_eq!(weighted[9..], rest[9..]);
    close(weighted[8], rest[8].lerp(moved[8], 0.5));
}

#[test]
fn mesh_deform_search_connections_undo_and_save_round_trip() {
    let mut h = transforms::cube();
    let source = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let target = shift(g, source, 2.);
    let deform = imported(g, "v 0 0 0\nv 0 1 0\nv 2 0 0\nf 1 2 3\n");
    let mask = attribute(g, deform, Element::Vertex, &[(0, 0.5), (1, 1.)]);
    h.studio.selected = vec![source, target, deform, mask];
    h.frame(vec![]);
    let at = h.rect("canvas").center_bottom() - vec2(0., 35.);
    h.tab_search(at, "mesh deform");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let node = h.studio.graph.get(id).unwrap();
    assert!(matches!(node.kind, Kind::MeshDeform(_)));
    assert_eq!(
        node.inputs,
        [Some(source), Some(target), Some(deform), Some(mask)]
    );
    h.label("Bound vertices");
    h.label("Outside cage");
    h.label("Weighted vertices");
    h.click(pos2(1280., h.label("Strength").y));
    h.frame(vec![Event::Text("0.5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    close(positions(&h.studio.graph, id)[0], Vec3::Z * 0.5);
    h.key(Key::Z, Modifiers::COMMAND);
    close(positions(&h.studio.graph, id)[0], Vec3::Z);
    h.key(Key::Y, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cage.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(h.studio.graph, loaded.graph);
    close(positions(&loaded.graph, id)[0], Vec3::Z * 0.5);
    loaded.graph.get_mut(id).unwrap().kind = Kind::MeshDeform(MeshDeform { strength: f32::NAN });
    assert!(loaded.graph.validate().is_err());
}
