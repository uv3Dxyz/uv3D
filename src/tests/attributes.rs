use super::*;
use crate::{graph::AttributeType, viewport::Mode};
use glam::{Mat4, Vec3};

fn attribute_cube(mode: &str) -> (Harness, NodeId) {
    domain_cube(mode, Element::Vertex)
}

fn domain_cube(mode: &str, domain: Element) -> (Harness, NodeId) {
    let mut h = transforms::cube();
    let id = h.add(domain.attribute_name());
    h.click(h.label(mode));
    h.frame(vec![Event::PointerMoved(pos2(440., 550.))]);
    (h, id)
}

fn float_paint_cube() -> (Harness, NodeId) {
    float_paint_domain(Key::Num1)
}

fn float_paint_domain(key: Key) -> (Harness, NodeId) {
    let domain = match key {
        Key::Num2 => Element::Edge,
        Key::Num3 => Element::Face,
        _ => Element::Vertex,
    };
    let (mut h, id) = domain_cube("Paint Mode", domain);
    h.click(h.label("Boolean"));
    h.click(h.label("Float"));
    (h, id)
}

fn painted_value(h: &Harness, id: NodeId, i: u32) -> f32 {
    h.studio
        .graph
        .attribute(id)
        .unwrap()
        .parts
        .values()
        .next()
        .map_or(0., |p| p.value(i))
}

fn toggle_mirror(h: &mut Harness, name: &str) {
    let old = h.studio.objects.brushes[&h.studio.selected[0]].symmetry;
    let row = h.label("Symmetry").y;
    let pos = h
        .labels
        .iter()
        .find(|(text, p)| text == name && (p.y - row).abs() < 3.)
        .unwrap()
        .1;
    h.click(pos);
    assert_ne!(
        h.studio.objects.brushes[&h.studio.selected[0]].symmetry,
        old
    );
}

#[test]
fn resizing_during_paint_restores_the_original_attribute() {
    let (mut h, id) = float_paint_cube();
    let before = h.studio.graph.clone();
    let p = pos2(294., 420.);
    h.pointer_button(PointerButton::Primary, p, true);
    assert!(h.studio.graph.attribute(id).unwrap().count() > 0);
    h.size.x += 120.;
    h.frame(vec![]);
    h.pointer_button(PointerButton::Primary, p, false);
    assert_eq!(h.studio.graph, before);
    assert!(!h.studio.objects.busy());
}

#[test]
fn mirrored_vertex_strokes_combine_all_axes_and_undo_together() {
    let (mut h, id) = float_paint_cube();
    assert_eq!(h.studio.objects.brushes[&id].symmetry, [false; 3]);
    let before = h.studio.graph.clone();
    for (name, count) in [("X", 2), ("Y", 4), ("Z", 8)] {
        toggle_mirror(&mut h, name);
        h.click(pos2(294., 420.));
        assert_eq!(h.studio.graph.attribute(id).unwrap().count(), count);
        for i in 0..8 {
            let expected = match name {
                "X" => i == 4 || i == 5,
                "Y" => i >= 4,
                _ => true,
            };
            assert_eq!(painted_value(&h, id, i), f32::from(expected));
        }
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.graph, before);
    }
    toggle_mirror(&mut h, "X");
    toggle_mirror(&mut h, "Y");
    h.click(pos2(294., 420.));
    assert_eq!(painted_value(&h, id, 0), 1.);
    assert_eq!(painted_value(&h, id, 4), 1.);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 2);
}

#[test]
fn mirror_axes_follow_input_rotation_and_keep_attributes_local_to_the_node() {
    let (mut h, id) = float_paint_cube();
    let graph = &mut h.studio.graph;
    let source = graph.get(id).unwrap().inputs[0].unwrap();
    let rotated = graph.add_transform(
        source,
        Transform {
            rotation: [0., 0., 90.],
            ..Default::default()
        },
        None,
    );
    assert!(graph.connect(rotated, id, 0));
    h.frame(vec![]);
    toggle_mirror(&mut h, "X");
    h.click(pos2(581., 432.));
    let a = h.studio.graph.attribute(id).unwrap();
    assert_eq!(&*a.parts.values().next().unwrap().elements, &[4, 5]);
    let other = h
        .studio
        .graph
        .add(Kind::Attribute(Default::default()), Some(rotated));
    h.studio
        .objects
        .set_mode(&h.studio.graph, other, Mode::Paint);
    assert_eq!(h.studio.objects.brushes[&other].symmetry, [false; 3]);
}

