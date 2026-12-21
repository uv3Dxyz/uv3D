use super::filters::attribute;
use super::*;
use PointerButton::Secondary;

fn start(h: &mut Harness, p: Pos2) {
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.pointer_button(Secondary, p, true);
}

fn finish(h: &mut Harness, p: Pos2) {
    h.pointer_button(Secondary, p, false);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(!Popup::is_any_open(&h.ctx));
}

#[test]
fn freehand_cut_commits_once_on_release_and_undo_restores_the_stroke() {
    let mut h = Harness::new(vec2(1440., 920.));
    let before = h.studio.graph.clone();
    let top = h.node(1);
    let mid = h.node(2);
    let bottom = h.node(3);
    let a = top.center_bottom().lerp(mid.center_top(), 0.5);
    let b = mid.center_bottom().lerp(bottom.center_top(), 0.5);
    let dx = vec2(65., 0.);
    start(&mut h, a - dx);
    h.frame(vec![
        Event::PointerMoved(a + dx),
        Event::PointerMoved(b + dx),
    ]);
    assert_eq!(h.node(1), top);
    assert!(
        h.studio
            .editor
            .cut_hint()
            .unwrap()
            .starts_with("Cut 1 wire ")
    );
    assert_eq!(h.studio.graph, before);
    // Even when Ctrl comes up first the drag stays a cut through mouse-up.
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    finish(&mut h, b - dx);
    assert_eq!(h.studio.graph.get(2).unwrap().inputs, [None, None]);
    assert_eq!(h.studio.graph.get(3).unwrap().inputs, [None]);
    assert_eq!(h.node(1), top);
    assert_eq!(h.studio.selected, [1]);
    let after = h.studio.graph.clone();
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, after);
}

#[test]
fn escape_focus_loss_and_a_miss_preserve_the_graph_and_plain_right_drag_pans() {
    let mut h = Harness::new(vec2(1440., 920.));
    let top = h.node(1);
    let mid = top.center_bottom().lerp(h.node(2).center_top(), 0.5);
    let dx = vec2(60., 0.);
    for escape in [true, false] {
        start(&mut h, mid - dx);
        h.frame(vec![Event::PointerMoved(mid + dx)]);
        if escape {
            h.key(Key::Escape, Modifiers::NONE);
        } else {
            h.frame(vec![Event::WindowFocused(false)]);
        }
        h.frame(vec![Event::PointerMoved(mid - dx)]);
        finish(&mut h, mid - dx);
        assert_eq!(h.studio.graph, Graph::default());
        assert_eq!(h.node(1), top);
    }
    start(&mut h, mid + dx);
    finish(&mut h, mid + dx * 2.);
    assert_eq!(h.studio.graph, Graph::default());
    assert_eq!(h.node(1), top);
    h.drag(Secondary, mid - dx, mid + dx);
    assert_eq!(h.node(1).center(), top.center() + dx * 2.);
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn cuts_the_visible_bezier_instead_of_its_straight_chord() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let material = g.add(Kind::Material(Default::default()), Some(cube));
    g.get_mut(cube).unwrap().position = [-130., 0.];
    g.get_mut(material).unwrap().position = [130., 200.];
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let from = h.node(cube).center_bottom();
    let to = h.node(material).center_top();
    let dy = vec2(0., 10.);
    // The control points are 55% of the vertical span from each end.
    let chord = from.lerp(to, 0.25);
    start(&mut h, chord - dy);
    finish(&mut h, chord + dy);
    assert_eq!(h.studio.graph.get(material).unwrap().inputs, [Some(cube)]);
    let curve = pos2(from.lerp(to, 0.15625).x, from.lerp(to, 0.3109375).y);
    start(&mut h, curve - dy);
    finish(&mut h, curve + dy);
    assert_eq!(h.studio.graph.get(material).unwrap().inputs, [None]);
}

#[test]
fn cut_several_group_members_twice_without_shifting_untouched_inputs() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let [a, b, c] = [Element::Vertex, Element::Face, Element::Edge]
        .map(|domain| attribute(g, cube, domain, &[(0, 1.)]));
    let join = g.add(Kind::JoinMesh, None);
    for id in [a, b, c] {
        assert!(g.connect(id, join, 1));
    }
    for (id, pos) in [
        (cube, [-156., 0.]),
        (a, [-110., 95.]),
        (b, [95., 95.]),
        (c, [300., 95.]),
        (join, [0., 255.]),
    ] {
        g.get_mut(id).unwrap().position = pos;
    }
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let before = h.studio.graph.clone();
    let j = h.node(join);
    let group = j.right_top() - vec2(j.width() / 3., 0.);
    let first = h.node(b).center_bottom().lerp(group, 0.5) - vec2(16., 0.);
    let end = h.node(c).center_bottom().lerp(group, 0.5) + vec2(16., 0.);
    start(&mut h, first);
    h.frame(vec![Event::PointerMoved(end)]);
    assert!(
        h.studio
            .editor
            .cut_hint()
            .unwrap()
            .starts_with("Cut 2 wires ")
    );
    finish(&mut h, first);
    let joined = h.studio.graph.get(join).unwrap();
    assert_eq!(joined.attributes, [a]);
    assert_eq!(joined.inputs, [Some(cube), None]);
    assert!(h.studio.graph.validate().is_ok());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, before);
}

#[test]
fn fast_stroke_cuts_a_named_output_without_removing_the_socket_or_mesh() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let g = &mut h.studio.graph;
    let a = attribute(g, cube, Element::Vertex, &[(0, 1.)]);
    let join = g.add(Kind::JoinMesh, None);
    assert!(g.connect(a, join, 1));
    let pin = g.expose(join, a).unwrap();
    let transform = g.add(Kind::Transform(Default::default()), Some(join));
    assert!(g.connect(pin, transform, 1));
    for (id, pos) in [
        (cube, [0., 0.]),
        (a, [160., 80.]),
        (join, [0., 160.]),
        (transform, [0., 270.]),
    ] {
        g.get_mut(id).unwrap().position = pos;
    }
    h.studio.editor.reset_view();
    h.frame(vec![]);
    h.frame(vec![]);
    let start = h.node(join).center_bottom();
    let dest = h.node(transform);
    let mid = start.lerp(dest.right_top() - vec2(dest.width() / 3., 0.), 0.5);
    let dx = vec2(12., 0.);
    let button = |pos, pressed| Event::PointerButton {
        button: Secondary,
        pos,
        pressed,
        modifiers: Modifiers::CTRL,
    };
    h.frame(vec![
        button(mid - dx, true),
        Event::PointerMoved(mid + dx),
        button(mid + dx, false),
    ]);
    h.frame(vec![]);
    let g = &h.studio.graph;
    assert_eq!(g.get(transform).unwrap().inputs, [Some(join), None]);
    assert_eq!(g.get(join).unwrap().outputs[0].id, pin);
    assert!(g.evaluated_attribute(pin).is_ok());
    assert!(!Popup::is_any_open(&h.ctx));
}
