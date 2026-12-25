use super::*;

fn studio() -> Harness {
    Harness::new(vec2(1440., 920.))
}

fn copy_rect(h: &Harness, name: &str, slot: u32) -> Rect {
    h.ctx.read_response(panel_id(slot, name)).unwrap().rect
}

fn choose(h: &mut Harness, picker: Pos2, item: &str) {
    h.click(picker);
    assert!(Popup::is_any_open(&h.ctx));
    let at = h
        .labels
        .iter()
        .rev()
        .find(|(s, _)| s.trim() == item)
        .unwrap()
        .1;
    h.click(at);
    assert!(!Popup::is_any_open(&h.ctx));
    h.frame(vec![]);
}

#[test]
fn workbench_shading_is_per_view_and_saved_with_the_project() {
    let mut h = studio();
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lighting.uv");
    h.studio.save_project(&path).unwrap();
    let original = h.studio.camera.clone();
    let copy = copy_rect(&h, "orbit", 1);
    let button = copy.right_top() - vec2(if copy.width() < 350. { 48. } else { 79. }, 20.);
    h.click(button);
    h.label("Workbench");
    for label in ["Flat", "Random", "Cavity", "Shadows", "Object outlines"] {
        h.click(h.label(label));
    }
    let changed = h.studio.layouts.cameras[&1].clone();
    assert!(h.studio.camera == original);
    assert!(changed != original && h.studio.dirty());
    let saved = serde_json::to_value(&changed).unwrap();
    let wb = &saved["workbench"];
    assert_eq!(wb["lighting"], "Flat");
    assert_eq!(wb["colors"], "Random");
    for option in ["cavity", "shadows", "outline"] {
        assert_eq!(wb[option], true, "{option}");
    }
    h.studio.save_project(&path).unwrap();
    h.click(h.label("Reset"));
    assert!(h.studio.layouts.cameras[&1] == original);
    h.studio.load_project(&path).unwrap();
    assert!(h.studio.layouts.cameras[&1] == changed);
    assert!(h.studio.camera == original);
}

#[test]
fn workbench_defaults_for_legacy_cameras_and_rejects_invalid_settings() {
    let camera = Viewport::default();
    let mut json = serde_json::to_value(&camera).unwrap();
    json.as_object_mut().unwrap().remove("workbench");
    assert!(serde_json::from_value::<Viewport>(json.clone()).unwrap() == camera);
    for bad in [
        serde_json::json!({"rotation":181}),
        serde_json::json!({"elevation":90}),
        serde_json::json!({"xray_opacity":-1}),
        serde_json::json!({"matcap":"Material"}),
    ] {
        json["workbench"] = bad;
        assert!(
            serde_json::from_value::<Viewport>(json.clone())
                .unwrap()
                .validate()
                .is_err()
        );
    }
}

#[test]
fn maximize_under_pointer_and_restore_the_exact_split() {
    let mut h = studio();
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    let original = h.rect("orbit");
    let copy = copy_rect(&h, "orbit", 1);
    let graph = h.rect("canvas");
    let layout = h.studio.layouts.clone();
    h.frame(vec![Event::PointerMoved(copy.center())]);
    h.key(Key::Space, Modifiers::CTRL);
    let full = copy_rect(&h, "orbit", 1);
    assert!(full.contains_rect(copy) && full.contains_rect(graph));
    assert!(!h.studio.has_panel(Editor::Nodes));
    assert!(h.studio.layouts == layout);
    h.drag(
        PointerButton::Middle,
        full.center(),
        full.center() + vec2(64., 0.),
    );
    h.key(Key::Space, Modifiers::CTRL);
    assert_eq!(h.rect("orbit"), original);
    assert_eq!(copy_rect(&h, "orbit", 1), copy);
    assert_eq!(h.rect("canvas"), graph);
    assert!(h.studio.camera == Viewport::default());
    assert!(h.studio.layouts.cameras[&1] != Viewport::default());
}

