use super::*;
use crate::{modeling::Solidify, viewport::Mode};
use modifiers::closed;

const PANEL: &str = "v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nf 1 2 3 4\n";

fn solid(thickness: f32, offset: f32) -> Kind {
    Kind::Solidify(Solidify { thickness, offset })
}

#[test]
fn face_menu_captures_a_single_face_without_moving_its_neighbors() {
    let mut h = transforms::cube();
    let before = h.studio.graph.clone();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    h.key(Key::F, Modifiers::CTRL);
    h.click(h.label("Solidify"));
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let g = &h.studio.graph;
    let node = g.get(id).unwrap();
    assert_eq!(g.nodes.len(), 3);
    assert_eq!(node.kind, solid(0.01, -1.));
    assert_eq!(node.inputs[0], Some(cube));
    assert!(node.visible && !g.get(cube).unwrap().visible);
    let mask = node.inputs[1].unwrap();
    assert_eq!(g.attribute_domain(mask), Some(Element::Face));
    assert_eq!(g.attribute(mask).unwrap().count(), 1);
    assert_eq!(g.get(mask).unwrap().inputs, [Some(cube)]);
    assert_eq!(counts(g, id), [16, 24, 11]);
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert_eq!(h.studio.objects.domain(id), Element::Face);
    assert_eq!(h.studio.objects.count(), 6);
    let base = MeshCache::default().update(&g.evaluate_node(cube), None);
    let data = output(g, id);
    for (i, p) in base.vertices.iter().enumerate() {
        assert_eq!(data.positions[i], p.position);
    }
    let old = g
        .attribute(mask)
        .unwrap()
        .parts
        .values()
        .next()
        .unwrap()
        .elements[0] as usize;
    for (i, f) in base.faces.iter().enumerate() {
        if i != old {
            assert_eq!(data.topology.faces[i].as_slice(), f);
        } else {
            assert!(data.topology.faces[i].iter().all(|&v| v >= 8));
        }
    }
    let after = g.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
    assert_eq!(h.studio.objects.count(), 6);
}

#[test]
fn face_menu_six_saves_both_parameters_and_the_converted_face_mask() {
    let (mut h, _) = edit_edges(PANEL);
    h.key(Key::F, Modifiers::CTRL);
    h.key(Key::Num6, Modifiers::NONE);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let mask = h.studio.graph.get(id).unwrap().inputs[1].unwrap();
    assert_eq!(h.studio.graph.attribute_domain(mask), Some(Element::Face));
    for (field, input) in [("Thickness", "-1/4"), ("Offset", "0.5")] {
        h.click(pos2(1280., h.label(field).y));
        h.frame(vec![Event::Text(input.to_owned())]);
        h.key(Key::Enter, Modifiers::NONE);
    }
    let data = output(&h.studio.graph, id);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, solid(-0.25, 0.5));
    assert_eq!(h.studio.objects.count(), 6);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solid.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, solid(-0.25, 0.5));
    assert_eq!(output(&h.studio.graph, id), data);
    assert_eq!(h.studio.objects.count(), 6);
    for name in ["Thickness", "Offset"] {
        h.frame(vec![Event::PointerMoved(h.label(name))]);
        h.key(Key::Backspace, Modifiers::NONE);
    }
    assert_eq!(h.studio.graph.get(id).unwrap().kind, solid(0.01, -1.));
}

#[test]
fn both_borders_of_a_ring_are_closed_and_ngons_keep_their_corners() {
    let mut g = Graph::empty();
    let source = imported(
        &mut g,
        "v -2 -2 0\nv 2 -2 0\nv 2 2 0\nv -2 2 0\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n",
    );
    let id = g.add(solid(0.5, 0.), Some(source));
    assert_eq!(counts(&g, id), [16, 32, 16]);
    closed(&output(&g, id));
    let polygon = imported(
        &mut g,
        "v -1 -1 0\nv 1 -1 0\nv 2 1 0\nv 0 2 0\nv -2 1 0\nv -2 -2 0\nl 1 6\nf 1 2 3 4 5\n",
    );
    let shell = g.add(solid(0.5, 0.), Some(polygon));
    let data = output(&g, shell);
    assert_eq!(counts(&g, shell), [12, 16, 7]);
    assert_eq!(data.positions[0], [-1., -1., 0.]);
    assert_eq!(data.topology.loose, output(&g, polygon).topology.loose);
    assert_eq!(data.topology.faces[0].len(), 5);
    assert_eq!(data.topology.faces[1].len(), 5);
    assert!(data.topology.faces[2..].iter().all(|face| face.len() == 4));
}

