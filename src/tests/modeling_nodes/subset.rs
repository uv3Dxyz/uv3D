use super::*;
use crate::{
    modeling::SharedVertices::{Original, Subset},
    tests::filters::attribute,
    viewport::Mode,
};
use Element::{Edge, Face, Vertex};

const STRIP: &str = "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 0 1 0\nv 1 1 0\nv 2 1 0\nvt 0 0\nvt .5 0\nvt 1 0\nvt 0 1\nvt .5 1\nvt 1 1\nf 1/1 2/2 5/5 4/4\nf 2/2 3/3 6/6 5/5\n";

#[test]
fn matching_counts_do_not_allow_different_connectivity_or_partial_application() {
    let mut g = Graph::empty();
    let a = imported(&mut g, STRIP);
    let b = imported(&mut g, STRIP);
    let original = g.add(Kind::JoinMesh, None);
    let scene = g.evaluate_node(original);
    let mesh = MeshCache::default().update(&scene, None);
    let mut mask = Attribute {
        domain: Face,
        ..Default::default()
    };
    mask.write(
        &scene,
        &mesh,
        original,
        scene
            .parts
            .iter()
            .map(|p| (p.key.clone(), [(0, 1.)].into()))
            .collect(),
    );
    let selection = g.add(Kind::Attribute(mask), Some(original));
    let sub = g.add(Kind::Subset, Some(selection));
    let edit = raise(&mut g, sub);
    let apply = g.add(Kind::ApplySubset(Subset), Some(edit));
    assert_eq!(g.get(original).unwrap().inputs, [Some(a), Some(b), None]);
    let edited = positions(&g, apply);
    assert_eq!(edited[0].z, 2.);
    assert_eq!(edited[6].z, 2.);
    let bad = imported(&mut g, "v 0 0 4\nv 1 0 4\nv 1 1 4\nv 0 1 4\nf 1 2 3 4\n");
    let good = imported(&mut g, "v 0 0 3\nv 1 0 3\nv 0 1 3\nv 1 1 3\nf 1 2 4 3\n");
    g.get_mut(apply).unwrap().visible = false;
    g.get_mut(good).unwrap().position[0] = -100.;
    let mixed = g.add(Kind::JoinMesh, None);
    assert_eq!(counts(&g, sub), counts(&g, mixed));
    assert!(g.connect(mixed, apply, 1));
    assert_eq!(positions(&g, apply), positions(&g, original));
    assert!(g.models.error(apply, 0).unwrap().contains("topology"));
    assert!(g.get(mixed).unwrap().uses(bad));
    assert!(g.validate().is_ok());
}

#[test]
fn filtering_join_parts_keeps_upstream_loop_cut_part_indices() {
    let mut g = Graph::empty();
    g.add(Kind::Source(Primitive::CUBE), None);
    g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, None);
    let cut = g.add(
        Kind::LoopCut(LoopCut {
            part: 2,
            ..Default::default()
        }),
        Some(join),
    );
    assert_eq!(counts(&g, cut), [20, 32, 16]);
    let selection = attribute(
        &mut g,
        cut,
        Face,
        &(0..10).map(|i| (i, 1.)).collect::<Vec<_>>(),
    );
    let sub = g.add(Kind::Subset, Some(selection));
    assert_eq!(counts(&g, sub), [12, 20, 10]);
    assert_eq!(g.evaluate_node(sub).parts[0].key.slots, [1]);
    let edit = raise(&mut g, sub);
    let apply = g.add(Kind::ApplySubset(Original), Some(edit));
    let mut expected = positions(&g, cut);
    for p in &mut expected[8..] {
        p.z += 2.;
    }
    assert_eq!(positions(&g, apply), expected);
    assert_eq!(positions(&g, apply), expected);
    assert!(g.validate().is_ok());
}

