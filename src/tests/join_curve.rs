use super::{join_attributes::values, splines::curve_field, *};
use crate::geometry::splines::{
    CurveDomain::{Point, Spline},
    SplineType,
};

#[test]
fn editor_adds_curve_join_and_exposes_and_disconnects_its_fields() {
    let mut h = transforms::cube();
    let g = &mut h.studio.graph;
    let a = g.add(Kind::spline(SplineType::Bezier), None);
    let b = g.add(Kind::spline(SplineType::Nurbs), None);
    let points = curve_field(g, a, Point, 0.3);
    let splines = curve_field(g, b, Spline, 0.7);
    h.studio.selected = vec![a, b];
    h.frame(vec![]);
    let original = h.studio.graph.clone();
    h.tab_search(h.rect("canvas").center(), "jc");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.editor.placing());
    assert_eq!(
        h.studio.graph.get(h.studio.selected[0]).unwrap().kind,
        Kind::JoinCurve
    );
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(original, h.studio.graph);
    let join = h.add("Join Curve");
    for (id, x, y) in [
        (a, 0., 0.),
        (b, 215., 0.),
        (points, 0., 110.),
        (splines, 215., 110.),
        (join, 110., 250.),
    ] {
        h.studio.graph.get_mut(id).unwrap().position = [x, y];
    }
    h.studio.editor.reset_view();
    h.frame(vec![]); // Fit the moved nodes before reading the widget rectangles.
    h.frame(vec![]);
    h.label("Joined curves");
    let r = h.node(join);
    let third = vec2(r.width() / 3., 0.);
    for id in [points, splines] {
        h.drag(
            PointerButton::Primary,
            h.node(id).center_bottom(),
            r.right_top() - third,
        );
    }
    assert_eq!(
        h.studio.graph.get(join).unwrap().attributes,
        [points, splines]
    );
    let output = r.right_bottom() - third;
    h.drag(PointerButton::Secondary, output, output);
    h.label("Density · Point");
    h.click(h.label("Density · Spline"));
    let pin = h.studio.graph.get(join).unwrap().outputs[0].id;
    h.click(h.node(join).center_bottom());
    assert_eq!(h.studio.objects.preview_output, Some(pin));
    assert_eq!(values(&h.studio.graph, pin), [0., 0.7]);
    h.key(Key::Escape, Modifiers::NONE);
    let input = r.left_top() + third;
    h.drag(PointerButton::Secondary, input, input);
    h.label("Disconnect curve");
    h.click(h.label("NURBS"));
    assert_eq!(values(&h.studio.graph, pin), [0.]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(values(&h.studio.graph, pin), [0., 0.7]);
    h.studio.graph.validate().unwrap();
}

#[test]
fn joins_visible_curves_in_position_order_with_live_materials_and_transforms() {
    let mut g = Graph::empty();
    let empty = g.add(Kind::JoinCurve, None);
    assert_eq!(g.get(empty).unwrap().input_socket_count(), 2);
    assert!(g.evaluate_node(empty).parts.is_empty());
    g.get_mut(empty).unwrap().visible = false;
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let mut roots = vec![];
    for (i, ty) in SplineType::ALL.into_iter().enumerate() {
        let primitive = g.add(Kind::spline(ty), None);
        let moved = g.add(
            Kind::Transform(Transform {
                translation: [i as f32, 0., 0.],
                ..Default::default()
            }),
            Some(primitive),
        );
        let root = g.add(
            Kind::Material(Material {
                color: [30 * i as u8, 160, 220],
                metallic: 0.2 * i as f32,
                ..Default::default()
            }),
            Some(moved),
        );
        g.get_mut(root).unwrap().position[0] = -(i as f32) * 200.;
        roots.push(root);
    }
    roots.reverse();
    let join = g.add(Kind::JoinCurve, None);
    let node = g.get(join).unwrap();
    assert!(node.group_input() && node.attribute_group(1) && node.attribute_output());
    assert_eq!(node.input_socket_count(), 2);
    assert_eq!(
        node.inputs.iter().flatten().copied().collect::<Vec<_>>(),
        roots
    );
    assert!(g.is_curve(join) && g.get(cube).unwrap().visible);
    assert!(!g.connect(cube, join, 0));
    assert!(!g.connect(roots[0], join, 0));
    assert!(!g.connect(join, join, 0));
    let scene = g.evaluate_node(join);
    assert_eq!(scene.parts.len(), roots.len());
    for (i, (&root, part)) in roots.iter().zip(&scene.parts).enumerate() {
        let source = &g.evaluate_node(root).parts[0];
        assert!(!g.get(root).unwrap().visible);
        assert_eq!(part.owner, join);
        assert_eq!(part.key.slots, [i]);
        assert_eq!(part.model, source.model);
        assert_eq!(part.material, source.material);
        assert_eq!(part.spline, source.spline);
    }
    let Kind::Material(m) = &mut g.get_mut(roots[0]).unwrap().kind else {
        unreachable!()
    };
    m.color = [178, 45, 70];
    assert_eq!(g.evaluate_node(join).parts[0].material.color, [178, 45, 70]);
    for i in 0..roots.len() {
        g.disconnect(join, i);
    }
    assert!(g.evaluate_node(join).parts.is_empty());
    assert_eq!(g.get(join).unwrap().input_socket_count(), 2);
    assert!(g.connect(roots[1], join, 0));
    g.validate().unwrap();
}

