use super::*;
use crate::{graph::Scene, viewport::MeshCache};
use glam::Vec3;
use std::sync::Arc;

mod pairings;

fn blend() -> Kind {
    Kind::BlendShape(Default::default())
}

fn shape(g: &mut Graph, source: NodeId, translation: [f32; 3]) -> NodeId {
    g.add_transform(
        source,
        Transform {
            translation,
            ..Default::default()
        },
        None,
    )
}

fn set(g: &mut Graph, id: NodeId, target: NodeId, value: f32) {
    let Kind::BlendShape(settings) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    settings.mix.weights.insert(target, value);
}

fn weight(g: &Graph, id: NodeId, target: NodeId) -> f32 {
    g.get(id).unwrap().shape_weight(target)
}

fn points(scene: &Scene) -> Vec<Vec3> {
    let mesh = MeshCache::default().update(scene, None);
    mesh.vertices
        .iter()
        .map(|v| {
            scene.parts[v.part as usize]
                .model
                .transform_point3(v.position.into())
        })
        .collect()
}

fn shifted(g: &Graph, id: NodeId, base: NodeId, by: Vec3) {
    let p = points(&g.evaluate_node(id));
    let rest = points(&g.evaluate_node(base));
    assert_eq!(p.len(), rest.len());
    for (x, y) in p.into_iter().zip(rest) {
        assert!(x.abs_diff_eq(y + by, 1e-5), "{x:?} vs {y:?} + {by:?}");
    }
}

#[test]
fn additive_targets_use_one_rest_pose_and_keep_base_identity_and_material() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let base = shape(&mut g, cube, [3., -4., 1.]);
    let rest = g.evaluate_node(base);
    // Fork each target from the same base instead of inserting modifiers in series.
    let [a, b, c, d] =
        [[2., 0., 0.], [0., 4., 0.], [0., 0., 2.], [-1., 0., 0.]].map(|translation| {
            let branch = g.add(
                Kind::Transform(Transform {
                    translation,
                    ..Default::default()
                }),
                None,
            );
            assert!(g.connect(base, branch, 0));
            branch
        });
    let extra = g.add(
        Kind::Material(Material {
            color: [255, 0, 0],
            ..Default::default()
        }),
        Some(d),
    );
    let id = g.add_from_selection(blend(), &[base, a, b, c, extra]);
    assert_eq!(
        g.get(id).unwrap().inputs,
        [Some(base), Some(a), Some(b), Some(c), Some(extra), None]
    );
    assert_eq!(g.get(id).unwrap().input_socket_count(), 3);
    assert_eq!(g.evaluate().parts.len(), 1);
    shifted(&g, id, base, Vec3::ZERO);
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    set(&mut g, id, a, 1.);
    assert_eq!(points(&g.evaluate_node(id)), points(&g.evaluate_node(a)));
    set(&mut g, id, a, 0.5);
    set(&mut g, id, b, 0.25);
    set(&mut g, id, c, 1.);
    set(&mut g, id, extra, 1.);
    shifted(&g, id, base, Vec3::new(0., 1., 2.));
    let result = g.evaluate_node(id);
    assert_eq!(result.parts[0].key, rest.parts[0].key);
    assert_eq!(result.parts[0].material, rest.parts[0].material);
    assert_eq!(result.parts[0].owner, id);
    let again = g.evaluate_node(id);
    assert!(Arc::ptr_eq(
        &again.parts[0].deformations[0].positions,
        &result.parts[0].deformations[0].positions
    ));
    let Kind::Transform(t) = &mut g.get_mut(b).unwrap().kind else {
        panic!()
    };
    t.translation[1] = 8.;
    shifted(&g, id, base, Vec3::new(0., 2., 2.));
    set(&mut g, id, a, 0.);
    shifted(&g, id, base, Vec3::new(-1., 2., 2.));
    assert!(g.validate().is_ok());
}

