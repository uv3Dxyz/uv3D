use super::*;
use crate::{
    graph::{AttributeType, Orientation},
    viewport::{MeshCache, Mode},
};
use serde_json::json;
use std::fs;

#[test]
fn node_lookup_handles_deleted_ids_and_reordered_nodes() {
    let mut g = Graph::empty();
    let ids: Vec<_> = (0..45)
        .map(|_| g.add(Kind::Source(Primitive::CUBE), None))
        .collect();
    g.remove(&[ids[0], ids[20]]);
    for _ in 0..2 {
        assert!(g.get(ids[0]).is_none());
        assert!(g.get_mut(ids[20]).is_none());
        for &id in &ids[21..] {
            assert_eq!(g.get(id).unwrap().id, id);
            assert_eq!(g.get_mut(id).unwrap().id, id);
        }
        g.nodes.reverse();
    }
}

#[test]
fn unique_names_survive_group_duplicates_and_reuse_available_suffixes() {
    let mut g = Graph::default();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let next = g.add(Kind::Source(Primitive::CUBE), None);
    assert_eq!(g.get(cube).unwrap().name, "Cube");
    assert_eq!(g.get(next).unwrap().name, "Cube.001");
    let copies = g.duplicate(&[next, cube]);
    assert_eq!(g.get(copies[0]).unwrap().name, "Cube.002");
    assert_eq!(g.get(copies[1]).unwrap().name, "Cube.003");
    g.remove(&[next]);
    let replacement = g.add(Kind::Source(Primitive::CUBE), None);
    assert_eq!(g.get(replacement).unwrap().name, "Cube.001");
    g.rename(cube, "Transform");
    assert_eq!(g.get(cube).unwrap().name, "Transform.001");
    g.rename(cube, "    ");
    assert_eq!(g.get(cube).unwrap().name, "Transform.001");
    g.rename(cube, "Part.999");
    let duplicate = g.duplicate(&[cube])[0];
    assert_eq!(g.get(duplicate).unwrap().name, "Part.1000");
    let t = g.add_transform(cube, Transform::default(), Some(Attribute::default()));
    assert_eq!(g.get(t).unwrap().name, "Transform.001");
    let last = g.add_transform(t, Transform::default(), Some(Attribute::default()));
    assert_eq!(g.get(last).unwrap().name, "Transform.002");
    let attr = g.get(last).unwrap().inputs[1].unwrap();
    assert_eq!(g.get(attr).unwrap().name, "Vertex Attribute.001");
}

#[test]
fn batch_naming_preserves_gaps_and_numeric_suffixes_in_selection_order() {
    let mut g = Graph::empty();
    let ids = [
        "Part",
        "Part.004",
        "Part.005",
        "Part.001",
        "Part.18446744073709551615",
    ]
    .map(|name| {
        let id = g.add(Kind::Source(Primitive::CUBE), None);
        g.rename(id, name);
        id
    });
    let copies = g.duplicate(&[ids[1], ids[2], ids[0], ids[4], ids[3]]);
    let names = copies
        .iter()
        .map(|&id| g.get(id).unwrap().name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["Part.006", "Part.007", "Part.002", "Part.003", "Part.008"]
    );
}

#[test]
fn old_transforms_default_to_unrotated_pivots_and_nonfinite_angles_are_rejected() {
    let original = Transform {
        pivot: [1., 2., -3.],
        ..Default::default()
    };
    let mut json = serde_json::to_value(original).unwrap();
    json.as_object_mut()
        .unwrap()
        .remove("pivot_rotation")
        .unwrap();
    assert_eq!(serde_json::from_value::<Transform>(json).unwrap(), original);
    let mut graph = Graph::default();
    let Kind::Transform(t) = &mut graph.get_mut(2).unwrap().kind else {
        unreachable!()
    };
    t.pivot_rotation[0] = f32::NAN;
    assert!(graph.validate().is_err());
}

