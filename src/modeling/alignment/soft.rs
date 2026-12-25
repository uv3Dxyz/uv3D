use super::*;
use spatial::Tree;
mod contacts;
mod sampling;
mod solver;
pub(super) use contacts::Index;
use contacts::{Contact, Target};
use sampling::{Adjacency, Controls};
use solver::{Pin, Solver, System};
#[cfg(test)]
mod quality;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoftAlignment {
    pub levels: u32,
    pub iterations: u32,
    pub initial_pose: bool,
    pub normal_angle: f32,
    pub prevent_folds: bool,
    pub adaptive_stiffness: bool,
    pub detail_passes: u32,
    pub smooth_start: f32,
    pub smooth_end: f32,
    pub surface: f32,
    pub landmarks: f32,
    pub distance: f32,
    pub strength: f32,
}

impl Default for SoftAlignment {
    fn default() -> Self {
        Self {
            levels: 4,
            iterations: 8,
            initial_pose: true,
            normal_angle: 85.,
            prevent_folds: true,
            adaptive_stiffness: true,
            detail_passes: 2,
            smooth_start: 10.,
            smooth_end: 0.2,
            surface: 1.,
            landmarks: 100.,
            distance: 0.,
            strength: 1.,
        }
    }
}

#[derive(Debug)]
pub(in crate::modeling) struct Surface<P> {
    pub(super) tree: Tree,
    pub(super) triangles: Vec<(usize, [u32; 3])>,
    pub(super) positions: P,
}

impl<P: AsRef<[Vec3]>> Surface<P> {
    pub(in crate::modeling) fn new((mesh, data): (&Mesh, P)) -> Self {
        let positions = data.as_ref();
        let triangles: Vec<_> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, ids)| {
                let [a, b, c] = ids.map(|i| positions[i as usize]);
                (b - a).cross(c - a).try_normalize().is_some()
            })
            .collect();
        let tree = if triangles.is_empty() {
            Tree::new(positions.len(), |i| [positions[i]])
        } else {
            Tree::new(triangles.len(), |i| {
                triangles[i].1.map(|j| positions[j as usize])
            })
        };
        Self {
            tree,
            triangles,
            positions: data,
        }
    }

    pub(in crate::modeling) fn nearest(&self, p: Vec3) -> ResultOf<(Anchor, Vec3)> {
        let positions = self.positions.as_ref();
        let hit = self.tree.nearest(p, |i| {
            if self.triangles.is_empty() {
                let v = positions[i];
                return Some((p.distance_squared(v), (Anchor::vertex(i as u32), v)));
            }
            let (triangle, indices) = self.triangles[i];
            let h = spatial::closest(indices.map(|j| positions[j as usize]), p);
            Some((
                h.distance_sq,
                (Anchor::on_face(triangle, indices, h.bary), p - h.offset),
            ))
        });
        hit.map(|(_, v)| v)
            .ok_or("Could not project onto the mesh.")
    }
}

impl SoftAlignment {
    pub fn valid(self) -> bool {
        (1..=64).contains(&self.iterations)
            && self.detail_passes <= 8
            && (1..=6).contains(&self.levels)
            && (0.0..=180.).contains(&self.normal_angle)
            && (0.0..=1.).contains(&self.strength)
            && (0.0..=1e9).contains(&self.distance)
            && [
                self.smooth_start,
                self.smooth_end,
                self.surface,
                self.landmarks,
            ]
            .into_iter()
            .all(|v| (0.0..=10000.).contains(&v))
    }

