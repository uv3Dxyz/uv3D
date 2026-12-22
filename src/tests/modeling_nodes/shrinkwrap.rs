use super::{
    surface::{close, positions},
    *,
};
use crate::{
    modeling::{ProjectAxis, ProjectDirection, Shrinkwrap, WrapMethod, WrapSnap},
    tests::filters::attribute,
};

const PLANE: &str = "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nf 1 2 3 4\n";
const ABOVE: &str = "v 0.1 0.2 1\nv 0.8 0.2 1\nv 0.1 0.8 1\nf 1 2 3\n";

fn wrap(g: &mut Graph, source: NodeId, target: NodeId) -> NodeId {
    g.add_from_selection(Kind::Shrinkwrap(Default::default()), &[source, target])
}
fn settings(g: &mut Graph, id: NodeId) -> &mut Shrinkwrap {
    let Kind::Shrinkwrap(s) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}
fn plane(g: &mut Graph, z: f32) -> NodeId {
    let base = imported(g, PLANE);
    g.add(
        Kind::Transform(Transform {
            translation: [0., 0., z],
            ..Default::default()
        }),
        Some(base),
    )
}

#[test]
fn snap_modes_respect_both_sides_offset_and_the_open_boundary() {
    let mut g = Graph::empty();
    let source = imported(&mut g, "v 0.5 0.5 1\nv 0.5 1 -1\nv 3 0.5 1\nf 1 2 3\n");
    let target = imported(&mut g, PLANE);
    let id = wrap(&mut g, source, target);
    assert_eq!(
        g.get(id).unwrap().inputs,
        [Some(source), Some(target), None]
    );
    assert_eq!(g.evaluate().parts.len(), 1);
    assert_eq!(counts(&g, id), [3, 3, 1]);
    let input = g.evaluate_node(source);
    let result = g.evaluate_node(id);
    assert_eq!(input.parts[0].key, result.parts[0].key);
    assert_eq!(g.models.error(id, 0), None);
    assert!(Arc::ptr_eq(
        &result.parts[0].deformations[0].positions,
        &g.evaluate_node(id).parts[0].deformations[0].positions
    ));
    let before = positions(&g, source);
    settings(&mut g, id).offset = 0.25;
    for (mode, above, below) in [
        (WrapSnap::OnSurface, 0.25, -0.25),
        (WrapSnap::OutsideSurface, 0.25, 0.25),
        (WrapSnap::AboveSurface, 0.25, 0.25),
        (WrapSnap::Inside, -0.25, -1.),
        (WrapSnap::Outside, 1., 0.25),
    ] {
        settings(&mut g, id).snap = mode;
        let v = positions(&g, id);
        close(v[0], Vec3::new(0.5, 0.5, above));
        close(v[1], Vec3::new(0.5, 1., below));
        if mode == WrapSnap::OnSurface {
            close(
                v[2],
                Vec3::new(2., 0.5, 0.) + Vec3::new(1., 0., 1.).normalize() * 0.25,
            );
        } else if mode == WrapSnap::AboveSurface {
            close(v[2], Vec3::new(2., 0.5, 0.25));
        }
    }
    settings(&mut g, id).offset = 1.25;
    close(positions(&g, id)[0], Vec3::new(0.5, 0.5, 1.25));
    settings(&mut g, id).snap = WrapSnap::OnSurface;
    settings(&mut g, id).offset = -0.25;
    close(positions(&g, id)[0], Vec3::new(0.5, 0.5, -0.25));
    assert_eq!(positions(&g, source), before);
}