#[test]
fn group_links_preserve_saved_join_paths_when_an_input_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("group.uv");
    let mut studio = Studio::default();
    let g = &mut studio.graph;
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, None);
    let mask = vertex_mask(&g.evaluate_node(join).parts[1], 0);
    let output = g.add_transform(
        join,
        Transform {
            translation: [1., 0., 0.],
            ..Default::default()
        },
        Some(mask),
    );
    let before = g.evaluate_node(output);
    let attribute = g.get(output).unwrap().inputs[1].unwrap();
    assert!(!g.connect(attribute, join, 0));
    g.disconnect(join, 0);
    assert_eq!(g.get(join).unwrap().inputs, [None, Some(cube), None]);
    studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    let g = &mut restored.graph;
    let remaining = g.evaluate_node(output);
    assert_eq!(remaining.parts.len(), 1);
    assert_eq!(remaining.parts[0].key.slots, [1]);
    assert_eq!(remaining.parts[0].deformations.len(), 1);
    assert!(g.connect(3, join, 0));
    assert_eq!(g.evaluate_node(output).parts, before.parts);
}

#[test]
fn project_preserves_joined_mesh_loaded_values_and_workspace_without_external_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("joined mesh 🎨.uv");
    let external = tempfile::tempdir().unwrap();
    let weights = external.path().join("weights.json");
    let mut h = Harness::new(vec2(1440., 920.));
    let g = &mut h.studio.graph;
    g.get_mut(3).unwrap().kind = Kind::Material(Material {
        color: [123, 4, 50],
        roughness: 0.14,
        metallic: 0.6,
        smooth: false,
    });
    let cube = g.add(Kind::Source(Primitive::Cube { size: 3.75 }), None);
    let join = g.add(Kind::JoinMesh, None);
    let scene = g.evaluate_node(join);
    let mesh = MeshCache::default().update(&scene, None);
    let mut mask = Attribute {
        domain: Element::Face,
        data_type: AttributeType::Float,
        individual_pivot: Some(glam::vec3(2., -3., 0.)),
        ..Default::default()
    };
    mask.write(
        &scene,
        &mesh,
        join,
        [
            (scene.parts[0].key.clone(), [(3, 0.5), (78, 0.625)].into()),
            (scene.parts[1].key.clone(), [(1, 0.22345678)].into()),
        ]
        .into(),
    );
    let attr = g.add(Kind::Attribute(mask), Some(join));
    let save = g.add(Kind::save(Element::Face), Some(attr));
    g.save_attribute(save, &weights).unwrap();
    let load = g.add(Kind::load(Element::Face), Some(join));
    g.load_attribute(load, &weights).unwrap();
    let editable = g.attribute_preview(load);
    g.attribute_mut(load).unwrap().write(
        &editable,
        &mesh,
        load,
        [(scene.parts[0].key.clone(), [(178, 0.75)].into())].into(),
    );
    let transform = g.add(
        Kind::Transform(Transform {
            orientation: Orientation::Active(glam::Quat::from_rotation_x(0.7)),
            translation: [1., 2., 3.],
            rotation: [-12., 13.25, 4.],
            scale: [0.5, -1., 2.],
            pivot: [0.1, 0.2, 0.3],
            pivot_rotation: [-20., 45., 90.],
        }),
        Some(load),
    );
    g.rename(transform, "Puppet handle");
    g.get_mut(transform).unwrap().position = [-312.875, 635.4];
    g.get_mut(cube).unwrap().visible = true;
    g.disconnect(attr, 0);
    h.studio.objects.set_mode(g, load, Mode::Paint);
    let brush = h.studio.objects.brushes.get_mut(&load).unwrap();
    brush.weight = 0.214;
    brush.symmetry = [true, false, true];
    h.studio.objects.snapping.enabled = true;
    h.studio.objects.settings.cursor = glam::Vec3::Y;
    h.studio.selected = vec![cube, load];
    h.studio.editor_fraction = Some(0.43);
    h.studio.sidebar_width = Some(560.);
    h.frame(vec![]);
    let at = h.rect("canvas").left_top() + vec2(23., 27.);
    h.drag(PointerButton::Middle, at, at + vec2(31., -52.));
    h.drag(PointerButton::Middle, pos2(356., 440.), pos2(397., 426.));
    let before = serde_json::to_value(&h.studio).unwrap();
    h.studio.save_project(&file).unwrap();
    drop(external);
    let mut other = Harness::new(vec2(1440., 920.));
    other.studio.gpu = "Current GPU".into();
    other.studio.load_project(&file).unwrap();
    assert_eq!(other.studio.gpu, "Current GPU");
    assert_eq!(other.studio.graph, h.studio.graph);
    assert_eq!(
        other.studio.graph.evaluate().parts,
        h.studio.graph.evaluate().parts
    );
    assert_eq!(other.studio.project.path.as_ref(), Some(&file));
    assert_eq!(serde_json::to_value(&other.studio).unwrap(), before);
    other.frame(vec![]);
    assert_eq!(other.studio.objects.mode(load), Mode::Paint);
    assert_eq!(
        other.studio.objects.brushes[&load].symmetry,
        [true, false, true]
    );
    assert_eq!(other.studio.graph.attribute(load).unwrap().count(), 4);
    assert_eq!(other.studio.graph.attribute(attr).unwrap().count(), 3);
    assert_eq!(other.node(load), h.node(load));
    assert!(!other.studio.history.has_undo(&other.studio.graph));
    let new_id = other.studio.graph.add(Kind::Source(Primitive::CUBE), None);
    assert!(new_id > transform);
    assert_eq!(other.studio.graph.get(new_id).unwrap().name, "Cube.001");
}

