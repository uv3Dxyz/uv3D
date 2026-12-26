use super::*;
use crate::modeling::{Process, process::BooleanOp};

fn search(h: &mut Harness, panel: &str, query: &str) {
    h.frame(vec![Event::PointerMoved(h.rect(panel).center())]);
    h.key(Key::F3, Modifiers::NONE);
    h.label("Command Search");
    assert!(h.ctx.text_edit_focused());
    h.frame(vec![Event::Text(query.to_string())]);
}

#[test]
fn command_search_accepts_typing_in_opening_frame_and_respects_shortcut_hints() {
    let mut h = transforms::cube();
    h.frame(vec![
        Event::Key {
            key: Key::F3,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text("shift+f6".into()),
    ]);
    h.frame(vec![]);
    h.label("Toggle Graph Editor");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.has_panel(Editor::Curves));
}

#[test]
fn tab_search_presets_the_boolean_operation_and_keeps_placement_cancellable() {
    let mut h = transforms::cube();
    let before = h.studio.graph.clone();
    h.tab_search(h.rect("canvas").center(), "intersection");
    h.label("Boolean");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.placing_nodes());
    assert!(matches!(
        h.studio.graph.get(h.studio.selected[0]).unwrap().kind,
        Kind::Process(Process::Boolean(BooleanOp::Intersection))
    ));
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn command_search_runs_unbound_actions_and_does_not_leak_shortcuts() {
    let mut h = Harness::new(vec2(940., 620.));
    let before = h.studio.graph.clone();
    search(&mut h, "canvas", "no such command");
    h.label("No matching commands");
    h.key(Key::Delete, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.ctx.text_edit_focused());
    assert_eq!(h.studio.graph, before);
    search(&mut h, "canvas", "profiler");
    h.label("Performance Profiler");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.has_panel(Editor::Profiler));
    assert_eq!(h.studio.graph, before);
}

#[test]
fn command_search_adds_boolean_in_selection_order_and_undo_restores_operands() {
    let mut h = transforms::cube();
    let a = h.studio.selected[0];
    search(&mut h, "orbit", "add cube");
    h.key(Key::Enter, Modifiers::NONE);
    let b = h.studio.selected[0];
    assert_ne!(a, b);
    h.studio.selected = vec![a, b];
    search(&mut h, "canvas", "boolean");
    h.label("Boolean");
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    let id = h.studio.selected[0];
    let node = h.studio.graph.get(id).unwrap();
    assert!(matches!(
        node.kind,
        Kind::Process(Process::Boolean(BooleanOp::Union))
    ));
    assert_eq!(node.inputs, [Some(a), Some(b)]);
    h.frame(vec![]);
    h.click(h.label("Intersection"));
    assert!(matches!(
        h.studio.graph.get(id).unwrap().kind,
        Kind::Process(Process::Boolean(BooleanOp::Intersection))
    ));
    h.key(Key::Z, Modifiers::CTRL);
    h.key(Key::Z, Modifiers::CTRL);
    assert!(h.studio.graph.get(id).is_none());
    assert!(h.studio.graph.get(a).unwrap().visible && h.studio.graph.get(b).unwrap().visible);
}

#[test]
fn command_search_keeps_source_panel_for_mouse_and_keyboard() {
    let mut h = transforms::cube();
    h.studio.selected.clear();
    search(&mut h, "canvas", "select all nodes");
    h.click(h.label("Select All Nodes"));
    assert_eq!(h.studio.selected.len(), 1);
    search(&mut h, "orbit", "toggle edit mode");
    h.click(h.label("Toggle Edit Mode"));
    assert!(h.studio.objects.editing(h.studio.selected[0]));
    search(&mut h, "orbit", "select all");
    h.key(Key::Enter, Modifiers::NONE);
    search(&mut h, "orbit", "hide selected");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    h.key(Key::Tab, Modifiers::NONE);
    search(&mut h, "orbit", "move");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
}

#[test]
fn command_search_direct_edit_commands_capture_the_selection() {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    search(&mut h, "orbit", "solidify");
    h.key(Key::Enter, Modifiers::NONE);
    let id = h.studio.selected[0];
    let modifier = h.studio.graph.get(id).unwrap();
    assert!(matches!(modifier.kind, Kind::Solidify(_)));
    assert!(modifier.inputs[1].is_some());
    h.studio.graph.validate().unwrap();
}

#[test]
fn command_search_keyboard_shortcuts_remain_isolated_from_node_search_and_modal_tools() {
    let mut h = transforms::cube();
    h.tab_search(h.rect("canvas").center(), "Boolean");
    h.key(Key::F3, Modifiers::NONE);
    assert!(Popup::is_any_open(&h.ctx));
    assert!(!h.labels.iter().any(|(s, _)| s == "Command Search"));
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::G, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.key(Key::F3, Modifiers::NONE);
    assert!(!h.labels.iter().any(|(s, _)| s == "Command Search"));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
}

#[test]
fn command_search_uses_shader_catalog_inside_materials() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.open_material(3);
    h.frame(vec![]);
    let count = h.studio.graph.nodes.len();
    search(&mut h, "canvas", "noise texture");
    h.label("Noise Texture");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.nodes.len(), count);
    assert_eq!(
        serde_json::to_value(h.studio.graph.get(3).unwrap()).unwrap()["shader"]["nodes"][2]["id"],
        "ShaderNodeTexNoise"
    );
}

#[test]
fn command_search_from_edit_menu_and_escape_leave_scene_unchanged() {
    let mut h = Harness::new(vec2(1440., 920.));
    let original = h.studio.graph.clone();
    h.click(h.label("Edit"));
    h.click(h.label("Command Search…"));
    h.frame(vec![]);
    h.label("Command Search");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, original);
}
