use uv3d::{
    drivers::{Clock, Driver, Variable},
    parameters::{
        Descriptor, Error, Input, ParameterRef as Id, Registry,
        Value::{self, *},
    },
};

fn scalar(expr: &str) -> Result<f32, String> {
    let program = Driver::new(expr).compile()?;
    match program.evaluate(Clock { frame: 25, fps: 24 }, &Float(2.), &Float(3.), |_| {
        None
    })? {
        Float(x) => Ok(x),
        _ => unreachable!(),
    }
}

#[test]
fn arithmetic_conditionals_and_time() {
    for (s, n) in [
        ("time + fps + frame", 50.),
        ("base * 10 + animated", 23.),
        ("-2^2 + 2**3**2", 508.),
        ("1e-2 * 100 + 2^-1", 1.5),
        ("min(2, max(1, 0)) + abs(-3)", 4.),
        ("clamp(sin(tau * 0.25), 0, 0.5)", 0.5),
        ("mix(2, 4, smoothstep(0, 1, 0.5))", 3.),
        ("if(frame < 30, 2, sqrt(-1))", 2.),
        ("1 / 0 if false else 7", 7.),
        ("frame >= 25 && fps == 24", 1.),
        ("true || 1/0", 1.),
        ("round(degrees(pi))", 180.),
    ] {
        assert_eq!(scalar(s), Ok(n), "{s}");
    }
}

#[test]
fn untrusted_expressions_have_limits_and_no_external_calls() {
    for text in [
        "",
        "√",
        "unknown",
        "bad()",
        "sin(1,2)",
        "2+",
        "frame 3",
        "1/0",
        "sqrt(-1)",
        "1e500",
        "1e100",
        "clamp(1, 5, 2)",
        "frame = 1",
        "run('test')",
        "if(true, 1)",
        "1 if true",
    ] {
        assert!(scalar(text).is_err(), "{text}");
    }
    assert!(scalar(&"-".repeat(900)).is_err());
    assert!(scalar(&"1+".repeat(200)).is_err());
    assert!(scalar(&" ".repeat(1100)).is_err());
    for name in ["frame", "sin", "2bad", "a b", ""] {
        assert!(
            Driver::new("0")
                .with_variable(name, Id::new(1, "a"))
                .compile()
                .is_err()
        );
    }
    assert!(
        Driver::new("x")
            .with_variable("x", Id::new(1, "a"))
            .with_variable("x", Id::new(2, "a"))
            .compile()
            .is_err()
    );
}

fn registry() -> (Registry, Id, Id, Id) {
    let mut r = Registry::default();
    let mut add = |id| {
        r.register(
            id,
            Descriptor::new("v", "Value", Float(0.))
                .animatable()
                .linkable(),
            Float(id as f32),
        )
        .unwrap()
    };
    let (a, b, c) = (add(1), add(2), add(3));
    (r, a, b, c)
}

#[test]
fn mixed_links_and_drivers_are_atomic_and_incremental() {
    let (mut r, a, b, c) = registry();
    r.set_links([(b.clone(), c.clone())]).unwrap();
    let program = Driver::new("x * 2 + time").with_variable("x", a.clone());
    r.set_driver(&b, Some(program.clone())).unwrap();
    r.evaluate();
    assert_eq!(r.get(&c).unwrap().evaluated, Float(2.));
    r.set_clock(Clock { frame: 25, fps: 24 });
    assert_eq!(r.evaluate(), [b.clone(), c.clone()]);
    assert_eq!(r.get(&c).unwrap().evaluated, Float(3.));
    assert!(r.evaluate().is_empty());
    let cycle = Driver::new("looped").with_variable("looped", c.clone());
    assert!(matches!(
        r.set_driver(&a, Some(cycle)),
        Err(Error::Cycle(_))
    ));
    assert!(r.set_driver(&b, Some(Driver::new("???"))).is_err());
    assert_eq!(r.inputs()[&b], Input::Driver(program));
    assert!(r.evaluate().is_empty());
    r.set_base(&a, Float(6.)).unwrap();
    r.evaluate();
    assert_eq!(r.get(&c).unwrap().evaluated, Float(13.));
}

#[test]
fn runtime_error_falls_back_and_recovers_and_mute_preserves_animation() {
    let (mut r, a, b, c) = registry();
    let mut d = Driver::new("animated + 2 / (x - 1)").with_variable("x", a.clone());
    r.set_sample(&b, Some(Float(12.))).unwrap();
    r.set_driver(&b, Some(d.clone())).unwrap();
    r.set_driver(&c, Some(Driver::new("2 * x").with_variable("x", b.clone())))
        .unwrap();
    r.evaluate();
    assert_eq!(r.driver_error(&b), Some("Division by zero"));
    assert_eq!(r.get(&c).unwrap().evaluated, Float(24.));
    r.set_base(&a, Float(3.)).unwrap();
    r.evaluate();
    assert_eq!(r.driver_error(&b), None);
    assert_eq!(r.get(&c).unwrap().evaluated, Float(26.));
    d.muted = true;
    r.set_driver(&b, Some(d)).unwrap();
    r.evaluate();
    assert_eq!(r.get(&c).unwrap().evaluated, Float(24.));
    r.set_driver(&b, None).unwrap();
    r.set_sample(&b, None).unwrap();
    r.evaluate();
    assert_eq!(r.get(&c).unwrap().evaluated, Float(4.));
}

#[test]
fn typed_targets_swizzles_and_range_clamping() {
    let mut r = Registry::default();
    let mut add = |n, v: Value| {
        r.register(n, Descriptor::new("p", "P", v.clone()).linkable(), v)
            .unwrap()
    };
    let rgb = add(1, Color([5, 10, 20]));
    let boolean = add(2, Bool(false));
    let vector = add(3, Vector(vec![0.; 3]));
    let count = r
        .register(
            4,
            Descriptor::new("n", "N", Integer(1))
                .linkable()
                .bounded(1, 8),
            Integer(1),
        )
        .unwrap();
    r.set_driver(&rgb, Some(Driver::new("base + channel * 30")))
        .unwrap();
    let mut driver = Driver::new("y > 30");
    driver.variables.push(Variable {
        name: "y".into(),
        source: rgb.clone(),
        component: Some(1),
    });
    r.set_driver(&boolean, Some(driver.clone())).unwrap();
    r.set_driver(
        &count,
        Some(Driver::new("x * 100").with_variable("x", boolean.clone())),
    )
    .unwrap();
    r.set_driver(
        &vector,
        Some(Driver::new("x / 5").with_variable("x", rgb.clone())),
    )
    .unwrap();
    r.evaluate();
    assert_eq!(r.get(&rgb).unwrap().evaluated, Color([5, 40, 80]));
    assert_eq!(r.get(&boolean).unwrap().evaluated, Bool(true));
    assert_eq!(r.get(&count).unwrap().evaluated, Integer(8));
    assert_eq!(r.get(&vector).unwrap().evaluated, Vector(vec![1., 8., 16.]));
    driver.variables[0].component = Some(3);
    assert!(r.set_driver(&boolean, Some(driver)).is_err());
}
