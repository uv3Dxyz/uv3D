use super::{
    Objects, modal_cancelled,
    paint::{self, Adjustment, Brush, BrushKind, Dab, Mirrors},
    pick::{Picker, View},
};
use crate::keymap::Action as Shortcut;
mod cache;
mod deform;
mod display;
mod library;
pub(crate) mod masking;
mod stamps;
use crate::{
    geometry::Mesh,
    graph::{AttributeType, Element, Graph, Kind, MeshKey, NodeId, Scene, Sculpt},
    modeling::SculptReference,
    ui::*,
};
use ahash::HashMap;
pub(super) use cache::Cache;
pub use display::SculptDisplay;
use eframe::egui::*;
use glam::{Mat4, Vec3};
pub use library::{Library, StrokeMethod, Tip};
use stamps::{Stamp, group_color};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

// Sculpt offsets live in part-local space. An object transform only changes
// the model matrix. For a later vertex deformation, work on the source
// directly so its offsets stay the last layer in the editable mesh.
pub(super) fn display_node(graph: &Graph, active: NodeId, sculpt: NodeId) -> NodeId {
    let mut layer = active;
    while layer != sculpt {
        let node = graph.get(layer).unwrap();
        if let Kind::Transform(t) = node.kind
            && (node.inputs[1].is_some() || t.scale.contains(&0.))
        {
            return sculpt;
        }
        layer = node.primary_input().unwrap();
    }
    active
}

// Snapshot only the meshes the active brush needs. Clone and CloneProject
// share the Reference mesh until a separate Clone Source is connected.
#[derive(Default)]
pub(super) struct SculptInputs {
    influence: Option<f32>,
    base: Option<Sculpt>,
    alpha: Option<library::Alpha>,
    mirrored: Option<Arc<Vec<u32>>>,
    source: Option<Arc<SculptReference>>,
    reference: Option<Arc<SculptReference>>,
    scene_surface: Option<Arc<SculptReference>>,
    worker: Option<std::thread::JoinHandle<Prepared>>,
    symmetry_worker: Option<std::thread::JoinHandle<()>>,
}

enum Target {
    Reference,
    CloneSource,
    Scene,
}

struct Prepared {
    target: Target,
    surface: Option<Arc<SculptReference>>,
}

impl SculptInputs {
    pub(super) fn loading(&self) -> bool {
        self.worker.is_some() || self.symmetry_worker.is_some()
    }

    fn collect(&mut self) {
        if let Some(worker) = self.worker.take()
            && let Ok(result) = worker.join()
        {
            let slot = match result.target {
                Target::Reference => &mut self.reference,
                Target::CloneSource => &mut self.source,
                Target::Scene => &mut self.scene_surface,
            };
            *slot = result.surface;
        }
    }

    fn other_meshes(graph: &Graph, id: NodeId, parts: &[crate::graph::Part]) -> Scene {
        let mut scene = graph.viewport_scene(None, &[]);
        scene.parts.retain(|p| {
            p.owner != id && p.spline.is_none() && !parts.iter().any(|q| q.owner == p.owner)
        });
        scene
    }

    // Warm up the selected brush while the user moves from the menu to the
    // canvas. Only the matching snapshot can be used by snapshot() below.
    pub(super) fn prepare(
        &mut self,
        graph: &Graph,
        id: NodeId,
        brush: Brush,
        cache: &Cache,
        show_reference: bool,
        ctx: &Context,
    ) {
        let kind = brush.kind;
        if self
            .symmetry_worker
            .as_ref()
            .is_some_and(|task| task.is_finished())
        {
            self.symmetry_worker = None;
        }
        if kind == BrushKind::MirrorClone && self.symmetry_worker.is_none() {
            self.symmetry_worker = cache.warm_mirror(brush.tip.axis);
        }
        if let Some(task) = &self.worker {
            if !task.is_finished() {
                return;
            }
            self.collect();
        }
        if kind != BrushKind::SceneProject {
            self.scene_surface = None;
        }
        if !kind.uses_sculpt_inputs() && !show_reference && kind != BrushKind::SceneProject {
            return;
        }
        let node = graph.get(id).unwrap();
        let source = node.inputs[2].filter(|&s| Some(s) != node.inputs[1]);
        for target in [Target::Reference, Target::CloneSource, Target::Scene] {
            let (project, clone, input, slot) = match target {
                Target::Reference => (
                    kind.projects() || show_reference,
                    kind.clones() && source.is_none(),
                    node.inputs[1],
                    &self.reference,
                ),
                Target::CloneSource => (
                    false,
                    kind.clones() && source.is_some(),
                    source,
                    &self.source,
                ),
                Target::Scene => (
                    kind == BrushKind::SceneProject,
                    false,
                    None,
                    &self.scene_surface,
                ),
            };
            if !(project || clone) || (input.is_none() && !matches!(target, Target::Scene)) {
                continue;
            }
            let Some(parts) = graph.models.preview(|| {
                let surface = match input {
                    Some(input) => graph.evaluate_node(input),
                    None => Self::other_meshes(graph, id, &cache.parts),
                };
                (!graph.models.preview_incomplete() && surface.counts().0 >= 100_000)
                    .then_some(surface.parts)
            }) else {
                continue;
            };
            let existing = slot
                .as_ref()
                .filter(|s| s.matches(&parts))
                .or_else(|| self.reference.as_ref().filter(|s| s.matches(&parts)))
                .cloned();
            if matches!(target, Target::Scene) {
                self.scene_surface = existing.clone();
            }
            if existing.as_ref().is_some_and(|s| {
                (!project || s.indexed()) && (!clone || s.checked(&cache.original))
            }) {
                continue;
            }
            let original = cache.original.clone();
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
                            let _ = s.validate_clone(&original, &base);
                        }
                    }
                    Prepared { target, surface }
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
        if kind == BrushKind::SceneProject {
            self.collect();
            let parts = Self::other_meshes(graph, id, &scene.parts).parts;
            if parts.is_empty() {
                return Err("Show a second mesh for Scene Project.");
            }
            if self
                .scene_surface
                .as_ref()
                .is_none_or(|s| !s.matches(&parts))
            {
                self.scene_surface = Some(Arc::new(SculptReference::new(parts)?));
            }
            inputs.reference = self.scene_surface.clone();
            inputs.reference.as_ref().unwrap().validate_project()?;
            return Ok(inputs);
        }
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
    rim: bool,
    surface: Option<u32>,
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
        let pinch = if brush.kind == BrushKind::PullTip {
            0.
        } else {
            0.35 * step.length() / brush.radius
        };
        for i in 0..steps as usize {
            let toward = from + step * i as f32 - (self.origin + self.moved);
            let distance = toward.length() / brush.radius;
            if distance < 1. {
                let influence = if brush.kind == BrushKind::ElasticSnake {
                    self.peak * (1. - distance * distance).sqrt()
                } else {
                    brush.sculpt_weight(1. - distance).min(self.peak)
                };
                self.moved += (step + toward * pinch) * influence;
            }
        }
        self.displacement(self.moved)
    }
}

