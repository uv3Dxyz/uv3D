use super::{
    Objects, modal_cancelled,
    paint::{self, Adjustment, Brush, BrushKind, Dab, Mirrors},
    pick::{Picker, View},
};
mod cache;
use crate::{
    geometry::Mesh,
    graph::{AttributeType, Element, Graph, Kind, MeshKey, NodeId, Scene, Sculpt},
    modeling::SculptReference,
    ui::*,
};
use ahash::HashMap;
pub(super) use cache::Cache;
use eframe::egui::*;
use glam::{Mat4, Vec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

// Snapshot only the meshes the active brush needs. Clone and CloneProject
// share the Reference mesh until a separate Clone Source is connected.
#[derive(Default)]
pub(super) struct SculptInputs {
    source: Option<Arc<SculptReference>>,
    reference: Option<Arc<SculptReference>>,
    worker: Option<std::thread::JoinHandle<Prepared>>,
}

struct Prepared {
    reference: bool,
    surface: Option<Arc<SculptReference>>,
}

impl SculptInputs {
    pub(super) fn loading(&self) -> bool {
        self.worker.is_some()
    }

    fn collect(&mut self) {
        if let Some(worker) = self.worker.take()
            && let Ok(result) = worker.join()
        {
            let slot = if result.reference {
                &mut self.reference
            } else {
                &mut self.source
            };
            *slot = result.surface;
        }
    }

    // Warm up the selected brush while the user moves from the menu to the
    // canvas. Only the matching snapshot can be used by snapshot() below.
    pub(super) fn prepare(
        &mut self,
        graph: &Graph,
        id: NodeId,
        kind: BrushKind,
        cache: &Cache,
        ctx: &Context,
    ) {
        if let Some(task) = &self.worker {
            if !task.is_finished() {
                return;
            }
            self.collect();
        }
        if !kind.uses_sculpt_inputs() {
            return;
        }
        let node = graph.get(id).unwrap();
        let source = node.inputs[2].filter(|&s| Some(s) != node.inputs[1]);
        for (reference, input) in [(true, node.inputs[1]), (false, source)] {
            let Some(input) = input else { continue };
            let project = reference && kind.projects();
            let clone = kind.clones() && (reference == source.is_none());
            if !project && !clone {
                continue;
            }
            let Some(parts) = graph.models.preview(|| {
                let surface = graph.evaluate_node(input);
                (!graph.models.preview_incomplete() && surface.counts().0 >= 100_000)
                    .then_some(surface.parts)
            }) else {
                continue;
            };
            let slot = if reference {
                &self.reference
            } else {
                &self.source
            };
            let existing = slot.as_ref().filter(|s| s.matches(&parts)).cloned();
            if existing.as_ref().is_some_and(|s| {
                (!project || s.indexed()) && (!clone || s.checked(&cache.original))
            }) {
                continue;
            }
            let target = cache.original.clone();
            let base = cache.parts.clone();
            self.worker = std::thread::Builder::new()
                .name("Sculpt reference".into())
                .spawn(move || {
                    let surface =
                        existing.or_else(|| SculptReference::new(parts).ok().map(Arc::new));
                    if let Some(s) = &surface {
                        if project {
                            let _ = s.validate_project();
                        }
                        if clone {
                            let _ = s.validate_clone(&target, &base);
                        }
                    }
                    Prepared { reference, surface }
                })
                .ok();
            if self.worker.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                break;
            }
        }
    }
    fn snapshot(
        cache: &mut Option<Arc<SculptReference>>,
        graph: &Graph,
        id: NodeId,
    ) -> Result<Arc<SculptReference>, &'static str> {
        let parts = graph.evaluate_node(id).parts;
        if let Some(mesh) = cache
            && mesh.matches(&parts)
        {
            return Ok(mesh.clone());
        }
        let mesh = Arc::new(SculptReference::new(parts)?);
        *cache = Some(mesh.clone());
        Ok(mesh)
    }

    fn for_stroke(
        &mut self,
        graph: &Graph,
        id: NodeId,
        scene: &Scene,
        mesh: &Mesh,
        kind: BrushKind,
    ) -> Result<Self, &'static str> {
        let mut inputs = Self::default();
        if !kind.uses_sculpt_inputs() {
            return Ok(inputs);
        }
        self.collect();
        let node = graph.get(id).unwrap();
        let reference = node.inputs[1];
        let source = node.inputs[2].filter(|&id| Some(id) != reference);
        if kind.uses_reference(source.is_some()) {
            let id = reference.ok_or("Connect a mesh to the Sculpt node’s Reference input.")?;
            let surface = Self::snapshot(&mut self.reference, graph, id)?;
            if kind.projects() {
                surface.validate_project()?;
                inputs.reference = Some(surface.clone());
            }
            if kind.clones() && source.is_none() {
                inputs.source = Some(surface);
            }
        }
        if kind.clones()
            && let Some(id) = source
        {
            inputs.source = Some(Self::snapshot(&mut self.source, graph, id)?);
        }
        if let Some(source) = &inputs.source {
            source.validate_clone(mesh, &scene.parts)?;
        }
        Ok(inputs)
    }
}