#[test]
fn mirrored_boolean_stroke_reaches_the_other_join_input_and_can_be_cancelled() {
    let mut h = transforms::cube();
    let graph = &mut h.studio.graph;
    let first = h.studio.selected[0];
    let second = graph.add(Kind::Source(Primitive::CUBE), None);
    for (id, x) in [(first, -1.25), (second, 1.25)] {
        graph.add_transform(
            id,
            Transform {
                translation: [x, 0., 0.],
                ..Default::default()
            },
            None,
        );
    }
    let join = graph.add(Kind::JoinMesh, None);
    let id = graph.add(Kind::attribute(Element::Face), Some(join));
    h.studio.selected = vec![id];
    h.studio.objects.set_mode(graph, id, Mode::Paint);
    h.frame(vec![]);
    let at = pos2(260., 550.);
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::Num3, Modifiers::NONE);
    toggle_mirror(&mut h, "X");
    let before = h.studio.graph.clone();
    h.pointer_button(PointerButton::Primary, at, true);
    let a = h.studio.graph.attribute(id).unwrap();
    assert_eq!(a.parts.len(), 2);
    for part in a.parts.values() {
        assert_eq!(&*part.elements, &[2]);
    }
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, at, false);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn planar_overlap_is_applied_once_on_faces_and_edges_for_all_actions() {
    for (key, at, indices) in [
        (Key::Num2, pos2(433., 426.), vec![0, 5, 8, 11]),
        (Key::Num3, pos2(440., 550.), vec![2, 3]),
    ] {
        let (mut h, id) = float_paint_domain(key);
        h.frame(vec![Event::PointerMoved(at)]);
        h.key(key, Modifiers::NONE);
        let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
        brush.symmetry = [true; 3];
        brush.weight = 0.4;
        h.click(h.label("Draw"));
        h.click(h.label("Add"));
        h.click(at);
        let a = h.studio.graph.attribute(id).unwrap();
        assert_eq!(&*a.parts.values().next().unwrap().elements, &indices);
        for &i in &indices {
            assert_eq!(painted_value(&h, id, i), 0.4);
        }
        h.click(h.label("Add"));
        h.click(h.label("Subtract"));
        h.studio.objects.brushes.get_mut(&id).unwrap().weight = 0.1;
        h.click(at);
        for &i in &indices {
            assert_eq!(painted_value(&h, id, i), 0.3);
        }
        h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
        h.click(at);
        for &i in &indices {
            assert!((painted_value(&h, id, i) - 0.06).abs() < 0.0001);
        }
        h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
        h.click(at);
        assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 0);
    }
}

#[test]
fn falloff_popup_changes_mirrored_weights_and_custom_handles() {
    let (mut h, id) = float_paint_cube();
    toggle_mirror(&mut h, "X");
    h.click(h.label("Smooth"));
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Linear"));
    h.key(Key::Escape, Modifiers::NONE);
    let at = pos2(315., 420.);
    h.click(at);
    let weight = painted_value(&h, id, 4);
    assert!((0.42..0.58).contains(&weight), "linear weight {weight}");
    assert!((painted_value(&h, id, 5) - weight).abs() < 0.0001);
    h.click(h.label("Linear"));
    h.click(h.label("Custom"));
    h.frame(vec![]);
    let middle = h.label("Center") + vec2(108., -70.);
    h.drag(PointerButton::Primary, middle, middle + vec2(0., -23.));
    let curve = h.studio.objects.brushes[&id].falloff;
    assert!(curve.sample(AttributeType::Float, 0.5) > 0.65);
    h.key(Key::Escape, Modifiers::NONE);
    h.click(at);
    assert!(painted_value(&h, id, 4) > weight);
    assert_eq!(painted_value(&h, id, 4), painted_value(&h, id, 5));
}