#[derive(Default)]
struct PartStroke {
    cloth: Option<deform::ClothPatch>,
    boundary_ready: bool,
    mask: HashMap<u32, f32>,
    colors: HashMap<u32, [u8; 4]>,
    exposure: HashMap<u32, f32>,
    sets: HashMap<u32, u16>,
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
    batches(rays, 384, |_, batch| {
        for r in batch {
            r.hit = surface.project(r.origin, r.normal);
        }
    });
}

// Keep tiny patches on the calling thread. Larger patches have disjoint
// writable ranges, and the calling thread also processes one range.
fn batches<T: Send>(items: &mut [T], grain: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let workers = if items.len() < grain * 2 {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8)
            .min(items.len() / grain)
    };
    if workers == 1 {
        return work(0, items);
    }
    let size = items.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let mut batches = items.chunks_mut(size);
        let main = batches.next().unwrap();
        let run = &work;
        for (index, batch) in batches.enumerate() {
            scope.spawn(move || run((index + 1) * size, batch));
        }
        work(0, main);
    });
}

impl PartStroke {
    fn anchor(&mut self, dab: &Dab<'_>, stamp: &Stamp<'_>) {
        let Stamp {
            mesh, view, brush, ..
        } = *stamp;
        let local = dab.range.part.model.inverse() * dab.reflection;
        let scale = dab.radius / brush.radius;
        let right = local.transform_vector3(view.right) * scale;
        let down = local.transform_vector3(-view.up) * scale;
        let constrain = dab.constrain_motion(brush.symmetry);
        let modulation = stamp.modulator(dab);
        for &(i, proximity) in dab.hits {
            let weight = match brush.kind {
                BrushKind::Grab2D => brush.strength,
                BrushKind::ElasticGrab | BrushKind::ElasticSnake => {
                    brush.strength * (1. - (1. - proximity).powi(2)).powi(2)
                }
                BrushKind::GrabSilhouette => {
                    let n = mesh.vertices[dab.range.first + i as usize].normal;
                    let facing = local
                        .transpose()
                        .transform_vector3(n.into())
                        .normalize_or_zero()
                        .dot(view.right.cross(view.up))
                        .abs();
                    brush.sculpt_weight(proximity) * (1. - facing).max(0.03)
                }
                _ => brush.sculpt_weight(proximity),
            } * modulation(i);
            if weight > 0. {
                let p = mesh.vertices[dab.range.first + i as usize].position.into();
                let offset = dab
                    .reflection
                    .transform_vector3(dab.range.part.model.transform_point3(p) - dab.center);
                let pull = self.pulls.entry(i).or_default();
                if brush.kind.boundary() {
                    let v = dab.range.first + i as usize;
                    pull.rim = dab.links.ring(mesh, v).count() > dab.links.faces(v as u32).count();
                }
                pull.add(
                    constrain(p, right),
                    constrain(p, down),
                    weight,
                    vec2(offset.dot(view.right), -offset.dot(view.up)) / scale,
                );
            }
        }
    }

