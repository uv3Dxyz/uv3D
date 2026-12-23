use super::*;
use crate::{
    modeling::{LoopCut, Method, Subdivision},
    viewport::{MeshCache, ranges},
};
use glam::Vec3;
use std::{fs, sync::Arc};

mod background;
mod bridge;
mod cage;
mod cleanup;
mod corrective;
mod creases;
mod fill;
mod fix_symmetry;
mod grid_fill;
mod laplacian;
mod modifiers;
mod ngons;
mod poke;
mod resample;
mod shrinkwrap;
mod smooth_mesh;
mod solidify;
mod subset;
mod surface;
mod transfer;
mod triangles;
mod uv;

fn subdivide(method: Method, levels: u32) -> Kind {
    Kind::Subdivision(Subdivision { method, levels })
}

fn loop_cut(cuts: u32, slide: f32) -> Kind {
    Kind::LoopCut(LoopCut {
        cuts,
        slide,
        ..Default::default()
    })
}

#[test]
fn sliding_a_loop_reuses_topology_and_matches_a_fresh_mesh() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let cut = g.add(loop_cut(1, 0.), Some(cube));
    let mut cache = MeshCache::default();
    let first = cache.update(&g.evaluate_node(cut), None);
    g.get_mut(cut).unwrap().kind = loop_cut(1, 0.5);
    let scene = g.evaluate_node(cut);
    let slid = cache.update(&scene, None);
    let fresh = MeshCache::default().update(&scene, None);
    assert!(Arc::ptr_eq(&first.edges, &slid.edges));
    assert!(Arc::ptr_eq(&first.faces, &slid.faces));
    assert_ne!(
        first.vertices.last().unwrap().position,
        slid.vertices.last().unwrap().position
    );
    assert_eq!(slid.vertices.len(), fresh.vertices.len());
    for (a, b) in slid.vertices.iter().zip(&fresh.vertices) {
        assert_eq!(a.position, b.position);
        assert_eq!(a.normal, b.normal);
    }
}

fn counts(g: &Graph, id: NodeId) -> [usize; 3] {
    let scene = g.evaluate_node(id);
    Element::ALL.map(|domain| ranges(&scene).map(|p| p.len(domain)).sum())
}

fn output(g: &Graph, id: NodeId) -> Arc<crate::obj::ObjMesh> {
    let scene = g.evaluate_node(id);
    let Primitive::Obj(Some(ref data)) = scene.parts[0].shape else {
        panic!("expected a generated polygon mesh")
    };
    data.clone()
}

fn imported(g: &mut Graph, text: &str) -> NodeId {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("poly.obj");
    fs::write(&path, text).unwrap();
    let src = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(src, &path).unwrap();
    src
}

fn edit_edges(text: &str) -> (Harness, NodeId) {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let id = imported(&mut h.studio.graph, text);
    h.studio.selected = vec![id];
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    (h, id)
}

#[test]
fn cube_subdivision_reuses_edges_and_applies_catmull_clark_stencils() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let sub = g.add(Kind::Subdivision(Default::default()), Some(cube));
    assert!(!g.get(cube).unwrap().visible);
    assert_eq!(g.evaluate().parts[0].owner, sub);
    assert_eq!(counts(&g, sub), [26, 48, 24]);
    assert!(g.evaluate_node(sub).parts[0].material.smooth);
    let data = output(&g, sub);
    assert!(Arc::ptr_eq(&data, &output(&g, sub)));
    assert!(Vec3::from(data.positions[0]).abs_diff_eq(Vec3::splat(-5.) / 9., 1e-6));
    assert_eq!(data.positions[8], [0., -0.75, -0.75]);
    assert_eq!(data.positions[20], [0., 0., -1.]);
    g.get_mut(sub).unwrap().kind = subdivide(Method::Simple, 1);
    assert!(!g.evaluate_node(sub).parts[0].material.smooth);
    let simple = output(&g, sub);
    assert_eq!(simple.positions[0], [-1.; 3]);
    assert_eq!(simple.positions[8], [0., -1., -1.]);
    assert_eq!(simple.topology, data.topology);
    g.get_mut(sub).unwrap().kind = subdivide(Method::CatmullClark, 2);
    assert_eq!(counts(&g, sub), [98, 192, 96]);
    let before = output(&g, sub).positions[0][0];
    g.get_mut(cube).unwrap().kind = Kind::Source(Primitive::Cube { size: 4. });
    assert_eq!(output(&g, sub).positions[0][0], 2. * before);
    g.get_mut(sub).unwrap().kind = subdivide(Method::Simple, 0);
    assert_eq!(counts(&g, sub), [8, 12, 6]);
    assert!(g.validate().is_ok());
}

