use super::{Brush, Mesh, PartRange, Picker, Values};
use crate::graph::{Element, Scene};
use crate::ui;
use crate::viewport::pick::{SurfaceBrush, View};
use eframe::egui::*;
use glam::{Mat4, Vec3};

// Use the same origin and axes as the viewport's object transform. A Join
// has one shared frame, so reflections can reach a different input part.
fn frame(scene: &Scene) -> Mat4 {
    let Some(first) = scene.parts.first() else {
        return Mat4::IDENTITY;
    };
    if scene.parts.len() == 1 {
        return first.model;
    }
    let origin = scene
        .parts
        .iter()
        .map(|p| p.model.w_axis.truncate())
        .sum::<Vec3>()
        / scene.parts.len() as f32;
    Mat4::from_rotation_translation(first.orientation, origin)
}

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
        let width = (field.width() - 6.) / 3.;
        for (i, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let rect = Rect::from_min_size(
                field.min + vec2(i as f32 * (width + 3.), 0.),
                vec2(width, field.height()),
            );
            let response = ui::hit(ui, rect, ("Paint symmetry", name))
                .on_hover_text(format!("Mirror strokes across local {name} = 0"));
            ui::toggle_shortcuts(ui, rect, &mut self.symmetry[i], false);
            if response.clicked() {
                self.symmetry[i] ^= true;
                ui.ctx().request_repaint();
            }
            let col = [ui::PINK, ui::MINT, ui::BLUE][i];
            let active = self.symmetry[i];
            let bg = if active {
                col
            } else if response.hovered() {
                ui::HOVER
            } else {
                ui::FIELD
            };
            ui.painter().rect_filled(rect, 4, bg);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(14.),
                if active { ui::BAR } else { col },
            );
        }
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

pub(super) struct Mirrors {
    views: Vec<Picker>,
    surface: SurfaceBrush,
    inverse: Mat4,
    axes: [bool; 3],
}

impl Mirrors {
    pub fn new(axes: [bool; 3], scene: &Scene, picker: &Picker) -> Self {
        let frame = frame(scene);
        // Reflect the evaluated mesh into the original brush projection. This
        // preserves depth tests and brush distance even on the far side.
        let views = reflections(axes, frame)
            .map(|m| picker.reflected(scene, m))
            .collect();
        Self {
            views,
            surface: SurfaceBrush::new(picker.mesh()),
            inverse: frame.inverse(),
            axes,
        }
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
        let delta = start.distance(end);
        let steps = (delta / (radius * 0.35).min(8.)).ceil() as usize;
        for i in 0..=steps {
            let pos = start.lerp(end, i as f32 / steps.max(1) as f32);
            let Some(contact) = source.contact(pos) else {
                continue;
            };
            let size = contact.scale * radius;
            self.surface
                .dab(source, scene, domain, contact, size, &mut hits);
            for mirror in &self.views {
                if let Some(mut other) = mirror.contact(pos)
                    && other.world.distance(contact.world) <= size
                {
                    // Reflected quads may use the opposite triangle diagonal.
                    // Share the center when both intersections coincide to subpixel precision.
                    if other.world.distance(contact.world) < contact.scale * 0.001 {
                        other.world = contact.world;
                    }
                    self.surface
                        .dab(mirror, scene, domain, other, size, &mut hits);
                }
            }
        }
        hits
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
