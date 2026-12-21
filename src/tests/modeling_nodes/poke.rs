use super::*;
use crate::{
    modeling::{PokeCenter, PokeFaces},
    viewport::Mode,
};
use PokeCenter::{Bounds, Median, WeightedMedian};

fn poke(offset: f32, relative_offset: bool, center_mode: PokeCenter) -> Kind {
    Kind::PokeFaces(PokeFaces {
        offset,
        relative_offset,
        center_mode,
    })
}

#[test]
fn face_menu_captures_one_face_and_undo_restores_the_cube() {
    let mut h = transforms::cube();
    let before = h.studio.graph.clone();
    let cube = h.studio.selected[0];
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.click(pos2(415., 500.));
    h.key(Key::F, Modifiers::CTRL);
    h.click(h.label("Poke Faces"));
    h.frame(vec![]);
    let id = h.studio.selected[0];
    let g = &h.studio.graph;
    assert_eq!(g.nodes.len(), 3);
    let node = g.get(id).unwrap();
    assert_eq!(node.kind, poke(0., false, WeightedMedian));
    assert_eq!(node.inputs[0], Some(cube));
    assert!(node.visible && !g.get(cube).unwrap().visible);
    let mask = node.inputs[1].unwrap();
    assert_eq!(g.get(mask).unwrap().inputs, [Some(cube)]);
    assert_eq!(g.attribute_domain(mask), Some(Element::Face));
    assert_eq!(g.attribute(mask).unwrap().count(), 1);
    assert_eq!(counts(g, id), [9, 16, 9]);
    assert_eq!(h.studio.objects.mode(id), Mode::Edit);
    assert_eq!(h.studio.objects.domain(id), Element::Face);
    assert_eq!(h.studio.objects.count(), 4);
    let data = output(g, id);
    let center = Vec3::from(data.positions[8]);
    assert_eq!(center.length(), 1.);
    for face in &data.topology.faces {
        if face.contains(&8) {
            assert_eq!(face.len(), 3);
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(data.positions[face[i] as usize]));
            assert!((b - a).cross(c - a).dot(center) > 0.);
        } else {
            assert_eq!(face.len(), 4);
        }
    }
    let after = g.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    assert_eq!(h.studio.selected, [cube]);
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
    assert_eq!(h.studio.objects.count(), 4);
}

#[test]
fn property_changes_save_reload_and_reset_without_losing_the_fan() {
    let (mut h, _) = edit_edges("v 0 0 0\nv 4 0 0\nv 0 3 0\nf 1 2 3\n");
    h.key(Key::F, Modifiers::CTRL);
    h.key(Key::Num5, Modifiers::NONE);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    assert_eq!(h.studio.objects.count(), 3);
    h.label("Centers added");
    h.click(pos2(1280., h.label("Offset").y));
    h.frame(vec![Event::Text("-1/2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.click(pos2(1170., h.label("Relative Offset").y));
    h.click(h.label("Weighted Median"));
    h.click(h.label("Bounds"));
    h.frame(vec![]);
    let g = &h.studio.graph;
    assert_eq!(g.get(id).unwrap().kind, poke(-0.5, true, Bounds));
    assert_eq!(output(g, id).positions[3], [2., 1.5, -1.25]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fans.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    h.frame(vec![]);
    assert_eq!(
        h.studio.graph.get(id).unwrap().kind,
        poke(-0.5, true, Bounds)
    );
    assert_eq!(h.studio.objects.count(), 3);
    for label in ["Offset", "Relative Offset", "Center Mode"] {
        h.frame(vec![Event::PointerMoved(h.label(label))]);
        h.key(Key::Backspace, Modifiers::NONE);
    }
    assert_eq!(
        h.studio.graph.get(id).unwrap().kind,
        poke(0., false, WeightedMedian)
    );
    assert_eq!(output(&h.studio.graph, id).positions[3], [1.5, 1., 0.]);
}

#[test]
fn adjacent_fans_scale_independently_and_keep_the_shared_edge_and_uv_seam() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 6 0 0\nv 6 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\nf 2/1 5/2 6/3 3/4\n",
    );
    let id = g.add(poke(1., true, Median), Some(src));
    let data = output(&g, id);
    assert_eq!(counts(&g, id), [8, 15, 8]);
    assert_eq!(data.positions[6], [1., 1., 2_f32.sqrt()]);
    assert_eq!(data.positions[7], [4., 1., 5_f32.sqrt()]);
    assert_eq!(&data.topology.faces[1][..], &[1, 2, 6]);
    assert_eq!(&data.topology.faces[7][..], &[2, 1, 7]);
    assert_eq!(&data.uv_faces[1][..], &[Some(1), Some(2), Some(4)]);
    assert_eq!(&data.uv_faces[7][..], &[Some(3), Some(0), Some(5)]);
    for (offset, relative) in [(-0.2, false), (0.5, true), (0., false), (1., true)] {
        g.get_mut(id).unwrap().kind = poke(offset, relative, Median);
        let changed = output(&g, id);
        assert!(Arc::ptr_eq(&data.topology, &changed.topology));
        assert_eq!(changed, output(&g.clone(), id));
    }
    assert_eq!(output(&g, id), data);
}

#[test]
fn masked_ngon_follows_winding_and_preserves_other_geometry() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 3 2 0\nv 1 4 0\nv 0 2 0\nv 1 -2 0\nv 0 0 5\nf 5 4 3 2 1\nf 1 2 6\nl 6 7\n",
    );
    let original = output(&g, src);
    let mask = filters::attribute(&mut g, src, Element::Face, &[(0, 0.2)]);
    let wrong = filters::attribute(&mut g, src, Element::Edge, &[(1, 1.)]);
    let id = g.add(poke(2., false, Bounds), Some(mask));
    assert!(!g.connect(wrong, id, 1));
    let data = output(&g, id);
    assert_eq!(counts(&g, id), [8, 13, 6]);
    assert_eq!(data.positions[7], [1.5, 2., -2.]);
    assert_eq!(&data.positions[..7], &original.positions);
    assert_eq!(data.topology.faces[5], original.topology.faces[1]);
    assert_eq!(data.topology.loose, original.topology.loose);
    assert!(
        data.topology.faces[..5]
            .iter()
            .all(|f| f.len() == 3 && f[2] == 7)
    );
    assert_eq!(
        g.models
            .selection(id, 0, &Primitive::Obj(Some(data)))
            .unwrap()
            .1
            .as_ref(),
        &[0, 1, 2, 3, 4]
    );
    g.get_mut(id).unwrap().kind = poke(f32::NAN, false, Median);
    assert!(g.validate().is_err());
}