#[test]
fn loop_cut_follows_all_three_cube_directions_with_consistent_slide_and_winding() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let cut = g.add(loop_cut(2, 0.5), Some(cube));
    assert!(!g.evaluate_node(cut).parts[0].material.smooth);
    for axis in 0..3 {
        let Kind::LoopCut(c) = &mut g.get_mut(cut).unwrap().kind else {
            unreachable!()
        };
        c.edge = axis as u32 + 1;
        assert_eq!(counts(&g, cut), [16, 28, 14]);
        let mesh = output(&g, cut);
        for pair in mesh.positions[8..].as_chunks::<2>().0 {
            assert!(pair[0][axis].abs() < 1e-6);
            assert!((pair[1][axis] - 2. / 3.).abs() < 1e-6);
        }
        for face in &mesh.topology.faces {
            let [a, b, c, d] = <[u32; 4]>::try_from(face.as_slice())
                .unwrap()
                .map(|i| Vec3::from(mesh.positions[i as usize]));
            assert!((b - a).cross(c - a).dot(a) > 0.);
            assert!((c - a).cross(d - a).dot(a) > 0.);
        }
    }
    assert_eq!(counts(&g, cube), [8, 12, 6]);
    g.get_mut(cut).unwrap().kind = loop_cut(1, 0.);
    assert_eq!(counts(&g, cut), [12, 20, 10]);
    g.remove(&[cut]);
    assert!(g.get(cube).unwrap().visible);
}

#[test]
fn loop_cut_ends_in_a_triangle_and_preserves_a_uv_seam() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt 0.2 0.5\nvt 0.6 0.5\nf 1/1 2/2 3/3 4/4\nf 4/5 3/6 5/1",
    );
    let cut = g.add(loop_cut(1, 0.), Some(src));
    let out = output(&g, cut);
    assert_eq!(counts(&g, cut), [7, 10, 4]);
    assert_eq!(out.topology.triangles, 6);
    assert!(out.uv.contains(&[0.5, 1.]));
    assert!(out.uv.contains(&[0.4, 0.5]));
    assert_eq!(out.uv_faces.len(), 4);
    assert!(out.uv_faces.iter().flatten().all(Option::is_some));
    for slide in [0.7, -0.5, 0.] {
        g.get_mut(cut).unwrap().kind = loop_cut(1, slide);
        let changed = output(&g, cut);
        assert!(Arc::ptr_eq(&changed.topology, &out.topology));
        // A cloned graph has no caches and must agree with the interactive update.
        assert_eq!(changed, output(&g.clone(), cut));
    }
    assert_eq!(output(&g, cut), out);
    let sub = g.add(subdivide(Method::Simple, 1), Some(cut));
    assert_eq!(counts(&g, sub), [21, 34, 14]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refined.obj");
    let save = g.add(Kind::SaveObj(None), Some(sub));
    g.save_obj(save, &path).unwrap();
    let other = g.add(Kind::Source(Primitive::Obj(None)), None);
    g.load_obj(other, &path).unwrap();
    let new = output(&g, other);
    let original = output(&g, sub);
    assert_eq!(new.topology, original.topology);
    assert_eq!(new.uv_faces, original.uv_faces);
    assert_eq!(new.uv, original.uv);
}

#[test]
fn opposing_face_winding_shares_uv_indices_for_every_cut() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 2 0\nv 1 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nvt 1 1\nvt 0 2\nvt 1 2\nf 1/1 2/2 3/4 4/3\nf 3/4 4/3 5/5 6/6",
    );
    let cut = g.add(loop_cut(8, -0.64), Some(src));
    let sub = g.add(subdivide(Method::Simple, 1), Some(cut));
    for id in [cut, sub] {
        let out = output(&g, id);
        assert_eq!(out.uv.len(), out.positions.len());
        for (face, tex) in out.topology.faces.iter().zip(&out.uv_faces) {
            for (&p, &t) in face.iter().zip(tex) {
                let [x, y, _] = out.positions[p as usize];
                assert_eq!(out.uv[t.unwrap() as usize], [x, y]);
            }
        }
    }
}

#[test]
fn non_manifold_cut_does_not_leave_a_partial_ring() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 2 0\nv 0 1 1\nf 1 2 3 4\nf 4 3 5\nf 3 4 6",
    );
    let cut = g.add(loop_cut(2, 0.), Some(src));
    let mut before = g.evaluate_node(src);
    let result = g.models.evaluate(
        g.get(cut).unwrap(),
        &mut before.parts[0],
        0,
        &graph::ModelInputs::Selection(None),
        0,
    );
    assert!(result.unwrap_err().contains("non-manifold"));
    assert!(Arc::ptr_eq(&output(&g, src), &output(&g, cut)));
}

