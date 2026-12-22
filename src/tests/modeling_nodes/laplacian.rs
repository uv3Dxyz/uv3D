use super::{
    surface::{close, positions},
    *,
};
use crate::{modeling::LaplacianSmooth, tests::filters::attribute};

const PEAK: &str =
    "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 0 0 1\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\n";
const TETRA: &str = "v 0 0 0\nv 2 0 0\nv 0 1 0\nv 0 0 3\nf 3 2 1\nf 1 2 4\nf 2 3 4\nf 3 1 4\n";

fn smooth(g: &mut Graph, input: NodeId) -> NodeId {
    g.add(Kind::LaplacianSmooth(Default::default()), Some(input))
}

fn settings(g: &mut Graph, id: NodeId) -> &mut LaplacianSmooth {
    let Kind::LaplacianSmooth(s) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}

fn volume(p: &[Vec3]) -> f32 {
    (p[1] - p[0]).cross(p[2] - p[0]).dot(p[3] - p[0]) / 6.
}

#[test]
fn implicit_interior_and_boundary_solve_independently_on_an_open_mesh() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, PEAK);
    let id = smooth(&mut g, mesh);
    let before = positions(&g, mesh);
    assert_eq!(counts(&g, id), [5, 8, 4]);
    let s = settings(&mut g, id);
    assert_eq!(
        (
            s.factor,
            s.border,
            s.iterations,
            s.axes,
            s.normalized,
            s.preserve_volume
        ),
        (0.01, 0.01, 1, [true; 3], true, true)
    );
    s.factor = 1.;
    s.border = 0.;
    let after = positions(&g, id);
    assert_eq!(after[..4], before[..4]);
    close(after[4], Vec3::Z * 0.5);
    assert_eq!(g.models.smoothed_count(id), 1);
    let frame = g.evaluate_node(id);
    assert!(Arc::ptr_eq(
        &frame.parts[0].deformations[0].positions,
        &g.evaluate_node(id).parts[0].deformations[0].positions
    ));
    settings(&mut g, id).iterations = 2;
    close(positions(&g, id)[4], Vec3::Z * 0.25);
    let s = settings(&mut g, id);
    s.iterations = 1;
    s.factor = 0.;
    s.border = 0.5;
    let v = positions(&g, id);
    for i in 0..4 {
        close(v[i], before[i] * 0.5);
    }
    close(v[4], before[4]);
    let s = settings(&mut g, id);
    s.border = -0.5;
    s.factor = -1.;
    for (&a, b) in before.iter().zip(positions(&g, id)) {
        close(b, a * 1.5);
    }
    settings(&mut g, id).iterations = 0;
    assert_eq!(positions(&g, id), before);
    assert!(g.validate().is_ok());
}

#[test]
fn cotangents_preserve_an_off_center_flat_fan_and_normalization_controls_area_scaling() {
    let mut g = Graph::empty();
    let flat = imported(&mut g, &PEAK.replace("v 0 0 1", "v 0.6 -0.3 0"));
    let id = smooth(&mut g, flat);
    let s = settings(&mut g, id);
    s.factor = 5.;
    s.border = 0.;
    close(positions(&g, id)[4], Vec3::new(0.6, -0.3, 0.));
    let peak = imported(&mut g, PEAK);
    assert!(g.connect(peak, id, 0));
    let s = settings(&mut g, id);
    s.factor = 1.;
    s.normalized = false;
    // Each of the four triangles contributes three corner areas.
    let scaled = 1. / (4. * 12. * 2_f32.sqrt());
    close(positions(&g, id)[4], Vec3::Z / (1. + scaled));
    settings(&mut g, id).normalized = true;
    close(positions(&g, id)[4], Vec3::Z / 2.);
}

#[test]
fn sparse_weights_control_both_strengths_per_pass_and_mismatches_pass_through() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, PEAK);
    let mask = attribute(&mut g, mesh, Element::Vertex, &[(0, 0.25), (4, 0.5)]);
    let id = smooth(&mut g, mask);
    let node = g.get(id).unwrap();
    assert_eq!(node.inputs, [Some(mesh), Some(mask)]);
    assert_eq!(node.input_socket_count(), 2);
    assert_eq!(node.input_label(node.links().last().unwrap()), "Influence");
    let s = settings(&mut g, id);
    s.factor = 2.;
    s.border = 2.;
    s.iterations = 2;
    let before = positions(&g, mesh);
    let after = positions(&g, id);
    assert_eq!(before[1..4], after[1..4]);
    close(after[0], before[0] * 0.25);
    // Interior uses the solved rim, including the weighted moving corner.
    close(after[4], Vec3::new(0.125, 0.125, 0.25));
    assert_eq!(g.models.smoothed_count(id), 2);
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(positions(&g, id), before);
    let other = imported(&mut g, PEAK);
    let wrong = attribute(&mut g, other, Element::Vertex, &[(4, 1.)]);
    assert!(g.connect(wrong, id, 1));
    assert!(g.modifier_mask(g.get(id).unwrap()).is_err());
    assert_eq!(positions(&g, id), before);
    for domain in [Element::Edge, Element::Face] {
        let invalid = attribute(&mut g, mesh, domain, &[(0, 1.)]);
        assert!(!g.connect(invalid, id, 1));
    }
    g.disconnect(id, 1);
    close(positions(&g, id)[4], Vec3::Z / 9.);
    assert!(g.validate().is_ok());
}

