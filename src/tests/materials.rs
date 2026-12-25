use super::*;

#[test]
fn open_edit_close_material_tree() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.selected = vec![3];
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(h.label("Edit material nodes…"));
    h.frame(vec![]);
    h.label("Material nodes");
    h.label("3D Viewport");
    h.label("Node Properties");
    h.label("Material Output");
    h.click(h.label("Tools"));
    h.label("Save material…");
    h.label("Export mesh and material…");
    h.label("Load material…");
    h.label("Bake saved material…");
    h.label("Bake surface…");
    h.click(h.label("Tools"));
    h.click(h.label("Add"));
    let search = h.label("Search nodes…");
    h.click(search);
    h.frame(vec![Event::Text("noise texture".into())]);
    h.frame(vec![]);
    let noise = h
        .labels
        .iter()
        .find(|(t, _)| t == "Noise Texture")
        .unwrap()
        .1;
    h.click(noise);
    h.frame(vec![]);
    let tree = |h: &Harness| {
        serde_json::to_value(h.studio.graph.get(3).unwrap()).unwrap()["shader"].clone()
    };
    assert_eq!(tree(&h)["nodes"][2]["id"], "ShaderNodeTexNoise");
    let port = |node: usize, output: bool, slot: usize| {
        h.ctx
            .read_response(Id::unique(("material socket", 3u64, node, output, slot)))
            .unwrap()
            .rect
            .center()
    };
    let from = port(2, true, 1);
    let to = port(0, false, 0);
    assert!(from.y < to.y);
    assert!(to.y < port(0, true, 0).y);
    assert!(port(0, true, 0).y < port(1, false, 0).y);
    h.drag(PointerButton::Primary, from, to);
    assert_eq!(tree(&h)["links"][1]["output"], "Color");
    assert_eq!(tree(&h)["links"][1]["input"], "Base Color");
    h.drag(PointerButton::Secondary, to, to);
    assert_eq!(tree(&h)["links"].as_array().unwrap().len(), 1);
    h.click(from);
    h.click(to);
    assert_eq!(tree(&h)["links"].as_array().unwrap().len(), 2);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(tree(&h)["links"].as_array().unwrap().len(), 1);
    h.click(h.label("‹  Back"));
    h.frame(vec![]);
    assert!(h.studio.material_editor.is_none());
    h.label("Edit material nodes…");
}

fn shader(h: &Harness) -> serde_json::Value {
    serde_json::to_value(h.studio.graph.get(3).unwrap().shader.as_ref().unwrap()).unwrap()
}

fn material_node(h: &Harness, index: usize) -> Rect {
    h.rect(("material node", 3u64, index))
}

#[test]
fn material_graph_uses_docked_views_and_nested_groups() {
    let mut h = Harness::new(vec2(1440., 920.));
    let before = h.rect("orbit");
    let mat = h.node(3);
    h.click(mat.center());
    h.click(mat.center());
    h.frame(vec![]);
    h.label("Material nodes");
    assert_eq!(before, h.rect("orbit"));
    let canvas = h.rect("canvas");
    assert!(canvas.contains_rect(material_node(&h, 0)));
    h.click(h.label("Show all sockets"));
    h.frame(vec![]);
    let expanded = material_node(&h, 0);
    assert!(canvas.contains_rect(expanded));
    let first = h.rect(("material socket", 3u64, 0usize, false, 0usize));
    let last = h.rect(("material socket", 3u64, 0usize, false, 33usize));
    assert!(
        first.right() < last.left() && canvas.contains_rect(first) && canvas.contains_rect(last)
    );
    h.click(h.label("Show all sockets"));
    h.frame(vec![]);
    let at = canvas.left_top() + vec2(128., 34.);
    h.tab_search(at, "Group");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.placing_nodes());
    assert_eq!(shader(&h)["nodes"].as_array().unwrap().len(), 2);
    h.click(at);
    assert!(!h.studio.placing_nodes());
    assert_eq!(shader(&h)["nodes"][2]["id"], "ShaderNodeGroup");
    h.click(h.label("Open group"));
    h.frame(vec![]);
    assert!(material_node(&h, 0).bottom() < material_node(&h, 1).top());
    h.label("Group Input");
    h.label("Group Output");
    h.click(h.label("‹  Parent graph"));
    h.frame(vec![]);
    h.label("Open group");
    h.frame(vec![Event::PointerMoved(canvas.center())]);
    h.key(Key::Space, Modifiers::CTRL);
    h.click(h.label("Inputs"));
    h.label("Open group");
    h.click(h.label("Inputs"));
    h.key(Key::Space, Modifiers::CTRL);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.material_editor.is_none());
    assert_eq!(h.rect("orbit"), before);
    assert_eq!(h.node(3), mat);
}

