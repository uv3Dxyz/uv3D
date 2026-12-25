use super::*;
use crate::{
    geometry::splines::{Curve, CurveDomain, Spline, SplineType},
    viewport::{MeshCache, Mode},
};
use glam::Vec3;
use std::sync::Arc;

mod bezier;
mod branches;
mod knots;

pub(super) fn curve_field(
    g: &mut Graph,
    source: NodeId,
    domain: CurveDomain,
    weight: f32,
) -> NodeId {
    let mut a = Attribute {
        data_type: crate::graph::AttributeType::Float,
        ..Default::default()
    };
    let scene = g.evaluate_node(source);
    let mesh = MeshCache::default().update(&scene, None);
    let values = scene
        .parts
        .iter()
        .map(|p| (p.key.clone(), [(0, weight)].into()))
        .collect();
    a.write(&scene, &mesh, source, values);
    if domain == CurveDomain::Spline {
        a.select_splines(&scene);
    }
    let id = g.add(Kind::CurveAttribute(domain, a), Some(source));
    g.get_mut(id).unwrap().attribute_name = "Density".into();
    id
}

fn samples(s: &Spline) -> Vec<Vec3> {
    s.sample(
        &s.points
            .iter()
            .map(|p| p.position.into())
            .collect::<Vec<_>>(),
    )
}

#[test]
fn spline_endpoints_periodicity_and_rational_basis() {
    for kind in SplineType::ALL {
        let mut s = Spline::new(kind);
        assert!(s.valid());
        let points = samples(&s);
        assert_eq!(points[0], Vec3::from(s.points[0].position));
        assert_eq!(*points.last().unwrap(), Vec3::from(s.points[4].position));
        assert_eq!(
            points.len(),
            match kind {
                SplineType::Polyline => 5,
                SplineType::Bezier => 65,
                _ => 33,
            }
        );
        s.cyclic = true;
        let closed = samples(&s);
        assert_eq!(closed.first(), closed.last());
        assert!(closed.iter().all(|p| p.is_finite()));
        s.degree = 5;
        assert!(!s.valid());
    }
    let mut s = Spline::new(SplineType::BSpline);
    s.points.truncate(3);
    s.points[0].position = [0.; 3];
    s.points[1].position = [1., 0., 1.];
    s.points[2].position = [2., 0., 0.];
    s.degree = 2;
    s.resolution = 2;
    let plain = samples(&s);
    assert_eq!(plain[1], Vec3::new(1., 0., 0.5));
    s.kind = SplineType::Nurbs;
    assert_eq!(plain, samples(&s));
    s.points[1].weight = 3.;
    assert_eq!(samples(&s)[1], Vec3::new(1., 0., 0.75));
    s.points[1].weight = 0.;
    assert!(!s.valid());
}

#[test]
fn mixed_curve_nested_groups_local_slots_and_typed_wires() {
    let mut g = Graph::empty();
    let ids = SplineType::ALL.map(|kind| g.add(Kind::spline(kind), None));
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let group = g.add_from_selection(Kind::Curve(Default::default()), &ids);
    assert_eq!(g.get(group).unwrap().input_socket_count(), 1);
    assert!(!g.connect(cube, group, 0));
    let scene = g.evaluate_node(group);
    assert_eq!(scene.parts.len(), 4);
    for (i, p) in scene.parts.iter().enumerate() {
        assert_eq!(p.spline.as_ref().unwrap().kind, SplineType::ALL[i]);
        assert_eq!(p.key.slots, [i]);
        assert!(!g.get(ids[i]).unwrap().visible);
    }
    let mut locals = Curve::default();
    locals.add(SplineType::Bezier);
    locals.add(SplineType::Nurbs);
    let collection = g.add(Kind::Curve(locals), Some(group));
    let key = g.evaluate_node(collection).parts[1].key.clone();
    let Kind::Curve(data) = &mut g.get_mut(collection).unwrap().kind else {
        panic!()
    };
    data.splines.remove(0);
    let scene = g.evaluate_node(collection);
    assert_eq!(scene.parts.len(), 5);
    assert_eq!(scene.parts[0].key, key);
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(g.evaluate_node(join).parts.len(), 1);
    assert!(!g.connect(collection, join, 0));
    let t = g.add(Kind::Transform(Default::default()), Some(collection));
    let field = g.add(Kind::curve_attribute(CurveDomain::Point), Some(t));
    assert!(!g.connect(cube, t, 0));
    assert!(!g.connect(cube, field, 0));
    assert!(!g.connect(field, join, 1));
    let ordinary = g.add(Kind::attribute(Element::Vertex), Some(t));
    assert_eq!(g.get(ordinary).unwrap().inputs, [None]);
    assert!(!g.connect(t, ordinary, 0));
    assert!(!g.connect(ordinary, t, 1));
    g.validate().unwrap();
    let decoded: Graph = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    assert_eq!(decoded, g);
}

