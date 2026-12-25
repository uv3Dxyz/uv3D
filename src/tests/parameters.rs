use super::*;

#[test]
fn parameter_inspector_links_live_fields_and_supports_undo() {
    let (mut h, _) = knot_fields();
    h.click(h.label("Parameters"));
    for _ in 0..15 {
        h.frame(vec![]);
    }
    h.click(h.label("Copy ID"));
    assert_eq!(h.clipboard.as_deref(), Some("1.radius"));
    h.click(h.label("Use own value"));
    h.frame(vec![]);
    let source = h
        .labels
        .iter()
        .find(|(s, _)| s.ends_with(" · Tube radius"))
        .unwrap()
        .1;
    h.click(source);
    h.frame(vec![]);
    assert_eq!(h.knot().radius, Tube::KNOT.thickness);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.knot(), Tube::KNOT);
    assert!(h.studio.graph.get(1).unwrap().bindings.is_empty());
}

fn knot_fields() -> (Harness, [Pos2; 3]) {
    let h = Harness::new(vec2(1440., 920.));
    let fields = ["Radius", "Tube radius", "Depth"].map(|name| pos2(1280., h.label(name).y));
    (h, fields)
}

#[test]
fn linked_channel_icon_opens_the_corresponding_parameter() {
    use uv3d::parameters::ParameterRef;
    let (mut h, _) = knot_fields();
    h.studio
        .graph
        .bind_parameter(
            &ParameterRef::new(1, "tube_radius"),
            Some(ParameterRef::new(3, "roughness")),
        )
        .unwrap();
    h.frame(vec![]);
    let x = h.size.x * (1. - 0.35 * 0.57) - 13.;
    h.click(pos2(x, h.label("Tube radius").y));
    for _ in 0..15 {
        h.frame(vec![]);
    }
    h.click(h.label("Copy ID"));
    assert_eq!(h.clipboard.as_deref(), Some("1.tube_radius"));
    assert!(h.studio.graph.get(1).unwrap().tracks.is_empty());
}

fn backspace(h: &mut Harness, pos: Pos2) {
    h.frame(vec![Event::PointerMoved(pos)]);
    h.key(Key::Backspace, Modifiers::NONE);
}

#[test]
fn reset_only_the_hovered_property_and_undo_it() {
    let (mut h, [a, b, _]) = knot_fields();
    h.drag(PointerButton::Primary, a, a + vec2(30., 0.));
    h.drag(PointerButton::Primary, b, b + vec2(15., 0.));
    let changed = h.knot();
    assert_ne!(changed.radius, Tube::KNOT.radius);
    assert_ne!(changed.thickness, Tube::KNOT.thickness);
    backspace(&mut h, a);
    assert_eq!(
        h.knot(),
        Tube {
            radius: Tube::KNOT.radius,
            ..changed
        }
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.knot(), changed);
    let label = h.label("Tube radius");
    backspace(&mut h, label);
    assert_eq!(
        h.knot(),
        Tube {
            thickness: Tube::KNOT.thickness,
            ..changed
        }
    );
}

#[test]
fn vertical_sweep_then_type_edits_all_crossed_fields_as_one_undo() {
    for upwards in [false, true] {
        let (mut h, [a, _, b]) = knot_fields();
        let (from, to) = if upwards { (b, a) } else { (a, b) };
        h.drag(PointerButton::Primary, from, to);
        assert_eq!(h.knot(), Tube::KNOT);
        h.label("Set 3 values");
        h.frame(vec![Event::Text("1.25".into())]);
        h.key(Key::Enter, Modifiers::NONE);
        let expected = Tube {
            radius: 1.25,
            thickness: 1.25,
            height: 1.25,
            ..Tube::KNOT
        };
        assert_eq!(h.knot(), expected);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.knot(), Tube::KNOT);
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.knot(), expected);
    }
}

#[test]
fn drag_across_rows_then_sideways_adjusts_together_and_escape_restores_the_originals() {
    for cancel in [true, false] {
        let (mut h, [a, b, _]) = knot_fields();
        let end = b + vec2(20., 0.);
        h.pointer_button(PointerButton::Primary, a, true);
        h.frame(vec![Event::PointerMoved(b)]);
        assert_eq!(h.knot(), Tube::KNOT);
        h.frame(vec![Event::PointerMoved(end)]);
        let adjusted = Tube {
            radius: 1.6,
            thickness: 0.64,
            ..Tube::KNOT
        };
        assert_eq!(h.knot(), adjusted);
        if cancel {
            h.key(Key::Escape, Modifiers::NONE);
        }
        h.pointer_button(PointerButton::Primary, end, false);
        h.frame(vec![]);
        assert_eq!(h.knot(), if cancel { Tube::KNOT } else { adjusted });
        assert!(!h.ctx.text_edit_focused());
        if !cancel {
            h.key(Key::Z, Modifiers::COMMAND);
            assert_eq!(h.knot(), Tube::KNOT);
        }
    }
}

