use super::*;

use crate::render::native::tests::add;
use serde_json::json;
mod contracts;
mod regression;

#[test]
#[ignore = "release compositor timing probe"]
fn compositor_timings() {
    use std::{hint::black_box, time::Instant};
    let g = Graph::default();
    let stop = false.into();
    let size = [640, 360];
    let input = process(size, &stop, |x, y| {
        let t = math::random(x + y * size[0]);
        Vec4::new(x as f32 / 320., y as f32 / 360., t, 1.)
    })
    .unwrap();
    for (name, slot, out) in [
        ("CompositorNodeExposure", 0, 0),
        ("CompositorNodeInvert", 0, 0),
        ("CompositorNodeGroup:Sepia", 0, 0),
        ("CompositorNodeColorBalance", 0, 0),
        ("CompositorNodeCurveRGB", 0, 0),
        ("CompositorNodeGlare", 0, 0),
        ("CompositorNodeVecBlur", 0, 0),
        ("CompositorNodeDenoise", 0, 0),
        ("CompositorNodeDilateErode", 0, 0),
        ("CompositorNodeMaskToSDF", 0, 0),
        ("CompositorNodeRotate", 0, 0),
        ("CompositorNodeTranslate", 0, 0),
        ("CompositorNodeFlip", 0, 0),
        ("ShaderNodeTexNoise", 0, 0),
        ("ShaderNodeTexVoronoi", 0, 0),
        ("ShaderNodeMath", 0, 0),
        ("ShaderNodeMix:RGBA", 1, 0),
        ("ShaderNodeMapRange", 0, 0),
        ("CompositorNodeLevels", 0, 0),
        ("CompositorNodeNormalize", 0, 0),
    ] {
        let entry = Entry::lookup(name).unwrap();
        let mut c = Compositor::new(Op::Catalog(entry));
        if name == "CompositorNodeExposure" {
            c.scalar_inputs[0] = 1.25
        }
        let mut links = vec![None; entry.spec().inputs.len()];
        links[slot] = Some(Signal::Image(input.clone()));
        let mut args = Args::new(&c, entry.spec(), links, size, &stop);
        args.out = out;
        let mut render = || {
            // The cache belongs to one node invocation, never reuse it across frames.
            args.cache = Default::default();
            black_box(args.evaluate(&g).unwrap())
        };
        drop(render());
        let mut times = [0.; 9];
        for t in &mut times {
            let begin = Instant::now();
            drop(render());
            *t = begin.elapsed().as_secs_f64() * 1000.;
        }
        times.sort_by(f64::total_cmp);
        println!("{name} {:.3} ms", times[4]);
    }
}

fn example() -> Image {
    process([8, 6], &false.into(), |x, y| {
        Vec4::new(x as f32 / 8., y as f32 / 6., 0.25, 1.)
    })
    .unwrap()
}
#[test]
fn read_cryptomatte_id_coverage_pairs() {
    use exr::prelude::{
        AnyChannel, AnyChannels, Encoding, FlatSamples, Layer, LayerAttributes, WritableImage,
    };
    let dir = tempfile::tempdir().unwrap();
    let entry = Entry::lookup("CompositorNodeCryptomatteV2").unwrap();
    let mut c = Compositor::new(Op::Catalog(entry));
    c.path = dir.path().join("matte.exr");
    let channel = |name: &str, v| AnyChannel::new(name, FlatSamples::F32(vec![v; 12]));
    let layer = Layer::new(
        (4, 3),
        LayerAttributes::named("ViewLayer.CryptoObject00"),
        Encoding::default(),
        AnyChannels::sort(smallvec::smallvec![
            channel("R", 7.),
            channel("G", 0.7),
            channel("B", 4.),
            channel("A", 0.3)
        ]),
    );
    exr::prelude::Image::from_layer(layer)
        .write()
        .to_file(&c.path)
        .unwrap();
    let p = c.catalog.as_mut().unwrap();
    p.settings.insert("matte_id".into(), json!("<4>"));
    p.output = 1;
    let stop = false.into();
    let args = Args::new(&c, entry.spec(), vec![None], [8, 6], &stop);
    let matte = args.evaluate(&Graph::default()).unwrap();
    assert_eq!(matte.size(), Some([4, 3]));
    assert_eq!(matte.pixel(Vec2::ZERO), gray(0.3));
}
#[test]
fn tracking_uses_interpolated_project_frame() {
    let dir = tempfile::tempdir().unwrap();
    let entry = Entry::lookup("CompositorNodeTrackPos").unwrap();
    let mut c = Compositor::new(Op::Catalog(entry));
    c.path = dir.path().join("track.json");
    std::fs::write(
        &c.path,
        r#"{"frames":{"1":{"offset":[0,0]},"9":{"offset":[16,24]}}}"#,
    )
    .unwrap();
    let stop = false.into();
    let mut a = Args::new(&c, entry.spec(), vec![None, None], [8, 6], &stop);
    a.frame = 5;
    for (i, want) in [gray(8.), gray(12.), Vec4::new(2., 3., 0., 1.)]
        .into_iter()
        .enumerate()
    {
        a.out = i;
        assert_eq!(
            a.evaluate(&Graph::default()).unwrap().pixel(Vec2::ZERO),
            want
        );
    }
}
#[test]
fn unequal_mask_sizes_and_cancellation() {
    let inner = process([2, 1], &false.into(), |x, _| gray(x as f32)).unwrap();
    let s = run(
        "CompositorNodeDoubleEdgeMask",
        0,
        vec![Signal::Image(example()), Signal::Image(inner)],
    );
    assert_eq!(s.size(), Some([8, 6]));
    let entry = Entry::lookup("CompositorNodeGroup:Bloom").unwrap();
    let c = Compositor::new(Op::Catalog(entry));
    let stop = true.into();
    let a = Args::new(
        &c,
        entry.spec(),
        vec![None; entry.spec().inputs.len()],
        [8, 6],
        &stop,
    );
    assert_eq!(
        a.evaluate(&Graph::default()).unwrap_err(),
        "Render cancelled"
    );
}

