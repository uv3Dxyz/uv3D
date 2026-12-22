use super::*;
use crate::graph::{AttributeType, Preset, WeightField};

fn target(g: &mut Graph, base: NodeId, name: &str, translation: [f32; 3]) -> NodeId {
    let t = g.add(
        Kind::Transform(Transform {
            translation,
            ..Default::default()
        }),
        None,
    );
    assert!(g.connect(base, t, 0));
    g.rename(t, name);
    t
}

fn field(g: &mut Graph, base: NodeId, name: &str, values: &[(u32, f32)]) -> NodeId {
    let id = filters::attribute(g, base, Element::Vertex, values);
    g.get_mut(id).unwrap().attribute_name = name.into();
    id
}

fn paired(g: &Graph, id: NodeId, target: NodeId) -> Option<WeightField> {
    g.get(id)
        .unwrap()
        .kind
        .weight_pairs()
        .unwrap()
        .get(&target)
        .copied()
}

#[test]
fn separate_masks_multiply_slider_values_without_normalizing_or_affecting_unpaired_shapes() {
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::CUBE), None);
    let rest = points(&g.evaluate_node(base));
    let a = target(&mut g, base, "Smile", [4., 0., 0.]);
    let b = target(&mut g, base, "Blink", [0., 2., 0.]);
    let c = target(&mut g, base, "Lift", [0., 0., 2.]);
    let x = field(&mut g, base, "Smile", &[(0, 1.), (1, 0.25)]);
    let y = field(&mut g, base, "Blink", &[(1, 0.75), (2, 0.5)]);
    let id = g.add_from_selection(blend(), &[base, a, b, c, y, x]);
    let n = g.get(id).unwrap();
    assert_eq!(n.attributes, [y, x]);
    assert!(n.attribute_group(2));
    assert_eq!(n.input_socket_count(), 3);
    assert_eq!(
        n.links().map(|l| n.link_socket(l)).collect::<Vec<_>>(),
        [0, 1, 1, 1, 2, 2]
    );
    for target in [a, b, c] {
        set(&mut g, id, target, 0.5);
    }
    shifted(&g, id, base, Vec3::new(2., 1., 1.));
    g.pair_by_name(id);
    assert_eq!(paired(&g, id, a).unwrap().wire, x);
    assert_eq!(paired(&g, id, b).unwrap().wire, y);
    assert_eq!(paired(&g, id, c), None);
    let result = points(&g.evaluate_node(id));
    assert_eq!(result[0], rest[0] + Vec3::new(2., 0., 1.));
    assert_eq!(result[1], rest[1] + Vec3::new(0.5, 0.75, 1.));
    assert_eq!(result[2], rest[2] + Vec3::new(0., 0.5, 1.));
    assert_eq!(result[3], rest[3] + Vec3::Z);
    g.attribute_mut(x).unwrap().parts.clear();
    assert_eq!(points(&g.evaluate_node(id))[0], rest[0] + Vec3::Z);
    let (ty, s) = Preset::Stiffness.spec();
    g.attribute_mut(x).unwrap().configure(ty, s);
    assert_eq!(
        points(&g.evaluate_node(id))[3],
        rest[3] + Vec3::new(2., 0., 1.)
    );
    g.validate().unwrap();
}