    pub(super) fn fit(
        self,
        source: (&Mesh, &[Vec3]),
        target: Option<&Index>,
        pairs: &Correspondences,
        points: &[[Vec3; 2]],
    ) -> ResultOf<Vec<Vec3>> {
        let (mesh, rest) = source;
        let mut constraints = Vec::new();
        if self.landmarks > 0. && !points.is_empty() {
            let surface = matches!(pairs, Correspondences::Guides(_)).then(|| Surface::new(source));
            for (i, &[from, to]) in points.iter().enumerate() {
                let anchor = match pairs {
                    Correspondences::Picks(data) => data.points[0][i],
                    Correspondences::Guides(_) => surface.as_ref().unwrap().nearest(from)?.0,
                };
                constraints.push((anchor, to));
            }
        }
        if self.surface == 0. && constraints.is_empty() {
            return Err("Enable surface fitting or supply weighted point pairs.");
        }
        let edges = mesh.edges.as_chunks::<2>().0;
        let mut positions = rest.to_vec();
        if self.initial_pose && self.landmarks >= self.surface && constraints.len() >= 3 {
            initialize_pose(&mut positions, edges, &constraints)?;
        }
        let mut lengths: Vec<_> = edges
            .iter()
            .map(|&[a, b]| positions[a as usize].distance(positions[b as usize]))
            .filter(|&d| d > 0.)
            .collect();
        let lo = positions.iter().copied().reduce(Vec3::min).unwrap();
        let hi = positions.iter().copied().reduce(Vec3::max).unwrap();
        let extent = lo.distance(hi);
        if !extent.is_finite() {
            return Err("Soft alignment exceeded the coordinate range.");
        }
        let spacing = if lengths.is_empty() {
            extent
        } else {
            let mid = lengths.len() / 2;
            *lengths.select_nth_unstable_by(mid, f32::total_cmp).1
        };
        let fixed = if self.surface > 0. {
            Some(Target::new(
                target.ok_or("Connect a fixed surface.")?,
                self,
                extent,
            ))
        } else {
            None
        };
        let registration = Registration {
            settings: self,
            mesh,
            fixed,
            constraints,
        };
        let mut offsets = vec![Vec3::ZERO; rest.len()];
        // Each stage fits a residual warp. The previous fit becomes the new
        // reference, so fine levels don't pull the coarse deformation back.
        let mut radii = Vec::new();
        if self.smooth_start.max(self.smooth_end) > 0. && !lengths.is_empty() {
            let mut radius = extent * 0.095;
            while radii.len() + 1 < self.levels as usize && radius >= spacing * 1.9 {
                radii.push(radius);
                radius *= 0.4;
            }
        }
        let levels = radii.len() + 1;
        if !radii.is_empty() {
            let reference = positions.clone();
            let topo = Adjacency::new(&reference, edges);
            for (level, radius) in radii.into_iter().enumerate() {
                let graph = topo.sample(&reference, edges, radius);
                registration.fit_level(
                    &positions,
                    &mut offsets,
                    Some(&graph),
                    radius,
                    level,
                    levels,
                )?;
                if self.prevent_folds {
                    protect(mesh, &reference, &positions, &mut offsets);
                }
                for (p, d) in positions.iter_mut().zip(&offsets) {
                    *p += *d;
                }
            }
        }
        registration.fit_level(&positions, &mut offsets, None, spacing, levels - 1, levels)?;
        for ((d, p), r) in offsets.iter_mut().zip(positions).zip(rest) {
            *d += p - *r;
            if !d.is_finite() {
                return Err("Soft alignment exceeded the coordinate range.");
            }
        }
        Ok(offsets)
    }
}

