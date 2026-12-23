use super::{Mesh, Objects, Picker, Scene, Sculpt, Stroke, View};
use crate::{
    geometry::triangulate,
    graph::Part,
    renderer::{Live, LiveMesh},
    viewport::{
        pick::{SculptIndex, SurfaceLinks},
        ranges,
    },
};
use glam::{Mat4, Vec3};
use std::sync::Arc;

// The graph stays immutable during a drag. Frozen geometry is shared by
// every probe. Only the live display receives intermediate mouse samples.
pub(in crate::viewport) struct Cache {
    pub(super) parts: Vec<Part>,
    input: Arc<Mesh>,
    pub original: Arc<Mesh>,
    pub frozen: Arc<Mesh>,
    index: Arc<SculptIndex>,
    pub links: Arc<SurfaceLinks>,
    pub live: Live,
    paint: Option<std::sync::Weak<Vec<crate::graph::SurfacePaint>>>,
    show_sets: bool,
    pub heat: super::display::Heat,
    mirrors: [Arc<std::sync::OnceLock<Arc<Vec<u32>>>>; 3],
}

impl Objects {
    // Let navigation and drawing continue during the initial index build.
    // A very early press waits for the matching build to preserve the stroke.
    pub(in crate::viewport) fn prepare_sculpt(
        &mut self,
        scene: &Scene,
        sculpt: &Sculpt,
        press: bool,
        ctx: &eframe::egui::Context,
    ) {
        if self.sculpt_cache.is_some() {
            return;
        }
        if let Some(task) = &self.sculpt_build {
            if !press && !task.is_finished() {
                return;
            }
            if let Ok(cache) = self.sculpt_build.take().unwrap().join()
                && cache.matches(scene)
            {
                self.cache.surface = Some(cache.links.clone());
                self.sculpt_cache = Some(cache);
                return;
            }
        }
        let mut upstream = Scene {
            parts: scene.parts.clone(),
        };
        sculpt.strip(&mut upstream.parts);
        let input = self.mesh(&upstream, None);
        let original = self.mesh(scene, None);
        let links = self.cache.surface.clone();
        if !press && original.vertices.len() >= 100_000 {
            let parts = scene.parts.clone();
            let base = input.clone();
            let mesh = original.clone();
            let existing = links.clone();
            let ctx = ctx.clone();
            self.sculpt_build = std::thread::Builder::new()
                .name("Sculpt index".into())
                .spawn(move || {
                    let result = Box::new(Cache::new(parts, base, mesh, existing));
                    ctx.request_repaint();
                    result
                })
                .ok();
            if self.sculpt_build.is_some() {
                return;
            }
        }
        let cache = Cache::new(scene.parts.clone(), input, original, links);
        self.cache.surface = Some(cache.links.clone());
        self.sculpt_cache = Some(Box::new(cache));
    }
}

impl Cache {
    fn new(
        parts: Vec<Part>,
        input: Arc<Mesh>,
        original: Arc<Mesh>,
        links: Option<Arc<SurfaceLinks>>,
    ) -> Self {
        let scene = Scene { parts };
        let links = links.unwrap_or_else(|| Arc::new(SurfaceLinks::new(&original)));
        drop(links.brush());
        let index = Arc::new(SculptIndex::new(&original, &scene));
        Self {
            parts: scene.parts,
            input,
            frozen: Arc::new((*original).clone()),
            index,
            links,
            live: LiveMesh::new(&original),
            paint: Default::default(),
            show_sets: false,
            heat: Default::default(),
            mirrors: Default::default(),
            original,
        }
    }

    pub fn matches(&self, scene: &Scene) -> bool {
        crate::modeling::same_geometry(&self.parts, &scene.parts)
            && self.parts.iter().zip(&scene.parts).all(|(p, q)| {
                p.material_ranges == q.material_ranges && p.owner == q.owner && p.paint == q.paint
            })
    }

    pub fn picker(&self, view: &View) -> Picker {
        Picker::sculpt(
            view,
            self.frozen.clone(),
            self.index.clone(),
            Mat4::IDENTITY,
        )
    }

    pub fn mirror_indices(&self, axis: usize) -> Arc<Vec<u32>> {
        self.mirrors[axis]
            .get_or_init(|| Arc::new(crate::modeling::mirror_indices(&self.input, axis)))
            .clone()
    }

