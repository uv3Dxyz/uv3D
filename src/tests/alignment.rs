use super::*;
use crate::{
    geometry::splines::Spline,
    modeling::{Anchor, PointPairs, RigidAlignment, SoftAlignment, SplinePairs},
    viewport::MeshCache,
};
use glam::Vec3;
use std::sync::Arc;
mod cameras;
mod drawing;
mod symmetry;

fn points(g: &Graph, id: NodeId) -> Vec<Vec3> {
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    mesh.vertices
        .iter()
        .map(|v| {
            scene.parts[v.part as usize]
                .model
                .transform_point3(v.position.into())
        })
        .collect()
}

fn meshes(g: &mut Graph, t: Transform) -> [NodeId; 2] {
    let a = g.add(Kind::Source(Primitive::CUBE), None);
    let b = g.add(Kind::Source(Primitive::CUBE), None);
    let fixed = g.add_transform(b, t, None);
    [a, fixed]
}

fn picks(g: &mut Graph, id: NodeId) -> &mut PointPairs {
    let Kind::SelectPointPairs(p) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    p
}

fn pairs(g: &mut Graph, ids: [NodeId; 2]) -> NodeId {
    let anchors = (0..4).map(Anchor::vertex).collect::<Vec<_>>();
    g.add_from_selection(
        Kind::SelectPointPairs(PointPairs {
            points: [anchors.clone(), anchors],
            ..Default::default()
        }),
        &ids,
    )
}

fn compare(g: &Graph, a: NodeId, b: NodeId) {
    let (a, b) = (points(g, a), points(g, b));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.into_iter().zip(b) {
        assert!(x.abs_diff_eq(y, 2e-5), "{x:?} vs {y:?}");
    }
}

#[test]
fn rigid_and_soft_share_live_landmarks_and_roundtrip() {
    for rotation in [[24., -76., 122.], [180., 0., 0.]] {
        let mut g = Graph::empty();
        let [a, b] = meshes(
            &mut g,
            Transform {
                translation: [3., -4., 2.],
                rotation,
                scale: [2.; 3],
                ..Default::default()
            },
        );
        let p = pairs(&mut g, [a, b]);
        let rigid = g.add(
            Kind::RigidAlignment(RigidAlignment {
                scale: true,
                ..Default::default()
            }),
            Some(p),
        );
        assert_eq!(g.get(rigid).unwrap().inputs, [Some(a), Some(b), Some(p)]);
        compare(&g, rigid, b);
        let soft = g.add(Kind::SoftAlignment(Default::default()), Some(rigid));
        assert_eq!(
            g.get(soft).unwrap().inputs,
            [Some(rigid), Some(b), Some(p), None]
        );
        assert_eq!(g.evaluate().parts.len(), 1);
        compare(&g, soft, b);
        assert!(g.models.error(soft, 0).is_none());
        let basis = g.input_orientation(g.get(soft).unwrap());
        assert!(
            (basis * Vec3::X).abs_diff_eq(g.evaluate_node(b).parts[0].orientation * Vec3::X, 1e-5)
        );
        let Kind::Transform(t) = &mut g.get_mut(b).unwrap().kind else {
            panic!()
        };
        t.translation[0] += 7.;
        compare(&g, rigid, b);
        g.validate().unwrap();
        let restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
        restored.validate().unwrap();
        compare(&restored, soft, b);
        g.remove(&[rigid]);
        assert_eq!(g.get(soft).unwrap().inputs[0], Some(a));
        g.validate().unwrap();
    }
}

#[test]
fn invalid_landmarks_and_incompatible_sockets_do_not_change_geometry() {
    let mut g = Graph::empty();
    let [a, b] = meshes(
        &mut g,
        Transform {
            translation: [0., 0., 4.],
            ..Default::default()
        },
    );
    let p = pairs(&mut g, [a, b]);
    let r = g.add(Kind::RigidAlignment(Default::default()), Some(p));
    assert!(!g.connect(p, r, 0));
    assert!(!g.connect(a, r, 2));
    assert!(!g.connect(r, p, 0));
    let sp = g.add(Kind::SplinesToPointPairs(Default::default()), None);
    assert!(g.connect(a, sp, 0));
    let path = spline(&mut g, &[[0., 0., 0.], [1., 0., 0.]], false);
    assert!(!g.connect(path, sp, 1));
    assert!(!g.connect(p, b, 0));
    for side in &mut picks(&mut g, p).points {
        *side = vec![Anchor::vertex(0); 3];
    }
    compare(&g, r, a);
    assert!(g.models.error(r, 0).unwrap().contains("line"));
    picks(&mut g, p).points[0].pop();
    compare(&g, r, a);
    assert!(g.models.error(r, 0).unwrap().contains("equal"));
    picks(&mut g, p).points[0].push(Anchor::vertex(50000));
    compare(&g, r, a);
    assert!(g.models.error(r, 0).unwrap().contains("landmark"));
    picks(&mut g, p).points[0][2] = Anchor {
        triangle: Some(0),
        ..Anchor::vertex(0)
    };
    compare(&g, r, a);
    assert!(g.models.error(r, 0).unwrap().contains("triangles"));
    g.remove(&[p]);
    assert!(g.get(r).unwrap().inputs[2].is_none());
    compare(&g, r, a);
    g.validate().unwrap();
}