#[test]
fn inactive_resolution_and_live_edit_selection_survive_a_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mask.uv");
    let mut h = Harness::new(vec2(1440., 920.));
    let g = &mut h.studio.graph;
    let mut a = vertex_mask(&g.evaluate().parts[0], 8170);
    g.get_mut(1).unwrap().kind = Kind::Source(Primitive::Tube(Tube::TORUS));
    a.parts
        .extend(vertex_mask(&g.evaluate().parts[0], 18).parts);
    let mask = g.add(Kind::Attribute(a.clone()), Some(3));
    h.studio.objects.show_selection(3, &a);
    h.studio.selected = vec![3];
    h.frame(vec![]);
    h.studio.save_project(&path).unwrap();
    let mut other = Harness::new(vec2(1440., 920.));
    other.studio.load_project(&path).unwrap();
    other.frame(vec![]);
    assert_eq!(other.studio.graph.attribute(mask), Some(&a));
    assert_eq!(other.studio.objects.count(), 1);
    other.studio.graph.get_mut(1).unwrap().kind = Kind::Source(Primitive::Tube(Tube::KNOT));
    let scene = other.studio.graph.evaluate();
    let edit = other.studio.objects.capture(&scene, 3, false);
    assert_eq!(edit.parts[&scene.parts[0].key].value(8170), 1.);
}

