//! Correspondences use world space for guides and barycentric coordinates for
//! picked landmarks, so picks follow upstream deformation and rigid alignment.
use super::*;
use deform::{Changes, ResultOf};
use glam::{DQuat, DVec3, Mat4, Quat};
mod drawing;
mod fix_symmetry;
pub(super) use fix_symmetry::SymmetryCache;
pub use fix_symmetry::{FixSymmetry, SymmetryAxis};
mod soft;
pub(super) use soft::Surface;
mod symmetry;
pub(super) use drawing::DrawingCache;
pub use drawing::{DrawSurface, Drawing, SurfaceSpline};
pub(crate) use symmetry::{PairMirrors, mirror_indices, symmetry_frame};

const MAX_PAIRS: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub triangle: Option<u32>,
    pub indices: [u32; 3],
    pub weights: [f32; 3],
}

impl Anchor {
    fn on_face(triangle: usize, indices: [u32; 3], uv: Vec2) -> Self {
        let w = Vec3::new(1. - uv.x - uv.y, uv.x, uv.y).max(Vec3::ZERO);
        Self {
            triangle: Some(triangle as u32),
            indices,
            weights: (w / w.element_sum()).to_array(),
        }
    }

    pub fn vertex(index: u32) -> Self {
        Self {
            triangle: None,
            indices: [index; 3],
            weights: [1., 0., 0.],
        }
    }

    pub fn matches(self, mesh: &Mesh) -> bool {
        self.triangle
            .is_none_or(|i| mesh.indices.as_chunks::<3>().0.get(i as usize) == Some(&self.indices))
    }

    fn valid(&self) -> bool {
        self.weights.iter().all(|w| (0.0..=1.0).contains(w))
            && (self.weights.iter().sum::<f32>() - 1.).abs() < 1e-4
    }

    pub fn position(&self, mut get: impl FnMut(u32) -> Option<Vec3>) -> Option<Vec3> {
        let [a, b, c] = self.indices;
        let [x, y, z] = self.weights;
        Some(get(a)? * x + get(b)? * y + get(c)? * z)
    }