#[test]
fn point_contacts_are_split_and_invalid_selections_leave_the_graph_unchanged() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv -1 0 0\nv 0 -1 0\nf 1 2 3\nf 1 4 5\n",
    );
    let edges = filters::attribute(&mut g, src, Element::Edge, &[(0, 1.)]);
    let id = g.add(solid(0.25, -1.), Some(src));
    assert!(!g.connect(edges, id, 1));
    assert_eq!(counts(&g, id), [12, 18, 10]);
    closed(&output(&g, id));
    for obj in [
        "v 0 0 0\nv 1 0 0\nv 2 0 0\nf 1 2 3\n",
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 -1 0\nf 1 2 3\nf 1 2 4\n",
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 -1 0\nv 0 0 1\nf 1 2 3\nf 2 1 4\nf 1 2 5\n",
    ] {
        let (mut h, src) = edit_edges(obj);
        let before = h.studio.graph.clone();
        h.key(Key::F, Modifiers::CTRL);
        h.key(Key::Num6, Modifiers::NONE);
        assert_eq!(h.studio.graph, before);
        assert_eq!(h.studio.selected, [src]);
        assert!(!h.studio.objects.busy());
    }
}

#[test]
fn signed_thickness_and_offset_reuse_the_shell_and_zero_passes_through() {
    let mut g = Graph::empty();
    let src = imported(&mut g, PANEL);
    let original = output(&g, src);
    let id = g.add(solid(0.4, -1.), Some(src));
    let first = output(&g, id);
    assert_eq!(counts(&g, id), [8, 12, 6]);
    for (thickness, offset, front, back) in [
        (0.4, -1., 0., -0.4),
        (0.4, 0., 0.2, -0.2),
        (0.4, 1., 0.4, 0.),
        (-0.4, -1., 0.4, 0.),
        (-0.4, 0.5, 0.1, -0.3),
        (0.4, -1., 0., -0.4),
    ] {
        g.get_mut(id).unwrap().kind = solid(thickness, offset);
        let data = output(&g, id);
        assert!(Arc::ptr_eq(&data.topology, &first.topology));
        assert_eq!(data, output(&g.clone(), id));
        closed(&data);
        for (i, p) in data.positions.iter().enumerate() {
            let z = if i < 4 { front } else { back };
            assert!((p[2] - z).abs() < 1e-6);
        }
        let center = Vec3::new(1., 0.5, (front + back) * 0.5);
        for f in &data.topology.faces {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(data.positions[f[i] as usize]));
            assert!((b - a).cross(c - a).dot(a - center) > 0.);
        }
    }
    g.get_mut(id).unwrap().kind = solid(0., 0.);
    assert!(Arc::ptr_eq(&output(&g, id), &original));
    g.get_mut(id).unwrap().kind = solid(0.4, -1.);
    assert_eq!(output(&g, id), first);
    for invalid in [solid(f32::NAN, 0.), solid(1., 1.1)] {
        g.get_mut(id).unwrap().kind = invalid;
        assert!(g.validate().is_err());
    }
}

#[test]
fn connected_faces_share_a_fold_and_only_perimeter_edges_get_walls() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nv 2 0 2\nv 2 1 2\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\nf 2/1 5/2 6/3 3/4\n",
    );
    let id = g.add(solid(0.5, 0.), Some(src));
    let data = output(&g, id);
    assert_eq!(counts(&g, id), [12, 20, 10]);
    closed(&data);
    for p in [
        [1.75, 0., 0.25],
        [2.25, 0., -0.25],
        [1.75, 1., 0.25],
        [2.25, 1., -0.25],
    ] {
        assert!(
            data.positions
                .iter()
                .any(|&v| Vec3::from(v).abs_diff_eq(Vec3::from(p), 1e-5))
        );
    }
    assert_eq!(&data.uv_faces[..2], &output(&g, src).uv_faces);
    assert_eq!(data.uv_faces.len(), 10);
    assert_eq!(&data.uv_faces[2][..], &[Some(0), Some(3), Some(2), Some(1)]);
    assert!(data.uv_faces.iter().flatten().all(Option::is_some));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("folded.obj");
    let save = g.add(Kind::SaveObj(None), Some(id));
    g.save_obj(save, &path).unwrap();
    let loaded = imported(&mut g, &fs::read_to_string(path).unwrap());
    assert_eq!(output(&g, loaded).topology, data.topology);
    assert_eq!(output(&g, loaded).uv_faces, data.uv_faces);
}

#[test]
fn closed_cube_gets_two_oppositely_wound_surfaces_and_no_internal_walls() {
    let mut h = transforms::cube();
    h.tab_search(pos2(1280., 370.), "solidify");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(pos2(1200., 340.));
    let id = h.studio.selected[0];
    let g = &mut h.studio.graph;
    assert_eq!(g.get(id).unwrap().kind, solid(0.01, -1.));
    g.get_mut(id).unwrap().kind = solid(0.25, -1.);
    let data = output(g, id);
    assert_eq!(counts(g, id), [16, 24, 12]);
    closed(&data);
    for (i, p) in data.positions.iter().enumerate() {
        let size = if i < 8 { 1. } else { 0.75 };
        assert!(Vec3::from(*p).abs().abs_diff_eq(Vec3::splat(size), 1e-6));
    }
    for (i, f) in data.topology.faces.iter().enumerate() {
        let [a, b, c] = [0, 1, 2].map(|j| Vec3::from(data.positions[f[j] as usize]));
        assert_eq!((b - a).cross(c - a).dot(a) > 0., i < 6);
    }
}
