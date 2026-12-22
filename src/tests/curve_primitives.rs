use super::conversion::result;
use super::*;
use crate::geometry::splines::{CurveDomain, CurvePrimitive, SplineType};
use glam::Vec3;
use std::sync::Arc;

#[test]
fn circle_and_line_are_live_curve_sources_with_closed_and_open_wires() {
    let mut g = Graph::empty();
    let circle = g.add(Kind::CurvePrimitive(CurvePrimitive::CIRCLE), None);
    let line = g.add_from_selection(Kind::CurvePrimitive(CurvePrimitive::LINE), &[circle]);
    for id in [circle, line] {
        assert!(g.is_curve(id));
        assert_eq!(g.get(id).unwrap().input_socket_count(), 0);
        let a = g.evaluate_node(id);
        let b = g.evaluate_node(id);
        let s = a.parts[0].spline.as_ref().unwrap();
        assert!(Arc::ptr_eq(s, b.parts[0].spline.as_ref().unwrap()));
        assert!(s.valid());
        assert_eq!(s.kind, SplineType::Polyline);
        assert_eq!(s.cyclic, id == circle);
    }
    let ring = g.add(Kind::CurveToMesh { fill_caps: false }, Some(circle));
    let wire = result(&g, ring);
    assert_eq!(wire.positions.len(), 32);
    assert_eq!(wire.topology.edges.len(), 32);
    assert_eq!(wire.positions[0], [1., 0., 0.]);
    for (i, &v) in wire.positions.iter().enumerate() {
        let v = Vec3::from(v);
        let next = Vec3::from(wire.positions[(i + 1) % 32]);
        assert_eq!(v.z, 0.);
        assert!((v.length() - 1.).abs() < 1e-6);
        assert!(v.cross(next).z > 0.);
    }
    let segment = g.add(Kind::CurveToMesh { fill_caps: false }, Some(line));
    let wire = result(&g, segment);
    assert_eq!(wire.positions, [[0.; 3], [0., 0., 1.]]);
    assert_eq!(wire.topology.edges.len(), 1);
    g.validate().unwrap();
}

