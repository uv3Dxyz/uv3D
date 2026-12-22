//! Smooth the rest shape and pose with the same weights. Store the detail
//! removed from the rest shape in local frames so it follows a bend or twist.
use super::*;
use glam::Mat3;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmoothType {
    #[default]
    Simple,
    LengthWeight,
}

impl SmoothType {
    pub const ALL: [Self; 2] = [Self::Simple, Self::LengthWeight];

    pub fn name(self) -> &'static str {
        match self {
            Self::Simple => "Simple",
            Self::LengthWeight => "Length Weight",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CorrectiveSmooth {
    pub factor: f32,
    pub iterations: u32,
    pub scale: f32,
    pub smooth_type: SmoothType,
    pub only_smooth: bool,
    pub pin_boundaries: bool,
}

impl Default for CorrectiveSmooth {
    fn default() -> Self {
        Self {
            factor: 0.5,
            iterations: 5,
            scale: 1.,
            smooth_type: SmoothType::Simple,
            only_smooth: false,
            pin_boundaries: false,
        }
    }
}

impl CorrectiveSmooth {
    pub const MAX_ITERATIONS: u32 = SmoothMesh::MAX_ITERATIONS;

    pub fn valid(self) -> bool {
        self.factor.is_finite() && self.scale.is_finite() && self.iterations <= Self::MAX_ITERATIONS
    }

    pub(super) fn rest_identity(self) -> bool {
        !self.only_smooth && self.scale == 1.
    }
}

const RANGE: &str =
    "Corrective Smooth exceeded the coordinate range. Reduce Factor, Scale or Iterations.";

#[derive(Debug)]
struct Rest {
    settings: CorrectiveSmooth,
    mask: Option<Attribute>,
    detail: Vec<Vec3>,
    local: Vec<([u32; 3], Vec3)>,
}

#[derive(Debug)]
pub(super) struct Input {
    base: super::Input,
    corners: Vec<[u32; 3]>,
    boundary: OnceLock<Vec<bool>>,
    rest: Option<Rest>,
}

impl Input {
    pub(super) fn new(parts: &[Part]) -> Self {
        // A topology operation produces a new shape and starts a fresh
        // deformation stack. Its vertex order is the rest order for this part.
        let shapes: Vec<_> = parts.iter().map(|p| p.shape.clone()).collect();
        let mesh = Mesh::join(&shapes);
        let mut corners = Vec::with_capacity(mesh.faces.corners.len());
        for face in faces(&mesh) {
            let n = face.len();
            for i in 0..n {
                corners.push([face[(i + n - 1) % n], face[i], face[(i + 1) % n]]);
            }
        }
        Self {
            base: super::Input::from_mesh(&mesh),
            corners,
            boundary: OnceLock::new(),
            rest: None,
        }
    }

    fn boundaries(&self) -> &[bool] {
        self.boundary.get_or_init(|| {
            let mut edges = ahash::AHashMap::with_capacity(self.base.neighbors.len() / 2);
            for &[_, a, b] in &self.corners {
                edges
                    .entry(pair(a, b))
                    .and_modify(|single| *single = false)
                    .or_insert(true);
            }
            let mut pinned = vec![false; self.base.points.len()];
            for ([a, b], single) in edges {
                if single {
                    pinned[a as usize] = true;
                    pinned[b as usize] = true;
                }
            }
            pinned
        })
    }

    fn rates(
        &self,
        parts: &[Part],
        s: CorrectiveSmooth,
        mask: Option<&Attribute>,
    ) -> ResultOf<Vec<(usize, f32)>> {
        let pinned = s.pin_boundaries.then(|| self.boundaries());
        let mut active = Vec::with_capacity(mask.map_or(self.base.points.len(), Attribute::count));
        let mut first = 0;
        for part in parts {
            let count = part.shape.counts().0;
            let mut add = |id: u32, weight: f32| {
                let i = first + id as usize;
                let degree = self.base.ring(i).len();
                if weight > 0. && degree > 0 && !pinned.is_some_and(|p| p[i]) {
                    active.push((i, s.factor * weight.min(1.) / degree as f32));
                }
            };
            if let Some(mask) = mask {
                if let Some(data) = mask.parts.get(&part.key) {
                    for (slot, &id) in data.elements.iter().enumerate() {
                        if id >= count {
                            return Err(STALE);
                        }
                        add(id, data.values.get(slot).copied().unwrap_or(1.));
                    }
                }
            } else {
                for id in 0..count {
                    add(id, 1.);
                }
            }
            first += count as usize;
        }
        Ok(active)
    }

    fn smooth(
        &self,
        source: &[Vec3],
        active: &[(usize, f32)],
        s: CorrectiveSmooth,
    ) -> ResultOf<Vec<Vec3>> {
        let mut points = source.to_vec();
        let mut next = Vec::with_capacity(active.len());
        for _ in 0..s.iterations {
            next.clear();
            let mut changed = false;
            for &(i, rate) in active {
                let p = points[i];
                let edges = self.base.ring(i).iter().map(|&j| points[j as usize] - p);
                let delta = match s.smooth_type {
                    SmoothType::Simple => edges.sum::<Vec3>(),
                    SmoothType::LengthWeight => {
                        // Recompute lengths every pass. The length-weighted
                        // operator uses twice the per-neighbor rate.
                        let mut total = 0.;
                        let mut weighted = Vec3::ZERO;
                        for edge in edges {
                            let length = edge.length();
                            total += length;
                            weighted += length * edge;
                        }
                        if total > 0. {
                            (weighted / total) * 2.
                        } else {
                            Vec3::ZERO
                        }
                    }
                };
                let q = p + delta * rate;
                if !q.length_squared().is_finite() {
                    return Err(RANGE);
                }
                next.push(q);
                changed |= p != q;
            }
            if !changed {
                break;
            }
            for (&(i, _), &q) in active.iter().zip(&next) {
                points[i] = q;
            }
        }
        Ok(points)
    }

    fn rest_detail(
        &mut self,
        active: &[(usize, f32)],
        mut s: CorrectiveSmooth,
        mask: Option<&Attribute>,
    ) -> ResultOf<&Rest> {
        // Scale is applied during reconstruction, independent of the pose
        // and of the smoothing that built the reference frames.
        s.scale = 1.;
        if self
            .rest
            .as_ref()
            .is_none_or(|r| r.settings != s || r.mask.as_ref() != mask)
        {
            let relaxed = self.smooth(&self.base.points, active, s)?;
            let detail: Vec<_> = self
                .base
                .points
                .iter()
                .zip(&relaxed)
                .map(|(&p, &q)| p - q)
                .collect();
            let local = self
                .corners
                .iter()
                .filter_map(|&corner| {
                    let d = detail[corner[1] as usize];
                    if d == Vec3::ZERO {
                        return None;
                    }
                    let basis = frame(&relaxed, corner)?.0;
                    Some((corner, basis.transpose() * d))
                })
                .collect();
            self.rest = Some(Rest {
                settings: s,
                mask: mask.cloned(),
                detail,
                local,
            });
        }
        Ok(self.rest.as_ref().unwrap())
    }

    pub(super) fn evaluate(
        &mut self,
        parts: &[Part],
        s: CorrectiveSmooth,
        mask: Option<&Attribute>,
    ) -> ResultOf<Changes> {
        let active = self.rates(parts, s, mask)?;
        if active.is_empty() {
            return Ok(Vec::new());
        }
        let mut pose = self.base.points.clone();
        let mut first = 0;
        for part in parts {
            for op in &part.deformations {
                op.apply(&mut pose[first..], |v| v.as_mut());
            }
            first += part.shape.counts().0 as usize;
        }
        let mut result = self.smooth(&pose, &active, s)?;
        if !s.only_smooth && s.scale != 0. {
            if pose == self.base.points {
                for &(i, _) in &active {
                    result[i] = result[i].lerp(pose[i], s.scale);
                }
            } else {
                let rest = self.rest_detail(&active, s, mask)?;
                let mut sums = vec![Vec3::ZERO; result.len()];
                let mut weights = vec![0.; result.len()];
                for &(corner, d) in &rest.local {
                    if let Some((basis, angle)) = frame(&result, corner) {
                        let i = corner[1] as usize;
                        sums[i] += basis * d * angle;
                        weights[i] += angle;
                    }
                }
                for &(i, _) in &active {
                    // A loose edge or a collapsed corner has no surface frame.
                    let d = if weights[i] > 0. {
                        sums[i] / weights[i]
                    } else {
                        rest.detail[i]
                    };
                    result[i] += s.scale * d;
                }
            }
        }
        let mut changes = Vec::new();
        let mut first = 0;
        for (index, part) in parts.iter().enumerate() {
            let end = first + part.shape.counts().0 as usize;
            if !s.rest_identity() || !part.deformations.is_empty() {
                let mut ids = Vec::new();
                let mut positions = Vec::new();
                for i in first..end {
                    if !result[i].length_squared().is_finite() {
                        return Err(RANGE);
                    }
                    if result[i] != pose[i] {
                        ids.push((i - first) as u32);
                        positions.push(result[i].to_array());
                    }
                }
                if !ids.is_empty() {
                    changes.push((index, Deformation::replace(ids, positions)));
                }
            }
            first = end;
        }
        Ok(changes)
    }
}

// Use the bisector of the two edge directions and the polygon corner
// normal. The turning angle weights each corner at a shared vertex.
fn frame(points: &[Vec3], corner: [u32; 3]) -> Option<(Mat3, f32)> {
    let [a, b, c] = corner.map(|i| points[i as usize]);
    let u = (b - a).try_normalize()?;
    let v = (c - b).try_normalize()?;
    let cross = u.cross(v);
    if cross.length_squared() <= 1e-12 {
        return None;
    }
    let tangent = (u + v).try_normalize()?;
    let normal = cross.try_normalize()?;
    let angle = cross.length().atan2(u.dot(v));
    Some((
        Mat3::from_cols(tangent, normal.cross(tangent), normal),
        angle,
    ))
}
