use super::*;
use crate::{
    geometry::Primitive,
    graph::{Part, Scene},
    obj::ObjMesh,
};
use smallvec::smallvec;

pub(crate) fn traced_surface() -> Arc<Tree> {
    let node = |id| Shader::new(id, [0.; 2]);
    // On the front of a cube the hit is the *back* face, at z = -1.
    let mut t = Tree {
        nodes: vec![
            node("ShaderNodeScript"),
            node("ShaderNodeRaycast"),
            node(OUTPUT),
        ],
        links: vec![
            link(0, "Result", 1, "Value"),
            link(1, "Value", 2, "Surface"),
        ],
    };
    t.nodes[0].text = "color(-P.z, 0, P.z)".into();
    t.nodes[1].inputs.insert("Length".into(), json!(4.0));
    t.validate().unwrap();
    Arc::new(t)
}

#[test]
fn strand_and_point_preview_geometry() {
    use crate::{geometry::splines::CurvePrimitive, renderer::Workbench, viewport::MeshCache};
    let spline = Arc::new(CurvePrimitive::LINE.spline());
    let mut line = Part::new(1, 1, vec![], spline.controls(), Material::default());
    line.spline = Some(spline);
    let point = ObjMesh::generated(
        vec![[0., 0., 0.], [1., 0., 0.]],
        vec![],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let point = Part::new(
        2,
        2,
        vec![],
        Primitive::Obj(Some(Arc::new(point))),
        Material::default(),
    );
    for (mut part, id, output) in [
        (line, "ShaderNodeHairInfo", "Intercept"),
        (point, "ShaderNodePointInfo", "Random"),
    ] {
        let mut tree = Tree::new(Material::default());
        tree.nodes.push(Shader::new(id, [0.; 2]));
        tree.wire(link(2, output, 0, "Base Color")).unwrap();
        part.shader = Some(Arc::new(tree));
        let scene = Scene { parts: vec![part] };
        let mut cache = MeshCache::default();
        let mesh = cache.update(&scene, None);
        assert!(mesh.indices.is_empty());
        let (draw, frame, status) = cache.material(
            &egui::Context::default(),
            &scene,
            mesh.clone(),
            Workbench::default(),
            None,
        );
        assert_eq!(status, None);
        assert!(!draw.indices.is_empty() && draw.point_clouds.is_empty());
        assert!(frame.unwrap().program.proxies);
        let (rays, channels) = cache.cycles_mesh(&scene, mesh, &crate::graph::Graph::default());
        assert_eq!(channels.warning, None);
        assert!(!rays.indices.is_empty() && rays.point_clouds.is_empty());
        assert!(channels.fields.is_some_and(|p| p.proxies));
    }
}

pub(crate) fn extended_preview(i: usize) -> Arc<Tree> {
    let node = |id| Shader::new(id, [0.; 2]);
    let mut t = Tree::new(Material::default());
    match i {
        0 => {
            // Repeat 0 + 3 * 0.125. The closure inverts it to 0.625.
            t.nodes = vec![
                node("GeometryNodeRepeatInput"),
                node("GeometryNodeRepeatOutput"),
                node("ShaderNodeMath"),
                node("NodeClosureInput"),
                node("NodeClosureOutput"),
                node("NodeEvaluateClosure"),
                node("ShaderNodeInvert"),
                node(OUTPUT),
            ];
            t.nodes[0].inputs.insert("Iterations".into(), json!(3));
            t.nodes[2].inputs.insert("Value_001".into(), json!(0.125));
            t.links = vec![
                link(0, "Value", 2, "Value"),
                link(2, "Value", 1, "Value"),
                link(3, "Argument", 6, "Color"),
                link(6, "Color", 4, "Result"),
                link(4, "Closure", 5, "Closure"),
                link(1, "Value", 5, "Argument"),
                link(5, "Result", 7, "Surface"),
            ];
        }
        1 => {
            t.nodes = vec![
                node("NodeCombineBundle"),
                node("NodeCombineBundle"),
                node("NodeJoinBundle"),
                node("NodeSeparateBundle"),
                node("ShaderNodeGroup"),
                node("ShaderNodeOutputAOV"),
            ];
            t.nodes[0]
                .inputs
                .insert("A".into(), json!([0.0, 0.0, 1.0, 1.0]));
            t.nodes[1]
                .inputs
                .insert("B".into(), json!([0.0, 1.0, 1.0, 1.0]));
            t.links = vec![
                link(0, "Bundle", 2, "Bundle"),
                link(1, "Bundle", 2, "Other"),
                link(2, "Bundle", 3, "Bundle"),
                link(3, "B", 4, "Input"),
                link(4, "Result", 5, "Color"),
            ];
            let group = t.nodes[4].group.as_mut().unwrap();
            group.nodes.push(node("ShaderNodeInvert"));
            group.links = vec![link(0, "Output", 2, "Color"), link(2, "Color", 1, "Input")];
        }
        2 => {
            t.nodes.push(node("ShaderNodeTexGabor"));
            t.nodes.push(node("ShaderNodeValToRGB"));
            t.nodes.push(node("ShaderNodeBevel"));
            t.nodes[3].ramp = vec![
                (0.35, [0.01, 0.08, 0.8, 1.]),
                (0.65, [0.98, 0.42, 0.02, 1.]),
            ];
            t.links.extend([
                link(2, "Value", 3, "Fac"),
                link(3, "Color", 0, "Base Color"),
                link(4, "Normal", 0, "Normal"),
            ]);
        }
        3 => {
            t.nodes.push(node("ShaderNodeVolumePrincipled"));
            t.nodes.push(node("ShaderNodeWireframe"));
            t.nodes.push(node("ShaderNodeScript"));
            t.nodes[2]
                .inputs
                .insert("Emission Color".into(), json!([0., 0.9, 0.1, 1.]));
            t.nodes[2]
                .inputs
                .insert("Emission Strength".into(), json!(0.5));
            t.nodes[3]
                .settings
                .insert("use_pixel_size".into(), json!(true));
            t.nodes[3].inputs.insert("Size".into(), json!(3.0));
            t.nodes[4].text = "color(Input.x, 0, 0.04)".into();
            t.links.extend([
                link(2, "Volume", 1, "Volume"),
                link(3, "Fac", 4, "Input"),
                link(4, "Result", 0, "Base Color"),
            ]);
        }
        _ => unreachable!(),
    }
    t.validate().unwrap();
    Arc::new(t)
}

pub(crate) fn preview_tree(color: [f32; 4], image: Option<PathBuf>) -> Arc<Tree> {
    let mut tree = Tree::new(Material::default());
    if let Some(path) = image {
        let mut map = Shader::new("ShaderNodeTexImage", [-350., 0.]);
        map.tiled = true;
        map.image = Some(path);
        tree.nodes.push(map);
        tree.wire(link(2, "Color", 0, "Base Color")).unwrap();
    } else {
        let mut rgb = Shader::new("ShaderNodeRGB", [-340., 0.]);
        rgb.outputs.insert("Color".into(), json!(color));
        tree.nodes.push(rgb);
        tree.wire(link(2, "Color", 0, "Base Color")).unwrap();
    }
    Arc::new(tree)
}

fn link(from: usize, output: &str, to: usize, input: &str) -> Link {
    Link {
        from,
        output: output.into(),
        to,
        input: input.into(),
    }
}

#[test]
fn material_catalog_links_and_projects() {
    assert_eq!(CATALOG.len(), 140);
    let mut tree = Tree::new(Material::default());
    for spec in CATALOG.iter() {
        let node = Shader::new(&spec.id, [0., 30.]);
        assert!(node.validate(), "{}", spec.id);
        tree.nodes.push(node);
    }
    let mut app = Studio::default();
    app.graph.get_mut(3).unwrap().shader = Some(Arc::new(tree.clone()));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("all.uv");
    app.save_project(&file).unwrap();
    app.load_project(&file).unwrap();
    assert_eq!(app.graph.get(3).unwrap().shader.as_deref(), Some(&tree));
    let mut tree = Tree::new(Material::default());
    tree.nodes.push(Shader::new("ShaderNodeMath", [0., 0.]));
    tree.nodes.push(Shader::new("ShaderNodeMath", [0., 0.]));
    tree.wire(link(2, "Value", 3, "Value")).unwrap();
    assert!(tree.wire(link(3, "Value", 2, "Value_001")).is_err());
    assert!(tree.wire(link(0, "BSDF", 2, "Value")).is_err());
    assert!(tree.wire(link(99, "Color", 1, "Surface")).is_err());
    tree.wire(link(3, "Value", 0, "Roughness")).unwrap();
    tree.wire(link(2, "Value", 0, "Roughness")).unwrap();
    assert_eq!(tree.links.len(), 3);
    tree.remove(2);
    assert_eq!(tree.links.len(), 1);
    tree.validate().unwrap();
    tree.nodes[0]
        .settings
        .insert("unregistered".into(), json!(1));
    assert!(tree.validate().is_err());
}

fn plane() -> Scene {
    let obj = ObjMesh::generated(
        vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
        vec![smallvec![0, 1, 2, 3]],
        vec![],
        vec![[0., 0.], [2., 0.], [2., 1.], [0., 1.]],
        vec![smallvec![Some(0), Some(1), Some(2), Some(3)]],
    )
    .unwrap();
    Scene {
        parts: vec![Part::new(
            1,
            1,
            vec![],
            Primitive::Obj(Some(Arc::new(obj))),
            Default::default(),
        )],
    }
}

#[test]
fn native_material_library_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let mut all = Tree {
        nodes: CATALOG
            .iter()
            .map(|s| Shader::new(&s.id, [0., 0.]))
            .collect(),
        links: vec![],
    };
    for node in &mut all.nodes {
        if !node.ramp.is_empty() {
            node.interpolation = Interpolation::BSpline;
        }
        for curve in &mut node.curves {
            curve.insert(1, [0.25, 0.5]);
        }
    }
    let path = dir.path().join("catalog.uvmat");
    library::save(&path, &all).unwrap();
    assert_eq!(library::load(&path).unwrap(), all);
    let project = dir.path().join("mesh.uv");
    let material = extended_preview(2);
    Job::ExportMesh(project.clone())
        .run(
            &material,
            plane(),
            &crate::graph::Graph::default(),
            renderer::Workbench::default(),
        )
        .unwrap();
    assert_eq!(library::load(&project).unwrap(), *material);
    let loaded = Studio::read_project(&project).unwrap();
    let scene = loaded.graph.evaluate_node(loaded.selected[0]);
    assert_eq!(scene.parts.len(), 1);
    assert!(matches!(&scene.parts[0].shape, Primitive::Obj(Some(mesh)) if mesh.uv.len() == 4));
    std::fs::write(&path, b"not a material").unwrap();
    assert!(library::load(&path).is_err());
}