#[test]
fn tab_adds_poke_faces_and_bad_faces_leave_no_partial_nodes() {
    let mut h = transforms::cube();
    h.tab_search(pos2(1280., 370.), "poke");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(pos2(1200., 340.));
    let id = h.studio.selected[0];
    assert_eq!(
        h.studio.graph.get(id).unwrap().kind,
        poke(0., false, WeightedMedian)
    );
    assert_eq!(counts(&h.studio.graph, id), [14, 36, 24]);
    for obj in [
        "v 0 0 0\nv 1 0 0\nv 2 0 0\nf 1 2 3\n",
        "v 0 0 0\nv 1 0 0\nl 1 2\n",
    ] {
        let (mut h, src) = edit_edges(obj);
        let before = h.studio.graph.clone();
        h.key(Key::F, Modifiers::CTRL);
        h.key(Key::Num5, Modifiers::NONE);
        assert_eq!(h.studio.graph, before);
        assert_eq!(h.studio.selected, [src]);
        assert!(!h.studio.objects.busy());
    }
}

#[test]
fn center_modes_interpolate_uvs_at_the_undisplaced_center() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 0 0 0\nv 4 0 0\nv 0 3 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
    );
    let id = g.add(poke(0., false, WeightedMedian), Some(src));
    for (mode, x, y) in [
        (WeightedMedian, 1.5, 1.),
        (Median, 4. / 3., 1.),
        (Bounds, 2., 1.5),
    ] {
        g.get_mut(id).unwrap().kind = poke(0.75, false, mode);
        let data = output(&g, id);
        assert_eq!(data.positions[3], [x, y, 0.75]);
        assert_eq!(data.uv.len(), 4);
        assert_eq!(data.uv[3], [x / 4., y / 3.]);
        for i in 0..3 {
            let j = (i + 1) % 3;
            assert_eq!(&data.topology.faces[i][..], &[i as u32, j as u32, 3]);
            assert_eq!(
                &data.uv_faces[i][..],
                &[Some(i as u32), Some(j as u32), Some(3)]
            );
        }
        let radius = data.positions[..3]
            .iter()
            .map(|&v| Vec3::from(v).distance(Vec3::new(x, y, 0.)))
            .sum::<f32>()
            / 3.;
        g.get_mut(id).unwrap().kind = poke(-0.5, true, mode);
        let moved = output(&g, id);
        assert!((moved.positions[3][2] + radius * 0.5).abs() < 1e-6);
        assert!(Arc::ptr_eq(&data.topology, &moved.topology));
        assert_eq!(moved.uv, data.uv);
        assert_eq!(moved, output(&g.clone(), id));
    }
}
