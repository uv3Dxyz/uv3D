use super::*;
use crate::{
    graph::AttributeType,
    viewport::{
        Mode,
        proportional::{Distance, Falloff},
    },
};
use glam::Vec3;
use transforms::{begin, cube};

#[test]
fn projected_distance_ignores_depth_from_the_active_view() {
    let mut h = cube();
    select(&mut h, Element::Vertex, &[4]);
    h.click(h.label("Z"));
    h.frame(vec![Event::PointerMoved(pos2(368., 430.))]);
    h.key(Key::O, Modifiers::NONE);
    h.studio.objects.settings.proportional.distance = Distance::Projected;
    h.studio.objects.settings.proportional.radius = 0.5;
    begin(&mut h, Key::G, Key::X, false);
    typed(&mut h, "1");
    let part = mask(&h).parts.values().next().unwrap();
    assert_eq!(&*part.vertices, &[0, 4]);
    assert!(part.value(0) > 0.99);
}

#[test]
fn o_in_numeric_functions_does_not_toggle_proportional_editing() {
    let mut h = cube();
    begin(&mut h, Key::G, Key::Z, false);
    for c in "cos(0)+floor(2.5)+round(2.9)".chars() {
        let mut events = Vec::new();
        if c == 'o' {
            for pressed in [true, false] {
                events.push(Event::Key {
                    key: Key::O,
                    physical_key: Some(Key::O),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        events.push(Event::Text(c.to_string()));
        h.frame(events);
        assert!(!h.studio.objects.settings.proportional.objects);
    }
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(transforms::result(&h).translation, [0., 0., 6.]);
}

fn select(h: &mut Harness, domain: Element, indices: &[u32]) {
    let id = h.studio.selected[0];
    let scene = h.studio.graph.edit_input(id).1;
    let mesh = h.studio.objects.mesh(&scene, None);
    let mut field = Attribute {
        domain,
        ..Default::default()
    };
    field.write(
        &scene,
        &mesh,
        id,
        [(
            scene.parts[0].key.clone(),
            indices.iter().map(|&i| (i, 1.)).collect(),
        )]
        .into(),
    );
    h.studio.objects.show_selection(id, &field);
    h.frame(vec![Event::PointerMoved(pos2(368., 430.))]);
}

fn mask(h: &Harness) -> &Attribute {
    let g = &h.studio.graph;
    let transform = g.get(g.transform_output(h.studio.selected[0])).unwrap();
    g.attribute(transform.inputs[1].unwrap()).unwrap()
}

fn typed(h: &mut Harness, s: &str) {
    h.frame(vec![Event::Text(s.to_owned())]);
    h.key(Key::Enter, Modifiers::NONE);
}

fn wheel(delta: f32) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., delta),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn edit_move_resizes_live_and_persists_float_weights_without_changing_selection() {
    let mut h = cube();
    let id = h.studio.selected[0];
    let camera = h.studio.camera.clone();
    select(&mut h, Element::Vertex, &[4]);
    h.key(Key::O, Modifiers::NONE);
    assert!(h.studio.objects.settings.proportional.enabled);
    assert!(!h.studio.objects.settings.proportional.objects);
    h.studio.objects.settings.proportional.radius = 2.;
    begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![wheel(-40.)]);
    assert!(h.labels.iter().any(|(s, _)| s.contains("Radius 2.3000 m")));
    h.key(Key::O, Modifiers::SHIFT);
    assert!(h.labels.iter().any(|(s, _)| s.starts_with("Sphere")));
    typed(&mut h, "2");
    assert_eq!(h.studio.selected, [h.studio.graph.transform_output(id)]);
    assert_eq!(h.studio.objects.mode(h.studio.selected[0]), Mode::Edit);
    assert_eq!(h.studio.objects.count(), 1);
    let a = mask(&h);
    assert_eq!(a.data_type, AttributeType::Float);
    assert_eq!(a.domain, Element::Vertex);
    let part = a.parts.values().next().unwrap();
    assert_eq!(part.value(4), 1.);
    assert_eq!(part.value(3), 0.);
    let w = (1. - (2_f32 / 2.3).powi(2)).sqrt();
    assert!((part.value(5) - w).abs() < 0.00001);
    let scene = h.studio.graph.evaluate();
    let mesh = h.studio.objects.mesh(&scene, None);
    assert!((mesh.vertices[5].position[0] - (1. + w * 2.)).abs() < 0.0001);
    for _ in 0..10 {
        h.frame(vec![]);
    }
    assert!(camera == h.studio.camera);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("soft.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(h.studio.graph, restored.graph);
    assert!(restored.objects.settings.proportional == h.studio.objects.settings.proportional);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.nodes.len(), 1);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, restored.graph);
}

#[test]
fn menu_distance_options_are_exclusive_and_shortcuts_leave_other_tools_alone() {
    let mut h = cube();
    select(&mut h, Element::Vertex, &[4]);
    h.click(pos2(626., 70.));
    assert!(h.studio.objects.settings.proportional.enabled);
    h.click(pos2(652., 70.));
    h.label("Proportional Editing");
    h.click(h.label("Connected Only"));
    assert!(h.studio.objects.settings.proportional.distance == Distance::Connected);
    h.click(h.label("Projected from View"));
    h.click(h.label("Linear"));
    let options = h.studio.objects.settings.proportional;
    assert!(options.distance == Distance::Projected && options.falloff == Falloff::Linear);
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(pos2(310., 430.))]);
    h.key(Key::O, Modifiers::ALT);
    assert!(h.studio.objects.settings.proportional.distance == Distance::Connected);
    let before = h.studio.graph.clone();
    begin(&mut h, Key::R, Key::Z, false);
    h.frame(vec![wheel(-40.)]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    begin(&mut h, Key::G, Key::Y, false);
    h.key(Key::O, Modifiers::NONE);
    typed(&mut h, "2");
    assert_eq!(mask(&h).data_type, AttributeType::Boolean);
    assert_eq!(mask(&h).count(), 1);
}

