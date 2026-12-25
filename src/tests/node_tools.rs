use super::*;
use uv3d::parameters::{ParameterRef, Value};

fn editor() -> Harness {
    let mut h = Harness::new(vec2(1440., 920.));
    let p = h.rect("canvas").center();
    h.frame(vec![Event::PointerMoved(p)]);
    h
}

#[test]
fn node_tools_group_frame_move_duplicate_ungroup_and_undo() {
    let mut h = editor();
    h.studio.selected = vec![1, 2];
    let model = h.studio.graph.evaluate().parts[0].model;
    h.key(Key::G, Modifiers::CTRL);
    assert_eq!(h.studio.graph.containers.len(), 1);
    assert!(h.studio.graph.containers[0].closed);
    h.label("Expose parameter…");
    let at = h.rect(("container", 0usize)).center();
    let before = h.studio.graph.get(1).unwrap().position;
    h.drag(PointerButton::Primary, at, at + vec2(65., 10.));
    assert_ne!(before, h.studio.graph.get(1).unwrap().position);
    assert_eq!(h.studio.graph.evaluate().parts[0].model, model);
    let at = h.rect(("container", 0usize)).center();
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::D, Modifiers::SHIFT);
    h.click(at + vec2(100., 50.));
    assert_eq!(h.studio.graph.containers.len(), 2);
    h.key(Key::G, Modifiers::CTRL | Modifiers::ALT);
    assert_eq!(h.studio.graph.containers.len(), 1);
    h.key(Key::P, Modifiers::SHIFT);
    assert!(!h.studio.graph.containers.last().unwrap().group);
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(h.studio.graph.containers.len(), 1);
    h.studio.graph.validate().unwrap();
}

#[test]
fn node_tools_copy_between_projects_preserves_internal_links_and_cancels() {
    let mut from = editor();
    from.studio.selected = vec![1, 2, 3];
    from.key(Key::G, Modifiers::CTRL);
    from.key(Key::C, Modifiers::CTRL);
    let text = from.clipboard.unwrap();
    let mut to = editor();
    let before = to.studio.graph.clone();
    to.frame(vec![Event::Paste(text.clone())]);
    assert!(to.studio.placing_nodes());
    assert_eq!(to.studio.graph.get(5).unwrap().inputs[0], Some(4));
    assert_eq!(to.studio.graph.get(6).unwrap().inputs[0], Some(5));
    assert_eq!(to.studio.graph.containers[0].members, [4, 5, 6]);
    to.key(Key::Escape, Modifiers::NONE);
    assert_eq!(to.studio.graph, before);
    to.frame(vec![Event::Paste(text)]);
    to.click(to.rect("canvas").center() + vec2(110., 20.));
    to.studio.graph.validate().unwrap();
    assert_eq!(to.studio.graph.nodes.len(), 6);
    to.key(Key::Z, Modifiers::CTRL);
    assert_eq!(to.studio.graph, before);
}

#[test]
fn node_tools_double_click_wire_then_bypass_and_toggle_thumbnail() {
    let mut h = editor();
    let middle = h.node(1).center_bottom().lerp(
        h.node(2).center_top() - vec2(h.node(2).width() / 6., 0.),
        0.5,
    );
    h.click(middle);
    h.click(middle);
    assert!(matches!(
        h.studio.graph.get(4).map(|n| &n.kind),
        Some(Kind::Reroute)
    ));
    assert_eq!(h.studio.graph.get(2).unwrap().inputs[0], Some(4));
    h.studio.selected = vec![2];
    if let Kind::Transform(t) = &mut h.studio.graph.get_mut(2).unwrap().kind {
        t.translation[0] = 3.;
    }
    assert_eq!(h.studio.graph.evaluate().parts[0].model.w_axis.x, 3.);
    h.key(Key::M, Modifiers::NONE);
    assert_eq!(h.studio.graph.evaluate().parts[0].model.w_axis.x, 0.);
    h.key(Key::M, Modifiers::NONE);
    assert_eq!(h.studio.graph.evaluate().parts[0].model.w_axis.x, 3.);
    h.key(Key::P, Modifiers::NONE);
    assert!(h.studio.graph.get(2).unwrap().thumbnail);
    h.key(Key::L, Modifiers::SHIFT);
    assert!(h.node(1).bottom() < h.node(4).top());
    assert!(h.node(4).bottom() < h.node(2).top());
    assert!(h.node(2).bottom() < h.node(3).top());
    h.studio.graph.remove(&[4]);
    assert_eq!(h.studio.graph.get(2).unwrap().inputs[0], Some(1));
    h.studio.graph.validate().unwrap();
}

