use super::*;
use crate::{
    geometry::splines::{ControlEdit, CurveDomain, Spline},
    graph::Node,
    tests::splines::curve_field,
    viewport::ranges,
};
use glam::Vec3;

fn tint(color: [u8; 3]) -> Material {
    Material {
        color,
        metallic: 0.6,
        roughness: 0.26,
        smooth: false,
    }
}

fn pin(g: &mut Graph, id: NodeId, label: &str) -> NodeId {
    let fields = g.attribute_members(id);
    let member = fields
        .iter()
        .find(|&&i| g.field_label(i) == label)
        .unwrap_or_else(|| {
            panic!(
                "missing {label} in {:?}",
                fields.iter().map(|&f| g.field_label(f)).collect::<Vec<_>>()
            )
        });
    g.expose(id, *member).unwrap()
}

fn roundtrip(g: &Graph) -> Graph {
    g.validate().unwrap();
    let mut copy: Graph = serde_json::from_slice(&serde_json::to_vec(g).unwrap()).unwrap();
    copy.validate().unwrap();
    copy.normalize_after_load();
    assert_eq!(&copy, g);
    copy
}

#[test]
fn materials_and_all_mesh_domains_survive_bake_rebake_and_source_removal() {
    let mut g = Graph::empty();
    let [a, b] = [tint([230, 130, 38]), tint([25, 167, 229])];
    let left = g.add(Kind::Source(Primitive::CUBE), None);
    let right = g.add(Kind::Source(Primitive::CUBE), None);
    let va = filters::attribute(&mut g, left, Element::Vertex, &[(2, 0.25)]);
    let vb = filters::attribute(&mut g, right, Element::Vertex, &[(3, 0.75)]);
    let edge = filters::attribute(&mut g, right, Element::Edge, &[(1, 0.42)]);
    let face = filters::attribute(&mut g, left, Element::Face, &[(4, 1.)]);
    for id in [va, vb, edge, face] {
        g.get_mut(id).unwrap().attribute_name = "Mask".into();
    }
    let l = g.add(Kind::Material(a), Some(left));
    let r = g.add(Kind::Material(b), Some(right));
    let mirror = g.add(
        Kind::Transform(Transform {
            scale: [-1., 1., 1.],
            ..Default::default()
        }),
        Some(r),
    );
    let scene = g.evaluate_node(mirror);
    let display = MeshCache::default().update(&scene, None);
    let mut expected = ranges(&scene)
        .next()
        .unwrap()
        .edge_vertices(&display, 1)
        .map(|v| v as u32 + 8);
    expected.sort();
    let original = g.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
    let baked = g.bake_mesh(&[l, mirror]).unwrap();
    g.remove(&original);
    let mut g = roundtrip(&g);
    let second = g.bake_mesh(&[baked]).unwrap();
    g.remove(&[baked]);
    let mesh = data(&g, second);
    assert_eq!(mesh.material, a);
    assert_eq!(mesh.ranges.len(), 1);
    assert_eq!(mesh.ranges[0].material, b);
    let scene = g.evaluate_node(second);
    let display = MeshCache::default().update(&scene, None);
    assert_eq!(display.vertices[3].material_part, 0);
    assert_eq!(display.vertices[10].material_part, 1);
    assert_eq!(display.vertices[10].part, 0);
    let key = scene.parts[0].key.clone();
    assert_eq!(g.attribute_members(second).len(), 3);
    let v = pin(&mut g, second, "Mask · Vertex");
    let e = pin(&mut g, second, "Mask · Edge");
    let f = pin(&mut g, second, "Mask · Face");
    let vdata = g.evaluated_attribute(v).unwrap();
    assert_eq!(vdata.parts[&key].value(2), 0.25);
    assert_eq!(vdata.parts[&key].value(11), 0.75);
    let edata = g.evaluated_attribute(e).unwrap();
    let i = edata.parts[&key].elements[0];
    assert_eq!(edata.parts[&key].value(i), 0.42);
    let mut pair = data(&g, second).geometry.topology.edges[i as usize];
    pair.sort();
    assert_eq!(pair, expected);
    assert_eq!(g.evaluated_attribute(f).unwrap().parts[&key].value(4), 1.);
    let sub = g.add(Kind::Subdivision(Default::default()), Some(second));
    assert!(g.connect(second, sub, 1));
    let v = pin(&mut g, sub, "Mask · Vertex");
    assert!(g.evaluated_attribute(v).unwrap().count() > 2);
    // Subdivision appends new vertices to the shared buffer. Check the
    // inherited material on every corner, including the new edge midpoints.
    let subdivided = g.bake_mesh(&[sub]).unwrap();
    let result = data(&g, subdivided);
    for (i, face) in result.geometry.topology.faces.iter().enumerate() {
        for &v in face {
            let m = result
                .ranges
                .iter()
                .rev()
                .find(|r| r.start <= v)
                .map_or(result.material, |r| r.material);
            assert_eq!(m, if i < 24 { a } else { b });
        }
    }
    roundtrip(&g);
}