#[test]
fn invalid_projects_do_not_replace_the_graph_or_save_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("current.uv");
    let bad = dir.path().join("broken.uv");
    let mut h = Harness::new(vec2(1440., 920.));
    let g = &mut h.studio.graph;
    g.add(
        Kind::Attribute(vertex_mask(&g.evaluate().parts[0], 0)),
        Some(3),
    );
    h.studio.save_project(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let snapshot = h.studio.graph.clone();
    for (field, invalid) in [
        ("/format", json!("uv3d.attribute")),
        ("/version", json!(20)),
        ("/studio/selected", json!([1, 1])),
        ("/studio/graph/nodes/0/id", json!(2)),
        ("/studio/graph/nodes/1/inputs", json!([999, null])),
        ("/studio/graph/nodes/1/inputs", json!([3, null])),
        ("/studio/graph/nodes/1/inputs", json!([1, 3])),
        ("/studio/graph/nodes/2/inputs", json!([])),
        (
            "/studio/graph/nodes/3/kind/Attribute/parts/0/values",
            json!([[99999, 1]]),
        ),
        ("/studio/graph/nodes/0/kind/Source/Tube/sides", json!(0)),
        ("/studio/editor/grid/width", json!(0)),
        ("/studio/editor/zoom", json!(0)),
    ] {
        let mut edited = json.clone();
        *edited.pointer_mut(field).unwrap() = invalid;
        fs::write(&bad, edited.to_string()).unwrap();
        assert!(h.studio.load_project(&bad).is_err(), "{field}");
        assert_eq!(h.studio.graph, snapshot);
        assert_eq!(h.studio.project.path.as_ref(), Some(&path));
    }
    fs::write(&bad, "{").unwrap();
    assert!(h.studio.load_project(&bad).is_err());
    assert!(
        h.studio
            .save_project(&dir.path().join("missing/sub/test.uv"))
            .is_err()
    );
    assert_eq!(h.studio.project.path.as_ref(), Some(&path));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let mut conflicting = json;
    conflicting["studio"]["graph"]["nodes"][1]["name"] = json!("Torus Knot");
    fs::write(&bad, conflicting.to_string()).unwrap();
    h.studio.load_project(&bad).unwrap();
    assert_eq!(h.studio.graph.get(2).unwrap().name, "Torus Knot.001");
}

#[test]
fn rename_in_properties_is_unique_undoable_and_saved_by_ctrl_s() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("one.uv");
    let second = dir.path().join("two.uv");
    let mut h = transforms::cube();
    let id = h.studio.selected[0];
    h.studio.save_project(&first).unwrap();
    h.studio.save_project(&second).unwrap();
    h.click(h.label("File"));
    h.label("Open Project…");
    h.label("Save As…");
    h.key(Key::Escape, Modifiers::NONE);
    let other = h.add("Cube");
    let name_pos = h
        .labels
        .iter()
        .find(|(t, p)| t == "Cube.001" && p.y > h.rect("canvas").bottom())
        .unwrap()
        .1;
    h.click(name_pos);
    assert!(h.ctx.text_edit_focused());
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Control".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(other).unwrap().name, "Control");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(other).unwrap().name, "Cube.001");
    h.key(Key::Y, Modifiers::COMMAND);
    h.click(name_pos);
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Cube".into())]);
    h.key(Key::S, Modifiers::CTRL);
    assert!(!h.studio.objects.busy());
    let mut loaded = Studio::default();
    loaded.load_project(&second).unwrap();
    assert_eq!(loaded.graph.get(other).unwrap().name, "Cube.001");
    assert_eq!(loaded.graph.get(id).unwrap().name, "Cube");
    loaded.load_project(&first).unwrap();
    assert!(loaded.graph.get(other).is_none());
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::D, Modifiers::SHIFT);
    h.key(Key::S, Modifiers::COMMAND);
    h.key(Key::Escape, Modifiers::NONE);
    loaded.load_project(&second).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
}

#[test]
fn renaming_can_be_cancelled_or_committed_by_selecting_another_node() {
    let mut h = transforms::cube();
    let id = h.studio.selected[0];
    let other = h.add("Cube");
    let field = h
        .labels
        .iter()
        .find(|(t, p)| t == "Cube.001" && p.y > h.rect("canvas").bottom())
        .unwrap()
        .1;
    h.click(field);
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Cancelled".into())]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(other).unwrap().name, "Cube.001");
    h.click(field);
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("New name".into())]);
    h.click(h.node(id).center());
    assert_eq!(h.studio.graph.get(other).unwrap().name, "New name");
}

