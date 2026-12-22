use super::*;
use crate::{
    geometry::splines::{CurveDomain, Spline, SplineType},
    obj::ObjMesh,
    viewport::MeshCache,
};
use glam::Vec3;
use std::sync::Arc;

#[test]
fn extrude_curve_builds_walls_and_optional_caps_from_the_editor() {
    let mut h = transforms::cube();
    let path = square(&mut h.studio.graph, true);
    h.studio.selected = vec![path];
    h.frame(vec![]);
    let id = h.add("Extrude Curve");
    h.frame(vec![]);
    assert_eq!(h.studio.graph.get(id).unwrap().inputs, [Some(path)]);
    assert!(!h.studio.graph.is_curve(id));
    let mesh = result(&h.studio.graph, id);
    assert_eq!(mesh.positions.len(), 8);
    assert_eq!(mesh.positions[1], [-1., -1., 0.5]);
    assert_eq!(mesh.topology.faces.len(), 4);
    h.click(pos2(1280., h.label("Fill Caps").y));
    let g = roundtrip(&h.studio.graph);
    let closed = result(&g, id);
    assert_eq!(closed.topology.faces.len(), 6);
    assert_eq!(closed.topology.edges.len(), 12);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(result(&h.studio.graph, id).topology.faces.len(), 4);
}

#[test]
fn extrude_curve_samples_an_edited_path_and_shares_branch_edges() {
    use crate::geometry::splines::Curve;
    use crate::graph::{BranchPosition, SplineBranch};
    let mut g = Graph::empty();
    let mut c = Curve::default();
    c.add(SplineType::Nurbs);
    c.push(Spline::polyline([[0., 0., 0.], [1., 0., 2.]], false));
    let src = g.add(Kind::Curve(c), None);
    let before = g.evaluate_node(src);
    let key = &before.parts[0].key;
    let point = g.expose_knot(key, 0.625).unwrap();
    g.get_mut(src).unwrap().branches.push(SplineBranch {
        parent: key.into(),
        child: (&before.parts[1].key).into(),
        position: BranchPosition::Point(point),
        end: false,
    });
    let id = g.add(
        Kind::ExtrudeCurve {
            direction: crate::modeling::Direction::Y,
            distance: -2.,
            fill_caps: true,
        },
        Some(src),
    );
    let mesh = result(&g, id);
    assert_eq!(mesh.positions.len(), 100);
    assert_eq!(mesh.topology.faces.len(), 49);
    assert_eq!(mesh.positions[1][1], -2.);
    assert_eq!(
        mesh.topology
            .faces
            .iter()
            .filter(|f| f.contains(&32) && f.contains(&33))
            .count(),
        3
    );
    roundtrip(&g);
}

#[test]
fn adding_mesh_to_curve_in_edit_mode_captures_edges_and_undo_restores_the_mesh() {
    let mut h = transforms::cube();
    let src = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 12);
    let before = h.studio.graph.clone();
    let id = h.add("Mesh to Curve");
    let node = h.studio.graph.get(id).unwrap();
    assert_eq!(node.input_socket_count(), 2);
    let mask = node.inputs[1].unwrap();
    assert_eq!(h.studio.graph.attribute_domain(mask), Some(Element::Edge));
    assert_eq!(h.studio.graph.attribute(mask).unwrap().count(), 12);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.selected, [src]);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(h.studio.graph.evaluate_node(id).parts.len(), 12);
}

