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
        let clip = self.vp * world.extend(1.);
        // A selected camera can be at the eye of this very viewport.
        if clip.w.abs() < 0.0001 {
            return self.rect.center();
        }
        let p = clip / clip.w;
        self.rect.center() + vec2(p.x, -p.y) * self.rect.size() * 0.5
    }

    // Screen-space derivative of an oriented axis at the current pivot, in
    // units of the camera's pixel scale. Includes perspective foreshortening.
    pub fn axis(&self, pivot: Vec3, basis: Quat, i: usize) -> Vec2 {
        let clip = self.vp * pivot.extend(1.);
        let d = self.vp * (basis * AXES[i]).extend(0.);
        let tangent = if clip.w.abs() < 0.0001 {
            d
        } else {
            d - clip * (d.w / clip.w)
        };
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
        let scale = self.scale_at(pivot);
        motion
            * if scale.abs() < self.scale * 0.0001 {
                self.scale
            } else {
                scale
            }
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
    fn nearest(self, other: Self, pos: Pos2) -> Self {
        let delta = other.screen - self.screen;
        let t = ((pos - self.screen).dot(delta) / delta.length_sq().max(1e-10)).clamp(0., 1.);
        self.along(other, t)
    }

    fn intersects(self, other: Self, picker: &Picker, region: &Region) -> bool {
        let steps = (self.screen.distance(other.screen) / 3.)
            .ceil()
            .clamp(1., 2048.) as usize;
        (0..=steps).any(|i| {
            let p = self.along(other, i as f32 / steps as f32);
            region.contains(p.screen) && picker.visible(p)
        })
    }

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
    triangle: usize,
    weights: Vec3,
    owner: NodeId,
    face: usize,
    z: f32,
    world: Vec3,
}

mod sculpt;
mod surface;
pub(super) use sculpt::SculptIndex;
pub(super) use surface::{Contact, SurfaceBrush, SurfaceLinks};

// Index projected triangles in small tiles once per pick. A box can then
// test thousands of elements against the same visible surface.
struct Path {
    owner: NodeId,
    key: MeshKey,
    points: Vec<Point>,
    controls: u32,
}

impl Path {
    fn nearest(&self, pos: Pos2) -> impl Iterator<Item = Point> + '_ {
        self.points.windows(2).map(move |s| s[0].nearest(s[1], pos))
    }

    fn intersects(&self, picker: &Picker, region: &Region) -> bool {
        self.points
            .windows(2)
            .any(|s| s[0].intersects(s[1], picker, region))
    }
}

