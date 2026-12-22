use super::*;
use crate::{
    graph::{
        AttributeType as T, Interpolation, MathSettings, MeshKey, Preset, Value, Visualization,
    },
    modeling::{Method, Subdivision},
    viewport::MeshCache,
};

fn field() -> (Graph, NodeId, NodeId) {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let id = g.add(Kind::attribute(Element::Vertex), Some(mesh));
    (g, mesh, id)
}

fn write(g: &mut Graph, id: NodeId, values: impl IntoIterator<Item = (u32, Value)>) -> MeshKey {
    let scene = g.attribute_preview(id);
    let mesh = MeshCache::default().update(&scene, None);
    let key = scene.parts[0].key.clone();
    g.attribute_mut(id).unwrap().write_values(
        &scene,
        &mesh,
        id,
        [(key.clone(), values.into_iter().collect())].into(),
    );
    key
}

fn preset(g: &mut Graph, id: NodeId, p: Preset) {
    let (ty, s) = p.spec();
    g.attribute_mut(id).unwrap().configure(ty, s);
}

#[test]
fn every_type_round_trips_in_json_project_and_baked_mesh() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("field.json");
    for ty in T::ALL {
        let (mut g, mesh, id) = field();
        let value = match ty {
            T::Boolean => Value::Number(1.),
            T::Integer => Value::Number(16_777_217.),
            T::Float => Value::Number(0.375),
            T::String => Value::Text("Fabric 🧵".into()),
            _ => Value::Channels((1..=ty.width()).map(|i| i as f32 * 0.125).collect()),
        };
        g.attribute_mut(id).unwrap().configure(ty, ty.settings());
        let key = write(&mut g, id, [(4, value.clone())]);
        let source = g.attribute(id).unwrap().clone();
        assert_eq!(source.field(&key, 4), source.sanitize(value));
        assert_eq!(source.field(&key, 3), ty.initial());
        let baked = g.bake_mesh(&[mesh]).unwrap();
        let pin = g.expose(baked, g.attribute_members(baked)[0]).unwrap();
        let baked_field = g.evaluated_attribute(pin).unwrap();
        assert_eq!(baked_field.settings, source.settings);
        assert_eq!(
            baked_field.field(&g.evaluate_node(baked).parts[0].key, 4),
            source.field(&key, 4)
        );
        let save = g.add(Kind::save(Element::Vertex), Some(id));
        let load = g.add(Kind::load(Element::Vertex), Some(mesh));
        assert_eq!(g.save_attribute(save, &path).unwrap(), 1);
        assert_eq!(g.load_attribute(load, &path).unwrap(), 1);
        assert_eq!(*g.attribute(load).unwrap(), source, "{ty:?}");
        let copy: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
        assert_eq!(copy, g, "{ty:?}");
    }
}

#[test]
fn explicit_zero_overrides_default_through_mask_and_join_and_bake() {
    let (mut g, mesh, id) = field();
    preset(&mut g, id, Preset::Stiffness);
    let key = write(&mut g, id, [(0, Value::Number(0.))]);
    let transform = g.add(Kind::Transform(Transform::default()), Some(id));
    let mask = g
        .transform_mask(g.get(transform).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(mask.parts[&key].value(0), 0.);
    assert_eq!(mask.parts[&key].value(1), 1.);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, Some(mesh));
    assert!(g.get(join).unwrap().inputs.contains(&Some(other)));
    assert!(g.connect(id, join, 1));
    let pin = g.expose(join, id).unwrap();
    let scene = g.evaluate_node(join);
    let joined = g.evaluated_attribute(pin).unwrap();
    assert_eq!(joined.field(&scene.parts[0].key, 0), Value::Number(0.));
    assert_eq!(joined.field(&scene.parts[0].key, 1), Value::Number(1.));
    assert_eq!(joined.field(&scene.parts[1].key, 1), Value::Number(0.));
    for roots in [vec![mesh, other], vec![join]] {
        let baked = g.bake_mesh(&roots).unwrap();
        let pin = g.expose(baked, g.attribute_members(baked)[0]).unwrap();
        let data = g.evaluated_attribute(pin).unwrap();
        let key = &g.evaluate_node(baked).parts[0].key;
        assert_eq!(data.field(key, 0), Value::Number(0.));
        assert_eq!(data.field(key, 1), Value::Number(1.));
        assert_eq!(data.field(key, 9), Value::Number(0.));
    }
}

