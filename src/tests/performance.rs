//! Run with cargo test --release benchmark_ -- --ignored --nocapture --test-threads=1
//! Measures CPU frame preparation, excluding the GPU and presentation.
use super::*;
use crate::{
    curve::{Curve, Point},
    geometry::splines::{Spline, SplineType},
    graph::MathOperation,
};
use std::{io::Write, time::Instant};

#[test]
fn performance_menu_opens_profiler_asset_review_and_history() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.label("View"));
    h.click(h.label("Performance Profiler"));
    assert!(h.studio.has_panel(Editor::Profiler));
    h.click(h.label("Cache limits and acceleration"));
    for _ in 0..8 {
        h.frame(vec![]);
    }
    h.label("Vulkan modifiers");
    h.click(h.label("View"));
    h.click(h.label("Performance Profiler"));
    assert!(!h.studio.has_panel(Editor::Profiler));
    h.click(h.label("File"));
    h.label("Version History");
    h.click(h.label("Missing Assets…"));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    h.label("Rescan project");
}

#[test]
#[ignore = "dense mesh processing benchmark, needs several GB of RAM"]
fn benchmark_processing_millions() {
    use crate::modeling::Process;
    let mut studio = Studio::default();
    let input = sculpt_grid(&mut studio);
    for settings in [
        Process::Analysis,
        Process::Cache { frozen: None },
        Process::Decimate {
            ratio: 0.1,
            error: 0.01,
            border: true,
        },
        Process::Voxel {
            resolution: 192,
            smooth: 3,
            solid: false,
        },
        Process::Repair {
            weld: 0.,
            fill: 0,
            winding: false,
        },
        Process::Register {
            iterations: 10,
            trim: 0.85,
            distance: 0.,
            center: true,
        },
        Process::Unwrap {
            angle: 65.,
            size: 2048,
            padding: 4,
            distortion: 4.,
            retain: false,
        },
    ] {
        let label = settings.name();
        let mut graph = studio.graph.clone();
        let reference = graph.get(input).unwrap().inputs[0].unwrap();
        let id = if settings.inputs() == 2 {
            graph.add_from_selection(Kind::Process(settings), &[input, reference])
        } else {
            graph.add(Kind::Process(settings), Some(input))
        };
        let now = Instant::now();
        let scene = graph.evaluate_node(id);
        let fresh = now.elapsed();
        assert_eq!(graph.models.error(id, 0), None);
        let now = Instant::now();
        for _ in 0..100 {
            std::hint::black_box(graph.evaluate_node(id));
        }
        println!(
            "{label} · {:?} · first {fresh:.2?} · cached {:.2?}",
            scene.parts[0].shape.counts(),
            now.elapsed() / 100
        );
    }
    let scene = studio.graph.evaluate_node(input);
    let now = Instant::now();
    let (_, hits) = crate::graph::Sculpt::project(&scene, None, &scene, 0.).unwrap();
    assert_eq!(hits, 2_102_500);
    println!(
        "Sculpt detail projection · {hits} hits · {:.2?}",
        now.elapsed()
    );
}

// Use a rippled surface so every brush can do real work.
pub(crate) fn sculpt_grid(studio: &mut Studio) -> NodeId {
    const N: u32 = 1449;
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for j in 0..=N {
        for i in 0..=N {
            let a = positions.len() as u32;
            // Center the seam between the middle columns for Mirror Clone.
            let x = (i as f32 - N as f32 * 0.5) * 0.008;
            let z = (j as f32 - N as f32 * 0.5) * 0.008;
            positions.push([x, 0.02 * (x * 25.).sin() * (z * 16.).cos(), z]);
            if i < N && j < N {
                faces.push(smallvec::smallvec![a, a + 1, a + N + 2, a + N + 1]);
            }
        }
    }
    let mesh = crate::obj::ObjMesh::generated(positions, faces, vec![], vec![], vec![]).unwrap();
    let g = &mut studio.graph;
    *g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::Obj(Some(mesh.into()))), None);
    let id = g.add(Kind::Sculpt(Default::default()), Some(source));
    assert!(g.connect(source, id, 1));
    studio.selected = vec![id];
    studio.objects.set_mode(g, id, viewport::Mode::Sculpt);
    let b = studio.objects.brushes.get_mut(&id).unwrap();
    if let Ok(value) = std::env::var("UV3D_SCULPT_RADIUS") {
        b.radius = value.parse().expect("numeric sculpt radius");
        assert!((2.0..=300.).contains(&b.radius));
    }
    println!("2,102,500 vertices, brush radius {} px", b.radius);
    id
}

