use super::*;
use crate::{
    graph::{AttributeType, MathOperation},
    viewport::MeshCache,
};
use Element::{Edge, Face, Vertex};

#[test]
fn batched_curve_values_match_individual_samples_across_intervals() {
    use crate::curve::{Curve, Handle, Point};
    for handle in [Handle::Auto, Handle::Clamped, Handle::Vector] {
        let mut curve = Curve {
            points: vec![
                Point::new(0., 0.1),
                Point::new(0.3, 0.8),
                Point::new(0.6, 0.2),
                Point::new(1., 1.),
            ],
            factor: 0.75,
        };
        curve.points[1].handle = handle;
        let mut inputs = [0., 0.6, 0.75, 0.75, 1., 0.3, 0.5, 0.3, 0.2, 1.5, -0.5];
        let expected = inputs.map(|v| curve.apply(v));
        curve.apply_slice(&mut inputs);
        assert_eq!(inputs, expected);
    }
}

pub(super) fn attribute(
    g: &mut Graph,
    mesh_id: NodeId,
    domain: Element,
    values: &[(u32, f32)],
) -> NodeId {
    let scene = g.evaluate_node(mesh_id);
    let mesh = MeshCache::default().update(&scene, None);
    let mut data = Attribute {
        domain,
        data_type: if values.iter().all(|(_, v)| *v == 1.) {
            AttributeType::Boolean
        } else {
            AttributeType::Float
        },
        ..Default::default()
    };
    let key = scene.parts.last().unwrap().key.clone();
    data.write(
        &scene,
        &mesh,
        mesh_id,
        [(key, values.iter().copied().collect())].into(),
    );
    g.add(Kind::Attribute(data), Some(mesh_id))
}

#[test]
fn conversions_use_only_incident_elements_in_the_same_join_part() {
    let mut g = Graph::empty();
    g.add(Kind::Source(Primitive::CUBE), None);
    g.add(Kind::Source(Primitive::CUBE), None);
    let join = g.add(Kind::JoinMesh, None);
    let key = g.evaluate_node(join).parts[1].key.clone();
    for (from, to, indices, weight) in [
        (Vertex, Edge, vec![0, 1, 2], 0.5),
        (Vertex, Face, vec![0, 2, 4], 0.25),
        (Edge, Vertex, vec![0, 1], 1. / 3.),
        (Edge, Face, vec![0, 2], 0.25),
        (Face, Vertex, vec![0, 1, 2, 3], 1. / 3.),
        (Face, Edge, vec![0, 1, 3, 5], 0.5),
        (Edge, Edge, vec![0], 1.),
    ] {
        let input = attribute(&mut g, join, from, &[(0, 1.)]);
        let convert = g.add(Kind::ConvertAttribute(to), Some(input));
        assert_eq!(g.attribute_mesh(convert), Some(join));
        assert_eq!(g.attribute_domain(convert), Some(to));
        let result = g.evaluated_attribute(convert).unwrap();
        assert_eq!(result.data_type, AttributeType::Float);
        assert_eq!(result.domain, to);
        assert_eq!(result.parts.len(), 1);
        assert_eq!(result.parts[&key].elements.as_ref(), indices);
        for (_, v) in result.parts[&key].entries() {
            assert!((v - weight).abs() < 1e-6);
        }
        assert_eq!(
            g.attribute(input).unwrap().data_type,
            AttributeType::Boolean
        );
    }
}

#[test]
fn all_math_operations_are_ordered_clamped_and_treat_absences_as_zero() {
    use MathOperation::*;
    for domain in Element::ALL {
        let mut g = Graph::empty();
        let cube = g.add(Kind::Source(Primitive::CUBE), None);
        let a = attribute(&mut g, cube, domain, &[(0, 0.25), (1, 0.75), (2, 1.)]);
        let b = attribute(&mut g, cube, domain, &[(0, 0.5), (1, 0.5), (3, 0.5)]);
        let math = g.add(Kind::AttributeMath(Add.into()), Some(a));
        assert_eq!(g.evaluated_attribute(math).unwrap().count(), 3);
        assert!(!g.connect(cube, math, 1));
        assert!(g.connect(b, math, 1));
        for (operation, expected) in [
            (Add, [0.75, 1., 1., 0.5, 0.]),
            (Subtract, [0., 0.25, 1., 0., 0.]),
            (Multiply, [0.125, 0.375, 0., 0., 0.]),
            (Divide, [0.5, 1., 0., 0., 0.]),
            (Minimum, [0.25, 0.5, 0., 0., 0.]),
            (Maximum, [0.5, 0.75, 1., 0.5, 0.]),
        ] {
            g.get_mut(math).unwrap().kind = Kind::AttributeMath(operation.into());
            let result = g.evaluated_attribute(math).unwrap();
            assert_eq!(result.domain, domain);
            assert_eq!(result.data_type, AttributeType::Float);
            let part = result.parts.values().next().unwrap();
            assert_eq!(
                [0, 1, 2, 3, 4].map(|i| part.value(i)),
                expected,
                "{operation:?}"
            );
        }
        assert!(g.connect(a, math, 1));
        g.get_mut(math).unwrap().kind = Kind::AttributeMath(Multiply.into());
        g.validate().unwrap();
        let squared = g.evaluated_attribute(math).unwrap();
        assert_eq!(squared.parts.values().next().unwrap().value(0), 0.0625);
    }
}