#[test]
fn triangle_boundary_and_unsupported_cuts_leave_the_input_usable() {
    let mut g = Graph::empty();
    let triangle = imported(&mut g, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3");
    let cut = g.add(loop_cut(1, 0.), Some(triangle));
    assert_eq!(counts(&g, cut), [3, 3, 1]);
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(cut));
    assert_eq!(counts(&g, sub), [7, 9, 3]);
    assert_eq!(output(&g, sub).positions[0], [0.125, 0.125, 0.]);
    g.disconnect(cut, 0);
    assert!(g.evaluate_node(sub).parts.is_empty());
    assert!(g.connect(triangle, cut, 0));
    assert!(!g.connect(sub, cut, 0));
}

#[test]
fn modifiers_compose_with_joins_masked_edits_transforms_and_project_reload() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let mask = filters::attribute(g, cube, Element::Vertex, &[(0, 1.)]);
    let moved = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 2.],
            ..Default::default()
        }),
        Some(mask),
    );
    let sub = g.add(subdivide(Method::Simple, 1), Some(moved));
    assert_eq!(output(g, sub).positions[0], [-1., -1., 1.]);
    assert_eq!(output(g, sub).positions[8], [0., -1., 0.]);
    let second = g.add(Kind::Source(Primitive::CUBE), None);
    g.get_mut(second).unwrap().position[0] = 500.;
    let join = g.add(Kind::JoinMesh, None);
    let cut = g.add(
        Kind::LoopCut(LoopCut {
            part: 2,
            ..Default::default()
        }),
        Some(join),
    );
    let scene = g.evaluate_node(cut);
    assert_eq!(scene.parts.len(), 2);
    assert_eq!(scene.parts[0].shape.counts(), (26, 48));
    assert_eq!(scene.parts[1].shape.counts(), (12, 20));
    let mask = filters::attribute(g, cut, Element::Vertex, &[(8, 0.5)]);
    let t = g.add(
        Kind::Transform(Transform {
            translation: [0., 4., 0.],
            ..Default::default()
        }),
        Some(mask),
    );
    let scene = g.evaluate_node(t);
    let mesh = MeshCache::default().update(&scene, None);
    assert_eq!(mesh.vertices[26 + 8].position, [0., 1., -1.]);
    let copy = g.duplicate(&[cut, mask, t]);
    assert_eq!(
        g.get(copy[2]).unwrap().inputs,
        [Some(copy[0]), Some(copy[1])]
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mod.uv");
    h.studio.save_project(&file).unwrap();
    h.studio.load_project(&file).unwrap();
    assert_eq!(h.studio.graph.evaluate_node(t).parts, scene.parts);
    assert_eq!(counts(&h.studio.graph, copy[2]), [38, 68, 34]);
}

#[test]
fn menus_expose_methods_numeric_fields_and_active_edge() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.click(pos2(434., 426.));
    let active = h
        .studio
        .objects
        .active_edge(&h.studio.graph.evaluate_node(cube), cube)
        .unwrap();
    let cut = h.add("Loop Cut");
    let Kind::LoopCut(c) = h.studio.graph.get(cut).unwrap().kind else {
        panic!()
    };
    assert_eq!((c.part, c.edge), active);
    h.label("Pick Edge");
    h.frame(vec![
        Event::PointerMoved(pos2(1280., h.label("Cuts").y)),
        Event::Paste("2+1".into()),
    ]);
    assert_eq!(counts(&h.studio.graph, cut), [20, 36, 18]);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(counts(&h.studio.graph, cut), [12, 20, 10]);
    let sub = h.add("Subdivision");
    assert_eq!(
        h.studio.graph.get(sub).unwrap().inputs,
        [Some(cut), None, None]
    );
    h.click(h.label("Catmull-Clark"));
    h.click(h.label("Simple"));
    assert_eq!(
        h.studio.graph.get(sub).unwrap().kind,
        subdivide(Method::Simple, 1)
    );
    h.frame(vec![
        Event::PointerMoved(pos2(1280., h.label("Levels").y)),
        Event::Paste("2".into()),
    ]);
    assert_eq!(counts(&h.studio.graph, sub), [162, 320, 160]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(
        h.studio.graph.get(sub).unwrap().kind,
        subdivide(Method::Simple, 1)
    );
}