#[test]
fn grouped_and_unwired_attributes_follow_topology_before_baking() {
    let mut g = Graph::empty();
    let first = g.add(Kind::Source(Primitive::CUBE), None);
    let second = g.add(Kind::Source(Primitive::CUBE), None);
    let f = filters::attribute(&mut g, first, Element::Face, &[(0, 0.7)]);
    let v = filters::attribute(&mut g, second, Element::Vertex, &[(1, 0.6)]);
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(f, join, 1));
    let sub = g.add(Kind::Subdivision(Default::default()), Some(join));
    assert!(g.connect(join, sub, 1));
    let baked = g.bake_mesh(&[first, v, join, sub]).unwrap();
    assert_eq!(g.attribute_members(baked).len(), 2);
    let f = pin(&mut g, baked, "Face Attribute · Face");
    let v = pin(&mut g, baked, "Vertex Attribute · Vertex");
    assert_eq!(g.evaluated_attribute(f).unwrap().count(), 4);
    assert!(g.evaluated_attribute(v).unwrap().count() > 1);
    let copy = g.duplicate(&[baked])[0];
    g.remove(&[baked]);
    let g = roundtrip(&g);
    for o in &g.get(copy).unwrap().outputs {
        let field = g.evaluated_attribute(o.id).unwrap();
        assert!(field.count() > 0 && field.parts.keys().all(|k| k.source == copy));
    }
}

#[test]
fn partially_wired_join_and_unwired_multilevel_subdivision_keep_all_face_values() {
    let mut g = Graph::empty();
    let a = g.add(Kind::Source(Primitive::CUBE), None);
    let b = g.add(Kind::Source(Primitive::CUBE), None);
    let left = filters::attribute(&mut g, a, Element::Face, &[(0, 0.25)]);
    let right = filters::attribute(&mut g, b, Element::Face, &[(1, 0.75)]);
    for id in [left, right] {
        g.get_mut(id).unwrap().attribute_name = "Region".into();
    }
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(left, join, 1));
    let sub = g.add(
        Kind::Subdivision(crate::modeling::Subdivision {
            levels: 2,
            ..Default::default()
        }),
        Some(join),
    );
    assert!(g.get(sub).unwrap().attributes.is_empty());
    let baked = g.bake_mesh(&[sub]).unwrap();
    let pin = pin(&mut g, baked, "Region · Face");
    let attr = g.evaluated_attribute(pin).unwrap();
    let values = attr.parts.values().next().unwrap();
    assert_eq!(values.elements.len(), 32);
    assert_eq!(values.value(15), 0.25);
    assert_eq!(values.value(96 + 16), 0.75);
    roundtrip(&g);
}

#[test]
fn mixed_splines_keep_basis_parameters_materials_and_both_domains() {
    let mut g = Graph::empty();
    let mut roots = vec![];
    for (i, t) in SplineType::ALL.into_iter().enumerate() {
        let mut s = Spline::new(t);
        s.cyclic = i % 2 == 0;
        s.resolution = 11 + i as u32;
        s.degree = 2;
        let id = g.add(Kind::Spline(Arc::new(s)), None);
        let point = curve_field(&mut g, id, CurveDomain::Point, 0.25);
        curve_field(&mut g, id, CurveDomain::Spline, 0.8);
        let edit = g.add(translate(1.), Some(point));
        let tr = g.add(
            Kind::Transform(Transform {
                translation: [2., 1., 3.],
                rotation: [30., 20., 10.],
                scale: [1.2, 0.8, 1.3],
                ..Default::default()
            }),
            Some(edit),
        );
        roots.push(g.add(Kind::Material(tint([20 + i as u8 * 50, 160, 50])), Some(tr)));
    }
    let old = g.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
    let group = g.add_from_selection(Kind::Curve(Default::default()), &roots[..2]);
    let selection = [group, roots[2], roots[3]];
    let input = selection
        .iter()
        .flat_map(|&id| g.evaluate_node(id).parts)
        .collect::<Vec<_>>();
    let empty = g.add(Kind::Curve(Default::default()), None);
    assert_eq!(g.get(empty).unwrap().input_socket_count(), 0);
    assert!(!g.connect(group, empty, 0));
    let baked = g.bake_curve(&[empty, group, roots[2], roots[3]]).unwrap();
    assert_eq!(baked, empty);
    g.remove(&old);
    g.remove(&[group]);
    let mut g = roundtrip(&g);
    let output = g.evaluate_node(baked);
    assert_eq!(output.parts.len(), 4);
    assert_eq!(g.get(baked).unwrap().input_socket_count(), 0);
    for (part, source) in output.parts.iter().zip(input) {
        let s = part.spline.as_ref().unwrap();
        let original = source.spline.as_ref().unwrap();
        assert_eq!(
            (s.kind, s.degree, s.resolution, s.cyclic),
            (
                original.kind,
                original.degree,
                original.resolution,
                original.cyclic
            )
        );
        assert_eq!(part.material, source.material);
        assert_eq!(part.model, Mat4::IDENTITY);
        let mut pts = original.points.clone();
        for d in &source.deformations {
            d.apply(&mut pts, |p| &mut p.position);
        }
        for (old, new) in pts.iter().zip(&s.points) {
            assert_eq!(old.weight, new.weight);
            assert!(
                source
                    .model
                    .transform_point3(old.position.into())
                    .distance(Vec3::from(new.position))
                    < 1e-5
            );
            assert!(
                source
                    .model
                    .transform_vector3(old.right.into())
                    .distance(Vec3::from(new.right))
                    < 1e-5
            );
        }
    }
    assert_eq!(g.attribute_members(baked).len(), 2);
    let point = pin(&mut g, baked, "Density · Point");
    let spline = pin(&mut g, baked, "Density · Spline");
    for p in &output.parts {
        assert_eq!(
            g.evaluated_attribute(point).unwrap().parts[&p.key].value(0),
            0.25
        );
        assert_eq!(
            g.evaluated_attribute(spline).unwrap().parts[&p.key].value(3),
            0.8
        );
    }
    let masked = g.add(translate(4.), Some(baked));
    assert!(g.connect(point, masked, 1));
    assert_eq!(g.evaluate_node(masked).parts[0].deformations.len(), 1);
    let Kind::Curve(c) = &mut g.get_mut(baked).unwrap().kind else {
        panic!()
    };
    let s = Arc::make_mut(&mut c.splines[0].1);
    s.points.push(s.points.last().unwrap().clone());
    g.edit_controls(baked, Some(0), ControlEdit::Insert(5));
    assert_eq!(g.evaluated_attribute(spline).unwrap().count(), 21);
    roundtrip(&g);
}

