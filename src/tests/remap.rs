use super::*;
use crate::{
    curve::{Curve, Handle, Point},
    graph::{FilterOutput, MathOperation, MathSettings},
    viewport::MeshCache,
};
use Element::{Edge, Vertex};
use filters::attribute;

#[test]
fn disconnected_math_values_are_remembered_on_either_side() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let a = attribute(&mut g, cube, Vertex, &[(0, 0.25)]);
    let math = g.add(
        Kind::AttributeMath(MathSettings {
            operation: MathOperation::Subtract,
            values: [0.875, 0.125],
        }),
        Some(a),
    );
    let value = |g: &Graph, i| {
        g.evaluated_attribute(math)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .value(i)
    };
    assert_eq!(value(&g, 0), 0.125);
    g.disconnect(math, 0);
    assert!(g.connect(a, math, 1));
    assert_eq!(value(&g, 0), 0.625);
    assert_eq!(value(&g, 1), 0.875);
    assert_eq!(g.attribute_mesh(math), Some(cube));
    g.disconnect(math, 1);
    assert!(matches!(
        g.filter_output(math).unwrap(),
        FilterOutput::Constant(0.75)
    ));
    assert_eq!(
        serde_json::from_str::<Kind>(r#"{"AttributeMath":"Multiply"}"#).unwrap(),
        Kind::AttributeMath(MathOperation::Multiply.into())
    );
}

#[test]
fn scalar_branches_adopt_an_attribute_domain_or_drive_a_uniform_mask() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let scalar = g.add(
        Kind::AttributeMath(MathSettings {
            operation: MathOperation::Add,
            values: [0.5, 0.25],
        }),
        None,
    );
    let inverse = g.add(Kind::InvertAttribute, Some(scalar));
    let remap = g.add(Kind::RemapAttribute(Curve::default()), Some(inverse));
    let a = attribute(&mut g, cube, Edge, &[(0, 0.5)]);
    let math = g.add(
        Kind::AttributeMath(MathOperation::Multiply.into()),
        Some(remap),
    );
    assert!(g.connect(a, math, 1));
    assert_eq!(g.attribute_mesh(math), Some(cube));
    assert_eq!(g.attribute_domain(math), Some(Edge));
    let result = g.evaluated_attribute(math).unwrap();
    assert_eq!(result.parts.values().next().unwrap().value(0), 0.125);
    let out = g.add(
        Kind::Transform(Transform {
            translation: [2., 0., 0.],
            ..Default::default()
        }),
        Some(cube),
    );
    assert!(g.connect(remap, out, 1));
    g.validate().unwrap();
    let scene = g.evaluate_node(out);
    let mesh = MeshCache::default().update(&scene, None);
    assert_eq!(mesh.vertices[0].position, [-0.5, -1., -1.]);
    assert_eq!(mesh.vertices[1].position, [1.5, -1., -1.]);
}

#[test]
fn inverse_and_curve_map_zeroes_including_empty_parts_and_survive_project_io() {
    let mut h = transforms::cube();
    let g = &mut h.studio.graph;
    g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, None);
    let a = attribute(g, join, Vertex, &[(0, 0.5), (1, 1.)]);
    let inverse = g.add(Kind::InvertAttribute, Some(a));
    let result = g.evaluated_attribute(inverse).unwrap();
    assert_eq!(result.parts.len(), 2);
    assert_eq!(result.count(), 15);
    let curve = Curve {
        points: vec![
            Point::new(0., 0.5),
            Point::new(0.5, 0.75),
            Point::new(1., 0.25),
        ],
        factor: 0.5,
    };
    let remap = g.add(Kind::RemapAttribute(curve), Some(inverse));
    let result = g.evaluated_attribute(remap).unwrap().into_owned();
    assert_eq!(result.count(), 16);
    let scene = g.evaluate_node(join);
    let part = &result.parts[&scene.parts[1].key];
    assert_eq!([0, 1, 2].map(|i| part.value(i)), [0.625, 0.25, 0.625]);
    assert_eq!(result.parts[&scene.parts[0].key].value(0), 0.625);
    let copy = g.duplicate(&[inverse, remap])[1];
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("remap.uv");
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    assert_eq!(*h.studio.graph.evaluated_attribute(copy).unwrap(), result);
}

#[test]
fn clamped_points_avoid_overshoot_and_vector_handles_are_linear() {
    let mut curve = Curve::default();
    for i in 0..=100 {
        let v = i as f32 / 100.;
        assert_eq!(curve.apply(v), v);
    }
    curve.points.insert(1, Point::new(0.5, 0.75));
    assert!(curve.valid());
    assert!(curve.sample(0.25) > 0.375);
    curve.points[1].handle = Handle::Vector;
    assert_eq!(curve.sample(0.25), 0.375);
    curve.points[1].handle = Handle::Clamped;
    curve.points[2].y = 0.25;
    for i in 0..=100 {
        assert!(curve.sample(i as f32 / 100.) <= 0.75);
    }
    curve.factor = 0.;
    assert_eq!(curve.apply(0.75), 0.75);
    curve.points[1].x = 0.;
    assert!(!curve.valid());
}

#[test]
fn edit_a_math_number_swap_it_then_add_drag_and_delete_a_curve_point() {
    let mut h = transforms::cube();
    let a = h.add("Vertex Attribute");
    let math = h.add("Attribute Math");
    h.frame(vec![
        Event::PointerMoved(pos2(1280., h.label("Value B").y)),
        Event::Paste("1/4".into()),
    ]);
    h.click(h.label("Swap A and B"));
    h.label("Value A");
    let node = h.studio.graph.get(math).unwrap();
    assert_eq!(node.inputs, [None, Some(a)]);
    assert_eq!(
        node.kind,
        Kind::AttributeMath(MathSettings {
            operation: MathOperation::Add,
            values: [0.25, 0.]
        })
    );
    let inv = h.add("Invert Attribute");
    let remap = h.add("Remap Attribute");
    assert_eq!(h.studio.graph.get(remap).unwrap().inputs, [Some(inv)]);
    h.frame(vec![]);
    let rect = h.rect(("remap curve", remap)).shrink(10.);
    let curve = |h: &Harness| match &h.studio.graph.get(remap).unwrap().kind {
        Kind::RemapAttribute(c) => c.clone(),
        _ => panic!(),
    };
    h.click(rect.center());
    assert_eq!(curve(&h).points.len(), 3);
    h.drag(
        PointerButton::Primary,
        rect.center(),
        rect.center() - vec2(0., rect.height() * 0.25),
    );
    assert!((curve(&h).points[1].y - 0.75).abs() < 0.005);
    h.click(h.label("Vector"));
    assert_eq!(curve(&h).points[1].handle, Handle::Vector);
    h.frame(vec![Event::PointerMoved(rect.center())]);
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(curve(&h), Curve::default());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(curve(&h).points.len(), 3);
    h.click(h.label("Reset"));
    assert_eq!(curve(&h), Curve::default());
}
