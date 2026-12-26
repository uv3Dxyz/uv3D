use super::*;

pub(super) fn split(c: Vec3, mode: &str, bt601: bool) -> Vec3 {
    let [r, g, b] = c.to_array();
    match mode {
        "HSV" | "HSL" => {
            let hi = c.max_element();
            let lo = c.min_element();
            let d = hi - lo;
            let h = if hi == r {
                div(g - b, d)
            } else if hi == g {
                2. + div(b - r, d)
            } else {
                4. + div(r - g, d)
            };
            let h = h.rem_euclid(6.) / 6.;
            if mode == "HSV" {
                Vec3::new(h, div(d, hi), hi)
            } else {
                Vec3::new(h, div(d, 1. - (hi + lo - 1.).abs()), (hi + lo) * 0.5)
            }
        }
        "YUV" | "YCC" | "YCbCr" => {
            let (kr, kb) = if bt601 || mode == "YUV" {
                (0.299, 0.114)
            } else {
                (0.2126, 0.0722)
            };
            let y = kr * r + kb * b + (1. - kr - kb) * g;
            if mode == "YUV" {
                Vec3::new(y, (b - y) * 0.492, (r - y) * 0.877)
            } else {
                Vec3::new(
                    y,
                    0.5 + 0.5 * (b - y) / (1. - kb),
                    0.5 + 0.5 * (r - y) / (1. - kr),
                )
            }
        }
        _ => c,
    }
}
fn combine(c: Vec3, mode: &str, bt601: bool) -> Vec3 {
    let [x, y, z] = c.to_array();
    match mode {
        "HSV" | "HSL" => {
            let d = if mode == "HSV" {
                z * y
            } else {
                (1. - (2. * z - 1.).abs()) * y
            };
            let m = if mode == "HSV" { z - d } else { z - d * 0.5 };
            Vec3::from(
                [0., 4., 2.]
                    .map(|i| m + d * (((x * 6. + i).rem_euclid(6.) - 3.).abs() - 1.).clamp(0., 1.)),
            )
        }
        "YUV" | "YCC" => {
            let (kr, kb) = if bt601 || mode == "YUV" {
                (0.299, 0.114)
            } else {
                (0.2126, 0.0722)
            };
            let (r, b) = if mode == "YUV" {
                (x + z / 0.877, x + y / 0.492)
            } else {
                (
                    x + 2. * (z - 0.5) * (1. - kr),
                    x + 2. * (y - 0.5) * (1. - kb),
                )
            };
            Vec3::new(r, (x - kr * r - kb * b) / (1. - kr - kb), b)
        }
        _ => c,
    }
}
fn blend(a: Vec3, b: Vec3, mode: &str) -> Vec3 {
    if matches!(mode, "HUE" | "SATURATION" | "COLOR" | "VALUE") {
        let mut h = split(a, "HSV", false);
        let k = split(b, "HSV", false);
        if matches!(mode, "HUE" | "COLOR") {
            h.x = k.x
        }
        if matches!(mode, "SATURATION" | "COLOR") {
            h.y = k.y
        }
        if mode == "VALUE" {
            h.z = k.z
        }
        return combine(h, "HSV", false);
    }
    Vec3::from(std::array::from_fn(|i| {
        let (a, b) = (a[i], b[i]);
        match mode {
            "DARKEN" => a.min(b),
            "LIGHTEN" => a.max(b),
            "MULTIPLY" => a * b,
            "SCREEN" => a + b - a * b,
            "BURN" => {
                if b <= 0. {
                    0.
                } else {
                    (1. - (1. - a) / b).max(0.)
                }
            }
            "DODGE" => {
                if b >= 1. {
                    1.
                } else {
                    (a / (1. - b)).min(1.)
                }
            }
            "ADD" => a + b,
            "SUBTRACT" => a - b,
            "DIVIDE" => div(a, b),
            "DIFFERENCE" => (a - b).abs(),
            "EXCLUSION" => a + b - 2. * a * b,
            "OVERLAY" => {
                if a < 0.5 {
                    2. * a * b
                } else {
                    1. - 2. * (1. - a) * (1. - b)
                }
            }
            "SOFT_LIGHT" => a + (2. * b - 1.) * a * (1. - a),
            "LINEAR_LIGHT" => a + 2. * b - 1.,
            _ => b,
        }
    }))
}
fn transfer(c: Vec3, decode: bool, gamma: f32) -> Vec3 {
    c.map(|v| {
        v.signum()
            * if gamma != 0. {
                v.abs().powf(if decode { gamma } else { 1. / gamma })
            } else if decode {
                if v.abs() <= 0.04045 {
                    v.abs() / 12.92
                } else {
                    ((v.abs() + 0.055) / 1.055).powf(2.4)
                }
            } else if v.abs() <= 0.0031308 {
                12.92 * v.abs()
            } else {
                1.055 * v.abs().powf(1. / 2.4) - 0.055
            }
    })
}
pub(super) fn space(name: &str) -> Result<(Mat3, f32), String> {
    let gamut = match name {
        "Linear CIE-XYZ D65" => Mat3::from_cols_array(&[
            3.24045, -0.96927, 0.05564, -1.53714, 1.87601, -0.20403, -0.49853, 0.04156, 1.05723,
        ]),
        "ACEScg" | "sRGB Encoded AP1" | "Gamma 2.2 Encoded AP1" => Mat3::from_cols_array(&[
            1.70505, -0.13026, -0.024, -0.62179, 1.1408, -0.12897, -0.08326, -0.01054, 1.15297,
        ]),
        "Display P3" | "Linear DCI-P3 D65" | "sRGB Encoded P3-D65" => Mat3::from_cols_array(&[
            1.22494, -0.04206, -0.01964, -0.22494, 1.04206, -0.07864, 0., 0., 1.09828,
        ]),
        "Linear Rec.2020" => Mat3::from_cols_array(&[
            1.66049, -0.12455, -0.01815, -0.58764, 1.1329, -0.10058, -0.07285, -0.00835, 1.11873,
        ]),
        "Linear Adobe RGB" | "Gamma 2.2 Encoded AdobeRGB" => {
            Mat3::from_cols_array(&[1.39836, 0., 0., -0.39836, 1., -0.04293, 0., 0., 1.04293])
        }
        "scene_linear"
        | "Linear Rec.709"
        | "Non-Color"
        | "sRGB"
        | "Rec.1886"
        | "Gamma 1.8 Encoded Rec.709"
        | "Gamma 2.2 Encoded Rec.709"
        | "Gamma 2.4 Encoded Rec.709" => Mat3::IDENTITY,
        _ => {
            return Err(format!(
                "Choose a supported uv3D color space in place of {name}"
            ));
        }
    };
    let gamma = if name.starts_with("sRGB") || name == "Display P3" {
        0.
    } else if name == "Rec.1886" {
        2.4
    } else if name.starts_with("Gamma") {
        name[6..9].parse().unwrap_or(1.)
    } else {
        1.
    };
    Ok((gamut, gamma))
}
fn blackbody(k: f32) -> Vec3 {
    let t = k.clamp(1000., 40000.) / 100.;
    let r = if t <= 66. {
        255.
    } else {
        329.7 * (t - 60.).powf(-0.1332)
    };
    let g = if t <= 66. {
        99.47 * t.ln() - 161.12
    } else {
        288.12 * (t - 60.).powf(-0.0755)
    };
    let b = if t >= 66. {
        255.
    } else if t <= 19. {
        0.
    } else {
        138.52 * (t - 10.).ln() - 305.04
    };
    transfer(
        (Vec3::new(r, g, b) / 255.).clamp(Vec3::ZERO, Vec3::ONE),
        true,
        0.,
    )
}
fn correct(p: Pixel, i: usize, c: Vec3) -> Vec3 {
    let v = Vec3::splat(luma(c.extend(1.))).lerp(c, p.f(i));
    ((v - 0.5) * p.f(i + 1) + 0.5)
        .max(Vec3::ZERO)
        .powf(div(1., p.f(i + 2)))
        * p.f(i + 3)
        + p.f(i + 4)
}
impl Args<'_> {
    pub(super) fn color(&self) -> ResultNode {
        let mode = self.mode("mode");
        let bt = self.mode("ycc_mode") != "ITUBT709";
        if self.id == "CompositorNodeConvertColorSpace" {
            let (from, a) = space(self.mode("from_color_space"))?;
            let (to, b) = space(self.mode("to_color_space"))?;
            let convert = to.inverse() * from;
            return self
                .map(|p| transfer(convert * transfer(p.v(0), true, a), false, b).extend(p.c(0).w));
        }
        let avg = if self.id == "CompositorNodeTonemap" {
            let src = self.image(0)?;
            (src.pixels()
                .map(|p| luma(p.0.into()).max(1e-5).ln() as f64)
                .sum::<f64>()
                / (src.width() * src.height()) as f64)
                .exp() as f32
        } else {
            1.
        };
        self.map(|p| {
            let a = p.c(0);
            let c = a.truncate();
            let y = luma(a);
            let v = match self.id {
                "CompositorNodeBrightContrast" => {
                    let t = p.f(2) * 0.01;
                    let k = if t > 0. {
                        1. / (1. - t).max(1e-5)
                    } else {
                        1. + t
                    };
                    (c - 0.5 + p.f(1) * 0.01) * k + 0.5
                }
                "CompositorNodeColorBalance" => {
                    let v = match self.text(2) {
                        "White Point" => {
                            let from = blackbody(p.f(15))
                                * Vec3::new(1., 1. + p.f(16) * 0.001, 1.)
                                * from_json(self.setting("input_whitepoint"))
                                    .pixel(Vec2::ZERO)
                                    .truncate();
                            let to = blackbody(p.f(17))
                                * Vec3::new(1., 1. + p.f(18) * 0.001, 1.)
                                * from_json(self.setting("output_whitepoint"))
                                    .pixel(Vec2::ZERO)
                                    .truncate();
                            c * to / from.max(Vec3::splat(1e-5))
                        }
                        "Offset/Power/Slope (ASC-CDL)" => Vec3::from(std::array::from_fn(|i| {
                            (c[i] * p.f(13) * p.v(14)[i] + p.f(9) + p.v(10)[i])
                                .max(0.)
                                .powf(p.f(11) * p.v(12)[i])
                        })),
                        _ => Vec3::from(std::array::from_fn(|i| {
                            let lift = p.v(4)[i] - 1. + p.f(3);
                            let g = (p.f(5) * p.v(6)[i]).max(1e-5);
                            ((c[i] + lift * (1. - c[i])) * p.f(7) * p.v(8)[i])
                                .max(0.)
                                .powf(1. / g)
                        })),
                    };
                    c.lerp(v, p.f(1))
                }
                "CompositorNodeColorCorrection" => {
                    let v = correct(p, 2, c);
                    let k = if y < p.f(22) {
                        17
                    } else if y > p.f(23) {
                        7
                    } else {
                        12
                    };
                    let t = c.lerp(correct(p, k, v), p.f(1));
                    Vec3::from(std::array::from_fn(
                        |i| if p.b(24 + i) { t[i] } else { c[i] },
                    ))
                }
                "CompositorNodeExposure" => c * p.f(1).exp2(),
                "ShaderNodeGamma" => c.map(|x| if x > 0. { x.powf(p.f(1)) } else { x }),
                "CompositorNodeHueCorrect" => {
                    let mut h = split(c, "HSV", false);
                    let x = h.x;
                    h.x += self.curve(0, x) - 0.5;
                    h.y *= self.curve(1, x) * 2.;
                    h.z *= self.curve(2, x) * 2.;
                    c.lerp(combine(h, "HSV", false), p.f(1))
                }
                "CompositorNodeHueSat" => c.lerp(
                    composite::hsv(c, (p.f(1) - 0.5) * 360., p.f(2), p.f(3)),
                    p.f(4),
                ),
                "CompositorNodeCurveRGB" => c.lerp(
                    Vec3::from(std::array::from_fn(|i| {
                        self.curve(
                            i,
                            self.curve(3, div(c[i] - p.v(2)[i], p.v(3)[i] - p.v(2)[i])),
                        )
                    })),
                    p.f(1),
                ),
                "CompositorNodeTonemap" => {
                    if self.text(1) == "Rh Simple" {
                        let v = c * p.f(2) / avg;
                        (v / (v + p.f(3))).max(Vec3::ZERO).powf(div(1., p.f(4)))
                    } else {
                        let adapt = Vec3::splat(avg).lerp(Vec3::splat(y).lerp(c, p.f(8)), p.f(7));
                        c / (c
                            + (adapt * (-p.f(5)).exp())
                                .max(Vec3::splat(1e-6))
                                .powf(if p.f(6) > 0. { p.f(6) } else { 0.7 }))
                    }
                }
                "CompositorNodePremulKey" => {
                    if self.text(1) == "To Straight" {
                        c * div(1., a.w)
                    } else {
                        c * a.w
                    }
                }
                "CompositorNodeAlphaOver" => {
                    let fg = p.c(1);
                    let alpha = fg.w * p.f(2);
                    let k = match self.text(3) {
                        "Disjoint Over" => a.w.min(1. - alpha),
                        "Conjoint Over" => (a.w - alpha).max(0.),
                        _ => a.w * (1. - alpha),
                    };
                    let w = alpha + k;
                    return ((c * k + fg.truncate() * alpha) * div(1., w)).extend(w);
                }
                "ShaderNodeBlackbody" => blackbody(p.f(0)),
                "ShaderNodeValToRGB" => {
                    let stops = &self.p.ramp;
                    let i = stops
                        .partition_point(|(x, _)| *x < p.f(0))
                        .clamp(1, stops.len() - 1);
                    let (x, a) = stops[i - 1];
                    let (y, b) = stops[i];
                    let rgba = Vec4::from(a).lerp(b.into(), ramp(p.f(0), x, y));
                    return if self.out == 0 { rgba } else { gray(rgba.w) };
                }
                "CompositorNodeCombineColor" => {
                    return combine(Vec3::new(p.f(0), p.f(1), p.f(2)), mode, bt).extend(p.f(3));
                }
                "CompositorNodeConvertToDisplay" => transfer(c, p.b(1), 0.),
                "CompositorNodeZcombine" => {
                    let b = p.c(2);
                    let (front, back) = if p.f(1) <= p.f(3) { (a, b) } else { (b, a) };
                    if self.out == 1 {
                        return gray(p.f(1).min(p.f(3)));
                    }
                    if !p.b(4) {
                        return front;
                    }
                    let k = back.w * (1. - front.w);
                    let w = front.w + k;
                    return ((front.truncate() * front.w + back.truncate() * k) * div(1., w))
                        .extend(w);
                }
                "CompositorNodeInvert" => {
                    return a.lerp(
                        (if p.b(2) { 1. - c } else { c }).extend(if p.b(3) {
                            1. - a.w
                        } else {
                            a.w
                        }),
                        p.f(1),
                    );
                }
                "ShaderNodeMix:RGBA" => {
                    let t = if self.flag("clamp_factor") {
                        p.f(0).clamp(0., 1.)
                    } else {
                        p.f(0)
                    };
                    let v = p
                        .v(1)
                        .lerp(blend(p.v(1), p.v(2), self.mode("blend_type")), t);
                    return (if self.flag("clamp_result") {
                        v.clamp(Vec3::ZERO, Vec3::ONE)
                    } else {
                        v
                    })
                    .extend(p.c(1).w);
                }
                "CompositorNodeRGBToBW" => return gray(y),
                "CompositorNodeSeparateColor" => {
                    return gray(split(c, mode, bt).extend(a.w)[self.out]);
                }
                "CompositorNodeSetAlpha" => {
                    return c.extend(if self.text(2) == "Apply Mask" {
                        p.f(1) * a.w
                    } else {
                        p.f(1)
                    });
                }
                "CompositorNodePosterize" => {
                    let n = p.f(1).max(2.) - 1.;
                    (c * n).round() / n
                }
                "CompositorNodeGroup:Sepia" => {
                    let v = (y - 0.5) * (1. + p.f(1)) + 0.5;
                    Vec3::splat(v).lerp(
                        Vec3::new(1. + 0.7 * p.f(2), 1.05, 1. - 0.5 * p.f(2)) * v,
                        p.f(3),
                    )
                }
                "CompositorNodeGroup:Split Toning" => {
                    let t = ramp(y, p.f(5) - p.f(6), p.f(5) + p.f(6));
                    c.lerp(p.v(3) * y, p.f(4))
                        .lerp(c.lerp(p.v(1) * y, p.f(2)), t)
                }
                _ => unreachable!(),
            };
            v.extend(a.w)
        })
    }
}