#[test]
fn material_selection_placement_cut_and_undo_do_not_edit_geometry() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.open_material(3);
    h.frame(vec![]);
    h.frame(vec![]);
    let before = h.studio.graph.clone();
    let from = material_node(&h, 0).center_bottom();
    let to = h
        .rect(("material socket", 3u64, 1usize, false, 0usize))
        .center();
    let mid = from.lerp(to, 0.5);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.drag(
        PointerButton::Secondary,
        mid - vec2(70., 0.),
        mid + vec2(70., 0.),
    );
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(shader(&h)["links"].as_array().unwrap().is_empty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    let start = material_node(&h, 0).min - vec2(20., 18.);
    let end = material_node(&h, 1).max + vec2(20., 18.);
    h.drag(PointerButton::Primary, start, end);
    h.key(Key::D, Modifiers::SHIFT);
    assert!(h.studio.placing_nodes());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.placing_nodes());
    assert_eq!(h.studio.graph, before);
    h.key(Key::D, Modifiers::SHIFT);
    h.click(end);
    assert_eq!(shader(&h)["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(shader(&h)["links"].as_array().unwrap().len(), 2);
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.selected, [3]);
    let center = material_node(&h, 0).center();
    h.drag(PointerButton::Primary, center, center + vec2(47., 6.));
    assert_eq!(
        shader(&h)["nodes"][0]["position"],
        serde_json::json!([40., 0.])
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn material_panels_share_edits_and_preserve_layout_on_reload() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.open_material(3);
    h.frame(vec![]);
    h.click(h.label("Nodes"));
    h.label("View on mesh");
    let picker = pos2(h.rect("canvas").left() + 22., h.label("Material nodes").y);
    h.click(picker);
    let split = h
        .labels
        .iter()
        .find(|(t, _)| t.trim() == "Split Vertical")
        .unwrap()
        .1;
    h.click(split);
    h.frame(vec![]);
    let copy = |h: &Harness| {
        h.ctx
            .read_response(panel_id(1, ("material node", 3u64, 0usize)))
            .unwrap()
            .rect
    };
    let left = material_node(&h, 0);
    let right = copy(&h);
    assert!(left.right() < right.left());
    let pos = right.center();
    h.drag(PointerButton::Middle, pos, pos + vec2(34., -16.));
    assert_eq!(material_node(&h, 0), left);
    let moved = copy(&h);
    assert_eq!(moved.center(), pos + vec2(34., -16.));
    h.drag(
        PointerButton::Primary,
        moved.center(),
        moved.center() + vec2(43., 0.),
    );
    assert!(material_node(&h, 0).left() > left.left());
    let saved = shader(&h);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("vertical.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.studio.open_material(3);
    h.frame(vec![]);
    assert_eq!(shader(&h), saved);
    assert!(material_node(&h, 0).bottom() < material_node(&h, 1).top());
    assert!(copy(&h).left() > material_node(&h, 0).right());
}

#[test]
fn material_properties_share_the_numeric_editor_and_undo() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.open_material(3);
    h.frame(vec![]);
    h.frame(vec![]);
    let before = h.studio.graph.clone();
    let x = h.rect("canvas").right() - 80.;
    let metallic = pos2(x, h.label("Metallic").y);
    let roughness = pos2(x, h.label("Roughness").y);
    h.drag(PointerButton::Primary, metallic, roughness);
    h.label("Set 2 values");
    h.frame(vec![Event::Text("0.625".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    for input in ["Metallic", "Roughness"] {
        assert_eq!(shader(&h)["nodes"][0]["inputs"][input], 0.625);
    }
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn node_tools_shader_clipboard_keeps_internal_wires_and_protects_active_output() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.open_material(3);
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(material_node(&h, 0).center());
    h.key(Key::A, Modifiers::NONE);
    h.key(Key::C, Modifiers::CTRL);
    let text = h.clipboard.take().unwrap();
    let before = shader(&h);
    h.frame(vec![Event::Paste(text.clone())]);
    assert!(h.studio.placing_nodes());
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(shader(&h), before);
    h.frame(vec![Event::Paste(text)]);
    h.click(h.rect("canvas").center() + vec2(100., 0.));
    let after = shader(&h);
    assert_eq!(after["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(after["links"][1]["from"], 2);
    assert_eq!(after["links"][1]["to"], 3);
    assert_ne!(after["nodes"][3]["active"], true);
    h.studio.graph.validate().unwrap();
    h.key(Key::Z, Modifiers::CTRL);
    assert_eq!(shader(&h), before);
}
