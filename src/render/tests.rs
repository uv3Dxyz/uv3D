use super::*;
use crate::{geometry::Primitive, renderer::workbench::CyclesDevice};
use composite::{Image, apply};
use image::{Rgba, Rgba32FImage};
use std::sync::{Arc, atomic::AtomicBool};

fn node(op: Op) -> Kind {
    Kind::Compositor(Box::new(Compositor::new(op)))
}
pub(super) fn scene(engine: Engine) -> (Graph, NodeId) {
    let mut g = Graph::default();
    g.clear();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let s = Settings {
        width: 93,
        height: 67,
        transparent: true,
        shading: Workbench {
            engine,
            cycles_device: CyclesDevice::Cpu,
            cycles_samples: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let render = g.add(Kind::Render(Box::new(s)), Some(cube));
    (g, render)
}
fn solid(p: [f32; 4]) -> Image {
    Arc::new(Rgba32FImage::from_pixel(7, 5, Rgba(p)))
}

#[test]
fn connections_are_typed_and_round_trip() {
    let (mut g, render) = scene(Engine::Eevee);
    let cube = g.nodes[0].id;
    let camera = g.add(Kind::Camera(Camera::default()), None);
    let timeline = g.add(Kind::Timeline, None);
    let mesh = g.add(Kind::Source(Primitive::CUBE), None);
    assert!(!g.connect(cube, render, 0));
    assert!(g.connect(camera, render, 0));
    assert!(g.connect(timeline, render, 1));
    assert!(g.connect(mesh, render, 2));
    assert!(!g.connect(mesh, render, 2));
    assert_eq!(
        g.get(render).unwrap().inputs,
        vec![Some(camera), Some(timeline), Some(cube), Some(mesh), None]
    );
    assert!(g.get(cube).unwrap().visible);
    let blur = g.add(node(Op::Blur), Some(render));
    let mix = g.add_from_selection(node(Op::Mix), &[blur, render]);
    let output = g.add(node(Op::Composite), Some(mix));
    let viewer = g.add(node(Op::Viewer), Some(render));
    assert_eq!(job::target(&g, render), output);
    assert_eq!(job::target(&g, viewer), viewer);
    assert!(!g.connect(output, blur, 0));
    assert!(!g.connect(mix, blur, 0));
    assert!(!g.connect(mesh, blur, 0));
    assert!(!g.connect(blur, render, 2));
    let pass = g.add(node(Op::Pass), Some(render));
    assert!(!g.connect(blur, pass, 0));
    g.validate().unwrap();
    let mut copy: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    copy.validate().unwrap();
    assert_eq!(
        copy.get(mix).unwrap().inputs,
        [Some(blur), Some(render), None]
    );
    copy.remove(&[cube, timeline, camera, blur]);
    assert_eq!(
        copy.get(render).unwrap().inputs,
        [None, None, Some(mesh), None]
    );
    copy.validate().unwrap();
    copy.get_mut(render).unwrap().inputs[0] = Some(mesh);
    assert!(copy.validate().is_err());
}
#[test]
fn active_render_and_sequence_paths() {
    let (mut g, id) = scene(Engine::Workbench);
    let other = g.add(Kind::Render(Default::default()), None);
    assert_eq!(g.active_render(), Some(id));
    g.set_active_render(other);
    assert_eq!(g.active_render(), Some(other));
    g.remove(&[other]);
    assert_eq!(g.active_render(), Some(id));
    let mut s = Settings {
        folder: "frames".into(),
        ..Default::default()
    };
    assert_eq!(
        job::file_path(&s, 9).unwrap(),
        s.folder.join("frame_0009.png")
    );
    s.prefix = "../escape".into();
    assert!(job::file_path(&s, 9).is_err());
}

#[test]
fn all_compositor_operations_produce_finite_images() {
    let p = solid([0.3, 0.2, 0.1, 0.8]);
    let stop = AtomicBool::new(false);
    for &op in Op::ALL {
        let mut c = Compositor::new(op);
        assert!(c.valid(), "{op:?}");
        if matches!(op, Op::Pass | Op::Image) {
            continue;
        }
        for mode in 0..op.modes().len().max(1) {
            c.mode = mode;
            let out = apply(&c, &vec![Some(p.clone()); op.inputs()], [7, 5], &stop).unwrap();
            assert_eq!(out.dimensions(), (7, 5), "{op:?}");
            assert!(out.iter().all(|v| v.is_finite()), "{op:?}");
        }
    }
}

#[test]
fn composite_keeps_hdr_and_straight_alpha() {
    let stop = AtomicBool::new(false);
    let background = solid([0., 0., 1., 1.]);
    let foreground = solid([2., 0., 0., 0.25]);
    let result = apply(
        &Compositor::new(Op::Over),
        &[Some(background), Some(foreground)],
        [7, 5],
        &stop,
    )
    .unwrap();
    assert_eq!(result.get_pixel(0, 0).0, [0.5, 0., 0.75, 1.]);
    let mut exposure = Compositor::new(Op::Exposure);
    exposure.values[0] = 2.;
    let bright = apply(&exposure, &[Some(result)], [7, 5], &stop).unwrap();
    assert_eq!(bright.get_pixel(0, 0).0, [2., 0., 3., 1.]);
    let blurred = apply(&Compositor::new(Op::Blur), &[Some(bright)], [7, 5], &stop).unwrap();
    assert_eq!(blurred.get_pixel(0, 0).0, [2., 0., 3., 1.]);
}

#[test]
fn image_branch_and_atomic_export() {
    let dir = tempfile::tempdir().unwrap();
    let input = solid([2., 0.25, 0., 0.5]);
    for format in [Format::Exr, Format::Png, Format::Jpeg] {
        let path = dir.path().join(format!("test.{}", format.extension()));
        job::save(&path, format, &input, None, &false.into()).unwrap();
        let mut g = Graph::default();
        g.clear();
        let mut image = Compositor::new(Op::Image);
        image.path = path.clone();
        let source = g.add(Kind::Compositor(Box::new(image)), None);
        let output = g.add(node(Op::Viewer), Some(source));
        let result = job::run(g, output, false, None, &Default::default())
            .unwrap()
            .unwrap();
        let frame = &result.layers[0].1;
        assert_eq!(frame.dimensions(), (7, 5));
        if format == Format::Exr {
            assert_eq!(frame.get_pixel(0, 0).0, [2., 0.25, 0., 0.5]);
        }
        let before = std::fs::read(&path).unwrap();
        assert!(job::save(&path, format, &solid([0.; 4]), None, &true.into()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
#[test]
fn cancellation_and_skip_do_not_start_a_device() {
    let (mut g, id) = scene(Engine::Workbench);
    let dir = tempfile::tempdir().unwrap();
    let Kind::Render(s) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    s.folder = dir.path().into();
    s.timeline_range = false;
    s.start = 1;
    s.end = 3;
    s.step = 2;
    for frame in [1, 3] {
        std::fs::write(job::file_path(s, frame).unwrap(), b"keep").unwrap();
    }
    let cancelled = job::Control {
        stop: true.into(),
        ..Default::default()
    };
    assert!(job::run(g.clone(), id, true, None, &cancelled).is_err());
    assert!(
        job::run(g, id, true, None, &Default::default())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        std::fs::read(dir.path().join("frame_0003.png")).unwrap(),
        b"keep"
    );
}
#[test]
#[ignore = "requires a Vulkan device"]
fn offscreen_sequence_and_composite() {
    for engine in [Engine::Workbench, Engine::Eevee] {
        let dir = tempfile::tempdir().unwrap();
        let (mut g, id) = scene(engine);
        let Kind::Render(s) = &mut g.get_mut(id).unwrap().kind else {
            unreachable!()
        };
        s.folder = dir.path().into();
        s.timeline_range = false;
        s.start = 2;
        s.end = 4;
        s.step = 2;
        let mut pass = Compositor::new(Op::Pass);
        pass.pass = passes::Pass::Normal;
        let normal = g.add(Kind::Compositor(Box::new(pass)), Some(id));
        let mix = g.add_from_selection(node(Op::Mix), &[id, normal]);
        g.add(node(Op::Composite), Some(mix));
        let mut file = Compositor::new(Op::File);
        file.sequence = true;
        file.format = Format::Exr;
        let side = g.add(Kind::Compositor(Box::new(file)), Some(normal));
        let existing = dir.path().join(format!("node_{side}_0002.exr"));
        std::fs::write(&existing, b"keep").unwrap();
        g.validate().unwrap();
        let result = job::run(g, id, true, None, &Default::default())
            .unwrap()
            .unwrap();
        let raw = &result.layers[1].1;
        assert_eq!(raw.dimensions(), (93, 67));
        assert_eq!(raw.get_pixel(0, 0)[3], 0.);
        assert_eq!(raw.get_pixel(46, 33)[3], 1.);
        assert!(raw.get_pixel(46, 33)[0] > 0.);
        assert!(dir.path().join("frame_0002.png").exists());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
        let exr = image::open(dir.path().join(format!("node_{side}_0004.exr")))
            .unwrap()
            .into_rgba32f();
        assert_eq!(exr.get_pixel(46, 33)[0], 0.5);
        assert!(!dir.path().join("frame_0003.png").exists());
        let img = image::open(dir.path().join("frame_0004.png"))
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (93, 67));
        assert_eq!(img.get_pixel(46, 33)[3], 255);
        assert!(img.get_pixel(46, 33)[0] > 120);
    }
}
#[test]
#[ignore = "requires a Cycles runtime"]
fn cycles_final_render() {
    let (g, id) = scene(Engine::Cycles);
    let frame = job::run(g, id, false, None, &Default::default())
        .unwrap()
        .unwrap();
    let image = &frame.layers[0].1;
    assert_eq!(image.dimensions(), (93, 67));
    assert!(image.get_pixel(46, 33)[3] > 0.99);
    assert_eq!(image.get_pixel(0, 0)[3], 0.);
    assert!(image.get_pixel(46, 33)[0] > 0.);
}
