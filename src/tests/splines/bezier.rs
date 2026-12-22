use super::*;
use crate::geometry::splines::ControlPoint;

fn focus(h: &mut Harness, target: Vec3) -> Pos2 {
    h.studio.camera = serde_json::from_value(serde_json::json!({
        "yaw":0.,"pitch":0.,"distance":10.,"target":target,"ortho":true,"grid":true,"wire":false
    }))
    .unwrap();
    h.frame(vec![]);
    let pos = h.rect("orbit").center();
    h.frame(vec![Event::PointerMoved(pos)]);
    pos
}

fn control(h: &Harness, id: NodeId) -> ControlPoint {
    let (_, scene) = h.studio.graph.edit_input(id);
    scene.parts[0].spline.as_ref().unwrap().points[2].clone()
}

fn select_anchor(h: &mut Harness, id: NodeId) {
    h.studio.selected = vec![id];
    let center = focus(h, control(h, id).position.into());
    h.key(Key::Tab, Modifiers::NONE);
    h.click(center);
    assert_eq!(h.studio.objects.count(), 1);
}

#[test]
fn drag_a_bezier_handle_and_transform_it_about_its_anchor() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let id = h.studio.graph.add(Kind::spline(SplineType::Bezier), None);
    select_anchor(&mut h, id);
    let before = control(&h, id);
    let tip = Vec3::from(before.position) + Vec3::from(before.right);
    let pos = focus(&mut h, tip);
    h.drag(PointerButton::Primary, pos, pos - vec2(0., 48.));
    let moved = control(&h, id);
    assert_eq!(moved.position, before.position);
    assert_eq!(moved.left, before.left);
    assert!(moved.right[2] > before.right[2] + 0.1);
    assert_eq!(h.studio.graph.nodes.len(), 1);
    transforms::begin(&mut h, Key::S, Key::X, false);
    h.frame(vec![Event::Text("2".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let scaled = control(&h, id);
    assert!((scaled.right[0] - moved.right[0] * 2.).abs() < 1e-5);
    transforms::begin(&mut h, Key::R, Key::Y, false);
    h.frame(vec![Event::Text("90".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let rotated = control(&h, id);
    assert!((rotated.right[2] + scaled.right[0]).abs() < 1e-5);
    assert_eq!(rotated.left, before.left);
    assert_eq!(rotated.position, before.position);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(control(&h, id), scaled);
    h.key(Key::Z, Modifiers::COMMAND);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(control(&h, id), before);
}

#[test]
fn left_handle_through_a_group_and_masked_scale_is_edited_in_world_space() {
    let mut h = Harness::new(vec2(1440., 920.));
    let mut c = Curve::default();
    c.add(SplineType::Bezier);
    h.studio.graph = Graph::empty();
    let g = &mut h.studio.graph;
    let id = g.add(Kind::Curve(c), None);
    let scene = g.evaluate_node(id);
    let mesh = MeshCache::default().update(&scene, None);
    let mut mask = Attribute::default();
    mask.write(
        &scene,
        &mesh,
        id,
        [(scene.parts[0].key.clone(), [(2, 1.)].into())].into(),
    );
    let scaled = g.add_transform(
        id,
        Transform {
            scale: [2., 1., 1.],
            ..Default::default()
        },
        Some(mask),
    );
    g.get_mut(scaled).unwrap().viewport_transform = true;
    select_anchor(&mut h, id);
    let before = control(&h, id);
    let pos = focus(
        &mut h,
        Vec3::from(before.position) + Vec3::from(before.left),
    );
    h.click(pos);
    transforms::begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::Text("1".into())]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(control(&h, id), before);
    transforms::begin(&mut h, Key::G, Key::X, false);
    h.frame(vec![Event::Text("1".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    let after = control(&h, id);
    assert!((after.left[0] - before.left[0] - 1.).abs() < 1e-5);
    assert_eq!(after.right, before.right);
    let extrude = h.studio.graph.add(Kind::EXTRUDE_CURVE, Some(id));
    assert_eq!(h.studio.graph.get(extrude).unwrap().inputs, [Some(scaled)]);
    h.studio.graph.validate().unwrap();
}