fn spline(g: &mut Graph, points: &[[f32; 3]], closed: bool) -> NodeId {
    g.add(
        Kind::Spline(Arc::new(Spline::polyline(points.iter().copied(), closed))),
        None,
    )
}

#[test]
fn spline_pairs_use_world_length_reversal_and_closed_seams() {
    let mut g = Graph::empty();
    let a = spline(&mut g, &[[0., 0., 0.], [0.2, 0., 0.], [2., 0., 0.]], false);
    let b = spline(&mut g, &[[2., 0., 0.], [0., 0., 0.]], false);
    let b = g.add_transform(
        b,
        Transform {
            translation: [0., 2., 0.],
            ..Default::default()
        },
        None,
    );
    let s = SplinePairs {
        samples: 3,
        reverse: true,
        phase: 0.,
        ..Default::default()
    };
    let p = g.add_from_selection(Kind::SplinesToPointPairs(s.clone()), &[a, b]);
    let [left, right] = g.pair_scenes(g.get(p).unwrap());
    let guides = s.sample(&left, &right).unwrap();
    assert_eq!(guides[1], [Vec3::X, Vec3::new(1., 2., 0.)]);
    assert_eq!(guides[0], [Vec3::ZERO, Vec3::Y * 2.]);
    let square = spline(
        &mut g,
        &[[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        true,
    );
    let scene = g.evaluate_node(square);
    assert!(s.sample(&scene, &left).is_err());
    let closed = SplinePairs {
        samples: 4,
        reverse: false,
        phase: 0.25,
        ..Default::default()
    }
    .sample(&scene, &scene)
    .unwrap();
    assert_eq!(closed.len(), 4);
    assert_eq!(closed[0], [Vec3::ZERO, Vec3::X]);
    assert_eq!(closed[3], [Vec3::Y, Vec3::ZERO]);
    g.validate().unwrap();
}

#[test]
fn curve_landmarks_drive_both_stages_and_keep_mesh_topology() {
    let mut g = Graph::empty();
    let t = Transform {
        translation: [1., -2., 3.],
        rotation: [30., -20., 80.],
        ..Default::default()
    };
    let [a, b] = meshes(&mut g, t);
    let path = [[-1., -1., -1.], [1., -1., -1.], [1., 1., -1.]];
    let x = spline(&mut g, &path, false);
    let y = spline(&mut g, &path, false);
    let y = g.add_transform(y, t, None);
    let p = g.add_from_selection(Kind::SplinesToPointPairs(Default::default()), &[x, y]);
    let rigid = g.add_from_selection(Kind::RigidAlignment(Default::default()), &[a, b, p]);
    compare(&g, rigid, b);
    let soft = g.add(Kind::SoftAlignment(Default::default()), Some(rigid));
    compare(&g, soft, b);
    assert!(g.models.error(soft, 0).is_none());
    assert_eq!(
        g.evaluate_node(soft).parts[0].key,
        g.evaluate_node(a).parts[0].key
    );
    g.validate().unwrap();
}

#[test]
fn soft_landmarks_propagate_cache_and_respect_sparse_influence() {
    let mut g = Graph::empty();
    let [a, b] = meshes(
        &mut g,
        Transform {
            translation: [1., 0., 2.],
            ..Default::default()
        },
    );
    let p = pairs(&mut g, [a, b]);
    let anchor = Anchor {
        triangle: None,
        indices: [0, 1, 2],
        weights: [0.3, 0.2, 0.5],
    };
    picks(&mut g, p).points = [vec![anchor], vec![anchor]];
    let soft = g.add(
        Kind::SoftAlignment(SoftAlignment {
            surface: 0.,
            ..Default::default()
        }),
        Some(p),
    );
    compare(&g, soft, b);
    let first = g.evaluate_node(soft);
    let second = g.evaluate_node(soft);
    assert!(Arc::ptr_eq(
        &first.parts[0].deformations[0].positions,
        &second.parts[0].deformations[0].positions
    ));
    let field = filters::attribute(&mut g, a, Element::Vertex, &[(0, 1.), (1, 0.5)]);
    assert!(g.connect(field, soft, 3));
    let rest = points(&g, a);
    let changed = points(&g, soft);
    assert!(changed[0].abs_diff_eq(rest[0] + Vec3::new(1., 0., 2.), 1e-4));
    assert!(changed[1].abs_diff_eq(rest[1] + Vec3::new(0.5, 0., 1.), 1e-4));
    assert_eq!(changed[2..], rest[2..]);
    let Kind::SoftAlignment(s) = &mut g.get_mut(soft).unwrap().kind else {
        panic!()
    };
    s.strength = 0.5;
    let reduced = points(&g, soft);
    for (i, p) in reduced.iter().enumerate() {
        assert!(p.abs_diff_eq(rest[i].midpoint(changed[i]), 1e-5));
    }
    g.validate().unwrap();
}

#[test]
fn soft_alignment_follows_local_changes_and_leaves_the_opposite_side_near_rest() {
    let mut g = Graph::empty();
    let [a, b] = meshes(&mut g, Transform::default());
    let mask = filters::attribute(&mut g, b, Element::Vertex, &[(0, 1.)]);
    let target = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 0.4],
            ..Default::default()
        }),
        Some(mask),
    );
    let anchors: Vec<_> = (0..8).map(Anchor::vertex).collect();
    let pairs = g.add_from_selection(
        Kind::SelectPointPairs(PointPairs {
            points: [anchors.clone(), anchors],
            ..Default::default()
        }),
        &[a, target],
    );
    let soft = g.add(Kind::SoftAlignment(Default::default()), Some(pairs));
    let rest = points(&g, a);
    let warped = points(&g, soft);
    assert!((warped[0] - rest[0]).abs_diff_eq(Vec3::Z * 0.4, 0.005));
    for i in 1..8 {
        assert!(warped[i].abs_diff_eq(rest[i], 0.005));
    }
    let Kind::Transform(t) = &mut g.get_mut(target).unwrap().kind else {
        panic!()
    };
    t.translation[2] = -0.25;
    assert!((points(&g, soft)[0] - rest[0]).abs_diff_eq(Vec3::Z * (-0.25), 0.005));
    g.validate().unwrap();
}

