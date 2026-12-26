use super::*;

fn preferences(h: &mut Harness) {
    h.click(h.label("Edit"));
    h.click(h.label("Keymap…"));
    for _ in 0..4 {
        h.frame(vec![]);
    }
    let save = h.label("Save Keymap");
    assert!(save.y > 0. && save.y + 10. < h.size.y, "{save:?}");
}

#[test]
fn keymap_capture_at_minimum_size_saves_cancels_and_restores() {
    let mut h = Harness::new(vec2(940., 620.));
    preferences(&mut h);
    let initial = h.studio.graph.clone();
    h.click(h.label("Ctrl+Z"));
    h.key(Key::F1, Modifiers::NONE);
    assert!(!h.studio.help);
    h.label("Reassign here");
    h.click(h.label("Reassign here"));
    h.click(h.label("Cancel"));
    assert_eq!(Shortcut::Undo.hint(&h.ctx), "Ctrl+Z");
    assert_eq!(Shortcut::Help.hint(&h.ctx), "F1");
    assert_eq!(h.studio.graph, initial);
    preferences(&mut h);
    h.click(h.label("Ctrl+Z"));
    h.key(Key::F2, Modifiers::SHIFT);
    h.label("Shift+F2");
    h.click(h.label("Save Keymap"));
    assert_eq!(Shortcut::Undo.hint(&h.ctx), "Shift+F2");
    let new = h.add("Cube");
    h.key(Key::Z, Modifiers::CTRL);
    assert!(h.studio.graph.get(new).is_some());
    h.key(Key::F2, Modifiers::SHIFT);
    assert!(h.studio.graph.get(new).is_none());
    preferences(&mut h);
    h.click(h.label("Restore Defaults"));
    h.click(h.label("Save Keymap"));
    assert_eq!(Shortcut::Undo.hint(&h.ctx), "Ctrl+Z");
}

#[test]
fn keymap_nodes_and_viewport_can_share_a_rebound_key() {
    let mut h = Harness::new(vec2(1440., 920.));
    preferences(&mut h);
    h.click(h.label("Node Editor"));
    h.click(h.label("Tab"));
    h.key(Key::G, Modifiers::NONE);
    h.click(h.label("Save Keymap"));
    assert_eq!(Shortcut::AddNode.hint(&h.ctx), "G");
    assert_eq!(Shortcut::Move.hint(&h.ctx), "G");
    let at = h.rect("canvas").center();
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(!Popup::is_any_open(&h.ctx));
    h.frame(vec![
        Event::Key {
            key: Key::G,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text("g".into()),
    ]);
    assert!(Popup::is_any_open(&h.ctx));
    h.frame(vec![Event::Text("cube".into())]);
    h.label("Cube");
}

#[test]
fn keymap_menu_right_click_and_capture_escape_do_not_execute_the_command() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.label("View"));
    let p = h.label("Graph Editor");
    h.drag(PointerButton::Secondary, p, p);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert!(!h.studio.has_panel(Editor::Curves));
    h.click(h.label("Shift+F6"));
    h.key(Key::Escape, Modifiers::NONE);
    h.click(h.label("Shift+F6"));
    h.key(Key::F3, Modifiers::NONE);
    h.click(h.label("Reassign here"));
    h.click(h.label("Save Keymap"));
    assert_eq!(Shortcut::ShowGraph.hint(&h.ctx), "F3");
    h.key(Key::F6, Modifiers::SHIFT);
    assert!(!h.studio.has_panel(Editor::Curves));
    h.key(Key::F3, Modifiers::NONE);
    assert!(h.studio.has_panel(Editor::Curves));
}

#[test]
fn keymap_custom_viewport_transform_does_not_type_its_opening_character() {
    let mut h = transforms::cube();
    preferences(&mut h);
    h.click(h.label("3D Viewport"));
    h.click(h.label("G"));
    h.key(Key::J, Modifiers::SHIFT);
    h.click(h.label("Save Keymap"));
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::G, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    let press = |key, modifiers| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    h.frame(vec![
        press(Key::J, Modifiers::SHIFT),
        Event::Text("J".into()),
        press(Key::X, Modifiers::NONE),
        Event::Text("x".into()),
        Event::Text("2.5".into()),
        press(Key::Enter, Modifiers::NONE),
    ]);
    assert_eq!(transforms::result(&h).translation, [2.5, 0., 0.]);
}
