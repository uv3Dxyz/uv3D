//! A flat hierarchy of spatially sorted triangles. Leaves retain the original
//! triangle IDs so an edit can refit only their paths to the root.
use super::spatial::ray_triangle;
use glam::Vec3;

const LEAF: usize = 8;

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    const EMPTY: Self = Self {
        lo: Vec3::INFINITY,
        hi: Vec3::NEG_INFINITY,
    };

    fn include(&mut self, p: Vec3) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }

    fn union(self, b: Self) -> Self {
        Self {
            lo: self.lo.min(b.lo),
            hi: self.hi.max(b.hi),
        }
    }

    fn entry(self, p: Vec3, inv: Vec3, limit: f32) -> f32 {
        if self.lo.x > self.hi.x {
            return f32::INFINITY;
        }
        // On a box boundary a parallel axis imposes no distance constraint.
        let a = (self.lo - p) * inv;
        let b = (self.hi - p) * inv;
        let mut near = a.min(b);
        let mut far = a.max(b);
        if !inv.is_finite() {
            for axis in 0..3 {
                if !inv[axis].is_finite() {
                    if p[axis] < self.lo[axis] || p[axis] > self.hi[axis] {
                        return f32::INFINITY;
                    }
                    near[axis] = 0.;
                    far[axis] = f32::INFINITY;
                }
            }
        }
        let start = near.max_element().max(0.);
        if start <= limit.min(far.min_element()) {
            start
        } else {
            f32::INFINITY
        }
    }
}

pub(crate) struct SculptTree {
    boxes: Vec<Bounds>,
    order: Vec<u32>,
    leaves: Vec<u32>,
}

// Interleave three ten-bit coordinates into a Morton code.
fn spread(mut x: u32) -> u32 {
    x = (x | (x << 16)) & 0x030000ff;
    x = (x | (x << 8)) & 0x0300f00f;
    x = (x | (x << 4)) & 0x030c30c3;
    (x | (x << 2)) & 0x09249249
}

impl SculptTree {
    // Branch and bound over the same hierarchy used by projection brushes.
    // Return the signed closest distance using the reference face winding.
    pub fn deviation(&self, point: Vec3, triangle: impl Fn(usize) -> [Vec3; 3]) -> f32 {
        self.nearest(point, triangle).map_or(0., |(_, _, d)| d)
    }

    pub(crate) fn nearest(
        &self,
        point: Vec3,
        triangle: impl Fn(usize) -> [Vec3; 3],
    ) -> Option<(usize, glam::Vec2, f32)> {
        if self.order.is_empty() || !point.is_finite() {
            return None;
        }
        let mut bary = glam::Vec2::ZERO;
        let bound = |i: usize| {
            let b = self.boxes[i];
            (b.lo - point)
                .max(point - b.hi)
                .max(Vec3::ZERO)
                .length_squared()
        };
        let mut stack = smallvec::SmallVec::<[(usize, f32); 32]>::new();
        stack.push((1, 0.));
        let mut best = f32::INFINITY;
        let mut sign = 1.;
        let mut winner = usize::MAX;
        while let Some((node, d)) = stack.pop() {
            if d > best {
                continue;
            }
            if node >= self.boxes.len() / 2 {
                for &t in &self.order[self.range(node)] {
                    let id = t as usize;
                    let [a, b, c] = triangle(id);
                    let hit = super::spatial::closest([a, b, c], point);
                    if hit.distance_sq < best || (hit.distance_sq == best && id < winner) {
                        if hit.distance_sq == 0. {
                            return Some((id, hit.bary, 0.));
                        }
                        winner = id;
                        bary = hit.bary;
                        best = hit.distance_sq;
                        sign = if (b - a).cross(c - a).dot(hit.offset) < 0. {
                            -1.
                        } else {
                            1.
                        };
                    }
                }
            } else {
                let i = node * 2;
                let (l, r) = (bound(i), bound(i + 1));
                let mut push = |j, d| {
                    if d <= best && d < f32::INFINITY {
                        stack.push((j, d));
                    }
                };
                if l < r {
                    push(i + 1, r);
                    push(i, l);
                } else {
                    push(i, l);
                    push(i + 1, r);
                }
            }
        }
        if best.is_finite() {
            Some((winner, bary, sign * best.sqrt()))
        } else {
            None
        }
    }

    pub fn new(count: usize, triangle: impl Fn(usize) -> [Vec3; 3], editable: bool) -> Self {
        let mut bounds = Bounds::EMPTY;
        let mut centers = Vec::with_capacity(count);
        for i in 0..count {
            let [a, b, c] = triangle(i);
            let center = (a + b + c) / 3.;
            bounds.include(center);
            centers.push(center);
        }
        // Use cubic cells. Scaling each axis independently makes nearby
        // triangles on a shallow scan land in distant leaves.
        let scale = 1023. / (bounds.hi - bounds.lo).max_element().max(1e-20);
        let mut keys: Vec<_> = centers
            .iter()
            .enumerate()
            .map(|(i, &center)| {
                let cell = ((center - bounds.lo) * scale)
                    .as_uvec3()
                    .min(glam::UVec3::splat(1023));
                let code = spread(cell.x) | (spread(cell.y) << 1) | (spread(cell.z) << 2);
                (code, i as u32)
            })
            .collect();
        drop(centers);
        let mut scratch = vec![(0, 0); count];
        for shift in [0, 10, 20] {
            let mut offsets = [0usize; 1024];
            let bucket = |code: u32| ((code >> shift) & 1023u32) as usize;
            for &(code, _) in &keys {
                offsets[bucket(code)] += 1;
            }
            let mut start = 0;
            for pos in &mut offsets {
                let n = *pos;
                *pos = start;
                start += n;
            }
            for &pair in &keys {
                let pos = &mut offsets[bucket(pair.0)];
                scratch[*pos] = pair;
                *pos += 1;
            }
            std::mem::swap(&mut keys, &mut scratch);
        }
        drop(scratch);
        let start = count.div_ceil(LEAF).next_power_of_two();
        let mut tree = Self {
            boxes: vec![Bounds::EMPTY; start * 2],
            order: keys.into_iter().map(|(_, i)| i).collect(),
            leaves: if editable { vec![0; count] } else { vec![] },
        };
        for (i, chunk) in tree.order.chunks(LEAF).enumerate() {
            let node = start + i;
            for &t in chunk {
                if editable {
                    tree.leaves[t as usize] = node as u32;
                }
                for p in triangle(t as usize) {
                    tree.boxes[node].include(p);
                }
            }
        }
        for i in (1..start).rev() {
            tree.boxes[i] = tree.boxes[i * 2].union(tree.boxes[i * 2 + 1]);
        }
        tree
    }

