use super::*;
use rayon::prelude::*;

// For a constant classic radius, slide two vertical sums down each column.
// The prefix sums of those columns give all four quadrants in constant time.
// Each worker only needs scratch storage proportional to one scanline.
fn classic(src: &Image, r: usize, stop: &AtomicBool) -> Result<Image, String> {
    if r == 0 {
        return Ok(src.clone());
    }
    let (w, h) = src.dimensions();
    let mut result = image::Rgba32FImage::new(w, h);
    let w = w as usize;
    let rows = 32usize.max(r);
    let span = r + 1;
    let norm = 1. / (span * span) as f64;
    let read = |x: usize, y: i32| {
        let c = at(src, x as i32, y).as_dvec4();
        [c.x, c.y, c.z, c.w, c.truncate().length_squared()]
    };
    result
        .par_chunks_mut(w * 4 * rows)
        .enumerate()
        .try_for_each(|(block, part)| {
            let start = (block * rows) as i32;
            let mut cols = vec![[[0f64; 5]; 2]; w];
            let mut prefix = vec![[[0f64; 5]; 2]; w + 2 * r + 1];
            for i in 0..span {
                check(stop)?;
                for (x, col) in cols.iter_mut().enumerate() {
                    for (j, acc) in col.iter_mut().enumerate() {
                        let v = read(x, start + i as i32 - (1 - j as i32) * r as i32);
                        for k in 0..5 {
                            acc[k] += v[k];
                        }
                    }
                }
            }
            for (row, line) in part.chunks_mut(w * 4).enumerate() {
                check(stop)?;
                if row != 0 {
                    let y = start + row as i32;
                    for (x, col) in cols.iter_mut().enumerate() {
                        for (j, acc) in col.iter_mut().enumerate() {
                            let end = y + j as i32 * r as i32;
                            let a = read(x, end);
                            let b = read(x, end - span as i32);
                            for k in 0..5 {
                                acc[k] += a[k] - b[k];
                            }
                        }
                    }
                }
                for x in 0..w + 2 * r {
                    let c = cols[x.saturating_sub(r).min(w - 1)];
                    let prev = prefix[x];
                    prefix[x + 1] =
                        std::array::from_fn(|j| std::array::from_fn(|k| prev[j][k] + c[j][k]));
                }
                for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let mut best = f64::INFINITY;
                    for i in [x, x + r] {
                        for j in 0..2 {
                            let avg = |k: usize| (prefix[i + span][j][k] - prefix[i][j][k]) * norm;
                            let mean = glam::DVec4::new(avg(0), avg(1), avg(2), avg(3));
                            let variance = avg(4) - mean.truncate().length_squared();
                            if variance < best {
                                *pixel = mean.as_vec4().to_array();
                                best = variance;
                            }
                        }
                    }
                }
            }
            Ok::<_, String>(())
        })?;
    Ok(Arc::new(result))
}

