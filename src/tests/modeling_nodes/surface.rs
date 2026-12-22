use super::*;
use crate::{modeling::SurfaceDeform, tests::filters::attribute};

const PANEL: &str = "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nf 1 2 3 4\n";
const TRI: &str = "v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n";

fn surface(g: &mut Graph, source: NodeId, target: NodeId, deform: NodeId) -> NodeId {
    g.add_from_selection(
        Kind::SurfaceDeform(Default::default()),
        &[source, target, deform],
    )
}

pub(super) fn positions(g: &Graph, id: NodeId) -> Vec<Vec3> {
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

fn settings(g: &mut Graph, id: NodeId) -> &mut SurfaceDeform {
    let Kind::SurfaceDeform(ref mut s) = g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}

pub(super) fn close(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-5, "{a:?} != {b:?}");
}

#[test]
fn rigid_motion_rotates_offsets_outside_the_surface_and_preserves_deform_identity() {
    let mut g = Graph::empty();
    let source = imported(&mut g, PANEL);
    let target = g.add(
        Kind::Transform(Transform {
            translation: [2., 3., 1.],
            rotation: [90., 0., 0.],
            ..Default::default()
        }),
        Some(source),
    );
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let deform = g.add(
        Kind::Transform(Transform {
            translation: [1., 0.2, 0.5],
            rotation: [0., 0., 30.],
            scale: [1.2, 0.6, 2.],
            ..Default::default()
        }),
        Some(cube),
    );
    let rest = positions(&g, deform);
    let id = surface(&mut g, source, target, deform);
    assert_eq!(
        g.get(id).unwrap().inputs,
        [Some(source), Some(target), Some(deform), None]
    );
    assert_eq!(counts(&g, id), [8, 12, 6]);
    assert_eq!(g.evaluate().parts.len(), 1);
    let shape = g.evaluate_node(deform);
    let result = g.evaluate_node(id);
    assert_eq!(shape.parts[0].key, result.parts[0].key);
    assert_eq!(shape.parts[0].model, result.parts[0].model);
    assert_eq!(shape.parts[0].material, result.parts[0].material);
    assert_eq!(g.models.error(id, 0), None);
    let again = g.evaluate_node(id);
    assert!(Arc::ptr_eq(
        &result.parts[0].deformations[0].positions,
        &again.parts[0].deformations[0].positions
    ));
    let matrix = g.evaluate_node(target).parts[0].model;
    for strength in [1., 0., 0.5, -1.] {
        settings(&mut g, id).strength = strength;
        for (&p, q) in rest.iter().zip(positions(&g, id)) {
            close(q, p.lerp(matrix.transform_point3(p), strength));
        }
    }
    assert_eq!(positions(&g, deform), rest);
    assert!(g.validate().is_ok());
}

#[test]
fn barycentric_motion_tracks_live_vertex_edits_and_rebinds_when_rest_changes() {
    let mut g = Graph::empty();
    let source = imported(&mut g, TRI);
    let mask = attribute(&mut g, source, Element::Vertex, &[(2, 1.)]);
    let target = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 2.],
            ..Default::default()
        }),
        Some(mask),
    );
    let base = imported(&mut g, "v 0.25 0.5 0\nv 0.5 0.5 0\nv 0.25 1 0\nf 1 2 3\n");
    let deform = g.add(Kind::Transform(Default::default()), Some(base));
    let id = surface(&mut g, source, target, deform);
    let expected = |g: &Graph, factor: f32| {
        let before = positions(g, deform);
        for (p, q) in before.into_iter().zip(positions(g, id)) {
            close(q, p + Vec3::Z * p.y * factor);
        }
    };
    expected(&g, 1.);
    let Kind::Transform(t) = &mut g.get_mut(target).unwrap().kind else {
        panic!()
    };
    t.translation[2] = 4.;
    expected(&g, 2.);
    let Kind::Transform(t) = &mut g.get_mut(deform).unwrap().kind else {
        panic!()
    };
    t.translation[1] = 0.25;
    expected(&g, 2.);
    let second = imported(&mut g, "v 0 0 0\nv 2 0 0\nv 0 4 0\nf 1 2 3\n");
    assert!(g.connect(second, id, 0));
    for (p, q) in positions(&g, deform).into_iter().zip(positions(&g, id)) {
        close(q, Vec3::new(p.x, p.y * 0.5, p.y));
    }
}