pub struct Picker {
    pub(super) camera_guides: Vec<(NodeId, [Pos2; 2])>,
    probe: Option<sculpt::Probe>,
    paths: Vec<Path>,
    loose: Vec<[usize; 2]>,
    pub(super) whole_splines: bool,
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
            let face = mesh.faces.triangle_faces[i] as usize;
            if mesh.hidden.get(Element::Face, face) {
                continue;
            }
            // Exclude the whole face
            // when any of its vertices participates in the transform.
            if !moving.is_empty() && mesh.faces.get(face).iter().any(|&v| moving[v as usize]) {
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
        let paths = ranges(scene)
            .filter_map(|r| {
                let spline = r.part.spline.as_ref()?;
                let n = spline.points.len();
                if (0..n).any(|i| r.hidden(&mesh, Element::Vertex, i)) {
                    return None;
                }
                let controls = mesh.vertices[r.first..r.first + n]
                    .iter()
                    .map(|v| Vec3::from(v.position))
                    .collect::<Vec<_>>();
                let samples = spline
                    .sample(&controls)
                    .into_iter()
                    .map(|p| {
                        let world = r.part.model.transform_point3(p);
                        let clip = view.vp * world.extend(1.);
                        Point {
                            screen: view.screen(world),
                            z: clip.z / clip.w,
                            world,
                            inv_w: clip.w.recip(),
                            moving: false,
                        }
                    })
                    .collect();
                Some(Path {
                    owner: r.part.owner,
                    key: r.part.key.clone(),
                    points: samples,
                    controls: n as u32,
                })
            })
            .collect();
        let loose = mesh
            .loose
            .iter()
            .filter_map(|&edge| {
                let endpoints = mesh.edges.as_chunks::<2>().0[edge].map(|v| v as usize);
                let owner = mesh.vertices[endpoints[0]].part as usize;
                (scene.parts[owner].spline.is_none() && !mesh.hidden.get(Element::Edge, edge))
                    .then_some(endpoints)
            })
            .collect();
        Self {
            camera_guides: Vec::new(),
            probe: None,
            paths,
            loose,
            whole_splines: false,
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
                    triangle: i,
                    weights,
                    owner: self.owners[part as usize],
                    face: self.mesh.faces.triangle_faces[i] as usize,
                    z,
                    world: (a.world * weights.x + b.world * weights.y + c.world * weights.z)
                        / weights.element_sum(),
                });
            }
        }
    }

    pub(super) fn pair_anchor(&self, pos: Pos2) -> Option<crate::modeling::Anchor> {
        use crate::modeling::Anchor;
        if let Some(hit) = self.front(pos) {
            let w = hit.weights.max(Vec3::ZERO);
            return Some(Anchor {
                triangle: Some(hit.triangle as u32),
                indices: self.mesh.indices.as_chunks::<3>().0[hit.triangle],
                weights: (w / w.element_sum()).to_array(),
            });
        }
        self.points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.screen.distance_sq(pos) <= 64. && (0.0..=1.).contains(&p.z))
            .min_by(|(_, a), (_, b)| {
                a.screen
                    .distance_sq(pos)
                    .total_cmp(&b.screen.distance_sq(pos))
                    .then(a.z.total_cmp(&b.z))
            })
            .map(|(i, _)| Anchor::vertex(i as u32))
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
        for &(id, [a, b]) in &self.camera_guides {
            let line = b - a;
            let t = ((pos - a).dot(line) / line.length_sq()).clamp(0., 1.);
            if pos.distance(a + line * t) <= 5. {
                return Some(id);
            }
        }
        self.path_at(pos, None)
            .map(|p| p.owner)
            .or_else(|| {
                self.mesh
                    .point_clouds
                    .iter()
                    .flat_map(|r| r.start as usize..r.end as usize)
                    .filter_map(|i| {
                        let point = self.points[i];
                        let d = point.screen.distance_sq(pos);
                        (d <= 36.
                            && !self.mesh.hidden.get(Element::Vertex, i)
                            && self.visible(point))
                        .then_some((d, point.z, self.owners[self.mesh.vertices[i].part as usize]))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
                    .map(|(_, _, owner)| owner)
            })
            .or_else(|| {
                self.loose
                    .iter()
                    .filter_map(|&[a, b]| {
                        let p = self.points[a].nearest(self.points[b], pos);
                        let d = p.screen.distance_sq(pos);
                        (d <= 36. && self.visible(p))
                            .then_some((d, self.owners[self.mesh.vertices[a].part as usize]))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, owner)| owner)
            })
            .or_else(|| self.front(pos).map(|h| h.owner))
    }

    fn path_at(&self, pos: Pos2, id: Option<NodeId>) -> Option<&Path> {
        let mut best = (49., 1.);
        let mut hit = None;
        for path in self
            .paths
            .iter()
            .filter(|p| id.is_none_or(|i| p.owner == i))
        {
            for p in path.nearest(pos) {
                let score = (p.screen.distance_sq(pos), p.z);
                if score < best && self.visible(p) {
                    best = score;
                    hit = Some(path);
                }
            }
        }
        hit
    }

    pub(super) fn paint_curves(
        &self,
        scene: &Scene,
        start: Pos2,
        end: Pos2,
        radius: f32,
    ) -> Values {
        let mut values = Values::new();
        if self.whole_splines {
            let steps = (start.distance(end) / (radius * 0.35).min(8.)).ceil() as usize;
            for path in &self.paths {
                let mut influence = 0_f32;
                for i in 0..=steps {
                    let pos = start.lerp(end, i as f32 / steps.max(1) as f32);
                    for p in path.nearest(pos) {
                        let amount = 1. - pos.distance(p.screen) / radius;
                        if amount > influence && self.visible(p) {
                            influence = amount;
                        }
                    }
                }
                if influence > 0. {
                    values.insert(
                        path.key.clone(),
                        (0..path.controls).map(|i| (i, influence)).collect(),
                    );
                }
            }
        } else if let Some(part) = scene.parts.first() {
            values = self.brush(scene, Element::Vertex, start, end, radius, part.owner);
        }
        values
    }

    pub fn surface(&self, pos: Pos2) -> Option<Vec3> {
        self.contact(pos).map(|h| h.world)
    }

    pub(super) fn surface_face(&self, pos: Pos2) -> Option<usize> {
        self.front(pos).map(|h| h.face)
    }

    fn visible(&self, p: Point) -> bool {
        self.rect.contains(p.screen)
            && (0.0..=1.).contains(&p.z)
            && (self.xray || self.front(p.screen).is_none_or(|h| p.z <= h.z + 0.000001))
    }

    fn sample(&self, indices: &[usize], domain: Element, near: Option<Pos2>) -> Point {
        let a = self.points[indices[0]];
        if domain == Element::Vertex {
            return a;
        }
        if domain == Element::Face && (self.xray || indices.len() != 4) {
            // Use the same polygon center as the rendered face dot, even on
            // non-planar quads and under perspective projection.
            let world = crate::geometry::element_center(indices, |i| self.points[i].world);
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

    // A loop may be picked anywhere on the visible face. Use its nearest
    // boundary edge, never the diagonal introduced by triangulation.
    pub(super) fn loop_edge(&self, pos: Pos2) -> Option<[u32; 2]> {
        let hit = self.front(pos)?;
        let face = self.mesh.faces.get(hit.face);
        let distance = |[i, j]: [u32; 2]| {
            let start = self.points[i as usize].screen;
            let line = self.points[j as usize].screen - start;
            let t = ((pos - start).dot(line) / line.length_sq().max(1e-10)).clamp(0., 1.);
            (start + line * t).distance_sq(pos)
        };
        (0..face.len())
            .map(|i| [face[i], face[(i + 1) % face.len()]])
            .min_by(|&x, &y| distance(x).total_cmp(&distance(y)))
    }

    pub fn element(
        &self,
        scene: &Scene,
        pos: Pos2,
        id: NodeId,
        domain: Element,
    ) -> Option<(MeshKey, u32)> {
        if self.whole_splines {
            return self.path_at(pos, Some(id)).map(|p| (p.key.clone(), 0));
        }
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
                let p = self.sample(&r.vertices(&self.mesh, domain, i), domain, Some(pos));
                // At a branch junction, dragging the parent control moves
                // both paths. Give it priority over the pinned endpoint.
                let pinned = domain == Element::Vertex
                    && r.part
                        .branch
                        .is_some_and(|link| i == if link.end { r.len(domain) - 1 } else { 0 });
                let dist = p.screen.distance_sq(pos) + if pinned { 0.1 } else { 0. };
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
        let verts = r.vertices(&self.mesh, source, index as usize);
        let (a, b) = (verts[0], verts[1]);
        let seed = if domain == Element::Vertex {
            a - r.first
        } else {
            (0..r.len(Element::Edge)).find(|&edge| {
                let [u, v] = r.edge_vertices(&self.mesh, edge);
                (u == a && v == b) || (u == b && v == a)
            })?
        };
        Some((key, seed as u32))
    }

    pub fn objects_in(&self, region: &Region) -> std::collections::BTreeSet<NodeId> {
        let mut hits = std::collections::BTreeSet::new();
        for &(id, [a, b]) in &self.camera_guides {
            let steps = (a.distance(b) / 3.).ceil().clamp(1., 2048.) as usize;
            if (0..=steps).any(|i| region.contains(a.lerp(b, i as f32 / steps as f32))) {
                hits.insert(id);
            }
        }
        let curves: ahash::AHashSet<_> = self.paths.iter().map(|p| p.owner).collect();
        for path in &self.paths {
            if path.intersects(self, region) {
                hits.insert(path.owner);
            }
        }
        for &[a, b] in &self.loose {
            let owner = self.owners[self.mesh.vertices[a].part as usize];
            if !hits.contains(&owner) && self.points[a].intersects(self.points[b], self, region) {
                hits.insert(owner);
            }
        }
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
            // In Object Mode only the evaluated path is visible.
            if curves.contains(&owner) {
                continue;
            }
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
        if self.whole_splines {
            for path in self
                .paths
                .iter()
                .filter(|p| p.owner == id && p.intersects(self, region))
            {
                if subtract {
                    set.remove(&path.key);
                } else {
                    set.insert(path.key.clone(), (0..path.controls).collect());
                }
            }
            return;
        }
        // A circle sweeps continuously between pointer samples. Reuse brush
        // picking to include edges and faces crossed between their centers.
        if let Region::Circle { start, end, radius } = *region {
            let hits = self.brush(scene, domain, start, end, radius, id);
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
                let p = self.sample(&r.vertices(&self.mesh, domain, i), domain, None);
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
        if let Some(p) = self.reflected_probe(matrix) {
            return p;
        }
        let mut reflected = Scene {
            parts: scene.parts.clone(),
        };
        for part in &mut reflected.parts {
            part.model = matrix * part.model;
        }
        let mut reflected = Self::new(&self.view, &reflected, self.mesh.clone());
        reflected.whole_splines = self.whole_splines;
        reflected
    }

    // Sample a swept circle. A face under the brush is reachable even when
    // its center is off screen. Selection is scoped to the edited owner since
    // several visible nodes can share a source mesh and its element keys.
    fn brush(
        &self,
        scene: &Scene,
        domain: Element,
        start: Pos2,
        end: Pos2,
        radius: f32,
        id: NodeId,
    ) -> Values {
        let mut hits = Values::new();
        let delta = end - start;
        let length_sq = delta.length_sq().max(0.001);
        let steps = (delta.length() / (radius * 0.35).min(8.)).ceil() as usize;
        let samples = || (0..=steps).map(|i| start.lerp(end, i as f32 / steps.max(1) as f32));
        let area = Rect::from_two_pos(start, end).expand(radius);
        if domain == Element::Face {
            for pos in samples() {
                self.selection_hits(pos, |hit| {
                    if hit.owner == id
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
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let values = hits.entry(r.part.key.clone()).or_default();
            for i in 0..r.len(domain) {
                if r.hidden(&self.mesh, domain, i) {
                    continue;
                }
                let indices = r.vertices(&self.mesh, domain, i);
                let mut influence = 0_f32;
                let mut test = |p: Point, pos: Pos2| {
                    let distance = p.screen.distance(pos);
                    if distance < radius && self.visible(p) {
                        influence = influence.max(1. - distance / radius);
                    }
                };
                if domain == Element::Edge {
                    let [a, b] = [indices[0], indices[1]].map(|v| self.points[v].screen);
                    if !area.intersects(Rect::from_two_pos(a, b)) {
                        continue;
                    }
                    for pos in samples() {
                        test(self.sample(&indices, domain, Some(pos)), pos);
                    }
                } else {
                    let p = self.sample(&indices, domain, None);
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
