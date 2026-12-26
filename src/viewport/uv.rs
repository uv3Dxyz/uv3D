//! Editing is confined to the active UV node. A drag updates a temporary
//! atlas and the checker together, then commits one graph edit on release.
use super::*;
use crate::keymap::Action as Shortcut;
use crate::{
    geometry::Mesh,
    modeling::uv::{Atlas, Uv},
    properties::section,
};
use std::sync::Arc;
mod canvas;

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Island,
    Face,
    Vertex,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Tool {
    #[default]
    Move,
    Rotate,
    Scale,
}

enum Drag {
    Box(Pos2),
    Transform {
        start: Pos2,
        pivot: Vec2,
        points: Vec<[f32; 2]>,
    },
}

#[derive(Default)]
pub(super) struct Editor {
    node: Option<NodeId>,
    atlas: Arc<Atlas>,
    islands: Vec<usize>,
    edges: Vec<Wire>,
    tiles: Vec<(u32, u32)>,
    selected: Vec<bool>,
    faces: Vec<bool>,
    mode: Mode,
    tool: Tool,
    drag: Option<Drag>,
    center: Vec2,
    zoom: f32,
    camera: Viewport,
    frame: bool,
    split: f32,
    solo: bool,
    margin: f32,
    cache: MeshCache,
    checker: Option<Arc<Mesh>>,
    source: std::sync::Weak<Mesh>,
}

struct Wire {
    points: [usize; 2],
    faces: [usize; 2],
}

fn wires(atlas: &Atlas) -> Vec<Wire> {
    let mut ids = ahash::AHashMap::default();
    let mut edges = Vec::<Wire>::new();
    for (i, f) in atlas.faces.iter().enumerate() {
        let mut last = *f.last().unwrap() as usize;
        for &v in f {
            let j = v as usize;
            let points = [last.min(j), last.max(j)];
            let index = *ids.entry(points).or_insert_with(|| {
                edges.push(Wire {
                    points,
                    faces: [i, i],
                });
                edges.len() - 1
            });
            edges[index].faces[1] = i;
            last = j;
        }
    }
    edges
}

impl Objects {
    pub(crate) fn prepare_texture_preview(&mut self) {
        self.preview_output = None;
        if let Some(editor) = &mut self.uv {
            editor.solo = false;
            editor.frame = true;
        }
    }

    fn uv_editor(&mut self, id: NodeId, atlas: &Arc<Atlas>) -> &mut Editor {
        let state = self.uv.get_or_insert_with(Default::default);
        let fresh = state.node != Some(id);
        if fresh {
            **state = Editor {
                node: Some(id),
                frame: true,
                split: 0.42,
                margin: 0.012,
                ..Default::default()
            };
        }
        if fresh || !Arc::ptr_eq(atlas, &state.atlas) {
            let changed = fresh
                || state.atlas.faces != atlas.faces
                || state.selected.len() != atlas.points.len();
            state.drag = None;
            state.checker = None;
            state.atlas = atlas.clone();
            let mut tiles = std::collections::BTreeSet::from([(0, 0)]);
            for &[u, v] in &atlas.points {
                if (0.0..=10.).contains(&u) && (0.0..=100.).contains(&v) {
                    // A point on a tile's upper edge belongs to that tile.
                    tiles.insert((
                        (u.ceil() as u32).saturating_sub(1),
                        (v.ceil() as u32).saturating_sub(1),
                    ));
                }
            }
            state.tiles = tiles.into_iter().collect();
            if changed {
                state.selected = vec![false; atlas.points.len()];
                state.edges = wires(atlas);
                state.islands = atlas.islands();
                if state.mode == Mode::Face && state.faces.len() == atlas.faces.len() {
                    state.faces_to_points();
                } else {
                    state.faces = vec![false; atlas.faces.len()];
                    state.fit(false);
                }
            }
        }
        state
    }

