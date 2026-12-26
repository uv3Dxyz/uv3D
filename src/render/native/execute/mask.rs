use super::*;

use crate::render::passes::Pass;
use std::collections::HashSet;

use rayon::prelude::*;

// Exact Euclidean distance to the nearest pixel of the other class. First
// find the closest site of each class in every row. Each site contributes
// (y - site_y)^2 + dx^2 to its column. The lower envelope is a stack of
// parabolas with increasing integer start coordinates. Each is pushed and
// popped at most once. Storage uses the compositor's 8192-pixel axis limit.
fn distance(mask: &Image, stop: &AtomicBool) -> Result<Image, String> {
    let (w, h) = (mask.width() as usize, mask.height() as usize);
    let mut rows = vec![[-1i16; 2]; w * h];
    rows.par_chunks_mut(w)
        .enumerate()
        .try_for_each(|(y, row)| {
            check(stop)?;
            let mut left = [-1i16; 2];
            for (x, pair) in row.iter_mut().enumerate() {
                let label = usize::from(luma(get(mask, x as u32, y as u32)) >= 0.5);
                left[label] = x as i16;
                *pair = left;
            }
            let mut right = [-1i16; 2];
            for (x, pair) in row.iter_mut().enumerate().rev() {
                let x = x as i16;
                let label = usize::from(pair[1] == x);
                right[label] = x;
                let other = 1 - label;
                if right[other] >= 0 && (pair[other] < 0 || right[other] - x < x - pair[other]) {
                    pair[other] = right[other];
                }
            }
            Ok::<_, String>(())
        })?;
    let mut nearest = vec![[-1i16; 2]; w * h];
    nearest.par_chunks_mut(h).enumerate().try_for_each_init(
        || Vec::<(i32, i32, i32)>::with_capacity(h),
        |envelope, (x, col)| {
            check(stop)?;
            for label in 0..2 {
                envelope.clear();
                for y in 0..h {
                    let u = rows[y * w + x][label];
                    if u < 0 {
                        continue;
                    }
                    let y = y as i32;
                    let k = y * y + (u as i32 - x as i32).pow(2);
                    let mut first = 0;
                    while let Some(&(j, b, start)) = envelope.last() {
                        first = (k - b).div_euclid(2 * (y - j)) + 1;
                        if first > start {
                            break;
                        }
                        envelope.pop();
                    }
                    if envelope.is_empty() {
                        first = 0
                    }
                    if first < h as i32 {
                        envelope.push((y, k, first));
                    }
                }
                if envelope.is_empty() {
                    continue;
                }
                let mut i = 0;
                for (y, dest) in col.iter_mut().enumerate() {
                    if i + 1 < envelope.len() && envelope[i + 1].2 <= y as i32 {
                        i += 1;
                    }
                    if rows[y * w + x][label] != x as i16 {
                        let j = envelope[i].0 as usize;
                        *dest = [rows[j * w + x][label], j as i16];
                    }
                }
            }
            Ok::<_, String>(())
        },
    )?;
    let diagonal = (w as f32).hypot(h as f32);
    process([w as u32, h as u32], stop, |x, y| {
        let [u, v] = nearest[x as usize * h + y as usize].map(f32::from);
        let d = if u < 0. {
            diagonal
        } else {
            Vec2::new(x as f32 - u, y as f32 - v).length() - 0.5
        };
        Vec4::new(
            if rows[y as usize * w + x as usize][1] == x as i16 {
                d
            } else {
                -d
            },
            u,
            v,
            1.,
        )
    })
}

