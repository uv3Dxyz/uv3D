use super::*;

#[test]
fn blender_tab_and_f3_expose_full_compositor() {
    let mut h = transforms::cube();
    let render = h.add("Render");
    h.frame(vec![]);
    h.click(h.label("Add"));
    h.click(h.label("Blender 5.3"));
    h.frame(vec![Event::Text("Kuwahara".to_owned())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    let filter = *h.studio.selected.last().unwrap();
    let n = h.studio.graph.get(filter).unwrap();
    assert_eq!(n.kind.name(), "Kuwahara");
    assert_eq!(n.inputs[0], Some(render));
    h.label("Evaluated in background Blender");
    h.key(Key::F3, Modifiers::NONE);
    h.frame(vec![Event::Text("blender exposure".to_owned())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    let n = h
        .studio
        .graph
        .get(*h.studio.selected.last().unwrap())
        .unwrap();
    assert!(
        matches!(&n.kind, Kind::Compositor(c) if matches!(c.op,crate::render::Op::Blender(id) if id.identifier()=="CompositorNodeExposure"))
    );
    assert_eq!(n.inputs[0], Some(filter));
    h.studio.graph.validate().unwrap();
}
#[test]
fn viewer_toggle_and_compositor_menu() {
    let mut h = transforms::cube();
    h.key(Key::F11, Modifiers::NONE);
    assert!(h.studio.has_panel(Editor::RenderViewer));
    h.label("Render Viewer");
    h.key(Key::F11, Modifiers::NONE);
    assert!(!h.studio.has_panel(Editor::RenderViewer));
    let id = h.add("Render");
    assert_eq!(h.studio.graph.active_render(), Some(id));
    h.frame(vec![]);
    let add = h.label("Add");
    h.click(add);
    h.click(h.label("Compositor"));
    h.click(h.label("Exposure"));
    let node = h
        .studio
        .graph
        .get(*h.studio.selected.last().unwrap())
        .unwrap();
    assert!(matches!(&node.kind,Kind::Compositor(c) if c.op==crate::render::Op::Exposure));
    assert_eq!(node.inputs, [Some(id)]);
    h.studio.graph.validate().unwrap();
}

#[test]
#[ignore = "requires a Vulkan device"]
fn f12_renders_snapshot_and_escape_cancels_without_closing_viewer() {
    let mut h = transforms::cube();
    let camera = h.studio.camera.capture_camera(&h.studio.graph);
    h.key(Key::F12, Modifiers::NONE);
    let id = h
        .studio
        .graph
        .active_render()
        .expect("F12 creates a render node");
    let Kind::Render(s) = &h.studio.graph.get(id).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(s.camera, camera);
    assert!(h.studio.has_panel(Editor::RenderViewer));
    assert!(h.studio.renders.busy());
    h.key(Key::Escape, Modifiers::NONE);
    let wait = |h: &mut Harness| {
        let start = std::time::Instant::now();
        while h.studio.renders.busy() {
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(20));
            h.frame(vec![]);
        }
        h.frame(vec![]);
    };
    wait(&mut h);
    assert!(h.studio.has_panel(Editor::RenderViewer));
    h.label("Render cancelled");
    let dir = tempfile::tempdir().unwrap();
    let g = &mut h.studio.graph;
    g.timeline.start = 5;
    g.timeline.end = 6;
    let Kind::Render(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.folder = dir.path().to_owned();
    s.width = 80;
    s.height = 61;
    h.key(Key::F12, Modifiers::CTRL);
    assert!(h.studio.renders.busy());
    h.key(Key::F11, Modifiers::NONE);
    assert!(!h.studio.has_panel(Editor::RenderViewer));
    let Kind::Render(s) = &mut h.studio.graph.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.width = 42;
    wait(&mut h);
    for frame in [5, 6] {
        let file = dir.path().join(format!("frame_{frame:04}.png"));
        assert_eq!(image::image_dimensions(file).unwrap(), (80, 61));
    }
    assert_eq!(h.studio.graph.timeline.frame, 1);
    h.key(Key::F11, Modifiers::NONE);
    h.label("Save As…");
    assert!(h.labels.iter().any(|(s, _)| s.starts_with("Scene changed")));
    h.key(Key::F12, Modifiers::NONE);
    wait(&mut h);
    h.label("Compare");
}
