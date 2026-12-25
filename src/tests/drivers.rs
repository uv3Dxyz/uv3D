use super::*;
use uv3d::parameters::ParameterRef;

fn start() -> Harness {
    let mut h = Harness::new(vec2(1440., 920.));
    let x = h.size.x * (1. - 0.35 * 0.57) - 13.;
    let pt = pos2(x, h.label("Tube radius").y);
    h.drag(PointerButton::Secondary, pt, pt);
    h.frame(vec![]);
    assert!(h.studio.has_panel(Editor::Drivers));
    h
}

fn enter(h: &mut Harness, previous: &str, text: &str) {
    h.click(h.label(previous));
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text(text.into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
}

#[test]
fn driver_editor_expression_apply_fail_mute_remove_and_undo() {
    let mut h = start();
    let target = ParameterRef::new(1, "tube_radius");
    enter(&mut h, "animated", "0.1 + frame / 100");
    assert_eq!(h.knot().thickness, 0.11);
    h.studio.graph.seek(21);
    h.frame(vec![]);
    assert_eq!(h.knot().thickness, 0.31);
    enter(&mut h, "0.1 + frame / 100", "bad + 2");
    assert_eq!(h.knot().thickness, 0.31);
    assert_eq!(
        h.studio
            .graph
            .input(&target)
            .unwrap()
            .driver()
            .unwrap()
            .expression,
        "0.1 + frame / 100"
    );
    h.click(h.label("Revert"));
    h.click(h.label("Mute"));
    assert_eq!(h.knot().thickness, Tube::KNOT.thickness);
    h.click(h.label("Unmute"));
    assert_eq!(h.knot().thickness, 0.31);
    h.click(h.label("Remove"));
    assert!(h.studio.graph.input(&target).is_none());
    assert_eq!(h.knot().thickness, Tube::KNOT.thickness);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.studio.graph.input(&target).is_some());
    assert_eq!(h.knot().thickness, 0.31);
}

#[test]
fn driver_editor_adds_variables_scrubs_and_toggles() {
    let mut h = start();
    h.click(h.label("+ Variable"));
    h.click(h.label("Apply Driver"));
    assert_eq!(h.knot().thickness, h.knot().radius);
    let id = ParameterRef::new(1, "tube_radius");
    let d = h.studio.graph.input(&id).unwrap().driver().unwrap();
    assert_eq!(d.variables[0].name, "var");
    assert_eq!(d.variables[0].source, ParameterRef::new(1, "radius"));
    let chart = h.rect("driver plot");
    h.click(h.label("X · Frame"));
    h.click(h.label("var"));
    h.frame(vec![]);
    let _ = h.label("X · var");
    h.click(chart.center());
    assert_eq!(h.studio.graph.timeline.frame, 1);
    assert_eq!(h.knot().thickness, h.knot().radius);
    h.click(h.label("X · var"));
    h.click(h.label("Frame"));
    h.frame(vec![]);
    h.click(chart.center());
    assert!((125..=126).contains(&h.studio.graph.timeline.frame));
    h.key(Key::F7, Modifiers::SHIFT);
    assert!(!h.studio.has_panel(Editor::Drivers));
    h.key(Key::F7, Modifiers::SHIFT);
    assert!(h.studio.has_panel(Editor::Drivers));
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("drivers.uv");
    h.studio.write_project_copy(&path).unwrap();
    let app = Studio::read_project(&path).unwrap();
    assert!(app.has_panel(Editor::Drivers));
    assert_eq!(app.graph, h.studio.graph);
}