#[test]
fn merges_by_curve_domain_and_rebinds_only_compatible_outputs() {
    let mut g = Graph::empty();
    let a = g.add(Kind::spline(SplineType::Bezier), None);
    let middle = g.add(Kind::spline(SplineType::BSpline), None);
    let b = g.add(Kind::spline(SplineType::Nurbs), None);
    let pa = curve_field(&mut g, a, Point, 0.25);
    let pb = curve_field(&mut g, b, Point, 0.75);
    let sa = curve_field(&mut g, a, Spline, 0.4);
    let sb = curve_field(&mut g, b, Spline, 0.8);
    let join = g.add(Kind::JoinCurve, None);
    for id in [pb, sa, pa, sb] {
        assert!(g.connect(id, join, 1));
    }
    assert_eq!(g.attribute_members(join), [pb, sa]);
    let points = g.expose(join, pb).unwrap();
    let splines = g.expose(join, sa).unwrap();
    assert_ne!(points, splines);
    assert_eq!(g.field_label(points), "Density · Point");
    assert_eq!(g.field_label(splines), "Density · Spline");
    assert_eq!(values(&g, points), [0.25, 0., 0.75]);
    assert_eq!(values(&g, splines), [0.4, 0., 0.8]);
    assert_eq!(g.evaluated_attribute(splines).unwrap().count(), 10);
    g.disconnect(join, 1);
    assert_eq!(values(&g, points), [0.25, 0.75]);
    assert!(g.connect(middle, join, 0));
    g.remove(&[pb]);
    assert_eq!(g.expose(join, pa), Some(points));
    assert_eq!(values(&g, points), [0.25, 0., 0.]);
    g.remove(&[pa]);
    assert!(g.evaluated_attribute(points).is_err());
    assert_eq!(values(&g, splines), [0.4, 0., 0.8]);
    assert_eq!(g.field_label(points), "Density · Point");
    let new = curve_field(&mut g, middle, Point, 0.5);
    assert!(g.connect(new, join, 1));
    assert_eq!(g.expose(join, new), Some(points));
    assert_eq!(values(&g, points), [0., 0.5, 0.]);
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let v = g.add(Kind::attribute(Element::Vertex), Some(mesh));
    let meshes = g.add(Kind::JoinMesh, None);
    assert!(!g.connect(v, join, 1));
    assert!(!g.connect(meshes, join, 1));
    assert!(!g.connect(points, meshes, 1));
    assert!(!g.connect(join, meshes, 1));
    assert!(!g.connect(points, join, 1));
    g.validate().unwrap();
    g.get_mut(join).unwrap().attributes.push(v);
    assert!(g.validate().is_err());
}