// Grab freezes a weighted screen-to-local displacement at mouse-down. Even if
// the pointer leaves the mesh, the same vertices keep following it.
#[derive(Default)]
struct Pull {
    right: Vec3,
    down: Vec3,
    total: f32,
    peak: f32,
    origin: Vec2,
    moved: Vec2,
}

impl Pull {
    fn add(&mut self, right: Vec3, down: Vec3, weight: f32, origin: Vec2) {
        self.right += right * weight;
        self.down += down * weight;
        self.total += weight;
        if weight > self.peak {
            self.origin = origin;
            self.peak = weight;
        }
    }

    fn displacement(&self, drag: Vec2) -> Vec3 {
        // Blend overlapping mirror copies so the center seam stays on its
        // plane and a vertex on two brush footprints doesn't move twice.
        (self.right * drag.x + self.down * drag.y) / self.total
    }

    // Follow the moving tip in short steps. Vertices left behind drop out of
    // the brush, preserving the curve of the stroke instead of a straight tug.
    fn hook(&mut self, from: Vec2, to: Vec2, brush: Brush) -> Vec3 {
        let steps = ((to - from).length() / (brush.radius * 0.1).max(1.))
            .ceil()
            .max(1.);
        let step = (to - from) / steps;
        let pinch = 0.35 * step.length() / brush.radius;
        for i in 0..steps as usize {
            let toward = from + step * i as f32 - (self.origin + self.moved);
            let distance = toward.length() / brush.radius;
            if distance < 1. {
                let influence = brush.sculpt_weight(1. - distance).min(self.peak);
                self.moved += (step + toward * pinch) * influence;
            }
        }
        self.displacement(self.moved)
    }
}

#[derive(Default)]
struct PartStroke {
    pulls: HashMap<u32, Pull>,
    closest: HashMap<u32, f32>,
    projections: HashMap<u32, (Vec3, Option<Vec3>)>,
    projected: bool,
    deltas: HashMap<u32, Vec3>,
    changed: Vec<u32>,
}

struct Ray {
    vertex: u32,
    origin: Vec3,
    normal: Vec3,
    hit: Option<Vec3>,
}

fn project_rays(surface: &SculptReference, rays: &mut [Ray]) {
    let trace = |batch: &mut [Ray]| {
        for r in batch {
            r.hit = surface.project(r.origin, r.normal);
        }
    };
    let workers = if rays.len() < 1024 {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8)
            .min(rays.len() / 512)
    };
    if workers == 1 {
        return trace(rays);
    }
    let size = rays.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let mut batches = rays.chunks_mut(size);
        let main = batches.next().unwrap();
        for batch in batches {
            scope.spawn(move || trace(batch));
        }
        trace(main);
    });
}