    fn range(&self, node: usize) -> std::ops::Range<usize> {
        let i = (node - self.boxes.len() / 2) * LEAF;
        i..(i + LEAF).min(self.order.len())
    }

    pub fn refit(
        &mut self,
        ids: impl Iterator<Item = usize>,
        triangle: impl Fn(usize) -> [Vec3; 3],
    ) {
        let mut dirty: Vec<_> = ids.map(|i| self.leaves[i] as usize).collect();
        dirty.sort_unstable();
        dirty.dedup();
        for &node in &dirty {
            let mut bounds = Bounds::EMPTY;
            for &t in &self.order[self.range(node)] {
                for p in triangle(t as usize) {
                    bounds.include(p);
                }
            }
            self.boxes[node] = bounds;
        }
        while dirty.first().is_some_and(|&i| i > 1) {
            for i in &mut dirty {
                *i /= 2;
            }
            dirty.dedup();
            for &i in &dirty {
                self.boxes[i] = self.boxes[i * 2].union(self.boxes[i * 2 + 1]);
            }
        }
    }

    pub fn ray(
        &self,
        p: Vec3,
        dir: Vec3,
        limit: f32,
        triangle: impl Fn(usize) -> [Vec3; 3],
    ) -> Option<(usize, f32)> {
        if self.order.is_empty() || dir == Vec3::ZERO || !dir.is_finite() {
            return None;
        }
        let inv = dir.recip();
        let mut best = limit;
        let mut found = None;
        let mut stack = smallvec::SmallVec::<[(usize, f32); 32]>::new();
        stack.push((1, 0.));
        while let Some((node, near)) = stack.pop() {
            if near > best {
                continue;
            }
            if node >= self.boxes.len() / 2 {
                for &t in &self.order[self.range(node)] {
                    let i = t as usize;
                    if let Some((dist, _)) = ray_triangle(triangle(i), p, dir)
                        && (dist < best || (dist == best && found.is_none_or(|j| i < j)))
                    {
                        best = dist;
                        found = Some(i);
                    }
                }
            } else {
                let a = node * 2;
                let left = self.boxes[a].entry(p, inv, best);
                let right = self.boxes[a + 1].entry(p, inv, best);
                let mut push = |n, d: f32| {
                    if d.is_finite() {
                        stack.push((n, d));
                    }
                };
                if left < right {
                    push(a + 1, right);
                    push(a, left);
                } else {
                    push(a, left);
                    push(a + 1, right);
                }
            }
        }
        found.map(|i| (i, best))
    }
}

#[test]
fn sculpt_rays_match_exhaustive_search_before_and_after_a_refit() {
    // Non-power-of-two leaf count, coincident surfaces, parallel slab
    // intersections and a triangle that moves past the old root bounds.
    let mut tris: Vec<_> = (0..91)
        .map(|i| {
            let a = Vec3::new((i % 5) as f32, (i / 5 % 5) as f32, (i / 25 % 3) as f32);
            [a, a + Vec3::X, a + Vec3::Y]
        })
        .collect();
    let mut tree = SculptTree::new(tris.len(), |i| tris[i], true);
    for pass in 0..2 {
        if pass == 1 {
            tris[0] = tris[0].map(|v| v + Vec3::new(8., 0., 12.));
            tree.refit(std::iter::once(0), |i| tris[i]);
        }
        for x in 0..38 {
            for y in 0..23 {
                let p = Vec3::new(x as f32 * 0.25, y as f32 * 0.25, 15.);
                // Every triangle faces +Z. Test both sides and points
                // outside the footprint, where a ray would miss the mesh.
                for sample in [p, p - Vec3::Z * 16.] {
                    let nearest = tris
                        .iter()
                        .map(|&t| super::spatial::closest(t, sample).distance_sq)
                        .fold(f32::INFINITY, f32::min);
                    let signed = nearest.sqrt().copysign(sample.z);
                    assert!((tree.deviation(sample, |i| tris[i]) - signed).abs() < 1e-5);
                }
                for dir in [-Vec3::Z, Vec3::new(-0.15, 0.07, -1.)] {
                    let expected = tris
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &t)| ray_triangle(t, p, dir).map(|(d, _)| (i, d)))
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    assert_eq!(tree.ray(p, dir, f32::INFINITY, |i| tris[i]), expected);
                    assert_eq!(
                        tree.ray(p, dir, 4., |i| tris[i]),
                        expected.filter(|(_, d)| *d <= 4.)
                    );
                }
            }
        }
    }
}