#[test]
fn project_chooses_nearest_allowed_hit_limits_distance_and_leaves_misses() {
    let mut g = Graph::empty();
    let low = plane(&mut g, 0.);
    let high = plane(&mut g, 3.);
    let target = g.add(Kind::JoinMesh, None);
    assert_eq!(g.get(target).unwrap().inputs, [Some(low), Some(high), None]);
    let source = imported(&mut g, "v 0.1 0.2 1\nv 0.5 0.6 2\nv 3 0.5 1\nf 1 2 3\n");
    let id = wrap(&mut g, source, target);
    let s = settings(&mut g, id);
    s.method = WrapMethod::Project;
    s.axis = ProjectAxis::Z;
    let check = |g: &Graph, z0: f32, z1: f32| {
        let v = positions(g, id);
        close(v[0], Vec3::new(0.1, 0.2, z0));
        close(v[1], Vec3::new(0.5, 0.6, z1));
        close(v[2], Vec3::new(3., 0.5, 1.));
    };
    check(&g, 0., 3.);
    settings(&mut g, id).direction = ProjectDirection::Positive;
    check(&g, 3., 3.);
    settings(&mut g, id).limit = 1.5;
    check(&g, 1., 3.);
    assert_eq!(g.models.shrinkwrap_count(id), 1);
    let s = settings(&mut g, id);
    s.direction = ProjectDirection::Negative;
    s.limit = 0.;
    check(&g, 0., 0.);
    settings(&mut g, id).axis = ProjectAxis::X;
    check(&g, 1., 2.);
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
}

#[test]
fn project_uses_local_axes_and_normals_across_transformed_meshes() {
    let mut g = Graph::empty();
    let plane_mesh = imported(&mut g, PLANE);
    let source = g.add(
        Kind::Transform(Transform {
            rotation: [0., 90., 0.],
            translation: [0., 0., 3.],
            scale: [0.5, 0.75, 1.],
            ..Default::default()
        }),
        Some(plane_mesh),
    );
    let target = plane(&mut g, 1.);
    let id = wrap(&mut g, source, target);
    let s = settings(&mut g, id);
    s.method = WrapMethod::Project;
    s.axis = ProjectAxis::X;
    s.direction = ProjectDirection::Positive;
    close(positions(&g, id)[0], Vec3::Z);
    settings(&mut g, id).axis = ProjectAxis::Normal;
    close(positions(&g, id)[0], Vec3::Z * 3.);
    let other = imported(&mut g, ABOVE);
    assert!(g.connect(other, id, 0));
    let Kind::Transform(t) = &mut g.get_mut(target).unwrap().kind else {
        panic!()
    };
    t.translation[2] = 2.;
    close(positions(&g, id)[0], Vec3::new(0.1, 0.2, 2.));
}

#[test]
fn nearest_vertex_and_target_normal_project_use_different_target_features() {
    let mut g = Graph::empty();
    let source = imported(
        &mut g,
        "v 0.6 0.2 2\nv -1.5 -0.5 -0.3\nv 0.1 0.2 0.5\nf 1 2 3\n",
    );
    let target = g.add(Kind::Source(Primitive::CUBE), None);
    let id = wrap(&mut g, source, target);
    close(positions(&g, id)[0], Vec3::new(0.6, 0.2, 1.));
    settings(&mut g, id).method = WrapMethod::TargetNormalProject;
    let v = positions(&g, id);
    // The smooth normals of a cube interpolate radially.
    close(v[0], Vec3::new(0.3, 0.1, 1.));
    close(v[1], Vec3::new(-1., -1. / 3., -0.2));
    close(v[2], Vec3::new(0.2, 0.4, 1.));
    settings(&mut g, id).snap = WrapSnap::Outside;
    settings(&mut g, id).method = WrapMethod::NearestVertex;
    close(positions(&g, id)[0], Vec3::ONE);
    settings(&mut g, id).offset = 0.5;
    let delta = Vec3::new(0.6, 0.2, 2.) - Vec3::ONE;
    close(positions(&g, id)[0], Vec3::ONE + delta.normalize() * 0.5);
    let patch = imported(&mut g, PLANE);
    assert!(g.connect(patch, id, 1));
    *settings(&mut g, id) = Shrinkwrap {
        method: WrapMethod::TargetNormalProject,
        ..Default::default()
    };
    close(positions(&g, id)[1], Vec3::ZERO);
}

