use super::*;
use crate::{Graph, geometry::Primitive};
use uv3d::parameters::{Error, ParameterRef as Id, Registry, Value::*};

fn read(g: &Graph, id: &Id) -> Value {
    g.get(id.node)
        .unwrap()
        .parameter_fields()
        .into_iter()
        .find(|f| f.spec.key == id.key)
        .unwrap()
        .value
}

#[test]
fn chain_follows_viewport_timeline_and_preserves_target_animation() {
    let mut g = Graph::default();
    let x = Id::new(2, "translation_x");
    let y = Id::new(2, "translation_y");
    let rough = Id::new(3, "roughness");
    let timeline = g.add(Kind::Timeline, None);
    for (frame, v) in [(1, 0.), (11, 4.)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            panic!()
        };
        t.translation = [v, 2. + v, 0.];
        assert!(g.key_node(2, Some("translation_x"), false));
        assert!(g.key_node(2, Some("translation_y"), false));
    }
    let second = g.add(Kind::Timeline, None);
    g.activate_timeline(Some(timeline));
    g.select_editor_timeline(second);
    g.bind_parameter(&rough, Some(y.clone())).unwrap();
    g.bind_parameter(&y, Some(x.clone())).unwrap();
    let before = g.clone();
    g.seek(6);
    assert_eq!(g, before);
    let p = g.parameter_cache.get(&y).unwrap();
    assert_eq!(
        (&p.base, &p.animated, &p.evaluated),
        (&Float(2.), &Float(4.), &Float(2.))
    );
    assert_eq!(g.evaluate().parts[0].model.w_axis.y, 2.);
    assert_eq!(read(&g, &rough), Float(1.));
    assert!(!g.key_node(2, Some("translation_y"), false));
    g.activate_timeline(None);
    assert_eq!(read(&g, &rough), Float(0.));
    g.activate_timeline(Some(timeline));
    g.bind_parameter(&y, None).unwrap();
    assert_eq!(read(&g, &y), Float(4.));
    g.activate_timeline(None);
    assert_eq!(read(&g, &y), Float(2.));
}

#[test]
fn rejected_links_are_atomic_and_corrupt_saves_fail_validation() {
    let mut g = Graph::default();
    let x = Id::new(2, "translation_x");
    let z = Id::new(2, "translation_z");
    let size = Id::new(1, "radius");
    g.bind_parameter(&x, Some(size.clone())).unwrap();
    g.bind_parameter(&z, Some(x.clone())).unwrap();
    let before = g.clone();
    assert!(matches!(
        g.bind_parameter(&x, Some(z.clone())),
        Err(Error::Cycle(_))
    ));
    assert!(matches!(
        g.bind_parameter(&x, Some(Id::new(3, "smooth"))),
        Err(Error::Incompatible(_))
    ));
    assert!(matches!(
        g.bind_parameter(&x, Some(Id::new(99, "missing"))),
        Err(Error::Unknown(_))
    ));
    assert_eq!(g, before);
    g.set_parameter(&size, Float(0.75)).unwrap();
    assert_eq!(read(&g, &z), Float(0.75));
    g.get_mut(2)
        .unwrap()
        .bindings
        .get_mut(&x.key)
        .unwrap()
        .input = uv3d::parameters::Input::Source(z);
    assert_eq!(g.validate(), Err("Parameter links contain a cycle."));
    g.get_mut(2)
        .unwrap()
        .bindings
        .get_mut(&x.key)
        .unwrap()
        .input = uv3d::parameters::Input::Source(Id::new(8, "bad"));
    assert_eq!(g.validate(), Err("Unknown parameter reference."));
}

#[test]
fn project_stores_authored_values_and_migrates_label_paths() {
    let mut g = Graph::default();
    let x = Id::new(2, "translation_x");
    let rough = Id::new(3, "roughness");
    for (frame, v) in [(1, 0.), (11, 1.)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            panic!()
        };
        t.translation[0] = v;
        assert!(g.key_node(2, Some("Translation X"), false));
    }
    g.get_mut(2).unwrap().name = "New Name".into();
    g.bind_parameter(&rough, Some(x.clone())).unwrap();
    g.set_parameter(&rough, Float(0.2)).unwrap();
    g.seek(6);
    let mut json = serde_json::to_value(&g).unwrap();
    assert_eq!(json["nodes"][1]["tracks"][0]["path"], "translation_x");
    json["nodes"][1]["tracks"][0]["path"] = "Translation X".into();
    let mut loaded: Graph = serde_json::from_value(json).unwrap();
    assert_eq!(read(&loaded, &x), Float(0.));
    assert_eq!(read(&loaded, &rough), Float(0.2));
    loaded.validate().unwrap();
    loaded.normalize_after_load();
    assert_eq!(read(&loaded, &x), Float(0.5));
    assert_eq!(read(&loaded, &rough), Float(0.5));
    loaded.bind_parameter(&rough, None).unwrap();
    assert_eq!(read(&loaded, &rough), Float(0.2));
}