#[test]
fn maximize_preserves_graph_navigation_and_ignores_popups() {
    let mut h = studio();
    let graph = h.rect("canvas");
    h.drag(
        PointerButton::Middle,
        graph.center(),
        graph.center() + vec2(35., 25.),
    );
    h.frame(vec![]);
    let node = h.rect(("node", 1_u64)).center() - graph.center();
    h.key(Key::Space, Modifiers::CTRL);
    let full = h.rect("canvas");
    assert!(full.height() > graph.height());
    assert_eq!(h.rect(("node", 1_u64)).center() - full.center(), node);
    h.click(full.left_top() + vec2(22., -20.));
    h.frame(vec![]);
    assert_eq!(h.rect("canvas"), graph);
    h.tab_search(graph.center(), "cube");
    h.key(Key::Space, Modifiers::CTRL);
    assert!(h.studio.maximized.is_none());
}

#[test]
fn maximize_properties_header_does_not_change_the_saved_workspace() {
    let mut h = studio();
    let title = h.label("Node Properties");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("panels.uv");
    h.studio.save_project(&path).unwrap();
    h.frame(vec![Event::PointerMoved(title)]);
    h.key(Key::Space, Modifiers::CTRL | Modifiers::COMMAND);
    assert!(h.studio.has_panel(Editor::Properties));
    assert!(!h.studio.has_panel(Editor::Viewport));
    assert!(!h.studio.dirty());
    h.key(Key::Space, Modifiers::CTRL);
    assert_eq!(h.label("Node Properties"), title);
    assert!(!h.studio.dirty());
    h.frame(vec![Event::PointerMoved(pos2(32., 20.))]);
    h.key(Key::Space, Modifiers::CTRL);
    assert!(h.studio.maximized.is_none());
}

#[test]
fn sculpt_strokes_stay_in_their_starting_view() {
    let mut h = transforms::cube();
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    h.add("Subdivision");
    let sculpt = h.add("Sculpt");
    let count = |h: &Harness| {
        let Kind::Sculpt(s) = &h.studio.graph.get(sculpt).unwrap().kind else {
            unreachable!()
        };
        s.count()
    };
    let copy = copy_rect(&h, "orbit", 1);
    h.studio.objects.brushes.get_mut(&sculpt).unwrap().radius = 115.;
    h.pointer_button(PointerButton::Primary, copy.center(), true);
    assert!(h.studio.objects.busy());
    assert_eq!(h.studio.objects.tool_view, 1);
    let left = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(left)]);
    assert_eq!(count(&h), 0);
    h.pointer_button(PointerButton::Primary, left, false);
    assert!(!h.studio.objects.busy());
    assert!(count(&h) > 0);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(count(&h), 0);
    h.frame(vec![Event::PointerMoved(copy.center())]);
    h.key(Key::Space, Modifiers::CTRL);
    let full = copy_rect(&h, "orbit", 1);
    h.click(full.center());
    assert!(count(&h) > 0);
    h.key(Key::Space, Modifiers::CTRL);
    assert_eq!(copy_rect(&h, "orbit", 1), copy);
}

#[test]
fn wheel_inertia_does_not_zoom_the_next_panel_under_the_pointer() {
    let mut h = studio();
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    let left = h.rect("orbit").center();
    let right = copy_rect(&h, "orbit", 1).center();
    let wheel = || Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., 3.),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: MouseWheelSource::Unknown,
    };
    h.frame(vec![Event::PointerMoved(left), wheel()]);
    assert!(h.studio.camera != Viewport::default());
    h.frame(vec![Event::PointerMoved(right)]);
    h.frame(vec![]);
    assert!(h.studio.layouts.cameras[&1] == Viewport::default());
    h.frame(vec![wheel()]);
    assert!(h.studio.layouts.cameras[&1] != Viewport::default());
    let graph = h.rect("canvas").center();
    h.frame(vec![Event::PointerMoved(graph)]);
    assert!(h.studio.editor.navigation().is_none());
    h.frame(vec![wheel()]);
    assert!(h.studio.editor.navigation().is_some());
}