    pub fn warm_mirror(&self, axis: usize) -> Option<std::thread::JoinHandle<()>> {
        if self.input.vertices.len() < 100_000 || self.mirrors[axis].get().is_some() {
            return None;
        }
        let target = self.mirrors[axis].clone();
        let input = self.input.clone();
        std::thread::Builder::new()
            .name("Sculpt symmetry".into())
            .spawn(move || {
                target.get_or_init(|| Arc::new(crate::modeling::mirror_indices(&input, axis)));
            })
            .ok()
    }

    // Synchronize on load, undo and global mask operations. Interactive
    // strokes update individual vertices directly in preview and finish.
    pub fn sync_paint(&mut self, scene: &Scene, sculpt: &Sculpt, show_sets: bool) {
        if self
            .paint
            .as_ref()
            .is_some_and(|p| p.as_ptr() == Arc::as_ptr(&sculpt.paint))
            && show_sets == self.show_sets
        {
            return;
        }
        let pristine = self.paint.is_none();
        self.paint = Some(Arc::downgrade(&sculpt.paint));
        self.show_sets = show_sets;
        if pristine && sculpt.paint.is_empty() {
            return;
        }
        let frozen = Arc::make_mut(&mut self.frozen);
        let mut live = self.live.write().unwrap();
        let mut changed = Vec::new();
        for r in ranges(scene) {
            let paint = sculpt.surface(&r.part.key);
            let count = r.len(crate::graph::Element::Vertex);
            let masks = paint
                .filter(|p| !p.mask.empty())
                .map(|p| p.mask.dense(count));
            let groups = paint
                .filter(|p| show_sets && !p.sets.empty())
                .map(|p| p.sets.dense(r.len(crate::graph::Element::Face)));
            let colors = (!r.part.paint.empty()).then(|| r.part.paint.dense(count));
            for i in 0..count {
                let v = r.first + i;
                let mask = masks.as_ref().map_or(0., |m| m[i]);
                let mut color = colors.as_ref().map_or([0; 4], |c| c[i]);
                if let Some(sets) = &groups {
                    let group = self
                        .links
                        .faces(v as u32)
                        .map(|f| sets[f as usize - r.face])
                        .find(|&g| g != 0)
                        .unwrap_or_default();
                    if group != 0 {
                        color = super::group_color(group);
                    }
                }
                let vertex = &mut frozen.vertices[v];
                if vertex.weight != -1. - mask || vertex.preview != color {
                    vertex.weight = -1. - mask;
                    vertex.preview = color;
                    live.mesh.vertices[v] = *vertex;
                    changed.push(v as u32);
                }
            }
        }
        live.mark(&changed, &[]);
    }

    pub fn preview(&mut self, scene: &Scene, stroke: &mut Stroke) {
        let mut live = self.live.write().unwrap();
        let mut changed = Vec::new();
        for r in ranges(scene) {
            let Some(part) = stroke.parts.get_mut(&r.part.key) else {
                continue;
            };
            for i in part.changed.drain(..) {
                let v = r.first + i as usize;
                if stroke.brush.kind.paints() {
                    let vertex = &mut live.mesh.vertices[v];
                    *vertex = self.frozen.vertices[v];
                    if let Some(mask) = part.mask.get(&i) {
                        vertex.weight = -1. - mask;
                    }
                    if let Some(&color) = part.colors.get(&i) {
                        vertex.preview = color;
                    }
                    changed.push(v as u32);
                    continue;
                }
                let origin = Vec3::from(self.frozen.vertices[v].position);
                let delta = part.deltas.get(&i).copied().unwrap_or_default();
                let p = (origin + delta * stroke.inputs.influence.unwrap_or(1.)).to_array();
                if live.mesh.vertices[v].position != p {
                    live.mesh.vertices[v].position = p;
                    changed.push(v as u32);
                }
            }
        }
        if stroke.brush.kind.paints() {
            live.mark(&changed, &[]);
        } else {
            self.heat
                .preview(&self.parts, &mut live.mesh, &self.frozen, &changed);
            self.refresh(&mut live, changed);
        }
    }