#[test]
#[ignore = "requires the standalone Cycles runtime"]
fn native_surface_bake() {
    let dir = tempfile::tempdir().unwrap();
    let graph = crate::graph::Graph::default();
    let settings = renderer::Workbench {
        cycles_device: renderer::cycles::test_device(),
        cycles_samples: 2,
        ..Default::default()
    };
    let mut tree = Tree::new(Material::default());
    tree.nodes[0] = Shader::new("ShaderNodeEmission", [0., 0.]);
    tree.links[0].output = "Emission".into();
    let mut tex = Shader::new("ShaderNodeTexImage", [-300., 0.]);
    let tiles = [(1001, [239, 18, 5, 255]), (1002, [5, 234, 3, 255])];
    let bottom = [27, 119, 195, 255];
    for (number, rgba) in tiles {
        let file = dir.path().join(format!("source.{number}.png"));
        image::RgbaImage::from_fn(32, 32, |_, y| {
            image::Rgba(if y < 16 { rgba } else { bottom })
        })
        .save(&file)
        .unwrap();
        tex.image = Some(file);
    }
    tex.tiled = true;
    tree.nodes.push(tex);
    tree.wire(link(2, "Color", 0, "Color")).unwrap();
    let export = dir.path().join("surface.uvmat");
    Job::Export(export.clone())
        .run(&tree, Scene::default(), &graph, settings)
        .unwrap();
    assert_eq!(library::load(&export).unwrap(), tree);
    for library in [None, Some(export)] {
        let current = if library.is_some() {
            Tree::new(Material::default())
        } else {
            tree.clone()
        };
        let bake = Job::Bake {
            folder: dir.path().to_owned(),
            size: 64,
            library,
        };
        let ResultFile::Tiles { first, count, .. } =
            bake.run(&current, plane(), &graph, settings).unwrap()
        else {
            panic!()
        };
        assert_eq!(count, 2);
        let map = renderer::texture::Image::udim(&first).unwrap();
        assert_eq!(map.tiles, [1001, 1002]);
        for (number, top) in tiles {
            let path = first.with_file_name(format!("surface.{number}.png"));
            let img = image::open(path).unwrap().into_rgba8();
            for (row, expected) in [(16, top), (48, bottom)] {
                let c = img.get_pixel(32, row);
                assert!(
                    c.0.iter().zip(expected).all(|(&x, y)| x.abs_diff(y) <= 3),
                    "tile {number} row {row} expected {expected:?}, got {c:?}"
                );
            }
        }
    }
}