#[test]
fn draw_add_and_subtract_apply_amount_and_strength_once_and_clamp() {
    let (mut h, id) = float_paint_cube();
    let at = pos2(294., 420.);
    let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
    brush.weight = 0.75;
    brush.strength = 0.5;
    h.click(at);
    assert_eq!(painted_value(&h, id, 4), 0.375);
    h.click(h.label("Draw"));
    h.click(h.label("Add"));
    h.drag(PointerButton::Primary, at, at + vec2(5., 1.));
    assert_eq!(painted_value(&h, id, 4), 0.75);
    h.click(at);
    assert_eq!(painted_value(&h, id, 4), 1.);
    h.click(h.label("Add"));
    h.click(h.label("Subtract"));
    h.click(at);
    assert_eq!(painted_value(&h, id, 4), 0.625);
    h.studio.objects.brushes.get_mut(&id).unwrap().strength = 1.;
    h.click(at);
    assert_eq!(painted_value(&h, id, 4), 0.);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(painted_value(&h, id, 4), 0.625);
}

#[test]
fn smooth_reads_the_original_neighbors_for_each_mesh_domain() {
    for (domain, pos, expected) in [
        (Key::Num1, pos2(294., 420.), 0.25),
        (Key::Num2, pos2(433., 426.), 0.2),
        (Key::Num3, pos2(440., 550.), 0.2),
    ] {
        let (mut h, id) = float_paint_domain(domain);
        h.frame(vec![Event::PointerMoved(pos)]);
        h.key(domain, Modifiers::NONE);
        h.click(pos);
        let a = h.studio.graph.attribute(id).unwrap();
        assert_eq!(a.count(), 1);
        let element = a.parts.values().next().unwrap().elements[0];
        h.click(h.label("Draw"));
        h.click(h.label("Smooth"));
        h.click(pos);
        assert!((painted_value(&h, id, element) - expected).abs() < 1e-5);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(painted_value(&h, id, element), 1.);
    }
}

#[test]
fn shift_temporarily_smooths_during_a_stroke_without_changing_the_selected_brush() {
    let (mut h, id) = float_paint_cube();
    let a = pos2(294., 420.);
    let b = pos2(581., 432.);
    h.click(h.label("Draw"));
    h.click(h.label("Add"));
    let before = h.studio.graph.clone();
    h.pointer_button(PointerButton::Primary, a, true);
    assert_eq!(painted_value(&h, id, 4), 1.);
    h.frame(vec![
        Event::ModifiersChanged(Modifiers::SHIFT),
        Event::PointerMoved(b),
    ]);
    // Both endpoints use the values from the start of the smooth pass.
    assert_eq!(painted_value(&h, id, 4), 0.25);
    assert_eq!(painted_value(&h, id, 5), 0.25);
    assert_eq!(h.studio.objects.brushes[&id].kind.name(), "Add");
    h.frame(vec![
        Event::ModifiersChanged(Modifiers::NONE),
        Event::PointerMoved(b + vec2(1., 0.)),
    ]);
    h.pointer_button(PointerButton::Primary, b, false);
    assert_eq!(painted_value(&h, id, 5), 1.);
    assert_eq!(painted_value(&h, id, 4), 0.25);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn boolean_smoothing_removes_an_isolated_vertex_and_ctrl_erases() {
    let (mut h, id) = attribute_cube("Paint Mode");
    let pos = pos2(581., 432.);
    h.click(pos);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos);
    assert_eq!(painted_value(&h, id, 5), 0.);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.click(pos);
    assert_eq!(painted_value(&h, id, 5), 1.);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(pos);
    assert_eq!(painted_value(&h, id, 5), 0.);
}