    pub(crate) fn uv_tools(
        &mut self,
        ui: &mut Ui,
        id: NodeId,
        s: &mut Uv,
        atlas: &Arc<Atlas>,
        scene: &Scene,
    ) {
        let state = self.uv_editor(id, atlas);
        section(ui, "UV selection", |ui| {
            Frame::NONE.inner_margin(Margin::symmetric(16,6)).show(ui,|ui|{
                ui.horizontal_wrapped(|ui|{
                    if ui.button("Select all").clicked() {state.all(true);}
                    if ui.button("Clear").clicked() {state.all(false);}
                    if ui.button("Frame").clicked() {state.fit(true);}
                });
                let pivot=state.pivot();
                ui.add_enabled_ui(pivot.is_some(),|ui| {
                    let center=pivot.unwrap_or_default();
                    let mut to=center;
                    ui.horizontal_wrapped(|ui| {
                        ui.add(DragValue::new(&mut to.x).speed(0.001).prefix("U ").fixed_decimals(4));
                        ui.add(DragValue::new(&mut to.y).speed(0.001).prefix("V ").fixed_decimals(4));
                    });
                    if center!=to {
                        state.modify(s, |p| p+to-center);
                    }
                    ui.horizontal_wrapped(|ui|{
                        if ui.button("Flip U").clicked(){state.modify(s,|p| vec2(2.*center.x-p.x,p.y));}
                        if ui.button("Flip V").clicked(){state.modify(s,|p| vec2(p.x,2.*center.y-p.y));}
                        if ui.button("Rotate 90°").clicked(){state.modify(s,|p| center+(p-center).rot90());}
                    });
                    ui.horizontal_wrapped(|ui|{
                        let detach = ui.add_enabled(state.mode==Mode::Face,Button::new("Detach faces"));
                        if detach.on_hover_text("Split UVs along the selected face boundary").clicked(){
                            let mut next=atlas.clone();
                            Arc::make_mut(&mut next).detach(&state.faces);
                            s.edits=Some(next);
                        }
                        let weld=ui.button("Weld").on_hover_text("Join selected UVs at shared mesh vertices").clicked();
                        let relax=ui.button("Relax").on_hover_text("Redistribute interior UVs while keeping the border fixed").clicked();
                        if weld || relax {
                            let mesh=state.cache.update(scene,None);
                            let mut next=atlas.clone();
                            if weld {
                                Arc::make_mut(&mut next).weld(&mesh,&state.selected);
                            } else {
                                Arc::make_mut(&mut next).relax(&mesh,&state.selected);
                            }
                            s.edits=Some(next);
                        }
                    });
                });
                ui.weak("Shift-click to toggle. Drag empty space to box select. Use G, R or S to switch tools, then drag.");
            });
        });
        section(ui, "Layout", |ui| {
            if state.tiles.len() > 1 {
                Frame::NONE
                    .inner_margin(Margin::symmetric(16, 3))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak("Frame tile");
                            for &(u, v) in &state.tiles {
                                if ui.button((1001 + u + 10 * v).to_string()).clicked() {
                                    state.center = vec2(u as f32 + 0.5, v as f32 + 0.5);
                                    state.zoom = 1.;
                                }
                            }
                        });
                    });
            }
            Frame::NONE.inner_margin(Margin::symmetric(16,5)).show(ui,|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.add(DragValue::new(&mut state.margin).speed(0.001).range(0.0..=0.1).prefix("Margin ").fixed_decimals(3));
                    if ui.button("Pack islands").clicked(){
                        let mut next=atlas.clone();
                        Arc::make_mut(&mut next).pack(state.margin);
                        s.edits=Some(next);
                        state.center=Vec2::splat(0.5);
                        state.zoom=1.;
                    }
                });
                ui.weak("Pack fits all islands into the unit tile. Middle-drag to pan and scroll to zoom.");
            });
        });
    }
}

