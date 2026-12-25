use super::*;

use crate::graph::{Constraint, ConstraintKind, ConstraintKind::*};
use glam::Vec3;
use std::path::Path;
use uv3d::parameters::ParameterRef;

fn example(name: &str) -> Graph {
    Studio::read_project(Path::new("examples").join(name).as_path())
        .unwrap()
        .graph
}

fn range(start: i32, end: i32) -> Options {
    Options {
        start,
        end,
        step: 1,
        all: false,
        new_take: false,
    }
}

fn bake(g: &Graph, ids: &[NodeId], options: Options) -> Graph {
    g.bake_fk(ids, options, |_| true).unwrap()
}

fn pose(g: &Graph, id: NodeId) -> Transform {
    g.posed_transform(g.get(id).unwrap(), &[])
}

fn influence(g: &Graph, id: NodeId) -> f32 {
    let Kind::Constraint(c) = g.get(id).unwrap().kind else {
        unreachable!()
    };
    c.influence
}

fn compare(
    g: &mut Graph,
    baked: &mut Graph,
    ids: &[NodeId],
    frames: impl IntoIterator<Item = i32>,
) {
    for frame in frames {
        g.seek(frame);
        baked.seek(frame);
        for &id in ids {
            let a = g.bone_space(Some(id), &[]).matrix;
            let b = baked.bone_space(Some(id), &[]).matrix;
            assert!(
                a.abs_diff_eq(b, 1e-4),
                "frame {frame}, bone {id}, {a:?} vs {b:?}"
            );
        }
    }
}

