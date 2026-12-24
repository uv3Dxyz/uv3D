use super::*;
use crate::modeling::uv::{Projection, Uv};

fn settings(g: &mut Graph, id: NodeId) -> &mut Uv {
    let Kind::Uv(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s
}
const SEAM: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 0.4 0\nvt 0.4 1\nvt 0.6 0\nvt 1 1\nvt 0.6 1\nf 1/1 2/2 3/3\nf 1/4 3/5 4/6\n";

#[test]
fn existing_seams_survive_edits_project_and_obj_round_trip() {
    let mut g = Graph::empty();
    let source = imported(&mut g, SEAM);
    let id = g.add(Kind::Uv(Default::default()), Some(source));
    let before = output(&g, source);
    let mapped = output(&g, id);
    assert_eq!(*before, *mapped);
    assert!(Arc::ptr_eq(&before.topology, &mapped.topology));
    let mut atlas = g.models.atlas(id).unwrap();
    Arc::make_mut(&mut atlas).points[0] = [0.21, 0.12];
    settings(&mut g, id).edits = Some(atlas);
    let edited = output(&g, id);
    assert_eq!(edited.uv[0], [0.21, 0.12]);
    assert_eq!(edited.uv[3], before.uv[3]);
    assert_eq!(edited.uv_faces, before.uv_faces);
    assert_eq!(output(&g, source).uv[0], [0., 0.]);
    let save = g.add(Kind::SaveObj(None), Some(id));
    let mut restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(*output(&restored, id), *edited);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mapped.obj");
    restored.save_obj(save, &file).unwrap();
    let reimport = imported(&mut restored, &fs::read_to_string(file).unwrap());
    let saved = output(&restored, reimport);
    assert_eq!(saved.uv, edited.uv);
    assert_eq!(saved.uv_faces, edited.uv_faces);
    assert_eq!(saved.positions, edited.positions);
}

#[test]
fn generated_cube_has_six_disjoint_charts_and_original_edge_order() {
    let mut g = Graph::empty();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let id = g.add(Kind::Uv(Default::default()), Some(cube));
    let obj = output(&g, id);
    assert_eq!(obj.uv.len(), 24);
    let src = MeshCache::default().update(&g.evaluate_node(cube), None);
    assert_eq!(src.edges.as_chunks::<2>().0, obj.topology.edges);
    assert_eq!(counts(&g, id), counts(&g, cube));
    assert!(Arc::ptr_eq(&output(&g, id), &obj));
    assert!(obj.uv.iter().flatten().all(|v| *v > 0. && *v < 1.));
    let atlas = g.models.atlas(id).unwrap();
    let mut bounds = Vec::<Rect>::new();
    for face in &atlas.faces {
        let mut r = Rect::NOTHING;
        for &i in face {
            r.extend_with(atlas.points[i as usize].into());
        }
        assert!(r.area() > 0.05 && bounds.iter().all(|b| !b.intersects(r)));
        bounds.push(r);
    }
    let subdivided = g.add(subdivide(Method::Simple, 1), Some(id));
    let data = output(&g, subdivided);
    assert_eq!(data.uv_faces.len(), 24);
    assert!(data.uv_faces.iter().flatten().all(Option::is_some));
    g.validate().unwrap();
}

#[test]
fn joined_charts_detach_and_repack_independently_across_parts() {
    let mut g = Graph::empty();
    imported(&mut g, SEAM);
    imported(&mut g, SEAM);
    let join = g.add(Kind::JoinMesh, None);
    let id = g.add(
        Kind::Uv(Uv {
            projection: Projection::XY,
            ..Default::default()
        }),
        Some(join),
    );
    let mapped = g.evaluate_node(id);
    assert_eq!(mapped.parts.len(), 2);
    let mut a = g.models.atlas(id).unwrap();
    assert_eq!(a.points.len(), 8);
    Arc::make_mut(&mut a).detach(&[true, false, false, false]);
    assert_eq!(a.points.len(), 10);
    Arc::make_mut(&mut a).pack(0.015);
    settings(&mut g, id).edits = Some(a);
    let scene = g.evaluate_node(id);
    for (i, p) in scene.parts.iter().enumerate() {
        let Primitive::Obj(Some(ref data)) = p.shape else {
            unreachable!()
        };
        data.validate().unwrap();
        assert_eq!(data.uv.len(), if i == 0 { 6 } else { 4 });
        assert_eq!(data.positions.len(), 4);
        assert!(data.uv.iter().flatten().all(|v| (0.0..=1.).contains(v)));
    }
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(g.connect(cube, id, 0));
    let remapped = output(&g, id);
    assert!(g.models.error(id, 0).is_some());
    remapped.validate().unwrap();
    assert_eq!(remapped.uv_faces.len(), 6);
}

#[test]
fn weld_only_joins_corresponding_corners_and_relax_pins_the_border() {
    let mut g = Graph::empty();
    let source = imported(&mut g, SEAM);
    let id = g.add(Kind::Uv(Default::default()), Some(source));
    let mesh = MeshCache::default().update(&g.evaluate_node(id), None);
    let mut a = (*g.models.atlas(id).unwrap()).clone();
    a.weld(&mesh, &[true; 6]);
    assert_eq!(a.points.len(), 4);
    assert_eq!(a.faces[0][0], a.faces[1][0]);
    assert_eq!(a.faces[0][2], a.faces[1][1]);
    let source = imported(
        &mut g,
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0.5 0.5 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt 0.2 0.7\nf 1/1 2/2 5/5\nf 2/2 3/3 5/5\nf 3/3 4/4 5/5\nf 4/4 1/1 5/5\n",
    );
    let id = g.add(Kind::Uv(Default::default()), Some(source));
    let mesh = MeshCache::default().update(&g.evaluate_node(id), None);
    let original = g.models.atlas(id).unwrap();
    let mut a = (*original).clone();
    a.relax(&mesh, &[true; 5]);
    assert_eq!(original.points[..4], a.points[..4]);
    assert!((a.points[4][0] - 0.5).abs() < 1e-5 && (a.points[4][1] - 0.5).abs() < 1e-5);
}

#[test]
fn uv_canvas_moves_a_vertex_and_escape_cancels_the_preview() {
    let mut h = transforms::cube();
    let id = h.add("UV");
    h.frame(vec![]);
    let before = output(&h.studio.graph, id);
    h.click(h.label("Vertex"));
    // Locate the unit tile from the displayed axis labels.
    let x = h.label("0").x + 7.;
    let y = h.label("0").y - 9.;
    let width = h.label("1 U").x - x + 14.;
    let [u, v] = before.uv[0];
    let start = pos2(x + u * width, y - v * width);
    h.pointer_button(PointerButton::Primary, start, true);
    h.frame(vec![Event::PointerMoved(start + vec2(12., -28.))]);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, start, false);
    assert_eq!(*output(&h.studio.graph, id), *before);
    h.drag(PointerButton::Primary, start, start + vec2(12., -28.));
    let after = output(&h.studio.graph, id);
    assert_eq!(before.uv[1..], after.uv[1..]);
    assert!(after.uv[0][0] > u && after.uv[0][1] > v);
}

