use super::*;
use crate::{
    graph::{BoneDeform, Scene, WeightField},
    viewport::MeshCache,
};
use glam::Vec3;
use std::sync::Arc;

mod automatic_weights;

fn modifier() -> Kind {
    Kind::BoneDeform(BoneDeform::default())
}

fn bone(g: &mut Graph, name: &str, translation: [f32; 3]) -> NodeId {
    let b = g.add(
        Kind::Bone(Transform {
            translation,
            ..Default::default()
        }),
        None,
    );
    g.rename(b, name);
    b
}

fn weights(g: &mut Graph, mesh: NodeId, name: &str, entries: &[(u32, f32)]) -> NodeId {
    let field = filters::attribute(g, mesh, Element::Vertex, entries);
    g.get_mut(field).unwrap().attribute_name = name.into();
    field
}

fn bindings(g: &Graph, id: NodeId) -> &BoneDeform {
    let Kind::BoneDeform(settings) = &g.get(id).unwrap().kind else {
        panic!()
    };
    settings
}

fn points(scene: &Scene) -> Vec<Vec3> {
    let mesh = MeshCache::default().update(scene, None);
    let mut index = 0;
    let mut points = Vec::new();
    for p in &scene.parts {
        let n = p.shape.counts().0 as usize;
        for v in &mesh.vertices[index..index + n] {
            points.push(p.model.transform_point3(v.position.into()));
        }
        index += n;
    }
    points
}

fn close(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-5), "{a:?} != {b:?}");
}

#[test]
fn pairing_panel_and_both_group_sockets_work_in_the_editor() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = bone(g, "Upper", [0., 1., 0.]);
    let b = bone(g, "Lower", [0., 2., 0.]);
    let wa = weights(g, mesh, "Upper", &[(0, 1.)]);
    let wb = weights(g, mesh, "Palm weight", &[(1, 1.)]);
    h.studio.selected = vec![mesh];
    h.frame(vec![]);
    let place = h.rect("canvas").center_bottom() - vec2(0., 38.);
    h.tab_search(place, "bone deform");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(place);
    let id = h.studio.selected[0];
    for (n, x, y) in [
        (mesh, -210., 0.),
        (a, 0., 0.),
        (b, 0., 95.),
        (wa, 210., 0.),
        (wb, 210., 95.),
        (id, 0., 220.),
    ] {
        h.studio.graph.get_mut(n).unwrap().position = [x, y];
    }
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let bones = h.node(id).center_top();
    let attrs = h.node(id).right_top() - vec2(h.node(id).width() * 0.25, 0.);
    for (n, to) in [(a, bones), (b, bones), (wa, attrs), (wb, attrs)] {
        h.drag(PointerButton::Primary, h.node(n).center_bottom(), to);
    }
    assert_eq!(h.studio.graph.get(id).unwrap().attributes, [wa, wb]);
    assert_eq!(
        h.studio.graph.get(id).unwrap().bones().collect::<Vec<_>>(),
        [a, b]
    );
    h.label("0 / 2 paired");
    h.click(h.label("Pair by Name"));
    h.label("1 / 2 paired");
    assert_eq!(bindings(&h.studio.graph, id).pairs[&a].wire, wa);
    h.click(h.label("Unpaired"));
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Palm weight"));
    h.label("2 / 2 paired");
    assert_eq!(bindings(&h.studio.graph, id).pairs[&b].wire, wb);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(bindings(&h.studio.graph, id).pairs.len(), 1);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(bindings(&h.studio.graph, id).pairs.len(), 2);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rig.uv");
    h.studio.save_project(&file).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&file).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    let v = points(&restored.graph.evaluate_node(id));
    let base = points(&restored.graph.evaluate_node(mesh));
    close(v[0], base[0] + Vec3::Y);
    close(v[1], base[1] + Vec3::Y * 2.);
    h.drag(PointerButton::Secondary, bones, bones);
    h.label("Disconnect bone");
    h.click(h.label("Upper"));
    let n = h.studio.graph.get(id).unwrap();
    assert_eq!(n.inputs[0], Some(mesh));
    assert_eq!(n.bones().collect::<Vec<_>>(), [b]);
    assert_eq!(bindings(&h.studio.graph, id).pairs.len(), 1);
    h.drag(PointerButton::Secondary, attrs, attrs);
    h.label("Disconnect attributes");
    h.click(h.label(&h.studio.graph.get(wb).unwrap().name));
    assert!(bindings(&h.studio.graph, id).pairs.is_empty());
}

