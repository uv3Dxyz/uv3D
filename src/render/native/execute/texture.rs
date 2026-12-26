use super::*;

use math::{hash, random};
fn seed(p: Vec3) -> u32 {
    hash(p.x.to_bits() ^ hash(p.y.to_bits() ^ hash(p.z.to_bits())))
}
fn rgb(h: u32) -> Vec3 {
    Vec3::new(random(h), random(h ^ 0x7432), random(h ^ 0x1346))
}
fn noise(p: Vec3, key: u32) -> f32 {
    let b = p.floor();
    let t = p - b;
    let f = t * t * (3. - 2. * t);
    let at = |q: Vec3| random(seed(b + q) ^ key);
    let row = |q| at(q) * (1. - f.x) + at(q + Vec3::X) * f.x;
    let plane = |q| row(q) * (1. - f.y) + row(q + Vec3::Y) * f.y;
    let a = plane(Vec3::ZERO);
    if f.z == 0. {
        a
    } else {
        a * (1. - f.z) + plane(Vec3::Z) * f.z
    }
}
fn noise_slice(p: Vec3, w: f32, key: u32) -> f32 {
    let low = w.floor();
    let t = w - low;
    let a = noise(p, key ^ hash(low.to_bits()));
    if t == 0. {
        return a;
    }
    let b = noise(p, key ^ hash((low + 1.).to_bits()));
    a + (b - a) * t * t * (3. - 2. * t)
}
fn fractal(
    mut p: Vec3,
    mut fourth: f32,
    detail: f32,
    rough: f32,
    lacunarity: f32,
    key: u32,
) -> f32 {
    let (mut sum, mut total, mut w) = (0., 0., 1.);
    for i in 0..=(detail.ceil() as usize).min(15) {
        let s = w * (detail + 1. - i as f32).clamp(0., 1.);
        sum += noise_slice(p, fourth, key) * s;
        total += s;
        w *= rough;
        p *= lacunarity;
        fourth *= lacunarity;
    }
    div(sum, total)
}
impl Args<'_> {
    fn voronoi(&self, p: Pixel, pos: Vec3) -> Vec4 {
        let mode = self.mode("voronoi_dimensions");
        let feature = self.mode("feature");
        let distance = self.mode("distance");
        let (y, z, w) = (
            i32::from(mode != "1D"),
            i32::from(matches!(mode, "3D" | "4D")),
            i32::from(mode == "4D"),
        );
        let coord = if mode == "1D" {
            Vec4::X * p.f(6)
        } else {
            pos.extend(p.f(6)) * Vec4::new(1., y as f32, z as f32, w as f32)
        };
        let jitter = Vec4::new(1., y as f32, z as f32, w as f32) * p.f(5).clamp(0., 1.);
        let site = |base: Vec4| {
            let h = seed(base.truncate()) ^ hash(base.w.to_bits());
            let tint = rgb(h);
            (
                base + tint.extend(if w == 1 { random(h ^ 0x8435) } else { 0. }) * jitter,
                tint,
            )
        };
        let mut scale = p.f(1);
        let mut total = 0.;
        let mut weight = 1.;
        let mut val = Vec4::ZERO;
        let detail = p.f(2).clamp(0., 10.);
        let exponent = p.f(8).max(0.01);
        for octave in 0..=detail.ceil() as usize {
            let q = coord * scale;
            let b = q.floor();
            let mut first = (f32::INFINITY, Vec4::ZERO, Vec3::ZERO);
            let mut second = first;
            for l in -w..=w {
                for k in -z..=z {
                    for j in -y..=y {
                        for i in -1..=1 {
                            let base = b + Vec4::new(i as f32, j as f32, k as f32, l as f32);
                            let (point, tint) = site(base);
                            let d = (q - point).abs();
                            let dist = match distance {
                                "MANHATTAN" => d.element_sum(),
                                "CHEBYCHEV" => d.max_element(),
                                "MINKOWSKI" => d.powf(exponent).element_sum().powf(1. / exponent),
                                _ => d.length_squared(),
                            };
                            if dist < first.0 {
                                second = first;
                                first = (dist, point, tint)
                            } else if dist < second.0 {
                                second = (dist, point, tint)
                            }
                        }
                    }
                }
            }
            if distance == "EUCLIDEAN" {
                first.0 = first.0.sqrt();
                second.0 = second.0.sqrt();
            }
            let (mut best, mut point, mut tint) = first;
            let mut radius = first.1.distance(second.1) * 0.5;
            if matches!(feature, "N_SPHERE_RADIUS" | "DISTANCE_TO_EDGE") || self.out == 4 {
                // The next-nearest site to the sample need not be the
                // nearest neighbor of the winning site.
                let origin = point.floor();
                let mut edge = f32::INFINITY;
                for l in -w..=w {
                    for k in -z..=z {
                        for j in -y..=y {
                            for i in -1..=1 {
                                let other = site(
                                    origin + Vec4::new(i as f32, j as f32, k as f32, l as f32),
                                )
                                .0;
                                let delta = other - point;
                                let len = delta.length();
                                if len > 1e-6 {
                                    radius = radius.min(0.5 * len);
                                    edge = edge.min((0.5 * (point + other) - q).dot(delta) / len);
                                }
                            }
                        }
                    }
                }
                if feature == "N_SPHERE_RADIUS" {
                    best = radius
                }
                if feature == "DISTANCE_TO_EDGE" {
                    best = edge.max(0.)
                }
            }
            if feature == "F2" {
                (best, point, tint) = second
            }
            if feature == "SMOOTH_F1" && p.f(7) > 0. {
                let t = ramp(second.0 - best, p.f(7), 0.) * 0.5;
                best -= p.f(7) * t * t;
                tint = tint.lerp(second.2, t);
                point = point.lerp(second.1, t);
            }
            let amplitude = weight * (detail + 1. - octave as f32).min(1.);
            val += amplitude
                * match self.out {
                    1 => tint.extend(1.),
                    2 => (point.truncate() * div(1., scale)).extend(1.),
                    3 => gray(div(if mode == "1D" { point.x } else { point.w }, scale)),
                    4 => gray(radius),
                    _ => gray(best),
                };
            total += amplitude;
            weight *= p.f(3);
            scale *= p.f(4);
            if weight == 0. {
                break;
            }
        }
        let v = val / total.max(1e-6);
        if self.flag("normalize") && self.out == 0 {
            gray(v.x / ((1 + y + z + w) as f32).sqrt())
        } else {
            v
        }
    }
    pub(super) fn texture(&self) -> ResultNode {
        let d = dims(self.size);
        let dimensions = self.mode("noise_dimensions");
        let kind = self.mode("noise_type");
        let normalized = self.flag("normalize");
        let use_uv = !self.linked[0] && !self.p.inputs.contains_key("Vector");
        if self.id == "ShaderNodeTexVoronoi"
            && self.out == 0
            && self.mode("voronoi_dimensions") == "2D"
            && self.mode("feature") == "F1"
            && self.mode("distance") == "EUCLIDEAN"
            && self.fixed(2, 0.)
        {
            // Single-octave planar distance needs neither a second site nor
            // the blue and fourth components of each candidate.
            let norm = if normalized {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.
            };
            return self.raster(|p| {
                let v = if use_uv { p.coord() } else { p.xy(0) };
                let q = v * p.f(1);
                let jitter = p.f(5).clamp(0., 1.);
                let origin = q.floor();
                let mut best = f32::INFINITY;
                for y in -1..=1 {
                    let cy = origin.y + y as f32;
                    let row = hash(cy.to_bits());
                    for x in -1..=1 {
                        let cx = origin.x + x as f32;
                        let h = hash(cx.to_bits() ^ row);
                        let point =
                            Vec2::new(cx, cy) + Vec2::new(random(h), random(h ^ 0x7432)) * jitter;
                        best = best.min(q.distance_squared(point));
                    }
                }
                gray(best.sqrt() * norm)
            });
        }
        self.raster(|p| {
            let uv = p.coord();
            if self.id == "CompositorNodeBokehImage" {
                let v = 2. * uv - 1.;
                let w = TAU / p.f(0).clamp(3., 64.);
                let a = (v.to_angle() - p.f(1) + w * 0.5).rem_euclid(w) - w * 0.5;
                let poly = (w * 0.5).cos() / a.cos();
                let r = poly + (1. - poly) * p.f(2);
                let k =
                    |t: f32| f32::from(v.length() <= r * (1. + p.f(4) * t) && v.length() >= p.f(3));
                return Vec4::new(k(1.), k(0.), k(-1.), k(0.));
            }
            if self.id.starts_with("CompositorNodeGroup:") {
                let film = self.id.ends_with("Film Grain");
                let t = if p.b(if film { 5 } else { 3 }) {
                    self.frame as f32
                } else {
                    0.
                };
                let mut v = (uv * d).extend(t);
                if film {
                    let scale = match self.text(2) {
                        "8 mm Caffenol" | "8 mm Home Movie" => 2.,
                        "Super 8 mm" => 1.8,
                        "16 mm Broadcast" | "16 mm Indie Cinema" => 1.5,
                        "70 mm Cinema" => 0.5,
                        "Custom" => match self.text(3) {
                            "8 mm" => 2.,
                            "16 mm" => 1.5,
                            "70 mm" => 0.5,
                            _ => 1.,
                        },
                        _ => 1.,
                    };
                    let size = scale * (0.5 + p.f(13)).max(0.01) * (0.5 + p.f(9)).max(0.01);
                    v = (v.truncate() / size).extend(t);
                }
                let mut tint = rgb(seed(v.floor())) - 0.5;
                let mut lum = tint.x;
                if film {
                    let soft = noise(v * 0.6, 32) - 0.5;
                    let sharpness = match self.text(2) {
                        "8 mm Caffenol" | "16 mm Indie Cinema" => 1.3,
                        "8 mm Home Movie" | "Super 35 mm" => 0.8,
                        "Custom" => match self.text(4) {
                            "Xpro Sharp" => 1.5,
                            "Cinematic Gritty" => 1.3,
                            "Home Movie" => 0.8,
                            "Pro Photography" => 1.1,
                            "Cinematic Soft" => 0.6,
                            _ => 1.,
                        },
                        _ => 1.,
                    };
                    lum = soft + (lum - soft) * (1. - p.f(7)) * (0.5 + p.f(8)) * sharpness;
                    let bias = (luma(p.c(0)).clamp(0., 1.) - 0.5) * (p.f(12) * 2. - 1.);
                    lum *= 1. + bias;
                    lum *= 1. + p.f(10) * (noise(v * 0.04, 7) - 0.5);
                    tint = Vec3::splat(lum).lerp(tint, p.f(11))
                        * p.f(1)
                        * (p.f(6) / 400.).max(0.).sqrt()
                        * 0.13;
                } else {
                    tint = tint * p.f(2) + lum * p.f(1)
                }
                return (p.v(0) + tint).extend(p.c(0).w);
            }
            let v = if !use_uv { p.v(0) } else { uv.extend(0.) };
            let mut q = if self.inputs.len() > 1 { v * p.f(1) } else { v };
            let (c, t) = match self.id {
                "ShaderNodeTexBrick" => {
                    q = v * p.f(4);
                    let h = p.f(9).max(1e-5);
                    let row = (q.y / h).floor();
                    let active = |k| row % self.number(k).max(1.) == 0.;
                    let w = (p.f(8)
                        * if active("squash_frequency") {
                            self.number("squash")
                        } else {
                            1.
                        })
                    .max(1e-5);
                    if active("offset_frequency") {
                        q.x += w * self.number("offset")
                    }
                    let pos = Vec2::new(q.x.rem_euclid(w), q.y.rem_euclid(h));
                    let dist = pos.min(Vec2::new(w, h) - pos).min_element();
                    let t = 1. - ramp(dist, p.f(5), p.f(5) + p.f(6) * p.f(5));
                    let factor = (random(seed(Vec3::new((q.x / w).floor(), row, 0.))) + p.f(7))
                        .clamp(0., 1.);
                    (p.c(1).lerp(p.c(2), factor).lerp(p.c(3), t), t)
                }
                "ShaderNodeTexChecker" => {
                    let t = (v * p.f(3)).floor().element_sum().rem_euclid(2.);
                    (p.c(1).lerp(p.c(2), t), t)
                }
                "ShaderNodeTexGradient" => {
                    let t = match self.mode("gradient_type") {
                        "QUADRATIC" => v.x.max(0.).powi(2),
                        "EASING" => v.x * v.x * (3. - 2. * v.x),
                        "DIAGONAL" => (v.x + v.y) * 0.5,
                        "RADIAL" => v.y.atan2(v.x) / TAU + 0.5,
                        "SPHERICAL" => 1. - v.length(),
                        "QUADRATIC_SPHERE" => (1. - v.length()).max(0.).powi(2),
                        _ => v.x,
                    }
                    .clamp(0., 1.);
                    (gray(t), t)
                }
                "ShaderNodeTexGabor" => {
                    let three = self.mode("gabor_type") == "3D";
                    let dir = if three {
                        p.v(5).normalize_or_zero()
                    } else {
                        Vec2::from_angle(p.f(4)).extend(0.)
                    };
                    let mut sum = Vec2::ZERO;
                    let z_range = i32::from(three);
                    if !three {
                        q.z = 0.;
                    }
                    let origin = q.floor();
                    let anisotropy = p.f(3).clamp(0., 1.);
                    let frequency = p.f(2) * TAU;
                    for z in -z_range..=z_range {
                        for y in -1..=1 {
                            for x in -1..=1 {
                                let b = origin + Vec3::new(x as f32, y as f32, z as f32);
                                let r = rgb(seed(b));
                                let mut d = q - b - r;
                                let mut random = r - 0.5;
                                if !three {
                                    d.z = 0.;
                                    random.z = 0.;
                                }
                                let axis = random
                                    .normalize_or_zero()
                                    .lerp(dir, anisotropy)
                                    .normalize_or_zero();
                                sum += Vec2::from_angle(d.dot(axis) * frequency)
                                    * (-PI * d.length_squared()).exp();
                            }
                        }
                    }
                    return gray(match self.out {
                        0 => 0.5 + sum.x * 0.5,
                        1 => 0.5 + sum.to_angle() / TAU,
                        _ => sum.length(),
                    });
                }
                "ShaderNodeTexMagic" => {
                    for _ in 0..(self.number("turbulence_depth") as i32).clamp(1, 12) {
                        q = Vec3::new(
                            (q.x + q.y - q.z).sin(),
                            (q.x - q.y + q.z).cos(),
                            (q.x - q.y - q.z).sin(),
                        ) * p.f(2);
                    }
                    let c = (q * 0.5 + 0.5).extend(1.);
                    (c, luma(c))
                }
                "ShaderNodeTexNoise" => {
                    let mut fourth = 0.;
                    match dimensions {
                        "1D" => q = Vec3::X * p.f(6) * p.f(1),
                        "2D" => q.z = 0.,
                        "4D" => fourth = p.f(6) * p.f(1),
                        _ => (),
                    }
                    if p.f(5) != 0. {
                        let amount = p.f(5) * (noise_slice(q, fourth, 17) - 0.5);
                        q.x += amount;
                        if dimensions != "1D" {
                            q.y += amount
                        }
                        if matches!(dimensions, "3D" | "4D") {
                            q.z += amount
                        }
                    }
                    let channel = |key| {
                        let n = fractal(q, fourth, p.f(2), p.f(3), p.f(4), key);
                        let v = match kind {
                            "RIDGED_MULTIFRACTAL" => {
                                ((2. * n - 1.).abs() - p.f(7)).powi(2) * p.f(8)
                            }
                            "MULTIFRACTAL" => n * n,
                            "HYBRID_MULTIFRACTAL" => (n + p.f(7)) * n * p.f(8),
                            "HETERO_TERRAIN" => n * (1. + p.f(7)),
                            _ => n,
                        };
                        if normalized { v } else { v * 2. - 1. }
                    };
                    let r = channel(0);
                    return if self.out == 0 {
                        gray(r)
                    } else {
                        Vec4::new(r, channel(31), channel(79), 1.)
                    };
                }
                "ShaderNodeTexVoronoi" => return self.voronoi(p, v),
                "ShaderNodeTexWave" => {
                    let ring = self.mode("wave_type") == "RINGS";
                    let axis = self.mode(if ring {
                        "rings_direction"
                    } else {
                        "bands_direction"
                    });
                    let i = match axis {
                        "X" => 0,
                        "Y" => 1,
                        "Z" => 2,
                        _ => 3,
                    };
                    let x = if ring {
                        if i < 3 {
                            q[i] = 0.
                        }
                        q.length()
                    } else if i < 3 {
                        q[i]
                    } else {
                        q.element_sum() / 3.
                    };
                    let mut phase = x * 20. + p.f(6);
                    if p.f(2) != 0. {
                        phase += p.f(2) * (fractal(v * p.f(4), 0., p.f(3), p.f(5), 2., 0) * 2. - 1.)
                    }
                    let f = (phase / TAU).rem_euclid(1.);
                    let t = match self.mode("wave_profile") {
                        "SAW" => f,
                        "TRI" => 1. - (f * 2. - 1.).abs(),
                        _ => 0.5 - 0.5 * phase.cos(),
                    };
                    (gray(t), t)
                }
                "ShaderNodeTexWhiteNoise" => {
                    let q = match dimensions {
                        "1D" => Vec3::X * p.f(1),
                        "2D" => v.truncate().extend(0.),

                        _ => v,
                    };
                    let c = rgb(seed(q)
                        ^ if dimensions == "4D" {
                            hash(p.f(1).to_bits())
                        } else {
                            0
                        });
                    return if self.out == 0 {
                        gray(c.x)
                    } else {
                        c.extend(1.)
                    };
                }
                _ => unreachable!(),
            };
            if self.out == 0 { c } else { gray(t) }
        })
    }
}