#[test]
fn editor_adds_both_nodes_and_can_toggle_undo_and_save_fill_caps() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    // Four edges of the lower cube face, in the primitive's edge order.
    let edges = filters::attribute(
        &mut h.studio.graph,
        mesh,
        Element::Edge,
        &[(0, 1.), (1, 1.), (3, 1.), (5, 1.)],
    );
    h.studio.selected = vec![edges];
    h.frame(vec![]);
    let at = h.rect("canvas").center_bottom() - vec2(0., 35.);
    h.tab_search(at, "mesh to curve");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    h.frame(vec![]);
    let profile = h.studio.selected[0];
    assert_eq!(
        h.studio.graph.get(profile).unwrap().inputs,
        [Some(mesh), Some(edges)]
    );
    h.label("Selection");
    let path = poly(&mut h.studio.graph, &[[0., 0., 0.], [0., 0., 3.]], false);
    h.studio.selected = vec![path, profile];
    h.frame(vec![]);
    let converted = h.add("Curve to Mesh");
    h.frame(vec![]);
    h.label("Profile Curve");
    let caps = pos2(1280., h.label("Fill Caps").y);
    assert_eq!(result(&h.studio.graph, converted).topology.faces.len(), 4);
    h.click(caps);
    assert_eq!(result(&h.studio.graph, converted).topology.faces.len(), 6);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(result(&h.studio.graph, converted).topology.faces.len(), 4);
    h.key(Key::Z, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("conversions.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    assert_eq!(result(&loaded.graph, converted).topology.faces.len(), 6);
}

#[test]
fn handles_long_edge_chains_and_refuses_oversized_sweeps_before_allocation() {
    let mut g = Graph::empty();
    let size = 5001;
    let line = ObjMesh::generated(
        (0..size).map(|i| [i as f32, 0., 0.]).collect(),
        vec![],
        (1..size).map(|i| [i - 1, i]).collect(),
        vec![],
        vec![],
    )
    .unwrap();
    let source = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(line)))), None);
    let curve = g.add(Kind::MeshToCurve, Some(source));
    let scene = g.evaluate_node(curve);
    assert_eq!(scene.parts.len(), 1);
    assert_eq!(scene.counts().0, size);
    let mesh = g.add(Kind::CurveToMesh { fill_caps: false }, Some(curve));
    assert!(g.connect(curve, mesh, 1));
    assert!(g.evaluate_node(mesh).parts.is_empty());
    assert!(g.models.error(mesh, 0).unwrap().contains("buffer limit"));
    g.disconnect(mesh, 1);
    assert_eq!(result(&g, mesh).topology.loose.len(), size as usize - 1);
}

fn poly(g: &mut Graph, points: &[[f32; 3]], cyclic: bool) -> NodeId {
    let mut s = Spline::new(SplineType::Polyline);
    s.points.resize(points.len(), s.points[0].clone());
    for (p, &value) in s.points.iter_mut().zip(points) {
        p.position = value;
    }
    s.degree = s.max_degree().min(3);
    s.cyclic = cyclic;
    g.add(Kind::Spline(Arc::new(s)), None)
}

