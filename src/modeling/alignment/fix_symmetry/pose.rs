//! Blend the orientation of corresponding neighborhoods, then integrate
//! their edge vectors. Directly averaging the two positions contracts
//! joints when one limb is posed differently from its counterpart.
use super::*;
use glam::DMat3;

pub(super) fn needed(map: &Reflection, rest: &[DVec3]) -> bool {
    let mut mismatch = 0.;
    let mut energy = 0.;
    for (&a, &b) in rest.iter().zip(&map.vertices) {
        mismatch += a.reflect(map.normal).distance_squared(rest[b as usize]);
        energy += a.length_squared();
    }
    mismatch > 0.04 * energy
}

fn symmetric(map: &Reflection, v: &mut [DVec3]) {
    for (i, &other) in map.vertices.iter().enumerate() {
        let j = other as usize;
        if i > j {
            continue;
        }
        v[i] = (v[i] + v[j].reflect(map.normal)) * 0.5;
        v[j] = v[i].reflect(map.normal);
    }
}

// Consecutive local fits differ by a small rotation. Starting from the
// previous frame, solve the three angular normal equations directly.
// Fall back to the full quaternion fit at folds and rank-deficient rings.
fn refine(c: [[f64; 3]; 3], mut q: DQuat) -> DQuat {
    let b = DMat3::from_cols_array_2d(&c);
    for _ in 0..3 {
        let m = b * DMat3::from_quat(q).transpose();
        let torque = DVec3::new(
            m.y_axis.z - m.z_axis.y,
            m.z_axis.x - m.x_axis.z,
            m.x_axis.y - m.y_axis.x,
        );
        let trace = m.x_axis.x + m.y_axis.y + m.z_axis.z;
        if trace <= 0. {
            break;
        }
        if torque.length_squared() <= trace * trace * 1e-18 {
            return q;
        }
        let h = DMat3::IDENTITY * trace - (m + m.transpose()) * 0.5;
        if h.determinant() <= 1e-9 * trace.powi(3) {
            break;
        }
        let w = h.inverse() * torque;
        if w.length_squared() > 0.16 {
            break;
        }
        q = (DQuat::from_xyzw(w.x, w.y, w.z, 2.) * q).normalize();
        if w.length_squared() < 1e-10 {
            return q;
        }
    }
    best_rotation(c)
}

fn rotations(input: &Input, rest: &[DVec3], target: &[DVec3], previous: &[DQuat]) -> Vec<DQuat> {
    let mut cov = vec![[[0.; 3]; 3]; rest.len()];
    for &(i, j, _) in &input.bars {
        let (i, j) = (i as usize, j as usize);
        let a = rest[i] - rest[j];
        let b = target[i] - target[j];
        for k in [i, j] {
            for u in 0..3 {
                for v in 0..3 {
                    cov[k][u][v] += a[u] * b[v];
                }
            }
        }
    }
    cov.into_iter()
        .enumerate()
        .map(|(i, c)| match previous.get(i) {
            Some(&q) => refine(c, q),
            None => best_rotation(c),
        })
        .collect()
}

