use super::{Objects, operation::Tool, pick::View, selection::ViewportTool};
use crate::{
    geometry::splines::SplineType,
    graph::{Graph, NodeId, Scene},
    ui::{BAR, MINT, PURPLE, TEXT},
};
use eframe::egui::*;
use std::sync::Arc;

pub(super) fn available(scene: &Scene, id: NodeId) -> bool {
    scene.parts.iter().any(|part| {
        part.owner == id
            && part
                .spline
                .as_ref()
                .is_some_and(|s| s.kind == SplineType::Nurbs)
    })
}

struct Marker {
    part: usize,
    parameter: f32,
    position: Pos2,
    depth: f32,
    exposed: bool,
    insert: bool,
}

fn nearest(markers: &[Marker], pos: Pos2) -> Option<&Marker> {
    markers
        .iter()
        .filter(|m| m.position.distance_sq(pos) <= 11. * 11.)
        .min_by(|a, b| {
            a.position
                .distance_sq(pos)
                .total_cmp(&b.position.distance_sq(pos))
                .then_with(|| a.depth.total_cmp(&b.depth))
        })
}

impl Objects {
    pub fn toggle_expose(&mut self) {
        self.selection.active = if self.selection.active == ViewportTool::Expose {
            ViewportTool::Box
        } else {
            ViewportTool::Expose
        };
    }

    fn knot_markers(
        &self,
        view: &View,
        scene: &Scene,
        id: NodeId,
        pointer: Option<Pos2>,
    ) -> Vec<Marker> {
        let mut markers = Vec::new();
        let mut candidate = None;
        let mut best = (10. * 10., f32::INFINITY);
        let Some(edit) = self.editing.get(&id) else {
            return markers;
        };
        for (i, part) in scene.parts.iter().enumerate() {
            let Some(s) = &part.spline else { continue };
            if part.owner != id
                || s.kind != SplineType::Nurbs
                || edit
                    .hidden
                    .get(&part.key)
                    .is_some_and(|m| m.vertices.contains(&true))
            {
                continue;
            }
            let path = part.spline_path().unwrap();
            let spans = s.spans();
            for span in 0..spans + usize::from(!s.cyclic) {
                if part
                    .branch
                    .is_some_and(|link| span == if link.end { spans } else { 0 })
                {
                    continue;
                }
                let world = path[span * s.resolution as usize];
                let clip = view.vp * world.extend(1.);
                let position = view.screen(world);
                if clip.w > 0. && (0.0..=clip.w).contains(&clip.z) && view.rect.contains(position) {
                    markers.push(Marker {
                        part: i,
                        parameter: s.parameter(span),
                        position,
                        depth: clip.z / clip.w,
                        exposed: s.knot_control(span).is_some(),
                        insert: false,
                    });
                }
            }
            let Some(pos) = pointer else { continue };
            let steps = s.resolution as usize;
            for (j, edge) in path.windows(2).enumerate() {
                let a = view.vp * edge[0].extend(1.);
                let b = view.vp * edge[1].extend(1.);
                if a.w <= 0. || b.w <= 0. {
                    continue;
                }
                let start = view.screen(edge[0]);
                let line = view.screen(edge[1]) - start;
                let t = ((pos - start).dot(line) / line.length_sq().max(1e-10)).clamp(0., 1.);
                let position = start + t * line;
                let depth = (1. - t) * a.z / a.w + t * b.z / b.w;
                let score = (position.distance_sq(pos), depth);
                if score >= best || !(0. ..=1.).contains(&depth) {
                    continue;
                }
                // Undo the perspective divide before mapping this sample back to its knot interval.
                let fraction = t * a.w / ((1. - t) * b.w + t * a.w);
                let span = j / steps;
                let u = (j % steps) as f32 + fraction;
                let lo = s.parameter(span);
                let hi = s.parameter(span + 1);
                let parameter = lo + (hi - lo) * (u / steps as f32);
                if parameter <= lo || parameter >= hi {
                    continue;
                }
                best = score;
                candidate = Some(Marker {
                    part: i,
                    parameter,
                    position,
                    depth,
                    exposed: false,
                    insert: true,
                });
            }
        }
        if let Some(m) = candidate
            && !markers
                .iter()
                .any(|k| k.part == m.part && k.position.distance(m.position) < 7.)
        {
            markers.push(m);
        }
        markers
    }

    pub(super) fn draw_knots(&self, p: &Painter, view: &View, scene: &Scene, id: NodeId) {
        let markers = self.knot_markers(view, scene, id, p.ctx().pointer_hover_pos());
        let hovered = p
            .ctx()
            .pointer_hover_pos()
            .and_then(|pos| nearest(&markers, pos));
        for m in &markers {
            let hot = hovered.is_some_and(|hit| std::ptr::eq(hit, m));
            let r = if hot { 9. } else { 6. };
            let points =
                [vec2(0., -r), vec2(r, 0.), vec2(0., r), vec2(-r, 0.)].map(|d| m.position + d);
            let color = if hot {
                TEXT
            } else if m.exposed {
                PURPLE
            } else {
                MINT
            };
            p.add(Shape::convex_polygon(
                points.to_vec(),
                BAR,
                Stroke::new(2., color),
            ));
            if m.exposed {
                p.circle_filled(m.position, 2.5, color);
            }
            if hot {
                p.ctx().set_cursor_icon(CursorIcon::PointingHand);
                let hint = if m.insert {
                    "Insert corner"
                } else if m.exposed {
                    "Select control"
                } else {
                    "Expose corner"
                };
                p.text(
                    m.position - vec2(0., 14.),
                    Align2::CENTER_BOTTOM,
                    hint,
                    FontId::proportional(13.),
                    TEXT,
                );
            }
        }
    }

    pub(super) fn pick_knot(
        &mut self,
        ctx: &Context,
        view: &View,
        scene: &mut Scene,
        graph: &mut Graph,
        selected: &[NodeId],
        pos: Pos2,
    ) {
        let Some(&id) = selected.last() else { return };
        let markers = self.knot_markers(view, scene, id, Some(pos));
        let Some(hit) = nearest(&markers, pos) else {
            return;
        };
        let key = &scene.parts[hit.part].key;
        match graph.expose_knot(key, hit.parameter) {
            Ok(point) => {
                // Insertion changes the topology key. Select on the rebuilt
                // scene so the next transform gets exactly the corner mask.
                *scene = graph.interaction_scene(Some(id), selected.iter().copied(), &[]);
                let key = scene.parts[hit.part].key.clone();
                let edit = Arc::make_mut(self.editing.get_mut(&id).unwrap());
                edit.click((key, point), false);
                self.selection.active = ViewportTool::Gizmo(Tool::Move);
            }
            Err(message) => self.edit_warning = Some((message, ctx.input(|i| i.time) + 3.)),
        }
        ctx.request_repaint();
    }
}
