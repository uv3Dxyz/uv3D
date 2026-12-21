use super::*;
use crate::{modeling::GridFill, viewport::Mode};
use Element::*;
use std::fmt::Write;

fn grid(span: u32, offset: i32) -> Kind {
    Kind::GridFill(GridFill { span, offset })
}

fn circle(n: usize) -> String {
    let mut obj = String::new();
    for i in 0..n {
        let angle = std::f64::consts::TAU * i as f64 / n as f64;
        writeln!(obj, "v {} {} 0", angle.cos(), angle.sin()).unwrap();
    }
    obj.push('l');
    for i in 1..=n {
        write!(obj, " {i}").unwrap();
    }
    obj.push_str(" 1\n");
    obj
}

#[test]
fn face_menu_saves_the_original_edges_and_undo_restores_the_selection() {
    let (mut h, src) = edit_edges(&circle(12));
    let before = h.studio.graph.clone();
    let camera = h.studio.camera.clone();
    h.key(Key::F, Modifiers::CTRL);
    assert!(h.studio.objects.menu_open());
    h.label("Face");
    h.label("Grid Fill");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.graph, before);
    assert!(!h.studio.objects.busy());
    h.key(Key::F, Modifiers::CTRL);
    h.click(h.label("Grid Fill"));
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let g = &h.studio.graph;
    assert_eq!(g.nodes.len(), 3);
    let node = g.get(id).unwrap();
    assert_eq!(node.kind, grid(0, 0));
    assert_eq!(node.inputs[0], Some(src));
    assert!(node.visible && !g.get(src).unwrap().visible);
    let mask = node.inputs[1].unwrap();
    assert_eq!(g.attribute_domain(mask), Some(Edge));
    assert_eq!(g.attribute(mask).unwrap().count(), 12);
    assert_eq!(g.get(mask).unwrap().inputs, [Some(src)]);
    assert_eq!(counts(g, id), [16, 24, 9]);
    h.label("3 × 3 quads");
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert_eq!(h.studio.objects.domain(id), Face);
    assert_eq!(h.studio.objects.count(), 9);
    assert!(h.studio.camera == camera);
    let after = g.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.selected, [src]);
    assert_eq!(h.studio.objects.count(), 12);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
    assert_eq!(h.studio.selected, [id]);
    assert_eq!(h.studio.objects.count(), 9);
}

#[test]
fn span_and_offset_change_topology_and_survive_reopening() {
    let (mut h, _) = edit_edges(&circle(12));
    h.key(Key::Num1, Modifiers::NONE);
    h.key(Key::F, Modifiers::CTRL);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let mask = h.studio.graph.get(id).unwrap().inputs[1].unwrap();
    assert_eq!(h.studio.graph.attribute_domain(mask), Some(Edge));
    for (name, value) in [("Span", "2"), ("Offset", "-1")] {
        h.click(pos2(1280., h.label(name).y));
        h.frame(vec![Event::Text(value.to_owned())]);
        h.key(Key::Enter, Modifiers::NONE);
    }
    assert_eq!(h.studio.graph.get(id).unwrap().kind, grid(2, -1));
    assert_eq!(counts(&h.studio.graph, id), [15, 22, 8]);
    h.label("2 × 4 quads");
    assert_eq!(h.studio.objects.count(), 8);
    let data = output(&h.studio.graph, id);
    assert_eq!(data.topology.faces[0][0], 11);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(output(&h.studio.graph, id).topology.faces[0][0], 0);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::Y, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grid.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(output(&h.studio.graph, id), data);
    assert_eq!(h.studio.objects.count(), 8);
    h.frame(vec![Event::PointerMoved(h.label("Span"))]);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, grid(0, -1));
    assert_eq!(h.studio.objects.count(), 9);
}

#[test]
fn even_rings_preserve_every_boundary_edge_and_form_only_quads() {
    for n in (4..=24).step_by(2) {
        let mut g = Graph::empty();
        let src = imported(&mut g, &circle(n));
        let original = output(&g, src);
        let id = g.add(grid(0, 0), Some(src));
        for width in 1..n / 2 {
            let height = n / 2 - width;
            g.get_mut(id).unwrap().kind = grid(width as u32, 1);
            let data = output(&g, id);
            assert_eq!(data.topology.faces.len(), width * height);
            assert_eq!(data.positions.len(), (width + 1) * (height + 1));
            assert_eq!(&data.positions[..n], &original.positions);
            assert!(data.topology.loose.is_empty());
            assert!(data.topology.faces.iter().all(|f| f.len() == 4));
            for i in 0..n {
                let edge = [i as u32, ((i + 1) % n) as u32];
                assert!(data.topology.edges.contains(&edge));
            }
            assert!(Arc::ptr_eq(&data, &output(&g, id)));
            g.get_mut(id).unwrap().kind = grid(width as u32, 1 - n as i32);
            assert_eq!(output(&g, id), data);
        }
    }
}