    fn dab(&mut self, dab: &Dab<'_>, stamp: &Stamp<'_>) {
        let Stamp {
            mesh,
            brush,
            mods,
            direction,
            inputs,
            ..
        } = *stamp;
        if dab.hits.is_empty() {
            return;
        }
        let (kind, inverted) = brush.sculpt_action(mods);
        if kind.paints() {
            self.paint(dab, stamp, inverted);
            return;
        }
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
        let modulation = stamp.modulator(dab);
        let local_clone = kind.clones() && !brush.clone_positions;
        let small_patch = local_clone && dab.hits.len() <= 3;
        let ring = |i: u32| {
            dab.links
                .ring(mesh, r.first + i as usize)
                .map(|v| v - r.first as u32)
        };
        let average = |i: u32| {
            let mut sum = Vec3::ZERO;
            let mut count = 0;
            for j in ring(i) {
                sum += point_at(j);
                count += 1;
            }
            if count == 0 {
                point_at(i)
            } else {
                sum / count as f32
            }
        };
        let detail = |i: u32| {
            inputs
                .base
                .as_ref()
                .map_or(Vec3::ZERO, |s| s.active_delta(&r.part.key, i))
        };

        // Draw, Flatten and Crease share the footprint's surface plane.
        // Inflate follows the individual normals, including on curved sides.
        let mut normal = Vec3::ZERO;
        let mut center = Vec3::ZERO;
        if matches!(
            kind,
            BrushKind::Draw
                | BrushKind::DrawSharp
                | BrushKind::Clay
                | BrushKind::ClayThumb
                | BrushKind::Layer
                | BrushKind::Blob
                | BrushKind::CreaseSharp
                | BrushKind::Fill
                | BrushKind::ScrapeMultiplane
                | BrushKind::Plateau
                | BrushKind::Trim
                | BrushKind::Nudge
                | BrushKind::RelaxSlide
                | BrushKind::RelaxPinch
                | BrushKind::SmearDisplacement
                | BrushKind::Flatten
                | BrushKind::Crease
                | BrushKind::Pinch
                | BrushKind::ClayStrips
                | BrushKind::Scrape
        ) {
            let mut weight = 0.;
            for &(i, proximity) in dab.hits {
                let proximity = proximity * modulation(i);
                if proximity <= 0. {
                    continue;
                }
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
                dab.hits
                    .iter()
                    .filter(|&&(i, _)| modulation(i) > 0.)
                    .map(|&(i, _)| pair(i))
                    .collect()
            };
            if pairs.is_empty() {
                return;
            }
            SculptReference::clone_transform(&pairs)
        } else {
            Mat4::IDENTITY
        };
        let origin_at = |i: u32, world: Vec3| {
            if kind == BrushKind::RelaxProject {
                return model.transform_point3(average(i));
            }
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
        if (kind.projects() || kind == BrushKind::SceneProject)
            && let Some(surface) = &inputs.reference
        {
            // Local patch alignment can move the ray origin at each dab.
            // Trace only new rays, then combine the results in stroke order.
            let mut rays = Vec::new();
            for &(i, w) in dab.hits {
                if w * modulation(i) * brush.strength
                    <= self.closest.get(&i).copied().unwrap_or_default()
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
        let mut slides = Vec::new();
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
            let modulation = modulation(i);
            let coverage = proximity * modulation * brush.strength;
            let closest = self.closest.get(&i).copied().unwrap_or_default();
            if coverage <= closest {
                continue;
            }
            let alpha = brush.sculpt_weight(proximity) * modulation;
            if alpha <= 0. {
                continue;
            }
            let delta = match kind {
                BrushKind::Smooth => average(i) - point,
                BrushKind::Erase => -detail(i),
                BrushKind::EraseDisplacement => {
                    let n = normal_at(i);
                    inverse.transform_vector3(-n * model.transform_vector3(detail(i)).dot(n))
                }
                BrushKind::SmearDisplacement => {
                    let Some(upstream) = stamps::advect(
                        ring(i),
                        |j| model.transform_vector3(point_at(j) - point),
                        detail,
                        along,
                    ) else {
                        continue;
                    };
                    upstream - detail(i)
                }
                BrushKind::MirrorClone => {
                    let Some(map) = &inputs.mirrored else {
                        continue;
                    };
                    let Some(other) = mesh.vertices.get(map[r.first + i as usize] as usize) else {
                        continue;
                    };
                    let mut target = Vec3::from(other.position);
                    target[brush.tip.axis] *= -1.;
                    target - point
                }
                BrushKind::DrawSharp => inverse.transform_vector3(
                    normal * (sign * dab.radius * brush.tip.height * proximity.powi(4)),
                ),
                BrushKind::Blob => inverse.transform_vector3(
                    (normal_at(i) * dab.radius + offset * 1.6) * (sign * brush.tip.height),
                ),
                BrushKind::Layer => {
                    let n = normal_at(i);
                    let height = model.transform_vector3(detail(i)).dot(n);
                    inverse.transform_vector3(n * (sign * dab.radius * brush.tip.height - height))
                }
                BrushKind::Clay | BrushKind::ClayThumb => {
                    let plane = (center - offset).dot(normal);
                    let lift = (plane * sign + dab.radius * brush.tip.height * 0.55).max(0.) * sign;
                    let push = if kind == BrushKind::ClayThumb {
                        along * dab.radius * 0.24 - normal * offset.dot(along) * 0.35
                    } else {
                        Vec3::ZERO
                    };
                    inverse.transform_vector3(normal * lift + push) + (average(i) - point) * 0.15
                }
                BrushKind::Fill
                | BrushKind::ScrapeMultiplane
                | BrushKind::Plateau
                | BrushKind::Trim => {
                    let d = (center - offset).dot(normal);
                    let movement = match kind {
                        BrushKind::Fill => d.max(0.) * sign,
                        BrushKind::Trim => (-offset.dot(normal) * sign).min(0.) * sign,
                        BrushKind::Plateau => d + sign * dab.radius * brush.tip.height * 0.5,
                        _ => {
                            (d * sign + offset.dot(across).abs() * 0.5 - dab.radius * 0.2).min(0.)
                                * sign
                        }
                    };
                    inverse.transform_vector3(normal * movement)
                }
                BrushKind::Nudge => inverse.transform_vector3(along * dab.radius * 0.28 * sign),
                BrushKind::RelaxSurface
                | BrushKind::RelaxPinch
                | BrushKind::RelaxSlide
                | BrushKind::Density => {
                    let n = normal_at(i);
                    let relax = model.transform_vector3(average(i) - point);
                    let shift = match kind {
                        BrushKind::RelaxSlide => along * dab.radius * 0.15 * sign,
                        BrushKind::RelaxPinch => -across * offset.dot(across) * 0.5 * sign,
                        BrushKind::Density => -offset * (0.34 * sign * proximity),
                        _ => Vec3::ZERO,
                    };
                    let delta = relax + shift;
                    let tangent = inverse.transform_vector3(delta - n * delta.dot(n));
                    // Project the weighted target, keeping even the falloff
                    // region on the connected surface of a curved mesh.
                    slides.push((i, coverage, tangent * alpha));
                    continue;
                }
                BrushKind::Inflate => {
                    inverse.transform_vector3(normal_at(i) * (sign * dab.radius * brush.tip.height))
                }
                BrushKind::Flatten | BrushKind::Scrape | BrushKind::ClayStrips => {
                    let plane = (center - offset).dot(normal);
                    let distance = match kind {
                        BrushKind::Scrape => (plane * sign).min(0.) * sign,
                        BrushKind::ClayStrips => {
                            (plane * sign + dab.radius * brush.tip.height * 0.72).max(0.) * sign
                        }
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
                BrushKind::Crease | BrushKind::CreaseSharp => {
                    let toward = dab.center - world;
                    let pinch = toward - normal * toward.dot(normal);
                    // Inverting the cut raises a ridge but still pinches its sides.
                    let cut = sign * dab.radius * brush.tip.height * 0.8 * proximity.powi(3);
                    let sharp = kind == BrushKind::CreaseSharp;
                    inverse.transform_vector3(if sharp {
                        (pinch * 0.95 - normal * cut * 1.5) * proximity.powi(3)
                    } else {
                        pinch * 0.55 - normal * cut
                    })
                }
                BrushKind::Draw => {
                    inverse.transform_vector3(normal * (sign * dab.radius * brush.tip.height))
                }
                BrushKind::Clone
                | BrushKind::Project
                | BrushKind::CloneProject
                | BrushKind::RelaxProject
                | BrushKind::SceneProject => {
                    let origin = origin_at(i, world);
                    let mut displacement = origin - world;
                    if kind.projects() || kind == BrushKind::SceneProject {
                        let Some(delta) = self.projections.get(&i).and_then(|p| p.1) else {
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
            self.store(i, coverage, constrain(point, delta));
        }
        batches(&mut slides, 256, |_, patch| {
            for (i, _, delta) in patch {
                *delta = deform::on_surface(mesh, dab.links, r.first + *i as usize, *delta);
            }
        });
        for (i, coverage, delta) in slides {
            self.store(i, coverage, constrain(point_at(i), delta));
        }
    }

    fn store(&mut self, i: u32, coverage: f32, delta: Vec3) {
        if delta.length_squared().is_finite() {
            self.closest.insert(i, coverage);
            if delta == Vec3::ZERO {
                self.deltas.remove(&i);
            } else {
                self.deltas.insert(i, delta);
            }
            self.changed.push(i);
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
    residual: f32,
    stamped: bool,
    pressure: f32,
    path: Vec<Pos2>,
    parts: BTreeMap<MeshKey, PartStroke>,
}

impl Stroke {
    pub(super) fn guide(&self, painter: &Painter) -> (Brush, Pos2) {
        if self.brush.area_mask() {
            masking::guide(painter, self.brush.tip.mask_mode, &self.path);
            return (self.brush, self.previous);
        }
        let mut brush = self.brush.pressure(self.pressure);
        let mut center = self.previous;
        if !brush.kind.pulls() {
            if matches!(
                brush.tip.method,
                StrokeMethod::Anchored | StrokeMethod::Line
            ) {
                painter.line_segment(
                    [self.start, self.previous],
                    (1., Color32::from_white_alpha(160)),
                );
            }
            if brush.tip.method == StrokeMethod::Anchored {
                center = self.start;
                brush.radius = self.previous.distance(self.start).clamp(2., 300.);
            }
        }
        if brush.tip.stabilize > 0.
            && let Some(pos) = painter.ctx().pointer_interact_pos()
        {
            painter.line_segment([self.previous, pos], (1., MINT));
        }
        (brush, center)
    }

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
                    let stamp = Stamp {
                        mesh: picker.mesh(),
                        brush,
                        view,
                        direction: view.right,
                        mods: Modifiers::NONE,
                        inputs: &inputs,
                        elapsed: 0.,
                    };
                    parts
                        .entry(dab.range.part.key.clone())
                        .or_default()
                        .anchor(&dab, &stamp);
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
            residual: 0.,
            stamped: false,
            pressure: 1.,
            path: vec![start],
            parts,
        }
    }

    fn sample(&mut self, scene: &Scene, view: &View, mut end: Pos2, mods: Modifiers, elapsed: f32) {
        let mut brush = self.brush.pressure(self.pressure);
        if brush.tip.stabilize > 0. {
            let delta = end - self.previous;
            end -= delta.normalized() * brush.tip.stabilize.min(delta.length());
        }
        let mut start = self.previous;
        let mut target = end;
        if !brush.kind.pulls() && brush.tip.method != StrokeMethod::Freehand {
            // Replace the previous tentative stamp. Preview restores every
            // vertex that no longer belongs to the new line or tip.
            for part in self.parts.values_mut() {
                part.changed.extend(
                    part.deltas
                        .keys()
                        .chain(part.mask.keys())
                        .chain(part.colors.keys())
                        .copied(),
                );
                part.deltas.clear();
                part.colors.clear();
                part.exposure.clear();
                part.sets.clear();
                part.mask.clear();
                part.closest.clear();
                part.projections.clear();
                part.projected = false;
            }
            self.mirrors.skip_start = false;
            self.stamped = false;
            self.residual = 0.;
            start = self.start;
            match brush.tip.method {
                StrokeMethod::Anchored => {
                    brush.radius = self.start.distance(end).clamp(2., 300.);
                    brush.tip.rake = true;
                    target = self.start;
                }
                StrokeMethod::DragDot => start = end,
                _ => {}
            }
        }
        let drag = target - start;
        let motion = if brush.tip.method == StrokeMethod::Anchored {
            end - self.start
        } else if drag == Vec2::ZERO {
            end - self.previous
        } else {
            drag
        };
        let direction = if motion == Vec2::ZERO {
            view.right
        } else {
            view.right * motion.x - view.up * motion.y
        };
        let stamp = Stamp {
            mesh: self.picker.mesh(),
            brush,
            view,
            direction,
            mods,
            inputs: &self.inputs,
            elapsed: if brush.kind == BrushKind::Airbrush {
                elapsed / (1. + (drag.length() / (brush.radius * 0.35).min(8.)).ceil())
            } else {
                elapsed
            },
        };
        if brush.kind.pulls() {
            for r in super::ranges(scene) {
                if let Some(part) = self.parts.get_mut(&r.part.key) {
                    part.drag(
                        r,
                        self.mirrors.links(),
                        &stamp,
                        self.previous - self.start,
                        end - self.start,
                    );
                }
            }
        } else {
            let mut visit = |dab: Dab<'_>| {
                self.parts
                    .entry(dab.range.part.key.clone())
                    .or_default()
                    .dab(&dab, &stamp);
            };
            if brush.tip.spacing > 0. && brush.kind != BrushKind::Airbrush {
                // Carry leftover distance across frames, including a change
                // of direction. A slow stroke must not produce extra stamps.
                let stride = (brush.radius * 0.02 * brush.tip.spacing).max(1.);
                let mut next = if self.stamped {
                    (stride - self.residual).max(0.)
                } else {
                    0.
                };
                let length = drag.length();
                while next <= length {
                    let point = start + drag.normalized() * next;
                    self.mirrors.sweep(
                        &self.picker,
                        scene,
                        Element::Vertex,
                        [point; 2],
                        brush.radius,
                        &mut visit,
                    );
                    self.stamped = true;
                    next += stride;
                }
                self.residual = (length + stride - next).max(0.);
            } else {
                self.mirrors.sweep(
                    &self.picker,
                    scene,
                    Element::Vertex,
                    [start, target],
                    brush.radius,
                    visit,
                );
                self.mirrors.skip_start = brush.kind != BrushKind::Airbrush;
            }
        }
        self.previous = end;
    }
}
impl Objects {
    pub fn sculpt_mesh(&mut self, scene: &Scene) -> Arc<Mesh> {
        if let Some(cache) = &self.sculpt_cache
            && cache.matches(scene)
        {
            return cache.frozen.clone();
        }
        self.mesh(scene, None)
    }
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
        let pressure = ctx.input(|i| {
            i.events.iter().rev().find_map(|e| match e {
                Event::Touch {
                    force: Some(force),
                    phase: TouchPhase::Move | TouchPhase::Start,
                    ..
                } if force.is_finite() => Some(force.clamp(0., 1.)),
                _ => None,
            })
        });
        if self.sculpt.is_none()
            && response.enabled()
            && paint::over_canvas(response)
            && !ctx.egui_wants_keyboard_input()
        {
            brush.shortcuts(ctx);
            if Shortcut::Mask.take(ctx) {
                brush.kind = BrushKind::Mask;
                brush.tip.mask_mode = masking::MaskMode::Brush;
            }
            let clear = Shortcut::ClearMask.take(ctx);
            let invert = matches!(
                SelectionCommand::shortcut(ctx),
                Some(SelectionCommand::Invert)
            );
            if (clear || invert)
                && let Kind::Sculpt(s) = &mut graph.get_mut(id).unwrap().kind
            {
                if clear {
                    s.clear_mask();
                } else {
                    s.mask_all(scene, true);
                }
                ctx.request_repaint();
                return true;
            }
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
                let Kind::Sculpt(s) = &graph.get(id).unwrap().kind else {
                    return false;
                };
                if !brush.kind.paints() && s.influence() == 0. {
                    self.sculpt_warning(
                        ctx,
                        "Select a visible, unlocked sculpt layer with nonzero strength.",
                    );
                    return true;
                }
                if (brush.kind.pulls() || brush.kind.uses_sculpt_inputs())
                    && ctx.input(|i| i.modifiers.shift)
                {
                    brush.kind = BrushKind::Smooth;
                }
                let cache = self.sculpt_cache.as_ref().unwrap();
                let picker = Arc::new(cache.picker(view));
                self.edit_warning = None;
                let mut inputs =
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
                inputs.influence = Some(s.influence());
                inputs.alpha = self.library.textures.get(&id).cloned();
                if matches!(
                    brush.kind,
                    BrushKind::Layer
                        | BrushKind::Erase
                        | BrushKind::EraseDisplacement
                        | BrushKind::SmearDisplacement
                ) {
                    inputs.base = Some(s.clone());
                }
                if brush.kind == BrushKind::MirrorClone {
                    let map = cache.mirror_indices(brush.tip.axis);
                    if map.iter().all(|&v| v == u32::MAX) {
                        self.sculpt_warning(
                            ctx,
                            "No topological mirror pairs found. Try another local axis.",
                        );
                        return true;
                    }
                    inputs.mirrored = Some(map);
                }
                if brush.kind.pulls() {
                    brush = brush.pressure(pressure.unwrap_or(1.));
                }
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
        if stroke.brush.area_mask() {
            if let Some(p) = ctx.pointer_interact_pos() {
                if stroke
                    .path
                    .last()
                    .is_none_or(|q| q.distance_sq(p) > 2. || !down)
                {
                    stroke.path.push(p);
                }
                stroke.previous = p;
            }
            if down {
                self.sculpt = Some(stroke);
            } else if let Kind::Sculpt(s) = &mut graph.get_mut(id).unwrap().kind {
                let brush = stroke.brush;
                let path = std::mem::take(&mut stroke.path);
                drop(stroke);
                masking::apply(
                    s,
                    scene,
                    &cache.frozen,
                    view,
                    brush,
                    &path,
                    ctx.input(|i| i.modifiers),
                );
                cache.sync_paint(scene, s, false);
            }
            ctx.request_repaint();
            return true;
        }
        if !stroke.brush.kind.pulls()
            && let Some(value) = pressure
        {
            stroke.pressure = value;
        }
        let spraying = stroke.brush.kind == BrushKind::Airbrush && down;
        // Avoid leaving a horizontal stamp at the start of a vertical stroke.
        let directional = stroke.brush.tip.rake
            || matches!(
                stroke.brush.kind,
                BrushKind::ClayStrips
                    | BrushKind::ClayThumb
                    | BrushKind::Nudge
                    | BrushKind::Smear
                    | BrushKind::SmearDisplacement
                    | BrushKind::ScrapeMultiplane
                    | BrushKind::RelaxPinch
                    | BrushKind::RelaxSlide
            );
        if let Some(pos) = ctx.pointer_interact_pos()
            && (stroke.previous != pos
                || spraying
                || (!directional && pressed)
                || (directional && !down && stroke.parts.is_empty()))
        {
            stroke.sample(
                scene,
                view,
                pos,
                ctx.input(|i| i.modifiers),
                ctx.input(|i| i.stable_dt.clamp(0.001, 0.1)),
            );
            cache.preview(scene, &mut stroke);
            ctx.request_repaint();
        }
        if down {
            self.sculpt = Some(stroke);
        } else if let Kind::Sculpt(sculpt) = &mut graph.get_mut(id).unwrap().kind {
            let missed = stroke.parts.values().any(|p| !p.projections.is_empty())
                && !stroke.parts.values().any(|p| p.projected);
            let no_boundary = stroke.brush.kind.boundary()
                && !stroke
                    .parts
                    .values()
                    .any(|p| p.pulls.values().any(|p| p.rim));
            cache.finish(scene, *stroke, Some(sculpt));
            if no_boundary {
                self.sculpt_warning(ctx, "Place the brush over an open mesh boundary.");
            }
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
    fn aliases(self) -> &'static str {
        match self {
            Self::Smooth => "Relax",
            Self::Grab => "Move",
            Self::Draw => "Sculpt",
            Self::Crease => "Crease Polish",
            Self::Inflate => "Deflate",
            Self::Pinch => "Magnify",
            Self::Flatten => "Contrast",
            Self::Scrape => "Fill",
            Self::Fill => "Deepen",
            Self::EraseDisplacement => "Erase Multires Displacement",
            Self::SmearDisplacement => "Smear Multires Displacement",
            _ => "",
        }
    }
    pub fn pulls(self) -> bool {
        matches!(
            self,
            Self::Grab
                | Self::SnakeHook
                | Self::Grab2D
                | Self::GrabSilhouette
                | Self::ElasticGrab
                | Self::ElasticSnake
                | Self::PullTip
                | Self::Thumb
                | Self::Twist
                | Self::Pose
                | Self::Boundary
                | Self::MoveSurface
                | Self::MoveProject
        ) || self.cloth()
    }

    pub(crate) fn boundary(self) -> bool {
        matches!(
            self,
            Self::Boundary | Self::BendBoundary | Self::TwistBoundary
        )
    }

    pub(crate) fn cloth(self) -> bool {
        matches!(
            self,
            Self::GrabCloth
                | Self::GrabPlanarCloth
                | Self::GrabRandomCloth
                | Self::DragCloth
                | Self::PushCloth
                | Self::InflateCloth
                | Self::ExpandCloth
                | Self::PinchCloth
                | Self::FoldsCloth
                | Self::StretchCloth
                | Self::BendCloth
                | Self::BendBoundary
                | Self::TwistBoundary
        )
    }
    pub fn color(self) -> bool {
        matches!(
            self,
            Self::PaintHard
                | Self::PaintSoft
                | Self::PaintHardPressure
                | Self::PaintSoftPressure
                | Self::PaintSquare
                | Self::PaintBlend
                | Self::Airbrush
                | Self::BlendHard
                | Self::BlendSoft
                | Self::BlendSquare
                | Self::Blur
                | Self::Sharpen
                | Self::Smear
        )
    }
    fn paints(self) -> bool {
        self.color() || matches!(self, Self::Mask | Self::FaceSet)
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
        matches!(
            self,
            Self::Project | Self::CloneProject | Self::MoveProject | Self::RelaxProject
        )
    }

    pub fn sculpt_hint(self) -> &'static str {
        match self {
            Self::DrawSharp => "Carve a narrow stroke. Ctrl reverses the direction.",
            Self::Clay => "Build up a rounded patch and soften ridges.",
            Self::ClayThumb => "Press and smear clay in the stroke direction.",
            Self::Layer => "Build to a fixed height above the active layer’s base.",
            Self::Blob => "Expand a rounded bulge outward from the brush center.",
            Self::CreaseSharp => "Cut a thin groove and pinch its edges.",
            Self::Fill => "Raise low spots to the local plane. Ctrl deepens them.",
            Self::ScrapeMultiplane => "Cut two angled planes along the stroke.",
            Self::Plateau => "Level a patch to a raised plane with a flat top.",
            Self::Trim => "Cut peaks above the plane at the brush contact.",
            Self::Sharpen => "Increase contrast along painted color edges.",
            Self::PullTip => "Pull a curved stroke without pinching the sides.",
            Self::Density => {
                "Redistribute existing vertices toward the center. Ctrl spreads them. Vertex count stays fixed."
            }
            Self::Grab2D => "Drag the patch with uniform screen-space translation.",
            Self::GrabSilhouette => "Drag edges facing away from the view more strongly.",
            Self::ElasticGrab => "Pull a broad elastic patch with a soft transition.",
            Self::ElasticSnake => "Pull a springy tip with a broader falloff than Snake Hook.",
            Self::Thumb => "Slide a patch along its averaged tangent plane.",
            Self::Nudge => "Push the surface sideways along the stroke.",
            Self::Twist => "Drag sideways to rotate around the brush center.",
            Self::Pose => "Bend a connected patch around a pivot behind the stroke.",
            Self::Boundary => "Pull the nearest open rim and taper through neighboring rings.",
            Self::RelaxSlide => "Slide vertices along the stroke while relaxing the surface.",
            Self::RelaxPinch => "Relax the mesh while tightening it toward the stroke.",
            Self::SceneProject => "Project along vertex normals onto other visible mesh objects.",
            Self::RelaxProject => "Average adjacent positions, then project onto Reference.",
            Self::MoveProject => "Drag vertices and project their new positions onto Reference.",
            Self::MoveSurface => "Slide the grabbed patch over the original surface.",
            Self::RelaxSurface => "Smooth vertex spacing on the original surface.",
            Self::MirrorClone => {
                "Copy the opposite side using topological symmetry in local space."
            }
            Self::Erase => "Restore the active layer toward its unsculpted state.",
            Self::Mask => {
                "Paint protection. Ctrl erases, Shift softens. Alt+M clears, Ctrl+I inverts."
            }
            Self::FaceSet => {
                "Paint a numbered polygon group. Ctrl removes faces. Use the group as a mask."
            }
            Self::EraseDisplacement => {
                "Remove normal displacement on the active layer, keeping tangent edits."
            }
            Self::SmearDisplacement => {
                "Drag the active layer’s displacement from neighboring vertices."
            }
            Self::GrabCloth => "Pull cloth with local edge-length constraints.",
            Self::GrabPlanarCloth => "Move cloth along the local plane and preserve edge lengths.",
            Self::GrabRandomCloth => "Tug cloth with uneven tension to create wrinkles.",
            Self::DragCloth => "Drag the fabric along the stroke.",
            Self::PushCloth => "Press into cloth along the viewing direction.",
            Self::InflateCloth => "Inflate the cloth along its normals.",
            Self::ExpandCloth => "Increase edge rest lengths to buckle fabric. Ctrl contracts.",
            Self::PinchCloth => "Gather fabric toward the brush center.",
            Self::FoldsCloth => "Gather fabric across the stroke to create folds.",
            Self::StretchCloth => "Stretch the cloth toward the pointer.",
            Self::BendCloth => "Bend cloth around a horizontal axis through the brush.",
            Self::BendBoundary => "Bend a free cloth edge with a pinned interior.",
            Self::TwistBoundary => "Twist an open cloth rim around the stroke center.",
            Self::PaintHard => "Paint vertex colors with a solid core. Ctrl removes paint.",
            Self::PaintSoft => "Feather color onto the mesh.",
            Self::PaintHardPressure => "Paint a solid core with pressure-sensitive radius.",
            Self::PaintSoftPressure => "Use pressure for color strength and radius.",
            Self::PaintSquare => "Paint color with a square tip.",
            Self::PaintBlend => "Mix the chosen color with the underlying stroke colors.",
            Self::Airbrush => "Spray color over time, including while stationary.",
            Self::BlendHard => "Mix the patch’s average color with a hard edge.",
            Self::BlendSoft => "Feather the patch’s average color.",
            Self::BlendSquare => "Mix the patch’s average color with a square tip.",
            Self::Blur => "Soften colors using connected neighbors.",
            Self::Smear => "Drag color along the stroke.",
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
        let distance = (1. - proximity - self.tip.hardness).max(0.) / (1. - self.tip.hardness);
        self.strength * self.falloff.sample(AttributeType::Float, distance)
    }

    pub(super) fn sculpt_action(self, mods: Modifiers) -> (BrushKind, bool) {
        let invert = (mods.ctrl || mods.command) ^ self.tip.invert;
        match self.kind {
            kind if kind.paints() => (kind, invert),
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

    pub(crate) const EXTRA: &'static [(&'static str, &'static [BrushKind])] = &[
        (
            "Shape",
            &[
                BrushKind::DrawSharp,
                BrushKind::Clay,
                BrushKind::ClayThumb,
                BrushKind::Layer,
                BrushKind::Blob,
                BrushKind::CreaseSharp,
                BrushKind::Fill,
                BrushKind::ScrapeMultiplane,
                BrushKind::Plateau,
                BrushKind::Trim,
                BrushKind::Density,
            ],
        ),
        (
            "Deform",
            &[
                BrushKind::Grab2D,
                BrushKind::GrabSilhouette,
                BrushKind::ElasticGrab,
                BrushKind::ElasticSnake,
                BrushKind::PullTip,
                BrushKind::Thumb,
                BrushKind::Nudge,
                BrushKind::Twist,
                BrushKind::Pose,
                BrushKind::Boundary,
                BrushKind::RelaxSlide,
                BrushKind::RelaxPinch,
                BrushKind::SceneProject,
            ],
        ),
        (
            "Wrap",
            &[
                BrushKind::RelaxProject,
                BrushKind::MoveProject,
                BrushKind::MoveSurface,
                BrushKind::RelaxSurface,
                BrushKind::MirrorClone,
                BrushKind::Erase,
            ],
        ),
        (
            "Detail",
            &[
                BrushKind::Mask,
                BrushKind::FaceSet,
                BrushKind::EraseDisplacement,
                BrushKind::SmearDisplacement,
            ],
        ),
        (
            "Cloth",
            &[
                BrushKind::GrabCloth,
                BrushKind::GrabPlanarCloth,
                BrushKind::GrabRandomCloth,
                BrushKind::DragCloth,
                BrushKind::PushCloth,
                BrushKind::InflateCloth,
                BrushKind::ExpandCloth,
                BrushKind::PinchCloth,
                BrushKind::FoldsCloth,
                BrushKind::StretchCloth,
                BrushKind::BendCloth,
                BrushKind::BendBoundary,
                BrushKind::TwistBoundary,
            ],
        ),
        (
            "Color",
            &[
                BrushKind::PaintHard,
                BrushKind::PaintSoft,
                BrushKind::PaintHardPressure,
                BrushKind::PaintSoftPressure,
                BrushKind::PaintSquare,
                BrushKind::PaintBlend,
                BrushKind::Airbrush,
                BrushKind::BlendHard,
                BrushKind::BlendSoft,
                BrushKind::BlendSquare,
                BrushKind::Blur,
                BrushKind::Sharpen,
                BrushKind::Smear,
            ],
        ),
    ];

    pub fn sculpt_tools(&mut self, ui: &mut Ui, library: &mut Library, id: NodeId) {
        for kind in Self::SCULPT_TOOLS {
            ui.selectable_value(&mut self.kind, kind, kind.name())
                .on_hover_text(kind.sculpt_hint());
        }
        ui.selectable_value(&mut self.kind, BrushKind::Mask, "Mask")
            .on_hover_text(BrushKind::Mask.sculpt_hint());
        let text = if Self::SCULPT_TOOLS.contains(&self.kind) || self.kind == BrushKind::Mask {
            "More brushes…"
        } else {
            self.kind.name()
        };
        let button = ui.button(text);
        self.popup(&button, false, library, id);
    }

    fn popup(&mut self, button: &Response, shortcut: bool, library: &mut Library, id: NodeId) {
        if shortcut {
            Popup::open_id(&button.ctx, Popup::default_response_id(button));
        }
        Popup::menu(button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.palette(ui, button.clicked() || shortcut, library, id));
    }

    fn palette(&mut self, ui: &mut Ui, opening: bool, library: &mut Library, node: NodeId) {
        library.gallery(ui, node, self, opening);
    }

    pub(super) fn sculpt_menu(
        &mut self,
        ui: &Ui,
        at: Pos2,
        shortcut: bool,
        library: &mut Library,
        id: NodeId,
    ) {
        let rect = Rect::from_min_size(at - vec2(0., 14.), vec2(130., 28.));
        let button = hit(ui, rect, "Sculpt brush")
            .on_hover_text(format!("{}   •   Choose brush (B)", self.kind.name()));
        let p = ui.painter();
        let color = highlight(p, &button, true);
        Icon::Brush.draw(p, rect.left_center() + vec2(15., 0.), 16., color);
        let name = if self.area_mask() {
            format!("{} mask", self.tip.mask_mode.name())
        } else {
            self.kind.name().to_owned()
        };
        node_label(p, rect.left_center() + vec2(30., 0.), &name, 14., 80.);
        Icon::Down.draw(p, rect.right_center() - vec2(14., 0.), 14., color);
        let all: Vec<_> = Self::SCULPT_TOOLS
            .into_iter()
            .chain(Self::EXTRA.iter().flat_map(|(_, a)| a.iter().copied()))
            .collect();
        choice_shortcuts(ui, rect, &mut self.kind, &all, BrushKind::name);
        self.popup(&button, shortcut, library, id);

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
            if self.area_mask() {
                self.tip.mask_mix.name().to_owned()
            } else {
                format!("{:.0} px", self.radius)
            },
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
