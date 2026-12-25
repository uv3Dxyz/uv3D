use super::*;
use uv3d::parameters::{ParameterRef, Value};

#[test]
#[ignore = "build uv3d-wave in release mode first"]
fn native_addon_tab_search_placement_properties_and_undo() {
    let _guard = crate::addons::wave();
    let mut h = Harness::new(vec2(1440., 920.));
    let at = h.rect("canvas").min + vec2(106., 45.);
    h.tab_search(at, "wave grid");
    h.label("Wave Grid");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    assert_eq!(h.studio.graph.get(4).unwrap().kind.name(), "Wave Grid");
    let end = at + vec2(0., 100.);
    h.tab_search(end, "ripple");
    h.label("Wave Ripple");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(end);
    assert_eq!(h.studio.graph.get(5).unwrap().inputs, [Some(4)]);
    let id = ParameterRef::new(5, "amplitude");
    let pos = pos2(1270., h.label("Amplitude").y);
    h.drag(PointerButton::Primary, pos, pos + vec2(45., 0.));
    assert_ne!(
        h.studio.graph.parameter_field(&id).unwrap().value,
        Value::Float(0.24)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(
        h.studio.graph.parameter_field(&id).unwrap().value,
        Value::Float(0.24)
    );
    h.frame(vec![Event::PointerMoved(pos)]);
    h.key(Key::I, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(5).unwrap().tracks.len(), 1);
    h.studio.graph.validate().unwrap();
}

#[test]
#[ignore = "build uv3d-wave in release mode first"]
fn native_addon_manager_disables_and_enables_without_changing_the_project() {
    let _guard = crate::addons::wave();
    let mut h = Harness::new(vec2(1440., 920.));
    let g = h.studio.graph.clone();
    h.click(h.label("File"));
    h.click(h.label("Add-ons…"));
    for _ in 0..4 {
        h.frame(vec![]);
    }
    h.label("Wave Tools");
    h.click(h.label("Disable"));
    assert!(crate::addons::catalog().is_empty());
    h.frame(vec![]);
    h.click(h.label("Enable"));
    assert_eq!(crate::addons::catalog().len(), 2);
    assert_eq!(h.studio.graph, g);
}
