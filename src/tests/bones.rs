use super::*;
use crate::{geometry::splines::CurvePrimitive, viewport::Mode};
use glam::Vec3;

fn bone() -> Kind {
    Kind::Bone(Transform::default())
}

#[test]
fn parent_and_display_are_typed_and_only_the_child_display_inherits_the_parent() {
    let mut g = Graph::empty();
    let parent = g.add(
        Kind::Bone(Transform {
            translation: [1., 2., 3.],
            rotation: [0., 0., 90.],
            scale: [2., 3., 1.],
            ..Default::default()
        }),
        None,
    );
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let display = g.add(
        Kind::Material(Material {
            color: [35, 102, 211],
            ..Default::default()
        }),
        Some(mesh),
    );
    let child = g.add_from_selection(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            translation: [1., 0., 0.],
            ..Default::default()
        }),
        &[display, parent],
    );
    assert_eq!(g.get(child).unwrap().inputs, [Some(parent), Some(display)]);
    assert!(g.get(parent).unwrap().visible);
    assert!(!g.get(display).unwrap().visible);
    let scene = g.evaluate();
    assert_eq!(scene.parts.len(), 2);
    assert_eq!(scene.parts[0].owner, parent);
    assert_eq!(scene.parts[0].shape.counts(), (6, 8));
    let p = &scene.parts[1];
    assert_eq!(p.owner, child);
    assert_eq!(p.shape, Primitive::CUBE);
    assert_eq!(p.material.color, [35, 102, 211]);
    assert!(
        p.model
            .transform_point3(Vec3::ZERO)
            .abs_diff_eq(Vec3::new(-2., 4., 3.), 1e-5)
    );
    assert!((p.orientation * Vec3::X).abs_diff_eq(Vec3::Y, 1e-5));
    g.get_mut(parent).unwrap().visible = false;
    assert_eq!(g.evaluate().parts, std::slice::from_ref(p));
    assert!(!g.connect(child, parent, 0));
    assert!(!g.connect(mesh, child, 0));
    assert!(!g.connect(child, parent, 1));
    assert!(!g.connect(parent, display, 0));
    let curve = g.add(Kind::CurvePrimitive(CurvePrimitive::LINE), None);
    assert!(!g.connect(curve, child, 1));
    let mask = g.add(Kind::attribute(Element::Vertex), Some(mesh));
    assert!(!g.connect(mask, child, 1));
    assert!(!g.connect(mask, child, 0));
    let joined = g.add(Kind::JoinMesh, None);
    assert!(!g.connect(child, joined, 0));
    assert!(g.get(child).unwrap().visible);
    g.validate().unwrap();
    let restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(g, restored);
    assert_eq!(restored.evaluate_node(child).parts, std::slice::from_ref(p));
    for (slot, wrong) in [(0, mesh), (1, parent), (1, curve), (0, child)] {
        let mut bad = g.clone();
        bad.get_mut(child).unwrap().inputs[slot] = Some(wrong);
        assert!(bad.validate().is_err());
    }
}

