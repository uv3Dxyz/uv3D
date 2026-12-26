use super::*;

fn screen(uv: Vec2) -> Vec2 {
    Vec2::new(uv.x, 1. - uv.y)
}
fn pin([c, d, a, b]: [Vec2; 4]) -> Result<Mat3, String> {
    // Project the unit square into the four corners, then invert for sampling.
    let x = b - d;
    let y = c - d;
    let z = a + d - b - c;
    let det = x.perp_dot(y);
    let g = div(z.perp_dot(y), det);
    let h = div(x.perp_dot(z), det);
    let m = Mat3::from_cols(
        (b - a + g * b).extend(g),
        (c - a + h * c).extend(h),
        a.extend(1.),
    );
    if m.determinant().abs() < 1e-10 {
        return Err("Corner Pin needs four distinct corners".into());
    }
    Ok(m.inverse())
}
struct Sampler<'a> {
    img: &'a Image,
    ext: [&'a str; 2],
    mode: &'a str,
    d: Vec2,
}
impl Sampler<'_> {
    fn read(&self, uv: Vec2) -> Vec4 {
        let pos = (screen(uv) * self.d - 0.5).clamp(Vec2::splat(-1e8), Vec2::splat(1e8));
        let at = |x: i32, y: i32| {
            let mut pt = [x, y];
            for (i, p) in pt.iter_mut().enumerate() {
                let n = self.d[i] as i32;
                if *p < 0 || *p >= n {
                    *p = match self.ext[i] {
                        "Repeat" => p.rem_euclid(n),
                        "Extend" => (*p).clamp(0, n - 1),
                        _ => return Vec4::ZERO,
                    }
                }
            }
            get(self.img, pt[0] as u32, pt[1] as u32)
        };
        if self.mode == "Nearest" {
            return at(pos.x.round() as i32, pos.y.round() as i32);
        }
        let f = pos - pos.floor();
        let [x, y] = pos.floor().as_ivec2().to_array();
        if self.mode == "Bicubic" {
            let cubic = |a: Vec4, b: Vec4, c: Vec4, d: Vec4, t: f32| {
                b + 0.5
                    * t
                    * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
            };
            let row = |j| cubic(at(x - 1, j), at(x, j), at(x + 1, j), at(x + 2, j), f.x);
            return cubic(row(y - 1), row(y), row(y + 1), row(y + 2), f.y);
        }
        at(x, y)
            .lerp(at(x + 1, y), f.x)
            .lerp(at(x, y + 1).lerp(at(x + 1, y + 1), f.x), f.y)
    }
}
impl Args<'_> {
    pub(super) fn warp(&self) -> ResultNode {
        let p = self.first();
        if self.id == "CompositorNodeSplit" {
            return self.raster(|p| {
                if (p.coord() - p.xy(0)).dot(Vec2::from_angle(p.f(1))) < 0. {
                    p.c(2)
                } else {
                    p.c(3)
                }
            });
        }
        // Preserve the original pixels (including HDR and edge alpha) when
        // a uniform transform is the identity. Never infer this from pixel 0.
        let identity = match self.id {
            "CompositorNodeRotate" => self.fixed(1, 0.),
            "CompositorNodeFlip" | "CompositorNodeTranslate" => {
                self.fixed(1, 0.) && self.fixed(2, 0.)
            }
            "CompositorNodeTransform" => {
                self.fixed(1, 0.) && self.fixed(2, 0.) && self.fixed(3, 0.) && self.fixed(4, 1.)
            }
            "CompositorNodeScale" => {
                self.text(1) == "Relative" && self.fixed(2, 1.) && self.fixed(3, 1.)
            }
            "CompositorNodeLensdist" => self.fixed(2, 0.) && self.fixed(3, 0.),
            "CompositorNodeDisplace" => self.uniform(1) && p.xy(1) == Vec2::ZERO,
            "CompositorNodeGroup:Chromatic Aberration" => self.fixed(3, 0.),
            "CompositorNodeCornerPin" => {
                self.out == 0
                    && (1..=4).all(|i| self.uniform(i))
                    && [p.xy(1), p.xy(2), p.xy(3), p.xy(4)]
                        == [Vec2::Y, Vec2::ONE, Vec2::ZERO, Vec2::X]
            }
            _ => false,
        };
        if identity && let Signal::Image(_) = &self.inputs[0] {
            return Ok(self.inputs[0].clone());
        }
        let src = self.image(0)?;
        if self.id == "CompositorNodeFlip" && self.uniform(1) && self.uniform(2) {
            let (fx, fy) = (p.b(1), p.b(2));
            return process(self.size, self.stop, |x, y| {
                get(
                    &src,
                    if fx { src.width() - 1 - x } else { x },
                    if fy { src.height() - 1 - y } else { y },
                )
            })
            .map(Signal::Image);
        }
        let d = dims(self.size);
        let option = |key: &str| {
            self.spec
                .inputs
                .iter()
                .position(|f| f.key == key)
                .map(|i| self.text(i))
                .unwrap_or_default()
        };
        let sampler = Sampler {
            img: &src,
            ext: [option("Extension X"), option("Extension Y")],
            mode: option("Interpolation"),
            d,
        };
        let mut size = self.size;
        let mut aspect = Vec2::ONE;
        let mut planes = vec![];
        let mut track = input::Track::default();
        match self.id {
            "CompositorNodeMapUV" => size = self.inputs[1].size().unwrap_or(size),
            "CompositorNodeCornerPin" => planes.push(pin([p.xy(1), p.xy(2), p.xy(3), p.xy(4)])?),
            "CompositorNodePlaneTrackDeform"
            | "CompositorNodeMovieDistortion"
            | "CompositorNodeStabilize" => {
                let clip = input::Clip::load(self)?;
                let frame = if self.id == "CompositorNodeStabilize" && p.f(1) != 0. {
                    p.f(1)
                } else {
                    self.frame as f32
                };
                track = clip.at(frame);
                if self.id == "CompositorNodePlaneTrackDeform" {
                    let n = if p.b(1) {
                        (p.f(2) as usize).clamp(1, 64)
                    } else {
                        1
                    };
                    for i in 0..n {
                        planes.push(pin(clip
                            .at(frame + ((i as f32 + 0.5) / n as f32 - 0.5) * p.f(3))
                            .corners)?)
                    }
                }
            }
            "CompositorNodeScale" => {
                let v = Vec2::new(p.f(2), p.f(3));
                size = match self.text(1) {
                    "Relative" => checked((v.abs() * d).max(Vec2::ONE))?,
                    "Absolute" => checked(v)?,
                    _ => self.render_size,
                };
                if matches!(self.text(1), "Scene Size" | "Render Size") {
                    let q = dims(size) / d;
                    aspect = match self.text(4) {
                        "Fit" => q / q.min_element(),
                        "Crop" => q / q.max_element(),
                        _ => Vec2::ONE,
                    };
                }
            }
            "CompositorNodeCrop" if !p.b(5) => size = checked(Vec2::new(p.f(3), p.f(4)))?,
            _ => (),
        }
        let out = dims(size);
        process(size, self.stop, |x, y| {
            let p = Pixel {
                inputs: &self.inputs,
                uv: (Vec2::new(x as f32, y as f32) + 0.5) / out,
            };
            let uv = p.coord();
            let q = uv - 0.5;
            let source = match self.id {
                "CompositorNodeCornerPin" | "CompositorNodePlaneTrackDeform" => {
                    let mut sum = Vec4::ZERO;
                    for m in &planes {
                        let h = *m * uv.extend(1.);
                        let pos = h.truncate() / h.z;
                        if pos.min_element() >= 0. && pos.max_element() <= 1. {
                            sum += if self.out == 1 {
                                gray(1.)
                            } else {
                                sampler.read(pos)
                            }
                        }
                    }
                    let v = sum / planes.len() as f32;
                    return if self.out == 1 { gray(v.x) } else { v };
                }
                "CompositorNodeStabilize" => {
                    if p.b(2) {
                        (Vec2::from_angle(track.angle).rotate(q * d) * track.scale + track.offset)
                            / d
                            + 0.5
                    } else {
                        Vec2::from_angle(-track.angle).rotate(q * d - track.offset)
                            / track.scale.max(1e-6)
                            / d
                            + 0.5
                    }
                }
                "CompositorNodeMovieDistortion" => {
                    let factor = |v: Vec2| {
                        1. + v.length_squared()
                            * (track.distortion.x + v.length_squared() * track.distortion.y)
                    };
                    if self.text(1) == "Distort" {
                        let mut v = q;
                        for _ in 0..6 {
                            v = q / factor(v).max(0.01)
                        }
                        v + 0.5
                    } else {
                        q * factor(q) + 0.5
                    }
                }
                "CompositorNodeCrop" => {
                    let origin = Vec2::new(p.f(1), p.f(2));
                    if p.b(5) {
                        let v = uv * d - origin;
                        if v.min_element() < 0. || v.x >= p.f(3) || v.y >= p.f(4) {
                            return Vec4::ZERO;
                        }
                        uv
                    } else {
                        (uv * out + origin) / d
                    }
                }
                "CompositorNodeDisplace" => uv - p.xy(1) / d,
                "CompositorNodeFlip" => Vec2::new(
                    if p.b(1) { 1. - uv.x } else { uv.x },
                    if p.b(2) { 1. - uv.y } else { uv.y },
                ),
                "CompositorNodeMapUV" => p.xy(1),
                "CompositorNodeRotate" => Vec2::from_angle(-p.f(1)).rotate(q * d) / d + 0.5,
                "CompositorNodeScale" => {
                    let sign = if self.text(1) == "Relative" {
                        Vec2::new(p.f(2), p.f(3)).signum()
                    } else {
                        Vec2::ONE
                    };
                    q * aspect * sign + 0.5
                }
                "CompositorNodeTransform" => {
                    Vec2::from_angle(-p.f(3)).rotate(q * d - Vec2::new(p.f(1), p.f(2)))
                        * div(1., p.f(4))
                        / d
                        + 0.5
                }
                "CompositorNodeTranslate" => uv - Vec2::new(p.f(1), p.f(2)) / d,
                "CompositorNodeLensdist" => {
                    let v = if self.text(1) == "Horizontal" {
                        Vec2::new(q.x, 0.)
                    } else {
                        q
                    };
                    let k = p.f(2);
                    let dispersion = p.f(3) * 0.1;
                    let fit = if p.b(5) {
                        1. / (1. + k.abs() + dispersion.abs())
                    } else {
                        1.
                    };
                    let read = |t: f32| {
                        sampler.read(
                            0.5 + fit * (q + v * v.length_squared() * 4. * (k + t * dispersion)),
                        )
                    };
                    let mut c = read(0.);
                    c.x = read(1.).x;
                    c.z = read(-1.).z;
                    return c;
                }
                "CompositorNodeGroup:Chromatic Aberration" => {
                    let v = uv - p.xy(4);
                    let k = p.f(3);
                    let dir = if self.text(2) == "Vertical" {
                        Vec2::Y
                    } else {
                        Vec2::X
                    };
                    let delta = match self.text(1) {
                        "Offset" => dir * k * 10. / d,
                        "Directional Blur" => dir * k * 0.05,
                        "Scale" => v * k * 0.05,
                        _ => v * v.length_squared() * k,
                    };
                    let pos = if p.b(6) {
                        p.xy(4) + v / (1. + k.abs() * 0.1)
                    } else {
                        uv
                    };
                    let mut c = sampler.read(pos);
                    let n = if self.text(1) == "Directional Blur" {
                        (p.f(5) as usize).clamp(1, 64)
                    } else {
                        1
                    };
                    c.x = 0.;
                    c.z = 0.;
                    for i in 1..=n {
                        let shift = delta * i as f32 / n as f32;
                        c.x += sampler.read(pos + shift).x / n as f32;
                        c.z += sampler.read(pos - shift).z / n as f32;
                    }
                    return c;
                }
                "CompositorNodeGroup:Vignette" => {
                    let v = (Vec2::from_angle(-p.f(6)).rotate(q - p.xy(5)) * 2.
                        / p.xy(4).max(Vec2::splat(1e-5)))
                    .abs();
                    let t = v.max_element() + (v.length() - v.max_element()) * p.f(3);
                    let mask = ramp(t, 1. - p.f(2), 1.);
                    return if self.out == 1 {
                        gray(mask)
                    } else {
                        (p.v(0) * (1. - mask * p.f(1))).extend(p.c(0).w)
                    };
                }
                _ => unreachable!(),
            };
            sampler.read(source)
        })
        .map(Signal::Image)
    }
}