#[test]
fn uv_editor_exposes_texture_preview_and_keeps_checker_as_fallback() {
    let mut h = transforms::cube();
    let id = h.add("UV");
    h.frame(vec![]);
    let before = output(&h.studio.graph, id);
    h.click(h.label("3D checker"));
    h.label("Workbench");
    h.click(h.label("Texture"));
    h.label("Open PNG…");
    h.click(h.label("Normal"));
    let camera = serde_json::to_value(&h.studio.camera).unwrap();
    assert_eq!(camera["texture"]["map"], "Normal");
    assert_eq!(camera["workbench"]["colors"], "Texture");
    assert_eq!(*output(&h.studio.graph, id), *before);
    h.label("3D checker");
}

#[test]
fn uv_editor_select_transform_and_undo() {
    let mut h = transforms::cube();
    let id = h.add("UV");
    h.frame(vec![]);
    h.label("UV Editor");
    h.label("3D checker");
    h.label("Projection");
    let before = output(&h.studio.graph, id);
    h.click(h.label("Vertex"));
    let canvas = pos2(666., 412.);
    h.frame(vec![Event::PointerMoved(canvas)]);
    h.key(Key::A, Modifiers::NONE);
    h.label("24 / 24 UVs");
    h.click(h.label("Flip U"));
    let after = output(&h.studio.graph, id);
    assert_ne!(before.uv, after.uv);
    assert_eq!(before.positions, after.positions);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(output(&h.studio.graph, id).uv, before.uv);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(output(&h.studio.graph, id).uv, after.uv);
    h.click(h.label("Island"));
    h.click(h.label("Clear"));
    h.click(pos2(190., 452.));
    h.label("4 / 24 UVs");
    h.click(h.label("Scale"));
    h.drag(PointerButton::Primary, canvas, canvas + vec2(60., -20.));
    let scaled = output(&h.studio.graph, id);
    assert_eq!(
        after
            .uv
            .iter()
            .zip(&scaled.uv)
            .filter(|(a, b)| a != b)
            .count(),
        4
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(output(&h.studio.graph, id).uv, after.uv);
    h.studio.graph.validate().unwrap();
}
