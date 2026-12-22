use super::{
    surface::{close, positions},
    *,
};
use crate::{
    modeling::{CorrectiveSmooth, SmoothType},
    tests::filters::attribute,
};

const PEAK: &str =
    "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 0 0 1\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\n";

fn correct(g: &mut Graph, input: NodeId) -> NodeId {
    g.add(Kind::CorrectiveSmooth(Default::default()), Some(input))
}

fn settings(g: &mut Graph, id: NodeId) -> &mut CorrectiveSmooth {
    let Kind::CorrectiveSmooth(s) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}

fn lift(g: &mut Graph, mesh: NodeId) -> NodeId {
    let center = attribute(g, mesh, Element::Vertex, &[(4, 1.)]);
    g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 1.],
            ..Default::default()
        }),
        Some(center),
    )
}

#[test]
fn original_coordinates_survive_until_only_smooth_or_scale_changes() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, PEAK);
    let id = correct(&mut g, mesh);
    assert_eq!(
        *settings(&mut g, id),
        CorrectiveSmooth {
            factor: 0.5,
            iterations: 5,
            scale: 1.,
            smooth_type: SmoothType::Simple,
            only_smooth: false,
            pin_boundaries: false
        }
    );
    let original = positions(&g, mesh);
    assert_eq!(positions(&g, id), original);
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    let s = settings(&mut g, id);
    s.iterations = 1;
    s.pin_boundaries = true;
    s.scale = 1.5;
    let v = positions(&g, id);
    close(v[4], Vec3::Z * 1.25);
    assert_eq!(v[..4], original[..4]);
    settings(&mut g, id).only_smooth = true;
    close(positions(&g, id)[4], Vec3::Z * 0.5);
    assert_eq!(g.models.smoothed_count(id), 1);
    settings(&mut g, id).pin_boundaries = false;
    close(positions(&g, id)[0], Vec3::new(-0.5, -0.5, 1. / 6.));
    settings(&mut g, id).iterations = 0;
    assert_eq!(positions(&g, id), original);
}

#[test]
fn bent_detail_uses_the_smoothed_corner_frames_and_tracks_the_current_pose() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, PEAK);
    let edit = lift(&mut g, mesh);
    let id = correct(&mut g, edit);
    let s = settings(&mut g, id);
    s.iterations = 1;
    s.pin_boundaries = true;
    let posed = positions(&g, edit);
    close(posed[4], Vec3::Z * 2.);
    let corrected = positions(&g, id);
    // Each face tilts from atan(0.5) to atan(1) after smoothing.
    // The four lateral components of the transported offset cancel.
    let detail = 0.5 * (1_f32.atan() - 0.5_f32.atan()).cos();
    close(corrected[4], Vec3::Z * (1. + detail));
    assert_eq!(corrected[..4], posed[..4]);
    let frame = g.evaluate_node(id);
    assert!(Arc::ptr_eq(
        &frame.parts[0].deformations[1].positions,
        &g.evaluate_node(id).parts[0].deformations[1].positions
    ));
    settings(&mut g, id).scale = 2.;
    close(positions(&g, id)[4], Vec3::Z * (1. + 2. * detail));
    settings(&mut g, id).scale = 0.;
    let smooth = positions(&g, id);
    close(smooth[4], Vec3::Z);
    settings(&mut g, id).scale = 3.;
    settings(&mut g, id).only_smooth = true;
    assert_eq!(positions(&g, id), smooth);
    settings(&mut g, id).only_smooth = false;
    settings(&mut g, id).scale = 1.;
    let Kind::Transform(t) = &mut g.get_mut(edit).unwrap().kind else {
        panic!()
    };
    t.translation[2] = 2.;
    close(
        positions(&g, id)[4],
        Vec3::Z * (1.5 + 0.5 * (1.5_f32.atan() - 0.5_f32.atan()).cos()),
    );
    assert_eq!(counts(&g, id), [5, 8, 4]);
    assert_eq!(
        g.evaluate_node(id).parts[0].key,
        g.evaluate_node(mesh).parts[0].key
    );
}