impl PartStroke {
    fn anchor(&mut self, mesh: &Mesh, dab: &Dab<'_>, view: &View, brush: Brush) {
        let local = dab.range.part.model.inverse() * dab.reflection;
        let scale = dab.radius / brush.radius;
        let right = local.transform_vector3(view.right) * scale;
        let down = local.transform_vector3(-view.up) * scale;
        let constrain = dab.constrain_motion(brush.symmetry);
        for &(i, proximity) in dab.hits {
            let weight = brush.sculpt_weight(proximity);
            if weight > 0. {
                let p = mesh.vertices[dab.range.first + i as usize].position.into();
                let offset = dab
                    .reflection
                    .transform_vector3(dab.range.part.model.transform_point3(p) - dab.center);
                self.pulls.entry(i).or_default().add(
                    constrain(p, right),
                    constrain(p, down),
                    weight,
                    vec2(offset.dot(view.right), -offset.dot(view.up)) / scale,
                );
            }
        }
    }

    fn drag(&mut self, from: Vec2, to: Vec2, brush: Brush) {
        self.deltas.clear();
        for (&i, pull) in &mut self.pulls {
            self.changed.push(i);
            let delta = if brush.kind == BrushKind::SnakeHook {
                pull.hook(from, to, brush)
            } else {
                pull.displacement(to * pull.peak)
            };
            if delta != Vec3::ZERO && delta.length_squared().is_finite() {
                self.deltas.insert(i, delta);
            }
        }
    }

