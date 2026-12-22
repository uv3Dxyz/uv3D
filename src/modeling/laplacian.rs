//! Implicit Laplacian fairing. The two operators are assembled once from
//! the evaluated polygons and reused for parameter edits and repeated solves.
use super::{
    deform::{self, Changes, ResultOf},
    *,
};
use glam::DVec3;

mod solver;
mod volume;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaplacianSmooth {
    pub factor: f32,
    pub border: f32,
    pub iterations: u32,
    pub axes: [bool; 3],
    pub preserve_volume: bool,
    pub normalized: bool,
}

impl LaplacianSmooth {
    pub const MAX_ITERATIONS: u32 = 1000;

    pub fn valid(self) -> bool {
        self.factor.is_finite()
            && self.border.is_finite()
            && self.iterations <= Self::MAX_ITERATIONS
    }
}

impl Default for LaplacianSmooth {
    fn default() -> Self {
        Self {
            factor: 0.01,
            border: 0.01,
            iterations: 1,
            axes: [true; 3],
            preserve_volume: true,
            normalized: true,
        }
    }
}

const RANGE: &str =
    "Laplacian Smooth exceeded the coordinate range. Reduce the strength or iterations.";

#[derive(Clone, Debug, Default)]
struct Row {
    border: bool,
    area: f64,
    sum: f64,
    links: Vec<(usize, f64)>,
}

impl Row {
    fn finish(&mut self) {
        self.links.sort_unstable_by_key(|&(j, _)| j);
        self.links.dedup_by(|a, b| {
            if a.0 != b.0 {
                return false;
            }
            b.1 += a.1;
            true
        });
        self.links.retain(|&(_, w)| w != 0.);
        // Corner contributions often collapse to just four neighbors.
        // Don't keep the temporary high-valence allocation in the cache.
        self.links.shrink_to_fit();
        self.sum = self.links.iter().map(|&(_, w)| w).sum();
    }

    fn strength(&self, s: LaplacianSmooth) -> f64 {
        if self.border {
            2. * f64::from(s.border)
        } else if s.normalized {
            f64::from(s.factor)
        } else if self.area > 0. {
            f64::from(s.factor) / (4. * self.area)
        } else {
            0.
        }
    }
}

#[derive(Debug)]
pub(super) struct Input {
    points: Vec<DVec3>,
    rows: Vec<Row>,
    shells: Vec<volume::Shell>,
}

impl Input {
    pub(super) fn new(parts: &[Part]) -> Self {
        let mesh = deform::evaluated(parts);
        let points: Vec<_> = mesh
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position).as_dvec3())
            .collect();
        let mut rows = vec![Row::default(); points.len()];
        let mut incidence = ahash::AHashMap::<[u32; 2], usize>::with_capacity(mesh.edges.len() / 2);
        for face in faces(&mesh) {
            for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                *incidence.entry(pair(a, b)).or_default() += 1;
            }
        }
        let mut groups = Groups((0..points.len()).collect());
        for &[a, b] in mesh.edges.as_chunks::<2>().0 {
            let count = incidence.get(&pair(a, b)).copied().unwrap_or(0);
            let (i, j) = (a as usize, b as usize);
            groups.join(i, j);
            if count == 2 {
                continue;
            }
            rows[i].border = true;
            rows[j].border = true;
            // Border curves use inverse edge length. Ignore interior chords,
            // even if both endpoints happen to be on the boundary.
            let length = points[i].distance(points[j]);
            if count <= 1 && length > 0. {
                rows[i].links.push((j, 1. / length));
                rows[j].links.push((i, 1. / length));
            }
        }
        drop(incidence);
        // Accumulate the cotangent opposite each edge of each polygon
        // corner triangle. This avoids picking a preferred quad diagonal.
        for face in faces(&mesh) {
            let n = face.len();
            for k in 0..n {
                let tri = [face[k], face[(k + 1) % n], face[(k + 2) % n]].map(|i| i as usize);
                let [a, b, c] = tri.map(|i| points[i]);
                let twice_area = (b - a).cross(c - a).length();
                if twice_area <= f64::EPSILON * (b - a).length() * (c - a).length() {
                    continue;
                }
                for v in tri {
                    rows[v].area += 0.5 * twice_area;
                }
                for t in 0..3 {
                    let i = tri[t];
                    let j = tri[(t + 1) % 3];
                    let origin = points[tri[(t + 2) % 3]];
                    let w = (points[i] - origin).dot(points[j] - origin) / (2. * twice_area);
                    if w == 0. {
                        continue;
                    }
                    if !rows[i].border {
                        rows[i].links.push((j, w));
                    }
                    if !rows[j].border {
                        rows[j].links.push((i, w));
                    }
                }
            }
        }
        for row in &mut rows {
            row.finish();
        }
        let shells = volume::closed_shells(&mesh, &points, &rows, groups);
        Self {
            points,
            rows,
            shells,
        }
    }

    fn influence(&self, parts: &[Part], mask: Option<&Attribute>) -> ResultOf<Vec<f64>> {
        let Some(mask) = mask else {
            return Ok(vec![1.; self.points.len()]);
        };
        let mut weights = vec![0.; self.points.len()];
        let mut first = 0;
        for part in parts {
            let count = part.shape.counts().0;
            if let Some(data) = mask.parts.get(&part.key) {
                for (slot, &id) in data.elements.iter().enumerate() {
                    if id >= count {
                        return Err(smooth_mesh::STALE);
                    }
                    let w = data.values.get(slot).copied().unwrap_or(1.).clamp(0., 1.);
                    weights[first + id as usize] = f64::from(w);
                }
            }
            first += count as usize;
        }
        Ok(weights)
    }

    pub(super) fn evaluate(
        &self,
        parts: &[Part],
        settings: LaplacianSmooth,
        mask: Option<&Attribute>,
    ) -> ResultOf<Changes> {
        let weights = self.influence(parts, mask)?;
        let mut system = solver::System::new(&self.rows, &weights, settings);
        if system.is_empty() {
            return Ok(Vec::new());
        }
        let mut points = self.points.clone();
        let axes = glam::BVec3::from_array(settings.axes);
        for _ in 0..settings.iterations {
            if !system.step(&mut points, axes)? {
                break;
            }
            if settings.preserve_volume {
                for shell in &self.shells {
                    shell.restore(&mut points, &weights, axes);
                }
            }
        }
        let mut changes = Vec::new();
        let mut first = 0;
        for (index, part) in parts.iter().enumerate() {
            let mut ids = Vec::new();
            let mut positions = Vec::new();
            let count = part.shape.counts().0;
            for id in 0..count {
                let i = first + id as usize;
                let p = points[i].as_vec3();
                if !p.length_squared().is_finite() {
                    return Err(RANGE);
                }
                if p != self.points[i].as_vec3() {
                    ids.push(id);
                    positions.push(p.to_array());
                }
            }
            first += count as usize;
            if !ids.is_empty() {
                changes.push((index, Deformation::replace(ids, positions)));
            }
        }
        Ok(changes)
    }
}