#[test]
fn soft_registration_controls_survive_graph_reload() {
    let mut g = Graph::empty();
    let ids = meshes(&mut g, Transform::default());
    let settings = SoftAlignment {
        levels: 3,
        iterations: 5,
        initial_pose: false,
        normal_angle: 55.,
        prevent_folds: false,
        ..Default::default()
    };
    let id = g.add_from_selection(Kind::SoftAlignment(settings), &ids);
    let restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(
        restored.get(id).unwrap().kind,
        Kind::SoftAlignment(settings)
    );
    compare(&restored, id, ids[0]);
}

#[test]
fn soft_alignment_projects_to_a_different_topology_with_a_distance_limit() {
    let mut g = Graph::empty();
    let a = g.add(Kind::Source(Primitive::CUBE), None);
    let plane = crate::obj::ObjMesh::generated(
        vec![[-5., -5., 3.], [5., -5., 3.], [0., 5., 3.]],
        vec![vec![0, 1, 2].into()],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let b = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(plane)))), None);
    let settings = SoftAlignment {
        smooth_start: 0.,
        smooth_end: 0.,
        iterations: 1,
        ..Default::default()
    };
    let soft = g.add_from_selection(Kind::SoftAlignment(settings), &[a, b]);
    let original = points(&g, a);
    for (x, y) in points(&g, soft).iter().zip(&original) {
        assert!(x.abs_diff_eq(Vec3::new(y.x, y.y, 3.), 1e-5), "{x:?}");
    }
    let Kind::SoftAlignment(s) = &mut g.get_mut(soft).unwrap().kind else {
        panic!()
    };
    s.distance = 0.1;
    compare(&g, soft, a);
    g.validate().unwrap();
}

#[test]
fn pair_viewport_picks_drags_removes_and_wires_the_next_node() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let ids = meshes(
        &mut h.studio.graph,
        Transform {
            translation: [2., 1., 0.],
            ..Default::default()
        },
    );
    h.studio.selected = ids.to_vec();
    h.frame(vec![]);
    let p = h.add("Select Point Pairs");
    h.frame(vec![]);
    let rect = h.rect("orbit");
    let left = rect.center() - vec2(rect.width() / 4., 0.);
    let right = rect.center() + vec2(rect.width() / 4., 0.);
    h.click(left);
    h.click(right);
    let a = picks(&mut h.studio.graph, p);
    assert_eq!(a.points[0].len(), 1);
    assert_eq!(a.points[1].len(), 1);
    let old = a.points[0][0];
    assert!(old.weights.iter().filter(|&&w| w > 0.).count() >= 2);
    h.drag(PointerButton::Primary, left, left + vec2(23., 12.));
    assert_ne!(picks(&mut h.studio.graph, p).points[0][0], old);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(picks(&mut h.studio.graph, p).points[0][0], old);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(right);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(picks(&mut h.studio.graph, p), &PointPairs::default());
    h.key(Key::Z, Modifiers::COMMAND);
    for offset in [vec2(36., 0.), vec2(0., 36.)] {
        h.click(left + offset);
        h.click(right + offset);
    }
    h.click(h.label("+ Rigid Alignment"));
    let rigid = h.studio.graph.get(h.studio.selected[0]).unwrap();
    assert!(matches!(rigid.kind, Kind::RigidAlignment(_)));
    assert_eq!(rigid.inputs, [Some(ids[0]), Some(ids[1]), Some(p)]);
    let rigid = rigid.id;
    compare(&h.studio.graph, rigid, ids[1]);
    h.click(h.label("+ Soft Alignment"));
    let soft = h.studio.selected[0];
    assert_eq!(
        h.studio.graph.get(soft).unwrap().inputs,
        [Some(rigid), Some(ids[1]), Some(p), None]
    );
    compare(&h.studio.graph, soft, ids[1]);
    h.studio.graph.validate().unwrap();
}
