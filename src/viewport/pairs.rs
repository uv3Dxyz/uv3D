//! Side-by-side correspondence editor. Each pane has its own camera and
//! projected picking data. Both panes use the ordinary viewport renderer.
use super::*;
use crate::{
    geometry::Mesh,
    modeling::{PairMirrors, PointPairs},
};
use std::sync::Arc;
mod draw;

#[derive(Default)]
pub(super) struct PairView {
    id: Option<NodeId>,
    panes: [Pane; 2],
    driver: usize,
    wheel: Option<usize>,
    editor: draw::Editor,
}

impl Objects {
    fn pair_view(&mut self, id: NodeId) -> &mut PairView {
        let state = self.pairs.get_or_insert_with(Default::default);
        if state.id != Some(id) {
            **state = PairView {
                id: Some(id),
                ..Default::default()
            };
        }
        state
    }

    pub(crate) fn spline_pair_tools(
        &mut self,
        ui: &mut Ui,
        id: NodeId,
        settings: &mut crate::modeling::SplinePairs,
    ) {
        self.pair_view(id).editor.tools(ui, settings);
    }
}
#[derive(Default)]
struct Pane {
    camera: Viewport,
    source: Option<NodeId>,
    center: Vec3,
    radius: f32,
    drag: Option<(usize, pick::Picker)>,
    cache: MeshCache,
    mirrors: PairMirrors,
    error: Option<&'static str>,
}

impl PointPairs {
    pub(crate) fn symmetry_controls(
        &mut self,
        ui: &mut Ui,
        axes: Rect,
        topology_toggle: impl FnOnce(&mut Ui, &mut bool),
    ) {
        axis_buttons(
            ui,
            axes,
            "Pair symmetry",
            &mut self.symmetry,
            [false; 3],
            |name| format!("Mirror new picks across local {name} = 0"),
        );
        if !self.symmetry.contains(&true) {
            self.topology = false;
        }
        topology_toggle(ui, &mut self.topology);
        if self.topology && !self.symmetry.contains(&true) {
            self.symmetry[0] = true;
        }
    }
}