    // Recompute the complete area-weighted normal fan, including unchanged
    // triangles just outside the brush. Keep the same sum order as Mesh.
    fn refresh(&self, live: &mut LiveMesh, mut changed: Vec<u32>) -> (Vec<u32>, Vec<u32>) {
        if changed.is_empty() {
            return Default::default();
        }
        let mesh = &mut live.mesh;
        let mut faces: Vec<_> = changed.iter().flat_map(|&v| self.links.faces(v)).collect();
        faces.sort_unstable();
        faces.dedup();
        let mut polygons = Vec::new();
        let mut tris = Vec::new();
        for &face in &faces {
            let f = mesh.faces.get(face as usize);
            changed.extend_from_slice(f);
            if f.len() > 4 {
                tris.clear();
                triangulate(f, &mesh.vertices, &mut tris);
                let span = mesh.faces.indices(face as usize);
                if mesh.indices[span.clone()] != tris {
                    Arc::make_mut(&mut mesh.indices)[span].copy_from_slice(&tris);
                    polygons.push(face);
                }
            }
        }
        changed.sort_unstable();
        changed.dedup();
        for &v in &changed {
            let mut n = Vec3::ZERO;
            for face in self.links.faces(v) {
                for &ids in mesh.indices[mesh.faces.indices(face as usize)]
                    .as_chunks::<3>()
                    .0
                {
                    if ids.contains(&v) {
                        let [a, b, c] = ids.map(|i| Vec3::from(mesh.vertices[i as usize].position));
                        n += (b - a).cross(c - a);
                    }
                }
            }
            mesh.vertices[v as usize].normal = n
                .try_normalize()
                .map_or(self.input.vertices[v as usize].normal, |n| n.to_array());
        }
        live.mark(&changed, &polygons);
        (changed, faces)
    }

    pub fn finish(&mut self, scene: &mut Scene, stroke: Stroke, mut sculpt: Option<&mut Sculpt>) {
        let mut edits = stroke.parts;
        // Drop all shared snapshot references before updating it in place.
        drop(stroke.mirrors);
        drop(stroke.picker);
        let mut live = self.live.write().unwrap();
        let mut changed = Vec::new();
        if stroke.brush.kind.paints() {
            let frozen = Arc::make_mut(&mut self.frozen);
            for r in ranges(scene) {
                let Some(part) = edits.remove(&r.part.key) else {
                    continue;
                };
                if part.mask.is_empty() && part.colors.is_empty() && part.sets.is_empty() {
                    continue;
                }
                for &i in part.mask.keys().chain(part.colors.keys()) {
                    let v = r.first + i as usize;
                    if sculpt.is_some() {
                        frozen.vertices[v] = live.mesh.vertices[v];
                    } else {
                        live.mesh.vertices[v] = frozen.vertices[v];
                    }
                    changed.push(v as u32);
                }
                if let Some(s) = &mut sculpt {
                    let p = s.surface_mut(&r.part.key);
                    for (i, w) in part.mask {
                        p.mask.set(i, w);
                    }
                    for (f, set) in part.sets {
                        p.sets.set(f, set);
                    }
                    if stroke.brush.kind == super::BrushKind::FaceSet {
                        // Only the incident face fans can change color on release.
                        for &i in part.colors.keys() {
                            let v = r.first + i as usize;
                            let color = self
                                .links
                                .faces(v as u32)
                                .map(|f| p.sets.get(f - r.face as u32))
                                .find(|&g| g != 0)
                                .map_or_else(|| r.part.paint.get(i), super::group_color);
                            frozen.vertices[v].preview = color;
                            live.mesh.vertices[v].preview = color;
                        }
                    }
                    if stroke.brush.kind.color() {
                        if p.colors.empty() {
                            p.colors = r.part.paint.clone();
                        }
                        for (i, color) in part.colors {
                            p.colors.set(i, color);
                        }
                    }
                }
            }
            if let Some(s) = sculpt {
                self.paint = Some(Arc::downgrade(&s.paint));
                for part in &mut scene.parts {
                    if let Some(p) = s.surface(&part.key)
                        && !p.colors.empty()
                    {
                        part.paint = p.colors.clone();
                    }
                }
                self.parts.clone_from(&scene.parts);
            }
            live.mark(&changed, &[]);
            return;
        }
        if let Some(s) = &sculpt {
            s.strip(&mut scene.parts);
        }
        let mut measure = self.heat.stop_preview();
        for r in ranges(scene) {
            let Some(part) = edits.remove(&r.part.key) else {
                continue;
            };
            if sculpt.is_none() {
                // Include previously moved vertices that returned to the origin
                // during the drag. Procedural inputs can have analytic normals.
                for &i in part.pulls.keys().chain(part.closest.keys()) {
                    let v = r.first + i as usize;
                    live.mesh.vertices[v] = self.frozen.vertices[v];
                    changed.push(v as u32);
                }
                continue;
            }
            let mut deltas: Vec<_> = part.deltas.into_iter().collect();
            deltas.sort_unstable_by_key(|e| e.0);
            if let Some(s) = &mut sculpt {
                s.accumulate(&r.part.key, &mut deltas);
            }
            for (i, d) in deltas {
                let v = r.first + i as usize;
                let p = (Vec3::from(self.input.vertices[v].position) + d).to_array();
                if self.heat.ready() && live.mesh.vertices[v].position != p {
                    measure.push(v as u32);
                }
                live.mesh.vertices[v].position = p;
                changed.push(v as u32);
            }
        }
        if sculpt.is_some() && !measure.is_empty() {
            measure.sort_unstable();
            measure.dedup();
            // Only outstanding measurements need to be flushed on release.
            measure.retain(|&v| {
                live.mesh.vertices[v as usize].position != self.frozen.vertices[v as usize].position
            });
            self.heat.update(&self.parts, &mut live.mesh, &measure);
        }
        let (vertices, faces) = self.refresh(&mut live, changed);
        if let Some(s) = sculpt {
            self.heat.record(&vertices);
            s.apply(&mut scene.parts);
            self.parts.clone_from(&scene.parts);
            if !vertices.is_empty() {
                let frozen = Arc::make_mut(&mut self.frozen);
                for &v in &vertices {
                    frozen.vertices[v as usize] = live.mesh.vertices[v as usize];
                }
                // A polygon can have been retriangulated on any earlier
                // sample, even if the release didn't move its vertices.
                if frozen.faces.has_ngons {
                    for &face in &faces {
                        let span = frozen.faces.indices(face as usize);
                        if span.len() > 6
                            && frozen.indices[span.clone()] != live.mesh.indices[span.clone()]
                        {
                            Arc::make_mut(&mut frozen.indices)[span.clone()]
                                .copy_from_slice(&live.mesh.indices[span]);
                        }
                    }
                }
                Arc::get_mut(&mut self.index)
                    .unwrap()
                    .refit(frozen, scene, &vertices, &faces);
            }
        } else {
            for v in vertices {
                live.mesh.vertices[v as usize] = self.frozen.vertices[v as usize];
            }
        }
    }
}

