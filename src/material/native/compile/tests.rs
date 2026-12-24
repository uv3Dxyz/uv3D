use super::*;
mod behavior;

fn link(from: usize, key: &str, to: usize, socket: &str) -> Link {
    Link {
        from,
        to,
        output: key.into(),
        input: socket.into(),
    }
}
fn graph(ids: &[&str], links: Vec<Link>) -> Tree {
    let t = Tree {
        nodes: ids.iter().map(|id| Shader::new(id, [0.; 2])).collect(),
        links,
    };
    t.validate().unwrap();
    t
}
fn checked(t: &Tree) -> Program {
    t.validate().unwrap();
    let result = build(vec![[0.; 4]; 2], &[t], None).unwrap();
    assert!(
        result.warning.is_none() || result.warning.as_ref().unwrap().starts_with("World"),
        "{:?}",
        result.warning
    );
    result
}

#[test]
fn native_shader_catalog() {
    let mut trees = Vec::new();
    let mut seen = HashSet::new();
    let zone_ids = [
        vec!["GeometryNodeRepeatInput", "GeometryNodeRepeatOutput"],
        vec![
            "NodeClosureInput",
            "NodeClosureOutput",
            "NodeEvaluateClosure",
        ],
        vec!["NodeCombineBundle", "NodeJoinBundle", "NodeSeparateBundle"],
    ];
    let wiring = [
        vec![link(0, "Value", 1, "Value"), link(1, "Value", 2, "Surface")],
        vec![
            link(0, "Argument", 1, "Result"),
            link(1, "Closure", 2, "Closure"),
            link(2, "Result", 3, "Surface"),
        ],
        vec![
            link(0, "Bundle", 1, "Bundle"),
            link(1, "Bundle", 2, "Bundle"),
            link(2, "A", 3, "Surface"),
        ],
    ];
    for (mut ids, links) in zone_ids.into_iter().zip(wiring) {
        ids.push(OUTPUT);
        let mut t = graph(&ids, links);
        if t.nodes[0].id == "NodeCombineBundle" {
            t.nodes[0]
                .inputs
                .insert("A".into(), json!([1., 0., 0., 1.]));
        }
        checked(&t);
        seen.extend(ids);
    }
    let mut group = Tree::new(Material::default());
    group.nodes.push(Shader::new("NodeFrame", [0.; 2]));
    group.nodes[0].frame = Some(2);
    group.validate().unwrap();
    group.remove(2);
    assert!(group.nodes[0].frame.is_none());
    seen.insert("NodeFrame");
    for spec in CATALOG.iter() {
        let id = spec.id.as_str();
        if seen.contains(id) {
            continue;
        }
        if interfaces::output(id) {
            let mut t = Tree::new(Material::default());
            t.nodes[1] = Shader::new(id, [0.; 2]);
            if matches!(id, "ShaderNodeOutputLineStyle" | "ShaderNodeOutputAOV") {
                t.nodes[0] = Shader::new("ShaderNodeRGB", [0.; 2]);
                t.links[0] = link(0, "Color", 1, "Color");
            }
            checked(&t);
            seen.insert(id);
            continue;
        }
        let mut node = Shader::new(id, [0.; 2]);
        if id == "ShaderNodeTexIES" {
            node.text = PROFILE.into();
        }
        if matches!(id, "ShaderNodeTexImage" | "ShaderNodeTexEnvironment") {
            node.image = Some("test.png".into())
        }
        let mut variants = vec![node.clone()];
        for setting in &spec.settings {
            for mode in setting.choices.keys() {
                let mut other = node.clone();
                other.settings.insert(setting.key.clone(), json!(mode));
                variants.push(other);
            }
        }
        let mut defaults = 0;
        for (i, variant) in variants.into_iter().enumerate() {
            for socket in spec.outputs.iter().filter(|s| s.key != "__extend__") {
                let mut t = Tree::new(Material::default());
                t.nodes[0] = variant.clone();
                let target = if socket.key == "Volume" {
                    "Volume"
                } else {
                    "Surface"
                };
                t.links[0] = link(0, &socket.key, 1, target);
                if socket.kind == "STRING" {
                    t.nodes
                        .push(Shader::new("FunctionNodeStringLength", [0.; 2]));
                    t.links = vec![
                        link(0, &socket.key, 2, "String"),
                        link(2, "Length", 1, "Surface"),
                    ];
                }
                t.validate().unwrap_or_else(|e| panic!("{id} {e}"));
                match Branch::new(&mut Program::default(), &t).surface() {
                    Ok(_) => {
                        if i == 0 {
                            defaults += 1;
                        }
                        trees.push(t);
                    }
                    Err(e) => panic!("{id} {} · {e}", socket.key),
                }
            }
        }
        assert!(defaults > 0, "{id} did not compile a default output");
        seen.insert(id);
    }
    assert_eq!(seen.len(), 140);
    println!(
        "{} catalog entries checked · {} shader variants",
        seen.len(),
        trees.len()
    );
    for chunk in trees.chunks(32) {
        let trees = chunk.iter().collect::<Vec<_>>();
        let compiled = build(vec![[0.; 4]; 2], &trees, None).unwrap_or_else(|e| {
            panic!(
                "{} … {} · {e}",
                trees[0].nodes[0].id,
                trees.last().unwrap().nodes[0].id
            )
        });
        assert!(compiled.warning.is_none(), "{:?}", compiled.warning);
    }
}
const PROFILE: &str =
    "IESNA:LM-63-2002\nTILT=NONE\n1 1000 1 3 2 1 2 1 1 1\n1 1 10\n0 90 180\n0 90\n5 10 5 10 20 10";

