use super::filters::attribute;
use super::*;
use crate::graph::AttributeType;
use Element::{Edge, Face, Vertex};

fn named(g: &mut Graph, mesh: NodeId, domain: Element, weight: f32) -> NodeId {
    let a = attribute(g, mesh, domain, &[(0, weight)]);
    g.get_mut(a).unwrap().attribute_name = "Weight".into();
    a
}

pub(super) fn values(g: &Graph, id: NodeId) -> Vec<f32> {
    let data = g.evaluated_attribute(id).unwrap();
    g.attribute_preview(id)
        .parts
        .iter()
        .map(|p| data.parts.get(&p.key).map_or(0., |v| v.value(0)))
        .collect()
}

#[test]
fn joins_by_name_and_domain_in_mesh_order_and_zero_fills_gaps() {
    let mut g = Graph::empty();
    let [left, middle, right] = std::array::from_fn(|_| g.add(Kind::Source(Primitive::CUBE), None));
    let a = named(&mut g, left, Vertex, 0.25);
    let b = named(&mut g, right, Vertex, 1.);
    let faces = named(&mut g, middle, Face, 0.75);
    let other = attribute(&mut g, middle, Vertex, &[(0, 0.6)]);
    let join = g.add(Kind::JoinMesh, None);
    for id in [b, faces, a, other] {
        assert!(g.connect(id, join, 1));
    }
    assert_eq!(g.attribute_members(join), [b, faces, other]);
    let pin = g.expose(join, b).unwrap();
    let face = g.expose(join, faces).unwrap();
    let separate = g.expose(join, other).unwrap();
    assert_eq!(g.expose(join, b), Some(pin));
    assert_eq!(
        g.evaluated_attribute(pin).unwrap().data_type,
        AttributeType::Float
    );
    assert_eq!(values(&g, pin), [0.25, 0., 1.]);
    assert_eq!(values(&g, face), [0., 0.75, 0.]);
    assert_eq!(values(&g, separate), [0., 0.6, 0.]);
    let invert = g.add(Kind::InvertAttribute, None);
    assert!(g.connect(pin, invert, 0));
    assert_eq!(values(&g, invert), [0.75, 1., 0.]);
    assert_eq!(g.evaluated_attribute(invert).unwrap().count(), 23);
    let link = g.get(join).unwrap().links().find(|l| l.from == b).unwrap();
    g.disconnect_link(link);
    assert_eq!(g.expose(join, a), Some(pin));
    g.get_mut(b).unwrap().attribute_name = "Detached".into();
    g.sync_field_name(b);
    assert_eq!(g.field_label(pin), "Weight · Vertex");
    g.get_mut(b).unwrap().attribute_name = "Weight".into();
    g.sync_field_name(b);
    assert_eq!(values(&g, invert), [0.75, 1., 1.]);
    assert!(g.connect(b, join, 1));
    g.disconnect(join, 0);
    assert_eq!(values(&g, pin), [0., 1.]);
    assert!(g.connect(left, join, 0));
    assert_eq!(values(&g, pin), [0.25, 0., 1.]);
    assert!(g.validate().is_ok());
}

#[test]
fn joined_branches_have_independent_overrides_on_shared_geometry() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let a = g.add(Kind::Transform(Default::default()), Some(cube));
    let b = g.add(Kind::Transform(Default::default()), None);
    assert!(g.connect(cube, b, 0));
    let c = g.add(Kind::Material(Default::default()), Some(b));
    let left = named(&mut g, a, Edge, 0.2);
    let right = named(&mut g, b, Edge, 0.8);
    let both = named(&mut g, cube, Edge, 0.5);
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(&g.get(join).unwrap().inputs[..2], &[Some(a), Some(c)]);
    assert!(g.connect(left, join, 1));
    let pin = g.expose(join, left).unwrap();
    assert_eq!(values(&g, pin), [0.2, 0.]);
    assert!(g.connect(both, join, 1));
    assert_eq!(values(&g, pin), [0.2, 0.5]);
    assert!(g.connect(right, join, 1));
    assert_eq!(values(&g, pin), [0.2, 0.8]);
}

#[test]
fn disconnecting_one_of_two_parallel_group_wires_keeps_the_other() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = named(g, cube, Face, 0.5);
    let sub = g.add(Kind::Subdivision(Default::default()), Some(cube));
    assert!(g.connect(a, sub, 3));
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(sub, join, 1));
    let pin = g.expose(join, a).unwrap();
    assert_eq!(values(g, pin), [0.5]);
    h.studio.selected = vec![join];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    let rect = h.node(sub);
    let offset = vec2(rect.width() / 5., 0.);
    let attrs = rect.right_bottom() - offset;
    h.drag(PointerButton::Secondary, attrs, attrs);
    h.click(h.label("Join Mesh · Attributes"));
    let node = h.studio.graph.get(join).unwrap();
    assert!(node.attributes.is_empty());
    assert_eq!(node.inputs, [Some(sub), None]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(values(&h.studio.graph, pin), [0.5]);
    let mesh = rect.left_bottom() + offset;
    h.drag(PointerButton::Secondary, mesh, mesh);
    h.click(h.label("Join Mesh · Mesh"));
    let node = h.studio.graph.get(join).unwrap();
    assert_eq!(node.attributes, [sub]);
    assert_eq!(node.inputs, [None, None]);
    assert!(h.studio.graph.validate().is_ok());
}

