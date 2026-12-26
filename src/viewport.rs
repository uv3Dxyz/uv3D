mod adaptive;
mod bezier;
mod camera;
mod controls;
mod cut;
mod cycles;
mod edit_menu;
pub(crate) use edit_menu::Action as EditAction;
mod elements;
pub(crate) use elements::{FieldChanges, MeshCache, ranges};
mod field_display;
mod filters;
mod gizmo;
mod knots;
#[cfg(all(test, windows))]
mod live;
mod mode_pie;
mod model_tool;
mod objects;
mod operation;
mod paint;
mod pairs;
mod pick;
pub(crate) mod proportional;
pub(crate) mod retopo;
mod sculpt;
pub(crate) use sculpt::StrokeMethod;
pub(crate) use sculpt::masking;
mod material_preview;
mod selection;
mod smooth;
mod snap;
mod texture;
mod topology;
mod uv;
mod visibility;
mod workbench;
use crate::keymap::Action as Shortcut;
use eframe::egui::*;
use glam::{Mat4, Vec3};
pub(crate) use material_preview::MaterialPreview;
pub use objects::{Mode, Objects, SavedTools};
pub(crate) use paint::{Brush, BrushKind};
use pick::View;
use std::f32::consts::FRAC_PI_2;

use crate::{
    graph::{Element, Graph, Kind, NodeId, Scene},
    renderer,
    ui::*,
};

fn modal_cancelled(ctx: &Context) -> bool {
    ctx.input(|i| {
        i.key_pressed(Key::Escape)
            || i.pointer.secondary_pressed()
            || i.events.contains(&Event::WindowFocused(false))
    })
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Viewport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) camera_node: Option<NodeId>,
    // Resolved only while drawing a pane. Free navigation stays independent.
    #[serde(skip)]
    lens: Option<crate::graph::Camera>,
    yaw: f32,
    pitch: f32,
    distance: f32,
    target: Vec3,
    ortho: bool,
    grid: bool,
    wire: bool,
    #[serde(default)]
    workbench: renderer::Workbench,
    #[serde(default)]
    texture: texture::Preview,
    #[serde(skip)]
    cycles: cycles::Preview,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            camera_node: None,
            lens: None,
            yaw: 0.22,
            pitch: 0.255,
            distance: 9.4,
            target: Vec3::Z * 0.30,
            ortho: false,
            grid: true,
            wire: false,
            workbench: Default::default(),
            texture: Default::default(),
            cycles: Default::default(),
        }
    }
}