#[test]
fn picking_a_custom_display_selects_and_poses_the_bone() {
    let mut h = transforms::cube();
    let display = h.studio.selected[0];
    let id = h.add("Bone");
    let node = h.studio.graph.get(id).unwrap();
    assert_eq!(node.inputs, [None, Some(display)]);
    assert_eq!(node.input_socket_count(), 3);
    assert!(node.constraint_input(2));
    assert!(!h.studio.graph.get(display).unwrap().visible);
    h.studio.selected.clear();
    h.frame(vec![]);
    h.click(h.rect("orbit").center());
    assert_eq!(h.studio.selected, [id]);
    transforms::begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("0.5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.nodes.len(), 2);
    assert_eq!(h.studio.graph.evaluate().parts[0].model.w_axis.z, 0.5);
    assert_eq!(
        h.studio.graph.evaluate_node(display).parts[0]
            .model
            .w_axis
            .z,
        0.
    );
    assert_eq!(h.studio.selected, [id]);
}

#[test]
fn wiring_a_display_hides_the_original_and_collapsed_bones_keep_finite_normals() {
    let mut g = Graph::empty();
    let parent = g.add(
        Kind::Bone(Transform {
            scale: [0., 1., 1.],
            ..Default::default()
        }),
        None,
    );
    let child = g.add(bone(), Some(parent));
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(g.connect(mesh, child, 1));
    assert!(!g.get(mesh).unwrap().visible);
    let scene = g.evaluate();
    assert_eq!(scene.parts.len(), 2);
    for part in &scene.parts {
        assert!(part.model.inverse().is_finite());
        assert_eq!(part.deformations.len(), 1);
    }
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(g.connect(other, child, 1));
    assert!(g.get(mesh).unwrap().visible);
    assert!(!g.get(other).unwrap().visible);
    g.disconnect(child, 1);
    assert!(g.get(other).unwrap().visible);
    g.validate().unwrap();
}

#[test]
fn copied_bone_chains_rewire_internally_and_disconnect_safely() {
    let mut g = Graph::empty();
    let root = g.add(bone(), None);
    let middle = g.add(bone(), Some(root));
    let display = g.add(Kind::Source(Primitive::CUBE), None);
    let end = g.add_from_selection(bone(), &[middle, display]);
    let ids = g.duplicate(&[root, middle, end]);
    assert_eq!(g.get(ids[2]).unwrap().inputs, [Some(ids[1]), Some(display)]);
    g.remove(&[middle]);
    assert_eq!(g.get(end).unwrap().inputs, [Some(root), Some(display)]);
    g.disconnect(end, 1);
    assert_eq!(g.evaluate_node(end).parts[0].shape.counts(), (6, 8));
    g.remove(&[ids[2]]);
    assert!(g.get(display).unwrap().visible);
    g.validate().unwrap();
}

#[test]
fn selecting_a_chain_transforms_it_once_and_the_preview_includes_descendants() {
    let mut h = transforms::cube();
    let parent = h.studio.graph.add(bone(), None);
    let child = h.studio.graph.add(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            ..Default::default()
        }),
        Some(parent),
    );
    h.studio.selected = vec![parent, child];
    h.frame(vec![]);
    transforms::begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::Text("2".into())]);
    let preview = h.studio.objects.preview_transform(parent).unwrap();
    let scene = h.studio.graph.viewport_scene(None, &[(parent, preview)]);
    let origin = |scene: &crate::graph::Scene| {
        scene
            .parts
            .iter()
            .find(|p| p.owner == child)
            .unwrap()
            .model
            .w_axis
            .truncate()
    };
    assert_eq!(origin(&scene), Vec3::new(2., 1., 0.));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(origin(&h.studio.graph.evaluate()), origin(&scene));
    assert_eq!(h.studio.selected, [parent, child]);
}

#[test]
fn adding_a_child_in_the_editor_and_moving_its_rest_frame_uses_parent_space() {
    let mut h = transforms::cube();
    h.studio.selected.clear();
    h.frame(vec![]);
    let parent = h.add("Bone");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    transforms::begin(&mut h, Key::R, Key::Z, false);
    h.frame(vec![Event::Text("90".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let child = h.add("Bone");
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    let origin = |h: &Harness| {
        h.studio.graph.evaluate_node(child).parts[0]
            .model
            .w_axis
            .truncate()
    };
    assert_eq!(
        h.studio.graph.get(child).unwrap().inputs,
        [Some(parent), None]
    );
    assert!(origin(&h).abs_diff_eq(-Vec3::X, 1e-5));
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(child), Mode::Object);
    transforms::toggle_pivot(&mut h);
    h.label("Pivot Location");
    assert!(h.studio.objects.pivot_edit(child));
    assert_eq!(h.studio.objects.mode(child), Mode::Object);
    h.key(Key::S, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    transforms::begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::Text("1".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(origin(&h).abs_diff_eq(Vec3::ZERO, 1e-5));
    transforms::toggle_pivot(&mut h);
    transforms::begin(&mut h, Key::G, Key::Y, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(origin(&h).abs_diff_eq(Vec3::Y * 2., 1e-5));
    let Kind::Bone(t) = h.studio.graph.get(child).unwrap().kind else {
        panic!()
    };
    assert!(Vec3::from(t.translation).abs_diff_eq(Vec3::X * 2., 1e-5));
    let before = h.studio.graph.clone();
    transforms::begin(&mut h, Key::S, Key::X, false);
    h.frame(vec![Event::Text("3".into())]);
    assert_ne!(
        h.studio.objects.preview_transform(child).unwrap().scale,
        [1.; 3]
    );
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.selected, [child]);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.graph.nodes.len(), 3);
    h.studio.graph.validate().unwrap();
}