#[test]
fn clamp_is_independent_of_display_limits_and_unbounded_math() {
    let (mut g, _, id) = field();
    preset(&mut g, id, Preset::Scalar);
    let key = write(
        &mut g,
        id,
        [(0, Value::Number(-4.)), (3, Value::Number(8.))],
    );
    let plus = g.add(
        Kind::AttributeMath(MathSettings {
            values: [0., 0.5],
            ..Default::default()
        }),
        Some(id),
    );
    let result = g.evaluated_attribute(plus).unwrap();
    assert_eq!(result.field(&key, 0), Value::Number(-3.5));
    assert_eq!(result.field(&key, 3), Value::Number(8.5));
    assert_eq!(result.field(&key, 4), Value::Number(0.5));
    let a = g.attribute_mut(id).unwrap();
    let mut settings = a.settings.clone();
    settings.min = -2.;
    settings.max = 2.;
    settings.visualization = Visualization::Grayscale;
    a.configure(T::Float, settings.clone());
    assert_eq!(a.field(&key, 3), Value::Number(8.));
    settings.clamp = true;
    a.configure(T::Float, settings);
    assert_eq!(a.field(&key, 0), Value::Number(-2.));
    assert_eq!(a.field(&key, 3), Value::Number(2.));
    let mut cache = MeshCache::default();
    let scene = g.attribute_preview(id);
    let mesh = cache.update(&scene, None);
    let preview = cache.preview(&scene, mesh, g.attribute(id).unwrap(), true);
    assert_eq!(preview.vertices[0].preview, [0, 0, 0, 255]);
    assert_eq!(preview.vertices[1].preview, [128, 128, 128, 255]);
    assert_eq!(preview.vertices[3].preview, [255; 4]);
}

#[test]
fn subdivision_respects_continuous_discrete_and_boolean_sampling() {
    let (mut g, mesh, id) = field();
    let sub = g.add(
        Kind::Subdivision(Subdivision {
            method: Method::Simple,
            levels: 1,
        }),
        Some(id),
    );
    let pin = g.expose(sub, id).unwrap();
    let cube = MeshCache::default().update(&g.evaluate_node(mesh), None);
    let key = g.evaluate_node(sub).parts[0].key.clone();
    for (mode, expected) in [
        (Interpolation::Any, 1.),
        (Interpolation::All, 0.),
        (Interpolation::Threshold, 1.),
    ] {
        g.attribute_mut(id).unwrap().settings.interpolation = mode;
        write(&mut g, id, [(cube.edges[0], Value::Number(1.))]);
        let output = g.evaluated_attribute(pin).unwrap();
        assert_eq!(output.field(&key, 8), Value::Number(expected), "{mode:?}");
    }
    preset(&mut g, id, Preset::Uv);
    write(
        &mut g,
        id,
        [
            (cube.edges[0], Value::Channels(vec![-2., 4.])),
            (cube.edges[1], Value::Channels(vec![1., 0.])),
        ],
    );
    let output = g.evaluated_attribute(pin).unwrap();
    assert_eq!(output.field(&key, 8), Value::Channels(vec![-0.5, 2.]));
    preset(&mut g, id, Preset::Label);
    let label = Value::Text("Arm".into());
    write(
        &mut g,
        id,
        [
            (cube.edges[0], label.clone()),
            (cube.edges[1], label.clone()),
        ],
    );
    assert_eq!(g.evaluated_attribute(pin).unwrap().field(&key, 8), label);
}

#[test]
fn preset_menu_assigns_and_erases_signed_fields_in_edit_mode() {
    let mut h = transforms::cube();
    let id = h.add("Vertex Attribute");
    h.click(h.label("Selection mask"));
    h.click(h.label("Unbounded float"));
    assert_eq!(
        h.studio.graph.attribute(id).unwrap().settings,
        Preset::Scalar.spec().1
    );
    h.click(h.label("Edit Mode"));
    h.frame(vec![Event::PointerMoved(pos2(440., 550.))]);
    h.key(Key::A, Modifiers::NONE);
    h.studio.objects.brushes.get_mut(&id).unwrap().weight = -3.;
    h.key(Key::Enter, Modifiers::NONE);
    let key = &h.studio.graph.attribute_preview(id).parts[0].key;
    assert_eq!(
        h.studio.graph.attribute(id).unwrap().field(key, 0),
        Value::Number(-3.)
    );
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(
        h.studio.graph.attribute(id).unwrap().field(key, 0),
        Value::Number(0.)
    );
}

#[test]
fn old_attributes_load_and_invalid_typed_files_leave_previous_field_intact() {
    use serde_json::json;
    use std::fs;
    let (mut g, mesh, id) = field();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("field.json");
    let save = g.add(Kind::save(Element::Vertex), Some(id));
    let load = g.add(Kind::load(Element::Vertex), Some(mesh));
    write(&mut g, id, [(2, Value::Number(1.))]);
    g.save_attribute(save, &path).unwrap();
    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    legacy["version"] = json!(1);
    legacy.as_object_mut().unwrap().remove("settings");
    fs::write(&path, legacy.to_string()).unwrap();
    g.load_attribute(load, &path).unwrap();
    assert_eq!(g.attribute(load), g.attribute(id));
    preset(&mut g, id, Preset::Color);
    g.save_attribute(save, &path).unwrap();
    let valid: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let before = g.clone();
    for (field, invalid) in [
        ("/parts/0/values/0/1", json!([0, 1])),
        ("/settings/min", json!(1.5)),
        ("/settings/default_value", json!([0, 2, 0, 1])),
        ("/settings/interpolation", json!("spherical")),
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(field).unwrap() = invalid;
        fs::write(&path, bad.to_string()).unwrap();
        assert!(g.load_attribute(load, &path).is_err());
        assert_eq!(g, before);
    }
}

