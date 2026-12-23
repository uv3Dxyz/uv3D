//! Bilateral symmetrization is a deformation. Keep the original polygons,
//! vertex IDs, UVs and downstream attributes intact.
use super::*;
use symmetry::Reflection;
mod assembly;
mod pose;
use assembly::Assembly;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum SymmetryAxis {
    #[default]
    Auto,
    X,
    Y,
    Z,
}

impl SymmetryAxis {
    pub const ALL: [Self; 4] = [Self::Auto, Self::X, Self::Y, Self::Z];
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
    fn index(self) -> Option<usize> {
        match self {
            Self::Auto => None,
            Self::X => Some(0),
            Self::Y => Some(1),
            Self::Z => Some(2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FixSymmetry {
    pub axis: SymmetryAxis,
    pub align: bool,
    pub offset: f32,
    pub dominance: f32,
    pub preserve_volume: bool,
    pub balance_pose: bool,
    pub joint_bias: f32,
    pub iterations: u32,
    pub strength: f32,
}

impl Default for FixSymmetry {
    fn default() -> Self {
        Self {
            axis: SymmetryAxis::Auto,
            align: true,
            offset: 0.,
            dominance: 0.,
            preserve_volume: true,
            balance_pose: true,
            joint_bias: 0.55,
            iterations: 12,
            strength: 1.,
        }
    }
}

impl FixSymmetry {
    pub fn valid(self) -> bool {
        (-1.0..=1.).contains(&self.dominance)
            && (0.0..=1.).contains(&self.joint_bias)
            && (0.0..=1.).contains(&self.strength)
            && self.offset.is_finite()
            && (1..=64).contains(&self.iterations)
    }
}

#[derive(Debug)]
struct Input {
    indices: Arc<Vec<u32>>,
    bars: Vec<(u32, u32, f64)>,
    points: Vec<Vec3>,
    reflection: Reflection,
}

impl Input {
    fn new(mesh: &Mesh, points: Vec<Vec3>, reflection: Reflection) -> Self {
        let mut bars = Vec::with_capacity(mesh.edges.len());
        let mut add = |a: u32, b: u32| {
            let d = points[a as usize]
                .as_dvec3()
                .distance(points[b as usize].as_dvec3());
            if d > 0. {
                bars.push((a, b, d));
            }
        };
        for &[a, b] in mesh.edges.as_chunks::<2>().0 {
            add(a, b);
        }
        for ring in mesh.faces.iter().filter(|r| r.len() > 3) {
            let count = if ring.len() == 4 { 2 } else { ring.len() };
            for i in 0..count {
                add(ring[i], ring[(i + 2) % ring.len()]);
            }
        }
        Self {
            indices: mesh.indices.clone(),
            bars,
            points,
            reflection,
        }
    }

    fn solve(&self, settings: FixSymmetry, motion: Mat4) -> Vec<Vec3> {
        let map = &self.reflection;
        let n = map.normal;
        let auto = settings.axis == SymmetryAxis::Auto;
        let origin = map.center;
        let rest: Vec<_> = self
            .points
            .iter()
            .map(|&p| motion.transform_point3(p).as_dvec3() - origin)
            .collect();
        let mut fitted = rest.clone();
        let dominance = f64::from(settings.dominance);
        for (i, &other) in map.vertices.iter().enumerate() {
            let j = other as usize;
            if i > j {
                continue;
            }
            if i == j {
                fitted[i] = rest[i] - n * n.dot(rest[i]);
                continue;
            }
            let side = f64::from(map.side[i]);
            let weight = (1. + side * dominance) * 0.5;
            let mut p = rest[j].reflect(n).lerp(rest[i], weight);
            if settings.preserve_volume {
                // Start with the unprojected width of each cross-section.
                // This also untwists pairs that already crossed the plane.
                let span = rest[i] - rest[j];
                p += n * (0.5 * (1. - dominance.abs()) * (side * span.length() - n.dot(span)));
            }
            fitted[i] = p;
            fitted[j] = p.reflect(n);
        }
        if settings.preserve_volume {
            if settings.balance_pose && auto && pose::needed(map, &rest) {
                pose::fit(self, &rest, &mut fitted, settings);
            } else if dominance.abs() < 1. {
                preserve(self, &rest, &mut fitted, settings);
            }
            if map.closed && dominance.abs() < 1. {
                restore_volume(self, &rest, &mut fitted, 1. - dominance.abs());
            }
        }
        fitted.into_iter().map(|p| (p + origin).as_vec3()).collect()
    }
}

fn volume(indices: &[u32], positions: &[DVec3]) -> f64 {
    let center = positions.iter().sum::<DVec3>() / positions.len() as f64;
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|i| positions[i as usize] - center);
            a.dot(b.cross(c))
        })
        .sum::<f64>()
        .abs()
        / 6.
}

// Linear averaging shortens edges and narrows twisted cross-sections.
// Minimize length changes on polygon edges, diagonals and paired spans,
// projecting each iterate back onto the exact symmetry constraints.
fn preserve(input: &Input, rest: &[DVec3], p: &mut [DVec3], settings: FixSymmetry) {
    let map = &input.reflection;
    let n = map.normal;
    let amount = 1. - f64::from(settings.dominance.abs());
    let initial = p.to_vec();
    let mut steps = vec![DVec3::ZERO; p.len()];
    let mut degree = vec![1.; p.len()];
    for &(i, j, _) in &input.bars {
        degree[i as usize] += 1.;
        degree[j as usize] += 1.;
    }
    let scale = rest.iter().map(|v| v.length_squared()).fold(0., f64::max);
    for _ in 0..settings.iterations {
        steps.fill(DVec3::ZERO);
        for &(i, j, length) in &input.bars {
            let (i, j) = (i as usize, j as usize);
            let d = p[i] - p[j];
            if let Some(unit) = d.try_normalize() {
                let step = length * unit - d;
                steps[i] += step;
                steps[j] -= step;
            }
        }
        let mut max_change = 0_f64;
        for (i, &other) in map.vertices.iter().enumerate() {
            let j = other as usize;
            if i > j {
                continue;
            }
            let mut step = (steps[i] / degree[i] + (steps[j] / degree[j]).reflect(n)) * 0.5;
            if i != j {
                let side = f64::from(map.side[i]);
                let radius = rest[i].distance(rest[j]) * 0.5;
                step += n * ((side * radius - n.dot(p[i])) * 2. / degree[i]);
            }
            // Keep the solution close to the chosen side as dominance rises.
            let delta =
                step * (0.62 * amount) + (initial[i] - p[i]) * (0.04 + 0.58 * (1. - amount));
            max_change = max_change.max(delta.length_squared());
            p[i] += delta;
            if i == j {
                p[i] -= n * n.dot(p[i]);
            } else {
                p[j] = p[i].reflect(n);
            }
        }
        if max_change <= scale * 1e-18 {
            break;
        }
    }
}

fn restore_volume(input: &Input, rest: &[DVec3], p: &mut [DVec3], amount: f64) {
    let before = volume(&input.indices, rest);
    let after = volume(&input.indices, p);
    if before > 0. && after > 0. {
        let ratio = (before / after).cbrt();
        // Don't amplify an almost flat or self-cancelling shell.
        if (0.5..=2.).contains(&ratio) {
            let n = input.reflection.normal;
            let center = p.iter().sum::<DVec3>() / p.len() as f64;
            let center = center - n * n.dot(center);
            for v in p {
                *v = center + (*v - center) * (1. + amount * (ratio - 1.));
            }
        }
    }
}

#[derive(Debug)]
pub(in crate::modeling) struct SymmetryCache {
    parts: Vec<Part>,
    settings: FixSymmetry,
    mask: Option<Attribute>,
    input: ResultOf<Arc<Assembly>>,
    corrected: ResultOf<Vec<Vec3>>,
    pub(in crate::modeling) output: ResultOf<Changes>,
}

impl SymmetryCache {
    fn solve(
        parts: &[Part],
        settings: FixSymmetry,
        previous: Option<ResultOf<Arc<Assembly>>>,
    ) -> Self {
        let input = previous.unwrap_or_else(|| Assembly::new(parts, settings).map(Arc::new));
        let corrected = input
            .as_ref()
            .map_err(|&e| e)
            .and_then(|input| input.solve(settings));
        Self {
            parts: parts.to_vec(),
            settings,
            mask: None,
            input,
            corrected,
            output: Ok(Vec::new()),
        }
    }
}

impl ModelCache {
    pub(crate) fn fix_symmetry(
        &self,
        id: NodeId,
        parts: &mut [Part],
        settings: FixSymmetry,
        mask: Option<&Attribute>,
    ) {
        let mut caches = self.symmetry.borrow_mut();
        let rebuild = caches.get(&id).is_none_or(|c| {
            c.settings.axis != settings.axis
                || (settings.axis != SymmetryAxis::Auto && settings.offset != c.settings.offset)
                || !same_geometry(&c.parts, parts)
        });
        let fit = FixSymmetry {
            strength: 1.,
            ..settings
        };
        let solve = rebuild
            || (FixSymmetry {
                strength: 1.,
                ..caches[&id].settings
            }) != fit;
        if solve {
            let previous = (!rebuild).then(|| caches[&id].input.clone());
            let shared = previous.clone();
            let result =
                self.background
                    .run(id, &Kind::FixSymmetry(fit), &[parts], None, move |job| {
                        Outcome::Symmetry(Box::new(SymmetryCache::solve(
                            &job.meshes[0],
                            fit,
                            shared,
                        )))
                    });
            let cache = match result {
                Outcome::Local => SymmetryCache::solve(parts, fit, previous),
                Outcome::Symmetry(c) => *c,
                Outcome::Pending => return,
                _ => unreachable!(),
            };
            caches.insert(id, cache);
        }
        let cache = caches.get_mut(&id).unwrap();
        if solve || settings.strength != cache.settings.strength || mask != cache.mask.as_ref() {
            cache.settings = settings;
            cache.mask = mask.cloned();
            cache.output = cache.corrected.as_ref().map_err(|&e| e).and_then(|fixed| {
                let input = cache.input.as_ref().map_err(|&e| e)?;
                deform::apply(parts, mask, |i, w| {
                    let blend = settings.strength * w;
                    let p = input.points[i];
                    let q = if blend == 1. {
                        fixed[i]
                    } else {
                        p.lerp(fixed[i], blend)
                    };
                    Ok((q != p).then_some(q))
                })
            });
        }
        if let Ok(changes) = &cache.output {
            for (i, op) in changes {
                parts[*i].deformations.push(op.clone());
            }
        }
    }

    pub(crate) fn symmetry_info(&self, id: NodeId) -> Option<SymmetryInfo> {
        let caches = self.symmetry.borrow();
        let c = caches.get(&id)?;
        let map = c.input.as_ref().ok()?;
        let moved = c
            .output
            .as_ref()
            .ok()?
            .iter()
            .map(|(_, op)| op.vertices.len())
            .sum();
        Some(SymmetryInfo {
            axis: map.normal.abs().max_position(),
            pairs: map.pairs,
            moved,
            closed: map.closed,
            seam: map.seam,
            paired_parts: map.pair_count(),
            unmatched: map.loose_count(),
            unmatched_vertices: map.unmatched,
        })
    }
}

#[derive(Debug)]
pub(crate) struct SymmetryInfo {
    pub axis: usize,
    pub pairs: usize,
    pub seam: usize,
    pub moved: usize,
    pub closed: bool,
    pub paired_parts: usize,
    pub unmatched: usize,
    pub unmatched_vertices: usize,
}