pub(super) fn show(
    ui: &mut Ui,
    head: Rect,
    body: Rect,
    graph: &mut Graph,
    id: NodeId,
    objects: &mut Objects,
) {
    if body.width() < 4. || body.height() < 4. {
        return;
    }
    let node = graph.get(id).unwrap();
    let scenes = graph.models.preview(|| graph.pair_scenes(node));
    let drawing = graph.surface_splines(node);
    let surfaces = drawing.then(|| graph.models.draw_surfaces(id, &scenes));
    let sampled = match &node.kind {
        Kind::SplinesToPointPairs(s) if !drawing => Some(s.sample(&scenes[0], &scenes[1])),
        _ => None,
    };
    let state = objects.pair_view(id);
    let r = ui.interact(body, Id::unique("orbit"), Sense::click_and_drag());
    let pointer = r.interact_pointer_pos().or_else(|| r.hover_pos());
    let node = graph.get_mut(id).unwrap();
    let mut head = camera_toggle(ui, head, &mut node.sync_cameras);
    if let Kind::SelectPointPairs(data) = &mut node.kind
        && head.width() >= 230.
    {
        let axes = Rect::from_min_size(head.left_center() + vec2(4., -11.), vec2(108., 22.));
        let topo = axes.translate(vec2(118., 0.));
        data.symmetry_controls(ui, axes, |ui, value| {
            ui.place(topo, Checkbox::new(value, "Topology"))
                .on_hover_text(
                    "Match polygon connections across the selected axes. Defaults to X.",
                );
        });
        head.min.x = topo.right();
    }
    let rects = [
        Rect::from_min_max(body.min, body.center_bottom()),
        Rect::from_min_max(body.center_top(), body.max),
    ];
    let active = if r.dragged_by(PointerButton::Middle) {
        ui.input(|i| i.pointer.press_origin())
    } else {
        pointer.filter(|_| r.hovered() && !r.dragged())
    }
    .map(|pos| usize::from(pos.x >= body.center().x));
    let frame = active.is_some()
        && !r.dragged()
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|i| i.key_pressed(Key::F));
    // Smoothed wheel events last several frames. Stop that gesture on F
    // or when the pointer leaves its pane, before it can move the other view.
    if frame || r.dragged() {
        state.wheel = None;
    } else if ui.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, Event::MouseWheel { .. }))
    }) {
        state.wheel = active;
    } else if active != state.wheel {
        state.wheel = None;
    }
    let meshes: [Arc<Mesh>; 2] = std::array::from_fn(|side| {
        let pane = &mut state.panes[side];
        let scene = &scenes[side];
        let mesh = surfaces
            .as_ref()
            .and_then(|s| s[side].as_ref().ok())
            .map_or_else(
                || pane.cache.update(scene, None),
                |surface| surface.mesh.clone(),
            );
        if pane.source != node.inputs[side]
            || (pane.radius == 0. && !mesh.vertices.is_empty())
            || (frame && (node.sync_cameras || active == Some(side)))
        {
            pane.source = node.inputs[side];
            pane.frame(scene, &mesh, rects[side]);
        }
        mesh
    });
    // Update both cameras before projecting either pane, so the left view
    // and its hit tests never lag a gesture that began on the right.
    let scroll = state
        .wheel
        .map_or(0., |_| ui.input(|i| i.smooth_scroll_delta().y));
    if let Some(side) = active
        && (frame || r.dragged_by(PointerButton::Middle) || scroll != 0.)
    {
        state.driver = side;
        if !frame {
            state.panes[side].navigate(ui, &r, rects[side], scroll);
        }
    }
    if node.sync_cameras {
        let [left, right] = &mut state.panes;
        if state.driver == 0 {
            right.follow(left);
        } else {
            left.follow(right);
        }
    }
    let mut views = Vec::with_capacity(2);
    for (side, mesh) in meshes.into_iter().enumerate() {
        let pane = &mut state.panes[side];
        let scene = &scenes[side];
        let rect = rects[side];
        let p = ui.painter().with_clip_rect(rect);
        let camera = &pane.camera;
        let view = camera.view(rect);
        renderer::paint_view(
            &p,
            rect,
            scene,
            mesh.clone(),
            renderer::Display {
                view_proj: view.vp,
                eye: camera.axes().2,
                grid: false,
                xray: false,
                wire: false,
                selected: &[],
                edit: None,
                domain: None,
            },
            Some(side),
        );
        if let Kind::SelectPointPairs(data) = &mut node.kind {
            pane.edit(&r, side, data, &view, scene, &mesh);
        }
        views.push((view, mesh));
    }
    if let Some(surfaces) = surfaces {
        let views = [views[0].0, views[1].0];
        let before = if r.drag_started_by(PointerButton::Primary)
            && let Kind::SplinesToPointPairs(s) = &graph.get(id).unwrap().kind
        {
            Some(graph.models.surface_drawing(id, &scenes, s))
        } else {
            None
        };
        let Kind::SplinesToPointPairs(s) = &mut graph.get_mut(id).unwrap().kind else {
            unreachable!()
        };
        state
            .editor
            .edit(ui, &r, &views, &surfaces, s, before.as_deref());
        let Kind::SplinesToPointPairs(s) = &graph.get(id).unwrap().kind else {
            unreachable!()
        };
        let paths = graph.models.surface_drawing(id, &scenes, s);
        state.editor.overlay(ui, head, &views, &surfaces, s, &paths);
        ui.painter()
            .vline(body.center().x, body.y_range(), Stroke::new(1., LINE));
        return;
    }

    // Both overlays see the final pair list even when the right pane removed
    // a point. Highlight both members of the hovered pair for dense sets.
    let mut active = None;
    let mut overlays = Vec::with_capacity(2);
    for (side, (view, mesh)) in views.into_iter().enumerate() {
        let positions: Vec<_> = match (&node.kind, &sampled) {
            (Kind::SelectPointPairs(data), _) => screens(data, side, &view, &scenes[side], &mesh),
            (_, Some(Ok(points))) => points
                .iter()
                .map(|pair| Some(view.screen(pair[side])))
                .collect(),
            _ => Vec::new(),
        };
        if let Some(pos) = pointer.filter(|&pos| view.rect.contains(pos)) {
            active = near(&positions, pos);
        }
        overlays.push((view.rect, mesh.vertices.is_empty(), positions));
    }
    for (side, (rect, empty, positions)) in overlays.into_iter().enumerate() {
        let p = ui.painter().with_clip_rect(rect);
        let count = positions.len();
        let stale = positions.iter().any(Option::is_none);
        let stride = count.div_ceil(500).max(1);
        for (i, pos) in positions.into_iter().enumerate() {
            let Some(pos) = pos.filter(|p| rect.contains(*p)) else {
                continue;
            };
            let hot = active == Some(i);
            if !hot && i % stride != 0 {
                continue;
            }
            let tint = [MINT, PURPLE, BLUE, PINK, Color32::GOLD][i % 5];
            let radius = if hot {
                6.
            } else if count > 48 {
                2.5
            } else {
                4.
            };
            p.circle(pos, radius, tint, Stroke::new(1.5, Color32::BLACK));
            if hot || count <= 48 {
                let label = pos + vec2(8., -6.);
                for (offset, color) in
                    [(vec2(1., 1.), Color32::BLACK), (Vec2::ZERO, Color32::WHITE)]
                {
                    p.text(
                        label + offset,
                        Align2::LEFT_CENTER,
                        i + 1,
                        FontId::proportional(13.),
                        color,
                    );
                }
            }
        }
        let title = if side == 0 { "Floating" } else { "Fixed" };
        let text = format!("{title}   ·   {count}");
        let top = rect.left_top() + vec2(12., 12.);
        p.rect_filled(
            Rect::from_min_size(top, vec2(138., 24.)),
            4.,
            Color32::from_black_alpha(170),
        );
        p.text(
            top + vec2(8., 12.),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(14.),
            TEXT,
        );
        if !empty
            && let Some(message) = state.panes[side]
                .error
                .or_else(|| stale.then_some("Mesh changed · Re-pick landmarks"))
        {
            p.text(
                rect.center_bottom() - vec2(0., 18.),
                Align2::CENTER_CENTER,
                message,
                FontId::proportional(13.),
                PINK,
            );
        }
        if empty {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if sampled.is_some() {
                    "Connect splines"
                } else {
                    "Connect a mesh"
                },
                FontId::proportional(14.),
                MUTED,
            );
        }
    }
    ui.painter()
        .vline(body.center().x, body.y_range(), Stroke::new(1., LINE));
    if head.width() > 360. {
        right(
            ui.painter(),
            head.right_center() - vec2(12., 0.),
            if sampled.is_some() {
                "Spline samples   ·   F to frame"
            } else {
                "Click to add   ·   Drag to move   ·   Ctrl-click to remove"
            },
            13.,
            MUTED,
        );
    }
}

