//! Local/global as-rigid-as-possible fitting. Keep the matrix implicit.
//! Each pin is one barycentric constraint, including on coarse graphs.
use super::*;
use contacts::Contact;
use glam::Mat3;
use smallvec::SmallVec;

struct Term {
    id: usize,
    weight: f32,
    arm: Vec3,
}

pub(super) struct Pin {
    terms: SmallVec<[Term; 3]>,
    goal: Vec3,
}

impl Pin {
    pub fn satisfied(&self, spacing: f32) -> bool {
        self.goal.length_squared() <= (spacing * 1e-6).powi(2)
    }

    pub fn new(
        rest: &[Vec3],
        controls: Option<&Controls>,
        a: Anchor,
        target: Vec3,
    ) -> ResultOf<Self> {
        let mut terms = SmallVec::<[Term; 3]>::new();
        let mut add = |id, weight, arm| {
            if let Some(t) = terms.iter_mut().find(|t| t.id == id) {
                t.weight += weight;
                t.arm += arm;
            } else {
                terms.push(Term { id, weight, arm });
            }
        };
        let goal = target - a.resolve(rest)?;
        for (i, w) in a.indices.into_iter().zip(a.weights) {
            if w == 0. {
                continue;
            }
            let i = i as usize;
            if let Some(graph) = controls {
                for &(k, v) in &graph.blend[i] {
                    let k = k as usize;
                    add(k, w * v, (rest[i] - rest[graph.ids[k]]) * (w * v));
                }
            } else {
                add(i, w, Vec3::ZERO);
            }
        }
        Ok(Self { terms, goal })
    }

    fn interpolate(&self, x: &[Vec3]) -> Vec3 {
        self.terms.iter().map(|t| t.weight * x[t.id]).sum()
    }
}

// A constant edge penalty allows a short edge to stretch much farther
// relative to its length than its neighbors. Normalize within each
// one-ring so a change in mesh density doesn't change the global scale.
pub(super) fn edge_weights(rest: &[Vec3], edges: &[[u32; 2]], adaptive: bool) -> Vec<f32> {
    if !adaptive {
        return vec![1.; edges.len()];
    }
    let mut ring = vec![(0_f32, 0_u32); rest.len()];
    let mut lengths: Vec<_> = edges
        .iter()
        .map(|&[a, b]| {
            let d = rest[a as usize].distance(rest[b as usize]);
            for i in [a, b] {
                let (total, count) = &mut ring[i as usize];
                *total += d;
                *count += 1;
            }
            d
        })
        .collect();
    let mean = |i: u32| {
        let (total, count) = ring[i as usize];
        total / count as f32
    };
    for (d, &[a, b]) in lengths.iter_mut().zip(edges) {
        let avg = 0.5 * (mean(a) + mean(b));
        *d = if avg > 0. {
            (avg / d.max(f32::MIN_POSITIVE)).clamp(0.5, 3.)
        } else {
            1.
        };
    }
    lengths
}

pub(super) struct System<'a> {
    pub edges: &'a [[u32; 2]],
    pub weights: &'a [f32],
    pub contacts: &'a [Contact],
    pub pins: &'a [Pin],
    pub smooth: f32,
    pub reference: f32,
    pub landmarks: f32,
}

impl System<'_> {
    fn multiply(&self, x: &[Vec3], out: &mut [Vec3]) {
        for (i, y) in out.iter_mut().enumerate() {
            *y = self.contacts[i].apply(x[i]);
        }
        for (&[a, b], &w) in self.edges.iter().zip(self.weights) {
            let (a, b) = (a as usize, b as usize);
            let d = (w * self.smooth) * (x[a] - x[b]);
            out[a] += d;
            out[b] -= d;
        }
        for pin in self.pins {
            let d = self.landmarks * pin.interpolate(x);
            for t in &pin.terms {
                out[t.id] += t.weight * d;
            }
        }
    }
}

pub(super) struct Solver {
    inverse: Vec<f32>,
    residual: Vec<Vec3>,
    direction: Vec<Vec3>,
    product: Vec<Vec3>,
    covariance: Vec<Mat3>,
}

impl Solver {
    pub fn new(n: usize) -> Self {
        Self {
            inverse: vec![0.; n],
            residual: vec![Vec3::ZERO; n],
            direction: vec![Vec3::ZERO; n],
            product: vec![Vec3::ZERO; n],
            covariance: vec![Mat3::ZERO; n],
        }
    }

