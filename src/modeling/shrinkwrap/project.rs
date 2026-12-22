use super::*;
use glam::DVec3;
use smallvec::{SmallVec, smallvec};

impl Target {
    fn ray(&self, p: Vec3, axis: Vec3) -> Option<(usize, Vec2)> {
        self.tree.ray(p, axis, |i| {
            let [a, b, c] = self.points(i);
            let (u, v) = (b - a, c - a);
            let r = axis.cross(v);
            let det = u.dot(r);
            if det.abs() <= 1e-7 * u.length() * v.length() {
                return None;
            }
            let s = p - a;
            let q = s.cross(u);
            let uv = Vec2::new(s.dot(r), axis.dot(q)) / det;
            let distance = v.dot(q) / det;
            (distance >= 0. && uv.min_element() >= -1e-6 && uv.x + uv.y <= 1. + 1e-6)
                .then_some((distance, uv))
        })
    }

    pub(super) fn project(
        &self,
        p: Vec3,
        axis: Vec3,
        direction: ProjectDirection,
    ) -> Option<(usize, Vec2)> {
        if axis == Vec3::ZERO {
            return None;
        }
        match direction {
            ProjectDirection::Positive => self.ray(p, axis),
            ProjectDirection::Negative => self.ray(p, -axis),
            ProjectDirection::Both => [self.ray(p, axis), self.ray(p, -axis)]
                .into_iter()
                .flatten()
                .min_by(|&(i, a), &(j, b)| {
                    let distance = |i, uv| p.distance_squared(spatial::anchor(self.points(i), uv));
                    distance(i, a).total_cmp(&distance(j, b))
                }),
        }
    }

    // Search for a point q on this triangle with p = q + t * normal(q).
    // For a fixed signed t, the three corners move along their smooth
    // normals. Coplanarity of p and these corners is a cubic in t.
    pub(super) fn normal_project(&self, i: usize, p: Vec3) -> Option<(f32, Vec2)> {
        let tri = &self.triangles[i];
        let points = self.points(i);
        let normals = tri.ids.map(|v| {
            let n = self.normals[v as usize];
            if n == Vec3::ZERO { tri.normal } else { n }
        });
        // At a focus of the normal field all three displaced corners
        // can coincide. A nearest point already aligned with its normal
        // is the optimal solution even when the cubic is singular.
        let closest = spatial::closest(points, p);
        let n = spatial::anchor(normals, closest.bary);
        if closest.distance_sq == 0.
            || (n.length_squared() > 0.
                && closest.offset.cross(n).length_squared()
                    <= closest.distance_sq * n.length_squared() * 1e-12)
        {
            return Some((closest.distance_sq, closest.bary));
        }
        let [a, b, c] = points.map(|v| v.as_dvec3());
        let [na, nb, nc] = normals.map(|v| v.as_dvec3());
        let (u, v, r) = (b - a, c - a, p.as_dvec3() - a);
        let scale = u.length().max(v.length());
        let (u, v, r) = (u / scale, v / scale, r / scale);
        let (du, dv) = (nb - na, nc - na);
        let c0 = u.cross(v);
        let c1 = u.cross(dv) + du.cross(v);
        let c2 = du.cross(dv);
        let roots = real_roots(
            -na.dot(c2),
            r.dot(c2) - na.dot(c1),
            r.dot(c1) - na.dot(c0),
            r.dot(c0),
        );
        let mut best = None;
        let mut consider = |uv: Vec2| {
            let d = p.distance_squared(spatial::anchor(points, uv));
            if best.is_none_or(|(old, _)| d < old) {
                best = Some((d, uv));
            }
        };
        for t in roots {
            let (x, y, z) = (u + du * t, v + dv * t, r - na * t);
            if let Some(uv) = barycentric(x, y, z) {
                consider(uv);
            }
        }
        // Open edges also receive points from beyond the boundary. Their
        // closest segment point covers the limiting corner case as well.
        let corners = [Vec2::ZERO, Vec2::X, Vec2::Y];
        for j in 0..3 {
            if !tri.boundary[j] {
                continue;
            }
            let end = (j + 1) % 3;
            let edge = points[end] - points[j];
            let t = ((p - points[j]).dot(edge) / edge.length_squared()).clamp(0., 1.);
            consider(corners[j].lerp(corners[end], t));
        }
        best
    }
}

fn barycentric(u: DVec3, v: DVec3, p: DVec3) -> Option<Vec2> {
    let n = u.cross(v);
    let len = n.length_squared();
    if len < 1e-24 || p.dot(n).abs() > 1e-7 * n.length() * (1. + p.length()) {
        return None;
    }
    let x = p.cross(v).dot(n) / len;
    let y = u.cross(p).dot(n) / len;
    if x < -1e-6 || y < -1e-6 || x + y > 1. + 1e-6 {
        return None;
    }
    Some(Vec2::new(x as f32, y as f32))
}

// Solve all real roots so a folded normal field can return the nearest hit.
// Parallel vertex normals reduce the equation to a linear plane projection.
fn real_roots(a: f64, b: f64, c: f64, d: f64) -> SmallVec<[f64; 3]> {
    use std::f64::consts::TAU;
    let eps = 1e-12 * a.abs().max(b.abs()).max(c.abs()).max(d.abs());
    if a.abs() <= eps {
        if b.abs() <= eps {
            return if c.abs() <= eps {
                smallvec![]
            } else {
                smallvec![-d / c]
            };
        }
        let disc = c * c - 4. * b * d;
        if disc < 0. {
            return smallvec![];
        }
        let q = -0.5 * (c + disc.sqrt().copysign(c));
        return if q == 0. {
            smallvec![0.]
        } else {
            smallvec![q / b, d / q]
        };
    }
    let h = b / (3. * a);
    let p = c / (3. * a) - h * h;
    let q = (d / a - h * c / a) * 0.5 + h * h * h;
    let disc = q * q + p * p * p;
    let mut roots: SmallVec<[f64; 3]> = if disc > 0. {
        let w = (-q - disc.sqrt().copysign(q)).cbrt();
        smallvec![w - p / w - h]
    } else if p < 0. {
        let radius = (-p).sqrt();
        let angle = (-q / radius.powi(3)).clamp(-1., 1.).acos() / 3.;
        (0..3)
            .map(|i| 2. * radius * (angle + i as f64 * TAU / 3.).cos() - h)
            .collect()
    } else {
        smallvec![-h]
    };
    for x in &mut roots {
        for _ in 0..2 {
            let slope = (3. * a * *x + 2. * b) * *x + c;
            if slope.abs() <= eps {
                break;
            }
            *x -= (((a * *x + b) * *x + c) * *x + d) / slope;
        }
    }
    roots
}