// A running maximum (or minimum) preserves fractional masks in Steps mode.
// Transposing between passes keeps both sliding windows contiguous.
fn steps(src: &Image, radius: i32, stop: &AtomicBool) -> Result<Image, String> {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let r = radius.unsigned_abs() as usize;
    let pass = |w: usize,
                h: usize,
                at: &(dyn Fn(usize, usize) -> f32 + Sync)|
     -> Result<Vec<f32>, String> {
        let mut output = vec![0.; w * h];
        output.par_chunks_mut(w).enumerate().try_for_each_init(
            std::collections::VecDeque::<(usize, f32)>::new,
            |queue, (y, row)| {
                check(stop)?;
                queue.clear();
                let mut next = 0;
                for (x, dst) in row.iter_mut().enumerate() {
                    while next < w && next <= x + r {
                        let v = at(next, y);
                        while queue.back().is_some_and(|&(_, last)| {
                            if radius > 0 { last <= v } else { last >= v }
                        }) {
                            queue.pop_back();
                        }
                        queue.push_back((next, v));
                        next += 1;
                    }
                    while queue[0].0 + r < x {
                        queue.pop_front();
                    }
                    *dst = queue[0].1;
                }
                Ok::<_, String>(())
            },
        )?;
        Ok(output)
    };
    let a = pass(w, h, &|x, y| luma(get(src, x as u32, y as u32)))?;
    let b = pass(h, w, &|y, x| a[y * w + x])?;
    process([w as u32, h as u32], stop, |x, y| {
        gray(b[x as usize * h + y as usize])
    })
}
fn falloff(t: f32, mode: &str) -> f32 {
    match mode {
        "Smooth" => t * t * (3. - 2. * t),
        "Sphere" => (1. - (t - 1.).powi(2)).sqrt(),
        "Root" => t.sqrt(),
        "Sharp" => t * t,
        "Inverse Square" => t * (2. - t),
        _ => t,
    }
}
fn channel(s: &str) -> usize {
    match s {
        "G" | "S" | "U" | "Cb" => 1,
        "B" | "V" | "Cr" => 2,
        _ => 0,
    }
}
fn matte(src: Vec4, t: f32, out: usize) -> Vec4 {
    let alpha = t.clamp(0., 1.).min(src.w);
    if out == 0 {
        src.truncate().extend(alpha)
    } else {
        gray(alpha)
    }
}
// Cryptomatte names are encoded as float-safe MurmurHash3 identifiers.
fn identifier(name: &str) -> u32 {
    if let Ok(v) = name.trim_matches(['<', '>']).parse::<f32>() {
        return v.to_bits();
    }
    let mut h = 0u32;
    for bytes in name.as_bytes().chunks(4) {
        let mut block = [0; 4];
        block[..bytes.len()].copy_from_slice(bytes);
        let k = u32::from_le_bytes(block)
            .wrapping_mul(0xcc9e2d51)
            .rotate_left(15)
            .wrapping_mul(0x1b873593);
        h ^= k;
        if bytes.len() == 4 {
            h = h.rotate_left(13).wrapping_mul(5).wrapping_add(0xe6546b64);
        }
    }
    h ^= name.len() as u32;
    h = (h ^ (h >> 16)).wrapping_mul(0x85ebca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2ae35);
    h ^= h >> 16;
    if matches!((h >> 23) & 255, 0 | 255) {
        h ^= 1 << 23
    }
    h
}
impl Compositor {
    pub(in crate::render) fn crypto_pass(&self) -> Option<Pass> {
        if self.op.backend()?.identifier() != "CompositorNodeCryptomatteV2"
            || !self.path.as_os_str().is_empty()
        {
            return None;
        }
        let layer = self
            .catalog
            .as_ref()?
            .settings
            .get("layer_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Some(if layer.ends_with("Material") {
            Pass::MaterialIndex
        } else {
            Pass::ObjectIndex
        })
    }
}
impl Args<'_> {
    fn crypto(&self, g: &Graph) -> ResultNode {
        let scene = self.c.crypto_pass().is_some();
        let ids = self
            .mode("matte_id")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|name| {
                if scene && let Some(n) = g.nodes.iter().find(|n| n.name == name) {
                    return (n.id as f32).to_bits();
                }
                identifier(name)
            })
            .collect::<HashSet<_>>();
        let mut layers = Vec::new();
        let mut size = self.size;
        if self.id == "CompositorNodeCryptomatteV2" && !scene {
            let path = self.sequence_path(self.sequence_index());
            let meta =
                exr::prelude::MetaData::read_from_file(&path, false).map_err(|e| e.to_string())?;
            let mut samples = 0_usize;
            for h in &meta.headers {
                checked(Vec2::new(
                    h.layer_size.width() as f32,
                    h.layer_size.height() as f32,
                ))?;
                samples = samples
                    .saturating_add(h.layer_size.area().saturating_mul(h.channels.list.len()));
            }
            if samples > 512 * 1024 * 1024 {
                return Err("Cryptomatte EXR exceeds the 2 GiB sample limit".into());
            }
            check(self.stop)?;
            let file =
                exr::prelude::read_all_flat_layers_from_file(&path).map_err(|e| e.to_string())?;
            let layer = self.mode("layer_name");
            let mut channels = BTreeMap::new();
            for part in &file.layer_data {
                let prefix = part
                    .attributes
                    .layer_name
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                for channel in &part.channel_data.list {
                    check(self.stop)?;
                    let key = format!("{prefix}.{}", channel.name);
                    if !key.contains(layer) {
                        continue;
                    }
                    let Some((group, component)) = key.rsplit_once('.') else {
                        continue;
                    };
                    let index = match component {
                        "R" | "r" => 0,
                        "G" | "g" => 1,
                        "B" | "b" => 2,
                        "A" | "a" => 3,
                        _ => continue,
                    };
                    let wh = checked(Vec2::new(
                        part.size.width() as f32,
                        part.size.height() as f32,
                    ))?;
                    if !channels.is_empty() && size != wh {
                        return Err("Cryptomatte layers have different resolutions".into());
                    }
                    size = wh;
                    let image = channels
                        .entry(group.to_owned())
                        .or_insert_with(|| image::Rgba32FImage::new(size[0], size[1]));
                    for (dst, v) in image.pixels_mut().zip(channel.sample_data.values_as_f32()) {
                        dst[index] = v;
                    }
                }
            }
            if channels.is_empty() {
                return Err(format!("Missing {layer} channels in the selected EXR"));
            }
            layers.extend(
                channels
                    .into_values()
                    .map(|img| Signal::Image(Arc::new(img))),
            );
        } else if scene {
            let Some(pass) = &self.index_pass else {
                return Err("Connect Render to Cryptomatte or choose a multilayer EXR".into());
            };
            layers.push(Signal::Image(pass.clone()));
        } else {
            layers.extend(self.inputs[1..].iter().cloned());
        }
        process(size, self.stop, |x, y| {
            let uv = (Vec2::new(x as f32, y as f32) + 0.5) / dims(size);
            let mut t = 0.;
            for v in &layers {
                let c = v.pixel(uv);
                if self.out == 2 {
                    return Vec4::new(
                        c.x,
                        math::random(c.x.to_bits()),
                        math::random(!c.x.to_bits()),
                        1.,
                    );
                }
                if ids.contains(&c.x.to_bits()) {
                    t += if scene { 1. } else { c.y };
                }
                if !scene && ids.contains(&c.z.to_bits()) {
                    t += c.w
                }
            }
            matte(self.inputs[0].pixel(uv), t, self.out)
        })
        .map(Signal::Image)
    }
    fn key(&self) -> ResultNode {
        let p = self.first();
        let src = self.image(0)?;
        let pre = blur(&src, p.f(2).clamp(0., 128.), self.stop)?;
        let raw = process(self.size, self.stop, |x, y| {
            let p = self.pixel(x, y);
            let c = get(&pre, x, y).truncate();
            let k = p.v(1);
            let i = k.max_position();
            let j = (i + 1) % 3;
            let z = (i + 2) % 3;
            let spill = |c: Vec3| c[i] - (c[j] * p.f(3) + c[z] * (1. - p.f(3)));
            let a = if spill(k) > 1e-6 {
                1. - spill(c) / spill(k)
            } else {
                c.distance(k)
            };
            gray(ramp(a, p.f(4), p.f(5)).max(p.f(9)).min(1. - p.f(8)))
        })?;
        let mut mask = blur(&raw, p.f(10).clamp(0., 128.), self.stop)?;
        if p.f(11) != 0. || p.f(12) != 0. {
            let field = distance(&mask, self.stop)?;
            let r = p.f(12).abs();
            mask = process(self.size, self.stop, |x, y| {
                gray(falloff(
                    ramp(get(&field, x, y).x + p.f(11), -r, r),
                    self.text(13),
                ))
            })?;
        }
        process(self.size, self.stop, |x, y| {
            let p = self.pixel(x, y);
            let a = get(&mask, x, y).x;
            let mut c = p.c(0);
            if self.out == 2 {
                let r = (p.f(6) as u32).min(128);
                let u = (x + r).min(self.size[0] - 1);
                let v = (y + r).min(self.size[1] - 1);
                let e = (get(&raw, x.saturating_sub(r), y).x - get(&raw, u, y).x)
                    .abs()
                    .max((get(&raw, x, y.saturating_sub(r)).x - get(&raw, x, v).x).abs());
                return gray(f32::from(e > p.f(7)));
            }
            let i = p.v(1).max_position();
            c[i] -= p.f(14)
                * (c[i] - c[(i + 1) % 3] * p.f(15) - c[(i + 2) % 3] * (1. - p.f(15))).max(0.);
            matte(c, a, self.out)
        })
        .map(Signal::Image)
    }
    pub(super) fn mask(&self, g: &Graph) -> ResultNode {
        match self.id {
            "CompositorNodeCryptomatte" | "CompositorNodeCryptomatteV2" => self.crypto(g),
            "CompositorNodeKeying" => self.key(),
            "CompositorNodeMaskToSDF"
            | "CompositorNodeDilateErode"
            | "CompositorNodeInpaint"
            | "CompositorNodeDoubleEdgeMask" => {
                if self.id == "CompositorNodeInpaint" && self.fixed(1, 0.) {
                    return Ok(self.inputs[0].clone());
                }
                if self.id == "CompositorNodeDilateErode" && self.fixed(1, 0.) && self.fixed(3, 0.)
                {
                    return self.scalar(|p| p.f(0));
                }
                let src = self.image(0)?;
                if self.id == "CompositorNodeDilateErode"
                    && self.text(2) == "Steps"
                    && self.uniform(1)
                {
                    return steps(&src, self.first().int(1), self.stop).map(Signal::Image);
                }
                let m = if self.id == "CompositorNodeInpaint" {
                    process(self.size, self.stop, |x, y| gray(get(&src, x, y).w))?
                } else {
                    src.clone()
                };
                let field = self
                    .cache
                    .image
                    .get_or_init(|| distance(&m, self.stop))
                    .clone()?;
                let inner = if self.id == "CompositorNodeDoubleEdgeMask" {
                    Some(distance(
                        &process(self.size, self.stop, |x, y| gray(self.pixel(x, y).f(1)))?,
                        self.stop,
                    )?)
                } else {
                    None
                };
                process(self.size, self.stop, |x, y| {
                    let p = self.pixel(x, y);
                    let v = get(&field, x, y);
                    let d = v.x;
                    match self.id {
                        "CompositorNodeMaskToSDF" => {
                            if self.out == 0 {
                                gray(d)
                            } else {
                                Vec4::new(
                                    v.y,
                                    if v.z < 0. {
                                        -1.
                                    } else {
                                        self.size[1] as f32 - 1. - v.z
                                    },
                                    0.,
                                    1.,
                                )
                            }
                        }
                        "CompositorNodeInpaint" => {
                            if d < 0.
                                && v.y >= 0.
                                && v.z >= 0.
                                && -d <= p.f(1)
                                && v.y < self.size[0] as f32
                                && v.z < self.size[1] as f32
                            {
                                get(&src, v.y as u32, v.z as u32)
                            } else {
                                p.c(0)
                            }
                        }
                        "CompositorNodeDoubleEdgeMask" => {
                            let inside = get(inner.as_ref().unwrap(), x, y).x;
                            let edge =
                                x.min(y).min(self.size[0] - x - 1).min(self.size[1] - y - 1) as f32;
                            let outer = if p.b(2) { d.min(edge) } else { d };
                            gray(if inside >= 0. && (!p.b(3) || outer >= 0.) {
                                1.
                            } else if outer < 0. {
                                0.
                            } else {
                                div(outer, outer - inside)
                            })
                        }
                        _ => {
                            if p.f(1) == 0. && p.f(3) == 0. {
                                return gray(p.f(0));
                            }
                            let r = p.f(3).abs();
                            let size = p.f(1);
                            if self.text(2) == "Feather" && size != 0. {
                                let t = ramp(d, -size.max(0.), (-size).max(0.));
                                gray(falloff(t, self.text(4)))
                            } else {
                                gray(falloff(ramp(d + size, -r, r), self.text(4)))
                            }
                        }
                    }
                })
                .map(Signal::Image)
            }
            "CompositorNodeBoxMask" | "CompositorNodeEllipseMask" => self.raster(|p| {
                let q = Vec2::from_angle(-p.f(5)).rotate(p.coord() - p.xy(3)) * 2.
                    / p.xy(4).max(Vec2::splat(1e-6));
                let inside = if self.id == "CompositorNodeBoxMask" {
                    q.abs().max_element() <= 1.
                } else {
                    q.length_squared() <= 1.
                };
                let m = p.f(1);
                let v = p.f(2) * f32::from(inside);
                gray(match self.text(0) {
                    "Subtract" => (m - v).max(0.),
                    "Multiply" => m * v,
                    "Not" => {
                        if inside {
                            1. - m
                        } else {
                            m
                        }
                    }
                    _ => m.max(v),
                })
            }),
            "CompositorNodeIDMask" => {
                let v = self.scalar(|p| f32::from(p.f(0).round() == p.f(1)))?;
                if self.first().b(2)
                    && let Signal::Image(img) = &v
                {
                    return blur(img, 1., self.stop).map(Signal::Image);
                }
                Ok(v)
            }
            _ => self.map(|p| {
                let a = p.c(0);
                let c = a.truncate();
                let key = p.v(1);
                let t = match self.id {
                    "CompositorNodeLumaMatte" => ramp(luma(a), p.f(1), p.f(2)),
                    "CompositorNodeChromaMatte" => {
                        let v = color::split(c, "YUV", false);
                        let k = color::split(key, "YUV", false);
                        let angle = Vec2::new(v.y, v.z).angle_to(Vec2::new(k.y, k.z)).abs();
                        ramp(angle, p.f(2), p.f(3)).powf(p.f(4).max(0.01))
                    }
                    "CompositorNodeColorMatte" => {
                        let d =
                            (color::split(c, "HSV", false) - color::split(key, "HSV", false)).abs();
                        f32::from(d.x.min(1. - d.x) > p.f(2) || d.y > p.f(3) || d.z > p.f(4))
                    }
                    "CompositorNodeDiffMatte" => {
                        ramp((c - key).abs().element_sum() / 3., p.f(2), p.f(2) + p.f(3))
                    }
                    "CompositorNodeDistanceMatte" => {
                        let dist = if self.text(2) == "YCC" {
                            let d = color::split(c, "YCC", false) - color::split(key, "YCC", false);
                            Vec2::new(d.y, d.z).length()
                        } else {
                            c.distance(key)
                        };
                        ramp(dist, p.f(3), p.f(3) + p.f(4))
                    }
                    "CompositorNodeChannelMatte" => {
                        let v = color::split(c, self.text(3), false);
                        let k = match self.text(3) {
                            "HSV" => 1,
                            "YUV" => 2,
                            "YCbCr" => 3,
                            _ => 0,
                        };
                        let i = channel(self.text(4 + k));
                        let limit = if self.text(8) == "Single" {
                            v[channel(self.text(9 + k))]
                        } else {
                            v[(i + 1) % 3].max(v[(i + 2) % 3])
                        };
                        ramp(1. - (v[i] - limit), p.f(1), p.f(2))
                    }
                    "CompositorNodeColorSpill" => {
                        let i = channel(self.text(2));
                        let limit = if self.text(3) == "Average" {
                            (c[(i + 1) % 3] + c[(i + 2) % 3]) * 0.5
                        } else {
                            c[channel(self.text(4))]
                        };
                        let strength = if p.b(6) {
                            p.v(7)
                        } else {
                            [Vec3::X, Vec3::Y, Vec3::Z][i]
                        };
                        return (c - strength * (c[i] - limit * p.f(5)).max(0.) * p.f(1))
                            .extend(a.w);
                    }
                    _ => unreachable!(),
                };
                matte(a, t, self.out)
            }),
        }
    }
}
