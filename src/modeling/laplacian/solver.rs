use super::*;

// Solve for displacement to avoid subtracting two large absolute positions.
// Multiplying each active row by sum(weights) / abs(strength) makes the
// implicit operator symmetric. Pinned neighbors still enter the right side.
pub(super) struct System<'a> {
    rows: &'a [Row],
    border: Vec<usize>,
    interior: Vec<usize>,
    diagonal: Vec<f64>,
    step: Vec<DVec3>,
    residual: Vec<DVec3>,
    direction: Vec<DVec3>,
    product: Vec<DVec3>,
    settings: LaplacianSmooth,
}

const FAILED: &str =
    "The Laplacian solve did not converge. Reduce Factor or Border, or enable Normalized.";

impl<'a> System<'a> {
    pub(super) fn new(rows: &'a [Row], weights: &[f64], settings: LaplacianSmooth) -> Self {
        let n = rows.len();
        let mut border = Vec::new();
        let mut interior = Vec::new();
        let mut diagonal = vec![0.; n];
        for (i, row) in rows.iter().enumerate() {
            let strength = row.strength(settings).abs() * weights[i];
            if strength == 0. || row.sum <= 0. {
                continue;
            }
            diagonal[i] = row.sum * (1. + 1. / strength);
            if row.border {
                border.push(i);
            } else {
                interior.push(i);
            }
        }
        Self {
            rows,
            border,
            interior,
            diagonal,
            settings,
            step: vec![DVec3::ZERO; n],
            residual: vec![DVec3::ZERO; n],
            direction: vec![DVec3::ZERO; n],
            product: vec![DVec3::ZERO; n],
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.border.is_empty() && self.interior.is_empty()
    }

    pub(super) fn step(&mut self, points: &mut [DVec3], axes: glam::BVec3) -> ResultOf<bool> {
        self.step.fill(DVec3::ZERO);
        // Border rows depend only on the rim. Their solved displacement
        // becomes a fixed boundary condition for the interior system.
        self.solve(points, axes, true)?;
        self.solve(points, axes, false)?;
        let mut changed = false;
        for (ids, factor) in [
            (&self.border, self.settings.border),
            (&self.interior, self.settings.factor),
        ] {
            let sign = f64::from(factor.signum());
            for &i in ids {
                let p = points[i] + sign * self.step[i];
                if !p.as_vec3().length_squared().is_finite() {
                    return Err(RANGE);
                }
                changed |= p != points[i];
                points[i] = p;
            }
        }
        Ok(changed)
    }

    // Diagonally preconditioned conjugate gradients on the enabled
    // coordinates together. All scratch arrays are reused between passes.
    fn solve(&mut self, points: &[DVec3], axes: glam::BVec3, border: bool) -> ResultOf<()> {
        let ids = if border { &self.border } else { &self.interior };
        let mut norm = 0.;
        for &i in ids {
            let mut rhs = DVec3::ZERO;
            for &(j, w) in &self.rows[i].links {
                rhs += w * ((points[j] - points[i]) + self.step[j]);
            }
            self.residual[i] = DVec3::select(axes, rhs, DVec3::ZERO);
            self.direction[i] = self.residual[i] / self.diagonal[i];
            norm += self.residual[i].dot(self.direction[i]);
        }
        if norm == 0. {
            return Ok(());
        }
        let tolerance = norm * 1e-16;
        for _ in 0..(2 * ids.len() + 4).min(512) {
            let mut denom = 0.;
            for &i in ids {
                let mut v = self.direction[i] * self.diagonal[i];
                for &(j, w) in &self.rows[i].links {
                    v -= w * self.direction[j];
                }
                self.product[i] = v;
                denom += v.dot(self.direction[i]);
            }
            if denom <= 0. || !denom.is_finite() {
                return Err(FAILED);
            }
            let alpha = norm / denom;
            let mut next = 0.;
            for &i in ids {
                self.step[i] += alpha * self.direction[i];
                self.residual[i] -= alpha * self.product[i];
                next += self.residual[i].length_squared() / self.diagonal[i];
            }
            if next <= tolerance {
                // Inactive columns in the next block must contribute zero.
                if border {
                    for &i in ids {
                        self.direction[i] = DVec3::ZERO;
                    }
                }
                return Ok(());
            }
            let beta = next / norm;
            for &i in ids {
                self.direction[i] = self.residual[i] / self.diagonal[i] + beta * self.direction[i];
            }
            norm = next;
        }
        Err(FAILED)
    }
}