#[test]
fn surface_stretch_keeps_height_and_applies_planar_scale_without_diagonal_seams() {
    let mut g = Graph::empty();
    let source = imported(&mut g, PANEL);
    let target = g.add(
        Kind::Transform(Transform {
            scale: [2., 0.5, 1.],
            ..Default::default()
        }),
        Some(source),
    );
    let deform = imported(
        &mut g,
        "v 0.4 0.5 0.3\nv 1.6 1.5 0.3\nv 1.0 0.9 -0.3\nf 1 2 3\n",
    );
    let id = surface(&mut g, source, target, deform);
    for (p, q) in positions(&g, deform).into_iter().zip(positions(&g, id)) {
        close(q, Vec3::new(p.x * 2., p.y * 0.5, p.z));
    }
}

#[test]
fn falloff_blends_across_a_bend_and_does_not_bleed_to_nearby_disconnected_parts() {
    let mut g = Graph::empty();
    let source = imported(&mut g, PANEL);
    let target = imported(&mut g, "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 1\nf 1 2 3 4\n");
    let deform = imported(
        &mut g,
        "v 1.4 0.6 0.5\nv 1.6 0.6 0.5\nv 1.4 0.8 0.5\nf 1 2 3\n",
    );
    let id = surface(&mut g, source, target, deform);
    settings(&mut g, id).falloff = 1.;
    let smooth = positions(&g, id)[0];
    settings(&mut g, id).falloff = 16.;
    let sharp = positions(&g, id)[0];
    let rest = positions(&g, deform)[0];
    assert!(smooth.distance(rest) > sharp.distance(rest) + 0.01);
    let other = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 0.1\nv 2 0 0.1\nv 0 2 0.1\nf 1 2 3\nf 4 5 6\n",
    );
    let change = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 3\nv 2 0 3\nv 0 2 3\nf 1 2 3\nf 4 5 6\n",
    );
    let between = imported(&mut g, "v 0 0 0.04\nv 1 0 0.06\nv 0 1 0.04\nf 1 2 3\n");
    let driven = surface(&mut g, other, change, between);
    let out = positions(&g, driven);
    close(out[0], Vec3::new(0., 0., 0.04));
    close(out[1], Vec3::new(1., 0., 2.96));
}

#[test]
fn topology_mismatch_or_missing_socket_passes_through_and_recovers() {
    let mut g = Graph::empty();
    let source = imported(
        &mut g,
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nf 1 2 3\nf 1 3 4\n",
    );
    let wrong = imported(
        &mut g,
        "v 0 0 2\nv 2 0 2\nv 2 2 2\nv 0 2 2\nf 1 2 4\nf 2 3 4\n",
    );
    let valid = imported(
        &mut g,
        "v 0 0 2\nv 2 0 2\nv 2 2 2\nv 0 2 2\nf 3 4 1\nf 1 2 3\n",
    );
    let deform = imported(&mut g, TRI);
    let before = positions(&g, deform);
    let id = surface(&mut g, source, wrong, deform);
    assert_eq!(counts(&g, source), counts(&g, wrong));
    assert_eq!(positions(&g, id), before);
    assert!(g.models.error(id, 0).unwrap().contains("connectivity"));
    assert!(g.connect(valid, id, 1));
    for (p, q) in before.iter().zip(positions(&g, id)) {
        close(*p + 2. * Vec3::Z, q);
    }
    assert_eq!(g.models.error(id, 0), None);
    assert!(g.connect(source, id, 1));
    assert_eq!(positions(&g, id), before);
    assert!(g.validate().is_ok());
    g.disconnect(id, 0);
    assert_eq!(positions(&g, id), before);
    assert!(g.models.error(id, 0).unwrap().contains("Source"));
    assert!(g.connect(source, id, 0));
    g.disconnect(id, 1);
    assert_eq!(positions(&g, id), before);
    assert!(g.models.error(id, 0).unwrap().contains("Target"));
    g.disconnect(id, 2);
    assert!(positions(&g, id).is_empty());
    assert!(!g.connect(id, id, 1));
    let a = attribute(&mut g, deform, Element::Face, &[(0, 1.)]);
    assert!(!g.connect(a, id, 1));
    settings(&mut g, id).falloff = f32::NAN;
    assert!(g.validate().is_err());
}