#[test]
fn sparse_edits_mix_per_vertex_and_follow_live_previews() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let rest = points(&g.evaluate_node(mesh));
    let mask = filters::attribute(&mut g, mesh, Element::Vertex, &[(0, 1.), (1, 0.5)]);
    let a = shape(&mut g, mask, [0., 2., 0.]);
    let b = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 4.],
            ..Default::default()
        }),
        None,
    );
    assert!(g.connect(mesh, b, 0));
    let id = g.add_from_selection(blend(), &[mesh, a, b]);
    set(&mut g, id, a, 0.5);
    set(&mut g, id, b, 0.25);
    let before = points(&g.evaluate_node(id));
    assert_eq!(before[0], rest[0] + Vec3::new(0., 1., 1.));
    assert_eq!(before[1], rest[1] + Vec3::new(0., 0.5, 1.));
    assert_eq!(before[2], rest[2] + Vec3::Z);
    let transform = Transform {
        translation: [4., 0., 0.],
        ..Default::default()
    };
    let preview = points(&g.viewport_scene(Some(id), &[(b, transform)]));
    assert_eq!(preview[0], rest[0] + Vec3::new(1., 1., 0.));
    assert_eq!(points(&g.evaluate_node(id)), before);
    let downstream = shape(&mut g, id, [1., 0., 0.]);
    assert!(g.connect(mask, downstream, 1));
    assert!(g.transform_mask(g.get(downstream).unwrap()).is_ok());
    let after = points(&g.evaluate_node(downstream));
    assert_eq!(after[0], before[0] + Vec3::X);
    assert_eq!(after[2], before[2]);
    g.remove(&[id]);
    assert_eq!(g.get(downstream).unwrap().primary_input(), Some(mesh));
}

#[test]
fn bad_shapes_do_not_break_valid_shapes_and_recover_when_replaced() {
    let mut g = Graph::empty();
    let id = g.add(blend(), None);
    assert_eq!(g.get(id).unwrap().inputs, [None, None]);
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let a = shape(&mut g, mesh, [0., 0., 1.]);
    let b = g.add(Kind::Source(Primitive::Tube(Tube::TORUS)), None);
    let empty = g.add(Kind::Mesh(None), None);
    let curve = g.add(Kind::Curve(Default::default()), None);
    let attr = g.add(Kind::attribute(Element::Vertex), Some(mesh));
    let bone = g.add(Kind::Bone(Default::default()), None);
    for invalid in [attr, curve, bone, id] {
        assert!(!g.connect(invalid, id, 0));
        assert!(!g.connect(invalid, id, 1));
    }
    assert!(g.connect(a, id, 1));
    assert!(!g.connect(a, id, 1));
    assert!(g.connect(b, id, 1));
    assert!(g.connect(empty, id, 1));
    assert!(g.evaluate_node(id).parts.is_empty());
    assert!(g.connect(mesh, id, 0));
    assert!(!g.connect(mesh, id, 1));
    for target in [a, b, empty] {
        set(&mut g, id, target, 1.);
    }
    shifted(&g, id, mesh, Vec3::Z);
    assert!(
        g.models
            .shape_error(id, b)
            .unwrap()
            .contains("vertex indices")
    );
    assert!(
        g.models
            .shape_error(id, empty)
            .unwrap()
            .contains("no geometry")
    );
    set(&mut g, id, empty, 0.);
    g.get_mut(b).unwrap().kind = Kind::Source(Primitive::CUBE);
    shifted(&g, id, mesh, Vec3::Z);
    assert!(g.models.error(id, 0).is_none());
    let after = shape(&mut g, id, [3., 0., 0.]);
    assert!(!g.connect(after, id, 1));
    g.validate().unwrap();
}