#[test]
fn rigid_pose_restores_detail_in_both_modes_after_a_topology_change() {
    let mut g = Graph::empty();
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    let sub = g.add(subdivide(Method::Simple, 1), Some(mesh));
    let weights: Vec<_> = (0..26).map(|id| (id, 1.)).collect();
    let mask = attribute(&mut g, sub, Element::Vertex, &weights);
    let edit = g.add(
        Kind::Transform(Transform {
            rotation: [-40., 28., 73.],
            translation: [1., -1., 2.],
            ..Default::default()
        }),
        Some(mask),
    );
    let id = correct(&mut g, edit);
    let posed = positions(&g, edit);
    for kind in SmoothType::ALL {
        let s = settings(&mut g, id);
        s.smooth_type = kind;
        s.only_smooth = false;
        for (&p, q) in posed.iter().zip(positions(&g, id)) {
            close(p, q);
        }
        settings(&mut g, id).only_smooth = true;
        assert!(positions(&g, id)[0].distance(posed[0]) > 0.1);
    }
    assert!(g.validate().is_ok());
}

#[test]
fn length_weight_uses_current_edge_lengths_and_respects_sparse_influence() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, "v 0 0 0\nv -1 0 0\nv 3 0 0\nv 4 5 6\nl 2 1 3\n");
    let mask = attribute(&mut g, mesh, Element::Vertex, &[(0, 0.5), (3, 1.)]);
    let id = correct(&mut g, mask);
    let node = g.get(id).unwrap();
    assert_eq!(node.inputs, [Some(mesh), Some(mask)]);
    assert_eq!(node.input_socket_count(), 2);
    assert_eq!(node.input_label(node.links().last().unwrap()), "Influence");
    let s = settings(&mut g, id);
    s.only_smooth = true;
    s.iterations = 1;
    let before = positions(&g, mesh);
    close(positions(&g, id)[0], Vec3::X * 0.25);
    settings(&mut g, id).smooth_type = SmoothType::LengthWeight;
    close(positions(&g, id)[0], Vec3::X * 0.5);
    settings(&mut g, id).iterations = 2;
    let result = positions(&g, id);
    close(result[0], Vec3::X * 0.75);
    assert_eq!(result[1..], before[1..]);
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(positions(&g, id), before);
    for domain in [Element::Edge, Element::Face] {
        let other = imported(&mut g, PEAK);
        let invalid = attribute(&mut g, other, domain, &[(0, 1.)]);
        assert!(!g.connect(invalid, id, 1));
    }
    let other = imported(&mut g, PEAK);
    let wrong = attribute(&mut g, other, Element::Vertex, &[(0, 1.)]);
    assert!(g.connect(wrong, id, 1));
    assert!(g.modifier_mask(g.get(id).unwrap()).is_err());
    assert_eq!(positions(&g, id), before);
    g.disconnect(id, 1);
    settings(&mut g, id).iterations = 1;
    close(positions(&g, id)[0], Vec3::X);
}

#[test]
fn joined_parts_follow_weight_edits_without_losing_downstream_attribute_links() {
    let mut g = Graph::empty();
    let a = imported(&mut g, PEAK);
    lift(&mut g, a);
    let b = imported(&mut g, PEAK);
    lift(&mut g, b);
    let join = g.add(Kind::JoinMesh, None);
    let mask = attribute(&mut g, join, Element::Vertex, &[(4, 0.5)]);
    let id = correct(&mut g, mask);
    settings(&mut g, id).iterations = 1;
    let posed = positions(&g, join);
    let result = positions(&g, id);
    assert_eq!(posed[..9], result[..9]);
    assert!(result[9].z > 1.5 && result[9].z < 2.);
    let full = attribute(&mut g, join, Element::Vertex, &[(4, 1.)]);
    assert!(g.connect(full, id, 1));
    assert!(positions(&g, id)[9].z < result[9].z);
    let tr = g.add(Kind::Transform(Default::default()), Some(id));
    assert!(g.connect(mask, tr, 1));
    assert!(!g.connect(tr, id, 0));
    g.remove(&[id]);
    assert_eq!(g.get(tr).unwrap().primary_input(), Some(join));
    assert!(g.validate().is_ok());
}