impl Editor {
    fn points(&self) -> &[[f32; 2]] {
        if let Some(Drag::Transform { points, .. }) = &self.drag {
            points
        } else {
            &self.atlas.points
        }
    }
    fn fit(&mut self, selection: bool) {
        let only = selection && self.selected.contains(&true);
        let mut r = if only {
            Rect::NOTHING
        } else {
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))
        };
        for (i, p) in self.points().iter().enumerate() {
            if !only || self.selected[i] {
                r.extend_with(pos2(p[0], p[1]));
            }
        }
        self.center = r.center().to_vec2();
        self.zoom = 1. / r.size().max_elem().max(0.02);
    }
    fn all(&mut self, value: bool) {
        self.selected.fill(value);
        self.faces.fill(value);
        self.checker = None;
    }
    fn choose_mode(&mut self, mode: Mode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        if mode == Mode::Island {
            let mut active = vec![false; self.selected.len()];
            for (&root, &yes) in self.islands.iter().zip(&self.selected) {
                active[root] |= yes;
            }
            for (&root, yes) in self.islands.iter().zip(&mut self.selected) {
                *yes = active[root];
            }
        }
        if mode == Mode::Face {
            for (f, on) in self.atlas.faces.iter().zip(&mut self.faces) {
                *on = f.iter().all(|&i| self.selected[i as usize]);
            }
            self.faces_to_points();
        }
        self.checker = None;
    }
    fn faces_to_points(&mut self) {
        self.selected.fill(false);
        for (&yes, ring) in self.faces.iter().zip(&self.atlas.faces) {
            if yes {
                for &v in ring {
                    self.selected[v as usize] = true;
                }
            }
        }
    }
    fn pick(&mut self, hit: Option<usize>, shift: bool, drag: bool) {
        let flags = if self.mode == Mode::Face {
            &self.faces
        } else {
            &self.selected
        };
        let on = hit.is_some_and(|i| flags[i]);
        if drag && on {
            return;
        }
        if !shift {
            self.all(false);
        }
        let Some(i) = hit else {
            return;
        };
        let value = !shift || !on;
        match self.mode {
            Mode::Vertex => self.selected[i] = value,
            Mode::Island => {
                for (&root, yes) in self.islands.iter().zip(&mut self.selected) {
                    if root == self.islands[i] {
                        *yes = value;
                    }
                }
            }
            Mode::Face => {
                self.faces[i] = value;
                self.faces_to_points();
            }
        }
        self.checker = None;
    }
    fn pivot(&self) -> Option<Vec2> {
        let mut rect = Rect::NOTHING;
        for (&p, &on) in self.points().iter().zip(&self.selected) {
            if on {
                rect.extend_with(p.into());
            }
        }
        rect.is_finite().then(|| rect.center().to_vec2())
    }
    fn modify(&self, s: &mut Uv, change: impl Fn(Vec2) -> Vec2) {
        let mut next = self.atlas.clone();
        for (p, &on) in Arc::make_mut(&mut next)
            .points
            .iter_mut()
            .zip(&self.selected)
        {
            if on {
                *p = change((*p).into()).into();
            }
        }
        if next.points.iter().flatten().all(|v| v.is_finite()) {
            s.edits = Some(next);
        }
    }
    fn header(&mut self, ui: &mut Ui, area: Rect) {
        let wide = area.width() > 685.;
        let head = header(ui, area, Icon::Grid, if wide { "UV Editor" } else { "" });
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    head.min + vec2(if wide { 126. } else { 44. }, 0.),
                    head.max,
                ))
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 3.;
        let modes = [
            (Mode::Island, "Island"),
            (Mode::Face, "Face"),
            (Mode::Vertex, "Vertex"),
        ];
        let tools = [
            (Tool::Move, "Move"),
            (Tool::Rotate, "Rotate"),
            (Tool::Scale, "Scale"),
        ];
        if area.width() < 580. {
            row.menu_button("UV", |ui| {
                for (mode, label) in modes {
                    if ui.selectable_label(self.mode == mode, label).clicked() {
                        self.choose_mode(mode);
                        ui.close();
                    }
                }
                ui.separator();
                for (tool, name) in tools {
                    if ui.selectable_value(&mut self.tool, tool, name).clicked() {
                        ui.close();
                    }
                }
            });
            if row.button("Fit").clicked() {
                self.fit(true);
            }
            row.toggle_value(&mut self.solo, "UV only");
            return;
        }
        for (mode, label) in modes {
            if row.selectable_label(self.mode == mode, label).clicked() {
                self.choose_mode(mode);
            }
        }
        row.separator();
        for (tool, name) in tools {
            row.selectable_value(&mut self.tool, tool, name);
        }
        row.separator();
        if row
            .button("Fit")
            .on_hover_text(Shortcut::UvFrame.tooltip(ui.ctx(), "Frame selection or all UVs"))
            .clicked()
        {
            self.fit(true);
        }
        row.toggle_value(&mut self.solo, "UV only");
    }

    fn preview(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        scene: &Scene,
        viewport: &mut Viewport,
        time: crate::timeline::ShaderTime,
    ) {
        let r = ui.interact(rect, Id::unique("uv-3d"), Sense::click_and_drag());
        let mesh = self.cache.update(scene, None);
        if self.frame
            || (crate::keymap::search::hovered(&r)
                && !ui.ctx().egui_wants_keyboard_input()
                && Shortcut::UvFrame.take(ui.ctx()))
        {
            let world = |v: &crate::geometry::Vertex| {
                scene.parts[v.part as usize]
                    .model
                    .transform_point3(v.position.into())
            };
            let min = mesh
                .vertices
                .iter()
                .map(world)
                .fold(Vec3::splat(f32::INFINITY), Vec3::min);
            let max = mesh
                .vertices
                .iter()
                .map(world)
                .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
            let extent = max - min;
            if self.frame && extent.y > extent.z * 1.6 {
                self.camera.pitch = FRAC_PI_2 - 0.1;
                self.camera.yaw = 0.;
            }
            self.camera.target = min.midpoint(max);
            let (right, up, back) = self.camera.axes();
            let distance = mesh
                .vertices
                .iter()
                .map(|v| {
                    let d = world(v) - self.camera.target;
                    let span = d
                        .dot(up)
                        .abs()
                        .max(d.dot(right).abs() / rect.aspect_ratio());
                    d.dot(back) + 1.15 * span / (Viewport::FOV * 0.5).tan()
                })
                .fold(0., f32::max);
            self.camera.distance = distance.clamp(0.001, 1e7);
            self.frame = false;
        }
        if r.hovered() {
            self.camera.distance = (self.camera.distance
                * (-ui.input(|i| i.smooth_scroll_delta().y) * 0.0025).exp())
            .clamp(0.001, 1e7);
        }
        if r.dragged_by(PointerButton::Middle) || r.dragged_by(PointerButton::Primary) {
            let delta = r.drag_delta();
            if ui.input(|i| i.modifiers.shift) {
                let v = self.camera.view(rect);
                let scale = v.scale_at(self.camera.target);
                self.camera.target += (v.up * delta.y - v.right * delta.x) * scale;
            } else {
                self.camera.yaw -= delta.x * 0.008;
                self.camera.pitch =
                    (self.camera.pitch + delta.y * 0.008).clamp(-FRAC_PI_2, FRAC_PI_2);
            }
        }
        let view = self.camera.view(rect);
        if r.clicked()
            && let Some(p) = r.interact_pointer_pos()
        {
            let hit = pick::Picker::new(&view, scene, mesh.clone())
                .surface_face(p)
                .map(|i| {
                    let face = &self.atlas.faces[i];
                    match self.mode {
                        Mode::Face => i,
                        Mode::Island => face[0] as usize,
                        Mode::Vertex => {
                            let distance = |v: u32| {
                                let vertex = mesh.vertices[v as usize];
                                let world = scene.parts[vertex.part as usize]
                                    .model
                                    .transform_point3(vertex.position.into());
                                view.screen(world).distance_sq(p)
                            };
                            let corner = mesh
                                .faces
                                .get(i)
                                .iter()
                                .enumerate()
                                .min_by(|a, b| distance(*a.1).total_cmp(&distance(*b.1)))
                                .unwrap()
                                .0;
                            face[corner] as usize
                        }
                    }
                });
            self.pick(hit, ui.input(|i| i.modifiers.shift), false);
        }
        if self.source.as_ptr() != Arc::as_ptr(&mesh) || self.checker.is_none() {
            self.source = Arc::downgrade(&mesh);
            self.checker = Some(Arc::new(self.checker_mesh(&mesh)));
        }
        let painter = ui.painter().with_clip_rect(rect);
        let texture = viewport
            .texture_enabled()
            .then(|| viewport.texture.current())
            .flatten();
        let textured = texture.is_some();
        let trace = viewport.workbench.engine == renderer::workbench::Engine::Cycles;
        let (rendered, status) = if trace {
            self.camera.workbench = viewport.workbench;
            self.camera.draw_cycles(
                &painter,
                rect,
                scene,
                self.checker.clone().unwrap(),
                crate::material::native::CyclesChannels {
                    time,
                    uv: true,
                    ..Default::default()
                },
            )
        } else {
            self.camera.cycles = Default::default();
            (false, String::new())
        };
        if !rendered {
            renderer::paint_live(
                &painter,
                rect,
                scene,
                self.checker.clone().unwrap(),
                renderer::Display {
                    workbench: viewport.workbench,
                    view_proj: view.vp,
                    eye: self.camera.eye(),
                    grid: false,
                    xray: false,
                    wire: false,
                    selected: &[],
                    edit: None,
                    domain: None,
                },
                None,
                renderer::Shading {
                    texture,
                    ..Default::default()
                },
            );
        }
        if trace {
            super::cycles::status(&painter, rect, status);
        }
        let tag = Rect::from_min_size(rect.min + vec2(12., 12.), vec2(115., 25.));
        let button =
            hit(ui, tag, "UV Workbench").on_hover_text("Viewport shading and image texture");
        painter.rect_filled(
            tag,
            5.,
            if button.hovered() {
                HOVER
            } else {
                Color32::from_black_alpha(160)
            },
        );
        painter.text(
            tag.center() - vec2(7., 0.),
            Align2::CENTER_CENTER,
            if trace {
                "3D Cycles"
            } else if textured {
                "3D texture"
            } else {
                "3D checker"
            },
            FontId::proportional(13.),
            TEXT,
        );
        Icon::Down.draw(&painter, tag.right_center() - vec2(13., 0.), 14., LABEL);
        Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                viewport.workbench.panel(
                    ui,
                    false,
                    false,
                    &mut viewport.texture,
                    &mut self.camera.cycles,
                )
            });
        if viewport.texture_enabled()
            && let Some(message) = viewport.texture.status()
        {
            painter.text(
                rect.center_bottom() - vec2(0., 10.),
                Align2::CENTER_BOTTOM,
                message,
                FontId::proportional(13.),
                MINT,
            );
        }
    }

    fn checker_mesh(&self, source: &Mesh) -> Mesh {
        let mut result = Mesh {
            uv_preview: true,
            ..Default::default()
        };
        let mut indices = Vec::with_capacity(source.indices.len());
        let uv = self.points();
        result.vertices.reserve(source.faces.corners.len());
        for (i, ring) in source.faces.iter().enumerate() {
            let offset = result.vertices.len() as u32;
            for (&v, &t) in ring.iter().zip(&self.atlas.faces[i]) {
                let on = if self.mode == Mode::Face {
                    self.faces[i]
                } else {
                    self.selected[t as usize]
                };
                result
                    .vertices
                    .push(source.vertices[v as usize].uv_corner(uv[t as usize], on));
            }
            for v in &source.indices[source.faces.indices(i)] {
                let j = ring.iter().position(|u| u == v).unwrap();
                indices.push(offset + j as u32);
            }
        }
        result.indices = Arc::new(indices);
        result
    }
}

pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    graph: &mut Graph,
    id: NodeId,
    objects: &mut Objects,
    viewport: &mut Viewport,
) {
    let scene = graph.models.preview(|| graph.evaluate_node(id));
    let Some(atlas) = graph.models.atlas(id).filter(|a| !a.faces.is_empty()) else {
        header(ui, area, Icon::Grid, "UV Editor");
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            "Connect a mesh with polygon faces",
            FontId::proportional(15.),
            LABEL,
        );
        return;
    };
    let Kind::Uv(s) = &mut graph.get_mut(id).unwrap().kind else {
        return;
    };
    let state = objects.uv_editor(id, &atlas);
    viewport.texture.frame = false;
    state.header(ui, area);
    let body = Rect::from_min_max(area.min + vec2(0., HEADER_H), area.max);
    if state.solo {
        state.canvas(ui, body, s);
        return;
    }
    let x = body.left() + body.width() * state.split;
    let grip = Rect::from_min_max(pos2(x - 3., body.top()), pos2(x + 3., body.bottom()));
    let response = ui
        .interact(grip, Id::unique("uv-width"), Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if response.dragged() {
        state.split = (state.split + response.drag_delta().x / body.width()).clamp(0.2, 0.7);
    }
    ui.painter().rect_filled(
        grip,
        0.,
        if response.hovered() || response.dragged() {
            PURPLE
        } else {
            BORDER
        },
    );
    state.canvas(ui, Rect::from_min_max(grip.right_top(), body.max), s);
    state.preview(
        ui,
        Rect::from_min_max(body.min, grip.left_bottom()),
        &scene,
        viewport,
        graph.timeline.into(),
    );
}