#[test]
fn split_viewport_move_camera_resize_and_keep_the_copy() {
    let mut h = studio();
    let original = h.rect("orbit");
    let picker = original.left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    let left = h.rect("orbit");
    let right = copy_rect(&h, "orbit", 1);
    assert_eq!(left.min, original.min);
    assert_eq!(right.max, original.max);
    assert!(left.right() < right.left());
    h.drag(
        PointerButton::Middle,
        right.center(),
        right.center() + vec2(55., 24.),
    );
    assert!(h.studio.camera == Viewport::default());
    let copy = h.studio.layouts.cameras[&1].clone();
    assert!(copy != h.studio.camera);
    let divider = left.right_center() + vec2(1.5, 0.);
    h.drag(PointerButton::Primary, divider, divider + vec2(100., 0.));
    assert!(h.rect("orbit").width() > left.width());
    assert!(copy_rect(&h, "orbit", 1).width() >= 360.);
    choose(&mut h, picker, "Close Panel");
    assert_eq!(h.rect("orbit"), original);
    assert!(h.studio.camera == copy);
    assert!(h.studio.layouts.cameras.is_empty());
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn corner_drag_splits_and_joins_without_changing_the_graph() {
    let mut h = studio();
    let view = h.rect("orbit");
    let start = view.max - Vec2::splat(6.);
    let end = start - vec2(8., 305.);
    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(end)]);
    h.label("Split panel");
    assert!(h.studio.layouts.cameras.is_empty());
    h.pointer_button(PointerButton::Primary, end, false);
    h.frame(vec![]);
    // read_response looks up the previous pass for widgets that already existed.
    h.frame(vec![]);
    let top = h.rect("orbit");
    let bottom = copy_rect(&h, "orbit", 1);
    assert!((top.bottom() - end.y).abs() < 3.);
    assert!(bottom.top() > top.bottom());
    h.drag(
        PointerButton::Primary,
        bottom.max - Vec2::splat(6.),
        top.center(),
    );
    h.frame(vec![]);
    assert_eq!(h.rect("orbit"), view);
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn title_drag_previews_cancels_swaps_then_docks() {
    let mut h = studio();
    let graph = h.rect("canvas");
    let view = h.rect("orbit");
    let title = h.label("Node Editor");
    h.pointer_button(PointerButton::Primary, title, true);
    h.frame(vec![Event::PointerMoved(view.center())]);
    h.label("Swap panels");
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, view.center(), false);
    h.frame(vec![]);
    assert_eq!(h.rect("canvas"), graph);
    h.drag(PointerButton::Primary, title, view.center());
    h.frame(vec![]);
    assert_eq!(h.rect("canvas"), view);
    assert_eq!(h.rect("orbit"), graph);
    let handle = h.rect("orbit").left_top() + vec2(22., -20.);
    h.drag(
        PointerButton::Primary,
        handle,
        view.center_bottom() - vec2(0., 12.),
    );
    h.frame(vec![]);
    let nodes = h.rect("canvas");
    let orbit = h.rect("orbit");
    assert_eq!(nodes.left(), orbit.left());
    assert_eq!(nodes.right(), orbit.right());
    assert!(nodes.bottom() < orbit.top());
    assert!(h.label("Node Properties").x > orbit.right());
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn both_viewports_pick_their_own_gizmos_and_keep_modal_input() {
    let mut h = transforms::cube();
    h.add("Transform");
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    let left = h.rect("orbit");
    let right = copy_rect(&h, "orbit", 1);
    h.frame(vec![Event::PointerMoved(left.center())]);
    transforms::toggle_pivot(&mut h);
    for (slot, rect) in [(0, left), (1, right)] {
        let axis = rect.center() + vec2(81.5, 44.5);
        h.drag(PointerButton::Primary, axis, axis + vec2(57., 7.));
        assert!(transforms::result(&h).pivot[0] > 0.);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(transforms::result(&h), Transform::default());
        h.frame(vec![Event::PointerMoved(rect.center())]);
        h.key(Key::G, Modifiers::NONE);
        assert!(h.studio.objects.busy());
        assert_eq!(h.studio.objects.tool_view, slot);
        h.frame(vec![Event::PointerMoved(pos2(1010., 500.))]);
        h.key(Key::Escape, Modifiers::NONE);
        assert!(!h.studio.objects.busy());
        assert_eq!(transforms::result(&h), Transform::default());
    }
}

