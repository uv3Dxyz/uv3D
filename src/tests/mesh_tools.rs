use super::*;
use crate::modeling::Process;

#[test]
fn tab_can_add_every_processing_node_and_show_its_inspector() {
    for process in Process::ALL {
        let mut h = transforms::cube();
        let at = h.rect("canvas").center_bottom() - vec2(0., 35.);
        h.tab_search(at, process.name());
        h.key(Key::Enter, Modifiers::NONE);
        h.click(at);
        h.frame(vec![]);
        let node = h.studio.graph.get(h.studio.selected[0]).unwrap();
        assert_eq!(node.kind, Kind::Process(process.clone()));
        assert_eq!(node.inputs.len(), process.inputs());
        h.studio.graph.validate().unwrap();
        h.label(process.name());
    }
}

#[test]
fn manual_retopology_clicks_four_corners_and_commits_an_undoable_mesh() {
    let mut h = transforms::cube();
    h.click(h.label("Scene"));
    h.click(h.label("Manual retopology…"));
    let start = std::time::Instant::now();
    while !h.labels.iter().any(|(s, _)| s == "Create mesh") {
        assert!(start.elapsed().as_secs() < 5, "Retopology did not open");
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.frame(vec![]);
    }
    for p in [
        pos2(655., 430.),
        pos2(780., 430.),
        pos2(780., 555.),
        pos2(655., 555.),
    ] {
        h.click(p);
    }
    h.label("Faces  1    Corners  0");
    h.click(h.label("Create mesh"));
    h.frame(vec![]);
    let graph = &h.studio.graph;
    graph.validate().unwrap();
    let result = graph.get(h.studio.selected[0]).unwrap();
    let Kind::Mesh(Some(data)) = &result.kind else {
        panic!("Expected retopology output")
    };
    assert_eq!(data.geometry.topology.faces.len(), 1);
    assert_eq!(data.geometry.positions.len(), 4);
    let id = result.id;
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.studio.graph.get(id).is_none());
}
