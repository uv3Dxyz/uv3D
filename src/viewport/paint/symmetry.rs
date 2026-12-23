use super::{Brush, Mesh, PartRange, Picker, Values};
use crate::graph::{Element, Scene};
use crate::modeling::symmetry_frame as frame;
use crate::ui;
use crate::viewport::pick::{Contact, SurfaceBrush, View};
use eframe::egui::*;
use glam::{Mat4, Vec3};

fn reflections(axes: [bool; 3], frame: Mat4) -> impl Iterator<Item = Mat4> {
    let enabled = axes[0] as u8 | (axes[1] as u8) << 1 | (axes[2] as u8) << 2;
    let inverse = frame.inverse();
    (1..=enabled)
        .filter(move |mask| mask & !enabled == 0)
        .map(move |mask| {
            let signs = [1, 2, 4].map(|bit| if mask & bit == 0 { 1. } else { -1. });
            frame * Mat4::from_scale(signs.into()) * inverse
        })
}

impl Brush {
    pub fn symmetry_buttons(&mut self, ui: &Ui, field: Rect) {
        ui::axis_buttons(
            ui,
            field,
            "Paint symmetry",
            &mut self.symmetry,
            [false; 3],
            |name| format!("Mirror strokes across local {name} = 0"),
        );
    }

    pub fn mirror_cursors(self, p: &Painter, scene: &Scene, view: &View, hit: Vec3) {
        let scale = view.scale_at(hit);
        let mut centers = vec![view.screen(hit)];
        for reflection in reflections(self.symmetry, frame(scene)) {
            let world = reflection.transform_point3(hit);
            let point = view.screen(world);
            if view.scale_at(world) <= 0. || centers.iter().any(|c| c.distance_sq(point) < 9.) {
                continue;
            }
            centers.push(point);
            let size = self.radius * scale / view.scale_at(world);
            p.circle_stroke(point, size, (2.5, Color32::from_black_alpha(120)));
            p.circle_stroke(point, size, (1., ui::PURPLE));
            p.circle(point, 2.5, ui::PURPLE, (1., ui::BAR));
        }
    }
}

// A single brush contact in the original mesh's world coordinates.
pub(in crate::viewport) struct Dab<'a> {
    pub links: &'a crate::viewport::pick::SurfaceLinks,
    pub range: PartRange<'a>,
    pub hits: &'a [(u32, f32)],
    pub center: Vec3,
    pub radius: f32,
    pub reflection: Mat4,
    symmetry_from_world: Mat4,
}

impl Dab<'_> {
    // At a mirror plane both brush copies touch the same vertex. Discard
    // motion across the plane even when one copy wins the distance test.
    pub fn constrain_motion(&self, axes: [bool; 3]) -> impl Fn(Vec3, Vec3) -> Vec3 {
        let frame = axes.contains(&true).then(|| {
            let local = self.symmetry_from_world * self.range.part.model;
            let tolerance = self.radius * 1e-5;
            let rows = self.symmetry_from_world.transpose();
            let epsilon = Vec3::new(
                rows.x_axis.truncate().length(),
                rows.y_axis.truncate().length(),
                rows.z_axis.truncate().length(),
            ) * tolerance;
            (local, local.inverse(), epsilon)
        });
        move |point, delta| {
            let Some((local, inverse, epsilon)) = frame else {
                return delta;
            };
            let position = local.transform_point3(point);
            let mut motion = local.transform_vector3(delta);
            let mut locked = false;
            for axis in 0..3 {
                if axes[axis] && position[axis].abs() <= epsilon[axis] {
                    motion[axis] = 0.;
                    locked = true;
                }
            }
            if locked {
                inverse.transform_vector3(motion)
            } else {
                delta
            }
        }
    }
}

pub(in crate::viewport) struct Mirrors {
    parts: Vec<crate::graph::Part>,
    views: Vec<(Mat4, Picker)>,
    surface: SurfaceBrush,
    inverse: Mat4,
    axes: [bool; 3],
    pub(in crate::viewport) skip_start: bool,
}