#[test]
fn project_shortcuts_use_the_event_modifiers_and_ignore_repeats() {
    let ctx = Context::default();
    for (key, modifiers, repeat, expected) in [
        (Key::S, Modifiers::CTRL, false, Some(ProjectAction::Save)),
        (
            Key::S,
            Modifiers::CTRL | Modifiers::SHIFT,
            false,
            Some(ProjectAction::SaveAs),
        ),
        (Key::O, Modifiers::CTRL, false, Some(ProjectAction::Open)),
        (Key::S, Modifiers::CTRL, true, None),
        (Key::S, Modifiers::NONE, false, None),
    ] {
        let input = RawInput {
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers,
            }],
            ..Default::default()
        };
        // egui determines repeats from the keys held across frames.
        if repeat {
            ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
        }
        let mut actual = None;
        ctx.run_ui(input, |ui| actual = ProjectAction::shortcut(ui))
            .textures_delta
            .clear();
        assert_eq!(actual, expected);
        ctx.run_ui(
            RawInput {
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |_| {},
        )
        .textures_delta
        .clear();
    }
}

#[test]
fn new_project_prompts_and_opens_a_blank_graph_after_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("before.uv");
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.save_project(&path).unwrap();
    h.add("Cube");
    let edited = h.studio.graph.clone();
    h.key(Key::N, Modifiers::CTRL);
    h.label("Save changes?");
    h.key(Key::Delete, Modifiers::NONE);
    h.click(h.label("Cancel"));
    assert_eq!(h.studio.graph, edited);
    assert_eq!(h.studio.project.path.as_ref(), Some(&path));
    h.key(Key::N, Modifiers::CTRL);
    h.click(h.label("Save"));
    assert!(h.studio.graph.nodes.is_empty());
    assert!(h.studio.selected.is_empty() && h.studio.project.path.is_none());
    assert!(!h.studio.dirty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.studio.graph.nodes.is_empty());
    h.studio.load_project(&path).unwrap();
    assert_eq!(h.studio.graph, edited);
    h.key(Key::N, Modifiers::CTRL);
    assert!(h.studio.graph.nodes.is_empty());
    assert!(h.studio.project.pending.is_none());
}

#[test]
fn explorer_opens_the_requested_project_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Café model.UV");
    let mut saved = transforms::cube();
    saved.studio.save_project(&path).unwrap();
    let mut studio = Studio::default();
    let action = ProjectAction::startup(path.clone().into_os_string()).unwrap();
    studio.project_action(action, &Context::default());
    assert_eq!(studio.project.path.as_ref(), Some(&path));
    assert_eq!(studio.graph, saved.studio.graph);
    assert!(!studio.dirty());
    assert!(ProjectAction::startup("legacy.uv3d".into()).is_some());
    assert!(ProjectAction::startup("other.obj".into()).is_none());
    assert!(ProjectAction::startup("--help".into()).is_none());
}

#[test]
fn open_recent_guard_cancel_discard_and_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recent.uv");
    let mut h = transforms::cube();
    h.studio.save_project(&path).unwrap();
    let saved = h.studio.graph.clone();
    h.add("Cube");
    h.key(Key::O, Modifiers::CTRL);
    h.label("Save changes?");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.project.pending.is_none());
    assert_ne!(h.studio.graph, saved);
    h.click(h.label("File"));
    h.click(h.label("Open Recent"));
    h.click(h.label("recent.uv"));
    h.frame(vec![]);
    h.click(h.label("Don't Save"));
    assert_eq!(h.studio.graph, saved);
    assert!(!h.studio.dirty());
    h.studio.project_action(
        ProjectAction::OpenPath(dir.path().join("missing.uv")),
        &h.ctx,
    );
    assert_eq!(h.studio.graph, saved);
    h.click(h.label("File"));
    h.click(h.label("Open Recent"));
    h.click(h.label("Clear Recent"));
    assert!(path.is_file());
    h.click(h.label("File"));
    h.click(h.label("Open Recent"));
    h.label("No recent projects");
}