#[test]
fn brush_radial_adjustments_confirm_cancel_and_do_not_frame_or_paint() {
    let (mut h, id) = attribute_cube("Paint Mode");
    let before = h.studio.graph.clone();
    let camera = h.studio.camera.clone();
    let start = pos2(244., 420.);
    let at = pos2(294., 420.);
    h.frame(vec![Event::PointerMoved(start)]);
    let radius = h.studio.objects.brushes[&id].radius;
    h.key(Key::F, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.frame(vec![Event::PointerMoved(at)]);
    assert_eq!(h.studio.objects.brushes[&id].radius, radius + 50.);
    h.click(at);
    assert!(!h.studio.objects.busy());
    h.key(Key::F, Modifiers::SHIFT);
    h.frame(vec![Event::PointerMoved(at - vec2(75., 0.))]);
    assert_eq!(h.studio.objects.brushes[&id].strength, 0.5);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    h.key(Key::F, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(at + vec2(300., 0.))]);
    assert_eq!(h.studio.objects.brushes[&id].radius, 300.);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.objects.brushes[&id].radius, radius + 50.);
    h.key(Key::F, Modifiers::SHIFT);
    h.frame(vec![Event::PointerMoved(at)]);
    h.drag(PointerButton::Secondary, at, at);
    assert_eq!(h.studio.objects.brushes[&id].strength, 0.5);
    assert!(!h.studio.objects.busy());
    assert!(h.studio.camera == camera);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::F, Modifiers::NONE);
    assert!(h.studio.camera != camera);
    assert!(!h.studio.objects.busy());
}

#[test]
fn vertex_paint_respects_occlusion_on_a_join_and_cancels_with_right_click() {
    let mut h = transforms::cube();
    let graph = &mut h.studio.graph;
    let rear = graph.add(Kind::Source(Primitive::CUBE), None);
    graph.add_transform(
        rear,
        Transform {
            translation: [-0.85, 3.78, -1.01],
            ..Default::default()
        },
        None,
    );
    let join = graph.add(Kind::JoinMesh, None);
    let scene = graph.evaluate_node(join);
    assert_eq!(scene.parts.len(), 2);
    let id = graph.add(Kind::Attribute(Default::default()), Some(join));
    h.studio.selected = vec![id];
    h.studio.objects.set_mode(graph, id, Mode::Paint);
    h.studio.objects.brushes.get_mut(&id).unwrap().radius = 300.;
    h.frame(vec![]);
    let at = pos2(445., 515.);
    h.pointer_button(PointerButton::Primary, at, true);
    let a = h.studio.graph.attribute(id).unwrap();
    assert!(a.parts.contains_key(&scene.parts[0].key));
    assert!(!a.parts.contains_key(&scene.parts[1].key));
    h.pointer_button(PointerButton::Secondary, at, true);
    h.pointer_button(PointerButton::Secondary, at, false);
    h.pointer_button(PointerButton::Primary, at, false);
    assert!(!h.studio.objects.busy());
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 0);
}

#[test]
fn adjacent_float_faces_keep_distinct_values_and_use_maximum_shared_weight() {
    let (mut h, id) = domain_cube("Edit Mode", Element::Face);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(h.label("Boolean"));
    h.click(h.label("Float"));
    for (pos, value) in [(pos2(430., 510.), 0.25), (pos2(454., 403.), 0.75)] {
        h.studio.objects.brushes.get_mut(&id).unwrap().weight = value;
        h.click(pos);
        assert_eq!(h.studio.objects.count(), 1);
        h.key(Key::Enter, Modifiers::NONE);
    }
    let scene = h.studio.graph.attribute_preview(id);
    let a = h.studio.graph.attribute(id).unwrap();
    let part = &a.parts[&scene.parts[0].key];
    assert_eq!(
        part.entries().collect::<Vec<_>>(),
        vec![(1, 0.75), (2, 0.25)]
    );
    assert_eq!(&*part.vertices, &[0, 1, 4, 5, 6, 7]);
    assert_eq!(&*part.weights, &[0.25, 0.25, 0.75, 0.75, 0.75, 0.75]);
    let display = h.studio.objects.display_mesh(&scene, Some(id), Some(a));
    for (face, expected) in [(0, 0.), (1, 0.75), (2, 0.25)] {
        for &v in &display.indices[face * 6..face * 6 + 6] {
            assert_eq!(display.vertices[v as usize].weight, expected);
        }
    }
    h.click(h.label("Float"));
    h.click(h.label("Boolean"));
    let a = h.studio.graph.attribute(id).unwrap();
    assert_eq!(a.parts[&scene.parts[0].key].value(2), 1.);
    h.key(Key::Z, Modifiers::COMMAND);
    let a = h.studio.graph.attribute(id).unwrap();
    assert_eq!(a.parts[&scene.parts[0].key].value(2), 0.25);
}