#[test]
fn joined_materials_keep_their_own_slots() {
    use crate::{
        geometry::Primitive,
        graph::{MaterialRange, Part},
    };
    let a = Arc::new(Tree::new(Material::default()));
    let b = Arc::new(Tree::new(Material {
        metallic: 1.,
        ..Default::default()
    }));
    let mut part = Part::new(1, 1, vec![], Primitive::CUBE, Material::default());
    part.shader = Some(a.clone());
    part.material_ranges = vec![MaterialRange {
        start: 4,
        material: Material::default(),
    }]
    .into();
    part.range_shaders = vec![Some(b.clone())].into();
    let mut scene = Scene {
        parts: vec![
            part,
            Part::new(2, 2, vec![], Primitive::CUBE, Material::default()),
        ],
    };
    let mut cache = MeshCache::default();
    let mesh = cache.update(&scene, None);
    let first = cache.nodes.program(&scene, &mesh).unwrap();
    assert_eq!(
        [first.values[0][3], first.values[2][3], first.values[4][3]],
        [1., 0., 2.]
    );
    scene.parts[0].range_shaders = vec![Some(a)].into();
    let edited = cache.nodes.program(&scene, &mesh).unwrap();
    assert_eq!(edited.values[4][3], 1.);
    assert_ne!(first.source, edited.source);
}

#[test]
fn invalid_expression_does_not_disable_other_materials() {
    let mut tree = Tree::new(Material::default());
    tree.nodes[0] = Shader::new("ShaderNodeScript", [0.; 2]);
    tree.nodes[0].text = "invalid_function(P)".into();
    tree.links[0].output = "Result".into();
    let simple = Tree::new(Material::default());
    let compiled = build(vec![[0.; 4]; 4], &[&tree, &simple], None).unwrap();
    assert!(compiled.warning.as_ref().unwrap().contains("Script"));
    assert!(!compiled.source.contains("case 1u: {"));
    assert!(compiled.source.contains("case 2u: {"));
}

#[test]
fn native_shader_edits_reuse_code() {
    let mut tree = Tree::new(Material::default());
    let build_one = |tree: &Tree| build(vec![[0.; 4]; 2], &[tree], None).unwrap();
    let first = build_one(&tree);
    tree.nodes[0]
        .inputs
        .insert("Roughness".into(), json!(0.1875));
    let after = build(vec![[0.; 4]; 2], &[&tree], Some(&first.source)).unwrap();
    assert!(Arc::ptr_eq(&first.source, &after.source));
    assert_ne!(first.values, after.values);
    tree.nodes
        .push(Shader::new("ShaderNodeVolumeScatter", [0.; 2]));
    assert_eq!(build_one(&tree).source, first.source);
    tree.links[0].from = 2;
    tree.links[0].output = "Volume".into();
    tree.links[0].input = "Volume".into();
    assert!(checked(&tree).source.contains("return composite_volume("));
}