#[test]
fn nested_join_routes_groups_and_pins_and_preserves_wires_across_save_and_duplicate() {
    let mut g = Graph::empty();
    let [left, right] = std::array::from_fn(|_| g.add(Kind::Source(Primitive::CUBE), None));
    let a = named(&mut g, left, Face, 0.25);
    let inner = g.add(Kind::JoinMesh, None);
    assert!(g.connect(a, inner, 1));
    let last = g.add(Kind::Source(Primitive::CUBE), None);
    let b = named(&mut g, last, Face, 0.75);
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(inner, join, 1));
    assert!(g.connect(b, join, 1));
    let pin = g.expose(join, a).unwrap();
    assert_eq!(values(&g, pin), [0.25, 0., 0.75]);
    let sub = g.add(Kind::Subdivision(Default::default()), Some(join));
    assert!(g.connect(pin, sub, 3));
    let mapped = g.expose(sub, pin).unwrap();
    assert_eq!(values(&g, mapped), [0.25, 0., 0.75]);
    let transform = g.add(Kind::Transform(Default::default()), Some(sub));
    assert!(g.connect(mapped, transform, 1));
    assert!(!g.connect(mapped, join, 1));
    assert!(!g.connect(pin, join, 1));
    assert!(!g.connect(mapped, inner, 0));
    assert!(g.validate().is_ok());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joined.uv");
    let mut studio = Studio {
        graph: g,
        ..Default::default()
    };
    studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(studio.graph, loaded.graph);
    let g = &mut loaded.graph;
    let copies = g.duplicate(&[transform, sub, join, inner, left, right, last, a, b]);
    let copy = g.get(copies[0]).unwrap().inputs[1].unwrap();
    assert_ne!(copy, mapped);
    assert_eq!(g.attribute_mesh(copy), Some(copies[1]));
    assert_eq!(values(g, copy), [0.25, 0., 0.75]);
    g.remove_output(pin);
    assert!(g.get(sub).unwrap().attributes.is_empty());
    assert!(g.evaluated_attribute(mapped).is_err());
    g.remove(&[sub]);
    assert_eq!(g.get(transform).unwrap().inputs, [Some(join), None]);
    assert_eq!(values(g, copy), [0.25, 0., 0.75]);
    assert!(g.validate().is_ok());
}

#[test]
fn output_menu_disconnects_individual_wires_and_undo_restores_them() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = named(g, cube, Vertex, 0.4);
    let join = g.add(Kind::JoinMesh, None);
    let invert = g.add(Kind::InvertAttribute, None);
    for (id, pos) in [
        (cube, [0., 0.]),
        (a, [190., 80.]),
        (join, [0., 160.]),
        (invert, [0., 260.]),
    ] {
        g.get_mut(id).unwrap().position = pos;
    }
    h.studio.selected = vec![join];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    let rect = h.node(join);
    let dx = vec2(rect.width() / 3., 0.);
    h.drag(
        PointerButton::Primary,
        h.node(a).center_bottom(),
        rect.right_top() - dx,
    );
    assert_eq!(h.studio.graph.get(join).unwrap().attributes, [a]);
    let group = rect.right_bottom() - dx;
    h.drag(PointerButton::Secondary, group, group);
    h.click(h.label("Weight · Vertex"));
    let socket = h.node(join).center_bottom();
    let pin = h.studio.graph.get(join).unwrap().outputs[0].id;
    h.click(socket);
    assert_eq!(h.studio.objects.preview_output, Some(pin));
    h.label("Preview");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.objects.preview_output, None);
    h.drag(PointerButton::Primary, socket, h.node(invert).center_top());
    assert_eq!(h.studio.graph.get(invert).unwrap().inputs, [Some(pin)]);
    assert_eq!(values(&h.studio.graph, invert), [0.6]);
    h.drag(PointerButton::Secondary, socket, socket);
    h.click(h.label("Invert Attribute · Attribute"));
    assert_eq!(h.studio.graph.get(invert).unwrap().inputs, [None]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(invert).unwrap().inputs, [Some(pin)]);
    h.drag(PointerButton::Secondary, socket, socket);
    h.click(h.label("Remove output socket"));
    assert!(h.studio.graph.get(join).unwrap().outputs.is_empty());
    assert_eq!(h.studio.graph.get(invert).unwrap().inputs, [None]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(invert).unwrap().inputs, [Some(pin)]);
    let y = h.label("Attributes").y;
    h.click(pos2(h.size.x - 30., y));
    assert!(h.studio.graph.get(join).unwrap().attributes.is_empty());
    assert_eq!(h.studio.graph.get(join).unwrap().inputs, [Some(cube), None]);
}

#[test]
fn editing_shared_field_names_updates_outputs_and_cached_results() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let a = attribute(g, cube, Vertex, &[(0, 0.3)]);
    let b = named(g, other, Vertex, 0.6);
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(a, join, 1));
    assert!(g.connect(b, join, 1));
    let pin = g.expose(join, a).unwrap();
    assert_eq!(values(g, pin), [0.3, 0.]);
    g.rename(a, "Tint");
    assert_eq!(g.field_label(pin), "Tint · Vertex");
    h.studio.selected = vec![a];
    h.frame(vec![]);
    let y = h.label("Attribute name").y;
    h.click(pos2(h.size.x - 90., y));
    h.frame(vec![Event::Text("Weight".into())]);
    let g = &h.studio.graph;
    assert_eq!(g.get(a).unwrap().name, "Tint");
    assert_eq!(g.field_label(pin), "Weight · Vertex");
    assert_eq!(g.attribute_members(join), [a]);
    assert_eq!(values(g, pin), [0.3, 0.6]);
    assert!(g.validate().is_ok());
}
