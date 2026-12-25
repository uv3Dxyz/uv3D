use super::*;
use crate::{geometry::Tube, modeling::SoftAlignment};
use std::time::{Duration, Instant};

fn setup() -> (Graph, NodeId, NodeId) {
    let mut g = Graph::empty();
    let a = g.add(
        Kind::Source(Primitive::Tube(Tube {
            segments: 64,
            sides: 16,
            ..Tube::TORUS
        })),
        None,
    );
    let b = g.add(
        Kind::Transform(Transform {
            translation: [0., 0., 0.04],
            ..Default::default()
        }),
        Some(a),
    );
    (g, a, b)
}

fn preview(g: &Graph, id: NodeId) -> (Vec<Vec3>, bool) {
    let mut incomplete = false;
    let positions = g.models.preview(|| {
        let p = surface::positions(g, id);
        incomplete = g.models.preview_incomplete();
        p
    });
    let _ = g.models.finish_previews();
    (positions, incomplete)
}

fn finish(g: &Graph, id: NodeId) -> Vec<Vec3> {
    let start = Instant::now();
    loop {
        let (p, busy) = preview(g, id);
        if !busy {
            return p;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "preview did not finish"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn preview_drops_stale_fits_and_reuses_completed_registration() {
    let (mut g, a, b) = setup();
    let id = g.add_from_selection(
        Kind::SoftAlignment(SoftAlignment {
            levels: 1,
            iterations: 2,
            ..Default::default()
        }),
        &[a, b],
    );
    let input = surface::positions(&g, a);
    let (first, busy) = preview(&g, id);
    assert!(busy);
    assert_eq!(first, input);
    let Kind::Transform(t) = &mut g.get_mut(b).unwrap().kind else {
        panic!()
    };
    t.translation[2] = -0.07;
    let expected = surface::positions(&g.clone(), id);
    assert_ne!(input, expected);
    assert_eq!(finish(&g, id), expected);
    assert!(g.models.take_preview_refresh());
    assert!(!preview(&g, id).1);
    assert!(!g.models.take_preview_refresh());
    let Kind::SoftAlignment(s) = &mut g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s.strength = 0.5;
    let (half, busy) = preview(&g, id);
    assert!(!busy);
    for ((p, a), b) in half.into_iter().zip(input).zip(expected) {
        surface::close(p, a.midpoint(b));
    }
}

#[test]
fn finished_preview_reaches_the_studio_and_keeps_undo_clean() {
    let (mut g, a, b) = setup();
    let id = g.add_from_selection(
        Kind::SoftAlignment(SoftAlignment {
            levels: 1,
            iterations: 2,
            ..Default::default()
        }),
        &[a, b],
    );
    let mut h = Harness::new(vec2(1480., 980.));
    h.studio.graph = g.clone();
    h.studio.selected = vec![id];
    let start = Instant::now();
    loop {
        h.frame(vec![]);
        if !h.labels.iter().any(|(s, _)| s.starts_with("Computing")) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "studio did not finish the preview"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let (p, busy) = preview(&h.studio.graph, id);
    assert!(!busy);
    assert_eq!(p, surface::positions(&g, id));
    assert_eq!(h.studio.graph, g);
}

#[test]
fn exact_evaluation_during_a_preview_never_exports_the_input() {
    let (mut g, a, b) = setup();
    let id = g.add_from_selection(Kind::TransferMorphs(Default::default()), &[a, b, a]);
    let save = g.add(Kind::SaveObj(None), Some(id));
    let (first, busy) = preview(&g, id);
    assert!(busy);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("while-fitting.obj");
    g.save_obj(save, &path).unwrap();
    assert_eq!(g.models.finish_previews(), None);
    let reloaded = imported(&mut g, &fs::read_to_string(path).unwrap());
    let exact = surface::positions(&g, id);
    assert_ne!(first, exact);
    assert_eq!(g.models.finish_previews(), None);
    assert_eq!(finish(&g, id), exact);
    let saved = surface::positions(&g, reloaded);
    assert_eq!(saved.len(), exact.len());
    for (p, q) in saved.iter().zip(surface::positions(&g, b)) {
        surface::close(*p, q);
    }
}

#[test]
fn symmetry_and_morph_chain_waits_for_upstream_completion() {
    let (mut g, a, b) = setup();
    let fixed = g.add(Kind::FixSymmetry(Default::default()), Some(a));
    let id = g.add_from_selection(Kind::TransferMorphs(Default::default()), &[a, b, fixed]);
    assert!(preview(&g, id).1);
    let completed = finish(&g, id);
    assert!(g.models.error(fixed, 0).is_none());
    assert_eq!(completed, surface::positions(&g.clone(), id));
    assert_ne!(completed, surface::positions(&g, a));
    assert_eq!(g.models.finish_previews(), None);
}

#[test]
fn performance_independent_branches_run_and_cancel_separately() {
    let (mut g, _, b) = setup();
    let cache = || Kind::Process(crate::modeling::Process::Cache { frozen: None });
    let left = g.add(cache(), Some(b));
    let right = g.duplicate(&[left])[0];
    g.models.preview(|| g.evaluate());
    assert_eq!(g.models.jobs().len(), 2);
    g.models.pause_job(left, true);
    g.models.preview(|| g.evaluate_node(left));
    assert!(g.models.jobs().iter().any(|j| j.0 == left && j.4));
    let _ = finish(&g, right);
    assert!(g.models.jobs().iter().any(|j| j.0 == left && j.4));
    g.models.pause_job(left, false);
    let _ = finish(&g, left);
    assert!(g.models.jobs().is_empty());
    // Even when other caches exhaust the entire budget there's no
    // frame-by-frame restart of the current asynchronous output.
    g.trim_caches(0);
    assert!(!preview(&g, left).1);
    g.trim_caches(0);
    assert!(g.trim_caches(0).1 > 0);
    assert!(preview(&g, left).1);
}
