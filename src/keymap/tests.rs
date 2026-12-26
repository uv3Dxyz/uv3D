use super::*;

#[test]
fn default_bindings_do_not_overlap() {
    Keymap::default().validate().unwrap();
}

#[test]
fn all_bindings_round_trip_by_key_name() {
    for &key in Key::ALL {
        let c = Chord {
            key,
            mods: CTRL | ALT | SHIFT,
        };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Chord>(&json).unwrap(), c);
    }
}

#[test]
fn keymap_round_trip_overrides_conflicts_and_invalid_imports() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("keymap.json");
    let mut map = Keymap::default();
    let mut alt = Binding::new(Key::F2, CTRL | SHIFT);
    map.set(Action::ModePie, vec![alt]);
    map.set(Action::AddNode, vec![alt]);
    map.set(Action::Help, vec![]);
    map.set(Action::CommandSearch, vec![]);
    let mut undo = Action::Undo.defaults().to_vec();
    undo[0].enabled = false;
    undo.push(Binding::new(Key::F3, 0));
    map.set(Action::Undo, undo);
    map.write(&path).unwrap();
    assert_eq!(Keymap::read(&path).unwrap(), map);
    let ctx = Context::default();
    Keymap::read(&path).unwrap().install(&ctx);
    assert_eq!(Action::Undo.hint(&ctx), "F3");
    assert!(Action::Help.hint(&ctx).is_empty());
    assert_eq!(Action::ModePie.hint(&ctx), "Ctrl+Shift+F2");
    map.set(Action::Save, vec![alt]);
    assert!(map.write(&path).is_err());
    assert_eq!(Keymap::read(&path).unwrap().label(Action::Save), "Ctrl+S");
    alt.enabled = false;
    map.set(Action::Save, vec![alt]);
    map.validate().unwrap();
    for invalid in [
        r#"{"version":2,"overrides":{}}"#,
        r#"{"version":1,"overrides":{"unknown":[]}}"#,
        r#"{"version":1,"overrides":{"undo":[{"chord":"Escape","enabled":true}]}}"#,
        r#"{"version":1,"overrides":{"undo":[{"chord":"Ctr+Y","enabled":true}]}}"#,
    ] {
        std::fs::write(&path, invalid).unwrap();
        assert!(Keymap::read(&path).is_err());
    }
}

#[test]
fn native_clipboard_events_obey_the_binding_and_ignore_repeats() {
    let mut map = Keymap::default();
    assert!(map.event(Action::CopyKeys, &Event::Copy));
    map.set(Action::CopyKeys, vec![Binding::new(Key::J, ALT)]);
    assert!(!map.event(Action::CopyKeys, &Event::Copy));
    let event = |repeat, modifiers| Event::Key {
        key: Key::J,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers,
    };
    assert!(map.event(Action::CopyKeys, &event(false, Modifiers::ALT)));
    assert!(!map.event(Action::CopyKeys, &event(true, Modifiers::ALT)));
    assert!(!map.event(Action::CopyKeys, &event(false, Modifiers::NONE)));
}

#[test]
fn example_node_shortcuts_include_alternates_and_keep_edit_mode_delete_independent() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/Node-Shortcuts.json");
    let map = Keymap::read(&path).unwrap();
    assert!(map.label(Action::CommandSearch).is_empty());
    assert_eq!(Keymap::default().label(Action::CommandSearch), "F3");
    assert_eq!(map.label(Action::AddNode), "Shift+A / F3 / Tab");
    assert_eq!(map.label(Action::FrameNodes), "Home / F");
    assert_eq!(map.label(Action::Delete), "Delete / X");
    assert_eq!(map.label(Action::Dissolve), "X");
}