#[test]
fn grouping_preserves_join_indices_and_recovers_from_missing_members() {
    let mut g = Graph::empty();
    let left = g.add(Kind::Source(Primitive::CUBE), None);
    let right = g.add(Kind::Source(Primitive::CUBE), None);
    let l = field(&mut g, left, "Lift", &[(0, 1.)]);
    let r = field(&mut g, right, "Lift", &[(3, 0.5)]);
    let face = filters::attribute(&mut g, right, Element::Face, &[(0, 1.)]);
    let join = g.add(Kind::JoinMesh, None);
    for source in [l, r, face] {
        assert!(g.connect(source, join, 1));
    }
    let rest = points(&g.evaluate_node(join));
    let t = target(&mut g, join, "Lift", [0., 0., 2.]);
    let id = g.add_from_selection(blend(), &[join, t]);
    assert_eq!(g.get(id).unwrap().attributes, [join]);
    assert_eq!(g.weight_fields(g.get(id).unwrap()).len(), 1);
    set(&mut g, id, t, 1.);
    g.pair_by_name(id);
    assert_eq!(
        paired(&g, id, t),
        Some(WeightField {
            wire: join,
            member: l
        })
    );
    let p = points(&g.evaluate_node(id));
    assert_eq!(p[0], rest[0] + Vec3::Z * 2.);
    assert_eq!(p[11], rest[11] + Vec3::Z);
    assert_eq!(p[8], rest[8]);
    let mut links = g
        .get(join)
        .unwrap()
        .links()
        .filter(|l| l.group)
        .collect::<Vec<_>>();
    g.disconnect_links(&mut links);
    assert_eq!(points(&g.evaluate_node(id)), rest);
    assert!(g.models.shape_error(id, t).is_some());
    for source in [l, r] {
        assert!(g.connect(source, join, 1));
    }
    assert_eq!(points(&g.evaluate_node(id)), p);
    assert!(g.models.shape_error(id, t).is_none());
    let link = g.get(id).unwrap().links().find(|l| l.group).unwrap();
    g.disconnect_link(link);
    assert_eq!(paired(&g, id, t), None);
    shifted(&g, id, join, Vec3::Z * 2.);
    let pin = g.expose(join, l).unwrap();
    assert!(g.connect(pin, id, 2));
    g.pair_by_name(id);
    assert_eq!(points(&g.evaluate_node(id)), p);
    g.remove_output(pin);
    assert_eq!(paired(&g, id, t), None);
    g.validate().unwrap();
}

#[test]
fn incompatible_fields_are_isolated_and_ambiguous_names_leave_assignments_alone() {
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::CUBE), None);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let a = target(&mut g, base, "Smile", [1., 0., 0.]);
    let b = target(&mut g, base, "Lift", [0., 1., 0.]);
    let bad = field(&mut g, other, "Smile", &[(1, 1.)]);
    let id = g.add_from_selection(blend(), &[base, a, b, bad]);
    set(&mut g, id, a, 1.);
    set(&mut g, id, b, 1.);
    for domain in [Element::Edge, Element::Face] {
        let v = g.add(Kind::attribute(domain), Some(base));
        assert!(!g.connect(v, id, 2));
    }
    assert!(!g.connect(base, id, 2));
    assert!(!g.connect(bad, id, 2));
    assert!(!g.connect(id, bad, 0));
    g.pair_by_name(id);
    shifted(&g, id, base, Vec3::Y);
    assert!(g.models.shape_error(id, a).is_some());
    let good = field(&mut g, base, "Smile", &[(3, 1.)]);
    assert!(g.connect(good, id, 2));
    g.pair_by_name(id);
    assert_eq!(paired(&g, id, a).unwrap().wire, bad);
    g.remove(&[bad]);
    assert_eq!(paired(&g, id, a), None);
    g.pair_by_name(id);
    assert_eq!(paired(&g, id, a).unwrap().wire, good);
    let rest = points(&g.evaluate_node(base));
    assert_eq!(
        points(&g.evaluate_node(id))[3],
        rest[3] + Vec3::new(1., 1., 0.)
    );
    g.attribute_mut(good)
        .unwrap()
        .configure(AttributeType::Color, AttributeType::Color.settings());
    shifted(&g, id, base, Vec3::Y);
    assert!(g.models.shape_error(id, a).is_some());
    g.validate().unwrap();
}