    fn resolve(self, points: &[Vec3]) -> ResultOf<Vec3> {
        self.position(|i| points.get(i as usize).copied())
            .filter(|p| p.is_finite())
            .ok_or("A landmark no longer exists. Re-pick it on the current mesh.")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointPairs {
    pub points: [Vec<Anchor>; 2],
    #[serde(default)]
    pub symmetry: [bool; 3],
    #[serde(default)]
    pub topology: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirrors: Vec<symmetry::MirrorGroup>,
}

impl PointPairs {
    pub fn valid(&self) -> bool {
        self.points
            .iter()
            .all(|side| side.len() <= MAX_PAIRS && side.iter().all(Anchor::valid))
            && self.valid_mirrors()
    }

    pub fn remove(&mut self, index: usize) {
        let range = self.unlink_group(index);
        for side in &mut self.points {
            if range.start < side.len() {
                side.drain(range.clone());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplinePairs {
    pub samples: u32,
    pub reverse: bool,
    pub phase: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawn: Vec<[SurfaceSpline; 2]>,
}

impl Default for SplinePairs {
    fn default() -> Self {
        Self {
            samples: 16,
            reverse: false,
            phase: 0.,
            drawn: Vec::new(),
        }
    }
}

impl SplinePairs {
    pub fn can_add_pair(&self) -> bool {
        self.drawn.len() < MAX_PAIRS / self.samples as usize
    }

    pub fn valid(&self) -> bool {
        (2..=256).contains(&self.samples)
            && (0.0..=1.).contains(&self.phase)
            && self.drawn.len() <= MAX_PAIRS / 2
            && self.drawn.iter().flatten().all(SurfaceSpline::valid)
    }

    fn fraction(&self, i: usize, side: usize, closed: bool) -> f32 {
        let t = i as f32 / (self.samples as usize - usize::from(!closed)) as f32;
        if side == 0 {
            return t;
        }
        let u = if self.reverse { 1. - t } else { t };
        if closed {
            (u + self.phase).rem_euclid(1.)
        } else {
            u
        }
    }

    pub fn sample(&self, a: &Scene, b: &Scene) -> ResultOf<Vec<[Vec3; 2]>> {
        if a.parts.is_empty() || b.parts.is_empty() {
            return Err("Connect floating and fixed splines.");
        }
        if a.parts.len() != b.parts.len() {
            return Err("Both inputs need the same number of splines, in corresponding order.");
        }
        let count = self.samples as usize;
        if !self.valid() || a.parts.len() > MAX_PAIRS / count {
            return Err("Reduce the number of samples or splines.");
        }
        let mut pairs = Vec::with_capacity(a.parts.len() * count);
        for (left, right) in a.parts.iter().zip(&b.parts) {
            let path = |part: &Part| -> ResultOf<_> {
                arc_sampler(part.spline_path().ok_or("Both inputs must be splines.")?)
            };
            let (source, target) = (path(left)?, path(right)?);
            let closed = left.spline.as_ref().unwrap().cyclic;
            if right.spline.as_ref().unwrap().cyclic != closed {
                return Err(
                    "Pair closed splines with closed splines and open ones with open ones.",
                );
            }
            // Closed paths already include their closing segment. Skip the duplicate seam.
            for i in 0..count {
                pairs.push([
                    source(self.fraction(i, 0, closed)),
                    target(self.fraction(i, 1, closed)),
                ]);
            }
        }
        Ok(pairs)
    }
}

fn arc_sampler(p: impl AsRef<[Vec3]>) -> ResultOf<impl Fn(f32) -> Vec3> {
    let mut lengths = vec![0.];
    for edge in p.as_ref().windows(2) {
        lengths.push(lengths.last().unwrap() + edge[0].distance(edge[1]));
    }
    let length = *lengths.last().unwrap();
    if !length.is_finite() || length <= 0. {
        return Err("Each spline must have a nonzero length.");
    }
    Ok(move |t: f32| {
        let p = p.as_ref();
        let s = t.clamp(0., 1.) * length;
        let j = lengths.partition_point(|&l| l < s).max(1);
        let d = lengths[j] - lengths[j - 1];
        if d == 0. {
            p[j]
        } else {
            p[j - 1].lerp(p[j], (s - lengths[j - 1]) / d)
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigidAlignment {
    pub translation: bool,
    pub rotation: bool,
    pub scale: bool,
}

impl Default for RigidAlignment {
    fn default() -> Self {
        Self {
            translation: true,
            rotation: true,
            scale: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Correspondences {
    Picks(PointPairs),
    Guides(Vec<[Vec3; 2]>),
}

impl Correspondences {
    fn resolve(&self, a: &[Vec3], b: &[Vec3]) -> ResultOf<Vec<[Vec3; 2]>> {
        match self {
            Self::Guides(pairs) => Ok(pairs.clone()),
            Self::Picks(data) => {
                let [left, right] = &data.points;
                if left.len() != right.len() {
                    return Err("Pick an equal number of landmarks on each mesh.");
                }
                left.iter()
                    .zip(right)
                    .map(|(x, y)| Ok([x.resolve(a)?, y.resolve(b)?]))
                    .collect()
            }
        }
    }
}

// Jacobi diagonalization of Horn's symmetric quaternion matrix. Unlike power
// iteration this also works for planar sets and exact half-turns.
fn best_rotation(s: [[f64; 3]; 3]) -> DQuat {
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = s;
    let mut m = [
        [xx + yy + zz, yz - zy, zx - xz, xy - yx],
        [yz - zy, xx - yy - zz, xy + yx, xz + zx],
        [zx - xz, xy + yx, yy - xx - zz, yz + zy],
        [xy - yx, xz + zx, yz + zy, zz - xx - yy],
    ];
    let mut v = glam::DMat4::IDENTITY.to_cols_array_2d();
    let tolerance = m.iter().flatten().map(|x| x.abs()).fold(0., f64::max) * 1e-14;
    for _ in 0..64 {
        let (mut p, mut q) = (0, 1);
        for i in 0..4 {
            for j in i + 1..4 {
                if m[i][j].abs() > m[p][q].abs() {
                    (p, q) = (i, j);
                }
            }
        }
        if m[p][q].abs() <= tolerance {
            break;
        }
        let (sin, cos) = (0.5 * (2. * m[p][q]).atan2(m[q][q] - m[p][p])).sin_cos();
        let rotate = |a: f64, b: f64| (a * cos - b * sin, a * sin + b * cos);
        for row in m.iter_mut().chain(&mut v) {
            (row[p], row[q]) = rotate(row[p], row[q]);
        }
        for i in 0..4 {
            (m[p][i], m[q][i]) = rotate(m[p][i], m[q][i]);
        }
    }
    let i = (0..4).max_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap();
    DQuat::from_xyzw(v[1][i], v[2][i], v[3][i], v[0][i]).normalize()
}

impl RigidAlignment {
    pub(super) fn local_transform(points: &[[Vec3; 2]]) -> Option<Mat4> {
        match Self::default().fit(points).ok()? {
            Fit::Rigid(matrix, _) => Some(matrix),
            _ => None,
        }
    }

    fn fit(self, points: &[[Vec3; 2]]) -> ResultOf<Fit> {
        if points.is_empty() || (self.rotation && points.len() < 3) {
            return Err("Connect point pairs. Rotation needs at least three non-collinear pairs.");
        }
        let center = |side: usize| {
            if self.translation {
                points.iter().map(|p| p[side].as_dvec3()).sum::<DVec3>() / points.len() as f64
            } else {
                DVec3::ZERO
            }
        };
        let (a, b) = (center(0), center(1));
        let centered = || {
            points
                .iter()
                .map(|p| (p[0].as_dvec3() - a, p[1].as_dvec3() - b))
        };
        let rotation = if self.rotation {
            for side in 0..2 {
                let axes = || {
                    points
                        .iter()
                        .map(|p| p[side].as_dvec3() - points[0][side].as_dvec3())
                };
                let axis = axes()
                    .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
                    .unwrap();
                if !axes()
                    .any(|d| d.cross(axis).length_squared() > 1e-12 * axis.length_squared().powi(2))
                {
                    return Err(
                        "Choose landmarks spread across each mesh, away from a single line.",
                    );
                }
            }
            let mut s = [[0.; 3]; 3];
            for (x, y) in centered() {
                for i in 0..3 {
                    for j in 0..3 {
                        s[i][j] += x[i] * y[j];
                    }
                }
            }
            best_rotation(s)
        } else {
            DQuat::IDENTITY
        };
        let scale = if self.scale {
            let (mut dot, mut norm) = (0., 0.);
            for (x, y) in centered() {
                dot += (rotation * x).dot(y);
                norm += x.length_squared();
            }
            if norm == 0. || dot <= 0. {
                return Err("A positive scale needs distinct matching points.");
            }
            dot / norm
        } else {
            1.
        };
        let t = b - (rotation * a) * scale;
        let rot = rotation.as_quat().normalize();
        let matrix =
            Mat4::from_scale_rotation_translation(Vec3::splat(scale as f32), rot, t.as_vec3());
        if !matrix.is_finite() || scale as f32 == 0. {
            return Err("Alignment exceeds the coordinate range.");
        }
        Ok(Fit::Rigid(matrix, rot))
    }
}

#[derive(Debug)]
enum Fit {
    Rigid(Mat4, Quat),
    Soft { rest: Vec<Vec3>, offsets: Vec<Vec3> },
}

impl Fit {
    fn solve(
        kind: &Kind,
        source: &[Part],
        target: &[Part],
        pairs: &Correspondences,
        index: &mut Option<Arc<soft::Index>>,
    ) -> ResultOf<Self> {
        if source.is_empty() || target.is_empty() {
            return Err("Connect floating and fixed geometry.");
        }
        if let (Kind::RigidAlignment(settings), Correspondences::Guides(points)) = (kind, pairs) {
            return settings.fit(points);
        }
        let source_mesh = deform::evaluated(source);
        let target_mesh = deform::evaluated(target);
        let a = deform::world(&source_mesh, source)?;
        // Reuse triangle bounds, normals and open-border classification
        // across changes to the floating mesh, guides and solver settings.
        let world;
        if index.is_none() && matches!(kind,Kind::SoftAlignment(s) if s.surface>0.) {
            let positions = deform::world(&target_mesh, target)?;
            *index = Some(Arc::new(soft::Index::new((&target_mesh, positions))));
        }
        let b = if let Some(fixed) = index {
            fixed.positions()
        } else {
            world = deform::world(&target_mesh, target)?;
            &world
        };
        if a.is_empty() || b.is_empty() {
            return Err("Both meshes need vertices.");
        }
        if let Correspondences::Picks(data) = pairs
            && data
                .points
                .iter()
                .zip([&source_mesh, &target_mesh])
                .any(|(side, mesh)| side.iter().any(|a| !a.matches(mesh)))
        {
            return Err("The picked triangles changed. Re-pick landmarks on the current meshes.");
        }
        let points = pairs.resolve(&a, b)?;
        match kind {
            Kind::RigidAlignment(settings) => settings.fit(&points),
            Kind::SoftAlignment(settings) => {
                let offsets = settings.fit((&source_mesh, &a), index.as_deref(), pairs, &points)?;
                Ok(Self::Soft { rest: a, offsets })
            }
            _ => unreachable!(),
        }
    }

    fn changes(
        &self,
        source: &[Part],
        mask: Option<&Attribute>,
        strength: f32,
    ) -> ResultOf<Changes> {
        let Self::Soft { rest, offsets } = self else {
            return Ok(Vec::new());
        };
        if strength == 0. {
            return Ok(Vec::new());
        }
        deform::apply(source, mask, |i, weight| {
            let d = offsets[i] * (weight * strength);
            Ok((d != Vec3::ZERO).then_some(rest[i] + d))
        })
    }
}

#[derive(Debug)]
pub(super) struct Cache {
    source: Vec<Part>,
    target: Vec<Part>,
    kind: Kind,
    pairs: ResultOf<Correspondences>,
    fit: ResultOf<Fit>,
    index: Option<Arc<soft::Index>>,
    strength: f32,
    mask: ResultOf<Option<Attribute>>,
    pub(super) output: ResultOf<Changes>,
}

impl Cache {
    fn solve(
        kind: Kind,
        source: &[Part],
        target: &[Part],
        pairs: ResultOf<Correspondences>,
        mut index: Option<Arc<soft::Index>>,
    ) -> Self {
        let fit = pairs
            .as_ref()
            .map_err(|&e| e)
            .and_then(|data| Fit::solve(&kind, source, target, data, &mut index));
        Self {
            source: source.to_vec(),
            target: target.to_vec(),
            kind,
            pairs,
            fit,
            index,
            strength: 1.,
            mask: Ok(None),
            output: Ok(Vec::new()),
        }
    }
}

impl ModelCache {
    pub(crate) fn rigid_matrix(&self, id: NodeId) -> Option<Mat4> {
        match self.alignments.borrow().get(&id)?.fit {
            Ok(Fit::Rigid(m, _)) => Some(m),
            _ => None,
        }
    }

    pub(crate) fn align(
        &self,
        node: &Node,
        source: &mut [Part],
        target: &[Part],
        pairs: ResultOf<Correspondences>,
        mask: ResultOf<Option<&Attribute>>,
    ) {
        // Strength and masks blend the completed fit. Editing either should
        // never rebuild a spatial index or repeat registration.
        let mut kind = node.kind.clone();
        let strength = match &mut kind {
            Kind::SoftAlignment(s) => std::mem::replace(&mut s.strength, 1.),
            _ => 1.,
        };
        let mut caches = self.alignments.borrow_mut();
        let solve = caches.get(&node.id).is_none_or(|c| {
            c.kind != kind
                || c.pairs != pairs
                || !same_geometry(&c.source, source)
                || !same_geometry(&c.target, target)
        });
        if solve {
            let index = caches
                .get(&node.id)
                .filter(|c| same_geometry(&c.target, target))
                .and_then(|c| c.index.clone());
            let shared = index.clone();
            let result = if matches!(kind, Kind::SoftAlignment(_))
                && !source.is_empty()
                && !target.is_empty()
                && pairs.is_ok()
            {
                self.background.run(
                    node.id,
                    &kind,
                    &[source, target],
                    Some(&pairs),
                    move |job| {
                        Outcome::Alignment(Box::new(Cache::solve(
                            job.kind.clone(),
                            &job.meshes[0],
                            &job.meshes[1],
                            job.pairs.clone().unwrap(),
                            shared,
                        )))
                    },
                )
            } else {
                Outcome::Local
            };
            let cache = match result {
                Outcome::Local => Cache::solve(kind, source, target, pairs, index),
                Outcome::Alignment(c) => *c,
                Outcome::Pending => return,
                _ => unreachable!(),
            };
            caches.insert(node.id, cache);
        }
        let cache = caches.get_mut(&node.id).unwrap();
        if solve
            || strength != cache.strength
            || cache.mask.as_ref().map(|m| m.as_ref()).map_err(|&e| e) != mask
        {
            cache.strength = strength;
            cache.mask = mask.map(|m| m.cloned());
            cache.output = mask.and_then(|m| {
                cache
                    .fit
                    .as_ref()
                    .map_err(|&e| e)?
                    .changes(source, m, strength)
            });
        }
        if let Ok(changes) = &cache.output {
            if let Ok(Fit::Rigid(matrix, rotation)) = cache.fit {
                for part in source {
                    part.model = matrix * part.model;
                    part.orientation = rotation * part.orientation;
                }
            } else {
                for (i, op) in changes {
                    source[*i].deformations.push(op.clone());
                }
            }
        }
    }
}
pub use soft::SoftAlignment;
