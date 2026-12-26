//! Straight-alpha, linear RGBA for all image wires. Inputs with other resolutions
//! are sampled over the same normalized frame as the first connected image.
use super::passes::Pass;
use glam::{Vec2, Vec3, Vec4};
use image::Rgba32FImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) type Image = Arc<Rgba32FImage>;
macro_rules! catalog {
    ($($op:ident, $name:literal, $category:literal, $inputs:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Op {$($op,)+ #[serde(alias="Blender")] Catalog(super::native::Entry)}
        impl Op {
            pub const ALL:&'static [Self]=&[$(Self::$op,)+];
            pub fn name(self)->&'static str { match self {$(Self::$op=>$name,)+Self::Catalog(id)=>&id.spec().name} }
            pub fn category(self)->&'static str { match self {$(Self::$op=>$category,)+Self::Catalog(id)=>&id.spec().category} }
            pub fn inputs(self)->usize { match self {$(Self::$op=>$inputs,)+Self::Catalog(id)=>id.spec().inputs.len()} }
        }
    };
}

catalog! {
    Image,"Image","Input",0;
    Color,"RGB","Input",0;
    Value,"Value","Input",0;
    Pass,"Render Pass","Input",1;
    Composite,"Composite","Output",1;
    Viewer,"Image Viewer","Output",1;
    File,"File Output","Output",1;
    Mix,"Mix Color","Color",3;
    Over,"Alpha Over","Color",3;
    ZCombine,"Z Combine","Color",4;
    Split,"Split","Color",2;
    SetAlpha,"Set Alpha","Color",2;
    Balance,"Color Balance","Color",1;
    Exposure,"Exposure","Color",1;
    Gamma,"Gamma","Color",1;
    Contrast,"Brightness / Contrast","Color",1;
    Invert,"Invert Color","Color",1;
    Hsv,"Hue / Saturation / Value","Color",1;
    Curves,"RGB Curves","Color",1;
    Posterize,"Posterize","Color",1;
    Grayscale,"RGB to BW","Converter",1;
    Ramp,"Color Ramp","Converter",1;
    Math,"Math","Converter",2;
    MapRange,"Map Range","Converter",1;
    Normalize,"Normalize","Converter",1;
    Clamp,"Clamp","Converter",1;
    Separate,"Separate Color","Converter",1;
    Combine,"Combine Color","Converter",4;
    Alpha,"Alpha Convert","Converter",1;
    Blur,"Blur","Filter",1;
    Denoise,"Denoise","Filter",1;
    Glare,"Glare","Filter",1;
    Filter,"Filter","Filter",1;
    Pixelate,"Pixelate","Filter",1;
    Dilate,"Dilate / Erode","Filter",1;
    Lens,"Lens Distortion","Distort",1;
    Transform,"Image Transform","Distort",1;
    Translate,"Translate","Distort",1;
    Rotate,"Rotate","Distort",1;
    Scale,"Image Scale","Distort",1;
    Crop,"Crop","Distort",1;
    Flip,"Flip","Distort",1;
    Displace,"Displace","Distort",2;
    BoxMask,"Box Mask","Mask",0;
    Ellipse,"Ellipse Mask","Mask",0;
    IdMask,"ID Mask","Mask",1;
    Key,"Chroma Key","Keying",1;
    LumaKey,"Luminance Key","Keying",1;
    DiffKey,"Difference Key","Keying",2;
    Spill,"Color Spill","Keying",1;
}
type Control = (&'static str, f32, f32, f32);
impl Op {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Composite | Self::Viewer | Self::File)
            || matches!(self,Self::Catalog(id) if id.spec().outputs.is_empty())
    }
    pub fn alias(self, q: &str) -> bool {
        let alias = match self {
            Self::Viewer => "viewer",
            Self::File => "saveimage",
            Self::Pass => "renderlayers",
            Self::Hsv => "hsv",
            Self::Balance => "liftgammagain",
            Self::Grayscale => "grayscale",
            Self::Glare => "bloom",
            Self::Separate => "separatergba",
            Self::Combine => "combinergba",
            _ => return false,
        };
        alias.starts_with(q)
    }
    pub fn socket(self, i: usize) -> &'static str {
        match (self, i) {
            (Self::Catalog(id), i) => &id.spec().inputs[i].name,
            (Self::Mix | Self::Over, 0) => "Background",
            (Self::Mix | Self::Over, 1) => "Foreground",
            (Self::Mix | Self::Over, 2) => "Factor (optional)",
            (Self::ZCombine, 0) => "Image A",
            (Self::ZCombine, 1) => "Depth A",
            (Self::ZCombine, 2) => "Image B",
            (Self::ZCombine, 3) => "Depth B",
            (Self::Split, 0) => "Image A",
            (Self::Split, 1) => "Image B",
            (Self::IdMask, 0) => "Object or Material Index",
            (Self::SetAlpha, 1) => "Alpha (optional)",
            (Self::Displace, 1) => "Vector",
            (Self::DiffKey, 1) => "Key image",
            (Self::Combine, 0) => "Red",
            (Self::Combine, 1) => "Green",
            (Self::Combine, 2) => "Blue",
            (Self::Combine, 3) => "Alpha (optional)",
            (Self::Math, 0) => "Value",
            (Self::Math, 1) => "Value (optional)",
            _ => "Image",
        }
    }
    pub(super) fn modes(self) -> &'static [&'static str] {
        match self {
            Self::Mix => &[
                "Mix",
                "Add",
                "Subtract",
                "Multiply",
                "Screen",
                "Difference",
                "Darken",
                "Lighten",
                "Divide",
                "Overlay",
            ],
            Self::Filter => &["Sharpen", "Soften", "Sobel", "Emboss", "Laplacian"],
            Self::Flip => &["Horizontal", "Vertical", "Both"],
            Self::Split => &["Horizontal", "Vertical"],
            Self::Spill => &["Green", "Blue", "Red"],
            Self::Math => &[
                "Add",
                "Subtract",
                "Multiply",
                "Divide",
                "Power",
                "Minimum",
                "Maximum",
                "Less Than",
                "Greater Than",
                "Modulo",
                "Absolute",
                "Sine",
                "Cosine",
                "Square Root",
                "Round",
            ],
            Self::Alpha => &["To Premultiplied", "To Straight"],
            Self::Separate => &["Red", "Green", "Blue", "Alpha"],
            Self::Curves => &["RGB", "Red", "Green", "Blue"],
            _ => &[],
        }
    }
    pub(crate) fn controls(self) -> &'static [Control] {
        match self {
            Self::Value => &[("Value", 0.5, -1000., 1000.)],
            Self::Mix | Self::Over | Self::Invert | Self::Filter => &[("Factor", 1., 0., 1.)],
            Self::SetAlpha => &[("Alpha", 1., 0., 1.)],
            Self::Split => &[("Position", 0.5, 0., 1.)],
            Self::Spill => &[("Strength", 1., 0., 1.)],
            Self::Clamp => &[
                ("Minimum", 0., -1000., 1000.),
                ("Maximum", 1., -1000., 1000.),
            ],
            Self::IdMask => &[("Index", 1., 0., 16_777_215.)],
            Self::Exposure => &[("Stops", 0., -16., 16.)],
            Self::Gamma => &[("Gamma", 1., 0.01, 10.)],
            Self::Contrast => &[
                ("Brightness", 0., -100., 100.),
                ("Contrast", 0., -100., 100.),
            ],
            Self::Hsv => &[
                ("Hue", 0., -180., 180.),
                ("Saturation", 1., 0., 4.),
                ("Value", 1., 0., 4.),
            ],
            Self::Curves => &[
                ("Black", 0., 0., 2.),
                ("Shadows", 0.25, 0., 2.),
                ("Midtones", 0.5, 0., 2.),
                ("Highlights", 0.75, 0., 2.),
                ("White", 1., 0., 2.),
            ],
            Self::Posterize => &[("Levels", 8., 2., 256.)],
            Self::Ramp => &[("Start", 0., 0., 1.), ("End", 1., 0., 1.)],
            Self::Math => &[("Second value", 1., -1000., 1000.)],
            Self::MapRange => &[
                ("From min", 0., -1000., 1000.),
                ("From max", 1., -1000., 1000.),
                ("To min", 0., -1000., 1000.),
                ("To max", 1., -1000., 1000.),
            ],
            Self::Blur => &[("Radius", 5., 0., 256.)],
            Self::Denoise => &[("Threshold", 0.2, 0.001, 2.), ("Strength", 1., 0., 1.)],
            Self::Glare => &[
                ("Threshold", 0.75, 0., 16.),
                ("Radius", 20., 1., 256.),
                ("Strength", 1., 0., 10.),
            ],
            Self::Pixelate => &[("Pixel size", 8., 1., 512.)],
            Self::Dilate => &[("Distance", 1., -64., 64.)],
            Self::Lens => &[("Distortion", 0., -1., 1.), ("Dispersion", 0., 0., 0.25)],
            Self::Transform => &[
                ("X", 0., -8192., 8192.),
                ("Y", 0., -8192., 8192.),
                ("Angle", 0., -360., 360.),
                ("Scale", 1., 0.001, 100.),
            ],
            Self::Translate | Self::Displace => {
                &[("X", 0., -8192., 8192.), ("Y", 0., -8192., 8192.)]
            }
            Self::Rotate => &[("Angle", 0., -360., 360.)],
            Self::Scale => &[("X", 1., 0.001, 100.), ("Y", 1., 0.001, 100.)],
            Self::Crop => &[
                ("Left", 0., 0., 1.),
                ("Right", 1., 0., 1.),
                ("Bottom", 0., 0., 1.),
                ("Top", 1., 0., 1.),
            ],
            Self::BoxMask | Self::Ellipse => &[
                ("X", 0.5, 0., 1.),
                ("Y", 0.5, 0., 1.),
                ("Width", 0.5, 0.001, 2.),
                ("Height", 0.5, 0.001, 2.),
                ("Feather", 0.01, 0., 1.),
            ],
            Self::Key | Self::DiffKey => &[("Tolerance", 0.15, 0., 2.), ("Falloff", 0.1, 0., 2.)],
            Self::LumaKey => &[("Low", 0., 0., 1.), ("High", 1., 0., 1.)],
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Compositor {
    pub op: Op,
    pub values: [f32; 5],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scalar_inputs: Vec<f32>,
    pub(super) colors: [[f32; 3]; 3],
    pub(super) mode: usize,
    pub(super) pass: Pass,
    pub(super) path: PathBuf,
    pub(super) format: super::Format,
    pub(super) sequence: bool,
    #[serde(default, alias = "blender", skip_serializing_if = "Option::is_none")]
    pub(super) catalog: Option<Box<super::native::Parameters>>,
}

impl Compositor {
    pub fn new(op: Op) -> Self {
        let mut values = [0.; 5];
        for (v, (_, default, ..)) in values.iter_mut().zip(op.controls()) {
            *v = *default;
        }
        let first = match op {
            Op::Color => [1.; 3],
            Op::Key => [0., 1., 0.],
            _ => [0.; 3],
        };
        Self {
            op,
            values,
            scalar_inputs: op.catalog_channels().map(|(_, _, value)| value).collect(),
            colors: [first, [1.; 3], [1.; 3]],
            mode: 0,
            pass: Pass::Combined,
            path: PathBuf::new(),
            format: super::Format::Png,
            sequence: false,
            catalog: match op {
                Op::Catalog(id) => Some(Box::new(super::native::Parameters::new(id))),
                _ => None,
            },
        }
    }
    pub fn valid(&self) -> bool {
        self.valid_backend()
            && self.scalar_inputs.len() == self.op.catalog_channels().count()
            && self.scalar_inputs.iter().all(|v| v.is_finite())
            && self.mode < self.op.modes().len().max(1)
            && self.values.iter().all(|v| v.is_finite())
            && self
                .values
                .iter()
                .zip(self.op.controls())
                .all(|(v, (_, _, lo, hi))| v >= lo && v <= hi)
            && self.colors.iter().flatten().all(|v| (0.0..=1.).contains(v))
    }
}
pub(super) fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        Err("Render cancelled".into())
    } else {
        Ok(())
    }
}

