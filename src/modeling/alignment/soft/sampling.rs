//! Cover the input with control vertices at a given geodesic spacing.
//! Walking mesh edges keeps influences from jumping across gaps between
//! fingers, lips, or separate shells.
use super::*;
use smallvec::SmallVec;
use std::collections::BinaryHeap;

type Links = SmallVec<[(u32, f32); 6]>;
pub(super) struct Adjacency(Vec<Links>);

#[derive(Clone, Copy, PartialEq)]
struct Visit(f32, u32);
impl Eq for Visit {}
impl Ord for Visit {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .0
            .total_cmp(&self.0)
            .then_with(|| self.1.cmp(&other.1))
    }
}
impl PartialOrd for Visit {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub(super) struct Controls {
    pub ids: Vec<usize>,
    pub edges: Vec<[u32; 2]>,
    pub blend: Vec<SmallVec<[(u32, f32); 6]>>,
}

impl Adjacency {
    pub fn new(positions: &[Vec3], edges: &[[u32; 2]]) -> Self {
        let mut rows = vec![Links::new(); positions.len()];
        for &[a, b] in edges {
            let d = positions[a as usize].distance(positions[b as usize]);
            rows[a as usize].push((b, d));
            rows[b as usize].push((a, d));
        }
        Self(rows)
    }

    pub fn sample(&self, positions: &[Vec3], edges: &[[u32; 2]], radius: f32) -> Controls {
        let mut ids = Vec::new();
        let mut blend = vec![Links::new(); self.0.len()];
        let mut nearest = vec![(0u32, f32::INFINITY); self.0.len()];
        let mut seen = vec![(u32::MAX, 0.); self.0.len()];
        let mut heap = BinaryHeap::new();
        let reach = radius * 2.35;
        for i in 0..self.0.len() {
            if nearest[i].1 <= radius {
                continue;
            }
            let k = ids.len() as u32;
            ids.push(i);
            heap.push(Visit(0., i as u32));
            seen[i] = (k, 0.);
            while let Some(Visit(d, j)) = heap.pop() {
                let j = j as usize;
                if d > seen[j].1 {
                    continue;
                }
                if d < nearest[j].1 {
                    nearest[j] = (k, d);
                }
                // Use the chord for a rounder kernel on quad grids, and
                // taper to zero at the end of the geodesic support.
                let chord = positions[i].distance(positions[j]);
                let w = (1. - (chord / reach).powi(2)).max(0.).powi(2) * (1. - (d / reach).powi(2));
                blend[j].push((k, w));
                for &(v, len) in &self.0[j] {
                    let next = d + len;
                    let best = &mut seen[v as usize];
                    if next < reach && (best.0 != k || next < best.1) {
                        *best = (k, next);
                        heap.push(Visit(next, v));
                    }
                }
            }
        }
        for row in &mut blend {
            let total = row.iter().map(|p| p.1).sum::<f32>();
            for p in row {
                p.1 /= total;
            }
        }
        // Only connect adjacent Voronoi regions. An ordinary k-nearest
        // graph could link opposite walls of a thin shell.
        let mut links = Vec::new();
        for &[a, b] in edges {
            let i = nearest[a as usize].0;
            let j = nearest[b as usize].0;
            if i != j {
                links.push([i.min(j), i.max(j)]);
            }
        }
        links.sort_unstable();
        links.dedup();
        Controls {
            ids,
            edges: links,
            blend,
        }
    }
}

impl Controls {
    pub fn transfer(&self, rest: &[Vec3], delta: &[Vec3], rotations: &[Quat], out: &mut [Vec3]) {
        for (i, row) in self.blend.iter().enumerate() {
            out[i] = row
                .iter()
                .map(|&(j, w)| {
                    let j = j as usize;
                    let arm = rest[i] - rest[self.ids[j]];
                    w * (delta[j] + (rotations[j] * arm - arm))
                })
                .sum();
        }
    }
}