impl Viewport {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.workbench.valid() || !self.texture.valid() {
            return Err("Invalid Workbench viewport settings.");
        }
        if !self.target.is_finite()
            || !self.pitch.is_finite()
            || !self.yaw.is_finite()
            || !(0.001..=1e7).contains(&self.distance)
        {
            return Err("Invalid viewport camera.");
        }
        Ok(())
    }

    const FOV: f32 = 0.63;

    pub(crate) fn render_camera(
        camera: crate::graph::Camera,
        rect: Rect,
    ) -> (Mat4, Vec3, crate::renderer::cycles::Camera) {
        let view = Self {
            lens: Some(camera),
            ..Default::default()
        };
        (view.view(rect).vp, view.eye(), view.cycles_camera())
    }

    fn eye(&self) -> Vec3 {
        let back = self.axes().2;
        if self.orthographic() {
            back
        } else if let Some(camera) = self.lens {
            camera.transform.translation.into()
        } else {
            self.target + back * self.distance
        }
    }

    fn axes(&self) -> (Vec3, Vec3, Vec3) {
        if let Some(camera) = self.lens {
            let rotation = camera.transform.rotation();
            return (rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z);
        }
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let back = Vec3::new(sy * cp, -cy * cp, sp);
        let right = Vec3::new(cy, sy, 0.);
        (right, back.cross(right), back)
    }

    fn frame(&mut self, scene: &Scene, mesh: &crate::geometry::Mesh, aspect: f32) {
        let Some((center, radius)) = scene.bounds(mesh) else {
            return;
        };
        self.target = center;
        self.distance =
            (radius * 1.1 / ((Self::FOV * 0.5).sin() * aspect.min(1.))).clamp(0.001, 1e7);
    }

    fn view(&self, body: Rect) -> View {
        let aspect = body.aspect_ratio();
        let (right, up, back) = self.axes();
        let distance = self.view_distance();
        let far = (distance * 4.).max(500.);
        let (proj, origin) = if self.orthographic() {
            // Orthographic zoom changes the field width. Center the depth
            // range on the target so zooming in cannot slice through the front.
            let h = self.ortho_height() * 0.5;
            (
                Mat4::orthographic_rh(-h * aspect, h * aspect, -h, h, -far, far),
                self.ortho_origin(),
            )
        } else {
            let near = (distance * 0.001).min(0.01).max(distance * 0.00005);
            (
                Mat4::perspective_rh(self.fov(), aspect, near, far),
                self.eye(),
            )
        };
        let view = Mat4::look_to_rh(origin, -back, up);
        View {
            rect: body,
            vp: proj * view,
            right,
            up,
            scale: 2. / (body.height() * proj.y_axis.y),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        slot: u32,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
    ) {
        self.lens = self.node_camera(graph);
        if self.lens.is_none() {
            self.camera_node = None;
        }
        self.show_scene(ui, rect, slot, graph, selected, objects);
        self.lens = None;
    }

    fn show_scene(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        slot: u32,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
    ) {
        if self.workbench.colors == renderer::workbench::Colors::Texture {
            self.texture.poll(ui.ctx());
        }
        if !self.texture_enabled() || self.texture.solo != selected.last().copied() {
            self.texture.solo = None;
            self.texture.frame = false;
        }
        // The primary view hosts node-specific editors. Extra cameras keep
        // showing the scene alongside the UV or correspondence editor.
        if slot == 0
            && let Some(&id) = selected.last()
            && graph
                .get(id)
                .is_some_and(|node| matches!(node.kind, Kind::Uv(_)))
        {
            objects.pairs = None;
            objects.preview_output = None;
            self.cycles = Default::default();
            uv::show(ui, rect, graph, id, objects, self);
            return;
        }
        if slot == 0 {
            objects.uv = None;
        }
        let compact = rect.width() < 580.;
        let head = header(
            ui,
            rect,
            Icon::Cube,
            if compact { "" } else { "3D Viewport" },
        );
        let body = Rect::from_min_max(head.left_bottom(), rect.max);
        if slot == 0
            && let Some(id) = selected
                .last()
                .copied()
                .filter(|&id| graph.get(id).is_some_and(|n| n.kind.point_pairs()))
        {
            objects.preview_output = None;
            self.cycles = Default::default();
            pairs::show(ui, head, body, graph, id, objects);
            return;
        }
        if slot == 0 {
            objects.pairs = None;
        }
        let owns_tools = !objects.busy() || objects.tool_view == slot;
        let aspect = body.aspect_ratio();
        objects.preview_output = objects.preview_output.filter(|&pin| {
            selected
                .last()
                .and_then(|&id| graph.get(id))
                .is_some_and(|node| node.outputs.iter().any(|o| o.id == pin))
                && !ui.input(|i| i.key_pressed(Key::Escape))
        });
        if ui.is_enabled()
            && objects.preview_output.is_none()
            && !objects.busy()
            && crate::keymap::search::hot(ui, body)
            && !ui.ctx().egui_wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
            && ui.input(|i| !i.pointer.any_down())
            && let Some(&id) = selected.last()
        {
            if let Some(pie) = mode_pie::shortcut(ui, id) {
                let modes = Mode::available(graph, id);
                if modes.len() > 1 || graph.attribute(id).is_some() {
                    objects.pie = Some(pie);
                    ui.ctx().request_repaint();
                }
            } else if objects.mode(id) == Mode::Sculpt
                || graph.is_curve(id)
                || graph.get(id).is_some_and(|n| n.bone() || n.camera())
            {
                // Topology shortcuts below operate on meshes only.
            } else if Shortcut::LoopCut.take(ui.ctx())
                && graph.get(id).is_some_and(|node| node.mesh())
            {
                objects.begin_cut(id, false);
            } else if objects.mode(id) == Mode::Edit
                && let Some(action) = edit_menu::Action::shortcut(ui.ctx())
            {
                action.apply(ui.ctx(), graph, id, selected, objects);
            } else if objects.mode(id) == Mode::Edit
                && let Some(menu) = edit_menu::EditMenu::shortcut(ui, id, objects.domain(id))
            {
                objects.edit_menu = Some(menu);
                ui.ctx().request_repaint();
            } else if objects.mode(id) == Mode::Edit
                && let Some(kind) = (if Shortcut::Extrude.take(ui.ctx()) {
                    Some(Kind::Extrude(Default::default()))
                } else if Shortcut::Inset.take(ui.ctx()) {
                    Some(Kind::Inset(Default::default()))
                } else if Shortcut::Bevel.take(ui.ctx()) {
                    Some(Kind::Bevel(Default::default()))
                } else {
                    None
                })
                && let Some(pos) = ui.ctx().pointer_interact_pos()
            {
                objects.modeling =
                    model_tool::Preview::begin(graph, objects, id, kind, &self.view(body), pos);
            }
        }
        if owns_tools && let Some(preview) = objects.modeling.take() {
            if !selected.is_empty() && !modal_cancelled(ui.ctx()) {
                self.model_preview(ui, [head, body], graph, selected, objects, preview);
                return;
            }
            // Render the original scene immediately on cancellation.
            ui.ctx().request_repaint();
        }
        if owns_tools && let Some(mut cut) = objects.cut.take() {
            if !self.pick_cut(ui, [head, body], graph, selected, objects, &mut cut) {
                objects.cut = Some(cut);
            }
            return;
        }
        let p = ui.painter();
        let y = head.center().y;
        let start = if compact { 42. } else { 133. };
        let narrow = head.width() < 450.;
        let tiny = head.width() < 250.;
        let projection_width = if narrow { 46. } else { 112. };
        divider(p, head.left() + start, y);
        let mut mode_start = head.left_center() + vec2(start + 6., -14.);
        if !tiny {
            let projection = hit(
                ui,
                Rect::from_min_size(mode_start, vec2(projection_width, 28.)),
                "projection",
            )
            .on_hover_text("Camera projection");
            let color = highlight(p, &projection, self.lens.is_some());
            let at = projection.rect.left_center() + vec2(8., 0.);
            if let Some(camera) = self.camera_node.and_then(|id| graph.get(id)) {
                if narrow {
                    Icon::Camera.draw(p, at + vec2(6., 0.), 14., color);
                } else {
                    node_label(p, at, &camera.name, 14., projection_width - 30.);
                }
            } else {
                let name = match (self.ortho, narrow) {
                    (true, true) => "O",
                    (false, true) => "P",
                    (true, false) => "Orthographic",
                    (false, false) => "Perspective",
                };
                label(p, at, name, 14., color);
            }
            Icon::Down.draw(
                p,
                projection.rect.right_center() - vec2(13., 0.),
                14.,
                color,
            );
            Popup::menu(&projection).show(|ui| self.projection_options(ui, graph));
            mode_start = projection.rect.right_top() + vec2(6., 0.);
        }

        let filter_id = objects.preview_output.or_else(|| {
            selected.last().copied().filter(|&id| {
                graph
                    .get(id)
                    .is_some_and(|node| node.kind.attribute_filter())
            })
        });
        let active = objects
            .gesture_selection(selected)
            .last()
            .copied()
            .filter(|&id| {
                if objects.selecting_objects() || filter_id.is_some() {
                    return false;
                }
                graph
                    .get(id)
                    .is_some_and(|node| node.displayable() || node.kind.attribute_data().is_some())
            });
        let is_attribute = active.is_some_and(|id| graph.attribute(id).is_some());
        let modes = active.map_or(&[][..], |id| Mode::available(graph, id));
        let editable = modes.contains(&Mode::Edit);
        let mode = active.map_or(Mode::Object, |id| objects.mode(id));
        let editing = mode != Mode::Object;
        let mut next = mode;
        let mode_rect = Rect::from_min_size(mode_start, vec2(if narrow { 84. } else { 122. }, 28.));
        if filter_id.is_some() {
            label(
                p,
                mode_rect.left_center() + vec2(9., 0.),
                "Preview",
                14.,
                MUTED,
            );
        } else if active.is_some() && !editable && !is_attribute {
            label(
                p,
                mode_rect.left_center() + vec2(9., 0.),
                if narrow { "Object" } else { "Object Mode" },
                14.,
                LABEL,
            );
        } else {
            let button = hit(ui, mode_rect, "object mode").on_hover_text(
                if is_attribute && !editable && active.is_some_and(|id| graph.is_curve(id)) {
                    "Connect a curve to the input.".to_owned()
                } else if is_attribute && !editable {
                    "Connect a mesh to the green input.".to_owned()
                } else if active.is_some() {
                    format!(
                        "{}   •   {}",
                        Shortcut::ToggleMode.tooltip(ui.ctx(), "Switch mode"),
                        Shortcut::ModePie.tooltip(ui.ctx(), "Mode pie")
                    )
                } else {
                    "Select an object to edit it".to_owned()
                },
            );
            let color = highlight(p, &button, editing);
            label(
                p,
                button.rect.left_center() + vec2(9., 0.),
                if narrow {
                    mode.name().trim_end_matches(" Mode")
                } else {
                    mode.name()
                },
                14.,
                color,
            );
            Icon::Down.draw(p, button.rect.right_center() - vec2(14., 0.), 14., color);
            Popup::menu(&button).show(|ui| {
                for &option in modes {
                    ui.selectable_value(&mut next, option, option.name());
                }
            });
        }
        let shortcuts = ui.is_enabled()
            && crate::keymap::search::hot(ui, rect)
            && !Popup::is_any_open(ui.ctx())
            && !ui.ctx().text_edit_focused();
        let snap_toggle = owns_tools
            && !objects.menu_open()
            && (objects.busy() || shortcuts)
            && objects.adjustment.is_none()
            && Shortcut::Snap.take(ui.ctx());
        if snap_toggle {
            objects.snapping.enabled = !objects.snapping.enabled;
            ui.ctx().request_repaint();
        }
        let mode_toggle = shortcuts
            && crate::keymap::search::hot(ui, body)
            && !ui.input(|i| i.pointer.any_down())
            && Shortcut::ToggleMode.take(ui.ctx());
        if snap_toggle || mode_toggle {
            ui.memory_mut(|m| {
                m.move_focus(FocusDirection::None);
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            if mode_toggle && editable {
                next = if editing {
                    Mode::Object
                } else if modes.contains(&Mode::Sculpt) {
                    Mode::Sculpt
                } else {
                    Mode::Edit
                };
            }
        }
        if next != mode
            && let Some(id) = active
        {
            objects.set_mode(graph, id, next);
            ui.ctx().request_repaint();
        }
        let sculpt = active
            .filter(|_| next == Mode::Sculpt)
            .and_then(|id| Mode::source(graph, id))
            .map(|n| n.id);
        let edit = active.filter(|&id| editable && sculpt.is_none() && objects.editing(id));
        let attribute = edit.filter(|_| is_attribute);
        let painting = sculpt.is_some() || attribute.is_some() && next == Mode::Paint;
        let pivot_edit = active.is_some_and(|id| objects.pivot_edit(id));
        let proportional = filter_id.is_none()
            && sculpt.is_none()
            && attribute.is_none()
            && !pivot_edit
            && !selected
                .iter()
                .any(|&id| graph.get(id).is_some_and(|n| n.bone()));
        if proportional && shortcuts && !objects.busy() {
            objects
                .settings
                .proportional
                .command(|a| a.take_invocation(ui.ctx()), edit.is_some());
            let keys = crate::keymap::Keymap::current(ui.ctx());
            ui.input(|i| {
                for event in &i.events {
                    objects
                        .settings
                        .proportional
                        .shortcut(&keys, event, edit.is_some());
                }
            });
        }
        let loop_cut = active.is_some_and(|id| {
            let node = graph.get(id).unwrap();
            (node.visible || edit == Some(id)) && matches!(node.kind, Kind::LoopCut(_))
        });
        let input = objects.gesture_graph(graph);
        let (mut scene, pending) = input.models.preview(|| {
            let scene = if let Some(id) = sculpt {
                graph.evaluate_node(sculpt::display_node(graph, active.unwrap(), id))
            } else if let Some(pin) = objects.preview_output {
                graph.attribute_preview(pin)
            } else if let Some(id) = self.texture.solo {
                graph.evaluate_node(id)
            } else {
                let preview = edit.or(filter_id).or(active.filter(|_| pivot_edit));
                input.interaction_scene(
                    preview,
                    objects.gesture_selection(selected).iter().copied(),
                    &[],
                )
            };
            (scene, input.models.preview_incomplete())
        });
        let expose = !pivot_edit
            && attribute.is_none()
            && edit.is_some_and(|id| knots::available(&scene, id));
        if (objects.selection.active == selection::ViewportTool::Expose && !expose)
            || (attribute.is_some() && objects.selection.gizmo().is_some())
            || (pivot_edit && objects.selection.gizmo() == Some(operation::Tool::Scale))
        {
            objects.selection.active = selection::ViewportTool::Box;
        }
        if expose
            && shortcuts
            && !objects.busy()
            && crate::keymap::search::hot(ui, body)
            && !ui.input(|i| i.pointer.any_down())
            && Shortcut::Expose.take(ui.ctx())
        {
            objects.toggle_expose();
        }
        let pos = |dx| head.right_center() - vec2(dx, 0.);
        let small = head.width() < 350.;
        let sculpt_cap =
            sculpt.is_some() && objects.sculpt_display.matcap != renderer::MatCap::Material;
        if small {
            let display = tool(ui, pos(48.), Icon::Sliders, "Viewport display", false);
            Popup::from_toggle_button_response(&display)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if tiny {
                        self.projection_options(ui, graph);
                        ui.separator();
                    }
                    ui.checkbox(&mut self.grid, "Grid");
                    ui.checkbox(&mut self.wire, "Wire overlay");
                    if !painting {
                        ui.checkbox(&mut objects.selection.xray, "X-Ray");
                    }
                    ui.separator();
                    self.workbench.panel(
                        ui,
                        objects.selection.xray && !painting,
                        sculpt_cap,
                        &mut self.texture,
                        &mut self.cycles,
                    );
                });
        } else if tool(
            ui,
            pos(141.),
            Icon::Grid,
            &Shortcut::Grid.tooltip(ui.ctx(), "Toggle grid"),
            self.grid,
        )
        .clicked()
        {
            self.grid = !self.grid;
        }
        if !painting {
            let clicked = !small
                && tool(
                    ui,
                    pos(110.),
                    Icon::Xray,
                    &Shortcut::XRay.tooltip(ui.ctx(), "X-Ray · Select through meshes"),
                    objects.selection.xray,
                )
                .clicked();
            let toggle = shortcuts
                && !objects.busy()
                && !ui.input(|i| i.pointer.any_down())
                && Shortcut::XRay.take(ui.ctx());
            if clicked || toggle {
                objects.selection.xray = !objects.selection.xray;
                ui.ctx().request_repaint();
            }
        }
        let xray = objects.selection.xray && !painting;
        if !small {
            let solid = tool(
                ui,
                pos(79.),
                Icon::Solid,
                "Viewport shading · Workbench, EEVEE or Cycles",
                true,
            );
            Popup::from_toggle_button_response(&solid)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    self.workbench
                        .panel(ui, xray, sculpt_cap, &mut self.texture, &mut self.cycles)
                });
        }
        if !small
            && tool(
                ui,
                pos(48.),
                Icon::Cube,
                &Shortcut::Wire.tooltip(ui.ctx(), "Wire overlay"),
                self.wire,
            )
            .clicked()
        {
            self.wire = !self.wire;
        }
        let fit_hint = if edit.is_some() || sculpt.is_some() {
            "Frame visible geometry"
        } else {
            &Shortcut::Frame.tooltip(ui.ctx(), "Frame visible geometry")
        };
        let fit = tool(ui, pos(17.), Icon::Fit, fit_hint, false);
        let response = ui.interact(body, panel_id(slot, "orbit"), Sense::click_and_drag());
        let mut frame_requested = ui
            .data_mut(|d| d.remove_temp::<bool>(Id::unique("frame imported mesh")))
            .unwrap_or(false)
            || fit.clicked()
            || (edit.is_none()
                && sculpt.is_none()
                && !matches!(
                    objects.selection.active,
                    selection::ViewportTool::Circle | selection::ViewportTool::Lasso
                )
                && response.double_clicked());
        if crate::keymap::search::hovered(&response) && ui.is_enabled() {
            let shortcuts = !ui.ctx().egui_wants_keyboard_input();
            ui.input(|i| {
                if i.smooth_scroll_delta().y != 0. {
                    self.free_view();
                }
                self.distance =
                    (self.distance * (-i.smooth_scroll_delta().y * 0.0025).exp()).clamp(0.001, 1e7);
            });
            if shortcuts && Shortcut::Grid.take(ui.ctx()) {
                self.grid = !self.grid;
            }
            if shortcuts
                && edit.is_none()
                && sculpt.is_none()
                && !objects.busy()
                && Shortcut::Frame.take(ui.ctx())
            {
                frame_requested = true;
            }
            if shortcuts && Shortcut::Wire.take(ui.ctx()) {
                self.wire = !self.wire;
            }
        }
        if self.texture.frame && !pending {
            self.texture.frame = false;
            frame_requested = true;
        }
        if frame_requested {
            self.free_view();
            let mesh = objects.mesh(&scene, edit.filter(|_| !painting));
            self.frame(&scene, &mesh, aspect);
        }
        if sculpt.is_none()
            || pending
            || objects
                .sculpt_cache
                .as_ref()
                .is_some_and(|c| !c.matches(&scene))
        {
            objects.sculpt_cache = None;
            objects.sculpt = None;
            if sculpt.is_none() {
                objects.sculpt_build = None;
                objects.sculpt_inputs = Default::default();
            }
        }
        if let Some(id) = sculpt
            && !pending
            && objects.sculpt_cache.is_none()
            && let Kind::Sculpt(s) = &graph.get(id).unwrap().kind
        {
            let press = owns_tools
                && (response.is_pointer_button_down_on() || response.clicked())
                && ui.input(|i| i.pointer.primary_pressed());
            objects.prepare_sculpt(&scene, s, press, ui.ctx());
        }
        if let Some(id) = sculpt
            && objects.sculpt.is_none()
            && let Some(cache) = &mut objects.sculpt_cache
            && let Kind::Sculpt(s) = &graph.get(id).unwrap().kind
        {
            cache.sync_paint(&scene, s, objects.brushes[&id].kind == BrushKind::FaceSet);
        }
        if let Some(id) = sculpt
            && owns_tools
            && objects.sculpt.is_none()
            && let Some(cache) = &objects.sculpt_cache
            && !ui.input(|i| i.pointer.primary_pressed())
        {
            objects.sculpt_inputs.prepare(
                graph,
                id,
                objects.brushes[&id],
                cache,
                objects.sculpt_display.needs_reference(),
                ui.ctx(),
            );
        }
        let lighting = objects.sculpt_display;
        let reference = sculpt
            .filter(|_| lighting.needs_reference())
            .and_then(|id| objects.sculpt_inputs.overlay(graph, id));
        if let Some(cache) = &mut objects.sculpt_cache
            && objects.sculpt.is_none()
        {
            cache.heat.sync(
                reference.clone().filter(|_| lighting.deviation),
                &scene.parts,
                &mut cache.frozen,
                &cache.live,
                ui.ctx(),
            );
        }
        let measured = reference.is_some()
            && objects
                .sculpt_cache
                .as_ref()
                .is_some_and(|c| c.heat.ready());
        if sculpt.is_some() && objects.preparing_sculpt() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
        let delta = response.drag_delta();
        let interacting = if !owns_tools || objects.menu_open() {
            true
        } else if painting && (pending || objects.sculpt_build.is_some()) && !objects.busy() {
            // A background fit is showing its input. Allow camera navigation,
            // but do not record brush hits against this temporary geometry.
            false
        } else if let Some(id) = sculpt {
            objects.sculpt_interact(&response, &self.view(body), &mut scene, graph, id)
        } else {
            filter_id.is_none()
                && objects.interact(
                    &response,
                    &self.view(body),
                    &mut scene,
                    graph,
                    selected,
                    self.camera_node,
                )
        };
        if objects.sculpt.is_some()
            && let Some(cache) = &mut objects.sculpt_cache
        {
            cache
                .heat
                .tick(&scene.parts, &cache.frozen, &cache.live, ui.ctx());
        }
        if !interacting && response.dragged_by(PointerButton::Middle) {
            self.free_view();
            if ui.input(|i| i.modifiers.shift) {
                let (right, up, _) = self.axes();
                self.target += (up * delta.y - right * delta.x)
                    * (2. * self.distance * (Self::FOV * 0.5).tan() / body.height());
            } else {
                self.yaw -= delta.x * 0.008;
                self.pitch = (self.pitch + delta.y * 0.008).clamp(-FRAC_PI_2, FRAC_PI_2);
            }
        }

        let p = p.with_clip_rect(body);
        self.resolve_camera(graph, objects);
        let view = self.view(body);
        let eye = self.eye();
        let overlays = objects.overlays.enabled;
        // Make sparse brush targets visible, especially on unsubdivided meshes.
        let show_points = painting
            && (sculpt.is_some() || edit.is_some_and(|id| objects.domain(id) == Element::Vertex))
            && (self.wire || scene.counts().0 <= 128);
        let visible_edit = edit
            .or(active.filter(|_| sculpt.is_some()))
            .filter(|_| overlays && (!painting || show_points));
        let filtered = filter_id.and_then(|id| graph.evaluated_attribute(id).ok());
        let preview = attribute
            .and_then(|id| graph.attribute(id))
            .or(filtered.as_deref())
            .filter(|a| a.visualization() != crate::graph::Visualization::Off);
        let mut texture = None;
        let mut texture_status = None;
        let mut nodes = None;
        let mut material_status = None;
        let trace = self.workbench.engine == renderer::workbench::Engine::Cycles;
        let mut cycles_data = None;
        let (mesh, live) = if let Some(cache) = &objects.sculpt_cache {
            (cache.original.clone(), Some(cache.live.clone()))
        } else if trace
            && !painting
            && preview.is_none()
            && sculpt.is_none()
            && edit.is_none()
            && !xray
        {
            let source = objects.mesh(&scene, None);
            let (display, data) = objects.cache.cycles_mesh(&scene, source, graph);
            cycles_data = Some(data);
            (display, None)
        } else if self.texture_enabled() && !painting && preview.is_none() {
            let source = objects.mesh(&scene, edit);
            let mut display = source.clone();
            if let Some(map) = self.texture.current() {
                match objects.cache.textured(&scene, &source) {
                    Ok(mesh) => {
                        display = mesh;
                        texture = Some(map);
                    }
                    Err(msg) => texture_status = Some(msg),
                }
            }
            (objects.cache.visible(display), None)
        } else if !painting
            && preview.is_none()
            && sculpt.is_none()
            && self.workbench.nodes
            && !trace
        {
            let source = objects.mesh(&scene, edit);
            let (display, frame, status) =
                objects
                    .cache
                    .material(ui.ctx(), &scene, source, self.workbench, Some(graph));
            nodes = frame;
            material_status = status;
            (objects.cache.visible(display), None)
        } else {
            (
                objects.display_mesh(&scene, edit.filter(|_| !painting), preview),
                None,
            )
        };
        let hidden_count = objects.hidden_count();
        let edge_count = mesh.edges.len() / 2;
        let face_count = mesh.faces.len();
        let triangle_count = mesh.indices.len() / 3;
        let (rendered, status) = if let Some(data) = cycles_data {
            self.draw_cycles(&p, body, &scene, mesh.clone(), data)
        } else {
            self.cycles = Default::default();
            (
                false,
                String::from(
                    "Cycles paused · Return to Object Mode and turn off X-ray and attribute previews",
                ),
            )
        };
        if !rendered {
            let moving = response.dragged_by(PointerButton::Middle)
                || (response.hovered() && ui.input(|i| i.smooth_scroll_delta.y.abs() > 0.01));
            let mut display_mesh = mesh;
            if !trace
                && !painting
                && edit.is_none()
                && sculpt.is_none()
                && preview.is_none()
                && !self.wire
                && !xray
                && !loop_cut
                && !display_mesh.uv_preview
                && scene.parts.len() == 1
                && self.workbench.lighting != renderer::workbench::Lighting::Wireframe
                && scene.parts[0].spline.is_none()
                && scene.parts[0].material_ranges.is_empty()
                && display_mesh.loose.is_empty()
                && display_mesh.point_clouds.is_empty()
                && let Some(proxy) = objects.adaptive.draw(ui.ctx(), &display_mesh, moving)
            {
                material_status = Some(format!(
                    "Navigation preview · {} triangles",
                    proxy.indices.len() / 3
                ));
                display_mesh = proxy;
            }
            renderer::paint_live(
                &p,
                body,
                &scene,
                display_mesh,
                renderer::Display {
                    workbench: self.workbench,
                    view_proj: view.vp,
                    eye,
                    grid: overlays && self.grid,
                    xray,
                    wire: overlays
                        && (self.wire
                            || loop_cut
                            || (xray && edit.is_none())
                            || preview.is_some_and(|a| a.domain == Element::Edge)),
                    selected: if overlays && !painting && filter_id.is_none() {
                        objects.gesture_selection(selected)
                    } else {
                        &[]
                    },
                    edit: visible_edit,
                    domain: visible_edit
                        .map(|id| {
                            if sculpt.is_some() {
                                Element::Vertex
                            } else {
                                objects.domain(id)
                            }
                        })
                        .or_else(|| {
                            preview
                                .filter(|a| a.domain == Element::Edge)
                                .map(|a| a.domain)
                        }),
                },
                live,
                if sculpt.is_some() {
                    lighting.shading(measured)
                } else {
                    renderer::Shading {
                        texture,
                        nodes,
                        ..Default::default()
                    }
                },
            );
        }
        let show_stats = overlays && objects.overlays.statistics && !scene.parts.is_empty();
        if trace {
            let mut status_area = body;
            if show_stats {
                // Reserve the bottom row for mesh statistics on narrow panes.
                status_area.max.y -= 26.;
            }
            cycles::status(&p, status_area, status);
        }
        if let Some(text) = material_status {
            p.text(
                body.center_bottom() - vec2(0., 34.),
                Align2::CENTER_BOTTOM,
                text,
                FontId::proportional(13.),
                MINT,
            );
        }
        if self.texture_enabled() {
            let status = if painting || preview.is_some() {
                Some("Texture preview paused during sculpt or attribute display")
            } else {
                texture_status.or(self.texture.status()).or(self
                    .texture
                    .solo
                    .map(|_| "Texture preview · Target isolated"))
            };
            if let Some(text) = status {
                p.text(
                    body.center_bottom() - vec2(0., 34.),
                    Align2::CENTER_BOTTOM,
                    text,
                    FontId::proportional(13.),
                    MINT,
                );
            }
        }
        if let Some(surface) = &reference {
            if lighting.show && lighting.opacity > 0. {
                let (ref_scene, ref_mesh) = surface.display();
                renderer::paint_live(
                    &p,
                    body,
                    &ref_scene,
                    ref_mesh,
                    renderer::Display {
                        workbench: self.workbench,
                        view_proj: view.vp,
                        eye,
                        grid: false,
                        xray: lighting.xray,
                        wire: false,
                        selected: &[],
                        edit: None,
                        domain: None,
                    },
                    None,
                    renderer::Shading {
                        reference: Some((lighting.tint, lighting.opacity)),
                        ..Default::default()
                    },
                );
            }
            if lighting.deviation {
                lighting.legend(&p, body, measured);
                if !measured {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(32));
                }
            }
        }
        if objects.overlays.enabled && !painting && filter_id.is_none() {
            camera::draw(&p, &view, graph, selected, objects, self.camera_node);
        }
        if owns_tools && filter_id.is_none() && sculpt.is_none() {
            objects.overlay(&p, response.id, &view, &scene, selected, graph);
        }
        let menus_in_header = head.width() >= 930.;
        let wrap = head.width() < 408.;
        let menus = if menus_in_header {
            head.left_center() + vec2(420., 0.)
        } else {
            let at = body.left_top() + vec2(12., 52.);
            p.rect_filled(
                Rect::from_min_size(
                    at - vec2(4., 18.),
                    vec2(397_f32.min(body.width() - 16.), 36.),
                ),
                7,
                BAR,
            );
            at
        };
        if let Some(a) = preview
            && overlays
            && objects.overlays.general
        {
            let height = if body.width() < 610. && objects.overlays.statistics {
                44.
            } else {
                18.
            };
            paint::legend(&p, body.right_bottom() - vec2(16., height), a);
        }
        if let Some(id) = attribute.or(sculpt) {
            let brush = objects.brushes.entry(id).or_default();
            let data_type = if let Some(a) = graph.attribute(id) {
                brush.menu(ui, menus, a, painting, &mut objects.typed_values, id);
                a.data_type
            } else {
                let shortcut = owns_tools
                    && objects.sculpt.is_none()
                    && objects.adjustment.is_none()
                    && paint::over_canvas(&response)
                    && !ui.ctx().egui_wants_keyboard_input()
                    && Shortcut::BrushPicker.take(ui.ctx());
                brush.sculpt_menu(ui, menus, shortcut, &mut objects.library, id);
                // Sculpt replaces the edit-mode X-ray control in the shading
                // cluster. In compact panels, put it next to brush settings.
                let center = if small {
                    menus + vec2(if body.width() >= 311. { 317. } else { 190. }, 0.)
                } else {
                    pos(110.)
                };
                objects
                    .sculpt_display
                    .menu(ui, center, graph.get(id).unwrap().inputs[1].is_some());
                crate::graph::AttributeType::Float
            };
            if owns_tools && let Some(control) = &objects.adjustment {
                control.show(&p, *brush);
            } else if owns_tools && painting && objects.pie.is_none() {
                let (brush, contact) = objects.sculpt.as_ref().map_or((*brush, None), |stroke| {
                    let (brush, center) = stroke.guide(&p);
                    (brush, Some(center))
                });
                if brush.symmetry.contains(&true)
                    && (paint::over_canvas(&response) || objects.busy())
                    && let Some(pos) = contact.or_else(|| ui.ctx().pointer_interact_pos())
                    && let Some(hit) = if let Some(cache) = &objects.sculpt_cache {
                        cache.picker(&view).surface(pos)
                    } else if sculpt.is_some() {
                        None
                    } else {
                        objects.paint_picker(&scene, &view).surface(pos)
                    }
                {
                    brush.mirror_cursors(&p, &scene, &view, hit);
                }
                brush.cursor(
                    &p,
                    &response,
                    data_type,
                    objects.busy(),
                    sculpt.is_some(),
                    contact,
                );
            }
        } else if filter_id.is_some() {
            label(
                ui.painter(),
                menus,
                if objects.preview_output.is_some() {
                    if filtered.is_some() {
                        "Esc to end attribute preview"
                    } else {
                        "Missing attribute · Esc to exit"
                    }
                } else if filter_id
                    .and_then(|id| graph.get(id))
                    .is_some_and(|n| matches!(n.kind, Kind::GetAttribute(_)))
                {
                    "Choose an attribute in Node Properties"
                } else {
                    "Adjust weights in Node Properties"
                },
                13.,
                MUTED,
            );
        } else {
            let left = if menus_in_header {
                menus - vec2(29., 0.)
            } else {
                menus
            };
            objects.settings.menus(ui, left);
            if proportional {
                objects
                    .settings
                    .proportional
                    .menu(ui, left + vec2(235., 0.), edit.is_some());
            }
            let snap = if wrap { vec2(15., 34.) } else { vec2(290., 0.) };
            objects.snapping.menu(ui, left + snap, objects.busy());
        }
        let overlay_x =
            if !menus_in_header && attribute.is_none() && sculpt.is_none() && filter_id.is_none() {
                345.
            } else {
                316.
            };
        let overlay = if wrap {
            vec2(70., 34.)
        } else {
            vec2(overlay_x, 0.)
        };
        objects.overlays.menu(ui, menus + overlay);
        let extra_row = !menus_in_header && (edit.is_some() || sculpt.is_some());
        let wrap_y = if wrap { 34. } else { 0. };
        let tools = body.left_top() + vec2(30., wrap_y + if extra_row { 128. } else { 94. });
        let direction = if tools.y + 265. > body.bottom() {
            Vec2::X
        } else {
            Vec2::Y
        };
        if filter_id.is_none() && attribute.is_none() && sculpt.is_none() {
            objects.gizmo.toolbar(
                ui,
                tools,
                direction,
                &mut objects.selection.active,
                pivot_edit,
            );
        }
        if !painting && filter_id.is_none() {
            let offset = if attribute.is_some() {
                0.
            } else if pivot_edit {
                78.
            } else {
                110.
            };
            objects
                .selection
                .toolbar(ui, tools + direction * offset, direction, edit.is_some());
            let pivot_node = active
                .and_then(|id| graph.get(id))
                .filter(|n| n.pose_node());
            if expose || pivot_node.is_some() {
                let extra = if direction == Vec2::X
                    && objects.selection.active == selection::ViewportTool::Circle
                {
                    76.
                } else {
                    0.
                };
                let at = tools + direction * (252. + extra);
                p.rect_filled(Rect::from_center_size(at, vec2(37., 39.)), 7, BAR);
                if expose
                    && tool(
                        ui,
                        at,
                        Icon::ExposeKnots,
                        &Shortcut::Expose.tooltip(ui.ctx(), "Expose NURBS knots"),
                        objects.selection.active == selection::ViewportTool::Expose,
                    )
                    .clicked()
                {
                    objects.toggle_expose();
                    ui.ctx().request_repaint();
                }
                if let Some(node) = pivot_node {
                    let at = if expose {
                        let at = at + direction * 40.;
                        p.rect_filled(Rect::from_center_size(at, vec2(37., 39.)), 7, BAR);
                        at
                    } else {
                        at
                    };
                    let hint = if node.bone() {
                        "Edit Rest Pose · Move or rotate the bone's rest frame"
                    } else {
                        "Edit Pivot · Move or rotate the transform's pivot"
                    };
                    if tool(ui, at, Icon::Pivot, hint, pivot_edit).clicked() {
                        objects.toggle_pivot(node.id);
                        ui.ctx().request_repaint();
                    }
                }
            }
            if owns_tools && (!objects.busy() || objects.selecting()) {
                objects.selection.cursor(&p, &response, objects.selecting());
            }
        }
        if overlays
            && objects.overlays.general
            && let Some(node) = selected
                .last()
                .and_then(|&id| graph.get(id))
                .filter(|n| n.displayable() || preview.is_some())
        {
            let at = body.left_top() + vec2(16., 21.);
            let mut name = if let Some(a) = preview {
                let field_domain =
                    graph.curve_field_domain(objects.preview_output.unwrap_or(node.id));
                let count = if painting || filter_id.is_some() {
                    format!(
                        "{} assigned",
                        if field_domain == Some(crate::geometry::splines::CurveDomain::Spline) {
                            a.parts.len()
                        } else {
                            a.count()
                        }
                    )
                } else {
                    let count =
                        if field_domain == Some(crate::geometry::splines::CurveDomain::Spline) {
                            objects.editing.get(&node.id).map_or(0, |edit| {
                                edit.selected.values().filter(|s| !s.is_empty()).count()
                            })
                        } else {
                            objects.count()
                        };
                    format!("{count} selected")
                };
                let name = objects
                    .preview_output
                    .map_or(node.name.as_str(), |id| graph.field_name(id));
                let domain = field_domain.map_or(a.domain.name(), |d| d.name());
                format!("{}   •   {}   •   {count}", name, domain)
            } else if let Some(source) = sculpt.and_then(|id| graph.get(id))
                && let Kind::Sculpt(settings) = &source.kind
            {
                let inactive = settings.inactive_count(&scene.parts);
                let kind = objects.brushes[&source.id].kind;
                if objects.preparing_sculpt() {
                    format!("{}   •   Preparing brush geometry…", node.name)
                } else if kind.uses_reference(source.inputs[2].is_some())
                    && source.inputs[1].is_none()
                {
                    format!("{}   •   Connect a Reference mesh", node.name)
                } else if inactive > 0 {
                    format!(
                        "{}   •   {inactive} edits inactive (input topology changed)",
                        node.name
                    )
                } else if scene.counts().0 <= 128 {
                    format!("{}   •   Subdivide for finer detail", node.name)
                } else {
                    format!("{}   •   {} sculpted vertices", node.name, settings.count())
                }
            } else if pivot_edit {
                format!(
                    "{}   •   {}",
                    node.name,
                    if node.bone() {
                        "Edit Rest Pose"
                    } else {
                        "Edit Pivot"
                    }
                )
            } else if edit == Some(node.id) {
                let info = if node.visible {
                    ""
                } else {
                    "   •   Local preview"
                };
                let mode = if graph.is_curve(node.id) {
                    "Point"
                } else {
                    objects.domain(node.id).name()
                };
                format!(
                    "{}   •   {mode}   •   {} selected{info}",
                    node.name,
                    objects.count()
                )
            } else {
                node.name.clone()
            };
            if edit.is_some() && !painting && hidden_count > 0 {
                name.push_str(&format!("   •   {hidden_count} hidden  (Alt+H)"));
            } else if edit.is_some() && !painting && triangle_count < scene.counts().1 as usize {
                name.push_str("   •   Hidden geometry  (Alt+H)");
            }
            if xray {
                name.push_str("   •   X-Ray");
            }
            label(
                &p,
                at,
                name,
                13.5,
                if edit.is_some() { MINT } else { LABEL },
            );
        }
        let mut row = body.left_top() + vec2(12., wrap_y + if extra_row { 86. } else { 52. });
        if painting && let Some(id) = attribute.or(sculpt) {
            let brush = objects.brushes.get_mut(&id).unwrap();
            let width = 318_f32.min(body.width() - 16.);
            p.rect_filled(
                Rect::from_min_size(row - vec2(4., 17.), vec2(width, 34.)),
                6,
                BAR,
            );
            let mut x = 0.;
            if width >= 318. {
                label(&p, row + vec2(5., 0.), "Symmetry", 13., LABEL);
                x = 74.;
            }
            brush.symmetry_buttons(ui, Rect::from_min_size(row + vec2(x, -13.), vec2(94., 26.)));
            x += 102.;
            let field =
                Rect::from_min_size(row + vec2(x, -13.), vec2((width - x - 8.).min(134.), 26.));
            let data_type = graph
                .attribute(id)
                .map_or(crate::graph::AttributeType::Float, |a| a.data_type);
            brush.falloff.shortcuts(ui, field, data_type);
            brush.falloff.button(ui, field, data_type);
            row += if body.width() > 660. {
                vec2(325., 0.)
            } else {
                vec2(0., 36.)
            };
        }
        if let Some(id) = edit
            && graph.attribute(id).is_none()
            && !graph.is_curve(id)
        {
            let p = ui.painter();
            let at = if head.width() >= 1164. {
                head.left_center() + vec2(786., 0.)
            } else {
                row
            };
            for (i, domain) in [Element::Vertex, Element::Edge, Element::Face]
                .into_iter()
                .enumerate()
            {
                let left = at + vec2(i as f32 * 72., 0.);
                let area = Rect::from_center_size(left + vec2(35., 0.), vec2(70., 26.));
                let mode = hit(ui, area, ("element", i)).on_hover_text(format!(
                    "{} select  ({})",
                    domain.name(),
                    i + 1
                ));
                let active = objects.domain(id) == domain;
                p.rect_filled(
                    area,
                    4,
                    if active {
                        ACTIVE
                    } else if mode.hovered() {
                        HOVER
                    } else {
                        PANEL
                    },
                );
                label(
                    p,
                    left + vec2(8., 0.),
                    i + 1,
                    12.,
                    if active { PURPLE } else { MUTED },
                );
                label(
                    p,
                    left + vec2(23., 0.),
                    domain.name(),
                    13.,
                    if active { TEXT } else { LABEL },
                );
                if mode.clicked() {
                    objects.switch(graph, &scene, id, domain);
                    ui.ctx().request_repaint();
                }
            }
        }
        let axis_y = if painting && body.width() < 510. {
            154. + wrap_y
        } else if body.width() < 510. {
            124.
        } else {
            60.
        };
        if body.width() >= 380. && body.height() >= axis_y + 50. {
            self.orientation(ui, &p, body.right_top() + vec2(-60., axis_y));
        }

        objects.overlays.performance(&p, body);
        if show_stats {
            let (v, t) = (
                scene.counts().0 as usize - objects.hidden_vertices(),
                triangle_count,
            );
            let mut at = body.left_bottom() + vec2(16., -18.);
            let compact_stats = body.width() < 700.;
            let gap = if compact_stats { 7. } else { 10. };
            let stats = [
                (if compact_stats { "Verts" } else { "Vertices" }, v),
                ("Edges", edge_count),
                ("Faces", face_count),
                (if compact_stats { "Tris" } else { "Triangles" }, t),
            ];
            let curve_stats = [("Points", v), ("Splines", scene.parts.len())];
            let stats = if scene.parts.iter().all(|p| p.spline.is_some()) {
                curve_stats.as_slice()
            } else {
                stats.as_slice()
            };
            for (i, (name, count)) in stats.iter().enumerate() {
                if i > 0 {
                    divider(&p, at.x + gap, at.y);
                    at.x += gap * 2.;
                }
                at.x = label(&p, at, format!("{name}  {count}"), 13., LABEL).right();
            }
        } else if scene.parts.is_empty() {
            p.text(
                body.center(),
                Align2::CENTER_CENTER,
                if sculpt.is_some() {
                    "Connect a mesh to sculpt"
                } else if selected
                    .last()
                    .and_then(|&id| graph.get(id))
                    .is_some_and(|n| n.empty_curve())
                {
                    "Add a spline in Node Properties"
                } else if selected.last().is_some_and(|&id| graph.is_curve(id)) {
                    "No visible curve"
                } else {
                    "No visible mesh"
                },
                FontId::proportional(16.),
                LABEL,
            );
        }
        if let Some((message, until)) = objects.edit_warning {
            if (sculpt.is_none() && (edit.is_none() || painting))
                || objects.busy()
                || ui.input(|i| i.time >= until || (sculpt.is_none() && i.pointer.any_pressed()))
            {
                objects.edit_warning = None;
            } else {
                let center = body.center_bottom() - vec2(0., 52.);
                let text = p.layout(
                    message.into(),
                    FontId::proportional(14.),
                    PINK,
                    body.width() - 48.,
                );
                let rect = Rect::from_center_size(center, text.size());
                p.rect_filled(rect.expand2(vec2(12., 7.)), 6, BAR);
                p.galley(rect.min, text, PINK);
            }
        }
        if owns_tools && let Some(menu) = objects.pie.take() {
            menu.show(ui, body, graph, objects);
        }
        if owns_tools && let Some(menu) = objects.edit_menu.take() {
            menu.show(ui, body, graph, selected, objects);
        }
    }

    fn orientation(&mut self, ui: &Ui, p: &Painter, center: Pos2) {
        let (right, up, back) = self.axes();
        let mut axes = [
            (
                Vec3::X,
                "X",
                Color32::from_rgb(240, 103, 122),
                FRAC_PI_2,
                0.,
            ),
            (
                Vec3::Y,
                "Y",
                Color32::from_rgb(125, 215, 132),
                std::f32::consts::PI,
                0.,
            ),
            (Vec3::Z, "Z", BLUE, 0., FRAC_PI_2),
        ];
        axes.sort_by(|a, b| back.dot(a.0).total_cmp(&back.dot(b.0)));
        for (axis, name, color, yaw, pitch) in axes {
            let offset = vec2(right.dot(axis), -up.dot(axis)) * 35.;
            let to = center + offset;
            p.line_segment(
                [center - offset, center],
                Stroke::new(1.5, color.gamma_multiply(0.48)),
            );
            p.circle_filled(center - offset, 3.8, color.gamma_multiply(0.65));
            p.line_segment([center, to], Stroke::new(2., color));
            let response = hit(
                ui,
                Rect::from_center_size(to, Vec2::splat(21.)),
                ("gizmo", name),
            );
            p.circle_filled(to, 10., if response.hovered() { TEXT } else { color });
            p.text(
                to,
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(13.),
                BAR,
            );
            if response.clicked() {
                self.free_view();
                self.yaw = yaw;
                self.pitch = pitch;
            }
        }
    }
}

#[cfg(test)]
#[test]
fn orthographic_zoom_keeps_front_geometry_visible_and_pickable() {
    use crate::{
        geometry::{Mesh, Primitive},
        graph::Part,
    };
    use std::sync::Arc;
    let mut scene = Scene::default();
    for (id, y) in [(1, 0.), (2, -3.)] {
        let mut part = Part::new(id, id, vec![], Primitive::CUBE, Default::default());
        part.model = Mat4::from_translation(Vec3::Y * y);
        scene.parts.push(part);
    }
    let mesh = Arc::new(Mesh::join(&[Primitive::CUBE, Primitive::CUBE]));
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(900., 700.));
    for distance in [10., 0.25, 0.001] {
        let camera = Viewport {
            target: Vec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            ortho: true,
            distance,
            ..Default::default()
        };
        let view = camera.view(rect);
        let picker = pick::Picker::new(&view, &scene, mesh.clone());
        assert_eq!(picker.object(rect.center()), Some(2));
    }
}
