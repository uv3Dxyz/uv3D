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
fn convolve(img: &Image, k: &Image, normalize: bool, stop: &AtomicBool) -> Result<Image, String> {
    let (w, h) = (k.width() as i32, k.height() as i32);
    if w * h > 65536 {
        return Err("Convolution kernel exceeds 65,536 samples".into());
    }
    let weights = k
        .enumerate_pixels()
        .map(|(x, y, p)| (x as i32 - w / 2, y as i32 - h / 2, Vec4::from(p.0)))
        .collect::<Vec<_>>();
    let s = weights.iter().map(|(_, _, v)| *v).sum::<Vec4>();
    let norm = if normalize {
        s.map(|x| if x.abs() < 1e-8 { 1. } else { 1. / x })
    } else {
        Vec4::ONE
    };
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
        let bright = process(self.size, self.stop, |x, y| {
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
        })?;
        if self.out == 2 {
            return Ok(Signal::Image(bright));
        }
        let d = dims(self.size);
        let radius = (p.f(10) * d.min_element() * 0.1).clamp(1., 1024.);
        let glow = match self.text(1) {
            "Kernel" => {
                let slot = if self.text(19) == "Color" { 21 } else { 20 };
                let k = self.image_or_pixel(slot)?;
                convolve(&bright, &k, true, self.stop)?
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
                let samples = (p.f(13) as i32).clamp(1, 12) * 4;
                let dirs = (0..n)
                    .map(|i| Vec2::from_angle(angle + TAU * i as f32 / n as f32))
                    .collect::<Vec<_>>();
                process(self.size, self.stop, |x, y| {
                    let xy = Vec2::new(x as f32, y as f32);
                    let mut sum = Vec4::ZERO;
                    let mut total = 0.;
                    for dir in &dirs {
                        let mut weight = 1.;
                        for i in 0..samples {
                            let t = i as f32 / samples as f32;
                            let q = match self.text(1) {
                                "Ghosts" => d * 0.5 - (xy - d * 0.5) * (0.4 + t * 1.6),
                                "Sun Beams" => xy.lerp(p.xy(17) * d, t * p.f(10)),
                                _ => xy + *dir * t * radius * 4.,
                            };
                            let mut a = sample(&bright, q);
                            let tint = t * p.f(15);
                            a.x *= 1. + tint;
                            a.z *= 1. - tint;
                            sum += a * weight;
                            total += weight;
                            weight *= p.f(14).clamp(0., 1.);
                        }
                    }
                    sum / total.max(1e-6)
                })?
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
        };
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
        let channel = |c: Vec4| {
            if self.id == "CompositorNodeNormalize" {
                luma(c)
            } else {
                match self.text(1) {
                    "Red" => c.x,
                    "Green" => c.y,
                    "Blue" => c.z,
                    "Combined" => c.truncate().element_sum() / 3.,
                    _ => luma(c),
                }
            }
        };
        let (mut min, mut max, mut sum, mut sq) = (f32::INFINITY, f32::NEG_INFINITY, 0f64, 0f64);
        for row in src.rows() {
            check(self.stop)?;
            for p in row {
                let v = channel(p.0.into());
                min = min.min(v);
                max = max.max(v);
                sum += v as f64;
                sq += (v as f64).powi(2);
            }
        }
        if self.id == "CompositorNodeNormalize" {
            return self.scalar(|p| div(p.f(0) - min, max - min));
        }
        let n = (src.width() * src.height()) as f64;
        let mean = sum / n;
        Ok(num(match self.out {
            0 => mean as f32,
            1 => (sq / n - mean * mean).max(0.).sqrt() as f32,
            2 => min,
            _ => max,
        }))
    }
    fn blur_image(&self, src: &Image) -> ResultNode {
        let p = self.first();
        let r = p.xy(1).round().clamp(Vec2::ZERO, Vec2::splat(2048.));
        let ext = if p.b(3) { r } else { Vec2::ZERO };
        let size = checked(dims(self.size) + 2. * ext)?;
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
                    match self.text(2) {
                        "Flat" => 1.,
                        "Tent" => 1. - t,
                        "Quadratic" => (1. - t).powi(2),
                        "Cubic" => (1. - t).powi(3),
                        "Catrom" | "Mitch" => 1. - t * t * (3. - 2. * t),
                        _ => (-4.5 * t * t).exp(),
                    }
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
                    if p.b(3) && (q[axis] < 0 || q[axis] >= self.size[axis] as i32) {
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
        let mut soft = None;
        match self.id {
            "CompositorNodeKuwahara"
                if self.text(2) == "Classic" && self.inputs[1].size().is_none() =>
            {
                return classic(&src, (p.f(1) as usize).min(128), self.stop).map(Signal::Image);
            }
            "CompositorNodeLevels" | "CompositorNodeNormalize" => return self.stats(&src),
            "CompositorNodeBlur" => return self.blur_image(&src),
            "CompositorNodeGlare" | "CompositorNodeGroup:Bloom" => return self.glare(&src),
            "CompositorNodeConvolve" => {
                let i = if self.text(1) == "Float" { 2 } else { 3 };
                return convolve(&src, &self.image_or_pixel(i)?, p.b(4), self.stop)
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
                "CompositorNodeBilateralblur" | "CompositorNodeDenoise" => {
                    let denoise = self.id == "CompositorNodeDenoise";
                    let r = if denoise {
                        match self.text(5) {
                            "High" => 3,
                            "Fast" => 1,
                            _ => 2,
                        }
                    } else {
                        (p.f(2) as i32).clamp(0, 24)
                    };
                    let threshold = if denoise { 0.25 } else { p.f(3).max(1e-6) };
                    let mut sum = Vec4::ZERO;
                    let mut weight = 0.;
                    for j in -r..=r {
                        for i in -r..=r {
                            let b = at(&src, x + i, y + j);
                            let q = self.pixel((x + i).max(0) as u32, (y + j).max(0) as u32);
                            let mut delta = if self.linked[1] {
                                p.v(1).distance_squared(q.v(1))
                            } else {
                                a.truncate().distance_squared(b.truncate())
                            };
                            if denoise {
                                delta += p.v(2).distance_squared(q.v(2))
                                    + (a - b).length_squared() * 0.25;
                            }
                            let w = (-delta / (threshold * threshold)
                                - (i * i + j * j) as f32 / ((r * r).max(1) as f32))
                                .exp();
                            sum += b * w;
                            weight += w;
                        }
                    }
                    sum / weight.max(1e-8)
                }
                "CompositorNodeDefocus" | "CompositorNodeBokehBlur" => {
                    let defocus = self.id == "CompositorNodeDefocus";
                    let r = if defocus {
                        let z = p.f(1) * self.number("z_scale");
                        let radius = if self.flag("use_zbuffer") {
                            (div(1., z) - 0.1).abs() * d.x / self.number("f_stop").max(0.01)
                        } else {
                            z
                        };
                        radius.min(self.number("blur_max"))
                    } else {
                        p.f(2)
                    };
                    if r < 0.5 {
                        return a;
                    }
                    let n = (r * r * PI).clamp(8., 128.) as usize;
                    let mut sum = Vec4::ZERO;
                    let mut w = Vec4::ZERO;
                    for i in 0..n {
                        let v =
                            Vec2::from_angle(i as f32 * 2.3999631) * ((i as f32) / n as f32).sqrt();
                        let k = if defocus {
                            Vec4::ONE
                        } else {
                            self.inputs[1].pixel(v * 0.5 + 0.5)
                        };
                        sum += sample(&src, (xy + r * v).clamp(Vec2::ZERO, d - 1.)) * k;
                        w += k;
                    }
                    a.lerp(
                        sum / w.max(Vec4::splat(1e-6)),
                        if defocus { 1. } else { p.f(3) },
                    )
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
                            xy + p.xy(1) * t * p.f(4)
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