#[test]
fn backspace_while_typing_keeps_editing_text() {
    let (mut h, [a, b, _]) = knot_fields();
    h.click(a);
    h.frame(vec![Event::Text("2.54".into())]);
    backspace(&mut h, a);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot().radius, 2.5);
    h.drag(PointerButton::Primary, a, b);
    h.frame(vec![Event::Text("1.37".into())]);
    backspace(&mut h, a);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(
        h.knot(),
        Tube {
            radius: 1.3,
            thickness: 1.3,
            ..Tube::KNOT
        }
    );
}

#[test]
fn transform_rows_keep_their_own_axis_defaults_and_respect_text_focus() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.node(2).center());
    h.studio.editor_fraction = Some(0.27);
    h.frame(vec![]);
    let Kind::Transform(t) = &mut h.studio.graph.get_mut(2).unwrap().kind else {
        unreachable!()
    };
    t.scale = [3., 4., 5.];
    t.rotation = [10., 20., 30.];
    t.translation = [6., 7., 8.];
    h.frame(vec![]);
    let xyz = |header| {
        let y = h.label(header).y;
        ["X", "Y", "Z"].map(|axis| {
            let at = h
                .labels
                .iter()
                .find(|(t, p)| t == axis && p.y > y && p.x > 930.)
                .unwrap()
                .1;
            pos2(1280., at.y)
        })
    };
    let [x, _, z] = xyz("Translation");
    let y = xyz("Scale")[1];
    let r = xyz("Rotation")[1];
    backspace(&mut h, y);
    backspace(&mut h, r);
    let t = transforms::result(&h);
    assert_eq!(t.scale, [3., 1., 5.]);
    assert_eq!(t.rotation, [10., 0., 30.]);
    h.drag(PointerButton::Primary, x, z);
    h.frame(vec![Event::Text("-2".into())]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(transforms::result(&h), t);
    h.drag(PointerButton::Primary, z, x);
    h.frame(vec![Event::Text("-2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(
        transforms::result(&h),
        Transform {
            translation: [-2.; 3],
            ..t
        }
    );
}

#[test]
fn integer_sweep_clamps_each_row_and_torus_uses_its_own_resolution_default() {
    let mut h = Harness::new(vec2(1440., 920.));
    let torus = h.add("Torus");
    let a = pos2(1280., h.label("Path segments").y);
    let b = pos2(1280., h.label("Radial segments").y);
    h.drag(PointerButton::Primary, a, b);
    h.frame(vec![Event::Text("128".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let shape = |h: &Harness| {
        let Kind::Source(Primitive::Tube(t)) = h.studio.graph.get(torus).unwrap().kind else {
            unreachable!()
        };
        t
    };
    assert_eq!(shape(&h).segments, 128);
    assert_eq!(shape(&h).sides, 64);
    backspace(&mut h, a);
    assert_eq!(
        shape(&h),
        Tube {
            sides: 64,
            ..Tube::TORUS
        }
    );
}

#[test]
fn releasing_a_fast_sweep_on_the_last_row_includes_it() {
    let (mut h, [a, b, c]) = knot_fields();
    h.pointer_button(PointerButton::Primary, a, true);
    h.frame(vec![Event::PointerMoved(b)]);
    h.pointer_button(PointerButton::Primary, c, false);
    h.frame(vec![]);
    h.label("Set 3 values");
    h.frame(vec![Event::Text("0.5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot().height, 0.5);
}

#[test]
fn small_sideways_jitter_and_invalid_text_do_not_modify_the_selection() {
    let (mut h, [a, b, _]) = knot_fields();
    h.pointer_button(PointerButton::Primary, a, true);
    h.frame(vec![Event::PointerMoved(b)]);
    h.pointer_button(PointerButton::Primary, b + vec2(2., 0.), false);
    h.frame(vec![]);
    h.label("Set 2 values");
    h.frame(vec![Event::Text("NaN".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot(), Tube::KNOT);
    assert!(!h.ctx.text_edit_focused());
}

#[test]
fn switching_nodes_cannot_replay_an_unfinished_group_edit() {
    let (mut h, [a, b, _]) = knot_fields();
    h.drag(PointerButton::Primary, a, b);
    h.frame(vec![Event::Text("1.2".into())]);
    h.studio.selected = vec![2];
    h.frame(vec![]);
    h.studio.selected = vec![1];
    h.frame(vec![]);
    assert_eq!(h.knot(), Tube::KNOT);
    assert_eq!(
        h.studio.graph.get(2).unwrap().kind,
        Kind::Transform(Transform::default())
    );
}

#[test]
fn reset_material_color_and_switch_without_touching_other_fields() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.node(3).center());
    let custom = Material {
        color: [12, 34, 56],
        smooth: false,
        roughness: 0.9,
        metallic: 0.22,
    };
    h.studio.graph.get_mut(3).unwrap().kind = Kind::Material(custom);
    h.frame(vec![]);
    for label in ["Base color", "Smooth shading", "Metallic"] {
        let at = pos2(1280., h.label(label).y);
        backspace(&mut h, at);
    }
    assert_eq!(
        h.studio.graph.get(3).unwrap().kind,
        Kind::Material(Material {
            roughness: 0.9,
            ..Default::default()
        })
    );
}

#[test]
fn grid_popup_supports_group_input_and_single_field_reset() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.rect("canvas").right_top() - vec2(54., 20.));
    let x = h.label("Grid width") + vec2(93., 0.);
    let y = h.label("Grid height") + vec2(93., 0.);
    h.drag(PointerButton::Primary, x, y);
    h.frame(vec![Event::Text("48".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let grid = |h: &Harness| serde_json::to_value(h.studio.editor.grid).unwrap();
    assert_eq!(grid(&h)["height"], 48);
    assert_eq!(grid(&h)["width"], 48);
    backspace(&mut h, y);
    assert_eq!(grid(&h)["height"], 20);
    assert_eq!(grid(&h)["width"], 48);
}

#[test]
fn reset_paint_settings_on_active_attribute_only() {
    let mut h = transforms::cube();
    let id = h.add("Vertex Attribute");
    h.click(h.label("Paint Mode"));
    let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
    brush.radius = 101.;
    brush.strength = 0.5;
    h.frame(vec![]);
    let at = pos2(1280., h.label("Radius").y);
    backspace(&mut h, at);
    let brush = h.studio.objects.brushes[&id];
    assert_eq!(brush.radius, viewport::Brush::default().radius);
    assert_eq!(brush.strength, 0.5);
}

#[test]
fn drag_from_the_labels_and_reset_an_increment_in_its_popup() {
    let (mut h, _) = knot_fields();
    h.drag(PointerButton::Primary, h.label("Depth"), h.label("Radius"));
    h.frame(vec![Event::Text("1".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(
        [h.knot().radius, h.knot().thickness, h.knot().height],
        [1.; 3]
    );
    h.studio.objects.snapping.angle = 12.;
    h.studio.objects.snapping.distance = 2.;
    h.click(pos2(707., 70.));
    let field = h.label("Rotate") + vec2(95., 0.);
    backspace(&mut h, field);
    assert_eq!(h.studio.objects.snapping.angle, 5.);
    assert_eq!(h.studio.objects.snapping.distance, 2.);
}

#[test]
fn hover_clipboard_copies_across_rows_and_pastes_expressions_as_one_edit() {
    let (mut h, [a, b, _]) = knot_fields();
    h.frame(vec![Event::PointerMoved(a), Event::Copy]);
    let value = h.clipboard.clone().unwrap();
    assert_eq!(value.parse::<f32>().unwrap(), Tube::KNOT.radius);
    h.frame(vec![Event::PointerMoved(b), Event::Paste(value)]);
    assert_eq!(h.knot().thickness, Tube::KNOT.radius);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.knot(), Tube::KNOT);
    h.frame(vec![
        Event::PointerMoved(h.label("Depth")),
        Event::Paste("sqrt(9) / 2".into()),
    ]);
    assert_eq!(h.knot().height, 1.5);
    h.frame(vec![Event::Paste("1/0".into())]);
    assert_eq!(h.knot().height, 1.5);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.knot(), Tube::KNOT);
}

#[test]
fn numeric_expressions_work_in_focused_single_and_group_edits() {
    let (mut h, [a, b, _]) = knot_fields();
    h.click(a);
    h.frame(vec![
        Event::PointerMoved(b),
        Event::Paste("2*(1+0.25)".into()),
    ]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot().radius, 2.5);
    assert_eq!(h.knot().thickness, Tube::KNOT.thickness);
    h.drag(PointerButton::Primary, a, b);
    h.frame(vec![Event::Text("sin(pi/2)/2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot().radius, 0.5);
    assert_eq!(h.knot().thickness, 0.5);
    h.click(a);
    h.frame(vec![Event::Text("4 / 0".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot().radius, 0.5);
    let at = pos2(1280., h.label("Path segments").y);
    h.click(at);
    h.frame(vec![Event::Text("2^6".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.knot().segments, 64);
}

#[test]
fn hover_color_and_toggle_use_plain_clipboard_text() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.node(3).center());
    h.frame(vec![
        Event::PointerMoved(h.label("Base color")),
        Event::Paste("#0C2238".into()),
    ]);
    h.frame(vec![Event::Copy]);
    assert_eq!(h.clipboard.as_deref(), Some("#0C2238"));
    h.frame(vec![
        Event::PointerMoved(h.label("Smooth shading")),
        Event::Paste("false".into()),
    ]);
    h.frame(vec![Event::Copy]);
    assert_eq!(h.clipboard.as_deref(), Some("false"));
    let Kind::Material(m) = h.studio.graph.get(3).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(m.color, [12, 34, 56]);
    assert!(!m.smooth);
}