    fn dab(
        &mut self,
        mesh: &Mesh,
        dab: &Dab<'_>,
        brush: Brush,
        mods: Modifiers,
        direction: Vec3,
        inputs: &SculptInputs,
    ) {
        if dab.hits.is_empty() {
            return;
        }
        let (kind, inverted) = brush.sculpt_action(mods);
        let sign = if inverted { -1. } else { 1. };
        let r = dab.range;
        let vertices = &mesh.vertices[r.first..];
        let model = r.part.model;
        let inverse = model.inverse();
        let normal_matrix = inverse.transpose();
        let normal_at = |i: u32| {
            normal_matrix
                .transform_vector3(vertices[i as usize].normal.into())
                .normalize_or_zero()
        };
        let point_at = |i: u32| Vec3::from(vertices[i as usize].position);
        let local_clone = kind.clones() && !brush.clone_positions;
        let small_patch = local_clone && dab.hits.len() <= 3;
        let ring = |i: u32| {
            dab.links
                .ring(mesh, r.first + i as usize)
                .map(|v| v - r.first as u32)
        };

        // Draw, Flatten and Crease share the footprint's surface plane.
        // Inflate follows the individual normals, including on curved sides.
        let mut normal = Vec3::ZERO;
        let mut center = Vec3::ZERO;
        if matches!(
            kind,
            BrushKind::Draw
                | BrushKind::Flatten
                | BrushKind::Crease
                | BrushKind::Pinch
                | BrushKind::ClayStrips
                | BrushKind::Scrape
        ) {
            let mut weight = 0.;
            for &(i, proximity) in dab.hits {
                normal += normal_at(i) * proximity;
                center += (model.transform_point3(point_at(i)) - dab.center) * proximity;
                weight += proximity;
            }
            if weight <= 0. {
                return;
            }
            center /= weight;
            normal = normal.normalize_or_zero();
        }

        let along = dab.reflection.transform_vector3(direction);
        let across = normal.cross(along).normalize_or_zero();
        let along = across.cross(normal);
        let alignment = if local_clone {
            let Some(source) = &inputs.source else { return };
            let pair = |i: u32| {
                [
                    source.positions[r.first + i as usize],
                    model.transform_point3(point_at(i)),
                ]
            };
            let pairs: Vec<_> = if small_patch {
                // Fitting a single point to itself would erase all detail.
                // Use the surrounding ring for alignment only.
                let mut anchors: BTreeSet<_> =
                    dab.hits.iter().flat_map(|&(i, _)| ring(i)).collect();
                for &(i, _) in dab.hits {
                    anchors.remove(&i);
                }
                if anchors.len() < 3 {
                    anchors.extend(dab.hits.iter().map(|&(i, _)| i));
                }
                anchors.into_iter().map(pair).collect()
            } else {
                dab.hits.iter().map(|&(i, _)| pair(i)).collect()
            };
            SculptReference::clone_transform(&pairs)
        } else {
            Mat4::IDENTITY
        };
        let origin_at = |i: u32, world: Vec3| {
            let Some(source) = &inputs.source else {
                return world;
            };
            let origin = alignment.transform_point3(source.positions[r.first + i as usize]);
            if origin.distance(world) < dab.radius * 1e-6 {
                world
            } else {
                origin
            }
        };
        if kind.projects()
            && let Some(surface) = &inputs.reference
        {
            // Local patch alignment can move the ray origin at each dab.
            // Trace only new rays, then combine the results in stroke order.
            let mut rays = Vec::new();
            for &(i, w) in dab.hits {
                if w <= self.closest.get(&i).copied().unwrap_or_default()
                    || brush.sculpt_weight(w) <= 0.
                {
                    continue;
                }
                let origin = origin_at(i, model.transform_point3(point_at(i)));
                if self.projections.get(&i).is_none_or(|hit| hit.0 != origin) {
                    rays.push(Ray {
                        vertex: i,
                        origin,
                        normal: normal_at(i),
                        hit: None,
                    });
                }
            }
            project_rays(surface, &mut rays);
            self.projections
                .extend(rays.into_iter().map(|r| (r.vertex, (r.origin, r.hit))));
        }
        let constrain = dab.constrain_motion(brush.symmetry);
        for &(i, proximity) in dab.hits {
            let point = point_at(i);
            let world = model.transform_point3(point);
            let offset = world - dab.center;
            // A short, wide stamp produces a flat ribbon along the stroke.
            let proximity = if kind == BrushKind::ClayStrips {
                let length = offset.dot(along).abs() / (dab.radius * 0.44);
                let width = offset.dot(across).abs() / (dab.radius * 0.84);
                (1. - length.max(width)).min(proximity)
            } else {
                proximity
            };
            // Even the flat core of the falloff needs the closest dab's
            // center and plane. Never accumulate height with frame rate.
            let closest = self.closest.entry(i).or_default();
            if proximity <= *closest {
                continue;
            }
            let alpha = brush.sculpt_weight(proximity);
            if alpha <= 0. {
                continue;
            }
            let delta = match kind {
                BrushKind::Smooth => {
                    let mut sum = Vec3::ZERO;
                    let mut count = 0;
                    for j in ring(i) {
                        sum += point_at(j);
                        count += 1;
                    }
                    if count == 0 {
                        continue;
                    }
                    sum / count as f32 - point
                }
                BrushKind::Inflate => {
                    inverse.transform_vector3(normal_at(i) * (sign * dab.radius * 0.25))
                }
                BrushKind::Flatten | BrushKind::Scrape | BrushKind::ClayStrips => {
                    let plane = (center - offset).dot(normal);
                    let distance = match kind {
                        BrushKind::Scrape => (plane * sign).min(0.) * sign,
                        BrushKind::ClayStrips => (plane * sign + dab.radius * 0.18).max(0.) * sign,
                        _ => plane * sign,
                    };
                    if distance.abs() < dab.radius * 1e-6 {
                        Vec3::ZERO
                    } else {
                        inverse.transform_vector3(normal * distance)
                    }
                }
                BrushKind::Pinch => {
                    let inward = normal * offset.dot(normal) - offset;
                    inverse.transform_vector3(inward * (0.65 * sign))
                }
                BrushKind::Crease => {
                    let toward = dab.center - world;
                    let pinch = toward - normal * toward.dot(normal);
                    // Inverting the cut raises a ridge but still pinches its sides.
                    let cut = sign * dab.radius * 0.20 * proximity.powi(3);
                    inverse.transform_vector3(pinch * 0.55 - normal * cut)
                }
                BrushKind::Draw => inverse.transform_vector3(normal * (sign * dab.radius * 0.25)),
                BrushKind::Clone | BrushKind::Project | BrushKind::CloneProject => {
                    let origin = origin_at(i, world);
                    let mut displacement = origin - world;
                    if kind.projects() {
                        let Some(delta) = self.projections[&i].1 else {
                            continue;
                        };
                        let limit = if brush.project_distance == 0. {
                            dab.radius
                        } else {
                            brush.project_distance
                        };
                        if delta.length_squared() > limit * limit {
                            continue;
                        }
                        self.projected = true;
                        displacement += delta;
                    }
                    // Weight the combined change once, including at the boundary.
                    inverse.transform_vector3(displacement)
                }
                _ => unreachable!("only swept sculpt brushes reach a dab"),
            } * alpha;
            let delta = constrain(point, delta);
            if delta.length_squared().is_finite() {
                *closest = proximity;
                if delta == Vec3::ZERO {
                    self.deltas.remove(&i);
                } else {
                    self.deltas.insert(i, delta);
                }
                self.changed.push(i);
            }
        }
    }
}