#[test]
fn constraint_bake_ik_range_matches_animated_chain_and_frees_the_target() {
    let mut g = example("IK-FK.uv");
    g.seek(21);
    let mut result = bake(&g, &[7], range(15, 68));
    assert_eq!(result.timeline.frame, 21);
    assert_eq!(result.get(2).unwrap().tracks, g.get(2).unwrap().tracks);
    for id in [4, 5] {
        let n = result.get(id).unwrap();
        assert_eq!(n.tracks.len(), 3);
        for track in &n.tracks {
            assert!(track.path.starts_with("rotation_"));
            for frame in 15..=68 {
                assert!(track.index(frame).is_ok());
            }
        }
    }
    compare(&mut g, &mut result, &[4, 5], 1..=97);
    for (frame, value) in [(14, 1.), (15, 0.), (48, 0.), (68, 0.), (69, 1.)] {
        result.seek(frame);
        assert_eq!(influence(&result, 7), value);
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("baked.uv");
    let app = Studio {
        graph: result,
        ..Default::default()
    };
    app.write_project_copy(&path).unwrap();
    let mut restored = Studio::read_project(&path).unwrap().graph;
    compare(&mut g, &mut restored, &[4, 5], 1..=97);
    restored.remove(&[2, 6, 7]);
    compare(&mut g, &mut restored, &[4, 5], 15..=68);
    restored.validate().unwrap();
}

#[test]
fn constraint_bake_preserves_smooth_and_bezier_curves_outside_the_range() {
    for mode in [
        Interpolation::Constant,
        Interpolation::Linear,
        Interpolation::Smooth,
        Interpolation::Bezier,
    ] {
        let mut g = example("Constraints.uv");
        let track = &mut g.get_mut(2).unwrap().tracks[0];
        for key in &mut track.keys {
            key.interpolation = mode;
        }
        if mode == Interpolation::Bezier {
            track.move_handle(1, 0, 1, [30., -0.8], true);
            track.move_handle(2, 0, 0, [43., 1.4], true);
        }
        let mut result = bake(&g, &[2], range(32, 41));
        assert_eq!(result.get(6).unwrap(), g.get(6).unwrap());
        for frame in 1..=97 {
            result.seek(frame);
            g.seek(frame);
            let before = pose(&g, 2);
            let after = pose(&result, 2);
            assert!(
                Vec3::from(before.translation).abs_diff_eq(after.translation.into(), 1e-5),
                "{mode:?} at {frame} {before:?} {after:?}"
            );
            let Kind::Transform(t) = result.get(2).unwrap().kind else {
                unreachable!()
            };
            if !(32..=41).contains(&frame) {
                let Kind::Transform(original) = g.get(2).unwrap().kind else {
                    unreachable!()
                };
                assert!(
                    (original.translation[2] - t.translation[2]).abs() < 1e-5,
                    "{mode:?} at {frame}"
                );
            }
            assert_eq!(
                influence(&result, 4),
                if (32..=41).contains(&frame) { 0. } else { 1. }
            );
        }
    }
}

#[test]
fn constraint_bake_stack_selection_uses_all_owners_and_keeps_unrelated_constraints_live() {
    let mut g = example("Constraints.uv");
    let other = g.add(
        Kind::Transform(Transform {
            translation: [-1., 2., 3.],
            rotation: [25., 4., 14.],
            scale: [0.5; 3],
            ..Default::default()
        }),
        None,
    );
    let child = g.add_from_selection(Kind::Constraint(Constraint::new(ChildOf)), &[other, 2]);
    let shared = g.add(Kind::Transform(Default::default()), None);
    assert!(g.connect(child, shared, 2));
    let mut result = bake(&g, &[4], range(1, 97));
    for frame in 1..=97 {
        g.seek(frame);
        result.seek(frame);
        for id in [2, shared] {
            let old = pose(&g, id);
            let new = pose(&result, id);
            assert_eq!(old.translation, new.translation);
            assert_eq!(old.scale, new.scale);
            assert!(old.rotation().abs_diff_eq(new.rotation(), 1e-5));
        }
        assert_eq!(influence(&result, child), 0.);
        assert_eq!(influence(&result, 4), 0.);
        assert_eq!(influence(&result, 6), 1.);
    }
    let mut all = bake(
        &g,
        &[],
        Options {
            all: true,
            ..range(1, 97)
        },
    );
    compare(&mut g, &mut all, &[5], 1..=97);
    assert_eq!(influence(&all, 6), 0.);
}

#[test]
fn constraint_bake_step_includes_endpoint_single_frame_and_euler_continuity() {
    let mut g = example("IK.uv");
    let opts = Options {
        step: 4,
        ..range(-1, 10)
    };
    let mut sampled = bake(&g, &[4], opts);
    let frames: Vec<_> = opts.frames().collect();
    assert_eq!(frames, [-1, 3, 7, 10]);
    for track in &sampled.get(5).unwrap().tracks {
        let inside: Vec<_> = track
            .keys
            .iter()
            .filter(|k| (-1..=10).contains(&k.frame))
            .map(|k| k.frame)
            .collect();
        assert_eq!(inside, frames);
        for pair in track.keys[1..track.keys.len() - 1].windows(2) {
            assert!((pair[0].value[0] - pair[1].value[0]).abs() <= 180.);
        }
    }
    compare(&mut g, &mut sampled, &[4, 5], frames);
    let mut single = bake(&g, &[5], range(32, 32));
    compare(&mut g, &mut single, &[4, 5], 1..=97);
    single.seek(32);
    assert_eq!(influence(&single, 7), 0.);
    single.seek(33);
    assert_eq!(influence(&single, 7), 1.);
}

#[test]
fn constraint_bake_new_timeline_retains_source_and_editing_take_is_isolated() {
    let mut g = example("IK.uv");
    let mut result = bake(
        &g,
        &[5],
        Options {
            new_take: true,
            ..range(1, 97)
        },
    );
    let original = result
        .timelines()
        .find(|n| n.name == "Original")
        .unwrap()
        .id;
    let fk = result.timeline.active_id().unwrap();
    assert_ne!(original, fk);
    assert_eq!(result.timeline.editing_id(), Some(fk));
    compare(&mut g, &mut result, &[4, 5], 1..=97);
    assert!(result.activate_timeline(Some(original)));
    assert!(result.get(5).unwrap().tracks.is_empty());
    assert_eq!(influence(&result, 7), 1.);
    compare(&mut g, &mut result, &[4, 5], 1..=97);
    let other = result.add(Kind::Timeline, None);
    result.activate_timeline(Some(original));
    let mut parked = bake(&result, &[7], range(10, 21));
    assert_eq!(parked.timeline.active_id(), Some(original));
    assert_eq!(parked.timeline.editing_id(), Some(other));
    assert!(parked.get(7).unwrap().tracks.is_empty());
    compare(&mut g, &mut parked, &[4, 5], 1..=97);
    parked.activate_timeline(Some(other));
    parked.seek(12);
    assert_eq!(influence(&parked, 7), 0.);
    parked.validate().unwrap();
}

#[test]
fn constraint_bake_merged_animation_respects_layer_time_and_leaves_layer_keys_unchanged() {
    let mut g = example("IK.uv");
    let source = g.add(Kind::Timeline, None);
    let merged = g.add_from_selection(Kind::MergeTimeline(vec![]), &[source]);
    let Kind::MergeTimeline(layers) = &mut g.get_mut(merged).unwrap().kind else {
        unreachable!()
    };
    layers[0].weight = 0.8;
    layers[0].timing.scale = 1.6;
    layers[0].timing.offset = -5;
    g.seek(12);
    let mut result = bake(
        &g,
        &[7],
        Options {
            new_take: true,
            ..range(8, 78)
        },
    );
    assert!(result.active_merge().is_none());
    assert_eq!(
        result.get(2).unwrap().timeline_tracks[&source],
        g.get(2).unwrap().timeline_tracks[&source]
    );
    compare(&mut g, &mut result, &[4, 5], 8..=78);
    assert_eq!(influence(&result, 7), 0.);
    result.activate_timeline(Some(merged));
    compare(&mut g, &mut result, &[4, 5], 1..=97);
}

#[test]
fn constraint_bake_rejects_bad_ranges_conflicting_drivers_and_cancellation_atomically() {
    let mut g = example("IK.uv");
    assert!(g.bake_fk(&[7], range(3, 2), |_| true).is_err());
    assert!(
        g.bake_fk(
            &[7],
            Options {
                step: 0,
                ..range(1, 10)
            },
            |_| true
        )
        .is_err()
    );
    assert!(g.bake_fk(&[2], range(1, 10), |_| true).is_err());
    let original = g.clone();
    for at in [0.2, 0.8] {
        assert!(g.bake_fk(&[7], range(1, 97), |p| p < at).is_err());
        assert_eq!(g, original);
    }
    let ik = ParameterRef::new(7, "influence");
    g.bind_parameter(&ik, Some(ParameterRef::new(2, "scale_x")))
        .unwrap();
    assert!(
        g.bake_fk(&[7], range(1, 97), |_| true)
            .unwrap_err()
            .contains("driven influence")
    );
    g.bind_parameter(&ik, None).unwrap();
    g.bind_parameter(
        &ParameterRef::new(4, "rotation_x"),
        Some(ParameterRef::new(2, "rotation_z")),
    )
    .unwrap();
    assert!(
        g.bake_fk(&[7], range(1, 97), |_| true)
            .unwrap_err()
            .contains("Upper arm")
    );
}

#[test]
#[ignore = "requires a Vulkan device"]
fn fk_bake_constraint_capture() {
    use crate::renderer::workbench_gpu::save_constraint_example;
    let mut app = Studio::read_project(Path::new("examples/IK.uv")).unwrap();
    app.graph.seek(34);
    app.playback.selection.insert(2, "translation_x", 73);
    app.playback.selection.insert(2, "translation_z", 25);
    app.open_fk_bake();
    let (start, end) = app.playback.selected_range().unwrap();
    assert_eq!((start, end), (25, 73));
    let mut demo = save_constraint_example(app, "Bake-Range");
    let mut original = demo.graph.clone();
    demo.graph = bake(
        &original,
        &demo.selected,
        Options {
            new_take: true,
            ..range(start, end)
        },
    );
    for (node, x) in demo
        .graph
        .nodes
        .iter_mut()
        .filter(|n| matches!(n.kind, Kind::Timeline))
        .zip([-16., 438.])
    {
        node.position = [x, 0.];
    }
    let mut saved = save_constraint_example(demo, "Baked-FK");
    compare(&mut original, &mut saved.graph, &[4, 5], 1..=97);
}

#[test]
fn constraint_bake_all_constraint_types_on_bones_and_transforms() {
    for kind in ConstraintKind::ALL {
        if kind == Ik {
            continue;
        }
        let mut g = Graph::empty();
        let control = g.add(
            Kind::Transform(Transform {
                translation: [3., 0., 1.],
                rotation: [30., 78., 69.],
                scale: [1.2, 0.7, 1.3],
                ..Default::default()
            }),
            None,
        );
        let t = Transform {
            translation: [1.7, -2., 0.4],
            rotation: [-105., 35., 21.],
            scale: [0.8, 2., 0.6],
            ..Default::default()
        };
        let transform = g.add(Kind::Transform(t), None);
        let bone = g.add(Kind::Bone(t), None);
        for id in [transform, bone] {
            let mut c = Constraint::new(kind);
            c.influence = 0.65;
            g.add_from_selection(Kind::Constraint(c), &[control, id]);
        }
        let mut result = bake(&g, &[transform, bone], range(1, 3));
        compare(&mut g, &mut result, &[bone], 1..=3);
        let original = pose(&g, transform);
        let current = pose(&result, transform);
        assert!(
            original.rotation().abs_diff_eq(current.rotation(), 1e-4)
                || original.rotation().abs_diff_eq(-current.rotation(), 1e-4)
        );
        assert_eq!(original.translation, current.translation);
        assert_eq!(original.scale, current.scale);
    }
}