#[test]
fn clearing_and_refilling_a_curve_keeps_exposed_attribute_links() {
    let mut g = Graph::empty();
    let a = g.add(Kind::spline(SplineType::Bezier), None);
    curve_field(&mut g, a, CurveDomain::Point, 0.4);
    let dst = g.bake_curve(&[a]).unwrap();
    let output = pin(&mut g, dst, "Density · Point");
    let transform = g.add(translate(3.), Some(dst));
    assert!(g.connect(output, transform, 1));
    let Kind::Curve(curve) = &mut g.get_mut(dst).unwrap().kind else {
        unreachable!()
    };
    curve.splines.clear();
    curve.materials.clear();
    g.edit_controls(dst, Some(0), ControlEdit::RemoveSpline);
    assert_eq!(g.evaluated_attribute(output).unwrap().count(), 0);
    let b = g.add(Kind::spline(SplineType::Nurbs), None);
    curve_field(&mut g, b, CurveDomain::Point, 0.9);
    assert_eq!(g.bake_curve(&[b, dst]), Ok(dst));
    let g = roundtrip(&g);
    assert_eq!(g.get(transform).unwrap().inputs, [Some(dst), Some(output)]);
    let scene = g.evaluate_node(transform);
    assert_eq!(scene.parts[0].deformations.len(), 1);
    let data = g.evaluated_attribute(output).unwrap();
    assert_eq!(data.parts[&scene.parts[0].key].value(0), 0.9);
}

#[test]
fn explicit_mesh_bake_samples_curve_fields_and_keeps_mixed_materials() {
    let mut g = Graph::empty();
    let src = g.add(Kind::spline(SplineType::Bezier), None);
    curve_field(&mut g, src, CurveDomain::Point, 1.);
    curve_field(&mut g, src, CurveDomain::Spline, 0.5);
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let before = g.clone();
    assert!(g.bake_curve(&[cube, src]).is_err());
    assert_eq!(before, g);
    let baked = g.bake_mesh(&[src, cube]).unwrap();
    let v = pin(&mut g, baked, "Density · Vertex");
    let e = pin(&mut g, baked, "Density · Edge");
    assert_eq!(g.evaluated_attribute(e).unwrap().count(), 64);
    assert_eq!(
        g.evaluated_attribute(v)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .value(8),
        0.5
    );
    assert_eq!(data(&g, baked).ranges[0].start, 65);
    roundtrip(&g);
}

#[test]
fn editor_auto_bakes_curve_selection_and_creates_socketless_empty_curve() {
    let mut h = transforms::cube();
    let a = h.add("Bézier");
    let b = h.add("NURBS");
    h.studio.selected = vec![a, b];
    h.frame(vec![]);
    let before = h.studio.graph.clone();
    h.click(h.label("Bake"));
    let id = h.studio.selected[0];
    let node = h.studio.graph.get(id).unwrap();
    assert!(matches!(&node.kind,Kind::Curve(c) if c.splines.len()==2));
    assert!(node.inputs.is_empty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.studio.selected = vec![a];
    h.tab_search(h.rect("canvas").center(), "empty curve");
    h.key(Key::Enter, Modifiers::NONE);
    let blank = h.studio.selected[0];
    assert!(h.studio.graph.get(blank).is_some_and(Node::empty_curve));
    assert_eq!(h.studio.graph.get(blank).unwrap().input_socket_count(), 0);
}