pub(super) fn process(
    [w, h]: [u32; 2],
    stop: &AtomicBool,
    pixel: impl Fn(u32, u32) -> Vec4 + Sync,
) -> Result<Image, String> {
    check(stop)?;
    let mut out = Rgba32FImage::new(w, h);
    out.par_chunks_mut(w as usize * 4)
        .enumerate()
        .try_for_each(|(y, row)| {
            check(stop)?;
            for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *p = pixel(x as u32, y as u32)
                    .to_array()
                    .map(|v| if v.is_finite() { v } else { 0. });
            }
            Ok::<_, String>(())
        })?;
    Ok(Arc::new(out))
}
pub(super) fn get(img: &Rgba32FImage, x: u32, y: u32) -> Vec4 {
    Vec4::from(img.get_pixel(x, y).0)
}
pub(super) fn sample(img: &Rgba32FImage, p: Vec2) -> Vec4 {
    if !p.is_finite()
        || p.x < -1.
        || p.y < -1.
        || p.x >= img.width() as f32
        || p.y >= img.height() as f32
    {
        return Vec4::ZERO;
    }
    let [x, y] = p.floor().to_array().map(|v| v as i32);
    let at = |x: i32, y: i32| {
        img.get_pixel_checked(x as u32, y as u32)
            .map_or(Vec4::ZERO, |c| Vec4::from(c.0))
    };
    let f = p - p.floor();
    at(x, y)
        .lerp(at(x + 1, y), f.x)
        .lerp(at(x, y + 1).lerp(at(x + 1, y + 1), f.x), f.y)
}
pub(super) fn luma(c: Vec4) -> f32 {
    c.truncate().dot(Vec3::new(0.2126, 0.7152, 0.0722))
}
pub(super) fn gray(v: f32) -> Vec4 {
    Vec3::splat(v).extend(1.)
}
pub(super) fn div(a: f32, b: f32) -> f32 {
    if b.abs() < 1e-8 { 0. } else { a / b }
}
pub(super) fn ramp(x: f32, a: f32, b: f32) -> f32 {
    if a == b {
        f32::from(x >= b)
    } else {
        ((x - a) / (b - a)).clamp(0., 1.)
    }
}
pub(super) fn hsv(c: Vec3, h: f32, s: f32, v: f32) -> Vec3 {
    let max = c.max_element();
    let d = max - c.min_element();
    let hue = if max == c.x {
        div(c.y - c.z, d)
    } else if max == c.y {
        2. + div(c.z - c.x, d)
    } else {
        4. + div(c.x - c.y, d)
    };
    Vec3::from([0., 4., 2.].map(|i| {
        let val = ((hue + h / 60. + i).rem_euclid(6.) - 3.).abs() - 1.;
        (max - d * s * (1. - val.clamp(0., 1.))) * v
    }))
}

