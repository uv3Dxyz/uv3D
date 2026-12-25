use uv3d::{
    dependency::DependencyGraph,
    parameters::{Descriptor, Error, ParameterRef, Registry, Value::*},
};

#[test]
fn dirty_evaluation_visits_only_the_downstream_branch() {
    let mut r = Registry::default();
    let mut field = |id| {
        r.register(
            id,
            Descriptor::new("x", "X", Float(0.))
                .bounded(0., 1.)
                .animatable()
                .linkable(),
            Float(0.),
        )
        .unwrap()
    };
    let (a, b, c, other) = (field(4), field(3), field(2), field(1));
    r.set_links([(b.clone(), c.clone()), (a.clone(), b.clone())])
        .unwrap();
    assert_eq!(r.evaluate(), [other, a.clone(), b.clone(), c.clone()]);
    assert!(r.evaluate().is_empty());
    r.set_links([(a.clone(), b.clone()), (b.clone(), c.clone())])
        .unwrap();
    assert!(r.evaluate().is_empty());
    r.set_base(&b, Float(0.25)).unwrap();
    r.set_sample(&b, Some(Float(0.75))).unwrap();
    assert_eq!(r.evaluate(), [b.clone(), c.clone()]);
    r.set_sample(&a, Some(Float(2.))).unwrap();
    assert_eq!(r.evaluate(), [a.clone(), b.clone(), c.clone()]);
    let p = r.get(&b).unwrap();
    assert_eq!(
        (&p.base, &p.animated, &p.evaluated),
        (&Float(0.25), &Float(0.75), &Float(1.))
    );
    r.set_links([(b.clone(), c.clone())]).unwrap();
    r.evaluate();
    assert_eq!(r.get(&c).unwrap().evaluated, Float(0.75));
    r.set_sample(&b, None).unwrap();
    r.evaluate();
    assert_eq!(r.get(&c).unwrap().evaluated, Float(0.25));
}

#[test]
fn invalid_topology_preserves_last_good_plan() {
    let mut r = Registry::default();
    let mut field = |id| {
        r.register(
            id,
            Descriptor::new("f", "Flag", Bool(false)).linkable(),
            Bool(true),
        )
        .unwrap()
    };
    let (a, b, c) = (field(1), field(2), field(3));
    let ab = (a.clone(), b.clone());
    r.set_links([ab.clone()]).unwrap();
    r.evaluate();
    assert!(matches!(
        r.set_links([ab.clone(), (c.clone(), b.clone())]),
        Err(Error::Duplicate(_))
    ));
    assert!(matches!(
        r.set_links([ab, (b.clone(), a.clone())]),
        Err(Error::Cycle(_))
    ));
    assert!(matches!(
        r.set_links([(a.clone(), a.clone())]),
        Err(Error::Cycle(_))
    ));
    assert!(matches!(
        r.set_links([(ParameterRef::new(0, "unknown"), c)]),
        Err(Error::Unknown(_))
    ));
    assert_eq!(r.source(&b), Some(&a));
    assert!(r.evaluate().is_empty());
}

#[test]
fn types_ranges_and_animation_permissions_are_checked_everywhere() {
    let mut r = Registry::default();
    let d = Descriptor::new("gain", "Gain", Float(0.))
        .bounded(0., 1.)
        .linkable();
    let a = r.register(1, d.clone(), Float(0.5)).unwrap();
    assert!(matches!(
        r.register(1, d, Float(0.)),
        Err(Error::Duplicate(_))
    ));
    assert!(r.set_sample(&a, Some(Float(1.))).is_err());
    for bad in [
        Float(f32::NAN),
        Float(1.01),
        Float(f32::INFINITY),
        Bool(true),
        Integer(1),
    ] {
        assert!(r.set_base(&a, bad).is_err());
    }
    let b = r
        .register(
            2,
            Descriptor::new("count", "Count", Integer(1)).linkable(),
            Integer(3),
        )
        .unwrap();
    assert!(matches!(r.set_links([(a, b)]), Err(Error::Incompatible(_))));
    let mut choice = Descriptor::new("mode", "Mode", Choice("A".into()));
    choice.choices = vec!["A".into(), "B".into()];
    assert!(!choice.accepts(&Choice("C".into())));
    let vector = Descriptor::new("v", "Vector", Vector(vec![0., 0., 0.])).bounded(-1., 1.);
    assert!(!vector.accepts(&Vector(vec![0., 1.])));
    assert_eq!(
        vector.constrained(Vector(vec![-2., 0., 2.])),
        Some(Vector(vec![-1., 0., 1.]))
    );
    assert!(
        r.register(
            3,
            Descriptor::new("label", "Name", Text(String::new())),
            Text("test".into())
        )
        .is_ok()
    );
}

#[test]
fn scheduler_deduplicates_wires_and_checks_disconnected_components() {
    let mut g = DependencyGraph::default();
    g.add(9);
    g.edge(2, 5);
    g.edge(2, 5);
    g.edge(5, 1);
    assert_eq!(g.schedule().unwrap(), [2, 5, 1, 9]);
    assert_eq!(g.affected([2, 5]), [1, 2, 5].into());
    g.edge(8, 7);
    g.edge(7, 8);
    assert_eq!(g.schedule(), Err(vec![7, 8]));
}

#[test]
fn parallel_levels_commit_before_dependents_and_keep_scheduler_order() {
    let mut registry = Registry::default();
    let mut ids = vec![];
    for i in 1..=288 {
        ids.push(
            registry
                .register(
                    i,
                    Descriptor::new("x", "X", Float(0.)).linkable(),
                    Float(i as f32),
                )
                .unwrap(),
        );
    }
    registry
        .set_links((0..192).map(|i| (ids[i].clone(), ids[i + 96].clone())))
        .unwrap();
    assert_eq!(registry.evaluate(), ids);
    for i in 0..96 {
        assert_eq!(
            registry.get(&ids[i + 192]).unwrap().evaluated,
            Float((i + 1) as f32)
        );
    }
    registry.set_base(&ids[5], Float(-77.)).unwrap();
    assert_eq!(
        registry.evaluate(),
        [ids[5].clone(), ids[101].clone(), ids[197].clone()]
    );
    assert_eq!(registry.get(&ids[197]).unwrap().evaluated, Float(-77.));
}