fn camera_toggle(ui: &mut Ui, mut head: Rect, sync: &mut bool) -> Rect {
    // Keep the switch available in the full-screen viewport as well.
    let start = if head.width() < 580. { 40. } else { 135. };
    let rect = Rect::from_min_size(head.left_center() + vec2(start, -13.), vec2(136., 26.));
    if rect.right() <= head.right() {
        ui.place(rect, Checkbox::new(sync, "Sync Cameras"))
            .on_hover_text("Link orbit, pan, zoom and framing from either pane. Each mesh keeps its own center and scale.");
        head.min.x = rect.right();
    }
    head
}

fn vertex(scene: &Scene, mesh: &Mesh, i: u32) -> Option<Vec3> {
    let v = mesh.vertices.get(i as usize)?;
    Some(
        scene.parts[v.part as usize]
            .model
            .transform_point3(v.position.into()),
    )
}

fn screens(
    data: &PointPairs,
    side: usize,
    view: &View,
    scene: &Scene,
    mesh: &Mesh,
) -> Vec<Option<Pos2>> {
    data.points[side]
        .iter()
        .map(|a| {
            if !a.matches(mesh) {
                return None;
            }
            a.position(|i| vertex(scene, mesh, i))
                .map(|p| view.screen(p))
        })
        .collect()
}