#[test]
fn viewport_ring_preview_confirms_with_wheel_input_retargets_and_cancels() {
    let mut h = transforms::cube();
    let before = h.studio.graph.clone();
    let top = pos2(430., 445.);
    h.frame(vec![Event::PointerMoved(top)]);
    h.key(Key::R, Modifiers::CTRL);
    assert!(h.studio.objects.picking_cut());
    h.label("Click to confirm");
    assert_eq!(h.studio.graph, before);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.objects.busy());
    assert_eq!(h.studio.graph, before);
    h.key(Key::R, Modifiers::CTRL);
    h.frame(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., 30.),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    }]);
    h.click(top);
    h.frame(vec![]);
    let cut = h.studio.selected[0];
    assert!(!h.studio.objects.busy());
    let Kind::LoopCut(settings) = h.studio.graph.get(cut).unwrap().kind else {
        panic!()
    };
    assert_eq!(settings.cuts, 2);
    assert_eq!(counts(&h.studio.graph, cut), [16, 28, 14]);
    h.click(h.label("Pick Edge"));
    assert!(h.studio.objects.picking_cut());
    h.click(pos2(311., 540.));
    let Kind::LoopCut(revised) = h.studio.graph.get(cut).unwrap().kind else {
        panic!()
    };
    assert_ne!(settings.edge, revised.edge);
    assert_eq!(revised.cuts, 2);
    assert_eq!(h.studio.graph.nodes.len(), 2);
    h.click(h.label("Pick Edge"));
    h.drag(PointerButton::Secondary, top, top);
    assert_eq!(
        h.studio.graph.get(cut).unwrap().kind,
        Kind::LoopCut(revised)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(
        h.studio.graph.get(cut).unwrap().kind,
        Kind::LoopCut(settings)
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn procedural_tube_and_nested_ring_cuts_are_closed() {
    let mut g = Graph::empty();
    let tube = Tube {
        segments: 10,
        sides: 6,
        ..Tube::TORUS
    };
    let src = g.add(Kind::Source(Primitive::Tube(tube)), None);
    let cut = g.add(loop_cut(2, -0.5), Some(src));
    assert_eq!(counts(&g, cut), [72, 144, 72]);
    let sub = g.add(subdivide(Method::CatmullClark, 1), Some(cut));
    assert_eq!(counts(&g, sub), [288, 576, 288]);
    let mut faces = std::collections::BTreeMap::new();
    for face in &output(&g, sub).topology.faces {
        let [a, b, c, d] = <[u32; 4]>::try_from(face.as_slice()).unwrap();
        for (u, v) in [(a, b), (b, c), (c, d), (d, a)] {
            *faces.entry((u.min(v), u.max(v))).or_insert(0) += 1;
        }
    }
    assert!(faces.values().all(|&n| n == 2));
}

#[test]
fn edit_mode_cut_selects_new_edges_and_accepts_a_transform() {
    let mut h = transforms::cube();
    let top = pos2(430., 445.);
    h.frame(vec![Event::PointerMoved(top)]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::R, Modifiers::CTRL);
    h.click(top);
    h.frame(vec![]);
    let cut = h.studio.selected[0];
    assert!(matches!(
        h.studio.graph.get(cut).unwrap().kind,
        Kind::LoopCut(_)
    ));
    assert!(h.studio.objects.editing(cut));
    assert_eq!(h.studio.objects.domain(cut), Element::Edge);
    assert_eq!(h.studio.objects.count(), 4);
    let scene = h.studio.graph.evaluate_node(cut);
    let data = h.studio.objects.capture(&scene, cut, false);
    assert_eq!(&*data.parts[&scene.parts[0].key].vertices, &[8, 9, 10, 11]);
    h.key(Key::G, Modifiers::NONE);
    h.key(Key::X, Modifiers::NONE);
    h.frame(vec![Event::Text("0.25".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let scene = h.studio.graph.evaluate();
    let mesh = MeshCache::default().update(&scene, None);
    for v in &mesh.vertices[8..] {
        assert!((v.position[0] - 0.25).abs() < 1e-6);
    }
}

#[test]
fn reject_invalid_parameters_and_skip_oversized_refinement() {
    let mut g = Graph::empty();
    let src = g.add(Kind::Source(Primitive::Tube(Tube::KNOT)), None);
    let node = g.add(subdivide(Method::Simple, 6), Some(src));
    let mut before = g.evaluate_node(src);
    let result = g.models.evaluate(
        g.get(node).unwrap(),
        &mut before.parts[0],
        0,
        &graph::ModelInputs::Selection(None),
        0,
    );
    assert!(result.unwrap_err().contains("buffer limit"));
    assert_eq!(g.evaluate_node(node).counts(), before.counts());
    for bad in [
        subdivide(Method::Simple, 7),
        loop_cut(0, 0.),
        loop_cut(1, 1.),
        loop_cut(1, f32::NAN),
    ] {
        g.get_mut(node).unwrap().kind = bad;
        assert!(g.validate().is_err());
    }
}