#[test]
fn legacy_baked_outputs_recover_domains_before_joining() {
    let mut g = Graph::empty();
    let source = g.add(Kind::spline(SplineType::Polyline), None);
    curve_field(&mut g, source, Point, 0.5);
    curve_field(&mut g, source, Spline, 0.9);
    let baked = g.bake_curve(&[source]).unwrap();
    for member in g.attribute_members(baked) {
        g.expose(baked, member).unwrap();
    }
    // Older projects saved the curve domain on the baked field alone.
    for output in &mut g.get_mut(baked).unwrap().outputs {
        output.curve_domain = None;
    }
    let mut g: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    g.validate().unwrap();
    g.normalize_after_load();
    let join = g.add(Kind::JoinCurve, None);
    let pins = g.get(baked).unwrap().outputs.clone();
    for pin in &pins {
        assert!(g.connect(pin.id, join, 1));
    }
    assert_eq!(g.attribute_members(join).len(), 2);
    for (pin, (domain, weight)) in pins.iter().zip([(Point, 0.5), (Spline, 0.9)]) {
        let out = g.expose(join, pin.id).unwrap();
        assert_eq!(g.curve_field_domain(out), Some(domain));
        assert_eq!(values(&g, out), [weight]);
    }
}

#[test]
fn nested_groups_baked_fields_and_named_pins_survive_save_duplicate_and_bake() {
    let mut g = Graph::empty();
    let a = g.add(Kind::spline(SplineType::Bezier), None);
    let p = curve_field(&mut g, a, Point, 0.2);
    let s = curve_field(&mut g, a, Spline, 0.6);
    let inner = g.add(Kind::JoinCurve, None);
    assert!(g.connect(p, inner, 1) && g.connect(s, inner, 1));
    let b = g.add(Kind::spline(SplineType::Nurbs), None);
    curve_field(&mut g, b, Point, 0.8);
    curve_field(&mut g, b, Spline, 0.4);
    let baked = g.bake_curve(&[b]).unwrap();
    let join = g.add(Kind::JoinCurve, None);
    assert!(g.connect(inner, join, 1) && g.connect(baked, join, 1));
    let points = g.expose(join, p).unwrap();
    let splines = g.expose(join, s).unwrap();
    assert_eq!(values(&g, points), [0.2, 0.8]);
    assert_eq!(values(&g, splines), [0.6, 0.4]);
    let outer = g.add(Kind::JoinCurve, None);
    assert!(g.connect(points, outer, 1) && g.connect(splines, outer, 1));
    let pin = g.expose(outer, splines).unwrap();
    assert_eq!(g.field_label(pin), "Density · Spline");
    assert!(!g.connect(outer, inner, 1));
    let transform = g.add(
        Kind::Transform(Transform {
            translation: [1., 0., 0.],
            ..Default::default()
        }),
        Some(outer),
    );
    assert!(g.connect(pin, transform, 1));
    assert!(
        g.evaluate_node(transform)
            .parts
            .iter()
            .all(|p| p.deformations.len() == 1)
    );
    let file = tempfile::tempdir().unwrap();
    let path = file.path().join("joined-curves.uv");
    let mut studio = Studio {
        graph: g,
        ..Default::default()
    };
    studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    let g = &mut loaded.graph;
    assert_eq!(&studio.graph, g);
    assert_eq!(values(g, pin), [0.6, 0.4]);
    let copy = g.duplicate(&[transform, outer, join, inner, a, p, s, baked]);
    let copy_pin = g.get(copy[0]).unwrap().inputs[1].unwrap();
    assert_ne!(copy_pin, pin);
    assert_eq!(values(g, copy_pin), [0.6, 0.4]);
    let result = g.bake_curve(&[transform]).unwrap();
    assert_eq!(g.get(result).unwrap().input_socket_count(), 0);
    assert_eq!(g.get(result).unwrap().baked.len(), 2);
    for member in g.attribute_members(result) {
        let out = g.expose(result, member).unwrap();
        let expected = if g.curve_field_domain(out) == Some(Spline) {
            [0.6, 0.4]
        } else {
            [0.2, 0.8]
        };
        assert_eq!(values(g, out), expected);
    }
    g.validate().unwrap();
}