// In addition to compile checks, the native test sends these trees through
// the actual Cycles bridge. No Blender installation or exported file is used.
pub(crate) fn cycles_catalog(image: &std::path::Path) -> Vec<(String, Arc<Tree>)> {
    let mut cases = Vec::new();
    let mut covered = HashSet::new();
    let mut add = |name: String, t: Tree| {
        t.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        covered.extend(t.nodes.iter().map(|n| n.id.clone()));
        cases.push((name, Arc::new(t)));
    };
    let node = |id| Shader::new(id, [0.; 2]);
    for spec in CATALOG.iter() {
        let id = spec.id.as_str();
        match id {
            "NodeFrame" => {
                let mut t = Tree::new(Material::default());
                t.nodes.push(node(id));
                t.nodes[0].frame = Some(2);
                add(id.into(), t);
            }
            "GeometryNodeRepeatOutput" => {
                let mut t = Tree {
                    nodes: vec![node("GeometryNodeRepeatInput"), node(id), node(OUTPUT)],
                    links: vec![link(0, "Value", 1, "Value"), link(1, "Value", 2, "Surface")],
                };
                t.nodes[0].inputs.insert("Iterations".into(), json!(3));
                t.nodes[0]
                    .inputs
                    .insert("Initial".into(), json!([1., 0., 0., 1.]));
                add(id.into(), t);
            }
            "NodeEvaluateClosure" => add(
                id.into(),
                Tree {
                    nodes: vec![
                        node("NodeClosureInput"),
                        node("NodeClosureOutput"),
                        node(id),
                        node(OUTPUT),
                    ],
                    links: vec![
                        link(0, "Argument", 1, "Result"),
                        link(1, "Closure", 2, "Closure"),
                        link(2, "Result", 3, "Surface"),
                    ],
                },
            ),
            "NodeSeparateBundle" => {
                let mut t = Tree {
                    nodes: vec![
                        node("NodeCombineBundle"),
                        node("NodeJoinBundle"),
                        node(id),
                        node(OUTPUT),
                    ],
                    links: vec![
                        link(0, "Bundle", 1, "Bundle"),
                        link(1, "Bundle", 2, "Bundle"),
                        link(2, "A", 3, "Surface"),
                    ],
                };
                t.nodes[0]
                    .inputs
                    .insert("A".into(), json!([0., 1., 0., 1.]));
                add(id.into(), t);
            }
            "NodeClosureInput"
            | "NodeClosureOutput"
            | "GeometryNodeRepeatInput"
            | "NodeCombineBundle"
            | "NodeJoinBundle" => {}
            _ if interfaces::output(id) => {
                let mut t = Tree::new(Material::default());
                t.nodes[1] = node(id);
                match id {
                    "ShaderNodeOutputLineStyle" | "ShaderNodeOutputAOV" => {
                        t.nodes[0] = node("ShaderNodeRGB");
                        t.links[0] = link(0, "Color", 1, "Color");
                    }
                    "ShaderNodeOutputWorld" => {
                        t.nodes[0] = node("ShaderNodeBackground");
                        t.links[0] = link(0, "Background", 1, "Surface");
                    }
                    "ShaderNodeOutputLight" => {
                        t.nodes[0] = node("ShaderNodeEmission");
                        t.links[0] = link(0, "Emission", 1, "Surface");
                    }
                    _ => {}
                }
                add(id.into(), t);
            }
            _ => {
                let mut n = node(id);
                if matches!(id, "ShaderNodeTexImage" | "ShaderNodeTexEnvironment") {
                    n.image = Some(image.to_owned());
                }
                if id == "ShaderNodeTexIES" {
                    n.text="IESNA:LM-63-2002\nTILT=NONE\n1 1000 1 3 2 1 2 1 1 1\n1 1 10\n0 90 180\n0 90\n5 10 5 10 20 10".into();
                }
                let mut variants = vec![(String::new(), n.clone())];
                for prop in &spec.settings {
                    for mode in prop.choices.keys() {
                        if prop.value == *mode {
                            continue;
                        }
                        let mut next = n.clone();
                        next.settings.insert(prop.key.clone(), json!(mode));
                        variants.push((format!(" · {}={mode}", prop.key), next));
                    }
                }
                for (variant, n) in variants {
                    for socket in spec.outputs.iter().filter(|s| s.key != "__extend__") {
                        let mut t = Tree {
                            nodes: vec![n.clone(), node(OUTPUT)],
                            links: vec![link(
                                0,
                                &socket.key,
                                1,
                                if socket.key == "Volume" {
                                    "Volume"
                                } else {
                                    "Surface"
                                },
                            )],
                        };
                        if socket.kind == "STRING" {
                            t.nodes.push(node("FunctionNodeStringLength"));
                            t.links = vec![
                                link(0, &socket.key, 2, "String"),
                                link(2, "Length", 1, "Surface"),
                            ];
                        }
                        if id == "ShaderNodeShaderToRGB" {
                            t.nodes.push(node(PRINCIPLED));
                            t.links.push(link(2, "BSDF", 0, "Shader"));
                        }
                        add(format!("{id}{variant} · {}", socket.key), t);
                    }
                }
            }
        }
    }
    assert_eq!(covered.len(), 140);
    cases
}