#[test]
fn attribute_viewport_modes_preserve_selection_and_survive_disconnection() {
    let mut h = transforms::cube();
    let id = h.add("Vertex Attribute");
    let pos = pos2(294., 420.);
    h.frame(vec![Event::PointerMoved(pos)]);
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos);
    h.click(h.label("Edit Mode"));
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Paint Mode"));
    assert_eq!(h.studio.objects.mode(id), Mode::Paint);
    h.frame(vec![Event::PointerMoved(pos)]);
    let radius = h.studio.objects.brushes[&id].radius;
    h.key(Key::CloseBracket, Modifiers::NONE);
    assert!(h.studio.objects.brushes[&id].radius > radius);
    h.click(pos);
    h.click(h.label("Edit Mode"));
    assert_eq!(h.studio.objects.count(), 1);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 1);
    h.click(h.label("Clear all"));
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 0);
    h.frame(vec![Event::PointerMoved(pos)]);
    h.key(Key::Num2, Modifiers::NONE);
    assert_eq!(
        h.studio.graph.attribute(id).unwrap().domain,
        Element::Vertex
    );
    h.studio.graph.disconnect(id, 0);
    h.frame(vec![]);
    h.label("Connect a mesh to the green input.");
    assert_eq!(h.studio.objects.mode(id), Mode::Object);
}

#[test]
fn attribute_edit_assigns_and_removes_only_selected_elements() {
    let (mut h, id) = attribute_cube("Edit Mode");
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    let before = h.studio.graph.clone();
    h.drag(PointerButton::Primary, pos2(260., 389.), pos2(605., 453.));
    assert_eq!(h.studio.objects.count(), 2);
    h.key(Key::G, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    h.click(h.label("Assign"));
    let a = h.studio.graph.attribute(id).unwrap();
    assert_eq!(&*a.parts.values().next().unwrap().elements, &[4, 5]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos2(294., 420.));
    h.key(Key::Delete, Modifiers::NONE);
    let a = h.studio.graph.attribute(id).unwrap();
    assert_eq!(&*a.parts.values().next().unwrap().elements, &[4]);
    assert_eq!(h.studio.selected, [id]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 2);
    h.key(Key::A, Modifiers::NONE);
    h.click(h.label("Remove"));
    assert_eq!(h.studio.graph, before);
    h.click(h.label("Done"));
    assert_eq!(h.studio.objects.mode(id), Mode::Object);
}

#[test]
fn paint_strokes_are_continuous_erasable_and_undoable_in_one_step() {
    let (mut h, id) = attribute_cube("Paint Mode");
    assert_eq!(h.studio.objects.mode(id), Mode::Paint);
    let before = h.studio.graph.clone();
    let a = pos2(294., 420.);
    let b = pos2(581., 432.);
    h.drag(PointerButton::Primary, pos2(210., 410.), pos2(650., 436.));
    let painted = h.studio.graph.clone();
    assert_eq!(
        &*painted
            .attribute(id)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .elements,
        &[4, 5]
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, painted);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(a);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 1);
    h.pointer_button(PointerButton::Primary, b, true);
    assert!(h.studio.objects.busy());
    assert_eq!(h.studio.graph, before);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, b, false);
    assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 1);
    h.click(a);
    assert_eq!(h.studio.graph, painted);
    h.click(h.label("Edit Mode"));
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert_eq!(h.studio.objects.count(), 0);
}

