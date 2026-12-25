use super::*;
use crate::Graph;
use uv3d::addons::{Addon, Descriptor, Node};
use uv3d::drivers::Driver;
use uv3d::parameters::ParameterRef;

#[test]
fn rejects_bad_generated_mesh() {
    let mesh = Mesh {
        positions: vec![[0.; 3]; 3],
        faces: vec![vec![0, 1, 7]],
        ..Default::default()
    };
    assert!(to_obj(mesh).is_err());
}

fn specimen() -> Instance {
    let addon = Addon::new("test.package", "Sample", "1.0").node(
        Node::modifier("paint", "Paint", |_, _| Ok(()))
            .parameter(
                Descriptor::new("tint", "Tint", Value::Color([25, 50, 80]))
                    .animatable()
                    .linkable(),
            )
            .parameter(
                Descriptor::new("amount", "Amount", Value::Float(0.5))
                    .bounded(0., 1.)
                    .linkable()
                    .animatable(),
            ),
    );
    let m = addon.manifest();
    validate_manifest(m).unwrap();
    let spec = Arc::new(m.nodes[0].clone());
    Instance {
        addon: m.id.clone(),
        values: spec
            .parameters
            .iter()
            .map(|p| (p.key.clone(), p.default.clone()))
            .collect(),
        spec,
        cache: Default::default(),
    }
}

#[test]
fn rejects_broken_schema_and_invalid_persisted_values() {
    let mut instance = specimen();
    assert!(instance.valid());
    let field = instance.spec.parameters[0].clone();
    Arc::make_mut(&mut instance.spec).parameters.push(field);
    assert!(!instance.valid());
    let mut instance = specimen();
    instance.values.insert("amount".into(), Value::Float(3.));
    assert!(!instance.valid());
    let mut g = Graph::default();
    g.add(Kind::Addon(Box::new(instance)), Some(1));
    assert!(g.validate().is_err());
}

#[test]
fn absent_modifier_keeps_wires_values_rgb_animation_and_driver_bindings() {
    let mut g = Graph::default();
    let id = g.add(Kind::Addon(Box::new(specimen())), Some(1));
    let target = ParameterRef::new(id, "amount");
    g.set_driver(&target, Some(Driver::new("frame / 10")))
        .unwrap();
    let tint = ParameterRef::new(id, "tint");
    assert!(g.key_node(id, Some("tint"), false));
    g.seek(11);
    let Kind::Addon(a) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    a.values
        .insert("tint".into(), Value::Color([125, 150, 180]));
    assert!(g.key_node(id, Some("tint"), false));
    g.seek(6);
    assert_eq!(
        g.parameter_field(&tint).unwrap().value,
        Value::Color([75, 100, 130])
    );
    assert_eq!(g.parameter_field(&target).unwrap().value, Value::Float(0.6));
    let serialized = serde_json::to_string(&g).unwrap();
    let mut restored: Graph = serde_json::from_str(&serialized).unwrap();
    restored.validate().unwrap();
    restored.normalize_after_load();
    assert_eq!(restored, g);
    assert_eq!(
        restored.evaluate_node(id).parts[0].shape,
        restored.evaluate_node(1).parts[0].shape
    );
    assert_eq!(restored.get(2).unwrap().inputs[0], Some(id));
    let copy = g.duplicate(&[id])[0];
    assert!(g.input(&ParameterRef::new(copy, "amount")).is_some());
    g.remove(&[id]);
    assert_eq!(g.get(2).unwrap().inputs[0], Some(1));
    g.validate().unwrap();
}

pub(crate) struct Guard {
    _serial: std::sync::MutexGuard<'static, ()>,
}
impl Drop for Guard {
    fn drop(&mut self) {
        runtime::disable("examples.wave");
    }
}

fn path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/release")
        .join(format!(
            "{}uv3d_wave{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        ))
}

pub(crate) fn wave() -> Guard {
    static TEST: Mutex<()> = Mutex::new(());
    let guard = Guard {
        _serial: TEST.lock().unwrap_or_else(|e| e.into_inner()),
    };
    runtime::load(&path()).unwrap();
    guard
}

#[test]
#[ignore = "build uv3d-wave in release mode first"]
fn native_addon_load_evaluate_disable_and_reload() {
    let _guard = wave();
    assert!(runtime::load(&path()).is_err());
    let mut nodes = catalog().into_iter();
    let mut g = Graph::empty();
    let grid = g.add(nodes.next().unwrap(), None);
    let ripple = g.add(nodes.next().unwrap(), Some(grid));
    assert_eq!(g.get(ripple).unwrap().inputs, [Some(grid)]);
    let frequency = ParameterRef::new(ripple, "frequency");
    g.set_driver(
        &frequency,
        Some(Driver::new("size / 2").with_variable("size", ParameterRef::new(grid, "size"))),
    )
    .unwrap();
    let scene = g.evaluate();
    let part = &scene.parts[0];
    let Primitive::Obj(Some(ref mesh)) = part.shape else {
        panic!()
    };
    assert_eq!(mesh.positions.len(), 49 * 49);
    assert_eq!(mesh.uv.len(), 49 * 49);
    assert_eq!(mesh.uv_faces.len(), 48 * 48);
    let before = part.deformations.last().unwrap().positions.clone();
    assert!((before[1200][2] - 0.24).abs() < 0.0001);
    assert!(Arc::ptr_eq(
        &before,
        &g.evaluate().parts[0].deformations[0].positions
    ));
    g.seek(17);
    assert_ne!(before, g.evaluate().parts[0].deformations[0].positions);
    g.set_parameter(&ParameterRef::new(grid, "size"), Value::Float(6.))
        .unwrap();
    assert_eq!(
        g.parameter_field(&frequency).unwrap().value,
        Value::Float(3.)
    );
    let saved = serde_json::to_string(&g).unwrap();
    assert!(!saved.contains("uv3d_wave"));
    runtime::disable("examples.wave");
    assert!(catalog().is_empty());
    assert!(g.evaluate().parts.is_empty());
    let mut reopened: Graph = serde_json::from_str(&saved).unwrap();
    reopened.validate().unwrap();
    reopened.normalize_after_load();
    assert!(reopened.evaluate().parts.is_empty());
    runtime::load(&path()).unwrap();
    assert_eq!(reopened.evaluate().parts.len(), 1);
    assert_eq!(reopened, g);
}