#[test]
fn weight_buttons_and_undo_work_on_paired_bones_at_both_panel_widths() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let rest = points(&g.evaluate_node(mesh));
    let a = bone(g, "Bend", [4., 0., 0.]);
    let b = bone(g, "Lift", [0., 2., 0.]);
    let x = weights(g, mesh, "Bend", &[(0, 0.25), (1, 0.25)]);
    let y = weights(g, mesh, "Lift", &[(0, 0.75)]);
    let skin = g.add_from_selection(modifier(), &[mesh, a, b, x, y]);
    h.studio.selected = vec![skin];
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(h.label("Pair by Name"));
    h.label("2 / 2 paired");
    let row = |name| h.labels.iter().find(|(t, _)| t == name).unwrap().1;
    let mute = row("Mute");
    let solo = row("Solo");
    let at = pos2(h.label("Weight").x, mute.y);
    h.frame(vec![Event::PointerMoved(at), Event::Paste("1/2".into())]);
    let result = |h: &Harness| points(&h.studio.graph.evaluate_node(skin));
    close(result(&h)[0], rest[0] + Vec3::new(0.5, 1.5, 0.));
    close(result(&h)[1], rest[1] + 2. * Vec3::X);
    h.click(mute);
    close(result(&h)[0], rest[0] + 1.5 * Vec3::Y);
    close(result(&h)[1], rest[1]);
    h.click(solo);
    close(result(&h)[0], rest[0] + 0.5 * Vec3::X);
    close(result(&h)[1], rest[1] + 2. * Vec3::X);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bone-mix.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(h.studio.graph, restored.graph);
    assert_eq!(points(&restored.graph.evaluate_node(skin)), result(&h));
    h.click(h.label("Solo"));
    assert_eq!(bindings(&h.studio.graph, skin).mix.solo, Some(b));
    close(result(&h)[0], rest[0] + 1.5 * Vec3::Y);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(bindings(&h.studio.graph, skin).mix.solo, Some(a));
    h.key(Key::Y, Modifiers::COMMAND);
    h.click(h.label("Solo"));
    assert_eq!(bindings(&h.studio.graph, skin).mix.solo, None);
    close(result(&h)[1], rest[1]);
    h.click(mute);
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::Backspace, Modifiers::NONE);
    close(result(&h)[1], rest[1] + 4. * Vec3::X);
    assert!(bindings(&h.studio.graph, skin).mix.weights.is_empty());
    h.studio.sidebar_width = Some(310.);
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(h.label("M"));
    close(result(&h)[0], rest[0] + Vec3::X);
    h.click(h.label("S"));
    close(result(&h)[0], rest[0] + 1.5 * Vec3::Y);
    assert_eq!(bindings(&h.studio.graph, skin).pairs[&b].wire, y);
}

#[test]
fn bone_mix_survives_copy_and_rename_and_prunes_disconnected_bones() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let a = bone(&mut g, "A", [2., 0., 0.]);
    let b = bone(&mut g, "B", [0., 4., 0.]);
    let group = g.add_from_selection(Kind::AutomaticWeights, &[mesh, a, b]);
    let id = g.add(modifier(), Some(group));
    g.pair_by_name(id);
    let mix = g.get_mut(id).unwrap().kind.target_mix_mut().unwrap();
    mix.weights.insert(a, 0.25);
    mix.muted.insert(b);
    mix.solo = Some(a);
    g.rename(a, "Root");
    let [copy, ca, cb, _]: [NodeId; 4] = g.duplicate(&[id, a, b, group]).try_into().unwrap();
    let copied = &bindings(&g, copy).mix;
    assert_eq!(copied.weights[&ca], 0.25);
    assert_eq!(copied.solo, Some(ca));
    assert_eq!(copied.muted, [cb].into());
    assert_eq!(points(&g.evaluate_node(id)), points(&g.evaluate_node(copy)));
    g.disconnect(id, 1);
    assert_eq!(points(&g.evaluate_node(id)), points(&g.evaluate_node(mesh)));
    let mix = &bindings(&g, id).mix;
    assert!(mix.solo.is_none() && mix.weights.is_empty());
    assert!(mix.muted.contains(&b));
    g.remove(&[b]);
    assert!(bindings(&g, id).mix.muted.is_empty());
    g.validate().unwrap();
    g.get_mut(copy)
        .unwrap()
        .kind
        .target_mix_mut()
        .unwrap()
        .weights
        .insert(ca, 1.1);
    assert!(g.validate().is_err());
}