#[test]
fn paint_centers_float_strength_on_a_vertex_and_drives_transform() {
    let (mut h, id) = attribute_cube("Paint Mode");
    h.click(h.label("Boolean"));
    h.click(h.label("Float"));
    assert_eq!(
        h.studio.graph.attribute(id).unwrap().data_type,
        AttributeType::Float
    );
    let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
    brush.strength = 0.5;
    brush.weight = 0.5;
    let pos = pos2(581., 432.);
    h.pointer_button(PointerButton::Primary, pos, true);
    for _ in 0..5 {
        h.frame(vec![Event::PointerMoved(pos + vec2(1., 0.))]);
    }
    h.pointer_button(PointerButton::Primary, pos, false);
    h.frame(vec![]);
    let a = h.studio.graph.attribute(id).unwrap();
    let part = a.parts.values().next().unwrap();
    assert_eq!(part.entries().collect::<Vec<_>>(), vec![(5, 0.25)]);
    let out = h.add("Transform");
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(out).unwrap().kind else {
        panic!()
    };
    t.translation = [4., 0., 0.];
    let scene = h.studio.graph.evaluate_node(out);
    let mesh = h.studio.objects.mesh(&scene, None);
    assert_eq!(mesh.vertices[5].position, [2., -1., 1.]);
    assert_eq!(mesh.vertices[4].position, [-1., -1., 1.]);
}

#[test]
fn attribute_domains_use_visible_edges_and_faces_and_preserve_mesh_visibility() {
    for (key, domain, at, count) in [
        (Key::Num2, Element::Edge, pos2(433., 426.), 2),
        (Key::Num3, Element::Face, pos2(400., 603.), 4),
    ] {
        let (mut h, id) = domain_cube("Paint Mode", domain);
        let cube = h.studio.graph.get(id).unwrap().inputs[0].unwrap();
        h.studio.graph.get_mut(cube).unwrap().visible = false;
        h.key(key, Modifiers::NONE);
        h.click(at);
        let a = h.studio.graph.attribute(id).unwrap();
        assert_eq!(a.domain, domain);
        assert_eq!(a.count(), 1);
        assert_eq!(a.parts.values().next().unwrap().vertices.len(), count);
        h.key(Key::Num1, Modifiers::NONE);
        assert_eq!(h.studio.objects.domain(id), domain);
        h.click(h.label("Edit Mode"));
        h.click(at);
        assert_eq!(h.studio.objects.count(), 1);
        h.key(Key::Tab, Modifiers::NONE);
        assert!(h.studio.graph.evaluate().parts.is_empty());
        assert_eq!(h.studio.objects.mode(id), Mode::Object);
        assert_eq!(h.studio.selected, [id]);
    }
}

fn masked_cube() -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    graph.nodes.clear();
    let cube = graph.add(Kind::Source(Primitive::CUBE), None);
    let mask = vertex_mask(&graph.evaluate().parts[0], 5);
    let output = graph.add_transform(
        cube,
        Transform {
            translation: [2., 0., 0.],
            ..Default::default()
        },
        Some(mask),
    );
    let attribute = graph.get(output).unwrap().inputs[1].unwrap();
    (graph, cube, attribute, output)
}

#[test]
fn attribute_reads_the_pre_transform_mesh_and_rejects_cycles() {
    let (mut graph, cube, attribute, output) = masked_cube();
    let read = graph.get(attribute).unwrap();
    assert_eq!(read.inputs, [Some(cube)]);
    assert!(read.position[1] > graph.get(cube).unwrap().position[1]);
    assert!(read.position[1] < graph.get(output).unwrap().position[1]);
    assert_eq!(
        graph.get(output).unwrap().inputs,
        [Some(cube), Some(attribute)]
    );
    assert!(graph.evaluate_node(attribute).parts.is_empty());
    assert_eq!(graph.evaluate().parts.len(), 1);
    assert!(!graph.connect(output, attribute, 0));
    let second = graph.add(Kind::Attribute(Default::default()), None);
    assert_eq!(graph.get(second).unwrap().inputs, [None]);
    assert!(!graph.connect(attribute, second, 0));
    assert!(!graph.connect(attribute, output, 0));
    assert!(!graph.connect(cube, output, 1));
    assert_eq!(graph.get(attribute).unwrap().inputs, [Some(cube)]);
}