// Freeze the projection and input mesh until release. Only the preview changes
// while dragging, so cancelling never touches the node or history.
pub(super) struct Stroke {
    picker: Arc<Picker>,
    mirrors: Mirrors,
    pub(super) brush: Brush,
    inputs: SculptInputs,
    start: Pos2,
    previous: Pos2,
    parts: BTreeMap<MeshKey, PartStroke>,
}

impl Stroke {
    fn new(
        picker: Arc<Picker>,
        scene: &Scene,
        view: &View,
        start: Pos2,
        brush: Brush,
        inputs: SculptInputs,
        mut mirrors: Mirrors,
    ) -> Self {
        let mut parts = BTreeMap::<MeshKey, PartStroke>::new();
        if brush.kind.pulls() {
            mirrors.sweep(
                &picker,
                scene,
                Element::Vertex,
                [start; 2],
                brush.radius,
                |dab| {
                    parts.entry(dab.range.part.key.clone()).or_default().anchor(
                        picker.mesh(),
                        &dab,
                        view,
                        brush,
                    );
                },
            );
        }
        Self {
            mirrors,
            picker,
            brush,
            inputs,
            start,
            previous: start,
            parts,
        }
    }

    fn sample(&mut self, scene: &Scene, view: &View, end: Pos2, mods: Modifiers) {
        let brush = self.brush;
        if brush.kind.pulls() {
            for part in self.parts.values_mut() {
                part.drag(self.previous - self.start, end - self.start, brush);
            }
        } else {
            let drag = end - self.previous;
            let direction = if drag == Vec2::ZERO {
                view.right
            } else {
                view.right * drag.x - view.up * drag.y
            };
            self.mirrors.sweep(
                &self.picker,
                scene,
                Element::Vertex,
                [self.previous, end],
                brush.radius,
                |dab| {
                    self.parts
                        .entry(dab.range.part.key.clone())
                        .or_default()
                        .dab(
                            self.picker.mesh(),
                            &dab,
                            brush,
                            mods,
                            direction,
                            &self.inputs,
                        );
                },
            );
            // The previous endpoint has already been stamped. Clay Strips
            // alone may need to rotate that stamp to the new direction.
            self.mirrors.skip_start = brush.kind != BrushKind::ClayStrips;
        }
        self.previous = end;
    }
}
impl Objects {
    fn sculpt_warning(&mut self, ctx: &Context, message: &'static str) {
        self.edit_warning = Some((message, ctx.input(|i| i.time) + 4.));
        ctx.request_repaint();
        ctx.request_repaint_after(std::time::Duration::from_secs(4));
    }

