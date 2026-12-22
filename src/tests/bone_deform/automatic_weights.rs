use super::*;
use crate::graph::{AttributeType, SelectionPart};

fn transform(g: &mut Graph, id: NodeId) -> &mut Transform {
    let Kind::Bone(t) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    t
}

fn preserve(g: &mut Graph, id: NodeId, on: bool) {
    let Kind::BoneDeform(settings) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    settings.preserve_volume = on;
}

fn first(g: &Graph, output: NodeId) -> SelectionPart {
    let data = g.evaluated_attribute(output).unwrap();
    assert_eq!(
        (data.domain, data.data_type),
        (Element::Vertex, AttributeType::Float)
    );
    let scene = g.attribute_preview(output);
    data.parts
        .get(&scene.parts[0].key)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn editor_adds_weights_previews_a_member_and_pairs_the_group() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = bone(g, "Arm", [0.; 3]);
    let b = bone(g, "Hand", [1., 0., 0.]);
    transform(g, a).pivot[0] = -1.;
    transform(g, b).pivot[0] = 1.;
    h.studio.selected = vec![mesh];
    h.frame(vec![]);
    let place = h.rect("canvas").center_bottom() - vec2(0., 38.);
    h.tab_search(place, "automatic weights");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(place);
    let id = h.studio.selected[0];
    let g = &mut h.studio.graph;
    assert!(g.get(id).unwrap().automatic_weights());
    assert!(g.get(mesh).unwrap().visible);
    let skin = g.add_from_selection(modifier(), &[mesh, a, b]);
    for (n, x, y) in [
        (mesh, -200., 0.),
        (a, 0., 0.),
        (b, 200., 0.),
        (id, 120., 115.),
        (skin, -50., 230.),
    ] {
        g.get_mut(n).unwrap().position = [x, y];
    }
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let socket = h.node(id).center_top() + vec2(h.node(id).width() / 6., 0.);
    for n in [a, b] {
        h.drag(PointerButton::Primary, h.node(n).center_bottom(), socket);
    }
    let target = h.node(skin).center_top() + vec2(h.node(skin).width() / 4., 0.);
    h.drag(PointerButton::Primary, h.node(id).center_bottom(), target);
    assert_eq!(h.studio.graph.get(skin).unwrap().attributes, [id]);
    h.click(h.node(id).center());
    h.click(h.label("Float   ·   Preview"));
    let pin = h.studio.objects.preview_output.unwrap();
    assert_eq!(h.studio.graph.attribute_mesh(pin), Some(mesh));
    assert_eq!(h.studio.graph.field_name(pin), "Hand");
    assert!(first(&h.studio.graph, pin).value(1) > 0.5);
    h.click(h.node(skin).center());
    h.click(h.label("Pair by Name"));
    h.label("2 / 2 paired");
    h.click(pos2(
        h.label("Pair by Name").x,
        h.label("Preserve Volume").y,
    ));
    assert!(bindings(&h.studio.graph, skin).preserve_volume);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(!bindings(&h.studio.graph, skin).preserve_volume);
    h.key(Key::Y, Modifiers::COMMAND);
    assert!(bindings(&h.studio.graph, skin).preserve_volume);
    h.studio.graph.validate().unwrap();
}

#[test]
fn fields_normalize_and_follow_world_geometry_and_rest_pivots_only() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let a = bone(&mut g, "Left", [0.; 3]);
    let b = bone(&mut g, "Right", [0.; 3]);
    transform(&mut g, a).pivot[0] = -0.75;
    transform(&mut g, b).pivot[0] = 0.75;
    let id = g.add_from_selection(Kind::AutomaticWeights, &[a, b, mesh]);
    assert_eq!(g.attribute_members(id), [a, b]);
    let l = g.expose(id, a).unwrap();
    let r = g.expose(id, b).unwrap();
    let left = first(&g, l);
    let right = first(&g, r);
    for (i, p) in points(&g.evaluate_node(mesh)).iter().enumerate() {
        let (x, y) = (left.value(i as u32), right.value(i as u32));
        assert!((x + y - 1.).abs() < 1e-6);
        assert!(x > 0. && y > 0.);
        assert_eq!(x > y, p.x < 0.);
    }
    let skin = g.add(modifier(), Some(id));
    g.pair_by_name(skin);
    assert_eq!(bindings(&g, skin).pairs.len(), 2);
    assert_eq!(g.get(skin).unwrap().primary_input(), Some(mesh));
    let base = points(&g.evaluate_node(skin));
    transform(&mut g, a).translation[2] = 1.;
    let after = first(&g, l);
    assert!(Arc::ptr_eq(&left.values, &after.values));
    let moved = points(&g.evaluate_node(skin));
    for (i, v) in moved.into_iter().enumerate() {
        close(v, base[i] + Vec3::Z * left.value(i as u32));
    }
    transform(&mut g, a).pivot[0] = 0.75;
    let equal = first(&g, l);
    for i in 0..8 {
        assert!((equal.value(i) - 0.5).abs() < 1e-5);
    }
    transform(&mut g, a).pivot[0] = -0.75;
    let shifted = g.add_transform(
        mesh,
        Transform {
            translation: [5., 0., 0.],
            ..Default::default()
        },
        None,
    );
    assert!(g.connect(shifted, id, 0));
    assert_eq!(first(&g, l).elements.len(), 0);
    assert_eq!(first(&g, r).elements.len(), 8);
    g.validate().unwrap();
}