#[test]
fn volume_correction_is_per_shell_and_respects_pins_and_axis_locks() {
    let mut g = Graph::empty();
    let mesh = imported(&mut g, TETRA);
    imported(
        &mut g,
        "v 10 0 0\nv 11 0 0\nv 10 2 0\nv 10 0 1\nf 1 3 2\nf 1 2 4\nf 2 3 4\nf 3 1 4\n",
    );
    let joined = g.add(Kind::JoinMesh, None);
    assert_eq!(g.get(joined).unwrap().inputs[0], Some(mesh));
    let id = smooth(&mut g, joined);
    let s = settings(&mut g, id);
    s.factor = 0.3;
    s.iterations = 3;
    s.preserve_volume = false;
    let original = positions(&g, joined);
    let small = positions(&g, id);
    assert!(volume(&small) < 0.9 * volume(&original));
    settings(&mut g, id).preserve_volume = true;
    for axes in [[true; 3], [true, false, true], [false, false, true]] {
        settings(&mut g, id).axes = axes;
        let v = positions(&g, id);
        for off in [0, 4] {
            assert!((volume(&original[off..]) - volume(&v[off..])).abs() < 1e-5);
        }
        for (&a, b) in original.iter().zip(v) {
            for i in 0..3 {
                if !axes[i] {
                    assert_eq!(a[i], b[i]);
                }
            }
        }
    }
    let mask = attribute(
        &mut g,
        joined,
        Element::Vertex,
        &[(0, 0.4), (2, 1.), (3, 0.6)],
    );
    assert!(g.connect(mask, id, 1));
    settings(&mut g, id).axes = [true; 3];
    let weighted = positions(&g, id);
    assert_eq!(weighted[..4], original[..4]);
    assert_eq!(weighted[5], original[5]);
    assert_ne!(weighted[4], original[4]);
    assert!((volume(&weighted[4..]) - volume(&original[4..])).abs() < 1e-5);
    settings(&mut g, id).axes = [false; 3];
    assert!(
        g.evaluate_node(id)
            .parts
            .iter()
            .all(|p| p.deformations.is_empty())
    );
}

#[test]
fn local_axes_loose_edges_and_upstream_edits_keep_their_own_coordinates() {
    let mut g = Graph::empty();
    let base = imported(&mut g, "v 0 0 0\nv 2 2 2\nv 3 0 0\nl 1 2\n");
    let tr = g.add(
        Kind::Transform(Transform {
            rotation: [0., 0., 90.],
            ..Default::default()
        }),
        Some(base),
    );
    let id = smooth(&mut g, tr);
    let s = settings(&mut g, id);
    s.border = 0.25;
    s.axes = [true, false, false];
    let v = positions(&g, id);
    close(v[0], Vec3::Y * 0.5);
    close(v[1], Vec3::new(-2., 1.5, 2.));
    close(v[2], Vec3::Y * 3.);
    let mask = attribute(&mut g, base, Element::Vertex, &[(1, 1.)]);
    assert!(g.connect(mask, tr, 1));
    let Kind::Transform(t) = &mut g.get_mut(tr).unwrap().kind else {
        panic!()
    };
    t.rotation = [0.; 3];
    t.translation = [2., 0., 0.];
    close(positions(&g, id)[0], Vec3::X);
    let downstream = g.add(Kind::Transform(Default::default()), Some(id));
    assert!(g.connect(mask, downstream, 1));
    assert!(!g.connect(downstream, id, 0));
    g.remove(&[id]);
    assert_eq!(g.get(downstream).unwrap().primary_input(), Some(tr));
    assert!(g.validate().is_ok());
}

#[test]
fn invalid_parameters_and_overflow_never_emit_partial_geometry() {
    let mut g = Graph::empty();
    let id = g.add(Kind::LaplacianSmooth(Default::default()), None);
    assert!(positions(&g, id).is_empty());
    assert!(g.models.error(id, 0).is_some());
    let mesh = imported(&mut g, PEAK);
    assert!(g.connect(mesh, id, 0));
    settings(&mut g, id).border = f32::NAN;
    assert!(g.validate().is_err());
    settings(&mut g, id).border = 0.;
    settings(&mut g, id).factor = f32::INFINITY;
    assert!(g.validate().is_err());
    settings(&mut g, id).factor = -1.;
    settings(&mut g, id).iterations = 1001;
    assert!(g.validate().is_err());
    settings(&mut g, id).iterations = 1000;
    assert!(g.validate().is_ok());
    assert_eq!(positions(&g, id), positions(&g, mesh));
    assert!(g.models.error(id, 0).is_some());
    settings(&mut g, id).iterations = 1;
    close(positions(&g, id)[4], Vec3::Z * 1.5);
    assert_eq!(g.models.error(id, 0), None);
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
    h.tab_search(at, "laplacian smooth");
    h.key(Key::Enter, Modifiers::NONE);
    h.click(at);
    h.frame(vec![]);
    let id = h.studio.selected[0];
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(mesh), Some(mask)]
    );
    for label in ["Preserve Volume", "Normalized"] {
        h.click(pos2(1280., h.label(label).y));
    }
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(settings(&mut h.studio.graph, id).normalized);
    h.key(Key::Y, Modifiers::COMMAND);
    let axis = h
        .labels
        .iter()
        .find(|(label, p)| label == "X" && p.y == h.label("Axis").y)
        .unwrap()
        .1;
    h.click(axis);
    for (name, value) in [("Factor", "1/4"), ("Border", "-0.1"), ("Iterations", "3")] {
        h.frame(vec![
            Event::PointerMoved(pos2(1280., h.label(name).y)),
            Event::Paste(value.into()),
        ]);
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("laplacian.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    assert_eq!(
        *settings(&mut restored.graph, id),
        LaplacianSmooth {
            factor: 0.25,
            border: -0.1,
            iterations: 3,
            axes: [false, true, true],
            preserve_volume: false,
            normalized: false,
        }
    );
    assert_eq!(
        positions(&restored.graph, id),
        positions(&h.studio.graph, id)
    );
}