#[test]
fn degenerate_surfaces_fail_cleanly_and_changing_the_target_restores_the_binding() {
    let mut g = Graph::empty();
    let source = imported(&mut g, TRI);
    let stretched = imported(&mut g, "v 0 0 1\nv 2 0 1\nv 0 2 1\nf 1 2 3\n");
    let collapsed = g.add(
        Kind::Transform(Transform {
            scale: [0., 1., 1.],
            ..Default::default()
        }),
        Some(source),
    );
    let deform = imported(&mut g, "v 0 0 1\nv 1 0 1\nv 0 1 1\nf 1 2 3\n");
    let id = surface(&mut g, source, collapsed, deform);
    let before = positions(&g, deform);
    assert_eq!(positions(&g, id), before);
    assert!(g.models.error(id, 0).unwrap().contains("collapsed"));
    assert!(g.connect(stretched, id, 1));
    close(positions(&g, id)[0], Vec3::Z * 2.);
    assert_eq!(g.models.error(id, 0), None);
    assert!(g.connect(collapsed, id, 0));
    assert_eq!(positions(&g, id), before);
    assert!(g.models.error(id, 0).unwrap().contains("non-degenerate"));
}

#[test]
fn separate_regions_drive_joined_parts_and_keep_downstream_masks() {
    // More triangles than fit in one spatial leaf. Give each a different
    // translation so finding the wrong triangle cannot pass unnoticed.
    let strip = |bent: bool| {
        let mut obj = String::new();
        for i in 0..24 {
            let x = i * 4;
            let z = if bent { i } else { 0 };
            let j = i * 3;
            obj.push_str(&format!(
                "v {x} 0 {z}\nv {} 0 {z}\nv {x} 2 {z}\nf {} {} {}\n",
                x + 2,
                j + 1,
                j + 2,
                j + 3
            ));
        }
        obj
    };
    let mut g = Graph::empty();
    let left = imported(&mut g, TRI);
    let right = imported(&mut g, TRI);
    let moved = g.add(
        Kind::Transform(Transform {
            translation: [92., 0., 0.],
            ..Default::default()
        }),
        Some(right),
    );
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(g.get(join).unwrap().inputs, [Some(left), Some(moved), None]);
    let mask = attribute(&mut g, join, Element::Vertex, &[(0, 1.)]);
    let source = imported(&mut g, &strip(false));
    let target = imported(&mut g, &strip(true));
    let id = g.add(Kind::SurfaceDeform(Default::default()), Some(join));
    assert_eq!(g.get(id).unwrap().inputs, [None, None, Some(join), None]);
    assert!(g.connect(source, id, 0));
    assert!(g.connect(target, id, 1));
    let duplicate = g.duplicate(&[id])[0];
    assert_eq!(positions(&g, duplicate), positions(&g, id));
    let tr = g.add(
        Kind::Transform(Transform {
            translation: [0., 1., 0.],
            ..Default::default()
        }),
        Some(id),
    );
    assert!(g.connect(mask, tr, 1));
    let original = positions(&g, join);
    let mut expected = original.clone();
    expected[3].y += 1.;
    for p in &mut expected[3..] {
        p.z += 23.;
    }
    assert_eq!(positions(&g, tr), expected);
    assert!(g.connect(mask, id, 3));
    expected[4].z -= 23.;
    expected[5].z -= 23.;
    assert_eq!(positions(&g, tr), expected);
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    g.remove(&[id]);
    assert_eq!(g.get(tr).unwrap().primary_input(), Some(join));
    assert_eq!(positions(&g, tr)[3], original[3] + Vec3::Y);
    assert!(g.validate().is_ok());
}