    pub(super) fn sculpt_interact(
        &mut self,
        response: &Response,
        view: &View,
        scene: &mut Scene,
        graph: &mut Graph,
        id: NodeId,
    ) -> bool {
        let ctx = &response.ctx;
        let brush = self.brushes.entry(id).or_default();
        if let Some(control) = &self.adjustment {
            if control.update(ctx, brush) {
                self.adjustment = None;
            }
            return true;
        }
        let pressed = ctx.input(|i| i.pointer.primary_pressed());
        if self.sculpt.is_none()
            && response.enabled()
            && paint::over_canvas(response)
            && !ctx.egui_wants_keyboard_input()
        {
            brush.shortcuts(ctx);
            if let Some(control) = Adjustment::begin(response, *brush) {
                self.adjustment = Some(control);
                return true;
            }
            if pressed
                && (response.is_pointer_button_down_on() || response.clicked())
                && let Some(previous) =
                    ctx.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
            {
                let mut brush = *brush;
                if (brush.kind.pulls() || brush.kind.uses_sculpt_inputs())
                    && ctx.input(|i| i.modifiers.shift)
                {
                    brush.kind = BrushKind::Smooth;
                }
                let cache = self.sculpt_cache.as_ref().unwrap();
                let picker = Arc::new(cache.picker(view));
                self.edit_warning = None;
                let inputs =
                    match self
                        .sculpt_inputs
                        .for_stroke(graph, id, scene, picker.mesh(), brush.kind)
                    {
                        Ok(inputs) => inputs,
                        Err(message) => {
                            self.sculpt_warning(ctx, message);
                            return true;
                        }
                    };
                let mirrors = Mirrors::new(brush.symmetry, scene, &picker, cache.links.brush());
                self.sculpt = Some(Box::new(Stroke::new(
                    picker, scene, view, previous, brush, inputs, mirrors,
                )));
            }
        }
        let Some(mut stroke) = self.sculpt.take() else {
            return false;
        };
        // A resize or an upstream background job can invalidate the frozen pick.
        let Some(cache) = &mut self.sculpt_cache else {
            return true;
        };
        if !stroke.mirrors.matches(scene) {
            self.sculpt_cache = None;
            ctx.request_repaint();
            return true;
        }
        if modal_cancelled(ctx) || !stroke.picker.matches(view) {
            cache.finish(scene, *stroke, None);
            ctx.request_repaint();
            return true;
        }
        let down = ctx.input(|i| i.pointer.primary_down());
        // Wait for a direction before stamping the first strip. A click
        // still lays down one horizontal stamp on release.
        let strip = stroke.brush.kind == BrushKind::ClayStrips;
        if let Some(pos) = ctx.pointer_interact_pos()
            && (stroke.previous != pos
                || (!strip && pressed)
                || (strip && !down && stroke.parts.is_empty()))
        {
            stroke.sample(scene, view, pos, ctx.input(|i| i.modifiers));
            cache.preview(scene, &mut stroke);
            ctx.request_repaint();
        }
        if down {
            self.sculpt = Some(stroke);
        } else if let Kind::Sculpt(sculpt) = &mut graph.get_mut(id).unwrap().kind {
            let missed = stroke.parts.values().any(|p| !p.projections.is_empty())
                && !stroke.parts.values().any(|p| p.projected);
            cache.finish(scene, *stroke, Some(sculpt));
            if missed {
                self.sculpt_warning(
                    ctx,
                    "No reference surface within reach along the normals. Check alignment or increase Max distance.",
                );
            }
            ctx.request_repaint();
        }
        true
    }
}

impl BrushKind {
    pub(super) fn pulls(self) -> bool {
        matches!(self, Self::Grab | Self::SnakeHook)
    }

    pub(super) fn uses_sculpt_inputs(self) -> bool {
        self.clones() || self.projects()
    }

    pub fn uses_reference(self, has_clone_source: bool) -> bool {
        self.projects() || (self.clones() && !has_clone_source)
    }

    pub fn clones(self) -> bool {
        matches!(self, Self::Clone | Self::CloneProject)
    }

    pub fn projects(self) -> bool {
        matches!(self, Self::Project | Self::CloneProject)
    }

    pub fn sculpt_hint(self) -> &'static str {
        match self {
            Self::Draw | Self::Add => {
                "Raise the surface along the average normal. Hold Ctrl to push inward."
            }
            Self::Subtract => "Press into the surface. Hold Ctrl to raise it.",
            Self::Smooth => "Smooth the surface by averaging neighboring vertices.",
            Self::Grab => {
                "Drag the vertices under the starting circle. Hold Shift before dragging to smooth."
            }
            Self::Inflate => "Push each vertex along its own normal. Hold Ctrl to deflate.",
            Self::Flatten => {
                "Level the surface toward a local plane. Hold Ctrl to increase contrast."
            }
            Self::Crease => "Pinch a groove into the surface. Hold Ctrl to raise a ridge.",
            Self::ClayStrips => {
                "Build up a flat strip along your stroke. Hold Ctrl to cut into the surface."
            }
            Self::Pinch => "Pull vertices toward the stroke. Hold Ctrl to spread them apart.",
            Self::Scrape => "Shave down peaks. Hold Ctrl to fill valleys.",
            Self::SnakeHook => {
                "Pull a tapered tip along a curved path. Subdivide first for a smoother hook."
            }
            Self::Clone => "Copy local shape from a mesh with matching topology and vertex order.",
            Self::Project => {
                "Project along each vertex normal in either direction. A distance of zero uses the brush radius."
            }
            Self::CloneProject => {
                "Clone matching detail, then project it onto Reference along the vertex normals. Misses stay in place."
            }
        }
    }
}