// Three separable box passes approximate a Gaussian in linear time independent
// of radius. Accumulate premultiplied colors to avoid dark transparent edges.
pub(super) fn blur(src: &Image, radius: f32, stop: &AtomicBool) -> Result<Image, String> {
    let r = (radius * 0.5).round() as i32;
    if r == 0 {
        return Ok(src.clone());
    }
    let mut current = src.clone();
    for pass in 0..6 {
        let (w, h) = current.dimensions();
        let mut next = Rgba32FImage::new(h, w);
        next.par_chunks_mut(h as usize * 4)
            .enumerate()
            .try_for_each(|(x, row)| {
                check(stop)?;
                let at = |y: i32| {
                    let p = get(&current, x as u32, y.clamp(0, h as i32 - 1) as u32);
                    if pass == 0 {
                        (p.truncate() * p.w).extend(p.w)
                    } else {
                        p
                    }
                };
                let mut sum = (-r..=r).map(at).sum::<Vec4>();
                for (i, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let value = sum / (r * 2 + 1) as f32;
                    *p = if pass == 5 {
                        (value.truncate() / value.w.max(1e-6)).extend(value.w)
                    } else {
                        value
                    }
                    .into();
                    sum += at(i as i32 + r + 1) - at(i as i32 - r);
                }
                Ok::<_, String>(())
            })?;
        current = Arc::new(next);
    }
    Ok(current)
}