// Keep the full editor path, including the first contact, motion, release and
// the next idle frame. Report initial preparation separately from strokes.
#[test]
#[ignore = "large sculpt benchmark, needs several GB of RAM"]
fn benchmark_sculpt_millions() {
    let mut h = Harness::new(vec2(1920., 1080.));
    let id = sculpt_grid(&mut h.studio);
    let wait = |h: &mut Harness| {
        let now = Instant::now();
        h.frame(vec![]);
        while h.studio.objects.preparing_sculpt() {
            assert!(now.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(1));
            h.frame(vec![]);
        }
        now.elapsed()
    };
    println!("Sculpt setup: {:.2?}", wait(&mut h));
    let center = h.rect("orbit").center();
    let start = center - vec2(32., 0.);
    for kind in viewport::Brush::SCULPT_TOOLS {
        let brush = h.studio.objects.brushes.get_mut(&id).unwrap();
        brush.kind = kind;
        brush.strength = 0.12;
        let setup = wait(&mut h);
        let before = h.studio.graph.get(id).unwrap().kind.clone();
        let now = Instant::now();
        h.pointer_button(PointerButton::Primary, start, true);
        let down = now.elapsed();
        assert!(h.studio.objects.busy());
        let mut times = Vec::new();
        let mut p = start;
        for _ in 0..17 {
            p.x += 4.;
            let now = Instant::now();
            h.frame(vec![Event::PointerMoved(p)]);
            times.push(now.elapsed());
        }
        times.sort();
        let now = Instant::now();
        h.pointer_button(PointerButton::Primary, p, false);
        h.frame(vec![]);
        let release = now.elapsed();
        let Kind::Sculpt(s) = &h.studio.graph.get(id).unwrap().kind else {
            unreachable!()
        };
        assert!(s.count() > 0);
        assert!(
            h.studio.graph.get(id).unwrap().kind != before,
            "{} did not edit the mesh",
            kind.name()
        );
        println!(
            "{}: setup {setup:.2?}, down {down:.2?}, move {:.2?} median / {:.2?} max, release {release:.2?}, {} edited vertices",
            kind.name(),
            times[8],
            times[16],
            s.count()
        );
    }
}

pub(crate) fn measure(label: &str, trials: usize, mut run: impl FnMut()) {
    run();
    let mut samples: Vec<_> = (0..trials)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed()
        })
        .collect();
    samples.sort();
    println!(
        "{label}: {:.3} ms median ({trials} trials)",
        samples[trials / 2].as_secs_f64() * 1000.
    );
}

pub(crate) fn long_nurbs() -> Spline {
    let mut s = Spline::new(SplineType::Nurbs);
    s.resolution = 64;
    s.points.resize(1024, s.points[0].clone());
    for (i, p) in s.points.iter_mut().enumerate() {
        p.position = [i as f32 * 0.01, 0., (i as f32 * 0.1).sin()];
    }
    s
}

#[test]
#[ignore = "release performance measurements"]
fn benchmark_transform_stack() {
    let mut g = Graph::empty();
    let root = g.add(Kind::Source(Primitive::CUBE), None);
    let mut tip = root;
    for _ in 0..800 {
        tip = g.add_transform(tip, Transform::default(), None);
    }
    let middle = g.nodes[400].id;
    assert_eq!(g.transform_output(root), tip);
    assert_eq!(g.matching_transform(middle, None).unwrap().id, tip);
    measure("800 transforms, resolve output", 101, || {
        std::hint::black_box(g.transform_output(root));
    });
    measure("800 transforms, reuse from middle", 101, || {
        std::hint::black_box(g.matching_transform(middle, None));
    });
}

#[test]
#[ignore = "release performance measurements"]
fn benchmark_graph_and_branches() {
    use crate::geometry::splines::Curve as Group;
    use crate::graph::{BranchPosition, SplineBranch};
    let mut g = Graph::empty();
    let mut c = Group::default();
    c.push(long_nurbs());
    c.add(SplineType::Polyline);
    let group = g.add(Kind::Curve(c), None);
    let scene = g.evaluate_node(group);
    g.get_mut(group).unwrap().branches.push(SplineBranch {
        parent: (&scene.parts[0].key).into(),
        child: (&scene.parts[1].key).into(),
        end: false,
        position: BranchPosition::Percent(61.2),
    });
    measure("NURBS branch evaluation", 51, || {
        std::hint::black_box(g.evaluate_node(group));
    });
    let mut source = g.add(Kind::Source(Primitive::CUBE), None);
    for _ in 0..800 {
        source = g.add(Kind::Material(Default::default()), Some(source));
    }
    measure("800-node graph evaluation", 51, || {
        std::hint::black_box(g.evaluate_node(source));
    });
    let ids = g.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
    measure("duplicate 800-node chain", 5, || {
        let mut copy = g.clone();
        assert_eq!(copy.duplicate(&ids).len(), ids.len());
        std::hint::black_box(copy);
    });
}

