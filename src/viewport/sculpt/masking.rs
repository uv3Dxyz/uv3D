use super::*;
use crate::{
    graph::PaintField,
    viewport::{elements::Range, ranges},
};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMode {
    #[default]
    Brush,
    Box,
    Lasso,
    Linear,
    Radial,
}
impl MaskMode {
    pub const ALL: [Self; 5] = [
        Self::Brush,
        Self::Box,
        Self::Lasso,
        Self::Linear,
        Self::Radial,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Box => "Box",
            Self::Lasso => "Lasso",
            Self::Linear => "Linear",
            Self::Radial => "Radial",
        }
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMix {
    #[default]
    Add,
    Subtract,
    Replace,
    Intersect,
}
impl MaskMix {
    pub const ALL: [Self; 4] = [Self::Add, Self::Subtract, Self::Replace, Self::Intersect];
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Replace => "Replace",
            Self::Intersect => "Intersect",
        }
    }
    fn blend(self, old: f32, shape: f32, strength: f32, reverse: bool) -> f32 {
        let mode = if reverse {
            if self == Self::Subtract {
                Self::Add
            } else {
                Self::Subtract
            }
        } else {
            self
        };
        let full = match mode {
            Self::Replace => shape,
            Self::Intersect => old.min(shape),
            Self::Add => old.max(shape),
            Self::Subtract => old * (1. - shape),
        };
        lerp(old..=full, strength).clamp(0., 1.)
    }
}

impl Brush {
    pub fn mask_options(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for mode in MaskMode::ALL {
                ui.selectable_value(&mut self.tip.mask_mode, mode, mode.name());
            }
        });
        if self.area_mask() {
            ui.horizontal_wrapped(|ui| {
                for mix in MaskMix::ALL {
                    ui.selectable_value(&mut self.tip.mask_mix, mix, mix.name());
                }
            });
            if matches!(self.tip.mask_mode, MaskMode::Box | MaskMode::Lasso) {
                ui.add(
                    Slider::new(&mut self.tip.feather, 0.0..=250.)
                        .suffix(" px")
                        .text("Feather"),
                );
            }
            ui.checkbox(&mut self.tip.front_only, "Front faces only");
            ui.weak("Drag through the mesh. Ctrl switches between adding and subtracting.");
        }
    }

    pub fn area_mask(self) -> bool {
        self.kind == BrushKind::Mask && self.tip.mask_mode != MaskMode::Brush
    }
}
pub(super) fn guide(p: &Painter, mode: MaskMode, path: &[Pos2]) {
    let start = path[0];
    let end = *path.last().unwrap();
    let fill = Color32::from_rgba_unmultiplied(150, 124, 255, 42);
    let line = eframe::egui::Stroke::new(1.7, PURPLE);
    match mode {
        MaskMode::Box => {
            p.rect(
                Rect::from_two_pos(start, end),
                1.,
                fill,
                line,
                StrokeKind::Inside,
            );
        }
        MaskMode::Lasso => {
            p.add(Shape::closed_line(path.to_vec(), line));
        }
        MaskMode::Linear | MaskMode::Radial => {
            if mode == MaskMode::Radial {
                p.circle(start, start.distance(end), fill, line);
            }
            p.arrow(start, end - start, line);
            p.circle_filled(start, 4., PURPLE);
            p.circle_filled(end, 3., TEXT);
            let dir = (end - start).normalized().rot90() * 10.;
            p.line_segment([start - dir, start + dir], line);
            p.line_segment([end - dir, end + dir], (1., TEXT));
        }
        MaskMode::Brush => {}
    }
}