#[test]
fn pairs_follow_branch_edits_duplication_and_legacy_weight_loading() {
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::CUBE), None);
    let a = target(&mut g, base, "Smile", [2., 0., 0.]);
    let f = field(&mut g, base, "Smile", &[(1, 0.5)]);
    let id = g.add_from_selection(blend(), &[base, a, f]);
    set(&mut g, id, a, 0.25);
    g.pair_by_name(id);
    let t = shape(&mut g, a, [0., 1., 0.]);
    assert_eq!(paired(&g, id, t).unwrap().wire, f);
    g.remove(&[t]);
    g.rename(a, "Grin");
    g.pair_by_name(id);
    assert_eq!(paired(&g, id, a).unwrap().wire, f);
    let [copy, second, mask]: [NodeId; 3] = g.duplicate(&[id, a, f]).try_into().unwrap();
    assert_eq!(
        paired(&g, copy, second),
        Some(WeightField {
            wire: mask,
            member: mask
        })
    );
    assert_eq!(points(&g.evaluate_node(id)), points(&g.evaluate_node(copy)));
    g.disconnect(copy, 1);
    assert_eq!(paired(&g, copy, second), None);
    assert_eq!(paired(&g, id, a).unwrap().wire, f);
    g.validate().unwrap();
    let old: Kind = serde_json::from_str(&format!(r#"{{"BlendShape":{{"{a}":0.25}}}}"#)).unwrap();
    g.get_mut(id).unwrap().kind = old;
    assert_eq!(weight(&g, id, a), 0.25);
    assert_eq!(paired(&g, id, a), None);
    shifted(&g, id, base, Vec3::X * 0.5);
    g.validate().unwrap();
}

#[test]
fn editor_wires_two_attributes_pairs_by_name_and_saves_manual_assignment() {
    let mut h = transforms::cube();
    let base = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = target(g, base, "Blink", [1., 0., 0.]);
    let b = target(g, base, "Smile", [0., 1., 0.]);
    let x = field(g, base, "Blink", &[(0, 1.)]);
    let y = field(g, base, "Lower mask", &[(1, 0.5)]);
    let id = g.add_from_selection(blend(), &[base, a, b]);
    for t in [a, b] {
        set(g, id, t, 1.);
    }
    for (n, x, y) in [
        (base, -215., 0.),
        (a, 0., 0.),
        (b, 0., 95.),
        (x, 215., 0.),
        (y, 215., 95.),
        (id, 0., 220.),
    ] {
        g.get_mut(n).unwrap().position = [x, y];
    }
    h.studio.selected = vec![id];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let socket = h.node(id).right_top() - vec2(h.node(id).width() * 0.25, 0.);
    for attr in [x, y] {
        h.drag(PointerButton::Primary, h.node(attr).center_bottom(), socket);
    }
    assert_eq!(h.studio.graph.get(id).unwrap().attributes, [x, y]);
    h.label("Blend Shapes");
    h.label("0 / 2 paired");
    h.click(h.label("Pair by Name"));
    h.label("1 / 2 paired");
    assert_eq!(paired(&h.studio.graph, id, a).unwrap().wire, x);
    h.click(h.label("Unpaired"));
    h.click(h.label("Lower mask"));
    h.label("2 / 2 paired");
    assert_eq!(paired(&h.studio.graph, id, b).unwrap().wire, y);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(paired(&h.studio.graph, id, b), None);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(paired(&h.studio.graph, id, b).unwrap().wire, y);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("paired.uv");
    h.studio.save_project(&file).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&file).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    assert_eq!(
        points(&loaded.graph.evaluate_node(id)),
        points(&h.studio.graph.evaluate_node(id))
    );
    h.drag(PointerButton::Secondary, socket, socket);
    h.label("Disconnect attributes");
    h.click(h.label(&h.studio.graph.get(y).unwrap().name));
    assert_eq!(paired(&h.studio.graph, id, b), None);
    assert_eq!(paired(&h.studio.graph, id, a).unwrap().wire, x);
}

