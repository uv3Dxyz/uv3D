use super::{ObjMesh, Primitive};
use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod knots;
pub(crate) use knots::KnotInsertion;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CurveDomain {
    Point,
    Spline,
}

impl CurveDomain {
    pub fn name(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Spline => "Spline",
        }
    }
}

#[derive(Clone, Copy)]
pub enum ControlEdit {
    Insert(u32),
    InsertRange { first: u32, count: u32 },
    Remove(u32),
    RemoveSpline,
}

impl ControlEdit {
    pub fn remap(self, index: u32) -> Option<u32> {
        match self {
            Self::Insert(i) => index.checked_add(u32::from(index >= i)),
            Self::InsertRange { first, count } => {
                index.checked_add(if index >= first { count } else { 0 })
            }
            Self::Remove(i) if i != index => Some(index - u32::from(index > i)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplineType {
    Bezier,
    Polyline,
    Nurbs,
    BSpline,
}

impl SplineType {
    pub const ALL: [Self; 4] = [Self::Bezier, Self::Polyline, Self::Nurbs, Self::BSpline];

    pub fn name(self) -> &'static str {
        match self {
            Self::Bezier => "Bézier",
            Self::Polyline => "Polyline",
            Self::Nurbs => "NURBS",
            Self::BSpline => "B-Spline",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CurvePrimitive {
    Circle { radius: f32, resolution: u32 },
    Line { start: [f32; 3], end: [f32; 3] },
}

impl CurvePrimitive {
    pub const RADIUS: f32 = 1.;
    pub const RESOLUTION: u32 = 32;
    pub const START: [f32; 3] = [0.; 3];
    pub const END: [f32; 3] = [0., 0., 1.];
    pub const CIRCLE: Self = Self::Circle {
        radius: Self::RADIUS,
        resolution: Self::RESOLUTION,
    };
    pub const LINE: Self = Self::Line {
        start: Self::START,
        end: Self::END,
    };
    pub const RADIUS_RANGE: std::ops::RangeInclusive<f32> = 0.0..=10000.;
    pub const RESOLUTION_RANGE: std::ops::RangeInclusive<u32> = 3..=Spline::MAX_POINTS as u32;

    pub fn valid(self) -> bool {
        match self {
            Self::Circle { radius, resolution } => {
                Self::RADIUS_RANGE.contains(&radius) && Self::RESOLUTION_RANGE.contains(&resolution)
            }
            Self::Line { start, end } => [start, end]
                .into_iter()
                .all(|p| Vec3::from(p).length().is_finite()),
        }
    }

    pub fn spline(self) -> Spline {
        match self {
            Self::Circle { radius, resolution } => {
                // Each point contributes one side. The cyclic spline closes the seam.
                let step = std::f64::consts::TAU / f64::from(resolution);
                Spline::polyline(
                    (0..resolution).map(|i| {
                        let (sin, cos) = (f64::from(i) * step).sin_cos();
                        [radius * cos as f32, radius * sin as f32, 0.]
                    }),
                    true,
                )
            }
            Self::Line { start, end } => Spline::polyline([start, end], false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlPoint {
    pub position: [f32; 3],
    // Handle offsets are relative to the anchor, so translations preserve tangents.
    pub left: [f32; 3],
    pub right: [f32; 3],
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spline {
    pub kind: SplineType,
    pub points: Vec<ControlPoint>,
    pub cyclic: bool,
    pub degree: u32,
    pub resolution: u32,
    // Control indices of NURBS knots with full degree multiplicity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corners: Vec<u32>,
    // Distinct knot values, including the end of the period. Empty is uniform.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breaks: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    // Persistent local slots keep attribute keys stable when deleting other splines.
    pub splines: Vec<(usize, Arc<Spline>)>,
    next: usize,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub materials: std::collections::BTreeMap<usize, crate::graph::Material>,
}

impl Curve {
    pub fn add(&mut self, kind: SplineType) {
        self.push(Spline::new(kind));
    }

    pub fn push(&mut self, spline: Spline) -> usize {
        let slot = self.next;
        self.splines.push((slot, Arc::new(spline)));
        self.next += 1;
        slot
    }

    pub fn valid(&self) -> bool {
        self.next < usize::MAX
            && self
                .materials
                .iter()
                .all(|(slot, m)| *slot < self.next && m.valid())
            && self
                .splines
                .iter()
                .all(|(id, s)| *id < self.next && s.valid())
            && self.splines.windows(2).all(|pair| pair[0].0 < pair[1].0)
    }
}

impl Spline {
    pub const MAX_POINTS: usize = 4096;
    pub const MAX_DEGREE: u32 = 6;
    pub const MAX_RESOLUTION: u32 = 64;

    pub fn new(kind: SplineType) -> Self {
        let z = match kind {
            SplineType::Bezier => 1.8,
            SplineType::Polyline => 0.6,
            SplineType::Nurbs => -0.6,
            SplineType::BSpline => -1.8,
        };
        let points = [0., 0.52, 0., -0.52, 0.]
            .into_iter()
            .enumerate()
            .map(|(i, dz)| {
                let slope = [0.28, 0., -0.28, 0., 0.28][i];
                ControlPoint {
                    position: [(i as f32 - 2.) * 1.25, 0., z + dz],
                    left: [-0.42, 0., -slope],
                    right: [0.42, 0., slope],
                    weight: if kind == SplineType::Nurbs && i == 1 {
                        3.
                    } else {
                        1.
                    },
                }
            })
            .collect();
        Self {
            kind,
            points,
            cyclic: false,
            degree: 3,
            resolution: 16,
            corners: Vec::new(),
            breaks: Vec::new(),
        }
    }

    pub fn polyline(positions: impl IntoIterator<Item = [f32; 3]>, cyclic: bool) -> Self {
        let points: Vec<_> = positions
            .into_iter()
            .map(|position| ControlPoint {
                position,
                left: [0.; 3],
                right: [0.; 3],
                weight: 1.,
            })
            .collect();
        Self {
            kind: SplineType::Polyline,
            cyclic,
            resolution: 1,
            corners: Vec::new(),
            breaks: Vec::new(),
            degree: 3.min(points.len().saturating_sub(1) as u32),
            points,
        }
    }

    pub fn max_degree(&self) -> u32 {
        Self::MAX_DEGREE.min(self.points.len().saturating_sub(1) as u32)
    }

    pub fn point_limit(&self) -> usize {
        if self.kind == SplineType::Polyline {
            // Mesh to Curve can trace long, unsampled edge loops. A polyline
            // emits just one vertex per control regardless of resolution.
            wgpu::Limits::default().max_buffer_size as usize / size_of::<super::Vertex>()
        } else {
            Self::MAX_POINTS
        }
    }

    pub fn valid(&self) -> bool {
        (2..=self.point_limit()).contains(&self.points.len())
            && (1..=self.max_degree()).contains(&self.degree)
            && (1..=Self::MAX_RESOLUTION).contains(&self.resolution)
            && self.valid_corners()
            && self.points.iter().all(|p| {
                (0.001..=1000.).contains(&p.weight)
                    && [p.position, p.left, p.right]
                        .into_iter()
                        .flatten()
                        .all(f32::is_finite)
            })
    }

    // Only the control polygon participates in selection, masks and deformation.
    // Sampling resolution and opening/closing the path never renumber its points.
    pub fn controls(&self) -> Primitive {
        let positions = self.points.iter().map(|p| p.position).collect();
        let edges = (1..self.points.len() as u32).map(|i| [i - 1, i]).collect();
        let mesh = ObjMesh::generated(positions, vec![], edges, vec![], vec![])
            .expect("valid spline control polygon");
        Primitive::Obj(Some(Arc::new(mesh)))
    }

    pub fn mesh_vertex_count(&self) -> usize {
        let n = self.points.len();
        if self.kind == SplineType::Polyline {
            return n;
        }
        self.spans() * self.resolution as usize + usize::from(!self.cyclic)
    }

    pub fn sample_field(&self, values: impl Iterator<Item = f32>) -> Vec<f32> {
        let controls = values.map(Vec3::splat).collect::<Vec<_>>();
        self.evaluate(&controls, false)
            .into_iter()
            .map(|p| p.x)
            .collect()
    }

    pub fn sample(&self, controls: &[Vec3]) -> Vec<Vec3> {
        self.evaluate(controls, true)
    }

    pub fn sample_weights(&self, values: &[super::Vertex]) -> Vec<f32> {
        self.sample_field(values.iter().map(|p| p.weight))
    }

    pub fn sample_colors(&self, values: &[super::Vertex]) -> Vec<Vec3> {
        let rgb: Vec<_> = values
            .iter()
            .map(|v| {
                let [r, g, b, _] = v.preview;
                Vec3::new(r as f32, g as f32, b as f32)
            })
            .collect();
        self.evaluate(&rgb, false)
    }

    // Branch attachments interpolate the displayed segments. Evaluate only
    // the requested segment endpoints, using the same basis as the viewport.
    pub(crate) fn path_sampler<'a>(
        &'a self,
        deformed: Option<&'a [Vec3]>,
    ) -> impl Fn(usize) -> Vec3 + 'a {
        let knots = self.custom_knots();
        let steps = self.resolution as usize;
        let end = self.mesh_vertex_count() - usize::from(!self.cyclic);
        let control = move |i: usize| match deformed {
            Some(points) => points[i],
            None => self.points[i].position.into(),
        };
        move |i| {
            let i = if self.cyclic && i == end { 0 } else { i };
            if i == end {
                return control(self.points.len() - 1);
            }
            if self.kind == SplineType::Polyline {
                return control(i);
            }
            let span = i / steps;
            let start = knots.as_ref().map_or(span, |k| k.starts[span]);
            self.sample_in_span(
                control,
                start,
                (i % steps) as f32 / steps as f32,
                knots.as_ref(),
                true,
            )
        }
    }

    fn sample_in_span(
        &self,
        control: impl Fn(usize) -> Vec3,
        start: usize,
        t: f32,
        knots: Option<&knots::Knots>,
        geometry: bool,
    ) -> Vec3 {
        if self.kind != SplineType::Bezier {
            return self.de_boor(control, start, t, knots);
        }
        let end = (start + 1) % self.points.len();
        let a = control(start);
        let d = control(end);
        if !geometry {
            return a.lerp(d, t);
        }
        let b = a + Vec3::from(self.points[start].right);
        let c = d + Vec3::from(self.points[end].left);
        let u = 1. - t;
        a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t)
    }

    fn evaluate(&self, controls: &[Vec3], geometry: bool) -> Vec<Vec3> {
        let n = controls.len();
        if n != self.points.len() || n < 2 {
            return Vec::new();
        }
        if self.kind == SplineType::Polyline {
            let mut line = controls.to_vec();
            if self.cyclic {
                line.push(line[0]);
            }
            return line;
        }
        let steps = self.resolution as usize;
        let spans = self.spans();
        let knots = self.custom_knots();
        let mut path = Vec::with_capacity(spans * steps + 1);
        for span in 0..spans {
            let start = knots.as_ref().map_or(span, |k| k.starts[span]);
            for j in 0..steps {
                let t = j as f32 / steps as f32;
                path.push(self.sample_in_span(|i| controls[i], start, t, knots.as_ref(), geometry));
            }
        }
        path.push(if self.cyclic {
            path[0]
        } else {
            controls[n - 1]
        });
        path
    }

    // Skip zero-width spans at repeated knots. Ordinary uniform splines can
    // still compute knot values directly without storing a vector.
    // Evaluate rational splines in homogeneous coordinates before projecting.
    fn de_boor(
        &self,
        control: impl Fn(usize) -> Vec3,
        span: usize,
        t: f32,
        knots: Option<&knots::Knots>,
    ) -> Vec3 {
        let p = self.degree as usize;
        let n = self.points.len();
        let knot = |i: usize| match knots {
            Some(k) => k.values[i],
            None if self.cyclic => i as f32,
            None => i.clamp(p, n) as f32,
        };
        let lo = knot(span + p);
        let u = lo + t * (knot(span + p + 1) - lo);
        let mut d = [Vec4::ZERO; Self::MAX_DEGREE as usize + 1];
        for (i, v) in d[..=p].iter_mut().enumerate() {
            let idx = (span + i) % n;
            let w = if self.kind == SplineType::Nurbs {
                self.points[idx].weight
            } else {
                1.
            };
            *v = control(idx).extend(1.) * w;
        }
        for r in 1..=p {
            for i in (r..=p).rev() {
                let lo = knot(span + i);
                let hi = knot(span + i + 1 + p - r);
                d[i] = d[i - 1].lerp(d[i], (u - lo) / (hi - lo));
            }
        }
        d[p].truncate() / d[p].w
    }
}
