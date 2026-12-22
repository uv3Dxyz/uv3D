use super::{ObjMesh, Primitive};
use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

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
    Remove(u32),
    RemoveSpline,
}

impl ControlEdit {
    pub fn remap(self, index: u32) -> Option<u32> {
        match self {
            Self::Insert(i) => Some(index + u32::from(index >= i)),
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
    pub fn push_baked(&mut self, spline: Spline, material: crate::graph::Material) {
        self.materials.insert(self.next, material);
        self.splines.push((self.next, Arc::new(spline)));
        self.next += 1;
    }

    pub fn add(&mut self, kind: SplineType) {
        self.splines.push((self.next, Arc::new(Spline::new(kind))));
        self.next += 1;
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
        let spans = if self.cyclic {
            n
        } else if self.kind == SplineType::Bezier {
            n - 1
        } else {
            n - self.degree as usize
        };
        spans * self.resolution as usize + usize::from(!self.cyclic)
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
        let degree = self.degree as usize;
        let steps = self.resolution as usize;
        let spans = if self.cyclic {
            n
        } else if self.kind == SplineType::Bezier {
            n - 1
        } else {
            n - degree
        };
        let mut path = Vec::with_capacity(spans * steps + 1);
        for span in 0..spans {
            for j in 0..steps {
                let t = j as f32 / steps as f32;
                path.push(if self.kind == SplineType::Bezier {
                    let end = (span + 1) % n;
                    let a = controls[span];
                    if !geometry {
                        path.push(a.lerp(controls[end], t));
                        continue;
                    }
                    let b = a + Vec3::from(self.points[span].right);
                    let d = controls[end];
                    let c = d + Vec3::from(self.points[end].left);
                    let u = 1. - t;
                    a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t)
                } else {
                    self.de_boor(controls, span, t)
                });
            }
        }
        path.push(if self.cyclic {
            path[0]
        } else {
            controls[n - 1]
        });
        path
    }

    // Uniform knots, clamped for open paths and periodic for closed paths.
    // Evaluate rational splines in homogeneous coordinates before projecting.
    fn de_boor(&self, controls: &[Vec3], span: usize, t: f32) -> Vec3 {
        let p = self.degree as usize;
        let n = controls.len();
        let knot = |i: usize| if self.cyclic { i } else { i.clamp(p, n) } as f32;
        let u = (span + p) as f32 + t;
        let mut d = [Vec4::ZERO; Self::MAX_DEGREE as usize + 1];
        for (i, v) in d[..=p].iter_mut().enumerate() {
            let idx = (span + i) % n;
            let w = if self.kind == SplineType::Nurbs {
                self.points[idx].weight
            } else {
                1.
            };
            *v = controls[idx].extend(1.) * w;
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