#[test]
fn every_catalog_entry_evaluates_in_process() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("frame.png");
    let txt = dir.path().join("text.txt");
    let group = dir.path().join("group.uv");
    std::fs::write(&txt, "uv3D").unwrap();
    image::RgbaImage::from_pixel(8, 6, image::Rgba([128, 64, 32, 255]))
        .save(&image)
        .unwrap();
    let mut studio = crate::Studio::default();
    studio.graph.clear();
    let input = add(&mut studio.graph, "NodeGroupInput", None);
    let inverse = add(&mut studio.graph, "CompositorNodeInvert", Some(input));
    for _ in 0..8 {
        add(&mut studio.graph, "NodeGroupOutput", Some(inverse));
    }
    studio.graph.validate().unwrap();
    studio.write_project_copy(&group).unwrap();
    let stop = false.into();
    let (mut count, mut modes, mut sockets) = (0, 0, 0);
    for op in catalog() {
        let entry = op.backend().unwrap();
        let kind = entry.identifier();
        let spec = entry.spec();
        let mut g = Graph::default();
        g.clear();
        let source = add(&mut g, "CompositorNodeImage", None);
        let id = add(&mut g, kind, None);
        let n = g.get_mut(id).unwrap();
        let Kind::Compositor(c) = &mut n.kind else {
            unreachable!()
        };
        let params = c.catalog.as_mut().unwrap();
        match kind {
            "CompositorNodeImage" | "CompositorNodeMovieClip" | "CompositorNodeMask" => {
                c.path = image.clone()
            }
            "CompositorNodeGroup" => c.path = group.clone(),
            "GeometryNodeImportText" => c.path = txt.clone(),
            "CompositorNodeBlankImage" => {
                params.inputs.insert("Size".into(), json!([8, 6]));
            }
            "CompositorNodeCrop" => {
                params.inputs.insert("Width".into(), json!(8));
                params.inputs.insert("Height".into(), json!(6));
            }
            "CompositorNodeStringToImage" => {
                params.inputs.insert("String".into(), json!("A"));
                c.scalar_inputs[0] = 6.;
            }
            _ => (),
        }
        if !op.has_controls()
            || kind == "CompositorNodeGroup"
            || spec.inputs.first().is_some_and(|f| f.kind == "RGBA")
        {
            n.inputs[0] = Some(source);
        }
        let n = g.get(id).unwrap();
        let Kind::Compositor(c) = &n.kind else {
            unreachable!()
        };
        let mut frame = Frame::new(&g, &[source, id], [8, 6], &stop);
        frame.insert(
            source,
            process([8, 6], &stop, |_, _| Vec4::new(0.25, 0.5, 0.25, 1.)).unwrap(),
        );
        frame.index_pass = Some(example());
        let outputs = spec.outputs.len().max(1);
        frame.requested.insert(id, (0..outputs).collect());
        frame
            .evaluate(&g, n, c)
            .unwrap_or_else(|e| panic!("{kind} · {e}"));
        let result = &frame.values[&id];
        assert_eq!(result.len(), outputs, "{kind}");
        contracts::check_entry(kind, result, &g);
        sockets += spec.outputs.len();
        modes += contracts::check_modes(&g, n, c, spec, source);
        for v in result.values() {
            match v {
                Signal::Image(i) => assert!(i.as_raw().iter().all(|v| v.is_finite()), "{kind}"),
                Constant(v) => assert!(v.is_finite(), "{kind}"),
                Rotation(q) => assert!(q.is_finite(), "{kind}"),
                Matrix(m) => assert!(m.is_finite(), "{kind}"),
                _ => (),
            }
        }
        if kind == "CompositorNodeGroup" {
            let im = frame.image(id).unwrap();
            assert_eq!(im.get_pixel(2, 3).0, [0.75, 0.5, 0.75, 1.]);
        }
        count += 1;
    }
    println!("Checked {count} nodes, {sockets} sockets, and {modes} additional settings");
    assert_eq!(count, 205);
}