#[test]
fn parent_rest_space_and_disconnected_parts_are_independent() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let far = g.add_transform(
        other,
        Transform {
            translation: [-6., 0., 0.],
            ..Default::default()
        },
        None,
    );
    let joined = g.add_from_selection(Kind::JoinMesh, &[cube, far]);
    let a = bone(&mut g, "Shoulder", [0.; 3]);
    transform(&mut g, a).pivot_rotation[2] = 90.;
    let b = g.add(
        Kind::Bone(Transform {
            pivot: [0., 6., 0.],
            ..Default::default()
        }),
        Some(a),
    );
    let id = g.add_from_selection(Kind::AutomaticWeights, &[joined, a, b]);
    let left = g.expose(id, a).unwrap();
    let right = g.expose(id, b).unwrap();
    let value = |pin| g.evaluated_attribute(pin).unwrap().into_owned();
    let (a_field, b_field) = (value(left), value(right));
    let scene = g.evaluate_node(joined);
    assert_eq!(scene.parts.len(), 2);
    assert_eq!(a_field.count(), 8);
    assert_eq!(b_field.count(), 8);
    assert!(a_field.parts.contains_key(&scene.parts[0].key));
    assert!(b_field.parts.contains_key(&scene.parts[1].key));
    transform(&mut g, a).rotation[1] = 80.;
    assert_eq!(*g.evaluated_attribute(right).unwrap(), b_field);
    transform(&mut g, a).pivot_rotation[2] = 0.;
    assert_eq!(g.evaluated_attribute(right).unwrap().count(), 0);
}

#[test]
fn typed_group_and_exposed_fields_survive_transfer_rename_copy_bake_and_reload() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let bone = bone(&mut g, "Elbow", [0., 2., 0.]);
    let curve = g.add(Kind::Curve(Default::default()), None);
    let id = g.add(Kind::AutomaticWeights, None);
    let n = g.get(id).unwrap();
    assert_eq!(n.input_socket_count(), 2);
    assert!(n.attribute_output() && !n.mesh() && !n.displayable());
    assert!(g.attribute_members(id).is_empty());
    assert!(!g.connect(curve, id, 0));
    assert!(!g.connect(bone, id, 0));
    assert!(!g.connect(mesh, id, 1));
    assert!(g.connect(mesh, id, 0));
    assert!(g.connect(bone, id, 1));
    assert!(!g.connect(bone, id, 1));
    let pin = g.expose(id, bone).unwrap();
    assert!(!g.connect(pin, id, 0));
    let filter = g.add(Kind::InvertAttribute, None);
    assert!(!g.connect(id, filter, 0));
    assert!(g.connect(pin, filter, 0));
    assert_eq!(g.evaluated_attribute(filter).unwrap().count(), 0);
    let sub = g.add(Kind::Subdivision(Default::default()), Some(id));
    assert_eq!(g.get(sub).unwrap().attributes, [id]);
    let out = g.expose(sub, bone).unwrap();
    assert_eq!(first(&g, out).elements.len(), 26);
    assert!(!g.connect(sub, id, 0));
    assert!(!g.connect(id, sub, 0));
    g.rename(bone, "Joint");
    assert_eq!(g.field_name(pin), "Joint");
    assert_eq!(g.field_name(out), "Joint");
    let skin = g.add(modifier(), Some(id));
    g.pair_by_name(skin);
    preserve(&mut g, skin, true);
    let copy = g.duplicate(&[skin, bone, id, mesh]);
    let copied_pin = g.get(copy[2]).unwrap().outputs[0].id;
    assert_eq!(g.field_name(copied_pin), g.field_name(copy[1]));
    assert_eq!(bindings(&g, copy[0]).pairs[&copy[1]].member, copy[1]);
    let baked = g.bake_mesh(&[skin]).unwrap();
    let members = g.attribute_members(baked);
    // Both the generated field and its inverted derivative are attached to the mesh.
    assert_eq!(members.len(), 2);
    assert_eq!(g.field_name(members[0]), "Joint");
    assert_eq!(g.field_name(members[1]), g.field_name(filter));
    assert_eq!(g.evaluated_attribute(members[0]).unwrap().count(), 8);
    let saved = serde_json::to_vec(&g).unwrap();
    let mut restored: Graph = serde_json::from_slice(&saved).unwrap();
    restored.validate().unwrap();
    restored.normalize_after_load();
    assert_eq!(g, restored);
    assert_eq!(
        points(&restored.evaluate_node(skin)),
        points(&g.evaluate_node(skin))
    );
    g.disconnect(id, 1);
    assert!(g.attribute_members(id).is_empty());
    assert!(g.evaluated_attribute(pin).is_err());
    assert!(g.connect(bone, id, 1));
    assert_eq!(first(&g, pin).elements.len(), 8);
    g.remove(&[bone]);
    assert!(g.attribute_members(id).is_empty());
    g.validate().unwrap();
}