#[test]
fn curve_to_mesh_rebuilds_both_rings_and_caps_when_parameters_change() {
    let mut g = Graph::empty();
    let line = g.add(Kind::CurvePrimitive(CurvePrimitive::LINE), None);
    let circle = g.add(Kind::CurvePrimitive(CurvePrimitive::CIRCLE), None);
    let sweep = g.add_from_selection(Kind::CurveToMesh { fill_caps: true }, &[line, circle]);
    assert_eq!(result(&g, sweep).topology.faces.len(), 34);
    let start = [-2., 0.5, 1.];
    let end = [1., 3., -2.];
    let axis = (Vec3::from(end) - Vec3::from(start)).normalize();
    g.get_mut(line).unwrap().kind = Kind::CurvePrimitive(CurvePrimitive::Line { start, end });
    for (radius, resolution) in [(0.5, 32), (1.25, 32), (1.25, 7), (0.25, 3)] {
        g.get_mut(circle).unwrap().kind =
            Kind::CurvePrimitive(CurvePrimitive::Circle { radius, resolution });
        let mesh = result(&g, sweep);
        let n = resolution as usize;
        assert_eq!(mesh.positions.len(), n * 2);
        assert_eq!(mesh.topology.edges.len(), n * 3);
        assert_eq!(mesh.topology.faces.len(), n + 2);
        assert_eq!(
            mesh.topology.faces.iter().filter(|f| f.len() == n).count(),
            2
        );
        for (ring, center) in mesh.positions.chunks_exact(n).zip([start, end]) {
            for &p in ring {
                let offset = Vec3::from(p) - Vec3::from(center);
                assert!(offset.dot(axis).abs() < 1e-5);
                assert!((offset.length() - radius).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn collapsed_inputs_and_maximum_resolution_can_be_evaluated() {
    let mut g = Graph::empty();
    let path = g.add(
        Kind::CurvePrimitive(CurvePrimitive::Line {
            start: [1., 2., 3.],
            end: [1., 2., 3.],
        }),
        None,
    );
    let profile = g.add(
        Kind::CurvePrimitive(CurvePrimitive::Circle {
            radius: 0.,
            resolution: 3,
        }),
        None,
    );
    let sweep = g.add_from_selection(Kind::CurveToMesh { fill_caps: false }, &[path, profile]);
    assert_eq!(result(&g, sweep).positions, [[1., 2., 3.]; 6]);
    let resolution = *CurvePrimitive::RESOLUTION_RANGE.end();
    g.get_mut(profile).unwrap().kind = Kind::CurvePrimitive(CurvePrimitive::Circle {
        radius: 1.,
        resolution,
    });
    g.validate().unwrap();
    let wire = g.add(Kind::CurveToMesh { fill_caps: false }, Some(profile));
    assert_eq!(result(&g, wire).topology.edges.len(), resolution as usize);
}

#[test]
fn primitive_parameters_use_editor_defaults_undo_and_project_storage() {
    let mut h = transforms::cube();
    let at = h.rect("canvas").center();
    h.tab_search(at, "curve line");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    h.frame(vec![]);
    let line = h.studio.selected[0];
    let start = h.label("Start");
    let end = h.label("End");
    let parameter = |axis: &str, section: Pos2| {
        let (_, pos) = h
            .labels
            .iter()
            .find(|(name, p)| name == axis && (p.x - section.x).abs() < 60. && p.y > section.y)
            .unwrap();
        pos2(1280., pos.y)
    };
    let x = parameter("X", start);
    let z = parameter("Z", end);
    h.frame(vec![Event::PointerMoved(x), Event::Paste("2".into())]);
    assert_eq!(
        h.studio.graph.get(line).unwrap().kind,
        Kind::CurvePrimitive(CurvePrimitive::Line {
            start: [2., 0., 0.],
            end: [0., 0., 1.]
        })
    );
    h.key(Key::Backspace, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(z), Event::Paste("2+1".into())]);
    assert_eq!(
        h.studio.graph.get(line).unwrap().kind,
        Kind::CurvePrimitive(CurvePrimitive::Line {
            start: [0.; 3],
            end: [0., 0., 3.]
        })
    );
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(
        h.studio.graph.get(line).unwrap().kind,
        Kind::CurvePrimitive(CurvePrimitive::LINE)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    let circle = h.add("Curve Circle");
    h.frame(vec![]);
    for (label, expr) in [("Radius", "1/4"), ("Resolution", "12")] {
        let at = pos2(1280., h.label(label).y);
        h.frame(vec![Event::PointerMoved(at), Event::Paste(expr.into())]);
    }
    let kind = &h.studio.graph.get(circle).unwrap().kind;
    assert_eq!(
        *kind,
        Kind::CurvePrimitive(CurvePrimitive::Circle {
            radius: 0.25,
            resolution: 12
        })
    );
    assert_eq!(kind.reset(), Kind::CurvePrimitive(CurvePrimitive::CIRCLE));
    h.studio.selected = vec![line, circle];
    h.frame(vec![]);
    let sweep = h.add("Curve to Mesh");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("primitives.uv");
    h.studio.save_project(&file).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&file).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    let mesh = result(&restored.graph, sweep);
    assert_eq!(mesh.topology.faces.len(), 12);
    assert_eq!(mesh.positions[12], [0.25, 0., 3.]);
}

#[test]
fn join_preserves_primitive_controls_closure_and_attributes() {
    let mut g = Graph::empty();
    let line = g.add(Kind::CurvePrimitive(CurvePrimitive::LINE), None);
    let circle = g.add(Kind::CurvePrimitive(CurvePrimitive::CIRCLE), None);
    let point = splines::curve_field(&mut g, circle, CurveDomain::Point, 0.5);
    let spline = splines::curve_field(&mut g, line, CurveDomain::Spline, 0.75);
    let id = g.add(Kind::JoinCurve, None);
    assert!(g.connect(spline, id, 1));
    assert!(g.connect(point, id, 1));
    assert_eq!(g.attribute_members(id).len(), 2);
    let scene = g.evaluate_node(id);
    assert_eq!(scene.parts.len(), 2);
    for (p, source) in scene
        .parts
        .iter()
        .zip([CurvePrimitive::LINE, CurvePrimitive::CIRCLE])
    {
        assert_eq!(p.spline.as_deref().unwrap(), &source.spline());
    }
    g.validate().unwrap();
}

#[test]
fn projects_reject_invalid_primitive_parameters_before_sampling() {
    for p in [
        CurvePrimitive::Circle {
            radius: -1.,
            resolution: 32,
        },
        CurvePrimitive::Circle {
            radius: 1.,
            resolution: 2,
        },
        CurvePrimitive::Circle {
            radius: 1.,
            resolution: u32::MAX,
        },
        CurvePrimitive::Line {
            start: [f32::NAN; 3],
            end: [0.; 3],
        },
        CurvePrimitive::Line {
            start: [0.; 3],
            end: [f32::INFINITY; 3],
        },
        CurvePrimitive::Line {
            start: [f32::MAX; 3],
            end: [0.; 3],
        },
    ] {
        let mut g = Graph::empty();
        g.add(Kind::CurvePrimitive(p), None);
        assert!(g.validate().is_err());
    }
}