#[test]
fn fractional_rotation_with_preserve_volume_blends_against_rest() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let rest = points(&g.evaluate_node(mesh));
    let a = bone(&mut g, "Bend", [0.; 3]);
    let Kind::Bone(t) = &mut g.get_mut(a).unwrap().kind else {
        unreachable!()
    };
    t.rotation[2] = 90.;
    let mask = weights(&mut g, mesh, "Bend", &[(0, 0.3)]);
    let id = g.add_from_selection(modifier(), &[mesh, a, mask]);
    g.pair_by_name(id);
    let Kind::BoneDeform(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.preserve_volume = true;
    s.mix.weights.insert(a, 0.5);
    let result = points(&g.evaluate_node(id));
    close(
        result[0],
        glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_4) * rest[0],
    );
    assert_eq!(result[1..], rest[1..]);
    let Kind::BoneDeform(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.mix.weights.insert(a, 0.);
    assert_eq!(points(&g.evaluate_node(id)), rest);
}

#[test]
fn shared_vertices_use_normalized_weights_from_one_input_pose() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let mesh = g.add_transform(
        cube,
        Transform {
            translation: [2., 1., -2.],
            rotation: [0., 0., 90.],
            scale: [1.5, 2., 1.],
            ..Default::default()
        },
        None,
    );
    let a = bone(&mut g, "Left", [4., 0., 0.]);
    let b = bone(&mut g, "Right", [0., 2., 0.]);
    let wa = weights(&mut g, cube, "Left", &[(0, 0.25), (1, 0.3), (2, 0.5)]);
    let wb = weights(&mut g, cube, "Right", &[(0, 0.75), (2, 0.5)]);
    let id = g.add_from_selection(modifier(), &[mesh, a, b, wb, wa]);
    let source = g.evaluate_node(mesh);
    let base = points(&source);
    assert_eq!(points(&g.evaluate_node(id)), base);
    g.pair_by_name(id);
    assert_eq!(bindings(&g, id).pairs[&a].wire, wa);
    assert_eq!(bindings(&g, id).pairs[&b].wire, wb);
    let out = g.evaluate_node(id);
    assert_eq!(out.parts.len(), 1);
    assert_eq!(out.parts[0].key, source.parts[0].key);
    assert_eq!(out.parts[0].model, source.parts[0].model);
    let p = points(&out);
    close(p[0], base[0] + Vec3::new(1., 1.5, 0.));
    close(p[1], base[1] + Vec3::X * 4.);
    close(p[2], base[2] + Vec3::new(2., 1., 0.));
    assert_eq!(p[3..], base[3..]);
    let next = g.evaluate_node(id);
    assert!(Arc::ptr_eq(
        &next.parts[0].deformations[0].positions,
        &out.parts[0].deformations[0].positions
    ));
    g.get_mut(b).unwrap().kind = Kind::Bone(Default::default());
    close(points(&g.evaluate_node(id))[0], base[0] + Vec3::X);
    g.attribute_mut(wa).unwrap().parts.clear();
    assert_eq!(points(&g.evaluate_node(id)), base);
    g.validate().unwrap();
}

#[test]
fn constraint_drives_deformation_and_preview_without_changing_the_rest_pose() {
    use crate::graph::{Constraint, ConstraintKind};
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let bone = bone(&mut g, "Hand", [0.; 3]);
    let field = weights(&mut g, mesh, "Hand", &[(0, 1.)]);
    let id = g.add_from_selection(modifier(), &[mesh, bone, field]);
    g.pair_by_name(id);
    g.get_mut(bone).unwrap().visible = false;
    let base = points(&g.evaluate_node(mesh));
    let t = Transform {
        translation: [1., 0., 0.],
        ..Default::default()
    };
    let control = g.add(Kind::Transform(t), None);
    let copy = g.add_from_selection(
        Kind::Constraint(Constraint::new(ConstraintKind::CopyLocation)),
        &[control, bone],
    );
    let posed = points(&g.evaluate_node(id));
    close(posed[0], base[0] + Vec3::X);
    assert_eq!(posed[1..], base[1..]);
    let preview = Transform {
        translation: [0., 0., 2.],
        ..t
    };
    close(
        points(&g.viewport_scene(None, &[(control, preview)]))[0],
        base[0] + Vec3::Z * 2.,
    );
    assert_eq!(points(&g.evaluate_node(id)), posed);
    g.toggle_mute(&[copy]);
    assert_eq!(points(&g.evaluate_node(id)), base);
    g.validate().unwrap();
}