fn at(img: &Image, x: i32, y: i32) -> Vec4 {
    get(
        img,
        x.clamp(0, img.width() as i32 - 1) as u32,
        y.clamp(0, img.height() as i32 - 1) as u32,
    )
}
#[test]
fn rolling_quadrants_match_direct_sampling() {
    let stop = false.into();
    let source = process([17, 71], &stop, |x, y| {
        let k = x + y * 17;
        Vec4::new(
            math::random(k),
            math::random(k + 5000),
            math::random(k + 8000),
            1.,
        )
    })
    .unwrap();
    for r in [1, 3, 6] {
        let fast = classic(&source, r, &stop).unwrap();
        for (x, y, v) in fast.enumerate_pixels() {
            let expected = kuwahara(&source, x as i32, y as i32, r as i32, 0., 0.);
            assert!(Vec4::from(v.0).abs_diff_eq(expected, 1e-5), "{x} {y} {r}");
        }
    }
}
fn kernel(img: &Image, x: i32, y: i32, kind: &str) -> Vec4 {
    let a = at(img, x, y);
    let b = at(img, x - 1, y);
    let c = at(img, x + 1, y);
    let d = at(img, x, y - 1);
    let e = at(img, x, y + 1);
    let f = at(img, x - 1, y - 1);
    let g = at(img, x + 1, y - 1);
    let h = at(img, x - 1, y + 1);
    let i = at(img, x + 1, y + 1);
    let sides = b + c + d + e;
    let corners = f + g + h + i;
    let value = match kind {
        "Box Sharpen" => 9. * a - sides - corners,
        "Diamond Sharpen" => 5. * a - sides,
        "Laplace" => a - (sides + corners) * 0.125,
        "Shadow" => a + (c + g + i) - (b + f + h),
        "Sobel" | "Prewitt" | "Kirsch" => {
            let k = if kind == "Sobel" { 2. } else { 1. };
            let dx = k * (c - b) + g + i - f - h;
            let dy = k * (e - d) + h + i - f - g;
            if kind == "Kirsch" {
                dx.abs().max(dy.abs())
            } else {
                (dx * dx + dy * dy).map(f32::sqrt)
            }
        }
        _ => (4. * a + 2. * sides + corners) / 16.,
    };
    value.truncate().extend(a.w)
}
fn kuwahara(img: &Image, x: i32, y: i32, r: i32, anisotropy: f32, sharp: f32) -> Vec4 {
    if r == 0 {
        return at(img, x, y);
    }
    let mut best = f32::INFINITY;
    let mut result = Vec4::ZERO;
    let mut sum = 0.;
    let dx = luma(at(img, x + 1, y) - at(img, x - 1, y));
    let dy = luma(at(img, x, y + 1) - at(img, x, y - 1));
    let sx = (1. + anisotropy * dy.abs()) / (1. + anisotropy * dx.abs());
    let rx = ((r as f32 * sx) as i32).clamp(1, 128);
    let ry = ((r as f32 / sx) as i32).clamp(1, 128);
    for (u, v) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
        let (mut total, mut sq, mut n) = (Vec4::ZERO, 0., 0.);
        for j in (0..=ry).step_by((ry / 8).max(1) as usize) {
            for i in (0..=rx).step_by((rx / 8).max(1) as usize) {
                let a = at(img, x + u * i, y + v * j);
                total += a;
                sq += a.truncate().length_squared();
                n += 1.;
            }
        }
        let mean = total / n;
        let var = (sq / n - mean.truncate().length_squared()).max(0.);
        if anisotropy > 0. {
            let weight = 1. / (1. + (var * 100.).powf(sharp.max(0.1)));
            result += weight * mean;
            sum += weight;
        } else if var < best {
            best = var;
            result = mean;
            sum = 1.;
        }
    }
    result / sum.max(1e-8)
}
fn convolve(
    img: &Image,
    k: &Image,
    scalar: bool,
    normalize: bool,
    stop: &AtomicBool,
) -> Result<Image, String> {
    let (w, h) = (k.width() as i32, k.height() as i32);
    if w * h > 65536 {
        return Err("Convolution kernel exceeds 65,536 samples".into());
    }
    let weights = k
        .enumerate_pixels()
        .filter_map(|(x, y, p)| {
            let v = Vec4::from(p.0);
            let weight = if scalar { Vec4::splat(luma(v)) } else { v };
            (weight != Vec4::ZERO).then_some((x as i32 - w / 2, y as i32 - h / 2, weight))
        })
        .collect::<Vec<_>>();
    let s = weights.iter().map(|(_, _, v)| *v).sum::<Vec4>();
    let norm = if normalize {
        s.map(|x| if x.abs() < 1e-8 { 1. } else { 1. / x })
    } else {
        Vec4::ONE
    };
    if let [(0, 0, v)] = weights.as_slice()
        && (*v * norm).abs_diff_eq(Vec4::ONE, f32::EPSILON)
    {
        return Ok(img.clone());
    }
    process([img.width(), img.height()], stop, |x, y| {
        weights
            .iter()
            .map(|&(i, j, v)| at(img, x as i32 - i, y as i32 - j) * v)
            .sum::<Vec4>()
            * norm
    })
}
impl Args<'_> {
    fn glare(&self, src: &Image) -> ResultNode {
        let p = self.first();
        let bright = self
            .cache
            .image
            .get_or_init(|| {
                process(self.size, self.stop, |x, y| {
                    let p = self.pixel(x, y);
                    let a = p.c(0);
                    let y = luma(a);
                    let threshold = p.f(3);
                    let soft = p.f(4).max(0.);
                    let mut k = ramp(y, threshold - soft, threshold + soft);
                    if p.b(5) && y > p.f(6) {
                        k *= div(p.f(6), y)
                    }
                    (a.truncate() * k).extend(a.w)
                })
            })
            .clone()?;
        if self.out == 2 {
            return Ok(Signal::Image(bright));
        }
        let d = dims(self.size);
        let radius = (p.f(10) * d.min_element() * 0.1).clamp(1., 1024.);
        let glow = self
            .cache
            .glow
            .get_or_init(|| {
                Ok(match self.text(1) {
                    "Kernel" => {
                        let slot = if self.text(19) == "Color" { 21 } else { 20 };
                        let k = self.image_or_pixel(slot)?;
                        convolve(&bright, &k, slot == 20, true, self.stop)?
                    }
                    "Streaks" | "Simple Star" | "Sun Beams" | "Ghosts" => {
                        let n = if self.text(1) == "Simple Star" {
                            4
                        } else if self.text(1) == "Streaks" {
                            (p.f(11) as i32).clamp(1, 16)
                        } else {
                            1
                        };
                        let angle = if self.text(1) == "Simple Star" && p.b(16) {
                            PI / 4.
                        } else {
                            p.f(12)
                        };
                        let quality = match self.text(2) {
                            "High" => 8,
                            "Low" => 2,
                            _ => 4,
                        };
                        let samples = (p.f(13) as i32).clamp(1, 12) * quality;
                        let dirs = (0..n)
                            .map(|i| Vec2::from_angle(angle + TAU * i as f32 / n as f32))
                            .collect::<Vec<_>>();
                        let (fade, modulation, sun, jitter, spread) =
                            (p.f(14).clamp(0., 1.), p.f(15), p.xy(17), p.f(18), p.f(10));
                        let sun = Vec2::new(sun.x, 1. - sun.y) * d;
                        let kind = self.text(1);
                        let mut total = 0f32;
                        let taps = dirs
                            .iter()
                            .flat_map(|dir| {
                                let mut weight = 1f32;
                                (0..samples)
                                    .map(|i| {
                                        let t = i as f32 / samples as f32;
                                        let tap = (*dir * t * radius * 4., t, weight);
                                        total += weight;
                                        weight *= fade;
                                        tap
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .collect::<Vec<_>>();
                        if matches!(kind, "Streaks" | "Simple Star") {
                            // Bilinear sampling at a fixed displacement is a four-point
                            // kernel. Combine duplicate taps once, before visiting pixels.
                            let mut kernel = BTreeMap::new();
                            for (delta, t, w) in taps {
                                let [x, y] = delta.floor().as_ivec2().to_array();
                                let f = delta - delta.floor();
                                let tint = t * modulation;
                                let color = Vec4::new(1. + tint, 1., 1. - tint, 1.) * (w / total);
                                for (i, u) in [(x, 1. - f.x), (x + 1, f.x)] {
                                    for (j, v) in [(y, 1. - f.y), (y + 1, f.y)] {
                                        *kernel.entry((i, j)).or_insert(Vec4::ZERO) +=
                                            color * (u * v);
                                    }
                                }
                            }
                            let kernel = kernel
                                .into_iter()
                                .filter(|(_, w)| *w != Vec4::ZERO)
                                .collect::<Vec<_>>();
                            process(self.size, self.stop, |x, y| {
                                kernel
                                    .iter()
                                    .filter_map(|&((i, j), w)| {
                                        bright
                                            .get_pixel_checked(
                                                x.wrapping_add_signed(i),
                                                y.wrapping_add_signed(j),
                                            )
                                            .map(|v| Vec4::from(v.0) * w)
                                    })
                                    .sum()
                            })?
                        } else {
                            process(self.size, self.stop, |x, y| {
                                let xy = Vec2::new(x as f32, y as f32);
                                let mut sum = Vec4::ZERO;
                                for &(delta, t, w) in &taps {
                                    let q = match kind {
                                        "Ghosts" => d * 0.5 - (xy - d * 0.5) * (0.4 + t * 1.6),
                                        "Sun Beams" => {
                                            let offset = if jitter == 0. {
                                                0.
                                            } else {
                                                (math::random(x + y * self.size[0]) - 0.5) * jitter
                                                    / samples as f32
                                            };
                                            xy.lerp(sun, (t + offset) * spread)
                                        }
                                        _ => xy + delta,
                                    };
                                    let mut a = sample(&bright, q);
                                    let tint = t * modulation;
                                    a.x *= 1. + tint;
                                    a.z *= 1. - tint;
                                    sum += a * w;
                                }
                                sum / total.max(1e-6)
                            })?
                        }
                    }
                    _ => blur(
                        &bright,
                        if self.text(1) == "Fog Glow" {
                            radius * 0.5
                        } else {
                            radius
                        },
                        self.stop,
                    )?,
                })
            })
            .clone()?;
        process(self.size, self.stop, |x, y| {
            let p = self.pixel(x, y);
            let a = get(src, x, y);
            let b = get(&glow, x, y);
            let v = Vec3::splat(luma(b)).lerp(b.truncate(), p.f(8)) * p.v(9) * p.f(7);
            (if self.out == 1 { v } else { a.truncate() + v }).extend(a.w)
        })
        .map(Signal::Image)
    }
    fn image_or_pixel(&self, i: usize) -> Result<Image, String> {
        self.inputs[i].image([1, 1], self.stop)
    }
    fn stats(&self, src: &Image) -> ResultNode {
        let normalize = self.id == "CompositorNodeNormalize";
        let mode = if normalize { "Luminance" } else { self.text(1) };
        let [mean, std, min, max] = self
            .cache
            .levels
            .get_or_init(|| {
                let weights = match mode {
                    "Red" => Vec3::X,
                    "Green" => Vec3::Y,
                    "Blue" => Vec3::Z,
                    "Combined" => Vec3::splat(1. / 3.),
                    _ => Vec3::new(0.2126, 0.7152, 0.0722),
                };
                // Fixed blocks preserve reduction order across thread counts.
                let partials = src
                    .as_raw()
                    .par_chunks(4096 * 4)
                    .map(|block| {
                        check(self.stop)?;
                        let (mut min, mut max, mut sum, mut sq) =
                            (f32::INFINITY, f32::NEG_INFINITY, 0f64, 0f64);
                        for p in block.as_chunks::<4>().0 {
                            let v = Vec3::from_slice(p).dot(weights);
                            min = min.min(v);
                            max = max.max(v);
                            if !normalize {
                                sum += v as f64;
                                sq += (v as f64).powi(2);
                            }
                        }
                        Ok::<_, String>((min, max, sum, sq))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let (min, max, sum, sq) = partials.into_iter().fold(
                    (f32::INFINITY, f32::NEG_INFINITY, 0., 0.),
                    |(lo, hi, sum, sq), (a, b, c, d)| (lo.min(a), hi.max(b), sum + c, sq + d),
                );
                let n = (src.width() * src.height()) as f64;
                let mean = sum / n;
                Ok([
                    mean as f32,
                    (sq / n - mean * mean).max(0.).sqrt() as f32,
                    min,
                    max,
                ])
            })
            .clone()?;
        if normalize {
            let k = div(1., max - min);
            return process(self.size, self.stop, |x, y| {
                gray((luma(get(src, x, y)) - min) * k)
            })
            .map(Signal::Image);
        }
        Ok(num([mean, std, min, max][self.out]))
    }
    fn bilateral(&self, src: &Image) -> ResultNode {
        let denoise = self.id == "CompositorNodeDenoise";
        let fixed_radius = if denoise {
            Some(match self.text(5) {
                "High" => 3,
                "Fast" => 1,
                _ => 2,
            })
        } else {
            self.uniform(2).then(|| self.first().int(2).clamp(0, 24))
        };
        let mut guides = Vec::new();
        for i in 1..=if denoise { 2 } else { 1 } {
            if self.uniform(i) {
                continue;
            }
            // Align each guide once. Keep high-contrast normal and albedo edges
            // when averaging noisy passes in Accurate mode.
            let img = if self.inputs[i].size() == Some(self.size) {
                self.image(i)?
            } else {
                process(self.size, self.stop, |x, y| self.pixel(x, y).c(i))?
            };
            let img = if denoise && self.text(4) != "None" {
                let accurate = self.text(4) == "Accurate";
                process(self.size, self.stop, |x, y| {
                    let center = get(&img, x, y);
                    let mut sum = Vec4::ZERO;
                    let mut weight = 0.;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let b = at(&img, x as i32 + dx, y as i32 + dy);
                            let w = if accurate {
                                (-8. * (b - center).truncate().length_squared()).exp()
                            } else {
                                1.
                            };
                            sum += b * w;
                            weight += w;
                        }
                    }
                    sum / weight
                })?
            } else {
                img
            };
            guides.push(img);
        }
        let use_color = !self.linked[1];
        process(self.size, self.stop, |x, y| {
            let a = get(src, x, y);
            let p = self.pixel(x, y);
            let r = fixed_radius.unwrap_or_else(|| p.int(2).clamp(0, 24));
            if r == 0 {
                return a;
            }
            let sigma = if denoise { 0.25 } else { p.f(3).max(1e-6) };
            let range = if denoise && p.b(3) {
                luma(a).max(1.)
            } else {
                1.
            };
            let inv_range = 1. / (range * range);
            let inv_sigma = 1. / (sigma * sigma);
            let spatial = 1. / (r * r) as f32;
            let mut sum = Vec4::ZERO;
            let mut weight = 0.;
            for j in -r..=r {
                for i in -r..=r {
                    let (u, v) = (x as i32 + i, y as i32 + j);
                    let b = at(src, u, v);
                    let delta = a - b;
                    let mut dist = if use_color {
                        delta.truncate().length_squared()
                    } else {
                        0.
                    };
                    if denoise {
                        dist += delta.length_squared() * 0.25;
                    }
                    dist *= inv_range;
                    for guide in &guides {
                        dist += (get(guide, x, y) - at(guide, u, v))
                            .truncate()
                            .length_squared();
                    }
                    let w = (-dist * inv_sigma - (i * i + j * j) as f32 * spatial).exp();
                    sum += b * w;
                    weight += w;
                }
            }
            sum / weight
        })
        .map(Signal::Image)
    }
    fn lens_blur(&self, src: &Image) -> ResultNode {
        let defocus = self.id == "CompositorNodeDefocus";
        let d = dims(self.size);
        let pad = if !defocus && self.first().b(4) {
            self.max_radius(2, 1)?.x
        } else {
            0.
        };
        let size = checked(d + 2. * pad)?;
        let blades = match self.mode("bokeh") {
            "TRIANGLE" => 3.,
            "SQUARE" => 4.,
            "PENTAGON" => 5.,
            "HEXAGON" => 6.,
            "HEPTAGON" => 7.,
            "OCTAGON" => 8.,
            _ => 0.,
        };
        let angle = self.number("angle");
        let (scale, limit, f_stop, zbuffer) = (
            self.number("z_scale"),
            self.number("blur_max"),
            self.number("f_stop").max(0.01),
            self.flag("use_zbuffer"),
        );
        // The same disk sequence is used at every pixel, including varying defocus.
        let disk: [Vec2; 128] = std::array::from_fn(|i| {
            let theta = i as f32 * 2.3999631;
            let aperture = if blades == 0. {
                1.
            } else {
                let half = PI / blades;
                half.cos() / ((theta + angle + half).rem_euclid(2. * half) - half).cos()
            };
            Vec2::from_angle(theta) * aperture * (i as f32).sqrt()
        });
        process(size, self.stop, |x, y| {
            let xy = Vec2::new(x as f32, y as f32) - pad;
            let p = self.pixel(xy.x as u32, xy.y as u32);
            let a = sample(src, xy);
            let r = if defocus {
                let z = p.f(1) * scale;
                (if zbuffer {
                    (div(1., z) - 0.1).abs() * d.x / f_stop
                } else {
                    z
                })
                .min(limit)
            } else {
                p.f(2)
            };
            if r < 0.5 {
                return a;
            }
            let n = (r * r * PI).clamp(8., 128.) as usize;
            let inv = 1. / (n as f32).sqrt();
            let mut sum = Vec4::ZERO;
            let mut w = Vec4::ZERO;
            for tap in &disk[..n] {
                let v = *tap * inv;
                let k = if defocus {
                    Vec4::ONE
                } else {
                    self.inputs[1].pixel(v * 0.5 + 0.5)
                };
                let q = xy + r * v;
                sum += sample(
                    src,
                    if pad == 0. {
                        q.clamp(Vec2::ZERO, d - 1.)
                    } else {
                        q
                    },
                ) * k;
                w += k;
            }
            let filtered = Vec4::select(
                w.cmpgt(Vec4::splat(1e-6)),
                sum / w.max(Vec4::splat(1e-6)),
                a,
            );
            a.lerp(filtered, if defocus { 1. } else { p.f(3) })
        })
        .map(Signal::Image)
    }
    fn max_radius(&self, index: usize, components: usize) -> Result<Vec2, String> {
        let read = |p: Pixel<'_>| {
            if components == 1 {
                Vec2::splat(p.f(index).ceil())
            } else {
                p.xy(index).round()
            }
        };
        let mut radius = Vec2::ZERO.max(read(self.first()));
        if !self.uniform(index) {
            for y in 0..self.size[1] {
                check(self.stop)?;
                for x in 0..self.size[0] {
                    radius = radius.max(read(self.pixel(x, y)));
                }
            }
        }
        Ok(radius)
    }
    fn blur_image(&self, src: &Image) -> ResultNode {
        let p = self.first();
        let r = self.max_radius(1, 2)?.min(Vec2::splat(2048.));
        if r == Vec2::ZERO {
            return Ok(Signal::Image(src.clone()));
        }
        let extend = p.b(3);
        let ext = if extend { r } else { Vec2::ZERO };
        let size = checked(dims(self.size) + 2. * ext)?;
        let kind = self.text(2);
        let weight = |t: f32| match kind {
            "Flat" => 1.,
            "Tent" => 1. - t,
            "Quadratic" => (1. - t).powi(2),
            "Cubic" => (1. - t).powi(3),
            "Catrom" | "Mitch" => 1. - t * t * (3. - 2. * t),
            _ => (-4.5 * t * t).exp(),
        };
        let separable = p.b(4);
        if !self.uniform(1) || !separable {
            // With a varying radius each output pixel has its own support.
            // Nonseparable filters use an elliptical footprint.
            return process(size, self.stop, |x, y| {
                let x = x as i32 - ext.x as i32;
                let y = y as i32 - ext.y as i32;
                let radius = self
                    .pixel(x.max(0) as u32, y.max(0) as u32)
                    .xy(1)
                    .round()
                    .clamp(Vec2::ZERO, r);
                let [rx, ry] = radius.as_ivec2().to_array();
                let mut sum = Vec4::ZERO;
                let mut total = 0.;
                for j in -ry..=ry {
                    let v = j.abs() as f32 / (ry + 1) as f32;
                    for i in -rx..=rx {
                        let u = i.abs() as f32 / (rx + 1) as f32;
                        let w = if separable {
                            weight(u) * weight(v)
                        } else {
                            let len = (u * u + v * v).sqrt();
                            if len > 1. {
                                continue;
                            }
                            weight(len)
                        };
                        total += w;
                        if extend
                            && (x + i < 0
                                || y + j < 0
                                || x + i >= src.width() as i32
                                || y + j >= src.height() as i32)
                        {
                            continue;
                        }
                        sum += at(src, x + i, y + j) * w;
                    }
                }
                sum / total.max(1e-8)
            })
            .map(Signal::Image);
        }
        if r.x == r.y && ext == Vec2::ZERO && matches!(self.text(2), "Gaussian" | "Fast Gaussian") {
            return blur(src, r.x, self.stop).map(Signal::Image);
        }
        let mut img = src.clone();
        for axis in 0..2 {
            let n = r[axis] as i32;
            if n == 0 {
                continue;
            }
            let weights = (-n..=n)
                .map(|i| {
                    let t = i.abs() as f32 / (n + 1) as f32;
                    weight(t)
                })
                .collect::<Vec<_>>();
            let total = weights.iter().sum::<f32>();
            let wh = if axis == 0 {
                [size[0], self.size[1]]
            } else {
                size
            };
            img = process(wh, self.stop, |x, y| {
                let mut sum = Vec4::ZERO;
                for (i, &w) in (-n..=n).zip(&weights) {
                    let mut q = [x as i32, y as i32];
                    q[axis] += i - ext[axis] as i32;
                    if extend && (q[axis] < 0 || q[axis] >= self.size[axis] as i32) {
                        continue;
                    }
                    sum += at(&img, q[0], q[1]) * w;
                }
                sum / total
            })?;
        }
        Ok(Signal::Image(img))
    }
    pub(super) fn filter(&self) -> ResultNode {
        let src = self.image(0)?;
        let p = self.first();
        // Uniform neutral kernels need no new buffer or neighborhood reads.
        let bypass = match self.id {
            "CompositorNodeVecBlur" => {
                self.fixed(4, 0.) || (self.uniform(1) && p.c(1) == Vec4::ZERO)
            }
            "CompositorNodeDBlur" => {
                self.fixed(1, 1.) || (self.fixed(3, 0.) && self.fixed(4, 1.) && self.fixed(5, 0.))
            }
            "CompositorNodeBokehBlur" => self.fixed(2, 0.) || (self.fixed(3, 0.) && !p.b(4)),
            "CompositorNodeBilateralblur" => self.fixed(2, 0.),
            "CompositorNodeKuwahara" | "CompositorNodeFilter" | "CompositorNodeDespeckle" => {
                self.fixed(1, 0.)
            }
            "CompositorNodePixelate" => self.fixed(1, 1.),
            "CompositorNodeGroup:Unsharp Mask" => self.fixed(1, 0.) || self.fixed(2, 0.),
            "CompositorNodeGroup:Tune Image" => (1..=5).all(|i| self.fixed(i, 0.)),
            "CompositorNodeGlare" | "CompositorNodeGroup:Bloom" => {
                self.out == 0 && self.fixed(7, 0.)
            }
            _ => false,
        };
        if bypass {
            return Ok(Signal::Image(src));
        }
        let mut soft = None;
        match self.id {
            "CompositorNodeKuwahara"
                if self.text(2) == "Classic" && self.inputs[1].size().is_none() =>
            {
                return classic(&src, (p.f(1) as usize).min(128), self.stop).map(Signal::Image);
            }
            "CompositorNodeLevels" | "CompositorNodeNormalize" => return self.stats(&src),
            "CompositorNodeBlur" => return self.blur_image(&src),
            "CompositorNodeDenoise" | "CompositorNodeBilateralblur" => return self.bilateral(&src),
            "CompositorNodeDefocus" | "CompositorNodeBokehBlur" => return self.lens_blur(&src),
            "CompositorNodeGlare" | "CompositorNodeGroup:Bloom" => return self.glare(&src),
            "CompositorNodeConvolve" => {
                let i = if self.text(1) == "Float" { 2 } else { 3 };
                return convolve(&src, &self.image_or_pixel(i)?, i == 2, p.b(4), self.stop)
                    .map(Signal::Image);
            }
            "CompositorNodeGroup:Unsharp Mask" | "CompositorNodeGroup:Tune Image" => {
                soft = Some(blur(
                    &src,
                    if self.id.ends_with("Tune Image") {
                        3.
                    } else {
                        p.f(1).clamp(0., 2048.)
                    },
                    self.stop,
                )?)
            }
            _ => (),
        }
        let d = dims(self.size);
        process(self.size, self.stop, |x, y| {
            let p = self.pixel(x, y);
            let a = get(&src, x, y);
            let xy = Vec2::new(x as f32, y as f32);
            let (x, y) = (x as i32, y as i32);
            match self.id {
                "CompositorNodePixelate" => {
                    let n = (p.f(1) as i32).clamp(1, 8192);
                    at(&src, x / n * n + n / 2, y / n * n + n / 2)
                }
                "CompositorNodeFilter" => a.lerp(kernel(&src, x, y, self.text(2)), p.f(1)),
                "CompositorNodeKuwahara" => kuwahara(
                    &src,
                    x,
                    y,
                    (p.f(1) as i32).clamp(0, 128),
                    if self.text(2) == "Anisotropic" {
                        p.f(5).max(0.)
                    } else {
                        0.
                    },
                    p.f(4),
                ),
                "CompositorNodeAntiAliasing" => {
                    let b = kernel(&src, x, y, "Soften");
                    let delta = (luma(a) - luma(b)).abs();
                    a.lerp(
                        b,
                        ramp(delta, p.f(1) * 0.25, p.f(1) * p.f(2)) * (1. - p.f(3) * 0.5),
                    )
                }
                "CompositorNodeDespeckle" => {
                    let mut sum = Vec4::ZERO;
                    let mut n = 0.;
                    for j in -1..=1 {
                        for i in -1..=1 {
                            let b = at(&src, x + i, y + j);
                            if (b - a).truncate().abs().max_element() > p.f(2) {
                                sum += b;
                                n += 1.;
                            }
                        }
                    }
                    if n > 0. && n >= p.f(3) * 8. {
                        a.lerp(sum / n, p.f(1))
                    } else {
                        a
                    }
                }
                "CompositorNodeDBlur" | "CompositorNodeVecBlur" => {
                    let directional = self.id == "CompositorNodeDBlur";
                    let n = (p.f(if directional { 1 } else { 3 }) as usize).clamp(1, 256);
                    let mut sum = Vec4::ZERO;
                    let mut weight = 0.;
                    for i in 0..n {
                        let t = (i as f32 + 0.5) / n as f32 - 0.5;
                        let q = if directional {
                            let center = p.xy(2) * d;
                            center
                                + Vec2::from_angle(p.f(3) * t).rotate(xy - center)
                                    * (1. + t * (p.f(4) - 1.))
                                + Vec2::from_angle(p.f(6)) * p.f(5) * t * d
                        } else {
                            let speed = p.c(1);
                            let mut v = if t < 0. && (speed.z != 0. || speed.w != 0.) {
                                Vec2::new(-speed.z, -speed.w)
                            } else {
                                p.xy(1)
                            };
                            v.y = -v.y;
                            xy + v * t * p.f(4)
                        };
                        if !directional
                            && self.linked[2]
                            && self.inputs[2].pixel(q / d).x > p.f(2) + 0.01
                        {
                            continue;
                        }
                        sum += sample(&src, q.clamp(Vec2::ZERO, d - 1.));
                        weight += 1.;
                    }
                    if weight > 0. { sum / weight } else { a }
                }
                "CompositorNodeGroup:Unsharp Mask" | "CompositorNodeGroup:Tune Image" => {
                    let detail = (a - at(soft.as_ref().unwrap(), x, y)).truncate();
                    let v = if self.id.ends_with("Tune Image") {
                        let b = (a.truncate() - 0.5) * (1. + p.f(1))
                            + 0.5
                            + detail * (p.f(3) + p.f(4) + p.f(5));
                        Vec3::splat(luma(b.extend(1.))).lerp(b, 1. + p.f(2))
                    } else if detail.abs().max_element() >= p.f(3) {
                        a.truncate() + detail * p.f(2)
                    } else {
                        a.truncate()
                    };
                    v.extend(a.w)
                }
                _ => unreachable!(),
            }
        })
        .map(Signal::Image)
    }
}
