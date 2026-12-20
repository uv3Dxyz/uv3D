use super::elements::{Selection, Values, ranges};
use super::operation::{AXES, Constraint};
use super::selection::Region;
use super::snap::SnapMode;
use crate::{
    geometry::Mesh,
    graph::{Element, MeshKey, NodeId, Scene},
};
use eframe::egui::*;
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct View {
    pub rect: Rect,
    pub vp: Mat4,
    pub right: Vec3,
    pub up: Vec3,
    pub scale: f32,
}

impl View {
    pub fn scale_at(&self, point: Vec3) -> f32 {
        self.scale * (self.vp * point.extend(1.)).w
    }

    pub fn screen(&self, world: Vec3) -> Pos2 {
        let p = self.vp.project_point3(world);
        self.rect.center() + vec2(p.x, -p.y) * self.rect.size() * 0.5
    }

    // Screen-space derivative of an oriented axis at the current pivot, in
    // units of the camera's pixel scale. Includes perspective foreshortening.
    pub fn axis(&self, pivot: Vec3, basis: Quat, i: usize) -> Vec2 {
        let clip = self.vp * pivot.extend(1.);
        let d = self.vp * (basis * AXES[i]).extend(0.);
        let tangent = d - clip * (d.w / clip.w);
        vec2(tangent.x, -tangent.y) * self.rect.size() * (self.scale * 0.5)
    }

    fn plane(&self, pivot: Vec3, basis: Quat, normal: usize, delta: Vec2) -> Option<Vec2> {
        let u = self.axis(pivot, basis, (normal + 1) % 3);
        let v = self.axis(pivot, basis, (normal + 2) % 3);
        let det = u.rot90().dot(v);
        (det.abs() > 0.06).then(|| vec2(delta.rot90().dot(v), u.rot90().dot(delta)) / det)
    }

    pub fn translation(
        &self,
        pivot: Vec3,
        basis: Quat,
        delta: Vec2,
        constraint: Constraint,
    ) -> Vec3 {
        let free = basis.conjugate() * (self.right * delta.x - self.up * delta.y);
        let motion = match constraint {
            Constraint::Free => free,
            Constraint::Axis(i) => {
                let projected = self.axis(pivot, basis, i);
                let amount = if projected.length_sq() > 0.01 {
                    delta.dot(projected) / projected.length_sq()
                } else {
                    -delta.y
                };
                AXES[i] * amount
            }
            Constraint::Plane(i) => {
                if let Some(coeff) = self.plane(pivot, basis, i, delta) {
                    AXES[(i + 1) % 3] * coeff.x + AXES[(i + 2) % 3] * coeff.y
                } else {
                    free - AXES[i] * free[i]
                }
            }
        };
        motion * self.scale_at(pivot)
    }

    pub fn rotation(&self, pivot: Vec3, basis: Quat, axis: usize, start: Vec2, end: Vec2) -> f32 {
        if start.length() > 6.
            && let (Some(a), Some(b)) = (
                self.plane(pivot, basis, axis, start),
                self.plane(pivot, basis, axis, end),
            )
        {
            (a.x * b.y - a.y * b.x).atan2(a.dot(b))
        } else {
            let delta = end - start;
            (delta.x - delta.y) * 0.012
        }
    }
}

#[derive(Clone, Copy)]
struct Point {
    screen: Pos2,
    z: f32,
    world: Vec3,
    inv_w: f32,
    moving: bool,
}

impl Point {
    // Perspective-correct interpolation along the projected segment.
    fn along(self, other: Self, t: f32) -> Self {
        let inv_w = (1. - t) * self.inv_w + t * other.inv_w;
        Self {
            screen: self.screen.lerp(other.screen, t),
            z: self.z + (other.z - self.z) * t,
            world: self.world.lerp(other.world, t * other.inv_w / inv_w),
            inv_w,
            moving: false,
        }
    }
}

struct Hit {
    owner: NodeId,
    face: usize,
    z: f32,
    world: Vec3,
}

pub enum BrushTarget<'a> {
    Select(NodeId),
    Paint,
    Mirror(&'a Picker),
}