#[test]
fn automatic_span_finds_rectangle_corners_and_two_sides_reuse_existing_rails() {
    let mut g = Graph::empty();
    // The first point is midway along one side. The boundary runs clockwise.
    let src = imported(
        &mut g,
        "v 2 0 0\nv 1 0 0\nv 0 0 0\nv 0 1 0\nv 0 2 0\nv 1 2 0\nv 2 2 0\nv 3 2 0\nv 4 2 0\nv 4 1 0\nv 4 0 0\nv 3 0 0\nl 1 2 3 4 5 6 7 8 9 10 11 12 1\n",
    );
    let id = g.add(grid(0, 0), Some(src));
    assert_eq!(counts(&g, id), [15, 22, 8]);
    let data = output(&g, id);
    for x in 1..=3 {
        assert!(data.positions.contains(&[x as f32, 1., 0.]));
    }
    let sides = filters::attribute(&mut g, src, Edge, &[(2, 1.), (3, 1.), (8, 1.), (9, 1.)]);
    assert!(g.connect(sides, id, 1));
    assert_eq!(counts(&g, id), [15, 22, 8]);
    assert_eq!(g.attribute(sides).unwrap().count(), 4);
    let out = output(&g, id);
    for f in &out.topology.faces {
        let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(out.positions[f[i] as usize]));
        assert!((b - a).cross(c - a).z > 0.);
    }
    let wrong = filters::attribute(&mut g, src, Face, &[]);
    assert!(!g.connect(wrong, id, 1));
    g.attribute_mut(sides).unwrap().parts.clear();
    assert_eq!(counts(&g, id), [12, 12, 0]);
}

#[test]
fn curved_rim_interpolates_in_three_dimensions_and_keeps_adjacent_uvs() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 2 1 0\nv 2 2 0\nv 1 2 1\nv 0 2 0\nv 0 1 0\nv 0 -1 0\nv 1 -1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 10/3 9/4\nl 2 3 4 5 6 7 8 1\n",
    );
    let mut entries = vec![(0, 1.)];
    entries.extend((4..11).map(|i| (i, 1.)));
    let mask = filters::attribute(&mut g, src, Edge, &entries);
    let id = g.add(grid(2, 0), Some(mask));
    let out = output(&g, id);
    assert_eq!(out.positions[10], [1., 1., 0.5]);
    assert_eq!(out.uv_faces.len(), 5);
    assert_eq!(&out.uv_faces[0][..], &[Some(0), Some(1), Some(2), Some(3)]);
    assert!(out.uv_faces.iter().flatten().all(Option::is_some));
    assert!(
        out.topology.faces[1..]
            .iter()
            .any(|f| (0..4).any(|i| f[i] == 1 && f[(i + 1) % 4] == 0))
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("patch.obj");
    let save = g.add(Kind::SaveObj(None), Some(id));
    g.save_obj(save, &path).unwrap();
    let loaded = imported(&mut g, &fs::read_to_string(path).unwrap());
    assert_eq!(output(&g, loaded).topology, out.topology);
    assert_eq!(output(&g, loaded).uv_faces, out.uv_faces);
}

#[test]
fn bad_boundaries_leave_no_pending_nodes_and_invalid_span_is_recoverable() {
    for obj in [
        circle(7),
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nl 1 2 3\n".into(),
        format!("{}l 1 3\n", circle(8)),
        format!("{}f 1 2 3 4\n", circle(4)),
    ] {
        let (mut h, src) = edit_edges(&obj);
        let graph = h.studio.graph.clone();
        let selected = h.studio.objects.count();
        h.key(Key::F, Modifiers::CTRL);
        h.key(Key::Num1, Modifiers::NONE);
        assert!(!h.studio.objects.busy());
        assert_eq!(h.studio.graph, graph);
        assert_eq!(h.studio.selected, [src]);
        assert_eq!(h.studio.objects.count(), selected);
    }
    let mut g = Graph::empty();
    let src = imported(&mut g, &circle(8));
    let id = g.add(grid(4, 0), Some(src));
    assert_eq!(counts(&g, id), [8, 8, 0]);
    assert!(g.models.error(id, 0).unwrap().contains("Span"));
    g.get_mut(id).unwrap().kind = grid(2, i32::MIN);
    assert_eq!(counts(&g, id), [9, 12, 4]);
    assert_eq!(g.models.error(id, 0), None);
}