#[test]
fn copies_remap_only_internal_links_and_removal_restores_base() {
    let mut g = Graph::default();
    let x = Id::new(2, "translation_x");
    let r = Id::new(1, "radius");
    g.set_parameter(&x, Float(0.25)).unwrap();
    g.bind_parameter(&x, Some(r.clone())).unwrap();
    let external = g.duplicate(&[2])[0];
    let ids = g.duplicate(&[1, 2]);
    g.set_parameter(&r, Float(3.)).unwrap();
    assert_eq!(read(&g, &Id::new(external, &x.key)), Float(3.));
    assert_ne!(read(&g, &Id::new(ids[1], &x.key)), Float(3.));
    g.remove(&[1]);
    assert_eq!(read(&g, &x), Float(0.25));
    assert_eq!(
        g.get(ids[1]).unwrap().bindings[&x.key]
            .input
            .source()
            .unwrap()
            .node,
        ids[0]
    );
    g.validate().unwrap();
}

#[test]
fn dynamic_weight_links_follow_duplicates_and_disconnections() {
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::CUBE), None);
    let shape = g.add(Kind::Source(Primitive::CUBE), None);
    let blend = g.add_from_selection(Kind::BlendShape(Default::default()), &[base, shape]);
    let transform = g.add(Kind::Transform(Default::default()), Some(blend));
    let weight = Id::new(blend, format!("weight_{shape}"));
    let x = Id::new(transform, "translation_x");
    g.bind_parameter(&weight, Some(Id::new(base, "size")))
        .unwrap();
    g.bind_parameter(&x, Some(weight)).unwrap();
    assert_eq!(read(&g, &x), Float(1.));
    let ids = g.duplicate(&[shape, blend, transform]);
    let copied = Id::new(ids[1], format!("weight_{}", ids[0]));
    assert_eq!(
        g.get(ids[2]).unwrap().bindings[&x.key].input.source(),
        Some(&copied)
    );
    g.disconnect(blend, 1);
    assert_eq!(read(&g, &x), Float(0.));
    assert!(g.get(blend).unwrap().bindings.is_empty());
    assert_eq!(read(&g, &copied), Float(1.));
    g.validate().unwrap();
}

#[test]
fn built_in_defaults_register_and_round_trip() {
    let mut g = Graph::default();
    macro_rules! nodes{
        ($($variant:ident),*)=>{$(g.add(Kind::$variant(Default::default()),None);)*};
    }
    nodes!(
        Subdivision,
        LoopCut,
        Extrude,
        Inset,
        Bevel,
        Solidify,
        PokeFaces,
        Merge,
        Dissolve,
        TrisToQuads,
        TriangulateFaces,
        BridgeEdgeLoops,
        GridFill,
        SmoothMesh,
        LaplacianSmooth,
        CorrectiveSmooth,
        MeshDeform,
        SurfaceDeform,
        Shrinkwrap,
        TransferMorphs,
        TransferAttributes,
        RigidAlignment,
        SoftAlignment,
        FixSymmetry,
        AttributeMath,
        SmoothAttribute
    );
    nodes!(Uv, Delete, Fill, ApplySubset);
    for process in modeling::Process::ALL {
        if !matches!(
            process,
            modeling::Process::Cache { .. } | modeling::Process::Analysis
        ) {
            g.add(Kind::Process(process), None);
        }
    }
    let mut registry = Registry::default();
    for n in &mut g.nodes {
        let fields = n.parameter_fields();
        assert!(!fields.is_empty(), "{:?}", n.kind);
        for f in fields {
            let key = f.spec.key.clone();
            assert!(
                f.spec.accepts(&f.spec.default) && f.spec.accepts(&f.value),
                "{:?} {:?}",
                f.spec,
                f.value
            );
            registry
                .register(n.id, f.spec.clone(), f.value.clone())
                .unwrap();
            n.apply_parameters(&std::collections::BTreeMap::from([(
                key.clone(),
                f.value.clone(),
            )]));
            assert_eq!(
                n.parameter_fields()
                    .into_iter()
                    .find(|f| f.spec.key == key)
                    .unwrap()
                    .value,
                f.value
            );
        }
    }
    assert!(registry.iter().count() > 100);
}