fn near(positions: &[Option<Pos2>], pos: Pos2) -> Option<usize> {
    positions
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|p| (i, p.distance_sq(pos))))
        .filter(|&(_, d)| d <= 81.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl Pane {
    fn navigate(&mut self, ui: &Ui, r: &Response, rect: Rect, scroll: f32) {
        let camera = &mut self.camera;
        if scroll != 0. {
            camera.distance = (camera.distance * (-scroll * 0.0025).exp()).clamp(0.00001, 1e9);
        } else {
            let d = r.drag_delta();
            if ui.input(|i| i.modifiers.shift) {
                let v = camera.view(rect);
                camera.target += (v.up * d.y - v.right * d.x) * v.scale;
            } else {
                camera.yaw -= d.x * 0.008;
                camera.pitch = (camera.pitch + d.y * 0.008).clamp(-FRAC_PI_2, FRAC_PI_2);
            }
        }
    }

    fn follow(&mut self, source: &Pane) {
        if self.radius == 0. || source.radius == 0. {
            return;
        }
        // Express pan and zoom relative to the bounds used by F. Model
        // coordinates may differ by both a translation and a unit scale.
        let ratio = self.radius / source.radius;
        self.camera.yaw = source.camera.yaw;
        self.camera.pitch = source.camera.pitch;
        self.camera.target = self.center + (source.camera.target - source.center) * ratio;
        self.camera.distance = source.camera.distance * ratio;
    }

    fn frame(&mut self, scene: &Scene, mesh: &Mesh, rect: Rect) {
        self.drag = None;
        self.error = None;
        self.mirrors = PairMirrors::default();
        self.camera = Viewport {
            ortho: true,
            ..Default::default()
        };
        if mesh.vertices.is_empty() {
            self.radius = 0.;
            return;
        }
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for i in 0..mesh.vertices.len() {
            let p = vertex(scene, mesh, i as u32).unwrap();
            min = min.min(p);
            max = max.max(p);
        }
        self.center = min.midpoint(max);
        self.camera.target = self.center;
        self.radius = (0.5 * min.distance(max)).max(1e-4);
        self.camera.distance =
            1.08 * self.radius / ((Viewport::FOV * 0.5).tan() * rect.aspect_ratio().min(1.));
    }

    fn edit(
        &mut self,
        r: &Response,
        side: usize,
        data: &mut PointPairs,
        view: &View,
        scene: &Scene,
        mesh: &Arc<Mesh>,
    ) {
        let primary = PointerButton::Primary;
        if r.ctx.input(|i| i.pointer.any_pressed()) {
            self.error = None;
        }
        if !r.dragged_by(primary) {
            self.drag = None;
        }
        let Some(pos) = r.interact_pointer_pos() else {
            return;
        };
        let pick = || pick::Picker::new(view, scene, mesh.clone());
        let index = |p| near(&screens(data, side, view, scene, mesh), p);
        if r.drag_started_by(primary)
            && let Some(start) = r.ctx.input(|i| i.pointer.press_origin())
            && view.rect.contains(start)
            && let Some(i) = index(start)
        {
            self.drag = Some((i, pick()));
        }
        if !view.rect.contains(pos) {
            return;
        }
        if r.clicked_by(primary) {
            let existing = index(pos);
            if r.ctx.input(|i| i.modifiers.command || i.modifiers.ctrl) {
                if let Some(i) = existing {
                    data.remove(i);
                }
            } else if existing.is_none()
                && let Some(a) = pick().pair_anchor(pos)
            {
                self.error = self
                    .mirrors
                    .edit(data, side, None, a, (scene, mesh, self.cache.base()))
                    .err();
            }
        } else if let Some((i, picker)) = &self.drag
            && let Some(a) = picker.pair_anchor(pos)
        {
            self.error = self
                .mirrors
                .edit(data, side, Some(*i), a, (scene, mesh, self.cache.base()))
                .err();
        }
    }
}
