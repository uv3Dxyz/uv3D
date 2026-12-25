//! Budget retained evaluation data between frames. Eviction happens after
//! drawing, outside model/attribute borrows and never cancels live work.
use super::*;
use std::time::Instant;

pub(super) fn part_bytes(p: &Part) -> u64 {
    let (verts, tris) = p.shape.counts();
    let layers: u64 = p
        .deformations
        .iter()
        .map(|d| (d.vertices.len() * 4 + d.positions.len() * 12 + d.weights.len() * 4) as u64)
        .sum();
    verts as u64 * 48 + tris as u64 * 32 + layers
}

#[derive(Default, Debug)]
pub(super) struct Tracker {
    clock: u64,
    recent: HashMap<NodeId, Record>,
}
#[derive(Default, Debug)]
struct Record {
    tick: u64,
    preview: bool,
    bytes: u64,
    last_us: f64,
    peak_us: f64,
    calls: u64,
}
impl ModelCache {
    pub(crate) fn measured(&self, id: NodeId, index: usize, start: Instant, parts: &[Part]) {
        let elapsed = start.elapsed().as_secs_f64() * 1e6;
        let size = parts.iter().map(part_bytes).sum::<u64>();
        let mut stats = self.budget.borrow_mut();
        stats.clock += 1;
        let tick = stats.clock;
        let r = stats.recent.entry(id).or_default();
        r.tick = tick;
        r.preview |= self.in_preview();
        if index == 0 {
            r.bytes = 0;
        }
        r.bytes = r.bytes.saturating_add(size);
        r.last_us = elapsed;
        r.peak_us = elapsed.max(r.peak_us);
        r.calls += 1;
    }

    pub(crate) fn profile(&self) -> Vec<(NodeId, u64, f64, f64, u64)> {
        let mut rows: Vec<_> = self
            .budget
            .borrow()
            .recent
            .iter()
            .map(|(&id, r)| (id, r.bytes, r.last_us, r.peak_us, r.calls))
            .collect();
        rows.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
        rows
    }

    pub(crate) fn trim(&mut self, limit: u64) -> (u64, usize) {
        let stats = self.budget.get_mut();
        let mut used = 0u64;
        // A visible asynchronous result is part of the working scene. Evicting
        // it each frame would continually restart the job and flash its input.
        // Once hidden it returns to the ordinary LRU on the very next trim.
        for (&id, r) in &mut stats.recent {
            r.preview &= self.processing.get_mut().contains_key(&id)
                || self.deformers.get_mut().contains_key(&id)
                || self.alignments.get_mut().contains_key(&id)
                || self.symmetry.get_mut().contains_key(&id);
            if !r.preview {
                used += r.bytes;
            }
        }
        if let Some(cache) = self.disk.get_mut() {
            if cache.bytes() > limit {
                cache.release();
            }
            used += cache.bytes();
        }
        let mut order = Vec::new();
        for (&id, r) in &mut stats.recent {
            if !std::mem::take(&mut r.preview) && used > limit {
                order.push((r.tick, id));
            }
        }
        order.sort_unstable();
        let mut evicted = 0;
        for (_, id) in order {
            if used <= limit {
                break;
            }
            used -= stats.recent.remove(&id).unwrap().bytes;
            self.processing.get_mut().remove(&id);
            self.conversions.get_mut().remove(&id);
            self.smoothing.get_mut().remove(&id);
            self.blends.get_mut().remove(&id);
            self.skinning.get_mut().remove(&id);
            self.weights.get_mut().remove(&id);
            self.wraps.get_mut().remove(&id);
            self.alignments.get_mut().remove(&id);
            self.symmetry.get_mut().remove(&id);
            self.uv.get_mut().remove(&id);
            self.drawings.get_mut().remove(&id);
            self.deformers.get_mut().remove(&id);
            self.applied.get_mut().remove(&id);
            self.joined.get_mut().remove(&id);
            self.entries.get_mut().retain(|(n, _), _| *n != id);
            self.resampling
                .get_mut()
                .retain(|(a, b, _), _| *a != id && *b != id);
            evicted += 1;
        }
        (used, evicted)
    }
}