#[test]
fn surface_menu_parameters_undo_and_save_round_trip() {
    let mut h = transforms::cube();
    let source = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let target = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 2.],
            ..Default::default()
        }),
        Some(source),
    );
    let deform = imported(g, TRI);
    h.studio.selected = vec![source, target, deform];
    h.frame(vec![]);
    let id = h.add("Surface Deform");
    h.frame(vec![]);
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(source), Some(target), Some(deform), None]
    );
    h.label("Bound vertices");
    h.label("Interpolation falloff");
    let moved = positions(&h.studio.graph, id);
    h.click(pos2(1280., h.label("Strength").y));
    h.frame(vec![Event::Text("0.5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let halfway = positions(&h.studio.graph, id);
    close(halfway[0], Vec3::Z);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(positions(&h.studio.graph, id), moved);
    h.key(Key::Y, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("surface.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    assert_eq!(positions(&loaded.graph, id), halfway);
}

fn setup_influence(g: &mut Graph) -> [NodeId; 3] {
    let source = imported(g, PANEL);
    let target = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 4.],
            ..Default::default()
        }),
        Some(source),
    );
    let deform = imported(g, TRI);
    [source, target, deform]
}

#[test]
fn vertex_influence_tracks_paint_and_filters_without_moving_unassigned_vertices() {
    let mut g = Graph::empty();
    let [source, target, deform] = setup_influence(&mut g);
    let mask = attribute(&mut g, deform, Element::Vertex, &[(0, 1.), (2, 0.25)]);
    let id = g.add_from_selection(
        Kind::SurfaceDeform(Default::default()),
        &[source, target, mask],
    );
    let node = g.get(id).unwrap();
    assert_eq!(
        node.inputs,
        [Some(source), Some(target), Some(deform), Some(mask)]
    );
    assert_eq!(node.input_socket_count(), 4);
    assert_eq!(node.input_label(node.links().last().unwrap()), "Influence");
    assert_eq!(g.evaluate().parts.len(), 1);
    let rest = positions(&g, deform);
    let check = |g: &Graph, heights: [f32; 3]| {
        for ((p, q), h) in rest.iter().zip(positions(g, id)).zip(heights) {
            close(q, *p + Vec3::Z * h);
        }
    };
    check(&g, [4., 0., 1.]);
    let out = g.evaluate_node(id);
    assert_eq!(&*out.parts[0].deformations[0].vertices, &[0, 2]);
    assert!(Arc::ptr_eq(
        &out.parts[0].deformations[0].vertices,
        &g.attribute(mask).unwrap().parts[&out.parts[0].key].elements
    ));
    settings(&mut g, id).strength = 0.5;
    check(&g, [2., 0., 0.5]);
    let scene = g.evaluate_node(deform);
    let mesh = MeshCache::default().update(&scene, None);
    let paint = |g: &mut Graph, weights: [(u32, f32); 2]| {
        g.attribute_mut(mask).unwrap().write(
            &scene,
            &mesh,
            deform,
            [(scene.parts[0].key.clone(), weights.into())].into(),
        );
    };
    paint(&mut g, [(0, 0.), (1, 0.75)]);
    check(&g, [0., 1.5, 0.5]);
    let inverse = g.add(Kind::InvertAttribute, Some(mask));
    assert!(g.connect(inverse, id, 3));
    check(&g, [2., 0.5, 1.5]);
    assert!(g.connect(mask, id, 3));
    paint(&mut g, [(1, 0.), (2, 0.)]);
    check(&g, [0.; 3]);
    assert!(g.modifier_mask(g.get(id).unwrap()).is_ok());
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    g.disconnect(id, 3);
    check(&g, [2.; 3]);
    assert!(g.validate().is_ok());
}