    pub fn rotations(&mut self, state: &mut State, edges: &[[u32; 2]], weights: &[f32]) {
        self.covariance.fill(Mat3::ZERO);
        for (&[a, b], &w) in edges.iter().zip(weights) {
            let (a, b) = (a as usize, b as usize);
            let e = state.rest[a] - state.rest[b];
            let f = e + (state.delta[a] - state.delta[b]);
            let m = Mat3::from_cols(f * e.x, f * e.y, f * e.z) * w;
            self.covariance[a] += m;
            self.covariance[b] += m;
        }
        // Warm-start the polar rotation. A quaternion keeps a proper
        // rotation even on rank-deficient planar or boundary neighborhoods.
        for (q, m) in state.rotations.iter_mut().zip(&self.covariance) {
            for _ in 0..6 {
                let r = Mat3::from_quat(*q);
                let torque =
                    r.x_axis.cross(m.x_axis) + r.y_axis.cross(m.y_axis) + r.z_axis.cross(m.z_axis);
                let trace =
                    r.x_axis.dot(m.x_axis) + r.y_axis.dot(m.y_axis) + r.z_axis.dot(m.z_axis);
                let denom = trace.abs().max(torque.length()).max(f32::MIN_POSITIVE);
                let step = torque * (0.5 / denom);
                if step.length_squared() < 1e-12 {
                    break;
                }
                *q = (Quat::from_xyzw(step.x, step.y, step.z, 1.) * *q).normalize();
            }
        }
    }

    pub fn solve(&mut self, state: &mut State, s: &System<'_>) -> ResultOf<()> {
        let Self {
            inverse,
            residual,
            direction,
            product,
            ..
        } = self;
        let x = &mut state.delta;
        // Form b - Ax directly in displacement coordinates.
        for (i, c) in s.contacts.iter().enumerate() {
            inverse[i] = c.tangent + c.plane / 3.;
            residual[i] = c.apply(c.offset - x[i]);
        }
        for (&[a, b], &w) in s.edges.iter().zip(s.weights) {
            let (a, b) = (a as usize, b as usize);
            let penalty = s.smooth * w;
            inverse[a] += penalty;
            inverse[b] += penalty;
            let e = state.rest[a] - state.rest[b];
            let rotated = (state.rotations[a] * e + state.rotations[b] * e) * 0.5;
            // Blend the rotated reference with the previous iteration's
            // edges. The latter smooths the correction without flattening
            // the detail already recovered from the target.
            let d = (s.reference * penalty) * ((rotated - e) - (x[a] - x[b]));
            residual[a] += d;
            residual[b] -= d;
        }
        for pin in s.pins {
            let mut d = pin.goal - pin.interpolate(x);
            for t in &pin.terms {
                d -= state.rotations[t.id] * t.arm - t.arm;
            }
            for t in &pin.terms {
                inverse[t.id] += s.landmarks * t.weight * t.weight;
                residual[t.id] += (s.landmarks * t.weight) * d;
            }
        }
        let mut norm = 0_f64;
        for i in 0..x.len() {
            inverse[i] = if inverse[i] > 0. {
                inverse[i].recip()
            } else {
                0.
            };
            direction[i] = residual[i] * inverse[i];
            norm += residual[i].dot(direction[i]) as f64;
        }
        let tolerance = norm * 1e-9;
        for _ in 0..48 {
            if !norm.is_finite() {
                return Err("Soft alignment exceeded the coordinate range.");
            }
            if norm <= tolerance {
                break;
            }
            s.multiply(direction, product);
            let curvature = direction
                .iter()
                .zip(&*product)
                .map(|(p, q)| p.dot(*q) as f64)
                .sum::<f64>();
            if curvature <= 0. {
                break;
            }
            let alpha = (norm / curvature) as f32;
            let mut next = 0_f64;
            for i in 0..x.len() {
                x[i] += direction[i] * alpha;
                residual[i] -= product[i] * alpha;
                next += (residual[i].length_squared() * inverse[i]) as f64;
            }
            let beta = (next / norm) as f32;
            for i in 0..x.len() {
                direction[i] = residual[i] * inverse[i] + beta * direction[i];
            }
            norm = next;
        }
        Ok(())
    }
}