#[test]
fn cycles_output_target_and_time() {
    let compile = |tree: &Tree| {
        cycles::surface(
            Some(tree),
            Material::default(),
            renderer::Workbench::default(),
            crate::timeline::ShaderTime {
                frame: 51,
                seconds: 1.25,
            },
            cycles::Proxy::Mesh,
            &[],
        )
        .unwrap()
    };
    let mut tree = Tree::new(Material::default());
    tree.nodes
        .push(Shader::new("GeometryNodeInputSceneTime", [0.; 2]));
    tree.nodes.push(Shader::new(OUTPUT, [0.; 2]));
    tree.nodes[3]
        .settings
        .insert("target".into(), json!("EEVEE"));
    tree.links.push(link(2, "Seconds", 3, "Surface"));
    assert!(!compile(&tree).animated);
    tree.nodes[3]
        .settings
        .insert("target".into(), json!("CYCLES"));
    assert!(compile(&tree).animated);
    assert!(tree.uses_time());
    assert!(
        compile(&tree)
            .nodes
            .iter()
            .any(|n| n.attrs.get("value").is_some_and(|v| v == "1.25"))
    );
    tree.links[1].output = "Frame".into();
    assert!(
        compile(&tree)
            .nodes
            .iter()
            .any(|n| n.attrs.get("value").is_some_and(|v| v == "51"))
    );
    tree.nodes[1].active = true;
    assert!(!compile(&tree).animated);
    tree.nodes.push(Shader::new("ShaderNodeOutputAOV", [0.; 2]));
    tree.links.push(link(2, "Frame", 4, "Value"));
    tree.nodes[1].active = false;
    tree.nodes[4].active = true;
    assert!(compile(&tree).animated);
}

