use super::*;

use fontdue::{
    Font,
    layout::{CoordinateSystem, HorizontalAlign, Layout, LayoutSettings, TextStyle, VerticalAlign},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Clone, Copy)]
#[serde(default)]
pub(super) struct Track {
    pub offset: Vec2,
    pub scale: f32,
    pub angle: f32,
    pub distortion: Vec2,
    pub corners: [Vec2; 4],
    pub color: Vec3,
}
impl Default for Track {
    fn default() -> Self {
        Self {
            offset: Vec2::ZERO,
            scale: 1.,
            angle: 0.,
            distortion: Vec2::ZERO,
            corners: [Vec2::Y, Vec2::ONE, Vec2::ZERO, Vec2::X],
            color: Vec3::new(0., 1., 0.),
        }
    }
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Clip {
    start: Option<i32>,
    end: Option<i32>,
    frames: BTreeMap<i32, Track>,
    tracks: HashMap<String, BTreeMap<i32, Track>>,
}
impl Clip {
    pub(super) fn load<'a>(a: &'a Args) -> Result<&'a Self, String> {
        a.cache
            .clip
            .get_or_init(|| Self::read(a))
            .as_ref()
            .map_err(Clone::clone)
    }
    fn read(a: &Args) -> Result<Self, String> {
        let path = if a.id == "CompositorNodeMovieClip" {
            let Some(path) = a.p.tracking.as_deref() else {
                return Ok(Self::default());
            };
            path
        } else {
            &a.c.path
        };
        if path.as_os_str().is_empty() {
            return Ok(Self::default());
        }
        let mut clip: Self = serde_json::from_slice(&read(path, 8 << 20)?)
            .map_err(|e| format!("Invalid tracking data. {e}"))?;
        for key in ["track_name", "plane_track_name", "tracking_object"] {
            let name = a.mode(key);
            if !name.is_empty()
                && let Some(frames) = clip.tracks.remove(name)
            {
                clip.frames = frames;
                break;
            }
        }
        Ok(clip)
    }
    pub(super) fn at(&self, frame: f32) -> Track {
        Self::sample(&self.frames, frame)
    }
    fn sample(frames: &BTreeMap<i32, Track>, frame: f32) -> Track {
        let before = frames.range(..=frame.floor() as i32).next_back();
        let after = frames.range(frame.ceil() as i32..).next();
        let (Some((&i, a)), Some((&j, b))) = (before, after) else {
            return before.or(after).map(|(_, v)| *v).unwrap_or_default();
        };
        if i == j {
            return *a;
        }
        let t = ramp(frame, i as f32, j as f32);
        Track {
            offset: a.offset.lerp(b.offset, t),
            scale: a.scale + (b.scale - a.scale) * t,
            angle: a.angle + (b.angle - a.angle) * t,
            distortion: a.distortion.lerp(b.distortion, t),
            corners: std::array::from_fn(|k| a.corners[k].lerp(b.corners[k], t)),
            color: a.color.lerp(b.color, t),
        }
    }
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|e| format!("{} · {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} exceeds the size limit", path.display()));
    }
    Ok(bytes)
}
fn gif_image(path: &Path, index: u32, stop: &AtomicBool) -> Result<Image, String> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut gif = opts
        .read_info(fs::File::open(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let (w, h) = (gif.width() as u32, gif.height() as u32);
    checked(Vec2::new(w as f32, h as f32))?;
    let mut img = image::RgbaImage::new(w, h);
    let mut previous = None;
    let mut clear: Option<(std::ops::Range<u32>, std::ops::Range<u32>)> = None;
    for i in 0..=index {
        check(stop)?;
        let Some(f) = gif.read_next_frame().map_err(|e| e.to_string())? else {
            break;
        };
        // Dispose only when another frame actually exists. Beyond the end
        // of a clip the last visible frame remains on the canvas.
        if let Some(prev) = previous.take() {
            img = prev;
        }
        if let Some((xs, ys)) = clear.take() {
            for y in ys {
                for x in xs.clone() {
                    img.put_pixel(x, y, image::Rgba([0; 4]));
                }
            }
        }
        if i < index && f.dispose == gif::DisposalMethod::Previous {
            previous = Some(img.clone());
        } else if f.dispose == gif::DisposalMethod::Background {
            clear = Some((
                f.left as u32..(f.left as u32 + f.width as u32).min(w),
                f.top as u32..(f.top as u32 + f.height as u32).min(h),
            ));
        }
        for (j, p) in f.buffer.as_chunks::<4>().0.iter().enumerate() {
            let x = j as u32 % f.width as u32 + f.left as u32;
            let y = j as u32 / f.width as u32 + f.top as u32;
            if p[3] != 0 && x < w && y < h {
                img.put_pixel(x, y, image::Rgba([p[0], p[1], p[2], p[3]]));
            }
        }
    }
    composite::linear(&img, stop)
}
impl Args<'_> {
    pub(super) fn sequence_path(&self, index: u32) -> PathBuf {
        let path = &self.c.path;
        let stem = path
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or_default();
        let prefix = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let width = stem.len() - prefix.len();
        if width == 0 || index == 0 {
            return path.clone();
        }
        let first = stem[prefix.len()..].parse::<u32>().unwrap_or_default();
        let ext = path.extension().unwrap_or_default().to_string_lossy();
        path.with_file_name(format!(
            "{prefix}{:0width$}.{ext}",
            first.saturating_add(index)
        ))
    }
    pub(super) fn sequence_index(&self) -> u32 {
        if self.id != "CompositorNodeImage" && self.id != "CompositorNodeCryptomatteV2" {
            return self.frame.saturating_sub(1).max(0) as u32;
        }
        let n = (self.number("frame_duration") as i32).max(1);
        let frame = if self.flag("use_auto_refresh") {
            self.frame.saturating_sub(self.number("frame_start") as i32)
        } else {
            0
        };
        let i = if self.flag("use_cyclic") {
            frame.rem_euclid(n)
        } else {
            frame.clamp(0, n - 1)
        };
        i.saturating_add(self.number("frame_offset") as i32).max(0) as u32
    }
    fn load_image(&self) -> ResultNode {
        let index = self.sequence_index();
        if self.id == "CompositorNodeMovieClip" && self.out >= 2 {
            let t = Clip::load(self)?.at(self.frame as f32);
            return Ok(num([t.offset.x, t.offset.y, t.scale, t.angle][self.out - 2]));
        }
        let ext = self
            .c
            .path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let decode = |index| match ext.as_str() {
            "gif" => gif_image(&self.c.path, index, self.stop),
            #[cfg(windows)]
            "mp4" | "mov" | "avi" | "mkv" | "webm" | "wmv"
                if self.id == "CompositorNodeMovieClip" =>
            {
                video::frame(&self.c.path, index, self.stop)
            }
            _ => {
                let mut c = Compositor::new(Op::Image);
                c.path = self.sequence_path(index);
                composite::apply(&c, &[], self.size, self.stop)
            }
        };
        let src = self.cache.image.get_or_init(|| decode(index)).clone()?;
        if self.id == "CompositorNodeMask" {
            let p = self.first();
            let size = if self.text(0) == "Scene Size" {
                self.render_size
            } else {
                checked(Vec2::new(p.f(1), p.f(2)))?
            };
            // A sequence is sampled linearly in time. Merge contributions
            // before decoding so each frame is loaded at most once.
            let mut weights = BTreeMap::<u32, f32>::new();
            let samples = if p.b(4) { p.int(5).clamp(1, 64) } else { 1 };
            let shutter = p.f(6).clamp(0., 64.);
            for i in 0..samples {
                let t = ((i as f32 + 0.5) / samples as f32 - 0.5) * shutter;
                let lo = t.floor() as i32;
                let f = t - t.floor();
                for (offset, weight) in [(lo, 1. - f), (lo + 1, f)] {
                    if weight == 0. {
                        continue;
                    }
                    let key = index.saturating_add_signed(offset);
                    *weights.entry(key).or_default() += weight / samples as f32;
                }
            }
            if weights.len() > 1 && ext != "gif" {
                let current = self.sequence_path(index);
                let mut missing = 0.;
                weights.retain(|&key, weight| {
                    if key != index {
                        let path = self.sequence_path(key);
                        if path == current || !path.is_file() {
                            missing += *weight;
                            return false;
                        }
                    }
                    true
                });
                if missing > 0. {
                    *weights.entry(index).or_default() += missing;
                }
            }
            let mut result: Option<Image> = None;
            let feather = p.b(3);
            for (key, weight) in weights {
                check(self.stop)?;
                let frame = if key == index {
                    src.clone()
                } else {
                    decode(key)?
                };
                let extent = Vec2::new(frame.width() as f32, frame.height() as f32);
                let scale = extent / dims(size);
                let alpha = frame.pixels().any(|c| c[3] < 1.);
                result = Some(process(size, self.stop, |x, y| {
                    let v = if scale == Vec2::ONE {
                        get(&frame, x, y)
                    } else {
                        let pos = (Vec2::new(x as f32, y as f32) + 0.5) * scale - 0.5;
                        sample(&frame, pos.clamp(Vec2::ZERO, extent - 1.))
                    };
                    let m = if alpha { v.w } else { luma(v) };
                    let value = if feather { m } else { f32::from(m >= 0.5) };
                    gray(result.as_ref().map_or(0., |img| get(img, x, y).x) + weight * value)
                })?);
            }
            return result
                .map(Signal::Image)
                .ok_or_else(|| "Mask has no samples".into());
        }
        if self.out == 1 {
            return process([src.width(), src.height()], self.stop, |x, y| {
                gray(get(&src, x, y).w)
            })
            .map(Signal::Image);
        }
        Ok(Signal::Image(src))
    }
    fn draw_text(&self) -> ResultNode {
        let p = self.first();
        if self.text(0).len() > 65536 {
            return Err("Text exceeds 64 KiB".into());
        }
        static BUNDLED: std::sync::OnceLock<Result<Font, &'static str>> =
            std::sync::OnceLock::new();
        let custom;
        let font = if self.text(1).is_empty() {
            BUNDLED
                .get_or_init(|| {
                    Font::from_bytes(epaint_default_fonts::UBUNTU_LIGHT, Default::default())
                })
                .as_ref()
                .map_err(|e| e.to_string())?
        } else {
            custom = Font::from_bytes(read(Path::new(self.text(1)), 32 << 20)?, Default::default())
                .map_err(str::to_string)?;
            &custom
        };
        let px = p.f(2).clamp(1., 1024.);
        let [w, h] = self.size;
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        let width = if p.b(5) {
            p.f(6).clamp(1., w as f32)
        } else {
            // Lay out a whole line before clipping it to the canvas.
            self.text(0)
                .lines()
                .map(|line| {
                    line.chars()
                        .map(|c| font.metrics(c, px).advance_width.ceil())
                        .sum::<f32>()
                })
                .fold(w as f32, f32::max)
        };
        layout.reset(&LayoutSettings {
            x: (w as f32 - width)
                * if p.b(5) {
                    0.5
                } else {
                    match self.text(3) {
                        "Left" => 0.,
                        "Right" => 1.,
                        _ => 0.5,
                    }
                },
            max_height: Some(h as f32),
            max_width: Some(width),
            horizontal_align: match self.text(3) {
                "Left" => HorizontalAlign::Left,
                "Right" => HorizontalAlign::Right,
                _ => HorizontalAlign::Center,
            },
            vertical_align: match self.text(4) {
                "Middle" => VerticalAlign::Middle,
                "Bottom" | "Bottom Baseline" => VerticalAlign::Bottom,
                _ => VerticalAlign::Top,
            },
            ..Default::default()
        });
        layout.append(&[font], &TextStyle::new(self.text(0), px, 0));
        let mut mask = image::GrayImage::new(w, h);
        for glyph in layout.glyphs() {
            check(self.stop)?;
            if glyph.width == 0
                || glyph.x >= w as f32
                || glyph.x + glyph.width as f32 <= 0.
                || glyph.y > h as f32
                || glyph.y + (glyph.height as f32) < 0.
            {
                continue;
            }
            let (_, bitmap) = font.rasterize_config(glyph.key);
            for (i, &v) in bitmap.iter().enumerate() {
                let x = glyph.x as i32 + (i % glyph.width) as i32;
                let y = glyph.y as i32 + (i / glyph.width) as i32;
                if let Some(a) = mask.get_pixel_mut_checked(x as u32, y as u32) {
                    a[0] = a[0].max(v);
                }
            }
        }
        process(self.size, self.stop, |x, y| {
            gray(mask.get_pixel(x, y)[0] as f32 / 255.)
        })
        .map(Signal::Image)
    }
    fn string_op(&self) -> ResultNode {
        let args = self
            .spec
            .inputs
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let key = if f.key == "Item_0" {
                    "0"
                } else {
                    f.key.as_str()
                };
                let v = match &self.inputs[i] {
                    Text(s) => match key {
                        "Case" | "Mode" => {
                            Value::from(i32::from(matches!(&**s, "Lowercase" | "From End")))
                        }
                        "Operation" => Value::from(match &**s {
                            "Contains" => 2,
                            "Starts With" => 3,
                            _ => 4,
                        }),
                        _ => Value::from(&**s),
                    },
                    Signal::Integer(i) => Value::from(*i),
                    _ => Value::from(self.first().f(i)),
                };
                (key, v)
            })
            .collect();
        let v = crate::material::text_operation(
            self.id,
            &self.spec.outputs[self.out].key,
            self.mode("data_type"),
            &args,
        )?;
        if self.spec.outputs[self.out].kind == "INT"
            || (self.id == "FunctionNodeStringToValue" && self.mode("data_type") == "INT")
        {
            return Ok(Signal::Integer(v.as_f64().unwrap_or_default() as i32));
        }
        Ok(from_json(&v))
    }
    pub(super) fn input(&self, g: &Graph) -> ResultNode {
        let p = self.first();
        let o = self.out;
        let d = dims(self.size);
        let result = match self.id {
            "FunctionNodeInputBool" => num(f32::from(self.flag("boolean"))),
            "FunctionNodeInputInt" => Signal::Integer(
                self.setting("integer")
                    .as_i64()
                    .unwrap_or_default()
                    .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            ),
            "FunctionNodeInputIntVector" | "FunctionNodeInputVector" => {
                from_json(self.setting("vector"))
            }
            "FunctionNodeInputRotation" => Rotation(euler(
                from_json(self.setting("rotation_euler"))
                    .pixel(Vec2::ZERO)
                    .truncate(),
            )),
            "FunctionNodeInputMenu" => from_json(self.setting("value")),
            "FunctionNodeInputString" => from_json(self.setting("string")),
            "FunctionNodeInputSpecialCharacters" => Text(if o == 0 { "\n" } else { "\t" }.into()),
            "GeometryNodeInputFont" => Text(self.c.path.to_string_lossy().as_ref().into()),
            "GeometryNodeInputObject" => Text(self.p.object.as_str().into()),
            "GeometryNodeImportText" => {
                let path = if self.text(0).is_empty() {
                    self.c.path.as_path()
                } else {
                    Path::new(self.text(0))
                };
                Text(
                    String::from_utf8(read(path, 65536)?)
                        .map_err(|e| e.to_string())?
                        .into(),
                )
            }
            "CompositorNodeImage" | "CompositorNodeMovieClip" | "CompositorNodeMask" => {
                return self.load_image();
            }
            "CompositorNodeStringToImage" => return self.draw_text(),
            "CompositorNodeBlankImage" => {
                return process(checked(p.xy(1))?, self.stop, |x, y| {
                    self.inputs[0].pixel((Vec2::new(x as f32, y as f32) + 0.5) / p.xy(1).round())
                })
                .map(Signal::Image);
            }
            "CompositorNodeImageCoordinates" => {
                return self.raster(|p| {
                    let uv = p.coord();
                    (match o {
                        0 => (uv - 0.5) * d / d.min_element(),
                        1 => uv,
                        _ => (uv * d).floor(),
                    })
                    .extend(0.)
                    .extend(1.)
                });
            }
            "CompositorNodeImageInfo" => match o {
                0 | 1 => vec(d.extend(0.)),
                4 => vec(Vec3::ONE),
                _ => num(0.),
            },
            "CompositorNodeTrackPos"
            | "CompositorNodeSequencerStripInfo"
            | "CompositorNodeKeyingScreen" => {
                let clip = Clip::load(self)?;
                let start = clip.start.unwrap_or(g.timeline.start);
                let frame =
                    if self.id == "CompositorNodeTrackPos" && self.text(0) == "Absolute Frame" {
                        p.f(1)
                    } else {
                        self.frame as f32
                    };
                let track = clip.at(frame);
                if self.id == "CompositorNodeTrackPos" {
                    let base = match self.text(0) {
                        "Relative Start" => clip.at(start as f32).offset,
                        "Relative Frame" => clip.at(p.f(1)).offset,
                        _ => Vec2::ZERO,
                    };
                    let v = track.offset - base;
                    let speed = track.offset - clip.at(frame - 1.).offset;
                    if o == 2 {
                        vec(speed.extend(0.))
                    } else {
                        num(v[o])
                    }
                } else if self.id == "CompositorNodeKeyingScreen" {
                    let tracks = clip
                        .tracks
                        .values()
                        .filter(|t| !t.is_empty())
                        .map(|t| Clip::sample(t, frame))
                        .collect::<Vec<_>>();
                    if tracks.is_empty() {
                        vec(track.color)
                    } else {
                        return self.raster(|p| {
                            let mut sum = Vec3::ZERO;
                            let mut total = 0.;
                            for t in &tracks {
                                let k = 1.
                                    / ((p.coord() * d).distance_squared(t.offset)
                                        + p.f(0).max(0.)
                                        + 1e-5);
                                total += k;
                                sum += t.color * k;
                            }
                            (sum / total).extend(1.)
                        });
                    }
                } else {
                    match o {
                        0 => num(start as f32),
                        1 => num(clip.end.unwrap_or(g.timeline.end) as f32),
                        2 => vec(track.offset.extend(0.)),
                        3 => num(track.angle),
                        _ => vec(Vec3::splat(track.scale)),
                    }
                }
            }
            "NodeCombineBundle" => Signal::Bundle(Arc::new(BTreeMap::from([
                ("Image".into(), self.inputs[0].clone()),
                ("Mask".into(), self.inputs[1].clone()),
            ]))),
            "NodeGetBundleItem" | "NodeSeparateBundle" | "NodeStoreBundleItem" => {
                let mut b = if let Signal::Bundle(b) = &self.inputs[0] {
                    b.clone()
                } else {
                    Arc::default()
                };
                if self.id == "NodeSeparateBundle" {
                    b.get(&self.spec.outputs[o].name)
                        .cloned()
                        .unwrap_or_else(|| num(0.))
                } else if self.id == "NodeStoreBundleItem" {
                    Arc::make_mut(&mut b).insert(self.text(1).into(), self.inputs[2].clone());
                    Signal::Bundle(b)
                } else {
                    let key = self.text(1);
                    match o {
                        1 => b.get(key).cloned().unwrap_or_else(|| num(0.)),
                        2 => num(f32::from(b.contains_key(key))),
                        _ => {
                            if p.b(2) {
                                Arc::make_mut(&mut b).remove(key);
                            }
                            Signal::Bundle(b)
                        }
                    }
                }
            }
            "NodeEnableOutput" => {
                if p.b(0) {
                    self.inputs[1].clone()
                } else {
                    num(0.)
                }
            }
            "GeometryNodeWarning" => {
                if p.b(0) && self.mode("warning_type") == "ERROR" && !self.text(1).is_empty() {
                    return Err(self.text(1).into());
                }
                num(f32::from(p.b(0)))
            }
            "NodeReroute" => self.inputs[0].clone(),
            "CompositorNodeSwitchView" => {
                self.inputs[usize::from(self.mode("view") == "Right")].clone()
            }
            "NodeImplicitConversion" => match self.mode("data_type") {
                "FLOAT" => return self.scalar(|p| p.f(0)),
                "INT" => return self.integer(|p| p.int(0)),
                "INT_VECTOR" => return self.map(|p| p.v(0).trunc().extend(1.)),
                "BOOLEAN" => return self.scalar(|p| f32::from(p.b(0))),
                "ROTATION" => Rotation(self.rotation(0)),
                "MATRIX" => Matrix(self.mat(0)),
                "STRING" => match &self.inputs[0] {
                    Text(t) => Text(t.clone()),
                    Signal::Integer(v) => Text(v.to_string().into()),
                    _ => Text(p.f(0).to_string().into()),
                },
                "VECTOR" => return self.map(|p| p.v(0).extend(1.)),
                _ => self.inputs[0].clone(),
            },
            "GeometryNodeMenuSwitch" => {
                let b = self.text(0) == "B" || p.b(0);
                if o > 0 {
                    num(f32::from(b == (o == 2)))
                } else {
                    self.inputs[1 + usize::from(b)].clone()
                }
            }
            "GeometryNodeIndexSwitch" | "GeometryNodeSwitch" | "CompositorNodeSwitch" => {
                if self.inputs[0].size().is_some() {
                    return self.map(|p| p.c(1 + usize::from(p.b(0))));
                }
                self.inputs[1 + usize::from(p.b(0))].clone()
            }
            _ => return self.string_op(),
        };
        Ok(result)
    }
}
