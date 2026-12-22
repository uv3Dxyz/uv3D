use super::*;
use crate::{
    modeling::{Bevel, MAX_SEGMENTS},
    viewport::Mode,
};

fn selected_face() -> Harness {
    let mut h = transforms::cube();
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    assert_eq!(h.studio.objects.count(), 1);
    h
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

fn press(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn cancel_modeling_restores_selection_camera_history_and_graph() {
    let mut h = selected_face();
    let before = h.studio.graph.clone();
    let selected = h.studio.selected.clone();
    let camera = h.studio.camera.clone();
    let cube = selected[0];
    for (key, mods) in [
        (Key::E, Modifiers::NONE),
        (Key::I, Modifiers::NONE),
        (Key::B, Modifiers::CTRL),
    ] {
        for cancel in 0..3 {
            h.frame(vec![Event::PointerMoved(pos2(415., 500.))]);
            h.key(key, mods);
            h.frame(vec![Event::PointerMoved(pos2(514., 470.)), wheel(60.)]);
            assert!(h.studio.objects.busy());
            assert_eq!(h.studio.graph, before);
            match cancel {
                0 => h.key(Key::Escape, Modifiers::NONE),
                1 => h.drag(PointerButton::Secondary, pos2(500., 470.), pos2(500., 470.)),
                _ => h.frame(vec![Event::WindowFocused(false)]),
            }
            h.frame(vec![]);
            assert!(!h.studio.objects.busy());
            assert_eq!(h.studio.graph, before);
            assert_eq!(h.studio.selected, selected);
            assert_eq!(h.studio.objects.mode(cube), Mode::Edit);
            assert_eq!(h.studio.objects.count(), 1);
            assert!(h.studio.camera == camera);
        }
    }
    h.key(Key::E, Modifiers::NONE);
    h.click(pos2(580., 410.));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.nodes.len(), 3);
    h.frame(vec![wheel(-35.)]);
    assert!(h.studio.camera != camera);
}

#[test]
fn mouse_changes_the_preview_and_signed_extrusion_and_click_commits_it() {
    for (key, mods, dx, name) in [
        (Key::E, Modifiers::NONE, 40., "Distance"),
        (Key::E, Modifiers::NONE, -40., "Distance"),
        (Key::I, Modifiers::NONE, 40., "Thickness"),
        (Key::B, Modifiers::CTRL, 40., "Width"),
    ] {
        let mut h = selected_face();
        let p = pos2(415. + dx, 500.);
        h.key(key, mods);
        let readout = |h: &Harness| {
            h.labels
                .iter()
                .find(|(t, _)| t.starts_with(name) && t.contains(" m"))
                .unwrap()
                .0
                .clone()
        };
        let initial = readout(&h);
        h.frame(vec![Event::PointerMoved(p)]);
        let next = readout(&h);
        assert_ne!(initial, next);
        h.click(p);
        let node = h.studio.graph.get(h.studio.selected[0]).unwrap();
        let value = match node.kind {
            Kind::Extrude(e) => e.distance,
            Kind::Inset(i) => i.thickness,
            Kind::Bevel(b) => b.width,
            _ => panic!(),
        };
        assert_eq!(value.signum(), dx.signum());
        assert!(value.abs() > 0.01);
        assert!(next.contains(&format!("{value:.4}")));
    }
}

#[test]
fn typing_overrides_mouse_and_bevel_wheel_does_not_zoom() {
    let mut h = selected_face();
    let camera = h.studio.camera.clone();
    h.key(Key::B, Modifiers::CTRL);
    h.frame(vec![
        wheel(-20.),
        wheel(20.),
        wheel(20.),
        wheel(20.),
        wheel(-20.),
        Event::Text("1/4".into()),
    ]);
    h.frame(vec![Event::PointerMoved(pos2(570., 460.))]);
    h.label("Width   [1/4] m    •    Segments   3");
    h.click(pos2(570., 460.));
    assert!(matches!(
        h.studio.graph.get(h.studio.selected[0]).unwrap().kind,
        Kind::Bevel(Bevel {
            width: 0.25,
            segments: 3
        })
    ));
    assert!(h.studio.camera == camera);
    h.key(Key::Z, Modifiers::COMMAND);
    h.key(Key::B, Modifiers::CTRL);
    h.frame((0..40).map(|_| wheel(30.)).collect());
    h.frame(vec![Event::Paste("0.05".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(
        h.studio.graph.get(h.studio.selected[0]).unwrap().kind,
        Kind::Bevel(Bevel {
            width: 0.05,
            segments: MAX_SEGMENTS
        })
    ));
}

#[test]
fn native_shortcut_text_numeric_editing_and_invalid_input() {
    let mut h = selected_face();
    h.frame(vec![
        press(Key::E, true, Modifiers::NONE),
        Event::Text("e".into()),
        Event::Text("-0.375".into()),
    ]);
    h.key(Key::Backspace, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(
        matches!(h.studio.graph.get(h.studio.selected[0]).unwrap().kind,Kind::Extrude(e) if e.distance== -0.37)
    );
    h.key(Key::I, Modifiers::NONE);
    h.frame(vec![Event::Paste("-0.1".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.objects.busy());
    h.key(Key::Delete, Modifiers::NONE);
    h.frame(vec![Event::Text("1/0".into())]);
    h.click(pos2(510., 465.));
    assert!(h.studio.objects.busy());
    h.key(Key::Delete, Modifiers::NONE);
    h.key(Key::Period, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(
        matches!(h.studio.graph.get(h.studio.selected[0]).unwrap().kind,Kind::Inset(i) if i.thickness==0.2)
    );
}

#[test]
fn expressions_can_include_the_shortcut_letter_after_the_tool_opens() {
    let mut h = selected_face();
    for (key, expression, expected) in [
        (Key::E, "1e-1", 0.1),
        (Key::I, "pi/8", std::f32::consts::FRAC_PI_8),
    ] {
        h.key(key, Modifiers::NONE);
        for ch in expression.chars() {
            h.frame(vec![Event::Text(ch.to_string())]);
        }
        h.key(Key::Enter, Modifiers::NONE);
        let value = match h.studio.graph.get(h.studio.selected[0]).unwrap().kind {
            Kind::Extrude(e) => e.distance,
            Kind::Inset(i) => i.thickness,
            _ => panic!(),
        };
        assert_eq!(value, expected);
    }
}

#[test]
fn ctrl_tab_tap_offers_mesh_modes_and_does_not_change_selection_or_snapping_on_cancel() {
    let mut h = selected_face();
    let cube = h.studio.selected[0];
    let snapping = h.studio.objects.snapping.enabled;
    h.key(Key::Tab, Modifiers::CTRL);
    assert!(h.studio.objects.busy());
    h.label("Object Mode");
    assert!(!h.labels.iter().any(|(t, _)| t == "Paint Mode"));
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.objects.mode(cube), Mode::Edit);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Tab, Modifiers::CTRL);
    h.click(h.label("Object Mode"));
    assert_eq!(h.studio.objects.mode(cube), Mode::Object);
    assert!(!h.studio.objects.busy());
    h.key(Key::Tab, Modifiers::CTRL);
    h.click(h.label("Edit Mode"));
    assert_eq!(h.studio.objects.mode(cube), Mode::Edit);
    assert_eq!(h.studio.objects.snapping.enabled, snapping);
    h.key(Key::Tab, Modifiers::SHIFT);
    assert_ne!(h.studio.objects.snapping.enabled, snapping);
}

#[test]
fn ctrl_tab_flick_picks_paint_on_connected_attributes_only() {
    let mut h = transforms::cube();
    let attr = h.add("Vertex Attribute");
    let center = pos2(480., 490.);
    h.frame(vec![
        Event::PointerMoved(center),
        Event::ModifiersChanged(Modifiers::CTRL),
        press(Key::Tab, true, Modifiers::CTRL),
    ]);
    h.label("Paint Mode");
    h.frame(vec![
        Event::PointerMoved(center - vec2(0., 100.)),
        press(Key::Tab, false, Modifiers::CTRL),
        Event::ModifiersChanged(Modifiers::NONE),
    ]);
    assert!(!h.studio.objects.busy());
    assert_eq!(h.studio.objects.mode(attr), Mode::Paint);
    h.key(Key::Tab, Modifiers::CTRL);
    h.click(h.label("Edit Mode"));
    assert_eq!(h.studio.objects.mode(attr), Mode::Edit);
    assert_eq!(h.studio.graph.attribute(attr).unwrap().count(), 0);
    h.studio.graph.disconnect(attr, 0);
    h.frame(vec![Event::PointerMoved(center)]);
    h.key(Key::Tab, Modifiers::CTRL);
    assert!(
        !h.labels
            .iter()
            .any(|(t, pos)| pos.x < 930. && (t == "Paint Mode" || t == "Edit Mode"))
    );
    h.drag(PointerButton::Secondary, center, center);
    assert!(!h.studio.objects.busy());
    assert_eq!(h.studio.objects.mode(attr), Mode::Object);
}

#[test]
fn shortcuts_keep_the_active_edit_selection_and_reuse_its_transform_after_redo() {
    for key in [Key::G, Key::R, Key::S] {
        let mut h = selected_face();
        let cube = h.studio.selected[0];
        h.key(key, Modifiers::NONE);
        h.key(Key::X, Modifiers::NONE);
        h.frame(vec![Event::Text("2".into())]);
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.studio.selected, [cube]);
        assert_eq!(h.studio.objects.mode(cube), Mode::Edit);
        let id = h.studio.graph.transform_output(cube);
        let node = h.studio.graph.get(id).unwrap();
        assert!(matches!(node.kind, Kind::Transform(_)));
        assert!(node.inputs[1].is_some());
        assert_eq!(h.studio.objects.mode(id), Mode::Object);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.selected, [cube]);
        assert_eq!(h.studio.objects.mode(cube), Mode::Edit);
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.studio.selected, [cube]);
        assert_eq!(h.studio.objects.mode(cube), Mode::Edit);
        assert_eq!(h.studio.objects.count(), 1);
        let t = transforms::result(&h);
        transforms::begin(&mut h, Key::G, Key::Y, false);
        h.frame(vec![Event::Text("1".into())]);
        h.key(Key::Enter, Modifiers::NONE);
        let next = transforms::result(&h);
        assert_eq!(h.studio.graph.transform_output(cube), id);
        assert_eq!(h.studio.graph.nodes.len(), 3);
        assert_eq!(h.studio.selected, [cube]);
        assert_eq!(t.pivot, next.pivot);
        assert_ne!(t.translation, next.translation);
    }
}