#[test]
fn missing_and_unrelated_mesh_inputs_leave_geometry_unchanged() {
    let (mut graph, cube, attribute, output) = masked_cube();
    let before = graph.evaluate_node(output);
    assert_eq!(&*before.parts[0].deformations[0].vertices, &[5]);
    graph.disconnect(attribute, 0);
    assert_eq!(graph.evaluate_node(output).parts[0].model, Mat4::IDENTITY);
    assert!(graph.evaluate_node(output).parts[0].deformations.is_empty());
    let other = graph.add(Kind::Source(Primitive::CUBE), None);
    assert!(graph.connect(other, attribute, 0));
    assert_eq!(graph.evaluate_node(output).parts[0].model, Mat4::IDENTITY);
    assert!(graph.evaluate_node(output).parts[0].deformations.is_empty());
    assert!(graph.connect(cube, attribute, 0));
    assert_eq!(graph.evaluate_node(output).parts, before.parts);
    graph.disconnect(output, 1);
    assert_eq!(
        graph.evaluate_node(output).parts[0].model.w_axis.truncate(),
        Vec3::X * 2.
    );
}

#[test]
fn modifier_insertion_preserves_the_attribute_branch_and_deletion_keeps_socket_types() {
    let (mut graph, cube, attribute, output) = masked_cube();
    let material = graph.add(Kind::Material(Default::default()), Some(cube));
    assert_eq!(graph.get(attribute).unwrap().inputs, [Some(cube)]);
    assert_eq!(
        graph.get(output).unwrap().inputs,
        [Some(material), Some(attribute)]
    );
    assert_eq!(graph.evaluate().parts[0].deformations.len(), 1);
    graph.remove(&[attribute]);
    assert_eq!(graph.get(output).unwrap().inputs, [Some(material), None]);
    graph.remove(&[material, output]);
    assert!(graph.get(cube).unwrap().visible);
}

#[test]
fn menu_captures_face_selection_and_socket_can_be_rewired_by_dragging() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(440., 550.));
    let attribute = h.add("Face Attribute");
    h.label("Boolean");
    h.label("False");
    h.label("Face");
    let node = h.studio.graph.get(attribute).unwrap();
    assert_eq!(node.inputs, [Some(cube)]);
    assert!(h.studio.graph.get(cube).unwrap().visible);
    let Kind::Attribute(a) = &node.kind else {
        panic!()
    };
    let part = a.parts.values().next().unwrap();
    assert_eq!(&*part.elements, &[2]);
    assert_eq!(&*part.vertices, &[0, 1, 4, 5]);
    let input = h.node(attribute).center_top();
    h.drag(PointerButton::Secondary, input, input);
    assert_eq!(h.studio.graph.get(attribute).unwrap().inputs, [None]);
    h.label("Connect a mesh to the green input.");
    h.drag(PointerButton::Primary, h.node(cube).center_bottom(), input);
    assert_eq!(h.studio.graph.get(attribute).unwrap().inputs, [Some(cube)]);
    let output = h.add("Transform");
    assert_eq!(
        h.studio.graph.get(output).unwrap().inputs,
        [Some(cube), Some(attribute)]
    );
    assert_eq!(
        &*h.studio.graph.evaluate().parts[0].deformations[0].vertices,
        &[0, 1, 4, 5]
    );
}

#[test]
fn tab_placement_can_cancel_and_an_empty_attribute_never_transforms_everything() {
    let mut h = transforms::cube();
    let source = h.studio.selected[0];
    let before = h.studio.graph.clone();
    h.tab_search(h.rect("canvas").center(), "attr");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.editor.placing());
    let attr = h.studio.selected[0];
    assert_eq!(h.studio.graph.get(attr).unwrap().inputs, [Some(source)]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.selected, [source]);
    h.add("Vertex Attribute");
    let output = h.add("Transform");
    h.label("The connected selection is empty.");
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(output).unwrap().kind else {
        panic!()
    };
    t.translation = [10., 0., 0.];
    assert_eq!(h.studio.graph.evaluate().parts[0].model, Mat4::IDENTITY);
}

