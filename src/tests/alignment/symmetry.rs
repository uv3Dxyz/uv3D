use super::*;
use crate::{geometry::Mesh, modeling::PairMirrors};

fn setup() -> (Harness, NodeId, [NodeId; 2], [Pos2; 2]) {
    let mut h = Harness::new(vec2(1500., 1000.));
    h.studio.graph = Graph::empty();
    let ids = meshes(
        &mut h.studio.graph,
        Transform {
            translation: [6., -3., 1.],
            ..Default::default()
        },
    );
    h.studio.selected = ids.to_vec();
    h.frame(vec![]);
    let p = h.add("Select Point Pairs");
    h.frame(vec![]);
    let body = h.rect("orbit");
    let offset = vec2(body.width() * 0.25, 0.);
    (h, p, ids, [body.center() - offset, body.center() + offset])
}

fn axis(h: &mut Harness, name: &str) {
    let y = h.label("Symmetry").y;
    let pos = h
        .labels
        .iter()
        .find(|(t, p)| t == name && (p.y - y).abs() < 3.)
        .unwrap()
        .1;
    h.click(pos);
}

fn check_reflections(anchors: &[Anchor], positions: &[Vec3], center: Vec3) {
    let pos = |a: Anchor| a.position(|i| Some(positions[i as usize])).unwrap() - center;
    let p = pos(anchors[0]);
    for (mask, &a) in anchors.iter().enumerate() {
        let signs = [1, 2, 4].map(|b| if mask & b == 0 { 1. } else { -1. });
        assert!(
            pos(a).abs_diff_eq(p * Vec3::from(signs), 2e-5),
            "{mask} {:?} {p:?}",
            pos(a)
        );
    }
}