#[test]
fn window_close_and_quit_share_a_prompt_and_a_failed_save_does_not_close() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = transforms::cube();
    let before = h.studio.graph.clone();
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
        ..Default::default()
    };
    raw.viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    let mut output = h.ctx.run_ui(raw, |ui| {
        let mut frame = eframe::Frame::_new_kittest();
        h.studio.logic(ui.ctx(), &mut frame);
        h.studio.ui(ui, &mut frame);
    });
    output.textures_delta.clear();
    assert!(
        output.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::CancelClose)
    );
    assert_eq!(h.studio.project.pending, Some(ProjectAction::Quit));
    h.frame(vec![]);
    h.studio.project.path = Some(dir.path().join("missing/project.uv"));
    h.click(h.label("Save"));
    assert!(!h.studio.project.closing);
    assert_eq!(h.studio.project.pending, Some(ProjectAction::Quit));
    assert_eq!(h.studio.graph, before);
    h.click(h.label("Cancel"));
    assert!(h.studio.project.pending.is_none());
    h.click(h.label("File"));
    h.click(h.label("Quit"));
    h.frame(vec![]);
    h.click(h.label("Don't Save"));
    assert!(h.studio.project.closing);
}
#[test]
fn saved_settings_are_guarded_and_new_keeps_recent_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.uv");
    let mut h = Harness::new(vec2(1440., 920.));
    assert!(!h.studio.dirty());
    h.studio.save_project(&path).unwrap();
    h.studio.objects.selection.radius = 90.;
    h.key(Key::N, Modifiers::CTRL);
    h.click(h.label("Don't Save"));
    assert!(h.studio.graph.nodes.is_empty());
    assert!(!h.studio.dirty());
    h.click(h.label("File"));
    h.click(h.label("Open Recent"));
    h.click(h.label("session.uv"));
    h.frame(vec![]);
    assert_eq!(h.studio.graph, Graph::default());
    assert_eq!(h.studio.objects.selection.radius, 32.);
    assert!(!h.studio.dirty());
    h.drag(PointerButton::Middle, pos2(180., 220.), pos2(230., 243.));
    assert!(h.studio.dirty());
    h.key(Key::S, Modifiers::CTRL);
    assert!(!h.studio.dirty());
}

#[test]
fn typed_filters_and_files_round_trip_and_old_files_inherit_their_domain() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("filtered.uv");
    let weights = dir.path().join("edge.json");
    let mut h = transforms::cube();
    let id = h.add("Edge Attribute");
    h.click(h.label("Paint Mode"));
    h.click(pos2(433., 426.));
    let g = &mut h.studio.graph;
    g.rename(id, "Attribute");
    let filter = g.add(Kind::SmoothAttribute(Default::default()), Some(id));
    let save = g.add(Kind::save(Element::Edge), Some(filter));
    let wrong = g.add(Kind::save(Element::Face), Some(filter));
    assert_eq!(g.get(wrong).unwrap().inputs, [None]);
    assert!(!g.connect(filter, wrong, 0));
    assert_eq!(g.save_attribute(save, &weights).unwrap(), 5);
    let load = g.add(Kind::load(Element::Edge), g.attribute_mesh(id));
    let other = g.add(Kind::load(Element::Vertex), g.attribute_mesh(id));
    assert!(g.load_attribute(other, &weights).is_err());
    assert!(g.attribute(other).is_none());
    assert_eq!(g.load_attribute(load, &weights).unwrap(), 5);
    assert_eq!(
        g.attribute(load).unwrap(),
        g.evaluated_attribute(filter).unwrap().as_ref()
    );
    let original = g.clone();
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    assert_eq!(h.studio.graph, original);

    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for node in legacy["studio"]["graph"]["nodes"].as_array_mut().unwrap() {
        for kind in ["LoadAttribute", "SaveAttribute"] {
            if let Some(value) = node["kind"].get_mut(kind) {
                *value = value["file"].take();
            }
        }
    }
    fs::write(&file, legacy.to_string()).unwrap();
    h.studio.load_project(&file).unwrap();
    let g = &h.studio.graph;
    assert_eq!(g.get(id).unwrap().name, "Attribute");
    assert_eq!(g.attribute_domain(load), Some(Element::Edge));
    assert_eq!(g.attribute_domain(other), Some(Element::Vertex));
    assert_eq!(g.get(save).unwrap().kind, original.get(save).unwrap().kind);
    assert_eq!(g.attribute(load), original.attribute(load));
}