// Estimate the broad motion before comparing normals. Work per connected
// component so pins on one shell cannot move another in a landmark-only fit.
fn initialize_pose(
    positions: &mut [Vec3],
    edges: &[[u32; 2]],
    constraints: &[(Anchor, Vec3)],
) -> ResultOf<()> {
    let mut groups = Groups((0..positions.len()).collect());
    for &[a, b] in edges {
        groups.join(a as usize, b as usize);
    }
    let mut sets = HashMap::<usize, Vec<[Vec3; 2]>>::new();
    for &(a, to) in constraints {
        let from = a.resolve(positions)?;
        let id = groups.root(a.indices[0] as usize);
        sets.entry(id).or_default().push([from, to]);
    }
    sets.retain(|_, p| p.len() >= 3);
    if sets.is_empty() {
        return Ok(());
    }
    let mut bounds = HashMap::new();
    for (i, &p) in positions.iter().enumerate() {
        let id = groups.root(i);
        if sets.contains_key(&id) {
            let (lo, hi) = bounds.entry(id).or_insert((p, p));
            *lo = lo.min(p);
            *hi = hi.max(p);
        }
    }
    let mut poses = HashMap::new();
    for (id, pairs) in sets {
        let (lo, hi) = bounds[&id];
        let center = pairs.iter().map(|p| p[0].as_dvec3()).sum::<DVec3>() / pairs.len() as f64;
        let spread = pairs
            .iter()
            .map(|p| p[0].as_dvec3().distance_squared(center))
            .sum::<f64>();
        let error = |m: Mat4| {
            pairs
                .iter()
                .map(|[a, b]| {
                    m.transform_point3(*a)
                        .as_dvec3()
                        .distance_squared(b.as_dvec3())
                })
                .sum::<f64>()
        };
        let initial = error(Mat4::IDENTITY);
        // A small local feature, a weak improvement, or inconsistent pairs
        // should deform just their neighborhood, never rescale the object.
        if spread < 0.025 * lo.as_dvec3().distance_squared(hi.as_dvec3()) * pairs.len() as f64
            || initial < 1e-6 * spread
        {
            continue;
        }
        let rigid = RigidAlignment {
            scale: true,
            ..Default::default()
        };
        if let Ok(Fit::Rigid(m, _)) = rigid.fit(&pairs)
            && error(m) < (0.1 * initial).min(0.04 * spread)
        {
            poses.insert(id, m);
        }
    }
    if !poses.is_empty() {
        for (i, p) in positions.iter_mut().enumerate() {
            if let Some(m) = poses.get(&groups.root(i)) {
                *p = m.transform_point3(*p);
            }
        }
    }
    Ok(())
}

struct Registration<'a> {
    settings: SoftAlignment,
    mesh: &'a Mesh,
    fixed: Option<Target<'a>>,
    constraints: Vec<(Anchor, Vec3)>,
}

struct State {
    rest: Vec<Vec3>,
    delta: Vec<Vec3>,
    rotations: Vec<Quat>,
    normals: Vec<Vec3>,
}

