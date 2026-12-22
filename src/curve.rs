use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Handle {
    Auto,
    #[default]
    Clamped,
    Vector,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub handle: Handle,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            handle: Handle::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub points: Vec<Point>,
    pub factor: f32,
}

struct Segment {
    a: Point,
    b: Point,
    start: f32,
    end: f32,
}

impl Segment {
    fn sample(&self, x: f32) -> f32 {
        let dx = self.b.x - self.a.x;
        let t = (x - self.a.x) / dx;
        let u = 1. - t;
        let correction = u * self.start - t * self.end;
        (self.a.y + (self.b.y - self.a.y) * t + dx * t * u * correction).clamp(0., 1.)
    }
}

impl Default for Curve {
    fn default() -> Self {
        Self {
            points: vec![Point::new(0., 0.), Point::new(1., 1.)],
            factor: 1.,
        }
    }
}

impl Curve {
    pub fn valid(&self) -> bool {
        (0.0..=1.).contains(&self.factor)
            && self.points.first().is_some_and(|p| p.x == 0.)
            && self.points.last().is_some_and(|p| p.x == 1.)
            && self.points.windows(2).all(|p| p[1].x - p[0].x >= 1e-6)
            && self.points.iter().all(|p| (0.0..=1.).contains(&p.y))
    }

    pub fn x_limits(&self, i: usize) -> std::ops::RangeInclusive<f32> {
        if i == 0 {
            return 0.0..=0.;
        }
        if i + 1 == self.points.len() {
            return 1.0..=1.;
        }
        let lo = self.points[i - 1].x;
        let hi = self.points[i + 1].x;
        (lo + 0.001).min(self.points[i].x)..=(hi - 0.001).max(self.points[i].x)
    }

    fn slope(&self, i: usize, segment: f32) -> f32 {
        let p = self.points[i];
        if i == 0 || i + 1 == self.points.len() || p.handle == Handle::Vector {
            return segment;
        }
        let left = self.points[i - 1];
        let right = self.points[i + 1];
        let tangent = (right.y - left.y) / (right.x - left.x);
        if p.handle == Handle::Auto {
            return tangent;
        }
        // Limit the two sides together so a peak or valley stays at its knot.
        let a = (p.y - left.y) / (p.x - left.x);
        let b = (right.y - p.y) / (right.x - p.x);
        if a * b <= 0. {
            0.
        } else {
            tangent.signum() * tangent.abs().min(2. * a.abs().min(b.abs()))
        }
    }

    // Cubic Hermite segments. Vector handles use the segment slope,
    // giving an exact straight line when both ends are vector handles.
    fn segment(&self, i: usize) -> Segment {
        let (a, b) = (self.points[i - 1], self.points[i]);
        let slope = (b.y - a.y) / (b.x - a.x);
        Segment {
            a,
            b,
            start: self.slope(i - 1, slope) - slope,
            end: self.slope(i, slope) - slope,
        }
    }

    pub fn sample(&self, x: f32) -> f32 {
        let x = x.clamp(0., 1.);
        self.segment(self.points.partition_point(|p| p.x < x).max(1))
            .sample(x)
    }

    // Neighboring vertices often use the same interval. Reuse its slopes
    // and only search again when a value crosses an interval boundary.
    pub fn apply_slice(&self, values: &mut [f32]) {
        let mut segment = self.segment(1);
        for value in values {
            let x = value.clamp(0., 1.);
            if x > segment.b.x || (x <= segment.a.x && segment.a.x != 0.) {
                segment = self.segment(self.points.partition_point(|p| p.x < x).max(1));
            }
            *value = (*value + self.factor * (segment.sample(x) - *value)).clamp(0., 1.);
        }
    }

    pub fn apply(&self, x: f32) -> f32 {
        (x + self.factor * (self.sample(x) - x)).clamp(0., 1.)
    }
}