#[test]
fn joined_base_accepts_single_mesh_target_and_restores_each_part() {
    let mut g = Graph::empty();
    let a = g.add(Kind::Source(Primitive::CUBE), None);
    let b = g.add(Kind::Source(Primitive::CUBE), None);
    let shifted_b = shape(&mut g, b, [5., 0., 0.]);
    let base = g.add(Kind::JoinMesh, None);
    assert_eq!(
        &g.get(base).unwrap().inputs[..2],
        &[Some(a), Some(shifted_b)]
    );
    let moved = shape(&mut g, base, [0., 2., 0.]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joined.obj");
    let save = g.add(Kind::SaveObj(None), Some(moved));
    g.save_obj(save, &path).unwrap();
    let target = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(target, &path).unwrap();
    let id = g.add_from_selection(blend(), &[base, target]);
    set(&mut g, id, target, 0.5);
    shifted(&g, id, base, Vec3::Y);
    assert_eq!(g.evaluate_node(id).parts.len(), 2);
    assert!(g.models.error(id, 0).is_none());
}

#[test]
fn weights_stay_with_their_target_through_disconnect_copy_and_save() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let a = shape(&mut g, mesh, [1., 0., 0.]);
    let b = g.add(
        Kind::Transform(Transform {
            translation: [0., 2., 0.],
            ..Default::default()
        }),
        None,
    );
    assert!(g.connect(mesh, b, 0));
    let id = g.add_from_selection(blend(), &[mesh, a, b]);
    set(&mut g, id, a, 0.25);
    set(&mut g, id, b, 0.5);
    g.rename(b, "Smile");
    let edit = shape(&mut g, b, [2., 0., 0.]);
    g.validate().unwrap();
    assert_eq!(weight(&g, id, edit), 0.5);
    shifted(&g, id, mesh, Vec3::new(1.25, 1., 0.));
    g.remove(&[edit]);
    assert_eq!(weight(&g, id, b), 0.5);
    let [copy, second]: [NodeId; 2] = g.duplicate(&[id, b]).try_into().unwrap();
    assert_eq!(weight(&g, copy, second), 0.5);
    assert_eq!(weight(&g, copy, a), 0.25);
    assert_eq!(weight(&g, copy, b), 0.);
    g.disconnect(id, 1);
    assert_eq!(g.get(id).unwrap().inputs, [Some(mesh), Some(b), None]);
    shifted(&g, id, mesh, Vec3::Y);
    assert!(g.connect(a, id, 1));
    assert_eq!(weight(&g, id, a), 0.);
    g.remove(&[b]);
    assert_eq!(g.get(id).unwrap().inputs, [Some(mesh), Some(a), None]);
    shifted(&g, copy, mesh, Vec3::new(0.25, 1., 0.));
    g.validate().unwrap();
    let loaded: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    loaded.validate().unwrap();
    assert_eq!(g, loaded);
    set(&mut g, id, mesh, 1.);
    assert!(g.validate().is_err());
    g.get_mut(id).unwrap().kind = blend();
    set(&mut g, id, a, 1.1);
    assert!(g.validate().is_err());
}

#[test]
fn search_group_wiring_weight_controls_and_undo_work_in_editor() {
    let mut h = transforms::cube();
    let base = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = shape(g, base, [1., 0., 0.]);
    let b = shape(g, base, [0., 2., 0.]);
    g.rename(a, "Blink");
    g.rename(b, "Smile");
    h.frame(vec![]);
    let at = h.rect("canvas").center_bottom() - vec2(0., 40.);
    h.tab_search(at, "blendshape deformer");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    let id = h.studio.selected[0];
    for (node, x, y) in [
        (base, -215., 0.),
        (a, 0., 0.),
        (b, 215., 0.),
        (id, 0., 170.),
    ] {
        h.studio.graph.get_mut(node).unwrap().position = [x, y];
    }
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let to = h.node(id).center_top();
    for n in [a, b] {
        h.drag(PointerButton::Primary, h.node(n).center_bottom(), to);
    }
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(base), Some(a), Some(b), None]
    );
    let column = h.label("Weight");
    let y = h
        .labels
        .iter()
        .find(|(t, p)| t == "Smile" && p.y > column.y)
        .unwrap()
        .1
        .y;
    let pos = pos2(column.x + 12., y);
    h.drag(PointerButton::Primary, pos, pos + vec2(40., 0.));
    let w = weight(&h.studio.graph, id, b);
    assert!(w > 0.);
    assert_eq!(weight(&h.studio.graph, id, a), 0.);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(weight(&h.studio.graph, id, b), 0.);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(weight(&h.studio.graph, id, b), w);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shapes.uv");
    h.studio.save_project(&file).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&file).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    h.drag(PointerButton::Secondary, to, to);
    h.label("Disconnect blend shape");
    h.click(h.label("Blink"));
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(base), Some(b), None]
    );
    assert_eq!(weight(&h.studio.graph, id, b), w);
}
