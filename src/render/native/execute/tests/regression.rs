use super::*;

use super::super::Signal::Integer;
fn with_settings(id: &str, out: usize, settings: &[(&str, &str)], inputs: Vec<Signal>) -> Signal {
    let entry = Entry::lookup(id).unwrap();
    let mut c = Compositor::new(Op::Catalog(entry));
    for (key, value) in settings {
        c.catalog
            .as_mut()
            .unwrap()
            .settings
            .insert(key.to_string(), json!(value));
    }
    assert!(c.valid());
    let mut links = vec![None; entry.spec().inputs.len()];
    for (dst, s) in links.iter_mut().zip(inputs) {
        *dst = Some(s)
    }
    let stop = false.into();
    let mut a = Args::new(&c, entry.spec(), links, [8, 6], &stop);
    a.out = out;
    a.evaluate(&Graph::default()).unwrap()
}
fn sample0(v: Signal) -> Vec4 {
    v.pixel(Vec2::ZERO)
}
#[test]
fn scalar_inputs_use_luminance_and_integer_wires_retain_low_bits() {
    let red = Constant(Vec4::new(1., 0., 0., 1.));
    for id in ["ShaderNodeMapRange", "ShaderNodeMix:FLOAT"] {
        let links = if id.ends_with("FLOAT") {
            vec![num(1.), num(0.), red.clone()]
        } else {
            vec![red.clone()]
        };
        assert!(sample0(run(id, 0, links)).abs_diff_eq(gray(0.2126), 1e-6));
    }
    let add = run(
        "FunctionNodeIntegerMath",
        0,
        vec![Integer(1 << 28), Integer(3)],
    );
    let low = run("FunctionNodeBitMath", 0, vec![add, Integer(7)]);
    assert_eq!(sample0(low), gray(3.));
    let rem = with_settings(
        "FunctionNodeIntegerMath",
        0,
        &[("operation", "FLOORED_MODULO")],
        vec![Integer(-7), Integer(3)],
    );
    assert_eq!(sample0(rem), gray(2.));
    let converted = with_settings(
        "NodeImplicitConversion",
        0,
        &[("data_type", "STRING")],
        vec![Text("text".into())],
    );
    assert_eq!(converted.text(), "text");
}
#[test]
fn neutral_adjustments_preserve_negative_and_hdr_values() {
    let color = Vec4::new(-0.2, 0.3, 4., 0.4);
    for id in [
        "CompositorNodeCurveRGB",
        "CompositorNodeColorBalance",
        "CompositorNodeColorCorrection",
        "CompositorNodeHueCorrect",
        "CompositorNodeHueSat",
        "CompositorNodeExposure",
        "ShaderNodeGamma",
    ] {
        assert_eq!(sample0(run(id, 0, vec![Constant(color)])), color, "{id}");
    }
    let mask = process([8, 6], &false.into(), |x, _| gray(x as f32)).unwrap();
    let s = run(
        "CompositorNodeExposure",
        0,
        vec![Constant(color), Signal::Image(mask)],
    );
    assert_eq!(s.pixel(Vec2::new(0.15, 0.)), Vec4::new(-0.4, 0.6, 8., 0.4));
}
#[test]
fn color_models_and_alpha_roundtrip() {
    let a = Vec4::new(0.25, 0.56, 0.1, 0.4);
    for mode in ["RGB", "HSV", "HSL", "YCC", "YUV"] {
        let channels = (0..4)
            .map(|i| {
                with_settings(
                    "CompositorNodeSeparateColor",
                    i,
                    &[("mode", mode)],
                    vec![Constant(a)],
                )
            })
            .collect();
        let b = with_settings("CompositorNodeCombineColor", 0, &[("mode", mode)], channels);
        assert!(sample0(b).abs_diff_eq(a, 1e-5), "{mode}");
    }
    let straight = run("CompositorNodeAlphaOver", 0, vec![num(0.), Constant(a)]);
    let premul = run("CompositorNodePremulKey", 0, vec![Constant(a)]);
    let over = run(
        "CompositorNodeAlphaOver",
        0,
        vec![num(0.), premul, num(1.), Text("Over".into()), num(0.)],
    );
    assert!(sample0(straight).abs_diff_eq(sample0(over), 1e-6));
}
#[test]
fn texture_dimensions_are_independent() {
    for (id, key, w) in [
        ("ShaderNodeTexNoise", "noise_dimensions", 6),
        ("ShaderNodeTexWhiteNoise", "noise_dimensions", 1),
        ("ShaderNodeTexVoronoi", "voronoi_dimensions", 6),
    ] {
        let value = |z: f32, t: f32| {
            let e = Entry::lookup(id).unwrap();
            let mut links = e
                .spec()
                .inputs
                .iter()
                .map(|v| from_json(&v.value))
                .collect::<Vec<_>>();
            links[0] = vec(Vec3::new(0.2, 0.25, z));
            links[w] = num(t);
            sample0(with_settings(id, 0, &[(key, "4D")], links)).x
        };
        assert_ne!(value(0.25, 0.75), value(0.75, 0.25), "{id}");
    }
}
#[test]
fn signed_distance_matches_exhaustive_search() {
    let stop = false.into();
    for [w, h] in [[1, 11], [13, 1], [9, 7], [20, 15]] {
        let set = |x: u32, y: u32| math::random(x + y * w) < 0.2;
        let src = process([w, h], &stop, |x, y| gray(f32::from(set(x, y)))).unwrap();
        let field = run(
            "CompositorNodeMaskToSDF",
            0,
            vec![Signal::Image(src.clone())],
        );
        let sites = run("CompositorNodeMaskToSDF", 1, vec![Signal::Image(src)]);
        for y in 0..h {
            for x in 0..w {
                let xy = Vec2::new(x as f32, y as f32);
                let uv = (xy + 0.5) / dims([w, h]);
                let mut best = f32::INFINITY;
                for j in 0..h {
                    for i in 0..w {
                        if set(x, y) != set(i, j) {
                            best = best.min(xy.distance(Vec2::new(i as f32, j as f32)))
                        }
                    }
                }
                let result = field.pixel(uv).x;
                let nearest = sites.pixel(uv);
                if best.is_finite() {
                    let q = Vec2::new(nearest.x, h as f32 - 1. - nearest.y);
                    assert_ne!(set(x, y), set(q.x as u32, q.y as u32));
                    assert_eq!(q.distance(xy), best);
                    assert_eq!(result.abs(), best - 0.5);
                } else {
                    assert_eq!(nearest.x, -1.);
                    assert_eq!(nearest.y, -1.);
                }
                assert_eq!(result > 0., set(x, y));
            }
        }
    }
}
#[test]
fn morphology_preserves_soft_mask_values() {
    let img = process([8, 6], &false.into(), |x, y| {
        gray(if x == 3 && y == 2 { 0.7 } else { 0.15 })
    })
    .unwrap();
    let expanded = run(
        "CompositorNodeDilateErode",
        0,
        vec![Signal::Image(img), num(1.)],
    );
    for y in 0..6 {
        for x in 0..8 {
            let uv = (Vec2::new(x as f32, y as f32) + 0.5) / dims([8, 6]);
            let expected = if (2..=4).contains(&x) && (1..=3).contains(&y) {
                0.7
            } else {
                0.15
            };
            assert!((expanded.pixel(uv).x - expected).abs() < 1e-6);
        }
    }
}
#[test]
fn projection_rotation_and_matrix_roundtrips() {
    let v = vec(Vec3::new(1., 2., -0.75));
    let uv = run("CompositorNodeGroup:3D to Screen Space", 0, vec![v.clone()]);
    let depth = run("CompositorNodeGroup:3D to Screen Space", 1, vec![v.clone()]);
    let unprojected = run("CompositorNodeGroup:Screen to 3D Space", 0, vec![uv, depth]);
    assert!(sample0(unprojected).abs_diff_eq(sample0(v.clone()), 1e-4));
    let q = run("FunctionNodeEulerToRotation", 0, vec![v.clone()]);
    let inv = run("FunctionNodeInvertRotation", 0, vec![q.clone()]);
    let a = run("FunctionNodeRotateVector", 0, vec![v.clone(), q]);
    let b = run("FunctionNodeRotateVector", 0, vec![a, inv]);
    assert!(sample0(b).abs_diff_eq(sample0(v), 1e-5));
    let m = Mat4::from_cols(
        Vec4::new(1., 3., 5., 0.),
        Vec4::new(6., 4., -1., 0.),
        Vec4::new(1., 9., 6., 0.),
        Vec4::W,
    );
    let Matrix(u) = run("FunctionNodeMatrixSVD", 0, vec![Matrix(m)]) else {
        unreachable!()
    };
    let scale = sample0(run("FunctionNodeMatrixSVD", 1, vec![Matrix(m)])).truncate();
    let Matrix(v) = run("FunctionNodeMatrixSVD", 2, vec![Matrix(m)]) else {
        unreachable!()
    };
    assert!((u * Mat4::from_scale(scale) * v.transpose()).abs_diff_eq(m, 1e-4));
}
#[test]
fn kernel_and_variable_radius_preserve_correct_channels_and_extent() {
    let impulse = Signal::Image(
        process([5, 1], &false.into(), |x, _| {
            if x == 2 { Vec4::ONE } else { Vec4::ZERO }
        })
        .unwrap(),
    );
    let kernel =
        Signal::Image(process([3, 1], &false.into(), |x, _| gray(f32::from(x == 1) * 2.)).unwrap());
    let out = run(
        "CompositorNodeConvolve",
        0,
        vec![impulse.clone(), Text("Float".into()), kernel],
    );
    for x in 0..5 {
        let uv = Vec2::new((x as f32 + 0.5) / 5., 0.);
        assert_eq!(out.pixel(uv), impulse.pixel(uv));
    }
    let size =
        Signal::Image(process([5, 1], &false.into(), |x, _| Vec4::X * f32::from(x == 2)).unwrap());
    let blurred = run(
        "CompositorNodeBlur",
        0,
        vec![impulse.clone(), size, Text("Flat".into())],
    );
    assert_eq!(blurred.pixel(Vec2::new(0.3, 0.)), Vec4::ZERO);
    assert!(
        blurred
            .pixel(Vec2::splat(0.5))
            .abs_diff_eq(Vec4::splat(1. / 3.), 1e-6)
    );
    let bokeh = run(
        "CompositorNodeBokehBlur",
        0,
        vec![impulse, num(1.), num(2.), num(1.), num(1.)],
    );
    assert_eq!(bokeh.size(), Some([9, 5]));
    assert_eq!(bokeh.pixel(Vec2::ZERO), Vec4::ZERO);
    assert!(bokeh.pixel(Vec2::splat(0.5)).w > 0.);
}
#[test]
fn denoise_respects_albedo_and_dynamic_range() {
    let image = Signal::Image(
        process([7, 3], &false.into(), |x, _| {
            gray(if x < 3 { 10. } else { 11. })
        })
        .unwrap(),
    );
    let edge =
        Signal::Image(process([7, 3], &false.into(), |x, _| gray(f32::from(x >= 3))).unwrap());
    let center = Vec2::splat(0.5);
    let at = |guide: Signal, hdr: f32| {
        run(
            "CompositorNodeDenoise",
            0,
            vec![image.clone(), guide, num(0.), num(hdr)],
        )
        .pixel(center)
        .x
    };
    assert!(at(num(1.), 1.) < 10.99);
    assert!(at(edge, 1.) > 10.999);
    assert!(at(num(1.), 0.) > at(num(1.), 1.));
}
#[test]
fn z_coverage_changes_only_at_depth_edges() {
    let a = Signal::Image(process([5, 1], &false.into(), |x, _| gray(f32::from(x > 1))).unwrap());
    let z = |out, aa| {
        run(
            "CompositorNodeZcombine",
            out,
            vec![num(1.), a.clone(), num(0.), num(0.5), num(0.), num(aa)],
        )
    };
    let edge = Vec2::new(0.3, 0.);
    assert_eq!(z(0, 0.).pixel(edge), Vec4::ONE);
    let smooth = z(0, 1.);
    assert_eq!(smooth.pixel(Vec2::ZERO), Vec4::ONE);
    assert_eq!(smooth.pixel(edge), gray(0.875));
    assert_eq!(smooth.pixel(Vec2::ONE), gray(0.));
    assert_eq!(z(1, 1.).pixel(edge), gray(0.));
}
#[test]
fn gabor_respects_dimension() {
    let gabor = |mode, z| {
        sample0(with_settings(
            "ShaderNodeTexGabor",
            0,
            &[("gabor_type", mode)],
            vec![vec(Vec3::new(0.2, 0.3, z))],
        ))
    };
    assert_eq!(gabor("2D", 0.), gabor("2D", 0.7));
    assert_ne!(gabor("3D", 0.), gabor("3D", 0.7));
}
#[test]
fn integer_text_and_random_range_keep_low_bits() {
    let settings = [("data_type", "INT")];
    let parsed = with_settings(
        "FunctionNodeStringToValue",
        0,
        &settings,
        vec![Text("268435457px".into())],
    );
    let picked = with_settings(
        "FunctionNodeRandomValue",
        0,
        &settings,
        vec![parsed.clone(), parsed],
    );
    assert!(matches!(picked, Integer(268435457)));
    let result = with_settings("FunctionNodeValueToString", 0, &settings, vec![picked]);
    assert_eq!(result.text(), "268435457");
}
#[test]
fn planar_distance_matches_full_voronoi() {
    let src = Signal::Image(
        process([31, 17], &false.into(), |x, y| {
            Vec4::new(x as f32 / 17. - 1., y as f32 / 10. - 0.5, 0.3, 1.)
        })
        .unwrap(),
    );
    let fast = run("ShaderNodeTexVoronoi", 0, vec![src.clone()]);
    let reference = run("ShaderNodeTexVoronoi", 2, vec![src.clone()]);
    for y in 0..17 {
        for x in 0..31 {
            let uv = Vec2::new((x as f32 + 0.5) / 31., (y as f32 + 0.5) / 17.);
            let point = reference.pixel(uv).truncate().truncate();
            let dist = src.pixel(uv).truncate().truncate().distance(point) * 5.;
            assert!((dist - fast.pixel(uv).x).abs() < 2e-6);
        }
    }
}
#[test]
fn optimized_streaks_match_bilinear_sampling_at_boundaries() {
    let input = Signal::Image(
        process([15, 12], &false.into(), |x, y| {
            Vec4::new((x % 4) as f32, (y % 3) as f32, 1., 1.)
        })
        .unwrap(),
    );
    let highlight = run("CompositorNodeGlare", 2, vec![input.clone()]);
    let Signal::Image(bright) = highlight else {
        panic!()
    };
    let glow = run("CompositorNodeGlare", 1, vec![input]);
    for y in 0..12 {
        for x in 0..15 {
            let xy = Vec2::new(x as f32, y as f32);
            let mut sum = Vec4::ZERO;
            let mut weight = 0.;
            for i in 0..4 {
                let dir = Vec2::from_angle(TAU * i as f32 / 4.);
                for tap in 0..12 {
                    let t = tap as f32 / 12.;
                    let w = 0.9f32.powi(tap);
                    let v = sample(&bright, xy + dir * t * 4.);
                    sum += v * w * Vec4::new(1. + 0.25 * t, 1., 1. - 0.25 * t, 1.);
                    weight += w;
                }
            }
            let actual = glow.pixel((xy + 0.5) / Vec2::new(15., 12.));
            assert!(
                actual
                    .truncate()
                    .abs_diff_eq((sum / weight).truncate(), 4e-6)
            );
        }
    }
}
#[test]
fn shutter_combines_numbered_mask_frames() {
    let dir = tempfile::tempdir().unwrap();
    let entry = Entry::lookup("CompositorNodeMask").unwrap();
    let mut c = Compositor::new(Op::Catalog(entry));
    for (i, pixel) in [(1, 0), (2, 255), (3, 0)] {
        image::GrayImage::from_pixel(2, 1, image::Luma([pixel]))
            .save(dir.path().join(format!("frame{i:02}.png")))
            .unwrap();
    }
    c.path = dir.path().join("frame01.png");
    let stop = false.into();
    let mut links = vec![None; entry.spec().inputs.len()];
    links[4] = Some(num(1.));
    links[5] = Some(Integer(2));
    links[6] = Some(num(2.));
    let mut args = Args::new(&c, entry.spec(), links, [4, 2], &stop);
    args.frame = 2;
    let result = args.evaluate(&Graph::default()).unwrap();
    assert_eq!(result.size(), Some([4, 2]));
    assert!(sample0(result).abs_diff_eq(gray(0.5), 1e-6));
}
#[test]
fn unwrapped_text_clips_without_adding_lines() {
    let entry = Entry::lookup("CompositorNodeStringToImage").unwrap();
    let c = Compositor::new(Op::Catalog(entry));
    let stop = false.into();
    let height = |wrap| {
        let inputs = vec![
            Text("Wide text across the canvas".into()),
            Text("".into()),
            num(12.),
            Text("Left".into()),
            Text("Top".into()),
            num(wrap),
            num(32.),
        ];
        let args = Args::new(
            &c,
            entry.spec(),
            inputs.into_iter().map(Some).collect(),
            [32, 64],
            &stop,
        );
        let Signal::Image(out) = args.evaluate(&Graph::default()).unwrap() else {
            panic!()
        };
        out.rows()
            .filter(|row| row.clone().any(|p| p[0] > 0.))
            .count()
    };
    assert!(height(0.) > 0);
    assert!(height(1.) > height(0.));
}