pub(super) fn fit(input: &Input, rest: &[DVec3], p: &mut [DVec3], s: FixSymmetry) {
    let theta = f64::from(s.joint_bias);
    let map = &input.reflection;
    let n = rest.len();
    let mirror: Vec<_> = map
        .vertices
        .iter()
        .map(|&i| rest[i as usize].reflect(map.normal))
        .collect();
    let frames: Vec<_> = rotations(input, rest, &mirror, &[])
        .into_iter()
        .enumerate()
        .map(|(i, q)| {
            // Favor local detail more strongly than the pose of that side.
            let bias = s.dominance as f64 * f64::from(map.side[i]);
            // Let the joint rotation follow the dominant side more than
            // the absolute target. This retains the bend at the elbow.
            let t = 0.5 * (1. - bias * theta);
            p[i] = rest[i].lerp(mirror[i], 0.5 * (1. - bias * 0.212));
            let r = DQuat::IDENTITY.slerp(q, t);
            (r, r * q.conjugate(), 0.5 * (1. - bias))
        })
        .collect();
    let mut degree = vec![0.; n];
    let mut residual = vec![DVec3::ZERO; n];
    for &(i, j, _) in &input.bars {
        let (i, j) = (i as usize, j as usize);
        degree[i] += 1.;
        degree[j] += 1.;
        let a = rest[i] - rest[j];
        let b = mirror[i] - mirror[j];
        let goal = |k: usize| {
            let (r, t, w) = frames[k];
            (r * a).lerp(t * b, w)
        };
        let d = (goal(i) + goal(j)) * 0.5 - (p[i] - p[j]);
        residual[i] += d;
        residual[j] -= d;
    }
    symmetric(map, &mut residual);
    let pin = (150.0 / n as f64).min(0.01);
    integrate(input, p, &degree, residual, pin, s.iterations * 24);
    // Remove residual shear in fingers and other small features. Fit a
    // rotation to each one-ring and project its preferred edge changes
    // back to the same symmetric space, favoring the dominant side.
    let mut rot = Vec::new();
    // Alternate shorter solves with frequent frame updates so a wrist
    // can turn before a position correction propagates to the fingers.
    // At equal dominance neither side anchors the solve. Keep the
    // integrated pose more strongly there to limit drift at limb tips.
    let local_pin = 0.002 + 0.006 * (1. - f64::from(s.dominance.abs()));
    for _ in 0..(s.iterations * 10).div_ceil(3) {
        if background::cancelled() {
            return;
        }
        rot = rotations(input, rest, p, &rot);
        let mut residual = vec![DVec3::ZERO; n];
        for &(i, j, _) in &input.bars {
            let (i, j) = (i as usize, j as usize);
            let e = rest[i] - rest[j];
            let d = (rot[i] * e + rot[j] * e) * 0.5 - (p[i] - p[j]);
            // Use one weight per edge so both endpoints receive equal
            // and opposite corrections, including edges touching the seam.
            let side = (map.side[i] + map.side[j]).signum();
            let step = d * (1. + f64::from(side) * f64::from(s.dominance));
            residual[i] += step;
            residual[j] -= step;
        }
        symmetric(map, &mut residual);
        integrate(input, p, &degree, residual, local_pin, 24);
    }
    // Dampen the overall drift induced by a raised limb without shifting
    // the fitted plane or favoring either half of the mesh.
    let shift = (p.iter().sum::<DVec3>() - rest.iter().sum::<DVec3>()) / n as f64;
    let drift = (shift - map.normal * shift.dot(map.normal)) * 0.48;
    for v in p {
        *v -= drift;
    }
}

fn integrate(
    input: &Input,
    p: &mut [DVec3],
    degree: &[f64],
    mut residual: Vec<DVec3>,
    pin: f64,
    iterations: u32,
) {
    let n = p.len();
    // Screened Poisson solve in the symmetric subspace. The soft
    // positional term fixes translation and retains the overall pose.
    let mut dir: Vec<_> = residual
        .iter()
        .zip(degree)
        .map(|(&v, &d)| v / (d + pin))
        .collect();
    let mut product = vec![DVec3::ZERO; n];
    let mut norm = dir
        .iter()
        .zip(&residual)
        .map(|(d, r)| d.dot(*r))
        .sum::<f64>();
    let tolerance = norm * 1e-10;
    for _ in 0..iterations {
        if norm <= tolerance || background::cancelled() {
            break;
        }
        for i in 0..n {
            product[i] = pin * dir[i];
        }
        for &(i, j, _) in &input.bars {
            let (i, j) = (i as usize, j as usize);
            let d = dir[i] - dir[j];
            product[i] += d;
            product[j] -= d;
        }
        let denom = dir
            .iter()
            .zip(&product)
            .map(|(d, v)| d.dot(*v))
            .sum::<f64>();
        if denom <= 0. {
            break;
        }
        let alpha = norm / denom;
        let mut next = 0.;
        for i in 0..n {
            p[i] += alpha * dir[i];
            residual[i] -= alpha * product[i];
            next += residual[i].length_squared() / (degree[i] + pin);
        }
        for i in 0..n {
            dir[i] = residual[i] / (degree[i] + pin) + dir[i] * (next / norm);
        }
        norm = next;
    }
    symmetric(&input.reflection, p);
}
