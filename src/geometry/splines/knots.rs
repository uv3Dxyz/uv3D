use super::{ControlEdit, ControlPoint, Spline, SplineType, Vec3};

pub(super) struct Knots {
    pub values: Vec<f32>,
    // First contributing control for each nonempty span.
    pub starts: Vec<usize>,
}

pub(crate) struct KnotInsertion {
    pub edit: ControlEdit,
    // The local interpolation coefficients for each increase in multiplicity.
    blends: Vec<(usize, Vec<f32>)>,
}

impl KnotInsertion {
    pub fn refine_weights(&self, mut values: Vec<f32>) -> Vec<f32> {
        for (start, factors) in &self.blends {
            let n = values.len();
            let mut next = values.clone();
            next.insert(*start, 0.);
            for (j, &t) in factors.iter().enumerate() {
                let i = start + j;
                let a = values[(i - 1) % n];
                next[i % (n + 1)] = a + t * (values[i % n] - a);
            }
            values = next;
        }
        values
    }
}

impl Knots {
    fn wrap(&mut self, degree: usize, n: usize, period: f32) {
        for i in 0..degree {
            self.values[i] = self.values[n + i] - period;
            self.values[n + degree + i] = self.values[degree + i] + period;
        }
    }
}

impl Spline {
    pub fn spans(&self) -> usize {
        let n = self.points.len();
        let p = self.degree as usize;
        match self.kind {
            SplineType::Polyline | SplineType::Bezier => n - usize::from(!self.cyclic),
            _ => n - usize::from(!self.cyclic) * p - self.corners.len() * (p - 1),
        }
    }

    fn corner_range(&self) -> std::ops::Range<u32> {
        if self.kind != SplineType::Nurbs || self.degree <= 1 {
            return 0..0;
        }
        let n = self.points.len() as u32;
        if self.cyclic {
            self.degree - 1..n
        } else {
            self.degree..n - self.degree
        }
    }

    pub(super) fn valid_corners(&self) -> bool {
        let range = self.corner_range();
        self.corners.iter().all(|i| range.contains(i))
            && self
                .corners
                .windows(2)
                .all(|pair| pair[0] + self.degree <= pair[1])
            && (self.breaks.is_empty()
                || (self.kind == SplineType::Nurbs
                    && self.breaks.len() == self.spans() + 1
                    && self.breaks[0] == 0.
                    && self.breaks.windows(2).all(|p| p[0] < p[1])
                    && self.period() <= Self::MAX_POINTS as f32))
    }

    // Ordinary point edits move the indices of corners. A change of degree
    // or an opened seam may leave too few controls to support a corner.
    pub fn update_corners(&mut self, edit: Option<ControlEdit>) {
        let range = self.corner_range();
        let mut next = range.start;
        self.corners.retain_mut(|i| {
            if let Some(edit) = edit {
                let Some(new) = edit.remap(*i) else {
                    return false;
                };
                *i = new;
            }
            if *i < next || *i >= range.end {
                return false;
            }
            next = *i + self.degree;
            true
        });
        if self.kind != SplineType::Nurbs || self.breaks.len() != self.spans() + 1 {
            self.breaks.clear();
        }
    }

    pub fn period(&self) -> f32 {
        self.breaks
            .last()
            .copied()
            .unwrap_or_else(|| self.spans() as f32)
    }

    pub fn parameter(&self, span: usize) -> f32 {
        self.breaks.get(span).copied().unwrap_or(span as f32)
    }

    // The renderer samples each nonempty interval at the same resolution.
    pub fn sample_span(&self, parameter: f64) -> f64 {
        if self.breaks.is_empty() {
            return parameter;
        }
        let i = self
            .breaks
            .partition_point(|&t| f64::from(t) <= parameter)
            .saturating_sub(1)
            .min(self.spans() - 1);
        let a = f64::from(self.breaks[i]);
        i as f64 + (parameter - a) / (f64::from(self.breaks[i + 1]) - a)
    }

    pub(super) fn custom_knots(&self) -> Option<Knots> {
        (!self.corners.is_empty() || !self.breaks.is_empty()).then(|| self.knots())
    }

    pub(super) fn knots(&self) -> Knots {
        let p = self.degree as usize;
        let n = self.points.len();
        let spans = self.spans();
        let mut values = vec![0.; p];
        let mut starts = Vec::with_capacity(spans);
        let mut corners = self.corners.iter().peekable();
        for span in 0..spans {
            // A corner belongs to both neighboring spans. Repeating its
            // knot p times makes the two tangents independent.
            if corners
                .next_if(|&&i| i as usize == values.len() - 1)
                .is_some()
            {
                values.extend(std::iter::repeat_n(self.parameter(span), p - 1));
            }
            starts.push(values.len() - p);
            values.push(self.parameter(span));
        }
        values.resize(n + p + if self.cyclic { p } else { 1 }, self.period());
        let mut knots = Knots { values, starts };
        if self.cyclic {
            knots.wrap(p, n, self.period());
        }
        knots
    }

