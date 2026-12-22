use super::*;

#[derive(Debug, Default)]
pub(super) struct Shell {
    vertices: Vec<usize>,
    triangles: Vec<[u32; 3]>,
    center: DVec3,
    target: f64,
}

// Measure each closed component independently, including disconnected
// islands in one OBJ. An open surface has no enclosed volume to restore.
pub(super) fn closed_shells(
    mesh: &Mesh,
    points: &[DVec3],
    rows: &[Row],
    mut groups: Groups,
) -> Vec<Shell> {
    let mut open = vec![false; points.len()];
    for (i, row) in rows.iter().enumerate() {
        if row.border || row.sum <= 0. {
            open[groups.root(i)] = true;
        }
    }
    let mut shells = Vec::<Shell>::new();
    let mut ids = vec![None; points.len()];
    for (i, &point) in points.iter().enumerate() {
        let root = groups.root(i);
        if !open[root] {
            let id = *ids[root].get_or_insert_with(|| {
                shells.push(Shell::default());
                shells.len() - 1
            });
            shells[id].vertices.push(i);
            shells[id].center += point;
        }
    }
    for &tri in mesh.indices.as_chunks::<3>().0 {
        if let Some(id) = ids[groups.root(tri[0] as usize)] {
            shells[id].triangles.push(tri);
        }
    }
    for shell in &mut shells {
        shell.center /= shell.vertices.len() as f64;
        shell.target = shell.volume(points);
    }
    shells.retain(|shell| shell.target != 0.);
    shells
}

impl Shell {
    // All volumes are signed and scaled by six. A nearby origin keeps
    // subtraction accurate for objects far from the local origin.
    fn volume(&self, points: &[DVec3]) -> f64 {
        self.triangles
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|i| points[i as usize] - self.center);
                a.dot(b.cross(c))
            })
            .sum()
    }

    pub(super) fn restore(&self, points: &mut [DVec3], weights: &[f64], axes: glam::BVec3) {
        let enabled = DVec3::select(axes, DVec3::ONE, DVec3::ZERO);
        let first = weights[self.vertices[0]];
        let amount = if self.vertices.iter().all(|&i| weights[i] == first) {
            if first == 0. {
                return;
            }
            let ratio = self.target / self.volume(points);
            if !ratio.is_finite() || ratio <= 0. {
                return;
            }
            // Scaling just one or two enabled axes changes the exponent.
            (ratio.powf(1. / enabled.element_sum()) - 1.) / first
        } else {
            self.weighted_correction(points, weights, enabled)
        };
        if amount == 0. || !amount.is_finite() {
            return;
        }
        for &i in &self.vertices {
            points[i] += (points[i] - self.center) * enabled * (amount * weights[i]);
        }
    }

    // Under a weighted radial displacement the signed volume is cubic in
    // the correction amount. Solve the small polynomial near zero instead
    // of repeatedly rescaling the mesh or moving pinned vertices.
    fn weighted_correction(&self, points: &[DVec3], weights: &[f64], enabled: DVec3) -> f64 {
        let mut coeff = [0.; 4];
        for tri in &self.triangles {
            let [a, b, c] = tri.map(|i| points[i as usize] - self.center);
            let [u, v, w] =
                tri.map(|i| (points[i as usize] - self.center) * enabled * weights[i as usize]);
            let p = b.cross(c);
            let q = v.cross(c) + b.cross(w);
            let r = v.cross(w);
            coeff[0] += a.dot(p);
            coeff[1] += a.dot(q) + u.dot(p);
            coeff[2] += a.dot(r) + u.dot(q);
            coeff[3] += u.dot(r);
        }
        let [a, b, c, d] = coeff;
        let mut t = 0.;
        let mut best = (0., (a - self.target).abs());
        for _ in 0..12 {
            let error = ((d * t + c) * t + b) * t + (a - self.target);
            if error.abs() < best.1 {
                best = (t, error.abs());
            }
            if error.abs() <= 1e-12 * self.target.abs() {
                break;
            }
            let slope = (3. * d * t + 2. * c) * t + b;
            t -= error / slope;
            if !t.is_finite() || t <= -1. {
                break;
            }
        }
        best.0
    }
}