#[test]
fn combined_axes_work_in_both_panes_and_feed_alignment() {
    let (mut h, p, ids, [l, r]) = setup();
    for name in ["X", "Y", "Z"] {
        axis(&mut h, name);
    }
    let off = vec2(-39., 27.);
    h.click(r + off);
    let data = picks(&mut h.studio.graph, p);
    assert_eq!(data.points[1].len(), 8);
    assert!(data.points[0].is_empty());
    // Changing axes while completing a pending set must not renumber it.
    axis(&mut h, "Y");
    h.click(l + off);
    let data = picks(&mut h.studio.graph, p).clone();
    assert_eq!(data.points[0].len(), 8);
    assert_eq!(data.mirrors.len(), 1);
    for side in 0..2 {
        let pos = points(&h.studio.graph, ids[side]);
        check_reflections(&data.points[side], &pos, (pos[0] + pos[7]) * 0.5);
    }
    let g = &mut h.studio.graph;
    let rigid = g.add(Kind::RigidAlignment(Default::default()), Some(p));
    let soft = g.add(Kind::SoftAlignment(Default::default()), Some(rigid));
    compare(g, rigid, ids[1]);
    compare(g, soft, ids[1]);
    let mut restored: Graph = serde_json::from_slice(&serde_json::to_vec(g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(*picks(&mut restored, p), data);
    compare(&restored, soft, ids[1]);
}

#[test]
fn topology_drag_from_a_copy_undo_delete_and_unlink() {
    let (mut h, p, ids, [l, r]) = setup();
    let header = h
        .labels
        .iter()
        .find(|(t, pos)| t == "Topology" && pos.y < h.rect("orbit").top())
        .unwrap()
        .1;
    h.click(header);
    assert!(picks(&mut h.studio.graph, p).topology);
    assert_eq!(picks(&mut h.studio.graph, p).symmetry, [true, false, false]);
    for c in [l, r] {
        h.click(c + vec2(-47., 20.));
    }
    let before = picks(&mut h.studio.graph, p).clone();
    assert_eq!(before.points[0].len(), 2);
    let marker = h
        .labels
        .iter()
        .find(|(t, pos)| {
            t == "2" && h.rect("orbit").contains(*pos) && pos.x < r.x - (r.x - l.x) * 0.5
        })
        .unwrap()
        .1
        - vec2(12., -5.);
    let dest = marker + vec2(18., -30.);
    h.drag(PointerButton::Primary, marker, dest);
    let after = picks(&mut h.studio.graph, p).clone();
    assert_ne!(before.points[0][0], after.points[0][0]);
    assert_ne!(before.points[0][1], after.points[0][1]);
    assert_eq!(before.points[1], after.points[1]);
    check_reflections(
        &after.points[0],
        &points(&h.studio.graph, ids[0]),
        Vec3::ZERO,
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(picks(&mut h.studio.graph, p), &before);
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(marker);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(
        picks(&mut h.studio.graph, p)
            .points
            .iter()
            .all(Vec::is_empty)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    h.click(h.label("Unlink mirrors"));
    h.click(h.label("Remove last"));
    let data = picks(&mut h.studio.graph, p);
    assert!(data.mirrors.is_empty());
    assert_eq!(data.points.each_ref().map(Vec::len), [1, 1]);
    h.click(h.label("Clear pairs"));
    assert!(picks(&mut h.studio.graph, p).topology);
}

#[test]
fn topology_uses_polygon_correspondence_on_an_asymmetric_mesh() {
    let mut g = Graph::empty();
    let obj = crate::obj::ObjMesh::generated(
        vec![
            [0., 1., 0.],
            [3., 1., 0.],
            [-1., -1., 0.],
            [3., -1., 0.],
            [-1., 1., 0.],
            [0., -1., 0.],
            [4., 1., 0.],
            [-2., -1., 0.],
            [4., -1., 0.],
            [-2., 1., 0.],
        ],
        vec![
            vec![2, 5, 0, 4].into(),
            vec![5, 3, 1, 0].into(),
            vec![7, 2, 4, 9].into(),
            vec![3, 8, 6, 1].into(),
        ],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let id = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(obj)))), None);
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let geom = (&scene, &mesh, mesh.as_ref());
    let mut cache = PairMirrors::default();
    let mut data = PointPairs {
        symmetry: [true, false, false],
        topology: true,
        ..Default::default()
    };
    let a = Anchor {
        triangle: Some(0),
        indices: [2, 5, 0],
        weights: [0.5, 0.25, 0.25],
    };
    assert!(a.matches(&mesh));
    cache.edit(&mut data, 0, None, a, geom).unwrap();
    let resolve = |a: Anchor| {
        assert!(a.matches(&mesh));
        a.position(|i| Some(mesh.vertices[i as usize].position.into()))
            .unwrap()
    };
    assert!(resolve(data.points[0][1]).abs_diff_eq(Vec3::new(1.5, -0.5, 0.), 1e-5));
    cache
        .edit(&mut data, 0, None, Anchor::vertex(9), geom)
        .unwrap();
    assert_eq!(data.points[0][3], Anchor::vertex(6));
    cache
        .edit(&mut data, 0, None, Anchor::vertex(5), geom)
        .unwrap();
    assert_eq!(data.points[0].len(), 5);
    data.topology = false;
    cache.edit(&mut data, 1, None, a, geom).unwrap();
    assert!(resolve(data.points[1][1]).abs_diff_eq(Vec3::new(0.5, -0.5, 0.), 1e-5));
    data.remove(1);
    assert_eq!(data.points.each_ref().map(Vec::len), [3, 0]);
    assert!(data.valid());
    data.remove(0);
    assert_eq!(data.points[0], [Anchor::vertex(5)]);
    assert!(data.mirrors.is_empty());
}

#[test]
fn diagonal_topology_seam_and_on_plane_picks_do_not_duplicate() {
    let mut g = Graph::empty();
    let obj = crate::obj::ObjMesh::generated(
        vec![[0., -1., 0.], [1., 0., 0.], [0., 1., 0.], [-1., 0., 0.]],
        vec![vec![0, 1, 2, 3].into()],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let id = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(obj)))), None);
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let geom = (&scene, &mesh, mesh.as_ref());
    let mut cache = PairMirrors::default();
    for topology in [true, false] {
        let mut data = PointPairs {
            symmetry: [true; 3],
            topology,
            ..Default::default()
        };
        let a = Anchor {
            triangle: Some(0),
            indices: [0, 1, 2],
            weights: [0.6, 0.3, 0.1],
        };
        cache.edit(&mut data, 0, None, a, geom).unwrap();
        assert_eq!(data.points[0].len(), 4);
        check_reflections(&data.points[0], &points(&g, id), Vec3::ZERO);
        let center = Anchor {
            weights: [0.5, 0., 0.5],
            ..a
        };
        cache.edit(&mut data, 0, None, center, geom).unwrap();
        assert_eq!(data.points[0].len(), 5);
        assert!(data.valid());
        let mut malformed = serde_json::to_value(&data).unwrap();
        malformed["mirrors"][0]["first"] = serde_json::json!(4);
        assert!(
            !serde_json::from_value::<PointPairs>(malformed)
                .unwrap()
                .valid()
        );
    }
}

#[test]
fn old_picks_load_with_symmetry_off_and_invalid_topology_is_atomic() {
    let old: PointPairs = serde_json::from_str(r#"{"points":[[],[]]}"#).unwrap();
    assert_eq!(old, PointPairs::default());
    let mut g = Graph::empty();
    let obj = crate::obj::ObjMesh::generated(
        vec![[2., 0., 0.], [3., 0., 0.], [2., 1., 0.]],
        vec![vec![0, 1, 2].into()],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let id = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(obj)))), None);
    let scene = g.evaluate_node(id);
    let mesh = Arc::new(Mesh::join(&[scene.parts[0].shape.clone()]));
    let mut data = PointPairs {
        symmetry: [true, false, false],
        topology: true,
        ..old
    };
    let mut cache = PairMirrors::default();
    assert!(
        cache
            .edit(
                &mut data,
                0,
                None,
                Anchor::vertex(0),
                (&scene, &mesh, &mesh)
            )
            .is_err()
    );
    assert!(data.points[0].is_empty() && data.mirrors.is_empty());
}