#[test]
fn cached_control_cage_tracks_moves_and_shares_connectivity() {
    let mut g = Graph::empty();
    let id = g.add(Kind::spline(SplineType::Bezier), None);
    let first = conversion::result(&g, id);
    assert!(Arc::ptr_eq(&first, &conversion::result(&g, id)));
    let Kind::Spline(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    Arc::make_mut(s).points[0].right[0] += 1.;
    assert!(Arc::ptr_eq(&first, &conversion::result(&g, id)));
    let Kind::Spline(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    Arc::make_mut(s).points[0].position[2] += 1.;
    let moved = conversion::result(&g, id);
    assert!(Arc::ptr_eq(&first.topology, &moved.topology));
    assert_eq!(moved.positions[0][2], first.positions[0][2] + 1.);
    assert!(Arc::ptr_eq(&moved, &conversion::result(&g, id)));
}

#[test]
fn control_masks_survive_resampling_and_transform_their_handles() {
    let mut g = Graph::empty();
    let id = g.add(Kind::spline(SplineType::Bezier), None);
    let scene = g.evaluate_node(id);
    let mut cache = MeshCache::default();
    let mesh = cache.update(&scene, None);
    let mut mask = Attribute::default();
    mask.write(
        &scene,
        &mesh,
        id,
        [(scene.parts[0].key.clone(), [(1, 1.)].into())].into(),
    );
    let t = g.add_transform(
        id,
        Transform {
            scale: [2., 1., 1.],
            ..Default::default()
        },
        Some(mask),
    );
    let attr = g.get(t).unwrap().inputs[1].unwrap();
    assert!(matches!(
        g.get(attr).unwrap().kind,
        Kind::CurveAttribute(CurveDomain::Point, _)
    ));
    let Kind::Spline(data) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    Arc::make_mut(data).resolution = 5;
    Arc::make_mut(data).cyclic = true;
    let result = g.evaluate_node(t);
    let transformed = cache.update(&result, None);
    assert_eq!(mesh.vertices[0].position, transformed.vertices[0].position);
    assert_eq!(
        mesh.vertices[1].position[0] * 2.,
        transformed.vertices[1].position[0]
    );
    assert_eq!(
        result.parts[0].spline.as_ref().unwrap().points[1].right[0],
        0.84
    );
    g.validate().unwrap();
}

fn example() -> (Harness, NodeId) {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let first = h.studio.graph.add(Kind::spline(SplineType::Polyline), None);
    let second = h.studio.graph.add(Kind::spline(SplineType::Nurbs), None);
    let group = h
        .studio
        .graph
        .add_from_selection(Kind::Curve(Default::default()), &[first, second]);
    h.studio.selected = vec![group];
    h.studio.camera=serde_json::from_str(r#"{"yaw":0.0,"pitch":0.0,"distance":10.0,"target":[0.0,0.0,0.6],"ortho":true,"grid":true,"wire":false}"#).unwrap();
    h.frame(vec![]);
    (h, group)
}

#[test]
fn curve_menu_search_and_properties() {
    let (mut h, group) = example();
    for (name, expected) in [
        ("bezier", "Bézier"),
        ("polyline", "Polyline"),
        ("nurbs", "NURBS"),
        ("b spline", "B-Spline"),
        ("curve", "Curve"),
        ("point attr", "Point Attribute"),
        ("spline attr", "Spline Attribute"),
    ] {
        h.tab_search(h.rect("canvas").center(), name);
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(
            h.studio
                .graph
                .get(h.studio.selected[0])
                .unwrap()
                .kind
                .name(),
            expected
        );
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.studio.selected, [group]);
    }
    h.click(h.label("+ Add spline"));
    h.click(h.label("NURBS"));
    h.frame(vec![]);
    h.label("Weight");
    h.label("Degree");
    h.click(h.label("+ Add point"));
    let scene = h.studio.graph.evaluate_node(group);
    assert_eq!(scene.parts.len(), 3);
    assert_eq!(scene.parts[0].shape.counts().0, 6);
}

#[test]
fn viewport_selects_curves_assigns_points_and_paints_whole_splines() {
    let (mut h, group) = example();
    let center = h.rect("orbit").center();
    let on_segment = center + vec2(40., 40. * 0.52 / 1.25);
    h.studio.selected.clear();
    h.click(on_segment);
    assert_eq!(h.studio.selected, [group]);
    for (domain, count) in [(CurveDomain::Point, 1), (CurveDomain::Spline, 5)] {
        h.studio.selected = vec![group];
        h.frame(vec![]);
        let id = h.add(Kind::curve_attribute(domain).name());
        h.click(h.label("Edit Mode"));
        let pos = if domain == CurveDomain::Point {
            center
        } else {
            on_segment
        };
        h.click(pos);
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.studio.graph.attribute(id).unwrap().count(), count);
        h.key(Key::Delete, Modifiers::NONE);
        assert_eq!(h.studio.graph.attribute(id).unwrap().count(), 0);
        h.studio.objects.set_mode(&h.studio.graph, id, Mode::Paint);
        h.frame(vec![]);
        h.click(pos);
        assert_eq!(h.studio.graph.attribute(id).unwrap().count(), count);
        if domain == CurveDomain::Spline {
            let output = h.studio.graph.add(
                Kind::Transform(Transform {
                    translation: [0., 0., 2.],
                    ..Default::default()
                }),
                Some(id),
            );
            let scene = h.studio.graph.evaluate_node(output);
            assert_eq!(scene.parts[0].deformations[0].vertices.len(), 5);
            assert!(scene.parts[1].deformations.is_empty());
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("curves.uv");
    h.studio.save_project(&path).unwrap();
    let mut saved = Studio::default();
    saved.load_project(&path).unwrap();
    assert_eq!(saved.graph, h.studio.graph);
}

#[test]
fn picked_control_drives_the_inspector_and_curve_attributes_follow_point_edits() {
    let (mut h, group) = example();
    let first = h.studio.graph.get(group).unwrap().inputs[0].unwrap();
    h.studio.selected = vec![first];
    h.studio
        .objects
        .set_mode(&h.studio.graph, first, Mode::Edit);
    let center = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(center)]);
    h.click(center);
    h.frame(vec![]);
    let point = h.add("Point Attribute");
    let check = |h: &Harness, id| {
        h.studio
            .graph
            .attribute(id)
            .unwrap()
            .parts
            .values()
            .next()
            .unwrap()
            .elements
            .clone()
    };
    assert_eq!(&*check(&h, point), &[2]);
    h.studio.selected = vec![first];
    h.frame(vec![]);
    let spline = h.add("Spline Attribute");
    assert_eq!(&*check(&h, spline), &[0, 1, 2, 3, 4]);
    h.studio.selected = vec![first];
    h.frame(vec![]);
    h.click(h.label("+ Add point"));
    let Kind::Spline(data) = &h.studio.graph.get(first).unwrap().kind else {
        panic!()
    };
    assert_eq!(data.points[3].position[0], 0.625);
    assert_eq!(&*check(&h, point), &[2]);
    assert_eq!(&*check(&h, spline), &[0, 1, 2, 3, 4, 5]);
    h.click(h.label("Remove point"));
    h.click(h.label("Remove point"));
    assert_eq!(h.studio.graph.attribute(point).unwrap().count(), 0);
    assert_eq!(&*check(&h, spline), &[0, 1, 2, 3]);
    h.studio.graph.validate().unwrap();
}

#[test]
fn moving_a_curve_control_builds_a_point_mask_while_mesh_hotkeys_stay_inactive() {
    let (mut h, group) = example();
    let center = h.rect("orbit").center();
    h.studio
        .objects
        .set_mode(&h.studio.graph, group, Mode::Edit);
    h.frame(vec![Event::PointerMoved(center)]);
    h.click(center);
    h.key(Key::Num3, Modifiers::NONE);
    assert_eq!(h.studio.objects.domain(group), Element::Vertex);
    h.key(Key::E, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    transforms::begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let result = h.studio.graph.transform_output(group);
    assert_eq!(h.studio.selected, [result]);
    assert_eq!(h.studio.objects.mode(group), Mode::Edit);
    assert!(h.studio.graph.is_curve(result));
    assert_eq!(h.studio.objects.mode(result), Mode::Edit);
    let transform = h.studio.graph.get(result).unwrap();
    assert!(matches!(transform.kind, Kind::Transform(_)));
    let mask = transform.inputs[1].unwrap();
    assert_eq!(
        h.studio.graph.get(mask).unwrap().kind.curve_domain(),
        Some(CurveDomain::Point)
    );
    assert_eq!(h.studio.graph.attribute(mask).unwrap().count(), 1);
    let scene = h.studio.graph.evaluate_node(result);
    let mesh = MeshCache::default().update(&scene, None);
    assert!((mesh.vertices[2].position[2] - 2.6).abs() < 0.0001);
    assert!(scene.parts[1].deformations.is_empty());
    let count = h.studio.graph.nodes.len();
    transforms::begin(&mut h, Key::G, Key::Z, false);
    h.frame(vec![Event::Text("1".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.graph.nodes.len(), count);
    assert_eq!(h.studio.graph.transform_output(group), result);
    assert_eq!(transforms::result(&h).translation, [0., 0., 3.]);
    assert_eq!(h.studio.selected, [result]);
    assert_eq!(h.studio.objects.mode(result), Mode::Edit);
}
