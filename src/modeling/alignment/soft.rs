use super::*;
use spatial::Tree;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoftAlignment {
    pub iterations: u32,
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
            iterations: 8,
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
pub(super) struct Surface<P> {
    pub(super) tree: Tree,
    pub(super) triangles: Vec<(usize, [u32; 3])>,
    pub(super) positions: P,
}

impl<P: AsRef<[Vec3]>> Surface<P> {
    pub(super) fn new((mesh, data): (&Mesh, P)) -> Self {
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

    pub(super) fn nearest(&self, p: Vec3) -> ResultOf<(Anchor, Vec3)> {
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
        target: (&Mesh, &[Vec3]),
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
                constraints.push((anchor, to - anchor.resolve(rest)?));
            }
        }
        let fixed = (self.surface > 0.).then(|| Surface::new(target));
        if fixed.is_none() && constraints.is_empty() {
            return Err("Enable surface fitting or supply weighted point pairs.");
        }
        let n = rest.len();
        let mut delta = vec![Vec3::ZERO; n];
        let mut contacts = vec![None; n];
        let edges = mesh.edges.as_chunks::<2>().0;
        let mut solver = Solver::new(n);
        for step in 0..self.iterations {
            let t = if self.iterations == 1 {
                1.
            } else {
                step as f32 / (self.iterations - 1) as f32
            };
            let smooth = self.smooth_end + (self.smooth_start - self.smooth_end) * (1. - t).powi(2);
            if let Some(fixed) = &fixed {
                for (i, c) in contacts.iter_mut().enumerate() {
                    let p = rest[i] + delta[i];
                    let (_, q) = fixed.nearest(p)?;
                    *c = (self.distance == 0. || p.distance(q) <= self.distance)
                        .then_some(q - rest[i]);
                }
            }
            solver.relax(
                &mut delta,
                &System {
                    edges,
                    contacts: &contacts,
                    constraints: &constraints,
                    smooth,
                    surface: self.surface,
                    landmarks: self.landmarks,
                },
            )?;
        }
        Ok(delta)
    }
}

// Solve for displacements, so edge regularization preserves the original
// edge vectors. A landmark contributes a rank-one term across its triangle.
// Keep the sparse system implicit instead of allocating a matrix per step.
struct System<'a> {
    edges: &'a [[u32; 2]],
    contacts: &'a [Option<Vec3>],
    constraints: &'a [(Anchor, Vec3)],
    smooth: f32,
    surface: f32,
    landmarks: f32,
}

impl System<'_> {
    fn multiply(&self, x: &[Vec3], out: &mut [Vec3]) {
        for (i, y) in out.iter_mut().enumerate() {
            *y = if self.contacts[i].is_some() {
                x[i] * self.surface
            } else {
                Vec3::ZERO
            };
        }
        for &[a, b] in self.edges {
            let (a, b) = (a as usize, b as usize);
            let diff = (x[a] - x[b]) * self.smooth;
            out[a] += diff;
            out[b] -= diff;
        }
        for &(anchor, _) in self.constraints {
            let v = anchor.position(|i| Some(x[i as usize])).unwrap() * self.landmarks;
            for (i, w) in anchor.indices.into_iter().zip(anchor.weights) {
                out[i as usize] += w * v;
            }
        }
    }
}

struct Solver {
    inverse: Vec<f32>,
    residual: Vec<Vec3>,
    direction: Vec<Vec3>,
    product: Vec<Vec3>,
}

impl Solver {
    fn new(n: usize) -> Self {
        Self {
            inverse: vec![0.; n],
            residual: vec![Vec3::ZERO; n],
            direction: vec![Vec3::ZERO; n],
            product: vec![Vec3::ZERO; n],
        }
    }

    // Warm-start preconditioned conjugate gradients from the previous fit.
    fn relax(&mut self, x: &mut [Vec3], system: &System<'_>) -> ResultOf<()> {
        let Self {
            inverse,
            residual,
            direction,
            product,
        } = self;
        system.multiply(x, product);
        for (i, contact) in system.contacts.iter().enumerate() {
            inverse[i] = if contact.is_some() {
                system.surface
            } else {
                0.
            };
            residual[i] = contact.unwrap_or_default() * system.surface - product[i];
        }
        for &[a, b] in system.edges {
            inverse[a as usize] += system.smooth;
            inverse[b as usize] += system.smooth;
        }
        for &(anchor, d) in system.constraints {
            for (i, w) in anchor.indices.into_iter().zip(anchor.weights) {
                inverse[i as usize] += system.landmarks * w * w;
                residual[i as usize] += system.landmarks * w * d;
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
        let tolerance = norm * 1e-10;
        for _ in 0..12 {
            if !norm.is_finite() {
                return Err("Soft alignment exceeded the coordinate range.");
            }
            if norm <= tolerance {
                break;
            }
            system.multiply(direction, product);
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