#[test]
fn committed_concave_polygon_picks_the_preview_triangulation() {
    use crate::{geometry::Primitive, obj::ObjMesh, viewport::Viewport};
    use eframe::egui::{Pos2, Rect, vec2};
    let data = ObjMesh::generated(
        vec![
            [-1., 0., -1.],
            [1., 0., -1.],
            [1., 0., 1.],
            [0., 0., 1.5],
            [-1., 0., 1.],
        ],
        vec![smallvec::smallvec![0, 1, 2, 3, 4]],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let shape = Primitive::Obj(Some(Arc::new(data)));
    let mesh = Arc::new(Mesh::join(std::slice::from_ref(&shape)));
    let part = Part::new(1, 1, vec![], shape, Default::default());
    let mut scene = Scene { parts: vec![part] };
    let mut cache = Cache::new(scene.parts.clone(), mesh.clone(), mesh.clone(), None);
    let view = Viewport::default().view(Rect::from_min_size(Pos2::ZERO, vec2(640., 480.)));
    let picker = Arc::new(cache.picker(&view));
    let mirrors = super::Mirrors::new([false; 3], &scene, &picker, cache.links.brush());
    let mut stroke = Stroke::new(
        picker,
        &scene,
        &view,
        view.rect.center(),
        Default::default(),
        Default::default(),
        mirrors,
    );
    let edit = stroke.parts.entry(scene.parts[0].key.clone()).or_default();
    edit.deltas.insert(3, -Vec3::Z * 2.);
    edit.changed.push(3);
    cache.preview(&scene, &mut stroke);
    let preview = cache.live.read().unwrap().mesh.indices.clone();
    assert_ne!(preview, mesh.indices);
    cache.finish(&mut scene, stroke, Some(&mut Sculpt::default()));
    assert_eq!(cache.frozen.indices, preview);
    assert!(
        cache
            .picker(&view)
            .surface(view.screen(Vec3::Z * 0.75))
            .is_none()
    );
}
