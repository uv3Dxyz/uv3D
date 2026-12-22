use super::*;

// Compare the actual projected markers in each pane, including the frame
// where input arrives. A late camera copy would move one marker a frame later.
fn markers(h: &Harness) -> [Vec2; 2] {
    let body = h.rect("orbit");
    [false, true].map(|right| {
        let center = body.center() + vec2(body.width() * if right { 0.25 } else { -0.25 }, 0.);
        let (_, pos) = h
            .labels
            .iter()
            .find(|(text, pos)| {
                text == "1" && body.contains(*pos) && (pos.x > body.center().x) == right
            })
            .expect("missing pair marker");
        *pos - center
    })
}

fn linked(h: &Harness) -> Vec2 {
    let [a, b] = markers(h);
    assert!((a - b).length() < 0.1, "markers diverged: {a:?} {b:?}");
    a
}

fn exercise(name: &str) {
    let mut h = Harness::new(vec2(1500., 1000.));
    h.studio.graph = Graph::empty();
    let ids = meshes(
        &mut h.studio.graph,
        Transform {
            translation: [7., -4., 2.],
            scale: [3.; 3],
            ..Default::default()
        },
    );
    h.studio.selected = ids.to_vec();
    h.frame(vec![]);
    let id = h.add(name);
    h.frame(vec![]);
    let body = h.rect("orbit");
    let offset = vec2(body.width() * 0.25, 0.);
    let (left, right) = (body.center() - offset, body.center() + offset);
    for c in [left, right] {
        h.click(c + vec2(-40., 20.));
        if name == "Splines To Point Pairs" {
            h.click(c + vec2(35., -20.));
            h.key(Key::Enter, Modifiers::NONE);
        }
    }
    let initial = linked(&h);
    assert!(!h.studio.graph.get(id).unwrap().sync_cameras);
    let kind = h.studio.graph.get(id).unwrap().kind.clone();
    h.drag(PointerButton::Middle, right, right + vec2(36., -19.));
    let [a, b] = markers(&h);
    assert!((a - initial).length() < 0.1);
    assert!((b - initial).length() > 4.);
    let toggle = h.label("Sync Cameras");
    assert!(toggle.x < body.right() && toggle.y < body.top());
    h.click(toggle);
    assert!(h.studio.graph.get(id).unwrap().sync_cameras);
    assert!((linked(&h) - b).length() < 0.1);
    let saved = serde_json::to_vec(&h.studio.graph).unwrap();
    let restored: Graph = serde_json::from_slice(&saved).unwrap();
    restored.validate().unwrap();
    assert!(restored.get(id).unwrap().sync_cameras);

    // Drive from the left, then pan and zoom from the right.
    h.drag(PointerButton::Middle, left, left + vec2(-23., 15.));
    let rotated = linked(&h);
    assert!((rotated - b).length() > 4.);
    let delta = vec2(26., 17.);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.pointer_button(PointerButton::Middle, right, true);
    h.frame(vec![Event::PointerMoved(right + delta)]);
    let panned = linked(&h);
    assert!((panned - rotated - delta).length() < 0.1);
    h.pointer_button(PointerButton::Middle, right + delta, false);
    h.frame(vec![
        Event::ModifiersChanged(Modifiers::NONE),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., 60.),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!((linked(&h) - panned).length() > 0.1);
    h.frame(vec![Event::PointerMoved(left)]);
    h.key(Key::F, Modifiers::NONE);
    assert!((linked(&h) - initial).length() < 0.1);
    assert_eq!(h.studio.graph, restored);

    h.click(toggle);
    h.drag(PointerButton::Middle, left, left + vec2(39., 8.));
    let [a, b] = markers(&h);
    assert!((b - initial).length() < 0.1);
    assert!((a - b).length() > 4.);
    assert_eq!(h.studio.graph.get(id).unwrap().kind, kind);
}

#[test]
fn sync_point_pair_cameras() {
    exercise("Select Point Pairs");
}

#[test]
fn sync_spline_pair_cameras() {
    exercise("Splines To Point Pairs");
}

#[test]
fn property_sync_works_for_existing_splines_and_is_local_to_the_node() {
    let mut h = Harness::new(vec2(1500., 1000.));
    let mut g = Graph::empty();
    let path = [[-1., 0., 0.], [0., 0., 1.], [1., 0., 0.]];
    let ids = [0, 1].map(|_| spline(&mut g, &path, false));
    let kind = Kind::SplinesToPointPairs(Default::default());
    let p = g.add_from_selection(kind.clone(), &ids);
    let other = g.add_from_selection(kind, &ids);
    h.studio.graph = g;
    h.studio.selected = vec![p];
    h.frame(vec![]);
    let body = h.rect("orbit");
    let (_, label) = h
        .labels
        .iter()
        .find(|(t, p)| t == "Sync Cameras" && p.x > body.right())
        .unwrap();
    h.click(pos2(
        body.right() + 0.55 * (h.size.x - body.right()),
        label.y,
    ));
    assert!(h.studio.graph.get(p).unwrap().sync_cameras);
    assert!(!h.studio.graph.get(other).unwrap().sync_cameras);
    let before = linked(&h);
    let start = body.center() + vec2(body.width() * 0.25, 0.);
    h.drag(PointerButton::Middle, start, start + vec2(56., 25.));
    assert!((linked(&h) - before).length() > 1.);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(!h.studio.graph.get(p).unwrap().sync_cameras);
    h.key(Key::Y, Modifiers::COMMAND);
    assert!(h.studio.graph.get(p).unwrap().sync_cameras);
}