impl Brush {
    fn sculpt_weight(self, proximity: f32) -> f32 {
        self.strength * self.falloff.sample(AttributeType::Float, 1. - proximity)
    }

    pub(super) fn sculpt_action(self, mods: Modifiers) -> (BrushKind, bool) {
        let invert = mods.ctrl || mods.command;
        match self.kind {
            _ if mods.shift => (BrushKind::Smooth, false),
            BrushKind::Subtract => (BrushKind::Draw, !invert),
            BrushKind::Grab
            | BrushKind::Smooth
            | BrushKind::SnakeHook
            | BrushKind::Clone
            | BrushKind::Project
            | BrushKind::CloneProject => (self.kind, false),
            BrushKind::Add => (BrushKind::Draw, invert),
            kind => (kind, invert),
        }
    }

    pub(crate) const SCULPT_TOOLS: [BrushKind; 14] = [
        BrushKind::Draw,
        BrushKind::Subtract,
        BrushKind::Smooth,
        BrushKind::Grab,
        BrushKind::Inflate,
        BrushKind::Flatten,
        BrushKind::Crease,
        BrushKind::ClayStrips,
        BrushKind::Pinch,
        BrushKind::Scrape,
        BrushKind::SnakeHook,
        BrushKind::Clone,
        BrushKind::Project,
        BrushKind::CloneProject,
    ];

    pub fn sculpt_tools(&mut self, ui: &mut Ui) {
        for kind in Self::SCULPT_TOOLS {
            ui.selectable_value(&mut self.kind, kind, kind.name())
                .on_hover_text(kind.sculpt_hint());
        }
    }

    pub(super) fn sculpt_menu(&mut self, ui: &Ui, at: Pos2) {
        let rect = Rect::from_min_size(at - vec2(0., 14.), vec2(130., 28.));
        let button = hit(ui, rect, "Sculpt brush").on_hover_text("Choose sculpt brush");
        let p = ui.painter();
        let color = highlight(p, &button, true);
        Icon::Brush.draw(p, rect.left_center() + vec2(15., 0.), 16., color);
        label(
            p,
            rect.left_center() + vec2(30., 0.),
            self.kind.name(),
            14.,
            TEXT,
        );
        Icon::Down.draw(p, rect.right_center() - vec2(14., 0.), 14., color);
        choice_shortcuts(
            ui,
            rect,
            &mut self.kind,
            &Self::SCULPT_TOOLS,
            BrushKind::name,
        );
        Popup::menu(&button).show(|ui| {
            ui.set_min_width(140.);
            self.sculpt_tools(ui);
        });

        if ui.clip_rect().right() - at.x < 299. {
            let button = tool(
                ui,
                at + vec2(153., 0.),
                Icon::Sliders,
                "Brush settings",
                false,
            );
            self.settings_popup(ui, button, AttributeType::Float, self.kind.sculpt_hint());
            return;
        }
        let rect = Rect::from_min_size(rect.right_top() + vec2(6., 0.), vec2(155., 28.));
        let button =
            hit(ui, rect, "Brush settings").on_hover_text("Radius  (F)\nStrength  (Shift+F)");
        let color = highlight(p, &button, false);
        label(
            p,
            rect.left_center() + vec2(8., 0.),
            format!("{:.0} px", self.radius),
            14.,
            TEXT,
        );
        divider(p, rect.left() + 69., at.y);
        label(
            p,
            rect.left_center() + vec2(81., 0.),
            format!("{:.0}%", self.strength * 100.),
            14.,
            TEXT,
        );
        Icon::Down.draw(p, rect.right_center() - vec2(12., 0.), 14., color);
        self.settings_popup(ui, button, AttributeType::Float, self.kind.sculpt_hint());
    }
}