#[test]
fn pivot_and_unpaired_parent_are_evaluated_in_rest_pose_and_modal_preview() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let rest = Transform {
        pivot: [2., 1., 0.],
        pivot_rotation: [0., 0., 90.],
        ..Default::default()
    };
    let root = g.add(Kind::Bone(rest), None);
    let child = g.add(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            ..Default::default()
        }),
        Some(root),
    );
    g.rename(child, "Tip");
    let field = weights(&mut g, mesh, "Tip", &[(0, 1.)]);
    let id = g.add_from_selection(modifier(), &[mesh, child, field]);
    g.pair_by_name(id);
    g.get_mut(root).unwrap().visible = false;
    g.get_mut(child).unwrap().visible = false;
    let base = points(&g.evaluate_node(mesh));
    assert_eq!(points(&g.evaluate()), base);
    let moved = Transform {
        translation: [0., 0., 2.],
        ..rest
    };
    close(
        points(&g.viewport_scene(None, &[(root, moved)]))[0],
        base[0] + Vec3::Z * 2.,
    );
    assert_eq!(points(&g.evaluate()), base);
    let Kind::Bone(t) = &mut g.get_mut(child).unwrap().kind else {
        panic!()
    };
    t.rotation[2] = 90.;
    let pivot = Vec3::new(1., 1., 0.);
    let p = points(&g.evaluate_node(id));
    close(
        p[0],
        pivot + glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2) * (base[0] - pivot),
    );
    assert_eq!(p[1..], base[1..]);
    g.get_mut(root).unwrap().kind = Kind::Bone(moved);
    close(points(&g.evaluate_node(id))[0], p[0] + Vec3::Z * 2.);
    // Muting a parent's own binding doesn't break its child's pose chain.
    g.rename(root, "Root");
    let other = weights(&mut g, mesh, "Root", &[(1, 1.)]);
    assert!(g.connect(root, id, 1) && g.connect(other, id, 2));
    g.pair_by_name(id);
    assert_eq!(bindings(&g, id).pairs.len(), 2);
    close(points(&g.evaluate_node(id))[1], base[1] + Vec3::Z * 2.);
    g.get_mut(id)
        .unwrap()
        .kind
        .target_mix_mut()
        .unwrap()
        .muted
        .insert(root);
    let muted = points(&g.evaluate_node(id));
    close(muted[0], p[0] + Vec3::Z * 2.);
    close(muted[1], base[1]);
}

#[test]
fn group_sockets_validate_types_and_disconnect_specific_bones_and_fields() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let a = bone(&mut g, "A", [1., 0., 0.]);
    let b = bone(&mut g, "B", [0., 1., 0.]);
    let c = bone(&mut g, "C", [0., 0., 1.]);
    let wa = weights(&mut g, mesh, "A", &[(1, 1.)]);
    let wb = weights(&mut g, mesh, "B", &[(2, 1.)]);
    let wc = weights(&mut g, mesh, "C", &[(3, 1.)]);
    let edge = g.add(Kind::attribute(Element::Edge), Some(mesh));
    let face = g.add(Kind::attribute(Element::Face), Some(mesh));
    let id = g.add(modifier(), None);
    assert!(g.connect(mesh, id, 0));
    for v in [a, b, c] {
        assert!(g.connect(v, id, 1));
        assert!(!g.connect(v, id, 1));
        assert!(!g.connect(v, id, 0));
        assert!(!g.connect(v, id, 2));
    }
    for v in [wa, wb, wc] {
        assert!(g.connect(v, id, 2));
        assert!(!g.connect(v, id, 2));
        assert!(!g.connect(v, id, 1));
    }
    assert!(!g.connect(edge, id, 2));
    assert!(!g.connect(face, id, 2));
    assert!(!g.connect(mesh, id, 1));
    assert!(!g.connect(id, a, 1));
    assert!(!g.connect(id, wa, 0));
    assert!(!g.connect(id, id, 0));
    g.pair_by_name(id);
    let node = g.get(id).unwrap();
    assert_eq!(node.input_socket_count(), 3);
    assert_eq!(node.bones().collect::<Vec<_>>(), [a, b, c]);
    assert_eq!(
        node.links()
            .map(|l| node.link_socket(l))
            .collect::<Vec<_>>(),
        [0, 1, 1, 1, 2, 2, 2]
    );
    assert_eq!(bindings(&g, id).pairs.len(), 3);
    let mut links = node
        .links()
        .filter(|l| [b, c, wa].contains(&l.from))
        .collect::<Vec<_>>();
    g.disconnect_links(&mut links);
    assert_eq!(g.get(id).unwrap().bones().collect::<Vec<_>>(), [a]);
    assert_eq!(g.get(id).unwrap().attributes, [wb, wc]);
    assert!(bindings(&g, id).pairs.is_empty());
    assert!(g.connect(b, id, 1));
    g.pair_by_name(id);
    assert_eq!(bindings(&g, id).pairs.len(), 1);
    g.remove(&[b]);
    assert!(bindings(&g, id).pairs.is_empty());
    g.validate().unwrap();
    let consumer = g.add(Kind::Material(Default::default()), Some(id));
    g.remove(&[id]);
    assert_eq!(g.get(consumer).unwrap().inputs, [Some(mesh)]);
    g.validate().unwrap();
}