fn run(name: &str, out: usize, inputs: Vec<Signal>) -> Signal {
    let entry = Entry::lookup(name).unwrap();
    let c = Compositor::new(Op::Catalog(entry));
    let mut links = vec![None; entry.spec().inputs.len()];
    for (dst, s) in links.iter_mut().zip(inputs) {
        *dst = Some(s)
    }
    let stop = false.into();
    let mut args = Args::new(&c, entry.spec(), links, [8, 6], &stop);
    args.out = out;
    args.evaluate(&Graph::default()).unwrap()
}
#[test]
fn typed_data_survives_bundle_and_transform_links() {
    let m = run(
        "FunctionNodeCombineTransform",
        0,
        vec![
            vec(Vec3::new(1., 2., 3.)),
            Rotation(Quat::from_rotation_z(PI * 0.5)),
            vec(Vec3::splat(2.)),
        ],
    );
    let b = run(
        "NodeStoreBundleItem",
        0,
        vec![num(0.), Text("pose".into()), m],
    );
    let transform = run("NodeGetBundleItem", 1, vec![b, Text("pose".into())]);
    let point = run(
        "FunctionNodeTransformPoint",
        0,
        vec![vec(Vec3::X), transform],
    );
    assert!(
        point
            .pixel(Vec2::ZERO)
            .abs_diff_eq(Vec4::new(1., 4., 3., 1.), 1e-5)
    );
    let text = run("FunctionNodeReverseString", 0, vec![Text("Åx".into())]);
    assert_eq!(text.text(), "xÅ");
}
#[test]
fn image_coordinates_pin_and_flip_preserve_pixel_centers() {
    let source = example();
    let uv = run(
        "CompositorNodeImageCoordinates",
        1,
        vec![Signal::Image(source.clone())],
    );
    let im = run(
        "CompositorNodeMapUV",
        0,
        vec![Signal::Image(source.clone()), uv],
    );
    let im = run("CompositorNodeCornerPin", 0, vec![im]);
    let im = run("CompositorNodeFlip", 0, vec![im, num(1.)])
        .image([8, 6], &false.into())
        .unwrap();
    for x in 0..8 {
        for y in 0..6 {
            assert!(get(&im, x, y).abs_diff_eq(get(&source, 7 - x, y), 1e-5))
        }
    }
}
#[test]
fn mask_distance_and_inpainting_cross_hole() {
    let src = process([8, 6], &false.into(), |x, y| {
        if (x, y) == (3, 3) {
            Vec4::ZERO
        } else {
            Vec4::ONE
        }
    })
    .unwrap();
    let hole = run(
        "CompositorNodeMaskToSDF",
        0,
        vec![Signal::Image(src.clone())],
    );
    assert!(hole.pixel(Vec2::new(0.4, 0.55)).x < 0.);
    let filled = run(
        "CompositorNodeInpaint",
        0,
        vec![Signal::Image(src), num(2.)],
    );
    assert_eq!(filled.pixel(Vec2::new(0.4, 0.55)), Vec4::ONE);
}
