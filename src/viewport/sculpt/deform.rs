use super::super::{elements::Range, pick::SurfaceLinks};
use super::*;
use BrushKind::*;

// Follow connected triangles instead of jumping to an unrelated nearby
// sheet. Search one fan for relaxation and walk across fans for longer drags.
pub(super) fn on_surface(mesh: &Mesh, links: &SurfaceLinks, index: usize, delta: Vec3) -> Vec3 {
    walk(mesh, links, index, delta, &mut None)
}

fn walk(
    mesh: &Mesh,
    links: &SurfaceLinks,
    index: usize,
    delta: Vec3,
    last: &mut Option<u32>,
) -> Vec3 {
    let point = |v: u32| Vec3::from(mesh.vertices[v as usize].position);
    let target = point(index as u32) + delta;
    let mut at = last
        .filter(|&v| point(v).distance_squared(target) < delta.length_squared())
        .unwrap_or(index as u32);
    let mut best = delta;
    let mut distance = delta.length_squared();
    for _ in 0..64 {
        let mut next = at;
        let mut nearest = target.distance_squared(point(at));
        for face in links.faces(at) {
            for tri in mesh.indices[mesh.faces.indices(face as usize)]
                .as_chunks::<3>()
                .0
            {
                let offset = crate::modeling::surface_offset(tri.map(point), target);
                if offset.length_squared() < distance {
                    best = offset;
                    distance = offset.length_squared();
                }
                for &v in tri {
                    let d = target.distance_squared(point(v));
                    if d < nearest {
                        nearest = d;
                        next = v;
                    }
                }
            }
        }
        if next == at || distance < 1e-16 {
            break;
        }
        at = next;
    }
    *last = Some(at);
    delta - best
}

impl PartStroke {
    pub(super) fn drag(
        &mut self,
        r: Range<'_>,
        links: &SurfaceLinks,
        stamp: &Stamp<'_>,
        from: Vec2,
        to: Vec2,
    ) {
        let Stamp {
            mesh,
            brush,
            mods,
            inputs,
            ..
        } = *stamp;
        let kind = brush.kind;
        let model = r.part.model;
        let inverse = model.inverse();
        let normal_matrix = inverse.transpose();
        let vertex = |i: u32| &mesh.vertices[r.first + i as usize];
        let normal = |i: u32| Vec3::from(vertex(i).normal).normalize_or_zero();
        let point = |i: u32| Vec3::from(vertex(i).position);
        let sign = if (mods.ctrl || mods.command) ^ brush.tip.invert {
            -1.
        } else {
            1.
        };
        let radius = brush.radius;
        let amount = (to.x - to.y) / radius;
        let rot = |p: Vec2| {
            let (s, c) = (amount * sign).sin_cos();
            vec2(p.x * c - p.y * s, p.y * c + p.x * s) - p
        };
        self.deltas.clear();
        let mut rays = Vec::new();
        if kind.boundary() && !self.pulls.values().any(|p| p.rim) {
            return;
        }
        if kind.boundary() && !self.boundary_ready {
            self.boundary_ready = true;
            self.boundary_falloff(mesh, links, r.first, radius);
        }
        for (&i, pull) in &mut self.pulls {
            self.changed.push(i);
            let weight = pull.peak;
            let drag = pull.displacement(to);
            let offset = pull.origin;
            let n = normal(i);
            let scale = (pull.right.length() + pull.down.length()) / (2. * pull.total);
            let height = scale * radius;
            let tangent = drag - n * drag.dot(n);
            let delta = match kind {
                SnakeHook | ElasticSnake | PullTip => pull.hook(from, to, brush),
                Thumb | GrabPlanarCloth => tangent * weight,
                MoveSurface => walk(
                    mesh,
                    links,
                    r.first + i as usize,
                    tangent * weight,
                    &mut pull.surface,
                ),
                Twist | TwistBoundary => pull.displacement(rot(offset)) * weight,
                Pose => {
                    let direction = to.normalized();
                    let pivot = -direction * radius;
                    let arm = offset - pivot;
                    let angle = (to.length() / radius).min(2.) * sign;
                    let depth = arm.dot(direction) * angle.sin() * scale;
                    (pull.displacement(direction * arm.dot(direction) * (angle.cos() - 1.))
                        + n * depth)
                        * weight
                }
                Boundary => drag * weight,
                BendBoundary | BendCloth => {
                    let angle = amount * sign;
                    let arm = offset.y + radius;
                    (pull.displacement(vec2(0., arm * (angle.cos() - 1.)))
                        + n * (arm * scale * angle.sin()))
                        * weight
                }
                GrabRandomCloth => {
                    let noise = i.wrapping_mul(2654435761) as f32 / u32::MAX as f32 - 0.5;
                    (drag + n * (noise * drag.length() * 0.5)) * weight
                }
                DragCloth => (tangent * 0.8 - n * drag.length() * 0.22) * weight,
                PushCloth => {
                    pull.right.cross(pull.down).normalize_or_zero() * height * weight * sign * 0.35
                }
                InflateCloth => n * height * sign * weight * 0.4,
                ExpandCloth => n * height * weight * sign * 0.12,
                PinchCloth => pull.displacement(-offset) * 0.45 * weight * sign,
                FoldsCloth => {
                    let axis = if to == Vec2::ZERO {
                        Vec2::X
                    } else {
                        to.normalized().rot90()
                    };
                    let d = offset.dot(axis);
                    (pull.displacement(-axis * d * 0.6)
                        + n * (d / radius * 10.).cos() * height * 0.08)
                        * weight
                        * sign
                }
                StretchCloth => drag * weight * (1. + 0.7 * offset.dot(to.normalized()) / radius),
                MoveProject => {
                    if to != Vec2::ZERO {
                        rays.push(Ray {
                            vertex: i,
                            origin: model.transform_point3(point(i) + drag * weight),
                            normal: normal_matrix.transform_vector3(n).normalize_or_zero(),
                            hit: None,
                        });
                    }
                    continue;
                }
                _ => drag * weight,
            };
            if delta != Vec3::ZERO && delta.length_squared().is_finite() {
                self.deltas.insert(i, delta);
            }
        }
        if kind == MoveProject
            && let Some(reference) = &inputs.reference
        {
            project_rays(reference, &mut rays);
            self.projected = false;
            for ray in rays {
                self.projections.insert(ray.vertex, (ray.origin, ray.hit));
                let Some(hit) = ray.hit else { continue };
                let pull = &self.pulls[&ray.vertex];
                let limit = if brush.project_distance > 0. {
                    brush.project_distance
                } else {
                    model.transform_vector3(pull.right / pull.total).length() * radius
                };
                if hit.length() > limit {
                    continue;
                }
                let delta =
                    inverse.transform_point3(ray.origin + hit * pull.peak) - point(ray.vertex);
                if delta.length_squared().is_finite() {
                    self.deltas.insert(ray.vertex, delta);
                    self.projected = true;
                }
            }
        }
        if kind.cloth() {
            let expansion = if kind == ExpandCloth { sign * 0.25 } else { 0. };
            let patch = self
                .cloth
                .get_or_insert_with(|| ClothPatch::new(mesh, links, r.first, &self.pulls));
            patch.solve(&mut self.deltas, expansion, brush.tip.stiffness);
        }
    }