// Index projected triangles in small tiles once per pick. A box can then
// test thousands of elements against the same visible surface.
pub struct Picker {
    view: View,
    owners: Vec<NodeId>,
    mesh: Arc<Mesh>,
    points: Vec<Point>,
    tiles: Vec<Vec<usize>>,
    rect: Rect,
    columns: usize,
    xray: bool,
}

const TILE: f32 = 20.;

impl Picker {
    pub fn new(view: &View, scene: &Scene, mesh: Arc<Mesh>) -> Self {
        Self::excluding(view, scene, mesh, &[])
    }

    pub fn with_xray(mut self, enabled: bool) -> Self {
        self.xray = enabled;
        self
    }

    pub fn matches(&self, view: &View) -> bool {
        self.rect == view.rect && self.view.vp == view.vp
    }

    pub fn excluding(view: &View, scene: &Scene, mesh: Arc<Mesh>, moving: &[bool]) -> Self {
        let rect = view.rect;
        let points = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let world = scene.parts[v.part as usize]
                    .model
                    .transform_point3(v.position.into());
                let clip = view.vp * world.extend(1.);
                let p = clip.truncate() / clip.w;
                Point {
                    screen: rect.center() + vec2(p.x, -p.y) * rect.size() * 0.5,
                    z: p.z,
                    world,
                    inv_w: clip.w.recip(),
                    moving: moving.get(i).copied().unwrap_or(false),
                }
            })
            .collect::<Vec<_>>();
        let columns = (rect.width() / TILE) as usize + 1;
        let rows = (rect.height() / TILE) as usize + 1;
        let mut tiles = vec![vec![]; columns * rows];
        for (i, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            if mesh.hidden.get(Element::Face, i / 2) {
                continue;
            }
            // Both triangles belong to the same quad. Exclude the whole face
            // when any of its vertices participates in the transform.
            if !moving.is_empty()
                && mesh.indices.as_chunks::<6>().0[i / 2]
                    .iter()
                    .any(|&v| moving[v as usize])
            {
                continue;
            }
            let ps = tri.map(|v| points[v as usize]);
            if ps.iter().any(|p| !(0.0..=1.).contains(&p.z)) {
                continue;
            }
            let bounds = Rect::from_points(&ps.map(|p| p.screen)).intersect(rect);
            if !bounds.is_positive() {
                continue;
            }
            let lo = (bounds.min - rect.min) / TILE;
            let hi = (bounds.max - rect.min) / TILE;
            for y in lo.y as usize..=hi.y as usize {
                for x in lo.x as usize..=hi.x as usize {
                    tiles[y * columns + x].push(i);
                }
            }
        }
        Self {
            view: *view,
            owners: scene.parts.iter().map(|p| p.owner).collect(),
            mesh,
            points,
            tiles,
            rect,
            columns,
            xray: false,
        }
    }

    fn hits(&self, pos: Pos2, mut visit: impl FnMut(Hit)) {
        if !self.rect.contains(pos) {
            return;
        }
        let tile = (pos - self.rect.min) / TILE;
        for &i in &self.tiles[tile.y as usize * self.columns + tile.x as usize] {
            let tri = self.mesh.indices.as_chunks::<3>().0[i];
            let [a, b, c] = tri.map(|v| self.points[v as usize]);
            let (ab, ac, ap) = (b.screen - a.screen, c.screen - a.screen, pos - a.screen);
            let area = ab.rot90().dot(ac);
            if area.abs() < 0.00001 {
                continue;
            }
            let u = ap.rot90().dot(ac) / area;
            let v = ab.rot90().dot(ap) / area;
            if u < -0.00001 || v < -0.00001 || u + v > 1.00001 {
                continue;
            }
            let z = a.z + u * (b.z - a.z) + v * (c.z - a.z);
            if (0.0..=1.).contains(&z) {
                let part = self.mesh.vertices[tri[0] as usize].part;
                let weights = Vec3::new((1. - u - v) * a.inv_w, u * b.inv_w, v * c.inv_w);
                visit(Hit {
                    owner: self.owners[part as usize],
                    face: i / 2,
                    z,
                    world: (a.world * weights.x + b.world * weights.y + c.world * weights.z)
                        / weights.element_sum(),
                });
            }
        }
    }

    fn front(&self, pos: Pos2) -> Option<Hit> {
        let mut closest = None;
        self.hits(pos, |hit| {
            if closest.as_ref().is_none_or(|old: &Hit| hit.z <= old.z) {
                closest = Some(hit);
            }
        });
        closest
    }

    fn selection_hits(&self, pos: Pos2, mut visit: impl FnMut(Hit)) {
        if self.xray {
            self.hits(pos, visit);
        } else if let Some(hit) = self.front(pos) {
            visit(hit);
        }
    }

    pub fn cursor(&self, pos: Pos2, previous: Vec3) -> Vec3 {
        // Use the nearest visible surface. In empty space preserve the cursor's depth.
        if let Some(hit) = self.front(pos) {
            return hit.world;
        }
        let z = self.view.vp.project_point3(previous).z;
        let offset = (pos - self.rect.center()) * 2. / self.rect.size();
        let world = self
            .view
            .vp
            .inverse()
            .project_point3(Vec3::new(offset.x, -offset.y, z));
        if world.is_finite() { world } else { previous }
    }

    pub fn object(&self, pos: Pos2) -> Option<NodeId> {
        self.front(pos).map(|h| h.owner)
    }

    pub fn surface(&self, pos: Pos2) -> Option<Vec3> {
        self.front(pos).map(|h| h.world)
    }

    fn visible(&self, p: Point) -> bool {
        self.rect.contains(p.screen)
            && (0.0..=1.).contains(&p.z)
            && (self.xray || self.front(p.screen).is_none_or(|h| p.z <= h.z + 0.000001))
    }

    fn sample(&self, indices: [usize; 4], domain: Element, near: Option<Pos2>) -> Point {
        let a = self.points[indices[0]];
        if domain == Element::Vertex {
            return a;
        }
        if self.xray && domain == Element::Face {
            // Use the same quad center as the rendered face dot, even on
            // non-planar quads and under perspective projection.
            let world = indices
                .map(|i| self.points[i].world)
                .into_iter()
                .sum::<Vec3>()
                * 0.25;
            let clip = self.view.vp * world.extend(1.);
            return Point {
                screen: self.view.screen(world),
                z: clip.z / clip.w,
                world,
                inv_w: clip.w.recip(),
                moving: false,
            };
        }
        let b = self.points[indices[if domain == Element::Face { 2 } else { 1 }]];
        let edge = b.screen - a.screen;
        let t = near.map_or(0.5, |pos| {
            ((pos - a.screen).dot(edge) / edge.length_sq().max(0.00001)).clamp(0., 1.)
        });
        a.along(b, t)
    }

    pub fn element(
        &self,
        scene: &Scene,
        pos: Pos2,
        id: NodeId,
        domain: Element,
    ) -> Option<(MeshKey, u32)> {
        let face_at_pointer = || {
            let mut nearest = None;
            self.selection_hits(pos, |hit| {
                if hit.owner == id && nearest.as_ref().is_none_or(|old: &Hit| hit.z < old.z) {
                    nearest = Some(hit);
                }
            });
            let hit = nearest?;
            let r = ranges(scene).find(|r| (r.face..r.face + r.len(domain)).contains(&hit.face))?;
            Some((r.part.key.clone(), (hit.face - r.face) as u32))
        };
        if domain == Element::Face && !self.xray {
            return face_at_pointer();
        }
        let mut best = if domain == Element::Edge { 36. } else { 81. };
        let mut depth = 1.;
        let mut result = None;
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            for i in 0..r.len(domain) {
                if r.hidden(&self.mesh, domain, i) {
                    continue;
                }
                let p = self.sample(r.vertices(&self.mesh, domain, i), domain, Some(pos));
                let dist = p.screen.distance_sq(pos);
                if (dist < best || (dist == best && p.z < depth)) && self.visible(p) {
                    best = dist;
                    depth = p.z;
                    result = Some((r.part.key.clone(), i as u32));
                }
            }
        }
        if domain == Element::Face {
            result.or_else(face_at_pointer)
        } else {
            result
        }
    }

    // L can start anywhere over a visible surface, including the middle
    // of a large quad in vertex or edge mode.
    pub fn linked_seed(
        &self,
        scene: &Scene,
        pos: Pos2,
        id: NodeId,
        domain: Element,
    ) -> Option<(MeshKey, u32)> {
        let hit = self.element(scene, pos, id, domain);
        if hit.is_some() || domain == Element::Face {
            return hit;
        }
        let (key, index, source) = if domain == Element::Vertex
            && let Some((key, edge)) = self.element(scene, pos, id, Element::Edge)
        {
            (key, edge, Element::Edge)
        } else {
            let (key, face) = self.element(scene, pos, id, Element::Face)?;
            (key, face, Element::Face)
        };
        let r = ranges(scene).find(|r| r.part.owner == id && r.part.key == key)?;
        let [a, b, _, _] = r.vertices(&self.mesh, source, index as usize);
        let seed = if domain == Element::Vertex {
            a - r.first
        } else {
            (0..r.len(Element::Edge)).find(|&edge| {
                let [u, v, _, _] = r.vertices(&self.mesh, Element::Edge, edge);
                (u == a && v == b) || (u == b && v == a)
            })?
        };
        Some((key, seed as u32))
    }

    pub fn objects_in(&self, region: &Region) -> std::collections::BTreeSet<NodeId> {
        let mut hits = std::collections::BTreeSet::new();
        region.sample(|pos| {
            self.selection_hits(pos, |hit| {
                hits.insert(hit.owner);
            });
        });
        for (i, p) in self.points.iter().enumerate() {
            if self.mesh.hidden.get(Element::Vertex, i) {
                continue;
            }
            let owner = self.owners[self.mesh.vertices[i].part as usize];
            if !hits.contains(&owner) && region.contains(p.screen) && self.visible(*p) {
                hits.insert(owner);
            }
        }
        hits
    }

    pub fn select_region(
        &self,
        scene: &Scene,
        region: &Region,
        id: NodeId,
        domain: Element,
        set: &mut Selection,
        subtract: bool,
    ) {
        // A circle sweeps continuously between pointer samples. Reuse brush
        // picking to include edges and faces crossed between their centers.
        if let Region::Circle { start, end, radius } = *region {
            let hits = self.brush(scene, domain, start, end, radius, BrushTarget::Select(id));
            for r in ranges(scene).filter(|r| r.part.owner == id) {
                let Some(values) = hits.get(&r.part.key) else {
                    continue;
                };
                let selected = set.entry(r.part.key.clone()).or_default();
                for &index in values.keys() {
                    if subtract {
                        selected.remove(&index);
                    } else {
                        selected.insert(index);
                    }
                }
            }
            return;
        }
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let selected = set.entry(r.part.key.clone()).or_default();
            for i in 0..r.len(domain) {
                if r.hidden(&self.mesh, domain, i) {
                    continue;
                }
                let p = self.sample(r.vertices(&self.mesh, domain, i), domain, None);
                if region.contains(p.screen) && self.visible(p) {
                    if subtract {
                        selected.remove(&(i as u32));
                    } else {
                        selected.insert(i as u32);
                    }
                }
            }
        }
    }

    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    pub fn reflected(&self, scene: &Scene, matrix: Mat4) -> Self {
        let mut reflected = Scene {
            parts: scene.parts.clone(),
        };
        for part in &mut reflected.parts {
            part.model = matrix * part.model;
        }
        Self::new(&self.view, &reflected, self.mesh.clone())
    }

    // Sample a swept circle. A face under the brush is reachable even when
    // its center is off screen. Selection is scoped to the edited owner since
    // several visible nodes can share a source mesh and its element keys.
    pub fn brush(
        &self,
        scene: &Scene,
        domain: Element,
        start: Pos2,
        end: Pos2,
        radius: f32,
        target: BrushTarget<'_>,
    ) -> Values {
        let accepts = |owner| !matches!(target, BrushTarget::Select(id) if owner != id);
        let mut hits = Values::new();
        let delta = end - start;
        let length_sq = delta.length_sq().max(0.001);
        let steps = (delta.length() / (radius * 0.35).min(8.)).ceil() as usize;
        let samples = || (0..=steps).map(|i| start.lerp(end, i as f32 / steps.max(1) as f32));
        let area = Rect::from_two_pos(start, end).expand(radius);
        // A reflected view may contain geometry behind the actual stroke or
        // in empty space. Keep its samples near the original painted surface.
        let near_surface = |pos, world: Vec3| {
            let BrushTarget::Mirror(picker) = target else {
                return true;
            };
            picker.surface(pos).is_some_and(|hit| {
                hit.distance_squared(world) <= (self.view.scale_at(hit) * radius).powi(2)
            })
        };
        if domain == Element::Face {
            for pos in samples() {
                self.selection_hits(pos, |hit| {
                    if accepts(hit.owner)
                        && near_surface(pos, hit.world)
                        && let Some(r) = ranges(scene)
                            .find(|r| (r.face..r.face + r.len(domain)).contains(&hit.face))
                    {
                        hits.entry(r.part.key.clone())
                            .or_default()
                            .insert((hit.face - r.face) as u32, 1.);
                    }
                });
            }
        }
        for r in ranges(scene).filter(|r| accepts(r.part.owner)) {
            let values = hits.entry(r.part.key.clone()).or_default();
            for i in 0..r.len(domain) {
                if r.hidden(&self.mesh, domain, i) {
                    continue;
                }
                let indices = r.vertices(&self.mesh, domain, i);
                let mut influence = 0_f32;
                let mut test = |p: Point, pos: Pos2| {
                    let distance = p.screen.distance(pos);
                    if distance < radius && self.visible(p) && near_surface(p.screen, p.world) {
                        influence = influence.max(1. - distance / radius);
                    }
                };
                if domain == Element::Edge {
                    let [a, b, _, _] = indices.map(|v| self.points[v].screen);
                    if !area.intersects(Rect::from_two_pos(a, b)) {
                        continue;
                    }
                    for pos in samples() {
                        test(self.sample(indices, domain, Some(pos)), pos);
                    }
                } else {
                    let p = self.sample(indices, domain, None);
                    if !area.contains(p.screen) {
                        continue;
                    }
                    let t = ((p.screen - start).dot(delta) / length_sq).clamp(0., 1.);
                    test(p, start + t * delta);
                }
                if influence > 0. {
                    values.entry(i as u32).or_insert(influence);
                }
            }
        }
        hits
    }

    pub fn source(&self, start: Pos2, include_stationary: bool) -> Option<Vec3> {
        self.points
            .iter()
            .filter(|v| (v.moving || include_stationary) && (0.0..=1.).contains(&v.z))
            .min_by(|a, b| {
                a.screen
                    .distance_sq(start)
                    .total_cmp(&b.screen.distance_sq(start))
                    .then_with(|| a.z.total_cmp(&b.z))
            })
            .map(|v| v.world)
    }

    pub fn snap(&self, pos: Pos2, mode: SnapMode) -> Option<Vec3> {
        if !self.rect.contains(pos) {
            return None;
        }
        let mut best = 12_f32.powi(2);
        let mut depth = 1.;
        let mut result = None;
        let mut consider = |p: Point| {
            let distance = p.screen.distance_sq(pos);
            if (distance < best || (distance == best && p.z < depth)) && self.visible(p) {
                best = distance;
                depth = p.z;
                result = Some(p.world);
            }
        };
        match mode {
            SnapMode::Increment => return None,
            SnapMode::Face => return self.front(pos).map(|h| h.world),
            SnapMode::Vertex => {
                for (i, &v) in self.points.iter().enumerate() {
                    if !v.moving && !self.mesh.hidden.get(Element::Vertex, i) {
                        consider(v);
                    }
                }
            }
            SnapMode::Edge | SnapMode::Midpoint => {
                for (edge, &[i, j]) in self.mesh.edges.as_chunks::<2>().0.iter().enumerate() {
                    if self.mesh.hidden.get(Element::Edge, edge) {
                        continue;
                    }
                    let (a, b) = (self.points[i as usize], self.points[j as usize]);
                    if a.moving || b.moving || a.inv_w <= 0. || b.inv_w <= 0. {
                        continue;
                    }
                    let t = if mode == SnapMode::Midpoint {
                        // The world midpoint need not be halfway across the screen edge.
                        a.inv_w / (a.inv_w + b.inv_w)
                    } else {
                        let d = b.screen - a.screen;
                        ((pos - a.screen).dot(d) / d.length_sq().max(0.00001)).clamp(0., 1.)
                    };
                    consider(a.along(b, t));
                }
            }
        }
        result
    }
}