impl Mirrors {
    pub fn links(&self) -> &crate::viewport::pick::SurfaceLinks {
        &self.surface.links
    }
    pub fn new(axes: [bool; 3], scene: &Scene, picker: &Picker, surface: SurfaceBrush) -> Self {
        let frame = frame(scene);
        // Reflect the evaluated mesh into the original brush projection. This
        // preserves depth tests and brush distance even on the far side.
        let views = reflections(axes, frame)
            .map(|m| (m, picker.reflected(scene, m)))
            .collect();
        Self {
            views,
            surface,
            parts: scene.parts.clone(),
            inverse: frame.inverse(),
            axes,
            skip_start: false,
        }
    }

    pub fn matches(&self, scene: &Scene) -> bool {
        crate::modeling::same_geometry(&self.parts, &scene.parts)
    }

    pub fn sample(
        &mut self,
        source: &Picker,
        scene: &Scene,
        domain: Element,
        start: Pos2,
        end: Pos2,
        radius: f32,
    ) -> Values {
        let mut hits = Values::new();
        if scene.parts.first().is_some_and(|p| p.spline.is_some()) {
            for view in std::iter::once(source).chain(self.views.iter().map(|(_, p)| p)) {
                for (key, points) in view.paint_curves(scene, start, end, radius) {
                    let values = hits.entry(key).or_default();
                    for (i, w) in points {
                        let value = values.entry(i).or_default();
                        *value = value.max(w);
                    }
                }
            }
            return hits;
        }
        self.sweep(source, scene, domain, [start, end], radius, |dab| {
            let values = hits.entry(dab.range.part.key.clone()).or_default();
            for &(i, w) in dab.hits {
                let value = values.entry(i).or_default();
                *value = value.max(w);
            }
        });
        hits
    }

    pub fn sweep(
        &mut self,
        source: &Picker,
        scene: &Scene,
        domain: Element,
        [start, end]: [Pos2; 2],
        radius: f32,
        mut visit: impl FnMut(Dab<'_>),
    ) {
        let mut hits = Vec::new();
        let mut emit = |picker: &Picker, contact: Contact, size: f32, reflection: Mat4| {
            let range = self
                .surface
                .dab(picker, scene, domain, contact, size, &mut hits);
            // Each reflection is its own inverse. The hit on the reflected
            // mesh maps back to the real center, even across a join.
            visit(Dab {
                links: &self.surface.links,
                range,
                hits: &hits,
                center: reflection.transform_point3(contact.world),
                radius: size,
                reflection,
                symmetry_from_world: self.inverse,
            });
        };
        let delta = start.distance(end);
        let steps = (delta / (radius * 0.35).min(8.)).ceil() as usize;
        for i in usize::from(self.skip_start)..=steps {
            let pos = start.lerp(end, i as f32 / steps.max(1) as f32);
            let Some(contact) = source.contact(pos) else {
                continue;
            };
            let size = contact.scale * radius;
            emit(source, contact, size, Mat4::IDENTITY);
            for &(reflection, ref mirror) in &self.views {
                if let Some(mut other) = mirror.contact(pos)
                    && other.world.distance(contact.world) <= size
                {
                    // Reflected quads may use the opposite triangle diagonal.
                    // Share the center when both intersections coincide to subpixel precision.
                    if other.world.distance(contact.world) < contact.scale * 0.001 {
                        other.world = contact.world;
                    }
                    emit(mirror, other, size, reflection);
                }
            }
        }
    }

    // Fractional Boolean coverage should make the same choice at a point and
    // all its reflections, regardless of vertex ordering or camera angle.
    pub fn coverage_key(&self, part: PartRange<'_>, mesh: &Mesh, domain: Element, i: u32) -> u32 {
        if self.views.is_empty() {
            return i;
        }
        let indices = part.vertices(mesh, domain, i as usize);
        let center = mesh.center(indices);
        let point = self
            .inverse
            .transform_point3(part.part.model.transform_point3(center));
        let mut key = 0u32;
        for axis in 0..3 {
            let value = if self.axes[axis] {
                point[axis].abs()
            } else {
                point[axis]
            };
            key = key.wrapping_mul(16777619) ^ (value * 1000.).round() as i32 as u32;
        }
        key
    }
}