#[test]
fn edge_and_face_selections_get_soft_vertex_masks_for_rotation_and_scale() {
    for (domain, tool, seeds) in [(Element::Edge, Key::R, 2), (Element::Face, Key::S, 4)] {
        let mut h = cube();
        select(&mut h, domain, &[0]);
        h.key(Key::O, Modifiers::ALT);
        h.studio.objects.settings.proportional.radius = 3.;
        begin(&mut h, tool, Key::Z, false);
        typed(&mut h, if tool == Key::R { "30" } else { "1.5" });
        let a = mask(&h);
        assert_eq!(a.domain, Element::Vertex);
        let entries = a.parts.values().next().unwrap();
        assert_eq!(entries.entries().filter(|&(_, w)| w == 1.).count(), seeds);
        assert!(entries.entries().any(|(_, w)| w > 0. && w < 1.));
        assert_eq!(h.studio.objects.domain(h.studio.selected[0]), domain);
        assert_eq!(h.studio.objects.count(), 1);
    }
}

#[test]
fn individual_origins_remain_separate_when_influence_regions_touch() {
    let mut h = cube();
    select(&mut h, Element::Vertex, &[0, 7]);
    h.click(h.label("Median Point"));
    h.click(h.label("Individual Origins"));
    h.frame(vec![Event::PointerMoved(pos2(310., 430.))]);
    h.key(Key::O, Modifiers::NONE);
    h.studio.objects.settings.proportional.radius = 5.;
    begin(&mut h, Key::S, Key::X, false);
    typed(&mut h, "2");
    let a = mask(&h);
    let part = a.parts.values().next().unwrap();
    assert_eq!(part.islands.len(), 2);
    assert_eq!(part.vertices.len(), 8);
    let json = serde_json::to_value(a).unwrap();
    let copy: Attribute = serde_json::from_slice(&serde_json::to_vec(a).unwrap()).unwrap();
    assert_eq!(a, &copy);
    let mut bad = json;
    bad["parts"][0]["island_vertices"][0][0] = serde_json::json!(300);
    assert!(serde_json::from_value::<Attribute>(bad).is_err());
}

#[test]
fn object_falloff_uses_visible_origins_and_leaves_other_nodes_unselected() {
    let mut h = cube();
    let id = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let mut others = Vec::new();
    for x in [2., 6.] {
        let cube = g.add(Kind::Source(Primitive::CUBE), None);
        let t = g.add_transform(
            cube,
            Transform {
                translation: [x, 0., 0.],
                ..Default::default()
            },
            None,
        );
        others.push(t);
    }
    h.frame(vec![]);
    h.key(Key::O, Modifiers::NONE);
    assert!(h.studio.objects.settings.proportional.objects);
    h.studio.objects.settings.proportional.radius = 4.;
    begin(&mut h, Key::G, Key::Z, false);
    typed(&mut h, "2");
    assert_eq!(h.studio.selected, [h.studio.graph.transform_output(id)]);
    assert_eq!(transforms::result(&h).translation, [0., 0., 2.]);
    for (&node, z) in others.iter().zip([1., 0.]) {
        let Kind::Transform(t) = h.studio.graph.get(node).unwrap().kind else {
            panic!()
        };
        assert_eq!(t.translation[2], z);
    }
}

#[test]
fn connected_distance_follows_edges_and_ignores_other_joined_parts() {
    for mode in [Distance::Spatial, Distance::Connected] {
        let mut h = cube();
        let g = &mut h.studio.graph;
        g.add(Kind::Source(Primitive::CUBE), None);
        let join = g.add(Kind::JoinMesh, None);
        h.studio.selected = vec![join];
        select(&mut h, Element::Vertex, &[0]);
        h.key(Key::O, Modifiers::NONE);
        h.studio.objects.settings.proportional.distance = mode;
        h.studio.objects.settings.proportional.radius = 3.;
        begin(&mut h, Key::G, Key::Y, false);
        typed(&mut h, "1");
        let a = mask(&h);
        assert_eq!(
            a.parts.len(),
            if mode == Distance::Connected { 1 } else { 2 }
        );
        assert_eq!(
            a.parts.values().next().unwrap().vertices.len(),
            if mode == Distance::Connected { 4 } else { 7 }
        );
    }
}

#[test]
fn curve_gizmo_and_hidden_mesh_vertices_use_the_original_edit_selection() {
    let mut h = cube();
    let id = h.add("Polyline");
    select(&mut h, Element::Vertex, &[0]);
    h.key(Key::O, Modifiers::ALT);
    h.studio.objects.settings.proportional.radius = 3.;
    begin(&mut h, Key::G, Key::Y, false);
    typed(&mut h, "1");
    assert!(mask(&h).count() > 1);
    let g = &h.studio.graph;
    let pin = g.get(g.transform_output(id)).unwrap().inputs[1].unwrap();
    assert!(g.curve_field_domain(pin).is_some());
    let mut h = cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.click(pos2(294., 420.));
    h.key(Key::H, Modifiers::SHIFT);
    assert_eq!(h.studio.objects.hidden_vertices(), 7);
    h.key(Key::O, Modifiers::NONE);
    h.studio.objects.settings.proportional.radius = 10.;
    h.drag(PointerButton::Primary, pos2(364., 426.), pos2(390., 434.));
    assert_eq!(mask(&h).count(), 1);
    assert!(Vec3::from(transforms::result(&h).translation).length() > 0.);
}