// Bin the lasso segments by screen row. A point only tests crossings in
// its row and segments close enough to affect the feather.
struct ShapeMask {
    mode: MaskMode,
    start: Pos2,
    delta: Vec2,
    bounds: Rect,
    feather: f32,
    bins: Vec<Vec<[Pos2; 2]>>,
}
impl ShapeMask {
    fn new(mode: MaskMode, path: &[Pos2], feather: f32) -> Option<Self> {
        let start = *path.first()?;
        let delta = *path.last()? - start;
        if path.len() < 2 || mode != MaskMode::Lasso && delta.length_sq() < 4. {
            return None;
        }
        let bounds = if mode == MaskMode::Lasso {
            Rect::from_points(path)
        } else {
            Rect::from_two_pos(start, start + delta)
        };
        if matches!(mode, MaskMode::Lasso | MaskMode::Box) && bounds.size().min_elem() < 1. {
            return None;
        }
        let mut shape = Self {
            mode,
            start,
            delta,
            bounds,
            feather,
            bins: vec![],
        };
        if mode == MaskMode::Lasso {
            if path.len() < 3 {
                return None;
            }
            shape
                .bins
                .resize_with(((bounds.height() / 8.) as usize + 1).min(4096), Vec::new);
            let mut a = *path.last()?;
            for &b in path {
                if a != b {
                    let lo = shape.row(a.y.min(b.y) - feather);
                    let hi = shape.row(a.y.max(b.y) + feather);
                    for bin in &mut shape.bins[lo..=hi] {
                        bin.push([a, b]);
                    }
                }
                a = b;
            }
        }
        Some(shape)
    }
    fn row(&self, y: f32) -> usize {
        (((y - self.bounds.top()) / 8.) as usize).min(self.bins.len() - 1)
    }
    fn sample(&self, pos: Pos2) -> f32 {
        let d = pos - self.start;
        let edge = match self.mode {
            MaskMode::Brush => return 0.,
            MaskMode::Linear => {
                return (1. - d.dot(self.delta) / self.delta.length_sq()).clamp(0., 1.);
            }
            MaskMode::Radial => return (1. - d.length() / self.delta.length()).clamp(0., 1.),
            MaskMode::Box => {
                if !self.bounds.contains(pos) {
                    return 0.;
                }
                (pos - self.bounds.min)
                    .min_elem()
                    .min((self.bounds.max - pos).min_elem())
            }
            MaskMode::Lasso => {
                if !self.bounds.contains(pos) {
                    return 0.;
                }
                let mut inside = false;
                let mut nearest = self.feather * self.feather;
                for &[a, b] in &self.bins[self.row(pos.y)] {
                    let v = b - a;
                    if (a.y > pos.y) != (b.y > pos.y) && pos.x < a.x + (pos.y - a.y) * v.x / v.y {
                        inside = !inside;
                    }
                    if nearest > 0. {
                        let t = ((pos - a).dot(v) / v.length_sq()).clamp(0., 1.);
                        nearest = nearest.min(pos.distance_sq(a + v * t));
                    }
                }
                if !inside {
                    return 0.;
                }
                nearest.sqrt()
            }
        };
        if self.feather <= 0. {
            return 1.;
        }
        let t = (edge / self.feather).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
}

pub(super) fn apply(
    s: &mut Sculpt,
    scene: &Scene,
    mesh: &Mesh,
    view: &View,
    brush: Brush,
    path: &[Pos2],
    mods: Modifiers,
) {
    let Some(mask) = ShapeMask::new(brush.tip.mask_mode, path, brush.tip.feather) else {
        return;
    };
    let frame = crate::modeling::symmetry_frame(scene);
    let mut transforms = vec![Mat4::IDENTITY];
    for axis in 0..3 {
        if brush.symmetry[axis] {
            let mut scale = Vec3::ONE;
            scale[axis] = -1.;
            let reflect = frame * Mat4::from_scale(scale) * frame.inverse();
            for i in 0..transforms.len() {
                transforms.push(reflect * transforms[i]);
            }
        }
    }
    let reverse = brush.tip.invert ^ (mods.ctrl || mods.command);
    for r in ranges(scene) {
        let key = &r.part.key;
        let len = r.len(Element::Vertex);
        let mut weights = s
            .surface(key)
            .map_or_else(|| vec![0.; len], |p| p.mask.dense(len));
        let matrices: Vec<_> = transforms
            .iter()
            .map(|m| {
                let model = *m * r.part.model;
                (
                    view.vp * model,
                    model.inverse().transform_vector3(view.right.cross(view.up)),
                )
            })
            .collect();
        let process = |base: usize, chunk: &mut [f32]| {
            for (i, w) in chunk.iter_mut().enumerate() {
                let v = mesh.vertices[r.first + base + i];
                let mut coverage = 0f32;
                let mut eligible = false;
                for &(vp, back) in &matrices {
                    if brush.tip.front_only && back.dot(v.normal.into()) <= 0. {
                        continue;
                    }
                    let clip = vp * Vec3::from(v.position).extend(1.);
                    if clip.w <= 0. || clip.z < 0. || clip.z > clip.w {
                        continue;
                    }
                    let pos = view.rect.center()
                        + vec2(clip.x, -clip.y) * (0.5 / clip.w) * view.rect.size();
                    if !view.rect.contains(pos) {
                        continue;
                    }
                    eligible = true;
                    coverage = coverage.max(mask.sample(pos));
                }
                if eligible {
                    *w = brush
                        .tip
                        .mask_mix
                        .blend(*w, coverage, brush.strength, reverse);
                }
            }
        };
        if len > 100_000 {
            std::thread::scope(|scope| {
                let stride = len.div_ceil(
                    std::thread::available_parallelism()
                        .map_or(1, usize::from)
                        .min(8),
                );
                for (j, chunk) in weights.chunks_mut(stride).enumerate() {
                    let f = &process;
                    scope.spawn(move || f(j * stride, chunk));
                }
            });
        } else {
            process(0, &mut weights);
        }
        let field = PaintField::from_values(&weights);
        if !field.empty() || s.surface(key).is_some() {
            s.surface_mut(key).mask = field;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub gain: f32,
    pub threshold: f32,
    pub passes: u8,
}
impl Default for Filter {
    fn default() -> Self {
        Self {
            gain: 6.,
            threshold: 0.01,
            passes: 1,
        }
    }
}
impl Filter {
    pub fn valid(self) -> bool {
        (0.1..=200.).contains(&self.gain)
            && (0.0..=1.).contains(&self.threshold)
            && (1..=20).contains(&self.passes)
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Operation {
    Cavity,
    Ridges,
    Curvature,
    Boundary,
    Grow,
    Shrink,
    Soften,
    Sharpen,
}
impl Filter {
    pub fn evaluate(
        self,
        op: Operation,
        mesh: &Mesh,
        r: Range<'_>,
        field: &PaintField<f32>,
    ) -> PaintField<f32> {
        use Operation::*;
        let n = r.len(Element::Vertex);
        let edges = &mesh.edges.as_chunks::<2>().0[r.edge..r.edge + r.len(Element::Edge)];
        let verts = &mesh.vertices[r.first..r.first + n];
        let mut counts = vec![0u32; n];
        let mut values = vec![0f32; n];
        if matches!(op, Cavity | Ridges | Curvature | Boundary) {
            for &[a, b] in edges {
                let (i, j) = (a as usize - r.first, b as usize - r.first);
                counts[i] += 1;
                counts[j] += 1;
                if op == Boundary {
                    continue;
                }
                let edge = (Vec3::from(verts[j].position) - Vec3::from(verts[i].position))
                    .normalize_or_zero();
                // Change of the normal along the edge approximates signed
                // curvature, including the bottom of symmetric creases.
                let bend = (Vec3::from(verts[j].normal) - Vec3::from(verts[i].normal)).dot(edge);
                let contribution = match op {
                    Cavity => (-bend).max(0.),
                    Ridges => bend.max(0.),
                    _ => bend.abs(),
                };
                values[i] += contribution;
                values[j] += contribution;
            }
            if op == Boundary {
                for f in r.face..r.face + r.len(Element::Face) {
                    for &i in mesh.faces.get(f) {
                        values[i as usize - r.first] += 1.;
                    }
                }
                for (v, c) in values.iter_mut().zip(counts) {
                    *v = f32::from(*v < c as f32);
                }
            } else {
                for (v, c) in values.iter_mut().zip(counts) {
                    let t = ((*v / c.max(1) as f32 - self.threshold) * self.gain).clamp(0., 1.);
                    *v = t * t * (3. - 2. * t);
                }
            }
        } else {
            values = field.dense(n);
            if op == Soften {
                for &[a, b] in edges {
                    counts[a as usize - r.first] += 1;
                    counts[b as usize - r.first] += 1;
                }
            }
            let mut next = vec![0.; n];
            for _ in 0..self.passes {
                next.copy_from_slice(&values);
                if op == Sharpen {
                    for v in &mut next {
                        *v = *v * *v * (3. - 2. * *v);
                    }
                } else {
                    for &[a, b] in edges {
                        let (a, b) = (a as usize - r.first, b as usize - r.first);
                        for (i, j) in [(a, b), (b, a)] {
                            next[i] = match op {
                                Grow => next[i].max(values[j]),
                                Shrink => next[i].min(values[j]),
                                _ => next[i] + values[j],
                            };
                        }
                    }
                    if op == Soften {
                        for (v, c) in next.iter_mut().zip(&counts) {
                            *v = (*v / (c + 1) as f32).clamp(0., 1.);
                        }
                    }
                }
                std::mem::swap(&mut values, &mut next);
            }
        }
        PaintField::from_values(&values)
    }
}