#[test]
fn joined_groups_supply_vertex_fields_and_exclude_other_domains() {
    let mut g = Graph::empty();
    let first = g.add(Kind::Source(Primitive::CUBE), None);
    let second = g.add(Kind::Source(Primitive::CUBE), None);
    let wa = weights(&mut g, first, "Grip", &[(0, 1.)]);
    let wb = weights(&mut g, second, "Grip", &[(3, 1.)]);
    let face = filters::attribute(&mut g, second, Element::Face, &[(0, 1.)]);
    g.get_mut(face).unwrap().attribute_name = "Grip".into();
    let join = g.add(Kind::JoinMesh, None);
    for input in [wa, wb, face] {
        assert!(g.connect(input, join, 1));
    }
    let b = bone(&mut g, "Grip", [1., 0., 0.]);
    let id = g.add_from_selection(modifier(), &[join, b]);
    assert_eq!(g.weight_fields(g.get(id).unwrap()).len(), 1);
    g.pair_by_name(id);
    let base = points(&g.evaluate_node(join));
    let p = points(&g.evaluate_node(id));
    close(p[0], base[0] + Vec3::X);
    close(p[11], base[11] + Vec3::X);
    assert_eq!(g.attribute_members(join).len(), 2);
    let face_pin = g.expose(join, face).unwrap();
    assert!(!g.connect(face_pin, id, 2));
    let pin = g.expose(join, wa).unwrap();
    let attr_link = g.get(id).unwrap().links().find(|l| l.group).unwrap();
    g.disconnect_link(attr_link);
    assert!(g.connect(pin, id, 2));
    g.pair_by_name(id);
    assert_eq!(points(&g.evaluate_node(id)), p);
    g.remove_output(pin);
    assert!(bindings(&g, id).pairs.is_empty());
    g.validate().unwrap();
}

#[test]
fn mismatched_mesh_is_ignored_and_reconnecting_restores_live_weights() {
    let mut g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::CUBE), None);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let bone = bone(&mut g, "Hand", [1., 0., 0.]);
    let attr = weights(&mut g, source, "Hand", &[(0, 1.)]);
    let id = g.add_from_selection(modifier(), &[other, bone, attr]);
    g.pair_by_name(id);
    assert_eq!(
        points(&g.evaluate_node(id)),
        points(&g.evaluate_node(other))
    );
    assert!(g.models.error(id, 0).is_some());
    assert!(g.connect(source, id, 0));
    assert!(!g.get(source).unwrap().visible);
    assert!(g.get(other).unwrap().visible);
    let p = points(&g.evaluate_node(id));
    assert!(g.models.error(id, 0).is_none());
    close(p[0], points(&g.evaluate_node(source))[0] + Vec3::X);
    g.disconnect(id, 0);
    assert!(g.get(source).unwrap().visible);
    assert!(g.evaluate_node(id).parts.is_empty());
    assert!(g.connect(source, id, 0));
    assert_eq!(points(&g.evaluate_node(id)), p);
}