    // Travel along the footprint, so a nearby disconnected sheet stays put.
    fn boundary_falloff(&mut self, mesh: &Mesh, links: &SurfaceLinks, first: usize, radius: f32) {
        use std::{cmp::Reverse, collections::BinaryHeap};
        let mut distances = HashMap::default();
        let mut queue = BinaryHeap::new();
        let point = |i: u32| Vec3::from(mesh.vertices[first + i as usize].position);
        for (&i, p) in &self.pulls {
            if p.rim {
                queue.push(Reverse((0u32, i)));
                distances.insert(i, 0.);
            }
        }
        while let Some(Reverse((bits, i))) = queue.pop() {
            let d = f32::from_bits(bits);
            if d > distances[&i] {
                continue;
            }
            for v in links.ring(mesh, first + i as usize) {
                let j = v - first as u32;
                if !self.pulls.contains_key(&j) {
                    continue;
                }
                let next = d + point(i).distance(point(j));
                if next < distances.get(&j).copied().unwrap_or(f32::INFINITY) {
                    distances.insert(j, next);
                    queue.push(Reverse((next.to_bits(), j)));
                }
            }
        }
        self.pulls.retain(|i, p| {
            let Some(d) = distances.get(i) else {
                return false;
            };
            let reach = radius * (p.right.length() + p.down.length()) / (2. * p.total);
            let t = (1. - d / reach.max(1e-8)).clamp(0., 1.);
            p.peak *= t * t * (3. - 2. * t);
            p.peak > 0.
        });
    }
}

// Build the compact Jacobi stencil once per stroke. Slot 0 is pinned and
// represents all fixed neighbors, including vertices outside the brush.
pub(super) struct ClothPatch {
    rows: Vec<(u32, f32, usize)>,
    edges: Vec<(usize, Vec3, f32)>,
    current: Vec<Vec3>,
    next: Vec<Vec3>,
}
impl ClothPatch {
    fn new(mesh: &Mesh, links: &SurfaceLinks, first: usize, pulls: &HashMap<u32, Pull>) -> Self {
        let point = |i: u32| Vec3::from(mesh.vertices[first + i as usize].position);
        let slots: HashMap<_, _> = pulls
            .keys()
            .enumerate()
            .map(|(slot, &i)| (i, slot + 1))
            .collect();
        let mut rows = Vec::with_capacity(pulls.len());
        let mut edges = Vec::with_capacity(pulls.len() * 4);
        for (&i, p) in pulls {
            for v in links.ring(mesh, first + i as usize) {
                let j = v - first as u32;
                let rest = point(j) - point(i);
                edges.push((slots.get(&j).copied().unwrap_or(0), rest, rest.length()));
            }
            rows.push((i, p.peak, edges.len()));
        }
        Self {
            rows,
            edges,
            current: vec![Vec3::ZERO; pulls.len() + 1],
            next: vec![Vec3::ZERO; pulls.len() + 1],
        }
    }
    fn solve(&mut self, deltas: &mut HashMap<u32, Vec3>, expansion: f32, stiffness: f32) {
        if stiffness == 0. {
            return;
        }
        for (slot, &(i, ..)) in self.rows.iter().enumerate() {
            self.current[slot + 1] = deltas.get(&i).copied().unwrap_or_default();
        }
        for _ in 0..5 {
            let mut start = 0;
            for (slot, &(_, peak, end)) in self.rows.iter().enumerate() {
                let delta = self.current[slot + 1];
                let mut correction = Vec3::ZERO;
                for &(j, rest, length) in &self.edges[start..end] {
                    let edge = rest + self.current[j] - delta;
                    correction +=
                        edge - edge.normalize_or_zero() * (length * (1. + expansion * peak));
                }
                self.next[slot + 1] =
                    delta + correction * (stiffness * peak / (end - start).max(1) as f32);
                start = end;
            }
            std::mem::swap(&mut self.current, &mut self.next);
        }
        deltas.clear();
        for (slot, &(i, ..)) in self.rows.iter().enumerate() {
            let d = self.current[slot + 1];
            if d != Vec3::ZERO && d.is_finite() {
                deltas.insert(i, d);
            }
        }
    }
}