#[test]
fn obj_round_trip_and_sequential_patches_preserve_face_order() {
    let mut g = Graph::empty();
    let src = imported(&mut g, STRIP);
    let left = attribute(&mut g, src, Face, &[(0, 1.)]);
    let sub = g.add(Kind::Subset, Some(left));
    let save = g.add(Kind::SaveObj(None), Some(sub));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("subset.obj");
    g.save_obj(save, &path).unwrap();
    let reloaded = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(reloaded, &path).unwrap();
    let edit = raise(&mut g, reloaded);
    let apply = g.add_from_selection(Kind::ApplySubset(Subset), &[src, edit, left]);
    let mut expected = positions(&g, src);
    for i in [0, 1, 3, 4] {
        expected[i].z += 2.;
    }
    assert_eq!(positions(&g, apply), expected);
    let right = attribute(&mut g, apply, Face, &[(1, 1.)]);
    let sub2 = g.add(Kind::Subset, Some(right));
    let edit2 = raise(&mut g, sub2);
    let apply2 = g.add(Kind::ApplySubset(Subset), Some(edit2));
    for i in [1, 2, 4, 5] {
        expected[i].z += 2.;
    }
    assert_eq!(positions(&g, apply2), expected);
    assert_eq!(counts(&g, apply2), [6, 7, 2]);
    assert!(g.validate().is_ok());
}

fn positions(g: &Graph, id: NodeId) -> Vec<Vec3> {
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let mut out = Vec::new();
    for r in ranges(&scene) {
        for v in &mesh.vertices[r.first..r.first + r.len(Vertex)] {
            out.push(r.part.model.transform_point3(v.position.into()));
        }
    }
    out
}

fn raise(g: &mut Graph, id: NodeId) -> NodeId {
    g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 2.],
            ..Default::default()
        }),
        Some(id),
    )
}

#[test]
fn shared_positions_switch_without_changing_original_indices_uvs_or_upstream_mesh() {
    let mut g = Graph::empty();
    let src = imported(&mut g, STRIP);
    let input = g.add(
        Kind::Transform(Transform {
            translation: [4., -1., 2.],
            scale: [2., 1., 0.5],
            rotation: [30., 20., 10.],
            ..Default::default()
        }),
        Some(src),
    );
    let before = positions(&g, input);
    let mask = attribute(&mut g, input, Face, &[(1, 1.)]);
    let extract = g.add(Kind::Subset, Some(mask));
    assert_eq!(counts(&g, extract), [4, 4, 1]);
    let patch = output(&g, extract);
    assert_eq!(patch.topology.faces[0].as_slice(), [0, 1, 3, 2]);
    assert_eq!(
        patch.uv_faces[0].as_slice(),
        [Some(1), Some(2), Some(5), Some(4)]
    );
    assert!(Arc::ptr_eq(&patch, &output(&g, extract)));
    let edited = raise(&mut g, extract);
    let apply = g.add(Kind::ApplySubset(Default::default()), Some(edited));
    assert_eq!(
        g.get(apply).unwrap().inputs,
        [Some(input), Some(edited), Some(mask)]
    );
    for mode in [Subset, Original, Subset] {
        g.get_mut(apply).unwrap().kind = Kind::ApplySubset(mode);
        let after = positions(&g, apply);
        let scene = g.evaluate_node(apply);
        let base = g.evaluate_node(input);
        assert_eq!(scene.parts[0].key, base.parts[0].key);
        assert_eq!(scene.parts[0].shape, base.parts[0].shape);
        for (i, p) in before.iter().enumerate() {
            let moved = matches!(i, 2 | 5) || (mode == Subset && matches!(i, 1 | 4));
            let expected = if moved { *p + 2. * Vec3::Z } else { *p };
            assert!(after[i].distance(expected) < 1e-5, "{mode:?} vertex {i}");
        }
        assert_eq!(positions(&g, input), before);
        assert!(g.models.error(apply, 0).is_none());
    }
    assert!(g.validate().is_ok());
}

#[test]
fn masked_edit_on_joined_subset_transfers_all_domains_and_keeps_unselected_parts() {
    let mut g = Graph::empty();
    let left = g.add(Kind::Source(Primitive::CUBE), None);
    let right = imported(&mut g, STRIP);
    let join = g.add(Kind::JoinMesh, None);
    let mask = attribute(&mut g, join, Face, &[(1, 1.)]);
    let verts = attribute(&mut g, join, Vertex, &[(0, 1.), (5, 0.75)]);
    let edges = attribute(
        &mut g,
        join,
        Edge,
        &(0..7).map(|i| (i, 0.5)).collect::<Vec<_>>(),
    );
    let extract = g.add(Kind::Subset, Some(mask));
    for attr in [verts, edges, mask] {
        assert!(g.connect(attr, extract, 2));
    }
    let scene = g.evaluate_node(extract);
    assert_eq!(scene.parts.len(), 1);
    let key = &scene.parts[0].key;
    assert_eq!(key.slots, [1]);
    assert_eq!(key.source, right);
    let v = g.expose(extract, verts).unwrap();
    let e = g.expose(extract, edges).unwrap();
    let f = g.expose(extract, mask).unwrap();
    let data = g.evaluated_attribute(v).unwrap();
    assert_eq!(data.count(), 1);
    assert_eq!(data.parts[key].value(3), 0.75);
    assert_eq!(g.evaluated_attribute(e).unwrap().count(), 4);
    assert_eq!(g.evaluated_attribute(f).unwrap().parts[key].value(0), 1.);
    let movement = attribute(&mut g, extract, Vertex, &[(3, 1.)]);
    let edited = raise(&mut g, movement);
    let apply = g.add(Kind::ApplySubset(Original), Some(edited));
    let mut expected = positions(&g, join);
    expected[13].z += 2.;
    assert_eq!(positions(&g, apply), expected);
    assert_eq!(g.evaluate_node(apply).parts[0].key.source, left);
    assert_eq!(counts(&g, apply), counts(&g, join));
    let tr = raise(&mut g, apply);
    assert!(g.connect(verts, tr, 1));
    assert!(g.transform_mask(g.get(tr).unwrap()).is_ok());
    assert!(g.validate().is_ok());
}

