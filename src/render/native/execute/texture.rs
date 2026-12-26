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
    plane(Vec3::ZERO) * (1. - f.z) + plane(Vec3::Z) * f.z
}
fn fractal(mut p: Vec3, detail: f32, rough: f32, lacunarity: f32, key: u32) -> f32 {
    let (mut sum, mut total, mut w) = (0., 0., 1.);
    for i in 0..=(detail.ceil() as usize).min(15) {
        let s = w * (detail + 1. - i as f32).clamp(0., 1.);
        sum += noise(p, key) * s;
        total += s;
        w *= rough;
        p *= lacunarity;
    }
    div(sum, total)
}
impl Args<'_> {
    fn voronoi(&self, p: Pixel, mut pos: Vec3) -> Vec4 {
        let mode = self.mode("voronoi_dimensions");
        let feature = self.mode("feature");
        let mut scale = p.f(1);
        let mut val = Vec4::ZERO;
        let mut total = 0.;
        let mut weight = 1.;
        for _ in 0..=(p.f(2) as usize).min(10) {
            let mut q = pos * scale;
            if mode == "1D" {
                q = Vec3::X * p.f(6) * scale
            } else if mode == "2D" {
                q.z = 0.
            } else if mode == "4D" {
                q.z += p.f(6) * scale
            }
            let b = q.floor();
            let mut best = f32::INFINITY;
            let mut next = best;
            let mut point = Vec3::ZERO;
            let mut second = point;
            let mut tint = point;
            let mut tint2 = point;
            let z = i32::from(matches!(mode, "3D" | "4D"));
            let y = i32::from(mode != "1D");
            for k in -z..=z {
                for j in -y..=y {
                    for i in -1..=1 {
                        let base = b + Vec3::new(i as f32, j as f32, k as f32);
                        let color = rgb(seed(base));
                        let site = base + color * p.f(5) * Vec3::new(1., y as f32, z as f32);
                        let d = (q - site).abs();
                        let dist = match self.mode("distance") {
                            "MANHATTAN" => d.element_sum(),
                            "CHEBYCHEV" => d.max_element(),
                            "MINKOWSKI" => {
                                let e = p.f(8).max(0.01);
                                d.powf(e).element_sum().powf(1. / e)
                            }
                            _ => d.length(),
                        };
                        if dist < best {
                            next = best;
                            second = point;
                            tint2 = tint;
                            best = dist;
                            point = site;
                            tint = color;
                        } else if dist < next {
                            next = dist;
                            second = site;
                            tint2 = color;
                        }
                    }
                }
            }
            let radius = point.distance(second) * 0.5;
            match feature {
                "F2" => {
                    point = second;
                    best = next;
                    tint = tint2;
                }
                "DISTANCE_TO_EDGE" => best = div(next * next - best * best, 4. * radius),
                "N_SPHERE_RADIUS" => best = radius,
                "SMOOTH_F1" => {
                    let t = ramp(next - best, p.f(7), 0.) * 0.5;
                    best -= p.f(7) * t * t;
                    tint = tint.lerp(tint2, t);
                    point = point.lerp(second, t)
                }
                _ => (),
            }
            val += weight
                * match self.out {
                    1 => tint.extend(1.),
                    2 => (point * div(1., scale)).extend(1.),
                    3 => gray(point.z),
                    4 => gray(radius),
                    _ => gray(best),
                };
            total += weight;
            weight *= p.f(3);
            scale *= p.f(4);
            pos += Vec3::splat(1.);
        }
        let v = val / total.max(1e-6);
        if self.flag("normalize") && self.out == 0 {
            gray(v.x / std::f32::consts::SQRT_2)
        } else {
            v
        }
    }
    pub(super) fn texture(&self) -> ResultNode {
        let d = dims(self.size);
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
                    let scale = match self.text(2).split_whitespace().next() {
                        Some("8") => 2.,
                        Some("16") => 1.5,
                        Some("70") => 0.5,
                        _ => 1.,
                    };
                    v /= scale * (0.5 + p.f(13)).max(0.01);
                }
                let mut tint = rgb(seed(v.floor())) - 0.5;
                let mut lum = tint.x;
                if film {
                    let soft = noise(v * 0.6, 32) - 0.5;
                    lum += (soft - lum) * p.f(7);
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
            let v = if self.linked[0] || self.p.inputs.contains_key("Vector") {
                p.v(0)
            } else {
                uv.extend(0.)
            };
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
                    let dir = if self.mode("gabor_type") == "3D" {
                        p.v(5).normalize_or_zero()
                    } else {
                        Vec2::from_angle(p.f(4)).extend(0.)
                    };
                    let mut sum = Vec2::ZERO;
                    for y in -1..=1 {
                        for x in -1..=1 {
                            let b = q.floor() + Vec3::new(x as f32, y as f32, 0.);
                            let r = rgb(seed(b));
                            let d = q - b - r;
                            let axis = (r - 0.5).normalize_or_zero().lerp(dir, p.f(3));
                            sum += Vec2::from_angle(d.dot(axis) * p.f(2) * TAU)
                                * (-PI * d.length_squared()).exp();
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
                    match self.mode("noise_dimensions") {
                        "1D" => q = Vec3::X * p.f(6) * p.f(1),
                        "2D" => q.z = 0.,
                        "4D" => q.z += p.f(6) * p.f(1),
                        _ => (),
                    }
                    if p.f(5) != 0. {
                        q += p.f(5) * (noise(q, 17) - 0.5)
                    }
                    let c = Vec3::from([0, 31, 79].map(|key| {
                        let n = fractal(q, p.f(2), p.f(3), p.f(4), key);
                        let v = match self.mode("noise_type") {
                            "RIDGED_MULTIFRACTAL" => {
                                ((2. * n - 1.).abs() - p.f(7)).powi(2) * p.f(8)
                            }
                            "MULTIFRACTAL" => n * n,
                            "HYBRID_MULTIFRACTAL" => (n + p.f(7)) * n * p.f(8),
                            "HETERO_TERRAIN" => n * (1. + p.f(7)),
                            _ => n,
                        };
                        if self.flag("normalize") {
                            v
                        } else {
                            v * 2. - 1.
                        }
                    }));
                    return if self.out == 0 {
                        gray(c.x)
                    } else {
                        c.extend(1.)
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
                        phase += p.f(2) * (fractal(v * p.f(4), p.f(3), p.f(5), 2., 0) * 2. - 1.)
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
                    let q = match self.mode("noise_dimensions") {
                        "1D" => Vec3::X * p.f(1),
                        "2D" => v.truncate().extend(0.),
                        "4D" => v + Vec3::Z * p.f(1),
                        _ => v,
                    };
                    let c = rgb(seed(q));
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