#[test]
fn cycles_compiles_every_catalog_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
        .save(&path)
        .unwrap();
    for (name, t) in cycles_catalog(&path) {
        let s = cycles::surface(
            Some(&t),
            Material::default(),
            renderer::Workbench::default(),
            crate::timeline::ShaderTime {
                frame: 31,
                seconds: 1.25,
            },
            cycles::Proxy::Mesh,
            &[],
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            s.warning.is_none() && !s.nodes[0].inputs.is_empty(),
            "{name}"
        );
    }
}

pub(crate) fn cycles_pixels() -> Vec<(&'static str, Arc<Tree>, [u8; 3])> {
    let graph = |ids: &[&str], links| Tree {
        nodes: ids.iter().map(|id| Shader::new(id, [0.; 2])).collect(),
        links,
    };
    let mut switch = graph(
        &[
            "FunctionNodeInputString",
            "FunctionNodeStringToValue",
            "GeometryNodeSwitch",
            "ShaderNodeScript",
            OUTPUT,
        ],
        vec![
            link(0, "String", 1, "String"),
            link(1, "Value", 2, "Switch"),
            link(2, "Output", 3, "Input"),
            link(3, "Result", 4, "Surface"),
        ],
    );
    switch.nodes[0].settings.insert("string".into(), json!("1"));
    switch.nodes[2]
        .inputs
        .insert("True".into(), json!([0.25, 1., 0., 1.]));
    switch.nodes[3].text = "color(sqrt(Input.x), 0, Input.y)".into();
    let mut emission = graph(
        &["ShaderNodeEmission", "ShaderNodeShaderToRGB", OUTPUT],
        vec![
            link(0, "Emission", 1, "Shader"),
            link(1, "Color", 2, "Surface"),
        ],
    );
    emission.nodes[0]
        .inputs
        .insert("Color".into(), json!([0., 0.25, 0., 1.]));
    emission.nodes[0]
        .inputs
        .insert("Strength".into(), json!(2.));
    let mut attr = graph(
        &["ShaderNodeAttribute", OUTPUT],
        vec![link(0, "Color", 1, "Surface")],
    );
    attr.nodes[0]
        .settings
        .insert("attribute_name".into(), json!("Tint"));
    let mut hit = graph(
        &["ShaderNodeAttribute", "ShaderNodeRaycast", OUTPUT],
        vec![link(0, "Color", 1, "Value"), link(1, "Value", 2, "Surface")],
    );
    hit.nodes[0]
        .settings
        .insert("attribute_name".into(), json!("Tint"));
    hit.nodes[1].inputs.insert("Length".into(), json!(4.0));
    let density = graph(
        &["ShaderNodeVolumeInfo", OUTPUT],
        vec![link(0, "Density", 1, "Surface")],
    );
    // At the second hit the group's Input still denotes its argument.
    let mut group_ray = graph(
        &["ShaderNodeGroup", OUTPUT],
        vec![link(0, "Result", 1, "Surface")],
    );
    group_ray.nodes[0]
        .inputs
        .insert("Input".into(), json!([0., 0.5, 1., 1.]));
    let group = group_ray.nodes[0].group.as_mut().unwrap();
    group.nodes.push(Shader::new("ShaderNodeRaycast", [0.; 2]));
    group.nodes[2].inputs.insert("Length".into(), json!(4.0));
    group.links = vec![link(0, "Output", 2, "Value"), link(2, "Value", 1, "Input")];
    let mut squeeze = graph(
        &["ShaderNodeSqueeze", OUTPUT],
        vec![link(0, "Value", 1, "Surface")],
    );
    squeeze.nodes[0].inputs.insert("Width".into(), json!(0.));
    let select = graph(
        &[
            "ShaderNodeLightInfo",
            "ShaderNodeLightEvaluation",
            "ShaderNodeLightAccumulation",
            OUTPUT,
        ],
        vec![
            link(0, "Color", 2, "Diffuse Light"),
            link(1, "Factor", 2, "Diffuse Color"),
            link(2, "Shader", 3, "Surface"),
        ],
    );
    let cases = vec![
        ("repeat and closure", extended_preview(0), [207; 3]),
        ("bundle and group", extended_preview(1), [255, 0, 0]),
        ("script at ray hit", traced_surface(), [255, 0, 0]),
        ("text, switch and script", Arc::new(switch), [188, 0, 255]),
        ("emission to RGB", Arc::new(emission), [0, 188, 0]),
        ("attribute", Arc::new(attr), [137, 255, 0]),
        ("attribute at ray hit", Arc::new(hit), [137, 255, 0]),
        ("attribute density", Arc::new(density), [137; 3]),
        (
            "group argument at ray hit",
            Arc::new(group_ray),
            [0, 188, 255],
        ),
        ("squeeze", Arc::new(squeeze), [188; 3]),
        ("sun evaluation", Arc::new(select), [230; 3]),
    ];
    for (name, t, _) in &cases {
        t.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    cases
}