pub(super) fn apply(
    c: &Compositor,
    inputs: &[Option<Image>],
    size: [u32; 2],
    stop: &AtomicBool,
) -> Result<Image, String> {
    use Op::*;
    check(stop)?;
    let input = |i: usize| inputs.get(i).and_then(Option::as_ref);
    let src = input(0);
    if c.op == Op::Image {
        if c.path.as_os_str().is_empty() {
            return Err("Choose an image in the Image node".into());
        }
        let mut reader = image::ImageReader::open(&c.path).map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let img = reader.decode().map_err(|e| e.to_string())?;
        return Ok(match img {
            image::DynamicImage::ImageRgba32F(_) | image::DynamicImage::ImageRgb32F(_) => {
                Arc::new(img.into_rgba32f())
            }
            _ => linear(&img.into_rgba8(), stop)?,
        });
    }
    let size = src.map_or(size, |s| [s.width(), s.height()]);
    let [w, h] = size;
    let dims = Vec2::new(w as f32, h as f32);
    let [a, b, d, e, f] = c.values;
    let mode = c.mode;
    let [col, second, third] = c.colors.map(Vec3::from);
    if c.op.inputs() > 0 && src.is_none() {
        return Err(format!(
            "Connect the {} input on {}",
            c.op.socket(0),
            c.op.name()
        ));
    }
    if matches!(c.op, Mix | Over | Displace | DiffKey | Split) && input(1).is_none() {
        return Err(format!("Connect both images on {}", c.op.name()));
    }
    if c.op == ZCombine && (1..4).any(|i| input(i).is_none()) {
        return Err("Connect both images and their depth passes to Z Combine".into());
    }
    if c.op.terminal() {
        return Ok(src.unwrap().clone());
    }
    if c.op == Blur {
        return blur(src.unwrap(), a, stop);
    }
    let glow = if c.op == Glare {
        let bright = process(size, stop, |x, y| {
            let p = get(src.unwrap(), x, y);
            (p.truncate() * ramp(luma(p), a, a + 0.25) * p.w).extend(1.)
        })?;
        Some(blur(&bright, b, stop)?)
    } else {
        None
    };
    let (low, high) = if c.op == Normalize {
        src.unwrap()
            .pixels()
            .map(|p| luma(p.0.into()))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    } else {
        (0., 1.)
    };
    let angle = if c.op == Rotate { a } else { d };
    let rot = glam::Mat2::from_angle(angle.to_radians());
    process(size, stop, |x, y| {
        let pos = Vec2::new(x as f32, y as f32);
        let uv = (pos + Vec2::splat(0.5)) / dims;
        let center = (dims - Vec2::ONE) * 0.5;
        let at = |i: usize, default: f32| {
            input(i).map_or_else(
                || gray(default),
                |im| {
                    if im.dimensions() == (w, h) {
                        get(im, x, y)
                    } else {
                        get(
                            im,
                            (uv.x * im.width() as f32) as u32,
                            (uv.y * im.height() as f32) as u32,
                        )
                    }
                },
            )
        };
        let p = at(0, 0.);
        let rgb = p.truncate();
        let ch = |fun: &dyn Fn(f32) -> f32| Vec3::from(rgb.to_array().map(fun)).extend(p.w);
        let near = |dx: i32, dy: i32| {
            get(
                src.unwrap(),
                (x as i32 + dx).clamp(0, w as i32 - 1) as u32,
                (y as i32 + dy).clamp(0, h as i32 - 1) as u32,
            )
        };
        let remap = |v: Vec2| sample(src.unwrap(), center + v);
        match c.op {
            Color => col.extend(1.),
            Value => gray(a),
            IdMask => gray(f32::from(p.x.round() == a.round() && p.w > 0.)),
            Clamp => ch(&|v| v.clamp(a.min(b), a.max(b))),
            Split => {
                if uv[mode] < a {
                    p
                } else {
                    at(1, 0.)
                }
            }
            ZCombine => {
                let da = at(1, 0.);
                let db = at(3, 0.);
                if db.w > 0. && (da.w == 0. || db.x < da.x) {
                    at(2, 0.)
                } else {
                    p
                }
            }
            Spill => {
                let mut out = p;
                let i = (mode + 1) % 3;
                let limit = (p[(i + 1) % 3] + p[(i + 2) % 3]) * 0.5;
                out[i] -= (p[i] - limit).max(0.) * a;
                out
            }
            Mix | Over => {
                let q = at(1, 0.);
                let t = a * luma(at(2, 1.)).clamp(0., 1.);
                if c.op == Over {
                    let alpha = q.w * t;
                    let back = p.w * (1. - alpha);
                    return ((rgb * back + q.truncate() * alpha) / (alpha + back).max(1e-8))
                        .extend(alpha + back);
                }
                let mixed = Vec4::from(std::array::from_fn(|i| {
                    let (u, v) = (p[i], q[i]);
                    match mode {
                        1 => u + v,
                        2 => u - v,
                        3 => u * v,
                        4 => 1. - (1. - u) * (1. - v),
                        5 => (u - v).abs(),
                        6 => u.min(v),
                        7 => u.max(v),
                        8 => div(u, v),
                        9 => {
                            if u < 0.5 {
                                2. * u * v
                            } else {
                                1. - 2. * (1. - u) * (1. - v)
                            }
                        }
                        _ => v,
                    }
                }));
                p.lerp(mixed, t).truncate().extend(p.w)
            }
            SetAlpha => rgb.extend(luma(at(1, a)).clamp(0., 1.)),
            Balance => Vec3::from(std::array::from_fn(|i| {
                ((rgb[i] + col[i] * (1. - rgb[i])) * third[i])
                    .max(0.)
                    .powf(1. / second[i].max(0.01))
            }))
            .extend(p.w),
            Exposure => (rgb * a.exp2()).extend(p.w),
            Gamma => ch(&|v| v.max(0.).powf(a)),
            Contrast => ch(&|v| (v - 0.5) * (1. + b / 100.) + 0.5 + a / 100.),
            Invert => ch(&|v| v + (1. - 2. * v) * a),
            Hsv => hsv(rgb, a, b, d).extend(p.w),
            Curves => {
                let mut out = p;
                for i in 0..3 {
                    if mode != 0 && mode != i + 1 {
                        continue;
                    }
                    let t = p[i] * 4.;
                    let k = (t as usize).min(3);
                    out[i] = c.values[k] + (t - k as f32) * (c.values[k + 1] - c.values[k]);
                }
                out
            }
            Posterize => ch(&|v| (v * (a.round() - 1.)).round() / (a.round() - 1.)),
            Grayscale => gray(luma(p)),
            Ramp => col.lerp(second, ramp(luma(p), a, b)).extend(p.w),
            Math => {
                let (u, v) = (luma(p), luma(at(1, a)));
                gray(match mode {
                    1 => u - v,
                    2 => u * v,
                    3 => div(u, v),
                    4 => u.powf(v),
                    5 => u.min(v),
                    6 => u.max(v),
                    7 => f32::from(u < v),
                    8 => f32::from(u > v),
                    9 => u % v,
                    10 => u.abs(),
                    11 => u.sin(),
                    12 => u.cos(),
                    13 => u.sqrt(),
                    14 => u.round(),
                    _ => u + v,
                })
            }
            MapRange => gray(d + (e - d) * div(luma(p) - a, b - a)),
            Normalize => gray(div(luma(p) - low, high - low)),
            Separate => gray(p[mode]),
            Combine => Vec4::new(luma(p), luma(at(1, 0.)), luma(at(2, 0.)), luma(at(3, 1.))),
            Alpha => {
                if mode == 0 {
                    (rgb * p.w).extend(p.w)
                } else {
                    (rgb / p.w.max(1e-8)).extend(p.w)
                }
            }
            Denoise => {
                let mut sum = Vec3::ZERO;
                let mut total = 0.;
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        let q = near(dx, dy);
                        let weight = (-q.distance_squared(p) / (2. * a * a)
                            - 0.25 * (dx * dx + dy * dy) as f32)
                            .exp();
                        sum += q.truncate() * weight;
                        total += weight;
                    }
                }
                rgb.lerp(sum / total, b).extend(p.w)
            }
            Glare => (rgb + get(glow.as_ref().unwrap(), x, y).truncate() * d).extend(p.w),
            Filter => {
                let (l, r, u, v) = (near(-1, 0), near(1, 0), near(0, -1), near(0, 1));
                let lap = p * 4. - l - r - u - v;
                let result = match mode {
                    1 => (l + r + u + v + p * 4.) / 8.,
                    2 => {
                        let (tl, tr, bl, br) = (near(-1, -1), near(1, -1), near(-1, 1), near(1, 1));
                        gray(
                            luma(tl + bl - tr - br + (l - r) * 2.)
                                .hypot(luma(tl + tr - bl - br + (u - v) * 2.)),
                        )
                    }
                    3 => gray(0.5) + near(1, 1) - near(-1, -1),
                    4 => lap.abs(),
                    _ => p + lap,
                };
                p.lerp(result, a).truncate().extend(p.w)
            }
            Pixelate => {
                let k = a.round() as u32;
                get(
                    src.unwrap(),
                    (x / k * k + k / 2).min(w - 1),
                    (y / k * k + k / 2).min(h - 1),
                )
            }
            Dilate => {
                let mut q = p;
                let k = a.abs().round() as i32;
                for j in -k..=k {
                    for i in -k..=k {
                        if i * i + j * j <= k * k {
                            q = if a > 0. {
                                q.max(near(i, j))
                            } else {
                                q.min(near(i, j))
                            };
                        }
                    }
                }
                q
            }
            Lens => {
                let v = pos - center;
                let radius = (v / dims).length_squared() * 2.;
                let warp = |s: f32| remap(v * (1. + radius * s));
                let mut q = warp(a);
                if b != 0. {
                    q.x = warp(a + b).x;
                    q.z = warp(a - b).z;
                }
                q
            }
            Transform => remap(rot * (pos - center - Vec2::new(a, -b)) / e),
            Translate => remap(pos - center - Vec2::new(a, -b)),
            Rotate => remap(rot * (pos - center)),
            Scale => remap((pos - center) / Vec2::new(a, b)),
            Displace => {
                let v = at(1, 0.);
                remap(pos - center - Vec2::new(v.x * a, -v.y * b))
            }
            Crop => {
                if uv.x >= a && uv.x <= b && 1. - uv.y >= d && 1. - uv.y <= e {
                    p
                } else {
                    Vec4::ZERO
                }
            }
            Flip => get(
                src.unwrap(),
                if mode == 1 { x } else { w - 1 - x },
                if mode == 0 { y } else { h - 1 - y },
            ),
            BoxMask | Ellipse => {
                let v = (uv - Vec2::new(a, 1. - b)).abs() * 2. / Vec2::new(d, e);
                let r = if c.op == Ellipse {
                    v.length()
                } else {
                    v.max_element()
                };
                gray(1. - ramp(r, 1. - f, 1.))
            }
            Key | DiffKey => {
                let key = if c.op == Key {
                    col
                } else {
                    at(1, 0.).truncate()
                };
                rgb.extend(p.w * ramp(rgb.distance(key), a, a + b))
            }
            LumaKey => rgb.extend(p.w * ramp(luma(p), a, b)),
            Composite | Viewer | File | Blur | Pass | Op::Image | Catalog(_) => unreachable!(),
        }
    })
}
pub(super) fn linear(img: &image::RgbaImage, stop: &AtomicBool) -> Result<Image, String> {
    let lut: [f32; 256] =
        std::array::from_fn(|i| eframe::egui::ecolor::linear_f32_from_gamma_u8(i as u8));
    process([img.width(), img.height()], stop, |x, y| {
        let [r, g, b, a] = img.get_pixel(x, y).0;
        Vec4::new(
            lut[r as usize],
            lut[g as usize],
            lut[b as usize],
            a as f32 / 255.,
        )
    })
}
pub(super) fn display(img: &Rgba32FImage) -> image::RgbaImage {
    let mut out = image::RgbaImage::new(img.width(), img.height());
    out.par_chunks_mut(4)
        .zip(img.par_chunks(4))
        .for_each(|(p, s)| {
            for i in 0..3 {
                p[i] = eframe::egui::ecolor::gamma_u8_from_linear_f32(s[i].clamp(0., 1.));
            }
            p[3] = (s[3] * 255.).round() as u8;
        });
    out
}