    pub fn control_parameter(&self, index: usize) -> f64 {
        let p = self.degree as usize;
        let n = self.points.len();
        let knots = self.custom_knots();
        let sum = (index + 1..=index + p)
            .map(|i| match &knots {
                Some(k) => f64::from(k.values[i]),
                None if self.cyclic => i as f64 - p as f64,
                None => (i.clamp(p, n) - p) as f64,
            })
            .sum::<f64>();
        let t = sum / p as f64;
        if self.cyclic {
            t.rem_euclid(f64::from(self.period()))
        } else {
            t
        }
    }

    // Open endpoints and linear knots already interpolate their controls.
    pub fn knot_control(&self, span: usize) -> Option<usize> {
        if self.degree == 1 || (!self.cyclic && span == 0) {
            return Some(span);
        }
        if !self.cyclic && span == self.spans() {
            return Some(self.points.len() - 1);
        }
        let extra = self.degree as usize - 1;
        // Each earlier corner added degree - 1 controls. The corresponding
        // span indices are sorted too, so drawing all markers stays subquadratic.
        let (mut lo, mut hi) = (0, self.corners.len());
        while lo < hi {
            let i = (lo + hi) / 2;
            let corner = self.corners[i] as usize;
            match corner.cmp(&(span + (i + 1) * extra)) {
                std::cmp::Ordering::Less => lo = i + 1,
                std::cmp::Ordering::Greater => hi = i,
                std::cmp::Ordering::Equal => return Some(corner),
            }
        }
        None
    }

    // Boehm insertion in homogeneous coordinates preserves the full rational
    // curve. A new parameter splits a span, an existing one only gains multiplicity.
    pub fn expose_knot(
        &mut self,
        parameter: f32,
    ) -> Result<(u32, Option<KnotInsertion>), &'static str> {
        let period = self.period();
        if self.kind != SplineType::Nurbs || !(0. ..=period).contains(&parameter) {
            return Err("Choose a knot on a NURBS spline.");
        }
        let parameter = if self.cyclic && parameter == period {
            0.
        } else {
            parameter
        };
        let span = self.sample_span(f64::from(parameter)).floor() as usize;
        let split = self.parameter(span) != parameter;
        if !split && let Some(point) = self.knot_control(span) {
            return Ok((point as u32, None));
        }
        let p = self.degree as usize;
        let count = p - usize::from(!split);
        if self.points.len() + count > Self::MAX_POINTS {
            return Err("Exposing this knot would exceed the NURBS control point limit.");
        }
        if split
            && (parameter - self.parameter(span)).min(self.parameter(span + 1) - parameter)
                < period * f32::EPSILON * 2.
        {
            return Err("Choose a point farther from the existing knot.");
        }
        let mut knots = self.knots();
        let start = knots.starts[span];
        let mut blends = Vec::with_capacity(count);
        for step in 0..count {
            let multiplicity = step + usize::from(!split);
            let n = self.points.len();
            let k = p + start + step;
            let mut next = self.points.clone();
            next.insert(k - p + 1, self.points[k - p].clone());
            let mut factors = Vec::with_capacity(p - multiplicity);
            for i in k - p + 1..=k - multiplicity {
                let lo = knots.values[i];
                let hi = knots.values[i + p];
                let alpha = (parameter - lo) / (hi - lo);
                let a = &self.points[(i - 1) % n];
                let b = &self.points[i % n];
                let (point, t) = interpolate(a, b, alpha);
                next[i % (n + 1)] = point;
                factors.push(t);
            }
            blends.push((k - p + 1, factors));
            self.points = next;
            knots.values.insert(k + 1, parameter);
            if self.cyclic {
                knots.wrap(p, n + 1, period);
            }
        }
        let edit = ControlEdit::InsertRange {
            first: (start + 1) as u32,
            count: count as u32,
        };
        if split {
            if self.breaks.is_empty() {
                self.breaks = (0..=knots.starts.len()).map(|i| i as f32).collect();
            }
            self.breaks.insert(span + 1, parameter);
        }
        for i in &mut self.corners {
            *i = edit.remap(*i).unwrap();
        }
        let point = (start + count) as u32;
        if p > 1 {
            self.corners
                .insert(self.corners.partition_point(|&i| i < point), point);
        }
        Ok((point, Some(KnotInsertion { edit, blends })))
    }
}

fn interpolate(a: &ControlPoint, b: &ControlPoint, alpha: f32) -> (ControlPoint, f32) {
    let weight = a.weight * (1. - alpha) + b.weight * alpha;
    let t = b.weight * alpha / weight;
    let blend = |x, y| Vec3::from(x).lerp(Vec3::from(y), t).to_array();
    (
        ControlPoint {
            position: blend(a.position, b.position),
            left: blend(a.left, b.left),
            right: blend(a.right, b.right),
            weight: weight.clamp(0.001, 1000.),
        },
        t,
    )
}