#[test]
fn integer_arithmetic_keeps_precision_and_masks_reject_color() {
    let (mut g, _, id) = field();
    preset(&mut g, id, Preset::Id);
    let key = write(&mut g, id, [(1, Value::Number(16_777_217.))]);
    let plus = g.add(
        Kind::AttributeMath(MathSettings {
            values: [0., 1.],
            ..Default::default()
        }),
        Some(id),
    );
    assert_eq!(
        g.evaluated_attribute(plus).unwrap().field(&key, 1),
        Value::Number(16_777_218.)
    );
    let t = g.add(Kind::Transform(Transform::default()), Some(id));
    let mask = g.transform_mask(g.get(t).unwrap()).unwrap().unwrap();
    assert_eq!(mask.field(&key, 1), Value::Number(1.));
    assert_eq!(
        g.attribute(id).unwrap().field(&key, 1),
        Value::Number(16_777_217.)
    );
    preset(&mut g, id, Preset::Color);
    assert!(g.transform_mask(g.get(t).unwrap()).is_err());
}

#[test]
fn presets_produce_valid_settings_and_respect_vector_rotation_and_label_rules() {
    let mut a = Attribute::default();
    for preset in Preset::ALL {
        let (ty, s) = preset.spec();
        a.configure(ty, s.clone());
        assert_eq!(a.data_type, ty);
        assert_eq!(a.settings, s);
        assert!(a.valid_settings());
    }
    let mut change = |p: Preset, samples: &[(Value, f32)]| {
        let (ty, s) = p.spec();
        a.configure(ty, s);
        a.interpolate(samples)
    };
    let normal = change(
        Preset::Normal,
        &[
            (Value::Channels(vec![1., 0., 0.]), 0.5),
            (Value::Channels(vec![0., 1., 0.]), 0.5),
        ],
    );
    let rotation = change(
        Preset::Rotation,
        &[
            (T::Quaternion.initial(), 0.5),
            (Value::Channels(vec![0., 0., 1., 0.]), 0.5),
        ],
    );
    for (value, i) in [(normal, 0), (rotation, 3)] {
        assert!((value.component(i) - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    }
    let (ty, mut s) = Preset::Label.spec();
    s.interpolation = Interpolation::Majority;
    a.configure(ty, s);
    let label = Value::Text("outer".into());
    assert_eq!(
        a.interpolate(&[
            (T::String.initial(), 0.45),
            (label.clone(), 0.3),
            (label.clone(), 0.25)
        ]),
        label
    );
}

#[test]
fn vector_sampling_follows_open_and_cyclic_curve_bases() {
    use crate::geometry::splines::{Spline, SplineType};
    let (mut g, _, id) = field();
    preset(&mut g, id, Preset::Uv);
    let key = write(
        &mut g,
        id,
        (0..5).map(|i| (i, Value::Channels(vec![i as f32, -(i as f32)]))),
    );
    let a = g.attribute(id).unwrap();
    for kind in SplineType::ALL {
        for cyclic in [false, true] {
            let mut s = Spline::new(kind);
            s.cyclic = cyclic;
            if kind == SplineType::Nurbs {
                s.points[1].weight = 3.;
            }
            let values = a.sample_spline(&key, &s);
            let expected = s.sample_field((0..5).map(|i| i as f32));
            assert_eq!(values.len(), expected.len());
            for (v, w) in values.iter().zip(expected) {
                assert!((v.component(0) - f64::from(w)).abs() < 1e-5, "{kind:?}");
                assert!((v.component(1) + f64::from(w)).abs() < 1e-5, "{kind:?}");
            }
        }
    }
}

#[test]
fn rgba_paint_is_undoable_and_the_picker_has_its_own_row() {
    let mut h = transforms::cube();
    let id = h.add("Vertex Attribute");
    h.click(h.label("Paint Mode"));
    h.click(h.label("Selection mask"));
    h.click(h.label("RGBA color"));
    let value = Value::Channels(vec![0.25, 0.5, 1., 1.]);
    h.studio
        .objects
        .typed_values
        .insert(id, (T::Color, value.clone()));
    h.frame(vec![Event::PointerMoved(pos2(440., 550.))]);
    let rgba = h.labels.iter().find(|(s, _)| s == "RGBA").unwrap().1;
    assert!(h.label("Radius").y - rgba.y >= 24.);
    let before = h.studio.graph.clone();
    h.click(pos2(294., 420.));
    let a = h.studio.graph.attribute(id).unwrap();
    let key = &h.studio.graph.attribute_preview(id).parts[0].key;
    assert_eq!(a.field(key, 4), value);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}