#[test]
fn mismatches_disable_math_and_its_transform_until_fixed() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let a = attribute(&mut g, cube, Vertex, &[(0, 1.)]);
    let b = attribute(&mut g, cube, Edge, &[(0, 1.)]);
    let c = attribute(&mut g, other, Vertex, &[(0, 1.)]);
    let math = g.add(Kind::AttributeMath(MathOperation::Multiply.into()), Some(a));
    let out = g.add(
        Kind::Transform(Transform {
            translation: [3., 0., 0.],
            ..Default::default()
        }),
        Some(math),
    );
    assert_eq!(g.get(out).unwrap().inputs, [Some(cube), Some(math)]);
    assert!(g.connect(c, math, 1));
    assert!(
        g.evaluated_attribute(math)
            .unwrap_err()
            .contains("same mesh")
    );
    assert!(g.connect(b, math, 1));
    assert!(
        g.evaluated_attribute(math)
            .unwrap_err()
            .contains("Convert Attribute")
    );
    assert!(g.evaluate_node(out).parts[0].deformations.is_empty());
    let convert = g.add(Kind::ConvertAttribute(Vertex), Some(b));
    assert!(g.connect(convert, math, 1));
    assert!(!g.connect(math, convert, 0));
    let scene = g.evaluate_node(out);
    let mesh = MeshCache::default().update(&scene, None);
    assert!(
        glam::Vec3::from(mesh.vertices[0].position).abs_diff_eq(glam::vec3(0., -1., -1.), 1e-6)
    );
    assert_eq!(mesh.vertices[1].position, [1., -1., -1.]);
}

#[test]
fn shared_filter_branches_survive_save_load_transform_and_duplication() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let input = attribute(g, cube, Vertex, &[(0, 1.)]);
    let convert = g.add(Kind::ConvertAttribute(Face), Some(input));
    let smooth = g.add(Kind::SmoothAttribute(Default::default()), Some(convert));
    let math = g.add(
        Kind::AttributeMath(MathOperation::Subtract.into()),
        Some(convert),
    );
    assert!(g.connect(smooth, math, 1));
    let result = g.evaluated_attribute(math).unwrap().into_owned();
    assert_eq!(result.count(), 3);
    for (_, v) in result.parts.values().next().unwrap().entries() {
        assert!((v - 0.05).abs() < 1e-6);
    }
    let dir = tempfile::tempdir().unwrap();
    let weights = dir.path().join("filtered.json");
    let file = dir.path().join("filters.uv");
    let save = g.add(Kind::save(Face), Some(math));
    let load = g.add(Kind::load(Face), Some(cube));
    assert_eq!(g.save_attribute(save, &weights).unwrap(), 3);
    assert_eq!(g.load_attribute(load, &weights).unwrap(), 3);
    assert_eq!(g.attribute(load), Some(&result));
    let copies = g.duplicate(&[convert, smooth, math]);
    assert_eq!(
        g.get(copies[2]).unwrap().inputs,
        [Some(copies[0]), Some(copies[1])]
    );
    assert_eq!(*g.evaluated_attribute(copies[2]).unwrap(), result);
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    let g = &mut h.studio.graph;
    assert_eq!(*g.evaluated_attribute(math).unwrap(), result);
    g.remove(&[smooth]);
    assert_eq!(g.get(math).unwrap().inputs, [Some(convert); 2]);
    assert_eq!(g.evaluated_attribute(math).unwrap().count(), 0);
    g.validate().unwrap();
}