#[test]
fn edge_diffusion_smooths_joint_weights_and_handles_an_isolated_vertex() {
    let mut g = Graph::empty();
    let vertices = (-4..=4)
        .map(|i| [i as f32 * 0.25, 0.5, 0.3])
        .chain([[1., 0.5, 0.3]])
        .collect();
    let edges = (0..8).map(|i| [i, i + 1]).collect();
    let obj = crate::obj::ObjMesh::generated(vertices, vec![], edges, vec![], vec![]).unwrap();
    let mesh = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(obj)))), None);
    let left = bone(&mut g, "Left", [0.; 3]);
    let right = bone(&mut g, "Right", [0.; 3]);
    transform(&mut g, left).pivot[0] = -0.75;
    transform(&mut g, right).pivot[0] = 0.75;
    let id = g.add_from_selection(Kind::AutomaticWeights, &[mesh, left, right]);
    let l = g.expose(id, left).unwrap();
    let r = g.expose(id, right).unwrap();
    let a = first(&g, l);
    let b = first(&g, r);
    assert!((a.value(4) - 0.5).abs() < 1e-5);
    assert!((0..8).all(|i| a.value(i) > a.value(i + 1)));
    assert!(a.value(8) > 0.);
    assert_eq!((a.value(9), b.value(9)), (0., 1.));
    g.validate().unwrap();
}

#[test]
fn volume_preservation_respects_scale_translation_and_transformed_mesh_space() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let mesh = g.add_transform(
        cube,
        Transform {
            translation: [3., 2., -1.],
            scale: [1.5, 0.75, 2.],
            rotation: [0., 0., 35.],
            ..Default::default()
        },
        None,
    );
    let a = bone(&mut g, "A", [0., 2., 0.]);
    let b = bone(&mut g, "B", [0.; 3]);
    let pivot = Vec3::new(0.2, 0.4, 1.);
    transform(&mut g, a).pivot = pivot.to_array();
    transform(&mut g, a).scale = [3., 1., 0.5];
    let wa = weights(&mut g, mesh, "A", &[(0, 0.5), (1, 1.)]);
    let wb = weights(&mut g, mesh, "B", &[(0, 0.5), (2, 1.)]);
    let skin = g.add_from_selection(modifier(), &[mesh, a, b, wa, wb]);
    g.pair_by_name(skin);
    preserve(&mut g, skin, true);
    let base = points(&g.evaluate_node(mesh));
    let moved = points(&g.evaluate_node(skin));
    close(
        moved[0],
        pivot + Vec3::new(2., 1., 0.75) * (base[0] - pivot) + Vec3::Y,
    );
    close(
        moved[1],
        pivot + Vec3::new(3., 1., 0.5) * (base[1] - pivot) + 2. * Vec3::Y,
    );
    assert_eq!(moved[2..], base[2..]);
    g.validate().unwrap();
}

#[test]
fn preserve_volume_retains_radius_and_handles_opposite_quaternion_signs() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let a = bone(&mut g, "Root", [0.; 3]);
    let b = bone(&mut g, "End", [0.; 3]);
    let pivot = Vec3::new(0.3, 0.2, 0.);
    for id in [a, b] {
        transform(&mut g, id).pivot = pivot.to_array();
    }
    let group = g.add_from_selection(Kind::AutomaticWeights, &[cube, a, b]);
    let skin = g.add(modifier(), Some(group));
    g.pair_by_name(skin);
    let base = points(&g.evaluate_node(skin));
    transform(&mut g, a).rotation[2] = -70.;
    transform(&mut g, b).rotation[2] = 70.;
    let linear = points(&g.evaluate_node(skin));
    assert!(linear[0].distance(pivot) < base[0].distance(pivot));
    preserve(&mut g, skin, true);
    for (i, p) in points(&g.evaluate_node(skin)).into_iter().enumerate() {
        close(p, base[i]);
    }
    transform(&mut g, a).rotation[2] = -170.;
    transform(&mut g, b).rotation[2] = 170.;
    for (i, p) in points(&g.evaluate_node(skin)).into_iter().enumerate() {
        close(
            p,
            pivot + glam::Quat::from_rotation_z(std::f32::consts::PI) * (base[i] - pivot),
        );
    }
    preserve(&mut g, skin, false);
    assert_ne!(points(&g.evaluate_node(skin)), linear);
    assert!(
        !serde_json::from_str::<BoneDeform>(r#"{"pairs":{}}"#)
            .unwrap()
            .preserve_volume
    );
}