#[test]
fn influence_requires_vertices_on_deform_and_fails_closed_when_rewired() {
    let mut g = Graph::empty();
    let [source, target, deform] = setup_influence(&mut g);
    let id = surface(&mut g, source, target, deform);
    let unchanged = positions(&g, deform);
    let wrong = attribute(&mut g, source, Element::Vertex, &[(0, 1.)]);
    let face = attribute(&mut g, deform, Element::Face, &[(0, 1.)]);
    let edge = attribute(&mut g, deform, Element::Edge, &[(1, 1.)]);
    assert!(!g.connect(face, id, 3));
    assert!(!g.connect(edge, id, 3));
    assert!(!g.connect(deform, id, 3));
    let downstream = attribute(&mut g, id, Element::Vertex, &[(0, 1.)]);
    assert!(!g.connect(downstream, id, 3));
    assert!(g.connect(wrong, id, 3));
    assert!(
        g.modifier_mask(g.get(id).unwrap())
            .unwrap_err()
            .contains("Deform")
    );
    assert_eq!(positions(&g, id), unchanged);
    let converted = g.add(Kind::ConvertAttribute(Element::Vertex), Some(face));
    assert!(g.connect(converted, id, 3));
    close(positions(&g, id)[0], Vec3::Z * 4.);
    g.get_mut(converted).unwrap().kind = Kind::ConvertAttribute(Element::Face);
    assert_eq!(positions(&g, id), unchanged);
    assert!(
        g.modifier_mask(g.get(id).unwrap())
            .unwrap_err()
            .contains("Vertex")
    );
    g.disconnect(id, 3);
    close(positions(&g, id)[0], Vec3::Z * 4.);
}

#[test]
fn legacy_surface_loads_unmasked_and_weighted_projects_round_trip() {
    let mut h = transforms::cube();
    let g = &mut h.studio.graph;
    let [source, target, deform] = setup_influence(g);
    let id = surface(g, source, target, deform);
    g.get_mut(id).unwrap().inputs.pop();
    h.studio.selected = vec![id];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.load_project(&path).unwrap();
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(source), Some(target), Some(deform), None]
    );
    close(positions(&h.studio.graph, id)[0], Vec3::Z * 4.);
    let mask = attribute(&mut h.studio.graph, deform, Element::Vertex, &[(0, 0.375)]);
    h.studio.graph.get_mut(id).unwrap().position = [280., 275.];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let node = h.node(id);
    let influence = node.left_top() + vec2(node.width() * 0.8, 0.);
    h.drag(
        PointerButton::Primary,
        h.node(mask).center_bottom(),
        influence,
    );
    h.frame(vec![]);
    assert_eq!(h.studio.graph.get(id).unwrap().inputs[3], Some(mask));
    h.label("Weighted vertices");
    h.label("Influence");
    h.drag(PointerButton::Secondary, influence, influence);
    assert_eq!(h.studio.graph.get(id).unwrap().inputs[3], None);
    close(positions(&h.studio.graph, id)[0], Vec3::Z * 4.);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.get(id).unwrap().inputs[3], Some(mask));
    let path = dir.path().join("weighted.uv");
    h.studio.save_project(&path).unwrap();
    let mut loaded = Studio::default();
    loaded.load_project(&path).unwrap();
    assert_eq!(loaded.graph, h.studio.graph);
    close(positions(&loaded.graph, id)[0], Vec3::Z * 1.5);
    close(positions(&loaded.graph, id)[1], Vec3::X * 2.);
}

#[test]
fn transferred_vertex_attribute_from_group_controls_subdivided_deform_mesh() {
    let mut g = Graph::empty();
    let [source, target, deform] = setup_influence(&mut g);
    let face = attribute(&mut g, deform, Element::Face, &[(0, 1.)]);
    let vertex = attribute(&mut g, deform, Element::Vertex, &[(0, 0.5)]);
    let sub = g.add(subdivide(Method::Simple, 1), Some(deform));
    assert!(g.connect(face, sub, 1));
    assert!(g.connect(vertex, sub, 1));
    let id = surface(&mut g, source, target, sub);
    g.connect_member(sub, id, 3);
    let influence = g.get(id).unwrap().inputs[3].unwrap();
    assert_eq!(g.attribute_domain(influence), Some(Element::Vertex));
    let expected = positions(&g, sub);
    let actual = positions(&g, id);
    assert!(expected.len() > 3);
    for (p, q) in expected.into_iter().zip(actual) {
        close(q, p + Vec3::Z * (2. - p.x - p.y));
    }
    assert!(g.validate().is_ok());
}