#[test]
fn closed_target_handles_projection_from_the_center_and_coincident_vertices() {
    let mut g = Graph::empty();
    let source = imported(&mut g, "v 0 0 0\nv 1 1 1\nv 2 0.1 0.4\nf 1 2 3\n");
    let target = g.add(Kind::Source(Primitive::CUBE), None);
    let id = wrap(&mut g, source, target);
    let s = settings(&mut g, id);
    s.method = WrapMethod::Project;
    s.axis = ProjectAxis::Z;
    s.direction = ProjectDirection::Positive;
    let v = positions(&g, id);
    close(v[0], Vec3::Z);
    close(v[1], Vec3::ONE);
    close(v[2], Vec3::new(2., 0.1, 0.4));
    settings(&mut g, id).method = WrapMethod::TargetNormalProject;
    let v = positions(&g, id);
    assert!((v[0].length() - 1.).abs() < 1e-5, "{:?}", v[0]);
    close(v[1], Vec3::ONE);
    close(v[2], Vec3::new(1., 0.05, 0.2));
    assert!(g.connect(target, id, 0));
    settings(&mut g, id).snap = WrapSnap::AboveSurface;
    settings(&mut g, id).offset = 0.1;
    for (p, q) in positions(&g, target).into_iter().zip(positions(&g, id)) {
        close(q, p + 0.1 * p.normalize());
    }
    assert!(g.validate().is_ok());
}

#[test]
fn source_weights_blend_after_offset_and_follow_attribute_changes() {
    let mut g = Graph::empty();
    let source = imported(&mut g, ABOVE);
    let target = imported(&mut g, PLANE);
    let mask = attribute(&mut g, source, Element::Vertex, &[(0, 1.), (2, 0.25)]);
    let id = wrap(&mut g, mask, target);
    let node = g.get(id).unwrap();
    assert_eq!(node.inputs, [Some(source), Some(target), Some(mask)]);
    assert_eq!(node.input_socket_count(), 3);
    assert_eq!(node.input_label(node.links().last().unwrap()), "Influence");
    settings(&mut g, id).offset = 0.2;
    let v = positions(&g, id);
    close(v[0], Vec3::new(0.1, 0.2, 0.2));
    close(v[1], Vec3::new(0.8, 0.2, 1.));
    close(v[2], Vec3::new(0.1, 0.8, 0.8));
    let invert = g.add(Kind::InvertAttribute, Some(mask));
    assert!(g.connect(invert, id, 2));
    let inverted = positions(&g, id);
    close(inverted[0], Vec3::new(0.1, 0.2, 1.));
    close(inverted[2], Vec3::new(0.1, 0.8, 0.4));
    assert!(g.connect(mask, id, 2));
    g.attribute_mut(mask).unwrap().parts.clear();
    assert_eq!(positions(&g, id), positions(&g, source));
    let wrong = attribute(&mut g, target, Element::Vertex, &[(0, 1.)]);
    assert!(g.connect(wrong, id, 2));
    assert!(
        g.modifier_mask(g.get(id).unwrap())
            .unwrap_err()
            .contains("Source")
    );
    assert_eq!(positions(&g, id), positions(&g, source));
    for domain in [Element::Edge, Element::Face] {
        let invalid = attribute(&mut g, source, domain, &[(0, 1.)]);
        assert!(!g.connect(invalid, id, 2));
    }
    assert!(!g.connect(source, id, 2));
    assert!(!g.connect(mask, id, 1));
    g.disconnect(id, 2);
    assert_eq!(positions(&g, id).len(), 3);
    assert_eq!(g.models.shrinkwrap_count(id), 3);
    assert!(g.validate().is_ok());
}