#[test]
fn menu_and_properties_wire_in_selection_order_and_swap_with_undo() {
    let mut h = transforms::cube();
    let a = h.add("Vertex Attribute");
    let b = h.add("Convert Attribute");
    h.label("Preview");
    let at = pos2(1280., h.label("Target domain").y);
    h.click(at);
    h.click(h.label("Face"));
    assert_eq!(h.studio.graph.attribute_domain(b), Some(Face));
    h.frame(vec![Event::PointerMoved(at), Event::Paste("edge".into())]);
    assert_eq!(h.studio.graph.attribute_domain(b), Some(Edge));
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(h.studio.graph.attribute_domain(b), Some(Vertex));
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(h.node(a).center());
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(h.studio.selected, [b, a]);
    let math = h.add("Attribute Math");
    assert!(h.node(math).top() > h.node(b).bottom());
    assert_eq!(h.studio.graph.get(math).unwrap().inputs, [Some(b), Some(a)]);
    h.click(pos2(1280., h.label("Operation").y));
    h.click(h.label("Divide"));
    assert_eq!(
        h.studio.graph.get(math).unwrap().kind,
        Kind::AttributeMath(MathOperation::Divide.into())
    );
    h.click(h.label("Swap A and B"));
    assert_eq!(h.studio.graph.get(math).unwrap().inputs, [Some(a), Some(b)]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(math).unwrap().inputs, [Some(b), Some(a)]);
    let rect = h.node(math);
    let port = rect.left_top() + vec2(rect.width() * 2. / 3., 0.);
    h.drag(PointerButton::Secondary, port, port);
    assert_eq!(h.studio.graph.get(math).unwrap().inputs, [Some(b), None]);
    h.label("Value B");
    h.drag(PointerButton::Primary, h.node(a).center_bottom(), port);
    assert_eq!(h.studio.graph.get(math).unwrap().inputs, [Some(b), Some(a)]);
}

#[test]
fn inserting_transform_after_math_never_rewires_a_source_into_a_cycle() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let material = g.add(Kind::Material(Default::default()), Some(cube));
    let a = attribute(&mut g, cube, Vertex, &[(0, 1.)]);
    let b = attribute(&mut g, material, Vertex, &[(0, 0.5)]);
    let math = g.add(Kind::AttributeMath(MathOperation::Multiply.into()), Some(a));
    assert!(g.connect(b, math, 1));
    let output = g.add(Kind::Transform(Default::default()), Some(math));
    g.validate().unwrap();
    assert_eq!(g.get(material).unwrap().inputs, [Some(cube)]);
    assert_eq!(g.get(output).unwrap().inputs, [Some(cube), Some(math)]);
    assert_eq!(
        g.evaluated_attribute(math)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .value(0),
        0.5
    );
}

#[test]
fn filter_cache_tracks_paint_edits_connections_numbers_and_undo() {
    use std::sync::Arc;
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let a = attribute(&mut g, cube, Vertex, &[(0, 0.25), (1, 0.5)]);
    let b = attribute(&mut g, cube, Vertex, &[(0, 0.125)]);
    let math = g.add(Kind::AttributeMath(MathOperation::Add.into()), Some(a));
    let invert = g.add(Kind::InvertAttribute, Some(math));
    let output = |g: &Graph| {
        g.evaluated_attribute(invert)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .values
            .clone()
    };
    let saved = g.clone();
    let original = output(&g);
    assert_eq!(original[0], 0.75);
    assert_eq!(saved, g);
    g.get_mut(a).unwrap().position[1] += 42.;
    assert!(Arc::ptr_eq(&original, &output(&g)));
    let scene = g.evaluate_node(cube);
    let mesh = MeshCache::default().update(&scene, None);
    let key = scene.parts[0].key.clone();
    g.attribute_mut(a).unwrap().write(
        &scene,
        &mesh,
        cube,
        [(key, [(0, 0.5), (1, 0.)].into())].into(),
    );
    let painted = output(&g);
    assert_eq!(&painted[..2], &[0.5, 1.]);
    let Kind::AttributeMath(settings) = &mut g.get_mut(math).unwrap().kind else {
        unreachable!()
    };
    settings.values[1] = 0.25;
    assert_eq!(output(&g)[0], 0.25);
    assert!(g.connect(b, math, 1));
    assert_eq!(output(&g)[0], 0.375);
    g.disconnect(math, 1);
    assert_eq!(output(&g)[0], 0.25);
    g.clone_from(&saved);
    assert_eq!(output(&g), original);
    g.remove(&[a]);
    assert!(matches!(
        g.filter_output(invert),
        Ok(crate::graph::FilterOutput::Constant(1.))
    ));
}

#[test]
fn weight_preview_shares_topology_until_a_face_needs_split_corners() {
    use std::sync::Arc;
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let scene = g.evaluate_node(cube);
    let mut cache = MeshCache::default();
    let mesh = cache.update(&scene, None);
    for domain in [Vertex, Edge, Face] {
        let attr = attribute(&mut g, cube, domain, &[(0, 0.5)]);
        let preview = cache.preview(&scene, mesh.clone(), g.attribute(attr).unwrap(), true);
        assert!(Arc::ptr_eq(&mesh.edges, &preview.edges));
        assert_eq!(Arc::ptr_eq(&mesh.indices, &preview.indices), domain != Face);
        assert!(mesh.indices.iter().all(|i| *i < 8));
        if domain == Face {
            assert!(preview.indices[..6].iter().all(|i| *i >= 8));
        }
    }
}