#[test]
fn wrong_masks_changed_topology_and_disconnected_inputs_leave_the_full_mesh_unchanged() {
    let mut g = Graph::empty();
    let src = imported(&mut g, STRIP);
    let initial = positions(&g, src);
    let a = attribute(&mut g, src, Face, &[(0, 1.)]);
    let b = attribute(&mut g, src, Face, &[(1, 1.)]);
    let vertex = attribute(&mut g, src, Vertex, &[(1, 1.)]);
    let sub = g.add(Kind::Subset, Some(src));
    assert!(g.evaluate_node(sub).parts.is_empty());
    assert!(!g.connect(vertex, sub, 1));
    assert!(g.connect(a, sub, 1));
    let edited = raise(&mut g, sub);
    let apply = g.add(Kind::ApplySubset(Subset), None);
    assert!(g.connect(edited, apply, 1));
    assert_eq!(
        g.get(apply).unwrap().inputs,
        [Some(src), Some(edited), Some(a)]
    );
    assert!(!g.connect(vertex, apply, 2));
    assert!(!g.connect(apply, sub, 0));
    assert!(g.connect(b, apply, 2));
    assert!(g.modifier_mask(g.get(apply).unwrap()).is_err());
    assert_eq!(positions(&g, apply), initial);
    assert!(g.connect(a, apply, 2));
    assert_ne!(positions(&g, apply), initial);
    let split = g.add(subdivide(Method::Simple, 1), Some(edited));
    assert_eq!(g.get(apply).unwrap().inputs[1], Some(split));
    assert_eq!(positions(&g, apply), initial);
    assert!(g.models.error(apply, 0).is_some());
    g.disconnect(apply, 1);
    assert_eq!(positions(&g, apply), initial);
    assert!(g.connect(edited, apply, 1));
    assert_ne!(positions(&g, apply), initial);
    g.disconnect(apply, 2);
    assert_eq!(positions(&g, apply), initial);
    g.disconnect(sub, 1);
    assert!(g.evaluate_node(sub).parts.is_empty());
    assert!(g.validate().is_ok());
}

#[test]
fn face_menu_subset_toggle_undo_and_save_round_trip() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    h.key(Key::F, Modifiers::CTRL);
    h.click(h.label("Subset"));
    h.frame(vec![]);
    let extract = h.studio.selected[0];
    assert_eq!(h.studio.graph.get(extract).unwrap().kind, Kind::Subset);
    assert_eq!(counts(&h.studio.graph, extract), [4, 4, 1]);
    assert_eq!(h.studio.objects.mode(extract), Mode::Edit);
    assert_eq!(h.studio.objects.count(), 1);
    let edit = raise(&mut h.studio.graph, extract);
    h.studio.selected = vec![edit];
    h.frame(vec![]);
    let apply = h.add("Apply Subset");
    let before = positions(&h.studio.graph, cube);
    let moved = positions(&h.studio.graph, apply);
    assert_ne!(moved, before);
    h.click(h.label("Original"));
    assert_eq!(positions(&h.studio.graph, apply), before);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(positions(&h.studio.graph, apply), moved);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(positions(&h.studio.graph, apply), before);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("subset.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    assert_eq!(
        loaded.graph.get(apply).unwrap().kind,
        Kind::ApplySubset(Original)
    );
    assert_eq!(positions(&loaded.graph, apply), before);
}