#[test]
fn position_layers_are_replayed_against_the_original_shape() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, PEAK);
    let mask = attribute(&mut g, mesh, Element::Vertex, &[(4, 1.)]);
    let upstream = g.add(Kind::SmoothMesh(Default::default()), Some(mask));
    let id = g.add_from_selection(
        Kind::CorrectiveSmooth(Default::default()),
        &[upstream, mask],
    );
    settings(&mut g, id).iterations = 1;
    close(positions(&g, upstream)[4], Vec3::Z * 0.75);
    let expected = 0.375 + 0.5 * (0.5_f32.atan() - 0.375_f32.atan()).cos();
    close(positions(&g, id)[4], Vec3::Z * expected);
    let Kind::SmoothMesh(s) = &mut g.get_mut(upstream).unwrap().kind else {
        panic!()
    };
    s.factor = 0.;
    assert_eq!(positions(&g, id), positions(&g, mesh));
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
}

#[test]
fn invalid_settings_or_unstable_smoothing_leave_the_mesh_intact() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, PEAK);
    let id = correct(&mut g, mesh);
    settings(&mut g, id).scale = f32::NAN;
    assert!(g.validate().is_err());
    settings(&mut g, id).scale = 1.;
    settings(&mut g, id).factor = f32::INFINITY;
    assert!(g.validate().is_err());
    settings(&mut g, id).factor = -3.;
    settings(&mut g, id).iterations = 1001;
    assert!(g.validate().is_err());
    settings(&mut g, id).iterations = 1000;
    settings(&mut g, id).only_smooth = true;
    assert!(g.validate().is_ok());
    assert_eq!(positions(&g, id), positions(&g, mesh));
    assert!(g.models.error(id, 0).is_some());
    settings(&mut g, id).factor = 0.;
    assert_eq!(positions(&g, id), positions(&g, mesh));
    assert!(g.models.error(id, 0).is_none());
}

#[test]
fn tab_menu_controls_undo_and_save_round_trip() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let mask = attribute(
        &mut h.studio.graph,
        mesh,
        Element::Vertex,
        &[(0, 0.5), (1, 1.)],
    );
    h.studio.selected = vec![mesh, mask];
    h.frame(vec![]);
    let at = h.rect("canvas").center_bottom() - vec2(0., 35.);
    h.tab_search(at, "corrective smooth");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(mesh), Some(mask)]
    );
    h.label("Smooth Type");
    h.click(h.label("Simple"));
    h.click(h.label("Length Weight"));
    h.frame(vec![]);
    for (name, value) in [("Factor", "1/4"), ("Iterations", "12"), ("Scale", "1.25")] {
        h.frame(vec![
            Event::PointerMoved(pos2(1280., h.label(name).y)),
            Event::Paste(value.into()),
        ]);
    }
    for label in ["Pin Boundaries", "Only Smooth"] {
        h.click(pos2(1280., h.label(label).y));
    }
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(!settings(&mut h.studio.graph, id).only_smooth);
    h.key(Key::Y, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("corrective.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    assert_eq!(
        *settings(&mut restored.graph, id),
        CorrectiveSmooth {
            factor: 0.25,
            iterations: 12,
            scale: 1.25,
            smooth_type: SmoothType::LengthWeight,
            only_smooth: true,
            pin_boundaries: true,
        }
    );
    assert_eq!(
        positions(&restored.graph, id),
        positions(&h.studio.graph, id)
    );
}