#[test]
fn joined_sources_keep_part_identity_and_recover_after_missing_target() {
    let mut g = Graph::empty();
    let left = imported(&mut g, ABOVE);
    let right = imported(&mut g, ABOVE);
    let join = g.add(Kind::JoinMesh, None);
    assert_eq!(g.get(join).unwrap().inputs, [Some(left), Some(right), None]);
    let mask = attribute(&mut g, join, Element::Vertex, &[(1, 0.5)]);
    let id = g.add(Kind::Shrinkwrap(Default::default()), Some(join));
    let original = positions(&g, join);
    assert_eq!(original, positions(&g, id));
    assert!(g.models.error(id, 0).unwrap().contains("Target"));
    let target = plane(&mut g, -1.);
    assert!(g.connect(target, id, 1));
    assert!(g.connect(mask, id, 2));
    let v = positions(&g, id);
    assert_eq!(v[..4], original[..4]);
    close(v[4], Vec3::new(0.8, 0.2, 0.));
    assert_eq!(g.models.error(id, 0), None);
    let tr = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 1.],
            ..Default::default()
        }),
        Some(id),
    );
    assert!(g.connect(mask, tr, 1));
    close(positions(&g, tr)[4], Vec3::new(0.8, 0.2, 0.5));
    assert!(!g.connect(tr, id, 1));
    let copy = g.duplicate(&[id])[0];
    assert_eq!(positions(&g, copy), v);
    g.disconnect(id, 1);
    assert_eq!(original, positions(&g, id));
    g.remove(&[id]);
    assert_eq!(g.get(tr).unwrap().primary_input(), Some(join));
    assert!(g.validate().is_ok());
}

#[test]
fn shrinkwrap_menu_controls_undo_and_save_round_trip() {
    let mut h = transforms::cube();
    let g = &mut h.studio.graph;
    let source = imported(g, ABOVE);
    let target = imported(g, PLANE);
    let mask = attribute(g, source, Element::Vertex, &[(0, 0.5), (1, 1.)]);
    h.studio.selected = vec![source, target, mask];
    h.frame(vec![]);
    let id = h.add("Shrinkwrap");
    h.frame(vec![]);
    assert_eq!(
        h.studio.graph.get(id).unwrap().inputs,
        [Some(source), Some(target), Some(mask)]
    );
    h.label("Wrap Method");
    h.label("Snap Mode");
    h.label("Wrapped vertices");
    h.click(h.label("Nearest Surface Point"));
    h.click(h.label("Project"));
    h.frame(vec![]);
    h.label("Limit");
    h.click(h.label("Normal"));
    h.click(h.label("Z"));
    h.click(h.label("Both"));
    h.click(h.label("Negative"));
    h.click(h.label("On Surface"));
    h.click(h.label("Outside Surface"));
    h.click(pos2(1280., h.label("Offset").y));
    h.frame(vec![Event::Text("0.25".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    close(
        positions(&h.studio.graph, id)[0],
        Vec3::new(0.1, 0.2, 0.625),
    );
    h.key(Key::Z, Modifiers::COMMAND);
    close(positions(&h.studio.graph, id)[0], Vec3::new(0.1, 0.2, 0.5));
    h.key(Key::Y, Modifiers::COMMAND);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wrap.uv");
    h.studio.save_project(&path).unwrap();
    let mut restored = Studio::default();
    restored.load_project(&path).unwrap();
    assert_eq!(restored.graph, h.studio.graph);
    assert_eq!(
        *settings(&mut restored.graph, id),
        Shrinkwrap {
            method: WrapMethod::Project,
            snap: WrapSnap::OutsideSurface,
            axis: ProjectAxis::Z,
            direction: ProjectDirection::Negative,
            offset: 0.25,
            limit: 0.
        }
    );
    close(positions(&restored.graph, id)[1], Vec3::new(0.8, 0.2, 0.25));
    settings(&mut restored.graph, id).limit = -1.;
    assert!(restored.graph.validate().is_err());
}