impl Registration<'_> {
    fn fit_level(
        &self,
        rest: &[Vec3],
        out: &mut [Vec3],
        graph: Option<&Controls>,
        spacing: f32,
        level: usize,
        levels: usize,
    ) -> ResultOf<()> {
        let settings = self.settings;
        let edges = graph.map_or(self.mesh.edges.as_chunks::<2>().0, |g| &g.edges);
        let sample = |v: &[Vec3]| match graph {
            Some(g) => g.ids.iter().map(|&i| v[i]).collect::<Vec<_>>(),
            None => v.to_vec(),
        };
        let positions = sample(rest);
        let n = positions.len();
        let mut state = State {
            rest: positions,
            delta: vec![Vec3::ZERO; n],
            rotations: vec![Quat::IDENTITY; n],
            normals: sample(&contacts::normals(self.mesh, rest)),
        };
        let pins = self
            .constraints
            .iter()
            .map(|&(a, to)| Pin::new(rest, graph, a, to))
            .collect::<Result<Vec<_>, _>>()?;
        let mut solver = Solver::new(n);
        let mut contacts = vec![Contact::default(); n];
        let mut distances = Vec::new();
        let project = settings.smooth_start == 0. && settings.smooth_end == 0.;
        let protect_steps = settings.prevent_folds && graph.is_none() && !project;
        let mut previous = vec![Vec3::ZERO; if protect_steps { n } else { 0 }];
        let steps = settings.iterations as usize;
        let detail = if graph.is_none() && self.fixed.is_some() && !project {
            settings.detail_passes as usize
        } else {
            0
        };
        let weights = solver::edge_weights(
            &state.rest,
            edges,
            settings.adaptive_stiffness && graph.is_none() && !project,
        );
        for step in 0..steps + detail {
            background::progress(
                (level as f32 + step as f32 / (steps + detail) as f32) / levels as f32,
            );
            if background::cancelled() {
                return Err("Registration cancelled.");
            }
            let t = if levels * steps == 1 || step >= steps {
                1.
            } else {
                (step + level * steps) as f32 / (levels * steps - 1) as f32
            };
            let smooth = settings.smooth_end
                + (settings.smooth_start - settings.smooth_end) * (1. - t).powi(2);
            if let Some(target) = &self.fixed {
                if step >= steps {
                    // The last passes smooth only incremental motion. Refresh
                    // contact normals on the actual deformed surface.
                    for (i, p) in out.iter_mut().enumerate() {
                        *p = state.rest[i] + state.delta[i];
                    }
                    state.normals = contacts::normals(self.mesh, out);
                    state.rotations.fill(Quat::IDENTITY);
                }
                target.update(&state, &mut contacts, project, spacing, &mut distances);
            }
            if step == 0
                && pins.iter().all(|p| p.satisfied(spacing))
                && contacts
                    .iter()
                    .all(|c| c.offset.length_squared() <= (spacing * 1e-6).powi(2))
            {
                out.fill(Vec3::ZERO);
                return Ok(());
            }
            if protect_steps {
                previous.copy_from_slice(&state.delta);
            }
            let reference = if step >= steps {
                0.
            } else if graph.is_none() && self.fixed.is_some() && step > 0 && step + 2 >= steps {
                smooth / (smooth + settings.surface)
            } else {
                1.
            };
            solver.solve(
                &mut state,
                &System {
                    edges,
                    weights: &weights,
                    contacts: &contacts,
                    pins: &pins,
                    smooth,
                    reference,
                    landmarks: settings.landmarks,
                },
            )?;
            if !state.delta.iter().all(|d| d.is_finite()) {
                return Err("Soft alignment exceeded the coordinate range.");
            }
            if protect_steps {
                for i in 0..n {
                    out[i] = state.delta[i] - previous[i];
                    previous[i] += state.rest[i];
                }
                protect(self.mesh, rest, &previous, out);
                for i in 0..n {
                    state.delta[i] = previous[i] - state.rest[i] + out[i];
                }
            }
            if graph.is_some() || step + 1 < steps {
                solver.rotations(&mut state, edges, &weights);
            }
        }
        if let Some(graph) = graph {
            graph.transfer(rest, &state.delta, &state.rotations, out);
        } else {
            out.copy_from_slice(&state.delta);
        }
        Ok(())
    }
}

// Reduce differential motion where a step would reverse a triangle or
// collapse it. Preserve common translation and recheck adjacent faces.
fn protect(mesh: &Mesh, reference: &[Vec3], before: &[Vec3], step: &mut [Vec3]) {
    let triangles = mesh.indices.as_chunks::<3>().0;
    for pass in 0..24 {
        let mut changed = false;
        for &ids in triangles {
            let [a, b, c] = ids.map(|i| before[i as usize]);
            let [x, y, z] = ids.map(|i| step[i as usize]);
            let u = b - a;
            let v = c - a;
            let old = u.cross(v);
            let next = (u + (y - x)).cross(v + (z - x));
            let [p, q, r] = ids.map(|i| reference[i as usize]);
            let floor = ((q - p).cross(r - p).length_squared() * 0.02_f32.powi(2))
                .min(old.length_squared() * 0.99);
            if old.dot(next) < 0.04 * old.length_squared() || next.length_squared() < floor {
                changed = true;
                if pass >= 12 {
                    // Incompatible constraints can leave a cluster tangled.
                    // Backtrack the whole step until it is safe.
                    for d in &mut *step {
                        *d *= 0.5;
                    }
                    break;
                }
                let mean = (x + y + z) / 3.;
                for i in ids {
                    let d = &mut step[i as usize];
                    *d = d.lerp(mean, 0.5);
                }
            }
        }
        if !changed {
            return;
        }
    }
    step.fill(Vec3::ZERO);
}
