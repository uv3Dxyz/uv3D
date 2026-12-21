//! Run with cargo test --release benchmark_grid -- --ignored --nocapture
//! Measures CPU frame preparation, excluding the GPU and presentation.
use super::*;
use crate::{
    curve::{Curve, Point},
    graph::MathOperation,
};
use std::{io::Write, time::Instant};

fn measure(label: &str, trials: usize, mut run: impl FnMut()) {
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
}