#[test]
fn transferred_weight_changes_invalidate_the_group_cache_and_bone_scale_is_live() {
    let mut g = Graph::empty();
    let input = g.add(Kind::Source(Primitive::CUBE), None);
    // Float weights retain sub-threshold contributions after subdivision.
    let weight = weights(&mut g, input, "Stretch", &[(0, 0.75)]);
    let op = g.add(Kind::Subdivision(Default::default()), Some(input));
    assert!(g.connect(weight, op, 3));
    let material = Material {
        color: [56, 126, 221],
        ..Default::default()
    };
    let mesh = g.add(Kind::Material(material), Some(op));
    let b = bone(&mut g, "Stretch", [0.; 3]);
    let id = g.add_from_selection(modifier(), &[mesh, b, op]);
    g.pair_by_name(id);
    let base = points(&g.evaluate_node(mesh));
    assert_eq!(points(&g.evaluate_node(id)), base);
    let Kind::Bone(t) = &mut g.get_mut(b).unwrap().kind else {
        panic!()
    };
    t.scale = [1., 2., 1.];
    let scene = g.evaluate_node(id);
    assert_eq!(scene.parts[0].material, material);
    let moved = points(&scene);
    assert_ne!(moved, base);
    assert_eq!(moved, points(&g.evaluate_node(id)));
    g.attribute_mut(weight).unwrap().parts.clear();
    assert_eq!(points(&g.evaluate_node(id)), base);
    assert!(g.models.error(id, 0).is_none());
    g.validate().unwrap();
}

#[test]
fn duplicate_names_are_ambiguous_and_pair_ids_survive_rename_and_duplication() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let b = bone(&mut g, "Joint", [1., 0., 0.]);
    let wa = weights(&mut g, mesh, "Joint", &[(1, 1.)]);
    let wb = weights(&mut g, mesh, "Joint", &[(2, 1.)]);
    let id = g.add_from_selection(modifier(), &[b, wa, wb]);
    assert_eq!(g.get(id).unwrap().inputs[0], Some(mesh));
    g.pair_by_name(id);
    assert!(bindings(&g, id).pairs.is_empty());
    g.get_mut(wb).unwrap().attribute_name = "Other".into();
    g.pair_by_name(id);
    g.rename(b, "Elbow");
    g.get_mut(wa).unwrap().attribute_name = "Wrist".into();
    let initial = points(&g.evaluate_node(id));
    let ids = g.duplicate(&[mesh, b, wa, wb, id]);
    assert_eq!(
        bindings(&g, ids[4]).pairs[&ids[1]],
        WeightField {
            wire: ids[2],
            member: ids[2]
        }
    );
    assert_eq!(points(&g.evaluate_node(ids[4])), initial);
    let mut restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    restored.validate().unwrap();
    restored.normalize_after_load();
    assert_eq!(restored, g);
    assert_eq!(points(&restored.evaluate_node(id)), initial);
    let Kind::BoneDeform(settings) = &mut restored.get_mut(id).unwrap().kind else {
        panic!()
    };
    settings.pairs.insert(
        mesh,
        WeightField {
            wire: wa,
            member: wa,
        },
    );
    assert!(restored.validate().is_err());
}

#[test]
fn constraint_ik_hidden_end_bone_moves_mesh_weighted_only_to_the_parent() {
    use crate::graph::{Constraint, ConstraintKind};
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let upper = bone(&mut g, "Upper", [0.; 3]);
    let tip = g.add(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            ..Default::default()
        }),
        Some(upper),
    );
    let field = weights(&mut g, mesh, "Upper", &[(0, 1.)]);
    let skin = g.add_from_selection(modifier(), &[mesh, upper, field]);
    g.pair_by_name(skin);
    let goal = g.add(
        Kind::Transform(Transform {
            translation: [2., 0., 0.],
            ..Default::default()
        }),
        None,
    );
    let ik = g.add_from_selection(
        Kind::Constraint(Constraint::new(ConstraintKind::Ik)),
        &[goal, tip],
    );
    g.get_mut(tip).unwrap().visible = false;
    g.get_mut(upper).unwrap().visible = false;
    let base = points(&g.evaluate_node(mesh));
    let posed = points(&g.evaluate_node(skin));
    close(
        posed[0],
        glam::Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2) * base[0],
    );
    assert_eq!(posed[1..], base[1..]);
    g.toggle_mute(&[ik]);
    assert_eq!(points(&g.evaluate_node(skin)), base);
    g.toggle_mute(&[ik]);
    for mode in [crate::graph::SnapMode::Fk, crate::graph::SnapMode::Ik] {
        g.snap_ik(ik, mode, false).unwrap();
        for (now, before) in points(&g.evaluate_node(skin)).into_iter().zip(&posed) {
            close(now, *before);
        }
    }
    g.validate().unwrap();
}
