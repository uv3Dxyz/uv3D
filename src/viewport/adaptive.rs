//! Renderer-only navigation geometry. Selection, editing, exports and
//! path tracing always keep the full indexed mesh.
use crate::geometry::{Mesh, Vertex};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Adaptive {
    pub(crate) target: usize,
    candidate: Option<(Weak<Mesh>, Instant)>,
    source: Weak<Mesh>,
    budget: usize,
    worker: Option<std::thread::JoinHandle<Option<Arc<Mesh>>>>,
    proxy: Option<Arc<Mesh>>,
    pub(crate) displayed: Option<(usize, usize)>,
}

fn reduce(mesh: &Mesh, target: usize) -> Option<Arc<Mesh>> {
    if mesh.indices.len() / 3 <= target || target == 0 || mesh.vertices.is_empty() {
        return None;
    }
    let adapter = meshopt::VertexDataAdapter::new(
        bytemuck::cast_slice(&mesh.vertices),
        std::mem::size_of::<Vertex>(),
        0,
    )
    .ok()?;
    let indices = meshopt::simplify_sloppy(&mesh.indices, &adapter, target * 3, 1., None);
    if indices.is_empty() || indices.len() >= mesh.indices.len() {
        return None;
    }
    // Compact the draw buffers. Retain the original material, normals and part IDs.
    let mut remap = vec![u32::MAX; mesh.vertices.len()];
    let mut vertices = Vec::new();
    let mut out = Vec::with_capacity(indices.len());
    for id in indices {
        let new = &mut remap[id as usize];
        if *new == u32::MAX {
            *new = vertices.len() as u32;
            vertices.push(mesh.vertices[id as usize]);
        }
        out.push(*new);
    }
    Some(Arc::new(Mesh {
        vertices,
        indices: Arc::new(out),
        ..Default::default()
    }))
}

impl Adaptive {
    pub(crate) fn trim(&mut self, limit: u64) -> u64 {
        let bytes = self.proxy.as_ref().map_or(0, |p| p.buffer_bytes());
        if self.target == 0 || limit == 0 || self.source.strong_count() == 0 {
            self.proxy = None;
            self.source = Weak::new();
            if self.target == 0 || limit == 0 {
                self.candidate = None;
            }
            return 0;
        }
        if bytes > limit {
            // Remember this source so an oversized proxy is not rebuilt every frame.
            self.proxy = None;
            return 0;
        }
        bytes
    }
    pub(super) fn draw(
        &mut self,
        ctx: &eframe::egui::Context,
        mesh: &Arc<Mesh>,
        moving: bool,
    ) -> Option<Arc<Mesh>> {
        if self.worker.as_ref().is_some_and(|job| job.is_finished()) {
            self.proxy = self.worker.take()?.join().ok().flatten();
        }
        if self.target == 0 || mesh.indices.len() / 3 <= self.target {
            return None;
        }
        if self.source.as_ptr() != Arc::as_ptr(mesh) || self.target != self.budget {
            if self.worker.is_some() {
                return None;
            }
            // Avoid simplifying every intermediate frame during playback or a drag.
            const SETTLE: Duration = Duration::from_millis(80);
            let (candidate, since) = self
                .candidate
                .get_or_insert_with(|| (Arc::downgrade(mesh), Instant::now()));
            if candidate.as_ptr() != Arc::as_ptr(mesh) {
                *candidate = Arc::downgrade(mesh);
                *since = Instant::now();
            }
            if let Some(wait) = SETTLE.checked_sub(since.elapsed()) {
                ctx.request_repaint_after(wait);
                return None;
            }
            self.candidate = None;
            self.proxy = None;
            self.budget = self.target;
            self.source = Arc::downgrade(mesh);
            let input = mesh.clone();
            let target = self.target;
            let wake = ctx.clone();
            self.worker = std::thread::Builder::new()
                .name("Navigation mesh".into())
                .spawn(move || {
                    let result = reduce(&input, target);
                    wake.request_repaint();
                    result
                })
                .ok();
            return None;
        }
        if !moving {
            return None;
        }
        let proxy = self.proxy.clone()?;
        self.displayed = Some((proxy.indices.len() / 3, mesh.indices.len() / 3));
        Some(proxy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn performance_navigation_reduces_only_render_buffers() {
        use crate::geometry::{Primitive, Tube};
        let m = Mesh::join(&[Primitive::Tube(Tube::TORUS)]);
        let full = m.indices.clone();
        let proxy = reduce(&m, 800).unwrap();
        assert!(proxy.indices.len() < full.len());
        assert!(
            proxy
                .indices
                .iter()
                .all(|i| (*i as usize) < proxy.vertices.len())
        );
        assert_eq!(m.indices, full);
        assert!(reduce(&m, 0).is_none());
    }

    #[test]
    fn performance_navigation_uses_only_the_current_mesh_while_moving() {
        use crate::geometry::{Primitive, Tube};
        let ctx = eframe::egui::Context::default();
        let mesh = Arc::new(Mesh::join(&[Primitive::Tube(Tube::TORUS)]));
        let mut adaptive = Adaptive {
            target: 800,
            ..Default::default()
        };
        assert!(adaptive.draw(&ctx, &mesh, true).is_none());
        assert!(adaptive.worker.is_none());
        adaptive.trim(u64::MAX);
        adaptive.candidate.as_mut().unwrap().1 -= Duration::from_secs(1);
        assert!(adaptive.draw(&ctx, &mesh, true).is_none());
        let start = Instant::now();
        while !adaptive.worker.as_ref().unwrap().is_finished() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(adaptive.draw(&ctx, &mesh, false).is_none());
        assert!(adaptive.draw(&ctx, &mesh, true).is_some());
        let replacement = Arc::new(Mesh::join(&[Primitive::Tube(Tube::TORUS)]));
        assert!(adaptive.draw(&ctx, &replacement, true).is_none());
        assert_eq!(adaptive.trim(0), 0);
        assert!(adaptive.draw(&ctx, &mesh, true).is_none());
    }
}