#[test]
fn two_properties_panels_edit_the_same_node_and_keep_distinct_text_fields() {
    let mut h = studio();
    let title = h.label("Node Properties");
    h.drag(PointerButton::Secondary, title, title);
    assert!(Popup::is_any_open(&h.ctx));
    let split = h
        .labels
        .iter()
        .find(|(s, _)| s.trim() == "Split Horizontal")
        .unwrap()
        .1;
    h.click(split);
    h.frame(vec![]);
    let first = h.rect(("node name", 1_u64));
    let other = h
        .ctx
        .read_response(panel_id(1, ("node name", 1_u64)))
        .unwrap();
    assert!(other.rect.top() > first.bottom());
    h.click(other.rect.center());
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Twin".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(1).unwrap().name, "Twin");
    assert!(!h.studio.rename.active());
}

#[test]
fn node_navigation_survives_splits_resizing_and_loading_on_another_screen() {
    let mut h = studio();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("navigation.uv");
    h.studio.save_project(&path).unwrap();
    let canvas = h.rect("canvas");
    let start = canvas.left_top() + vec2(30., 30.);
    h.drag(PointerButton::Middle, start, start + vec2(52., 23.));
    assert!(h.studio.dirty());
    let view = h.studio.editor.navigation().unwrap();
    choose(
        &mut h,
        canvas.left_top() + vec2(22., -20.),
        "Split Horizontal",
    );
    assert_eq!(h.studio.editor.navigation(), Some(view));
    assert_eq!(h.studio.extra_editors[&1].navigation(), Some(view));
    h.studio.save_project(&path).unwrap();
    let start = copy_rect(&h, "canvas", 1).left_top() + vec2(35., 30.);
    h.drag(PointerButton::Middle, start, start + vec2(-19., 12.));
    assert!(h.studio.dirty());
    let copy = h.studio.extra_editors[&1].navigation().unwrap();
    assert_ne!(copy, view);
    h.studio.save_project(&path).unwrap();
    h.size = vec2(1260., 810.);
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.editor.navigation(), Some(view));
    assert_eq!(h.studio.extra_editors[&1].navigation(), Some(copy));
    assert!(!h.studio.dirty());
    h.frame(vec![Event::PointerMoved(
        copy_rect(&h, "canvas", 1).center(),
    )]);
    h.key(Key::F, Modifiers::NONE);
    assert!(h.studio.extra_editors[&1].navigation().is_none());
    assert_eq!(h.studio.editor.navigation(), Some(view));
}

#[test]
fn duplicate_node_editors_have_independent_navigation_and_placement() {
    let mut h = studio();
    let picker = h.rect("canvas").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Horizontal");
    let other = copy_rect(&h, "canvas", 1);
    let node = |h: &Harness| {
        h.ctx
            .read_response(panel_id(1, ("node", 1_u64)))
            .unwrap()
            .rect
    };
    let first = h.node(1);
    let second = node(&h);
    assert!(other.contains(second.center()));
    let start = other.left_top() + vec2(30., 30.);
    h.drag(PointerButton::Middle, start, start + vec2(22., 14.));
    assert_eq!(h.node(1), first);
    assert_eq!(node(&h).center(), second.center() + vec2(22., 14.));
    h.frame(vec![Event::PointerMoved(other.center())]);
    h.key(Key::D, Modifiers::SHIFT);
    assert!(h.studio.extra_editors[&1].placing());
    assert!(!h.studio.editor.placing());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.placing_nodes());
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn editor_picker_workspace_save_reload_and_reset() {
    let mut h = studio();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("panels.uv");
    let view = h.rect("orbit");
    let nodes = h.rect("canvas");
    let picker = nodes.left_top() + vec2(22., -20.);
    h.studio.save_project(&path).unwrap();
    choose(&mut h, picker, "3D Viewport");
    assert!(h.studio.dirty());
    assert!(!h.studio.has_panel(Editor::Nodes));
    let other = copy_rect(&h, "orbit", 1);
    assert_eq!(other, nodes);
    h.drag(
        PointerButton::Middle,
        other.center(),
        other.center() + vec2(16., 45.),
    );
    h.click(h.label("Viewport"));
    let full = h.rect("orbit");
    assert!(full.width() > view.width());
    choose(&mut h, full.left_top() + vec2(22., -20.), "Node Editor");
    assert_eq!(h.rect("canvas"), full);
    h.click(h.label("Layout"));
    assert_eq!(copy_rect(&h, "orbit", 1), other);
    h.studio.save_project(&path).unwrap();
    assert!(!h.studio.dirty());
    let mut loaded = studio();
    loaded.studio.load_project(&path).unwrap();
    loaded.frame(vec![]);
    assert!(!loaded.studio.dirty());
    assert!(h.studio.layouts == loaded.studio.layouts);
    assert_eq!(copy_rect(&loaded, "orbit", 1), other);
    loaded.click(pos2(1416., 24.));
    assert_eq!(loaded.rect("orbit"), view);
    assert_eq!(loaded.rect("canvas"), nodes);
    assert!(loaded.studio.dirty());
    assert!(loaded.studio.layouts == Layouts::default());
}