#[test]
fn driver_samples_viewport_and_survives_reload_without_baking() {
    use uv3d::drivers::Driver;
    let mut g = Graph::default();
    let x = Id::new(2, "translation_x");
    let y = Id::new(2, "translation_y");
    let rough = Id::new(3, "roughness");
    let source = g.add(Kind::Timeline, None);
    for (frame, v) in [(1, 0.), (11, 10.)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            panic!()
        };
        t.translation = [v, 1. + v, 0.];
        assert!(g.key_node(2, Some("translation_x"), false));
        assert!(g.key_node(2, Some("translation_y"), false));
    }
    let editing = g.add(Kind::Timeline, None);
    g.activate_timeline(Some(source));
    g.select_editor_timeline(editing);
    let driver = Driver::new("x + animated + base").with_variable("x", x.clone());
    g.set_driver(&y, Some(driver.clone())).unwrap();
    g.set_driver(
        &rough,
        Some(Driver::new("offset / 20").with_variable("offset", y.clone())),
    )
    .unwrap();
    let before = g.clone();
    g.seek(6);
    assert_eq!(g, before);
    assert_eq!(read(&g, &y), Float(12.));
    assert_eq!(read(&g, &rough), Float(0.6));
    assert_eq!(g.evaluate().parts[0].model.w_axis.y, 12.);
    let serialized = serde_json::to_string(&g).unwrap();
    let mut loaded: Graph = serde_json::from_str(&serialized).unwrap();
    assert_eq!(read(&loaded, &y), Float(1.));
    loaded.validate().unwrap();
    loaded.normalize_after_load();
    assert_eq!(loaded, g);
    assert_eq!(loaded.input(&y).unwrap().driver(), Some(&driver));
    loaded.activate_timeline(None);
    assert_eq!(read(&loaded, &y), Float(2.));
    loaded.activate_timeline(Some(source));
    loaded.set_driver(&y, None).unwrap();
    assert_eq!(read(&loaded, &y), Float(6.));
    assert_eq!(read(&loaded, &rough), Float(0.3));
}

#[test]
fn driver_preview_is_isolated_and_variables_remap_on_copy_and_prune_on_removal() {
    use uv3d::drivers::Driver;
    let mut g = Graph::default();
    let a = Id::new(1, "radius");
    let b = Id::new(2, "translation_x");
    let other = Id::new(3, "metallic");
    g.set_parameter(&a, Float(1.5)).unwrap();
    g.set_parameter(&other, Float(0.25)).unwrap();
    let d = Driver::new("r + m")
        .with_variable("r", a.clone())
        .with_variable("m", other.clone());
    g.set_driver(&b, Some(d)).unwrap();
    assert_eq!(read(&g, &b), Float(1.75));
    let before = g.clone();
    let draft = Driver::new("v*2").with_variable("v", b.clone());
    assert!(matches!(g.driver_preview(&a, &draft), Err(Error::Cycle(_))));
    assert!(matches!(
        g.set_driver(&a, Some(draft)),
        Err(Error::Cycle(_))
    ));
    let preview = g.driver_preview(&b, &Driver::new("frame")).unwrap();
    assert_eq!(preview.get(&b).unwrap().evaluated, Float(1.));
    assert_eq!(g, before);
    let ids = g.duplicate(&[1, 2]);
    let copy = Id::new(ids[1], &b.key);
    let variables = &g.input(&copy).unwrap().driver().unwrap().variables;
    assert_eq!(variables[0].source.node, ids[0]);
    assert_eq!(variables[1].source, other);
    g.rename(1, "Renamed");
    g.set_parameter(&a, Float(3.)).unwrap();
    assert_eq!(read(&g, &b), Float(3.25));
    assert_eq!(read(&g, &copy), Float(1.75));
    g.remove(&[1]);
    assert_eq!(read(&g, &b), Float(0.));
    assert!(g.input(&b).is_none());
    assert!(g.input(&copy).is_some());
    g.validate().unwrap();
}

#[test]
fn pre_driver_link_projects_keep_their_sources() {
    let app =
        crate::Studio::read_project(std::path::Path::new("examples/Parameter-Links.uv")).unwrap();
    assert_eq!(
        app.graph
            .input(&Id::new(1, "tube_radius"))
            .unwrap()
            .source(),
        Some(&Id::new(4, "translation_x"))
    );
    assert_eq!(read(&app.graph, &Id::new(3, "roughness")), Float(0.42));
}
