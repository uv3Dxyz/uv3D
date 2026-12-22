use super::{
    Objects,
    operation::{Frame, Target, Tool},
    pick::View,
};
use crate::{
    geometry::splines::{Spline, SplineType},
    graph::{Graph, MeshKey, NodeId, Part, Scene, Transform},
    ui::{BAR, MINT, PURPLE, TEXT},
};
use eframe::egui::*;
use glam::{Quat, Vec3};
use std::sync::Arc;

// Handles are local offsets on the source spline. Keep them out of the
// control polygon so editing a tangent never changes point attributes.
#[derive(Clone, PartialEq)]
pub(super) struct Handle {
    owner: NodeId,
    key: MeshKey,
    index: u32,
    right: bool,
}

impl Handle {
    fn matches(&self, part: &Part) -> bool {
        part.owner == self.owner && part.key == self.key
    }

    fn offset(&self, spline: &Spline) -> Vec3 {
        let p = &spline.points[self.index as usize];
        Vec3::from(if self.right { p.right } else { p.left })
    }

    fn write(&self, spline: &mut Arc<Spline>, offset: Vec3) {
        let p = &mut Arc::make_mut(spline).points[self.index as usize];
        if self.right {
            p.right = offset.into();
        } else {
            p.left = offset.into();
        }
    }

    pub(super) fn frame(&self, scene: &Scene, tool: Tool) -> Option<Frame> {
        let part = scene.parts.iter().find(|p| self.matches(p))?;
        let s = part.spline.as_ref()?;
        let anchor = part.spline_controls()?[self.index as usize];
        let point = if tool == Tool::Move {
            anchor + self.offset(s)
        } else {
            anchor
        };
        let pivot = part.model.transform_point3(point);
        Some(Frame {
            targets: vec![Target {
                id: self.owner,
                origin: pivot,
                rotation: part.orientation,
                node: None,
                influence: None,
            }],
            pivot,
            local: part.orientation,
            pivot_edit: false,
        })
    }

    pub(super) fn preview(&self, scene: &mut Scene, delta: Transform, basis: Quat) {
        let Some(part) = scene.parts.iter_mut().find(|p| self.matches(p)) else {
            return;
        };
        let Some(s) = &mut part.spline else { return };
        let world = part.model.transform_vector3(self.offset(s));
        // Rotation and scale pivot on the anchor, translation moves only the tip.
        let moved = delta.matrix(basis, Vec3::ZERO).transform_point3(world);
        let offset = part.model.inverse().transform_vector3(moved);
        if offset.is_finite() {
            self.write(s, offset);
        }
    }

    pub(super) fn commit(&self, scene: &Scene, graph: &mut Graph) -> Result<(), &'static str> {
        let Some(part) = scene.parts.iter().find(|p| self.matches(p)) else {
            return Err("The selected Bézier handle is no longer available.");
        };
        let s = part.spline.as_ref().ok_or("Select a Bézier curve.")?;
        let mut offset = self.offset(s);
        // A masked transform has already rotated or scaled the displayed
        // offsets. Undo its linear part before writing back to the source.
        for layer in part.deformations.iter().rev() {
            if layer.positions.is_empty()
                && let Some(i) = layer.vertices.iter().position(|&v| v == self.index)
            {
                let weight = layer.weights.get(i).copied().unwrap_or(1.);
                let linear = glam::Mat3::IDENTITY * (1. - weight)
                    + glam::Mat3::from_mat4(layer.matrix) * weight;
                if linear.determinant().abs() < 1e-12 {
                    return Err("Restore the flattened scale before editing this handle.");
                }
                offset = linear.inverse() * offset;
            }
        }
        if !offset.is_finite() {
            return Err("This transform exceeds the handle's coordinate range.");
        }
        let (source, _) = graph
            .source_spline_mut(&self.key)
            .ok_or("Select an editable Bézier spline.")?;
        self.write(source, offset);
        Ok(())
    }
}

impl Objects {
    pub(super) fn active_bezier(&self, scene: &Scene, id: NodeId) -> Option<&Handle> {
        let h = self.bezier.as_ref()?;
        let selected = &self.editing.get(&id)?.selected;
        (h.owner == id
            && selected.len() == 1
            && selected
                .get(&h.key)
                .is_some_and(|set| set.len() == 1 && set.contains(&h.index))
            && scene.parts.iter().any(|p| {
                h.matches(p)
                    && p.spline.as_ref().is_some_and(|s| {
                        s.kind == SplineType::Bezier && (h.index as usize) < s.points.len()
                    })
            }))
        .then_some(h)
    }

    fn handle_tips(&self, view: &View, scene: &Scene, id: NodeId) -> Vec<(Handle, Pos2, f32)> {
        let mut tips = Vec::new();
        let Some(edit) = self.editing.get(&id) else {
            return tips;
        };
        for part in scene.parts.iter().filter(|p| p.owner == id) {
            let Some(s) = &part.spline else { continue };
            if s.kind != SplineType::Bezier {
                continue;
            }
            let Some(selected) = edit.selected.get(&part.key) else {
                continue;
            };
            let controls = part.spline_controls().unwrap();
            for &index in selected {
                let i = index as usize;
                let Some(&anchor) = controls.get(i) else {
                    continue;
                };
                for right in [false, true] {
                    if !s.cyclic && ((!right && i == 0) || (right && i + 1 == controls.len())) {
                        continue;
                    }
                    let handle = Handle {
                        owner: id,
                        key: part.key.clone(),
                        index,
                        right,
                    };
                    let world = part.model.transform_point3(anchor + handle.offset(s));
                    let clip = view.vp * world.extend(1.);
                    let pos = view.screen(world);
                    if clip.w > 0. && (0. ..=clip.w).contains(&clip.z) && view.rect.contains(pos) {
                        tips.push((handle, pos, clip.z / clip.w));
                    }
                }
            }
        }
        tips
    }

    pub(super) fn pick_handle(
        &mut self,
        view: &View,
        scene: &Scene,
        id: NodeId,
        pos: Pos2,
    ) -> bool {
        let hit = self
            .handle_tips(view, scene, id)
            .into_iter()
            .filter(|(_, p, _)| p.distance_sq(pos) <= 8. * 8.)
            .min_by(|a, b| {
                a.1.distance_sq(pos)
                    .total_cmp(&b.1.distance_sq(pos))
                    .then_with(|| a.2.total_cmp(&b.2))
            });
        let Some((handle, _, _)) = hit else {
            return false;
        };
        let edit = Arc::make_mut(self.editing.get_mut(&id).unwrap());
        edit.click((handle.key.clone(), handle.index), false);
        self.bezier = Some(handle);
        true
    }

    pub(super) fn draw_handles(&self, p: &Painter, view: &View, scene: &Scene, id: NodeId) {
        let pointer = p.ctx().pointer_hover_pos();
        for (h, pos, _) in self.handle_tips(view, scene, id) {
            let hot = !self.busy() && pointer.is_some_and(|q| q.distance(pos) <= 8.);
            let active = self.bezier.as_ref() == Some(&h);
            let color = if hot {
                TEXT
            } else if active {
                PURPLE
            } else {
                MINT
            };
            p.circle(
                pos,
                if hot || active { 5.5 } else { 4.5 },
                color,
                Stroke::new(1.5, BAR),
            );
            if hot {
                p.ctx().set_cursor_icon(CursorIcon::Grab);
                p.text(
                    pos - vec2(0., 12.),
                    Align2::CENTER_BOTTOM,
                    "Bézier handle",
                    FontId::proportional(13.),
                    TEXT,
                );
            }
        }
    }
}