#[test]
#[ignore = "release performance measurements"]
fn benchmark_grid() {
    const N: u32 = 300;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grid.obj");
    let out = dir.path().join("export.obj");
    {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        for y in 0..=N {
            for x in 0..=N {
                writeln!(file, "v {x} {y} 0").unwrap();
            }
        }
        for y in 0..N {
            for x in 0..N {
                let a = 1 + x + y * (N + 1);
                writeln!(file, "f {a} {} {} {}", a + 1, a + N + 2, a + N + 1).unwrap();
            }
        }
    }
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph = Graph::empty();
    let g = &mut h.studio.graph;
    let source = g.add(Kind::Source(Primitive::Obj(None)), None);
    let save = g.add(Kind::SaveObj(None), Some(source));
    measure("OBJ load", 9, || g.load_obj(source, &path).unwrap());
    assert_eq!(
        g.evaluate_node(source).counts(),
        ((N + 1).pow(2), N * N * 2)
    );
    measure("OBJ save", 9, || g.save_obj(save, &out).unwrap());
    h.studio.selected = vec![source];
    h.frame(vec![Event::PointerMoved(pos2(340., 410.))]);
    h.key(Key::F, Modifiers::NONE);
    measure("object frame", 31, || h.frame(vec![]));
    {
        let mut sculpt = Harness::new(h.size);
        sculpt.studio.graph = h.studio.graph.clone();
        sculpt.studio.camera = h.studio.camera.clone();
        let g = &mut sculpt.studio.graph;
        let id = g.add(Kind::Sculpt(Default::default()), Some(source));
        sculpt.studio.selected = vec![id];
        sculpt
            .studio
            .objects
            .set_mode(g, id, viewport::Mode::Sculpt);
        sculpt.studio.objects.brushes.get_mut(&id).unwrap().strength = 0.05;
        sculpt.frame(vec![]);
        let point = sculpt.rect("orbit").center();
        measure("sculpt dab", 9, || sculpt.click(point));
        assert!(
            matches!(&sculpt.studio.graph.get(id).unwrap().kind, Kind::Sculpt(s) if s.count() > 0)
        );
    }
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num3, Modifiers::NONE);
    h.key(Key::A, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), (N * N) as usize);
    measure("all faces selected", 31, || h.frame(vec![]));
    h.key(Key::Tab, Modifiers::NONE);
    let g = &mut h.studio.graph;
    let values: Vec<_> = (0..(N + 1).pow(2))
        .map(|i| (i, (i % (N + 1)) as f32 / N as f32))
        .collect();
    let input = filters::attribute(g, source, Element::Vertex, &values);
    let inv = g.add(Kind::InvertAttribute, Some(input));
    let remap = g.add(
        Kind::RemapAttribute(Curve {
            factor: 1.,
            points: vec![
                Point::new(0., 0.),
                Point::new(0.5, 0.25),
                Point::new(1., 1.),
            ],
        }),
        Some(inv),
    );
    let math = g.add(Kind::AttributeMath(MathOperation::Add.into()), Some(remap));
    h.studio.selected = vec![math];
    measure("math preview", 21, || h.frame(vec![]));
    let mut param = 0.;
    measure("changing math value", 21, || {
        param += 0.001;
        let Kind::AttributeMath(settings) = &mut h.studio.graph.get_mut(math).unwrap().kind else {
            unreachable!()
        };
        settings.values[1] = param;
        h.frame(vec![]);
    });
    let smooth = h
        .studio
        .graph
        .add(Kind::SmoothAttribute(Default::default()), Some(math));
    h.studio.selected = vec![smooth];
    measure("smooth preview", 11, || h.frame(vec![]));
    let t = h.studio.graph.add(
        Kind::Transform(Transform {
            translation: [0., 0., 5.],
            ..Default::default()
        }),
        Some(smooth),
    );
    h.studio.selected = vec![t];
    measure("masked transform", 11, || h.frame(vec![]));
    let cut = h
        .studio
        .graph
        .add(Kind::LoopCut(Default::default()), Some(t));
    h.studio.selected = vec![cut];
    measure("loop cut frame", 21, || h.frame(vec![]));
    measure("changing loop slide", 9, || {
        let Kind::LoopCut(settings) = &mut h.studio.graph.get_mut(cut).unwrap().kind else {
            unreachable!()
        };
        settings.slide += 0.01;
        h.frame(vec![]);
    });
    let sub = h
        .studio
        .graph
        .add(Kind::Subdivision(Default::default()), Some(cut));
    h.studio.selected = vec![sub];
    measure("subdivision frame", 21, || h.frame(vec![]));
    measure("rebuild both modifiers", 7, || {
        h.studio.graph.models.clear();
        h.frame(vec![]);
    });
    for (label, stride) in [("sparse scalar math", 100), ("dense scalar math", 1)] {
        let g = &mut h.studio.graph;
        let entries: Vec<_> = values.iter().copied().step_by(stride).collect();
        let input = filters::attribute(g, source, Element::Vertex, &entries);
        let (ty, settings) = crate::graph::Preset::Scalar.spec();
        g.attribute_mut(input).unwrap().configure(ty, settings);
        let math = g.add(Kind::AttributeMath(MathOperation::Add.into()), Some(input));
        measure(label, 21, || {
            let Kind::AttributeMath(s) = &mut g.get_mut(math).unwrap().kind else {
                unreachable!()
            };
            s.values[1] += 0.001;
            std::hint::black_box(g.evaluated_attribute(math).unwrap());
        });
    }
}