#[test]
fn narrow_viewports_keep_projection_and_sculpt_settings_reachable() {
    let mut h = Harness::new(vec2(2100., 920.));
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    choose(&mut h, picker, "Split Vertical");
    h.add("Sculpt");
    h.size = vec2(940., 620.);
    h.frame(vec![]);
    h.frame(vec![]);
    let view = h.rect("orbit");
    assert!((210.0..250.).contains(&view.width()), "{view:?}");
    h.click(view.right_top() - vec2(48., 20.));
    h.frame(vec![]);
    h.click(h.label("Orthographic"));
    h.frame(vec![]);
    assert!(h.studio.camera != Viewport::default());
    assert!(h.studio.layouts.cameras[&1] == Viewport::default());
    h.click(view.left_top() + vec2(165., 52.));
    h.frame(vec![]);
    h.label("Brush settings");
    assert!(Popup::is_any_open(&h.ctx));
}

#[test]
fn nested_splits_compress_at_minimum_size_and_restore_proportions() {
    let mut h = studio();
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    choose(&mut h, picker, "Split Horizontal");
    let before = h.rect("orbit");
    let layout = h.studio.layouts.clone();
    h.size = vec2(940., 620.);
    h.frame(vec![]);
    h.frame(vec![]);
    let top = h.rect("orbit");
    let right = copy_rect(&h, "orbit", 1);
    let bottom = copy_rect(&h, "orbit", 2);
    assert!(top.is_positive() && top.bottom() < bottom.top());
    assert!(bottom.right() < right.left() && right.right() < h.rect("canvas").left());
    assert!(right.bottom() <= h.size.y);
    assert!(h.studio.layouts == layout);
    h.size = vec2(1440., 920.);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.rect("orbit"), before);
}

#[test]
fn uv_editor_keeps_its_tools_and_a_second_viewport_can_orbit() {
    let mut h = transforms::cube();
    let picker = h.rect("orbit").left_top() + vec2(22., -20.);
    choose(&mut h, picker, "Split Vertical");
    let id = h.add("UV");
    h.frame(vec![]);
    let other = copy_rect(&h, "orbit", 1);
    assert!(h.rect("uv-canvas").right() < other.left());
    let before = h.studio.layouts.cameras[&1].clone();
    h.drag(
        PointerButton::Middle,
        other.center(),
        other.center() + vec2(25., 35.),
    );
    assert!(h.studio.layouts.cameras[&1] != before);
    h.click(h.label("UV only"));
    h.frame(vec![]);
    assert_eq!(h.rect("uv-canvas").left(), 0.);
    assert_eq!(h.studio.selected, [id]);
}

#[test]
fn legacy_layout_loads_and_invalid_panel_trees_are_rejected() {
    let mut h = studio();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.uv");
    h.studio.save_project(&path).unwrap();
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut bad = json.clone();
    let split = &mut bad["studio"]["layouts"]["roots"][0]["Split"];
    split["fraction"] = serde_json::json!(1.5);
    std::fs::write(&path, bad.to_string()).unwrap();
    assert!(h.studio.load_project(&path).is_err());
    let fields = json["studio"].as_object_mut().unwrap();
    fields.remove("layouts");
    fields.remove("extra_editors");
    fields.insert("sidebar_width".into(), serde_json::json!(478.));
    fields.insert("editor_fraction".into(), serde_json::json!(0.42));
    std::fs::write(&path, json.to_string()).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.rect("canvas").width(), 478.);
    assert!((h.rect("canvas").height() - (841. * 0.42 - HEADER_H)).abs() < 0.1);
    assert!(!h.studio.dirty());
}