#[test]
fn node_tools_group_clipboard_remaps_parameters_and_timeline() {
    let mut graph = Graph::default();
    let time = graph.add(Kind::Timeline, None);
    let id = ParameterRef::new(1, "tube_radius");
    graph
        .set_driver(
            &id,
            Some(
                uv3d::drivers::Driver::new("r / 4")
                    .with_variable("r", ParameterRef::new(1, "radius")),
            ),
        )
        .unwrap();
    assert!(graph.key_node(1, Some("radius"), false));
    graph.organize(&[1, 2], true).unwrap();
    graph.containers[0].exposed.push(id);
    graph.organize(&[1, 2, 3], true).unwrap();
    assert!(graph.organize(&[2, 3], true).is_err());
    let saved = serde_json::to_string(&graph.fragment(&[1, 2, 3, time]).unwrap()).unwrap();
    let mut g = Graph::default();
    let ids = g.paste(serde_json::from_str(&saved).unwrap()).unwrap();
    assert_eq!(
        g.containers[0].exposed[0],
        ParameterRef::new(ids[0], "tube_radius")
    );
    assert_eq!(g.timeline.active_id(), Some(ids[3]));
    assert!(!g.get(ids[0]).unwrap().tracks.is_empty());
    assert_eq!(
        g.input(&g.containers[0].exposed[0])
            .unwrap()
            .sources()
            .next()
            .unwrap()
            .node,
        ids[0]
    );
    assert_eq!(
        g.parameter_field(&g.containers[0].exposed[0])
            .unwrap()
            .value,
        Value::Float(0.35)
    );
    g.remove(&[ids[0], ids[2]]);
    g.validate().unwrap();
    assert!(g.containers[0].exposed.is_empty());
    let mut only = Graph::default();
    only.paste(graph.fragment(&[2]).unwrap()).unwrap();
    assert_eq!(only.get(4).unwrap().primary_input(), None);
}

#[test]
fn node_tools_viewer_retains_output_and_saves_editor_settings() {
    let mut h = editor();
    h.studio.selected = vec![3];
    let before = h.studio.graph.evaluate().counts();
    let viewer = h.add("Geometry Viewer");
    assert_eq!(h.studio.graph.evaluate_node(viewer).counts(), before);
    let mask = vertex_mask(&h.studio.graph.evaluate_node(1).parts[0], 24);
    h.studio.graph.add(Kind::Attribute(mask), Some(1));
    h.studio.graph.get_mut(3).unwrap().profile = true;
    h.studio.graph.get_mut(3).unwrap().thumbnail = true;
    h.studio.graph.organize(&[1, 2], false).unwrap();
    h.studio.graph.toggle_mute(&[2]);
    h.frame(vec![]);
    h.label("Vertex positions in world space");
    h.click(h.label("Vertex Attribute · Vertex · Boolean · 1"));
    h.frame(vec![]);
    h.label("Part    Element    Value");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("editor.uv");
    h.studio.write_project_copy(&path).unwrap();
    let restored = Studio::read_project(&path).unwrap();
    assert_eq!(h.studio.graph, restored.graph);
    assert_eq!(restored.graph.evaluate().counts(), before);
}

#[test]
fn node_tools_menu_and_preview_spacing() {
    let mut h = editor();
    h.studio.selected = vec![1, 2, 3];
    h.key(Key::P, Modifiers::NONE);
    assert!(h.node(1).bottom() < h.node(2).top());
    assert!(h.node(2).bottom() < h.node(3).top());
    h.key(Key::F4, Modifiers::NONE);
    h.label("Evaluation statistics");
    h.label("Load nodes…");
}