#[test]
fn combined_rows_mute_and_solo_without_losing_weights_or_masks() {
    let mut h = transforms::cube();
    let base = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let rest = points(&g.evaluate_node(base));
    let a = target(g, base, "Smile", [4., 0., 0.]);
    let b = target(g, base, "Lift", [0., 2., 0.]);
    let f = field(g, base, "Smile", &[(0, 0.5)]);
    let id = g.add_from_selection(blend(), &[base, a, b, f]);
    for t in [a, b] {
        set(g, id, t, 0.5);
    }
    g.pair_by_name(id);
    h.studio.selected = vec![id];
    h.frame(vec![]);
    h.frame(vec![]);

    let buttons = |name| {
        h.labels
            .iter()
            .filter(|(s, _)| s == name)
            .map(|(_, p)| *p)
            .collect::<Vec<_>>()
    };
    let mute = buttons("Mute");
    let solo = buttons("Solo");
    assert_eq!((mute.len(), solo.len()), (2, 2));
    // Both the target and its attribute are called Smile on this row.
    assert_eq!(
        buttons("Smile")
            .iter()
            .filter(|p| (p.y - mute[0].y).abs() < 2.)
            .count(),
        2
    );
    assert!((h.label("Unpaired").y - solo[1].y).abs() < 2.);
    h.click(mute[0]);
    shifted(&h.studio.graph, id, base, Vec3::Y);
    h.click(solo[0]);
    let mut isolated = rest.clone();
    isolated[0] += Vec3::X;
    assert_eq!(points(&h.studio.graph.evaluate_node(id)), isolated);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solo.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    assert_eq!(points(&restored.graph.evaluate_node(id)), isolated);

    h.click(solo[1]);
    shifted(&h.studio.graph, id, base, Vec3::Y);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(points(&h.studio.graph.evaluate_node(id)), isolated);
    h.key(Key::Y, Modifiers::COMMAND);
    h.click(solo[1]);
    shifted(&h.studio.graph, id, base, Vec3::Y);
    h.click(mute[0]);
    assert_eq!(
        points(&h.studio.graph.evaluate_node(id))[0],
        isolated[0] + Vec3::Y
    );
    assert_eq!(paired(&h.studio.graph, id, a).unwrap().wire, f);

    h.studio.sidebar_width = Some(310.);
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(h.label("M"));
    assert_eq!(points(&h.studio.graph.evaluate_node(id)), isolated);
    let at = pos2(h.label("Weight").x, h.label("M").y);
    h.frame(vec![Event::PointerMoved(at), Event::Paste("0.25".into())]);
    assert_eq!(points(&h.studio.graph.evaluate_node(id)), isolated);
    h.click(h.label("S"));
    shifted(&h.studio.graph, id, base, Vec3::Y * 0.5);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(points(&h.studio.graph.evaluate_node(id)), isolated);
}

#[test]
fn mutes_and_solo_follow_target_wires_on_copy_edit_and_disconnect() {
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::CUBE), None);
    let a = target(&mut g, base, "Smile", [1., 0., 0.]);
    let b = target(&mut g, base, "Lift", [0., 1., 0.]);
    let c = target(&mut g, base, "Blink", [0., 0., 1.]);
    let id = g.add_from_selection(blend(), &[base, a, b, c]);
    for t in [a, b, c] {
        set(&mut g, id, t, 1.);
    }
    let Kind::BlendShape(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.mix.solo = Some(a);
    s.mix.muted.insert(b);
    let [copy, ca, cb]: [NodeId; 3] = g.duplicate(&[id, a, b]).try_into().unwrap();
    let Kind::BlendShape(s) = &g.get(copy).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(s.mix.solo, Some(ca));
    assert_eq!(s.mix.muted, [cb].into());
    let edit = shape(&mut g, a, [0., 0., 2.]);
    shifted(&g, id, base, Vec3::new(1., 0., 2.));
    g.validate().unwrap();
    g.remove(&[edit]);
    shifted(&g, id, base, Vec3::X);
    g.disconnect(id, 1);
    shifted(&g, id, base, Vec3::Z);
    g.disconnect(id, 1);
    g.validate().unwrap();
    shifted(&g, copy, base, Vec3::X);
    let Kind::BlendShape(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    assert!(s.mix.solo.is_none() && s.mix.muted.is_empty());
    s.mix.solo = Some(a);
    assert!(g.validate().is_err());
}