fn square(g: &mut Graph, cyclic: bool) -> NodeId {
    poly(
        g,
        &[[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
        cyclic,
    )
}

pub(super) fn result(g: &Graph, id: NodeId) -> Arc<ObjMesh> {
    let scene = g.evaluate_node(id);
    assert_eq!(scene.parts.len(), 1, "{:?}", g.models.error(id, 0));
    let Primitive::Obj(Some(data)) = &scene.parts[0].shape else {
        panic!()
    };
    data.clone()
}

fn roundtrip(g: &Graph) -> Graph {
    g.validate().unwrap();
    let mut restored: Graph = serde_json::from_slice(&serde_json::to_vec(g).unwrap()).unwrap();
    restored.validate().unwrap();
    restored.normalize_after_load();
    assert_eq!(g, &restored);
    restored
}

#[test]
fn sweep_caps_are_watertight_and_respect_the_path_and_profile_transforms() {
    let mut g = Graph::empty();
    let path = poly(&mut g, &[[0., 0., 0.], [0., 0., 2.], [0., 0., 4.]], false);
    let path = g.add(
        Kind::Transform(Transform {
            translation: [3., 0., 0.],
            ..Default::default()
        }),
        Some(path),
    );
    let mat = Material {
        color: [80, 160, 250],
        ..Default::default()
    };
    let surface = g.add(Kind::Material(mat), Some(path));
    let profile = square(&mut g, true);
    let scaled = g.add(
        Kind::Transform(Transform {
            scale: [0.5, 0.25, 1.],
            ..Default::default()
        }),
        Some(profile),
    );
    let node = g.add_from_selection(Kind::CurveToMesh { fill_caps: false }, &[surface, scaled]);
    assert!(!g.is_curve(node));
    assert_eq!(g.get(node).unwrap().inputs, [Some(surface), Some(scaled)]);
    assert!(!g.get(surface).unwrap().visible && !g.get(scaled).unwrap().visible);
    let open = result(&g, node);
    assert_eq!(open.positions.len(), 12);
    assert_eq!(open.positions[0], [2.5, -0.25, 0.]);
    assert_eq!(open.positions[10], [3.5, 0.25, 4.]);
    assert_eq!(open.topology.faces.len(), 8);
    assert!(Arc::ptr_eq(&open, &result(&g, node)));
    g.get_mut(node).unwrap().kind = Kind::CurveToMesh { fill_caps: true };
    let capped = result(&g, node);
    assert_eq!(capped.topology.faces.len(), 10);
    assert_eq!(capped.topology.edges.len(), 20);
    assert_eq!(g.evaluate_node(node).parts[0].material, mat);
    let mut directed = std::collections::HashSet::new();
    for face in &capped.topology.faces {
        for i in 0..face.len() {
            assert!(directed.insert((face[i], face[(i + 1) % face.len()])));
        }
    }
    assert!(directed.iter().all(|&(a, b)| directed.contains(&(b, a))));
    let sub = g.add(Kind::Subdivision(Default::default()), Some(node));
    assert_eq!(result(&g, sub).topology.faces.len(), 40);
    let g = roundtrip(&g);
    assert_eq!(result(&g, node), capped);
}

#[test]
fn sweeps_close_seams_and_only_cap_open_paths_with_closed_profiles() {
    let mut g = Graph::empty();
    let path = poly(
        &mut g,
        &[[2., 0., 0.], [0., 2., 0.], [-2., 0., 0.], [0., -2., 1.]],
        true,
    );
    let profile = square(&mut g, false);
    let n = g.add_from_selection(Kind::CurveToMesh { fill_caps: true }, &[path, profile]);
    let ribbon = result(&g, n);
    assert_eq!(ribbon.topology.faces.len(), 12);
    assert_eq!(ribbon.positions.len(), 16);
    let Kind::Spline(s) = &mut g.get_mut(profile).unwrap().kind else {
        unreachable!()
    };
    Arc::make_mut(s).cyclic = true;
    let tube = result(&g, n);
    assert_eq!(tube.topology.faces.len(), 16);
    assert_eq!(tube.topology.edges.len(), 32);
    let Kind::Spline(s) = &mut g.get_mut(path).unwrap().kind else {
        unreachable!()
    };
    Arc::make_mut(s).cyclic = false;
    assert_eq!(result(&g, n).topology.faces.len(), 14);
    g.disconnect(n, 1);
    let line = result(&g, n);
    assert_eq!(line.topology.loose, [[0, 1], [1, 2], [2, 3]]);
    assert!(line.topology.faces.is_empty());
    let blank = g.add(Kind::Curve(Default::default()), None);
    assert!(g.connect(blank, n, 1));
    assert!(g.evaluate_node(n).parts.is_empty());
    assert!(g.models.error(n, 0).is_some());
}

#[test]
fn wire_matches_sampled_splines_and_all_joined_profiles_are_swept() {
    let mut g = Graph::empty();
    let paths = SplineType::ALL.map(|kind| g.add(Kind::spline(kind), None));
    let joined = g.add(Kind::JoinCurve, None);
    let n = g.add(Kind::CurveToMesh { fill_caps: true }, Some(joined));
    let wires = g.evaluate_node(n);
    assert_eq!(wires.parts.len(), 4);
    for (path, part) in paths.into_iter().zip(&wires.parts) {
        let Kind::Spline(s) = &g.get(path).unwrap().kind else {
            unreachable!()
        };
        let Primitive::Obj(Some(mesh)) = &part.shape else {
            unreachable!()
        };
        let controls = s
            .points
            .iter()
            .map(|p| Vec3::from(p.position))
            .collect::<Vec<_>>();
        let expected = s.sample(&controls);
        assert!(
            expected
                .iter()
                .map(|p| p.to_array())
                .eq(mesh.positions.iter().copied())
        );
        assert_eq!(mesh.topology.loose.len(), expected.len() - 1);
    }
    let a = square(&mut g, true);
    let b = poly(&mut g, &[[0., 0., 0.], [0., 0., 1.]], false);
    let profiles = g.add(Kind::JoinCurve, None);
    assert_eq!(g.get(profiles).unwrap().inputs, [Some(a), Some(b), None]);
    assert!(g.connect(profiles, n, 1));
    let pairs = g.evaluate_node(n);
    assert_eq!(pairs.parts.len(), 8);
    assert!(
        pairs
            .parts
            .iter()
            .all(|p| p.owner == n && p.spline.is_none())
    );
    let mut keys = std::collections::BTreeSet::new();
    assert!(pairs.parts.iter().all(|p| keys.insert(p.key.clone())));
    roundtrip(&g);
}

#[test]
fn mesh_paths_split_at_junctions_preserve_cycles_and_use_nonzero_edge_weights() {
    let mut g = Graph::empty();
    let mesh = ObjMesh::generated(
        (0..10).map(|i| [i as f32, 0., 0.]).collect(),
        vec![],
        vec![
            [0, 1],
            [1, 2],
            [2, 3],
            [2, 4],
            [5, 6],
            [6, 7],
            [7, 8],
            [8, 5],
        ],
        vec![],
        vec![],
    )
    .unwrap();
    let src = g.add(Kind::Source(Primitive::Obj(Some(Arc::new(mesh)))), None);
    let field = filters::attribute(&mut g, src, Element::Edge, &[(0, 1.), (1, 0.25), (3, 1.)]);
    let n = g.add(Kind::MeshToCurve, Some(field));
    assert!(g.is_curve(n));
    assert_eq!(g.get(n).unwrap().inputs, [Some(src), Some(field)]);
    let partial = g.evaluate_node(n);
    assert_eq!(partial.parts.len(), 1);
    let path = partial.parts[0].spline.as_ref().unwrap();
    assert_eq!(path.kind, SplineType::Polyline);
    assert!(!path.cyclic);
    assert_eq!(
        path.points
            .iter()
            .map(|p| p.position[0] as u32)
            .collect::<Vec<_>>(),
        [0, 1, 2, 4]
    );
    let empty = g.add(Kind::attribute(Element::Edge), Some(src));
    assert!(g.connect(empty, n, 1));
    assert!(g.evaluate_node(n).parts.is_empty());
    assert!(g.models.error(n, 0).is_none());
    g.disconnect(n, 1);
    let all = g.evaluate_node(n);
    assert_eq!(all.parts.len(), 4);
    assert_eq!(all.counts().0, 11);
    assert_eq!(
        all.parts
            .iter()
            .filter(|p| p.spline.as_ref().unwrap().cyclic)
            .count(),
        1
    );
    let wires = g.add(Kind::CurveToMesh { fill_caps: false }, Some(n));
    let out = g.evaluate_node(wires);
    let mesh = MeshCache::default().update(&out, None);
    assert_eq!(mesh.edges.len(), 16);
    roundtrip(&g);
}

#[test]
fn conversions_enforce_socket_types_and_cut_incompatible_wires_on_delete() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let wrong = filters::attribute(&mut g, cube, Element::Vertex, &[(0, 1.)]);
    let other = g.add(Kind::Source(Primitive::CUBE), None);
    let unrelated = filters::attribute(&mut g, other, Element::Edge, &[(0, 1.)]);
    let curve = g.add(Kind::MeshToCurve, Some(cube));
    assert_eq!(g.evaluate_node(curve).parts.len(), 12);
    assert!(!g.connect(wrong, curve, 1));
    assert!(g.connect(unrelated, curve, 1));
    assert!(g.evaluate_node(curve).parts.is_empty());
    g.disconnect(curve, 1);
    let path = g.add(Kind::Transform(Default::default()), Some(curve));
    let mesh = g.add(Kind::CurveToMesh { fill_caps: false }, Some(path));
    assert!(!g.connect(mesh, curve, 0));
    assert!(!g.connect(cube, mesh, 1));
    assert!(!g.connect(cube, path, 0));
    assert!(!g.connect(path, curve, 0));
    let moved = g.add(Kind::Material(Default::default()), Some(mesh));
    let f = g.add(Kind::curve_attribute(CurveDomain::Point), Some(curve));
    let mut bad = roundtrip(&g);
    bad.get_mut(mesh).unwrap().inputs[1] = Some(other);
    assert!(bad.validate().is_err());
    g.remove(&[mesh, curve]);
    assert_eq!(g.get(moved).unwrap().inputs, [None]);
    assert_eq!(g.get(f).unwrap().inputs, [None]);
    g.validate().unwrap();
}