#[test]
fn capture_and_show_restore_the_exact_edge_selection_and_support_undo() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let attr = h.add("Edge Attribute");
    h.click(h.label("Edit mesh"));
    assert_eq!(h.studio.selected, [cube]);
    h.frame(vec![Event::PointerMoved(pos2(433., 426.))]);
    h.key(Key::Num2, Modifiers::NONE);
    h.click(pos2(433., 426.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos2(437., 701.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(h.studio.objects.count(), 2);
    h.click(h.node(attr).center());
    h.click(h.label("Capture selection"));
    let captured = h.studio.graph.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    let Kind::Attribute(a) = &h.studio.graph.get(attr).unwrap().kind else {
        panic!()
    };
    assert_eq!(a.count(), 0);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, captured);
    h.click(h.node(cube).center());
    h.click(pos2(690., 560.));
    assert_eq!(h.studio.objects.count(), 0);
    h.click(h.node(attr).center());
    h.click(h.label("Show selection"));
    assert_eq!(h.studio.selected, [cube]);
    assert_eq!(h.studio.objects.domain(cube), Element::Edge);
    // Two opposite edges cover four vertices, which would otherwise
    // reconstruct all four boundary edges if only vertices were saved.
    assert_eq!(h.studio.objects.count(), 2);
}

#[test]
fn smooth_attribute_diffuses_one_ring_per_pass_without_changing_its_source() {
    for (domain, pos, count) in [
        (Element::Vertex, pos2(294., 420.), 4),
        (Element::Edge, pos2(433., 426.), 5),
        (Element::Face, pos2(440., 550.), 5),
    ] {
        let (mut h, id) = domain_cube("Paint Mode", domain);
        h.key(
            if domain == Element::Vertex {
                Key::Num3
            } else {
                Key::Num1
            },
            Modifiers::NONE,
        );
        assert_eq!(h.studio.objects.domain(id), domain);
        h.click(pos);
        let source = h.studio.graph.attribute(id).unwrap().clone();
        assert_eq!(source.count(), 1);
        let smooth = h.add("Smooth Attribute");
        h.frame(vec![]);
        h.label("Iterations");
        let g = &mut h.studio.graph;
        assert_eq!(g.get(smooth).unwrap().inputs, [Some(id)]);
        let Kind::SmoothAttribute(s) = &mut g.get_mut(smooth).unwrap().kind else {
            unreachable!()
        };
        s.strength = 1.;
        let first = g.evaluated_attribute(smooth).unwrap().into_owned();
        assert_eq!(first.domain, domain);
        assert_eq!(first.data_type, AttributeType::Float);
        assert_eq!(first.count(), count);
        for (_, v) in first.parts.values().next().unwrap().entries() {
            assert!((v - 1. / count as f32).abs() < 1e-6);
        }
        let second = g.add(
            Kind::SmoothAttribute(crate::graph::Smooth {
                iterations: 1,
                strength: 1.,
            }),
            Some(smooth),
        );
        let chained = g.evaluated_attribute(second).unwrap().into_owned();
        assert!(chained.count() > count);
        g.remove(&[second]);
        let Kind::SmoothAttribute(s) = &mut g.get_mut(smooth).unwrap().kind else {
            unreachable!()
        };
        s.iterations = 2;
        assert_eq!(*g.evaluated_attribute(smooth).unwrap(), chained);
        let output = g.add(
            Kind::Transform(Transform {
                translation: [4., 0., 0.],
                ..Default::default()
            }),
            Some(smooth),
        );
        assert_eq!(
            g.get(output).unwrap().inputs,
            [g.attribute_mesh(id), Some(smooth)]
        );
        assert_eq!(
            *g.transform_mask(g.get(output).unwrap()).unwrap().unwrap(),
            chained
        );
        if domain == Element::Vertex {
            let scene = g.evaluate_node(output);
            let mesh = h.studio.objects.mesh(&scene, None);
            let part = &chained.parts[&scene.parts[0].key];
            for index in 0..8 {
                let initial_x = if index % 2 == 0 { -1. } else { 1. };
                let expected = initial_x + 4. * part.value(index);
                assert!((mesh.vertices[index as usize].position[0] - expected).abs() < 1e-6);
            }
        }
        assert_eq!(g.attribute(id), Some(&source));
        g.remove(&[smooth]);
        assert_eq!(g.get(output).unwrap().inputs[1], Some(id));
        g.validate().unwrap();
    }
}
