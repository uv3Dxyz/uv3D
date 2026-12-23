mod bezier;
mod controls;
mod cut;
mod edit_menu;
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
mod selection;
mod smooth;
mod snap;
mod topology;
mod uv;
mod visibility;
use eframe::egui::*;
use glam::{Mat4, Vec3};
pub use objects::{Mode, Objects, SavedTools};
pub(crate) use paint::Brush;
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
    yaw: f32,
    pitch: f32,
    distance: f32,
    target: Vec3,
    ortho: bool,
    grid: bool,
    wire: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            yaw: 0.22,
            pitch: 0.255,
            distance: 9.4,
            target: Vec3::Z * 0.30,
            ortho: false,
            grid: true,
            wire: false,
        }
    }
}

impl Viewport {
    pub fn validate(&self) -> Result<(), &'static str> {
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

    fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let back = Vec3::new(sy * cp, -cy * cp, sp);
        let right = Vec3::new(cy, sy, 0.);
        (right, back.cross(right), back)
    }

    fn frame(&mut self, scene: &Scene, aspect: f32) {
        let Some((center, radius)) = scene.bounds() else {
            return;
        };
        self.target = center;
        self.distance =
            (radius * 1.1 / ((Self::FOV * 0.5).sin() * aspect.min(1.))).clamp(0.001, 1e7);
    }

    fn view(&self, body: Rect) -> View {
        let aspect = body.aspect_ratio();
        let (right, up, back) = self.axes();
        let far = (self.distance * 4.).max(500.);
        let (proj, origin) = if self.ortho {
            // Orthographic zoom changes the field width. Center the depth
            // range on the target so zooming in cannot slice through the front.
            let h = self.distance * (Self::FOV * 0.5).tan();
            (
                Mat4::orthographic_rh(-h * aspect, h * aspect, -h, h, -far, far),
                self.target,
            )
        } else {
            let near = (self.distance * 0.001)
                .min(0.01)
                .max(self.distance * 0.00005);
            (
                Mat4::perspective_rh(Self::FOV, aspect, near, far),
                self.target + back * self.distance,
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
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
    ) {
        if let Some(&id) = selected.last()
            && graph
                .get(id)
                .is_some_and(|node| matches!(node.kind, Kind::Uv(_)))
        {
            objects.pairs = None;
            objects.preview_output = None;
            uv::show(ui, rect, graph, id, objects);
            return;
        }
        objects.uv = None;
        let compact = rect.width() < 580.;
        let head = header(
            ui,
            rect,
            Icon::Cube,
            if compact { "" } else { "3D Viewport" },
        );
        let body = Rect::from_min_max(head.left_bottom(), rect.max);
        if let Some(id) = selected
            .last()
            .copied()
            .filter(|&id| graph.get(id).is_some_and(|n| n.kind.point_pairs()))
        {
            objects.preview_output = None;
            pairs::show(ui, head, body, graph, id, objects);
            return;
        }
        objects.pairs = None;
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
            && ui.rect_contains_pointer(body)
            && !ui.ctx().egui_wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
            && ui.input(|i| !i.pointer.any_down())
            && let Some(&id) = selected.last()
        {
            if mode_pie::shortcut(ui) {
                let modes = Mode::available(graph, id);
                if !modes.is_empty()
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                {
                    objects.pie = Some(mode_pie::ModePie::new(id, pos));
                    ui.ctx().request_repaint();
                }
            } else if graph.is_curve(id) || graph.get(id).is_some_and(|n| n.bone()) {
                // Topology shortcuts below operate on meshes only.
            } else if ui.input(|i| pressed_once(i, Key::R, Modifiers::CTRL))
                && graph.get(id).is_some_and(|node| node.mesh())
            {
                objects.begin_cut(id, false);
            } else if objects.mode(id) == Mode::Edit
                && let Some(action) = ui.input(edit_menu::Action::shortcut)
            {
                action.apply(ui.ctx(), graph, id, selected, objects);
            } else if objects.mode(id) == Mode::Edit
                && let Some(menu) = edit_menu::EditMenu::shortcut(ui, id, objects.domain(id))
            {
                objects.edit_menu = Some(menu);
                ui.ctx().request_repaint();
            } else if objects.mode(id) == Mode::Edit
                && let Some(kind) = ui.input(|i| {
                    if pressed_once(i, Key::E, Modifiers::NONE) {
                        Some(Kind::Extrude(Default::default()))
                    } else if pressed_once(i, Key::I, Modifiers::NONE) {
                        Some(Kind::Inset(Default::default()))
                    } else if pressed_once(i, Key::B, Modifiers::CTRL)
                        || pressed_once(i, Key::B, Modifiers::COMMAND)
                    {
                        Some(Kind::Bevel(Default::default()))
                    } else {
                        None
                    }
                })
                && let Some(pos) = ui.ctx().pointer_interact_pos()
            {
                objects.modeling =
                    model_tool::Preview::begin(graph, objects, id, kind, &self.view(body), pos);
            }
        }
        if let Some(preview) = objects.modeling.take() {
            if !selected.is_empty() && !modal_cancelled(ui.ctx()) {
                self.model_preview(ui, [head, body], graph, selected, objects, preview);
                return;
            }
            // Render the original scene immediately on cancellation.
            ui.ctx().request_repaint();
        }
        if let Some(mut cut) = objects.cut.take() {
            if !self.pick_cut(ui, [head, body], graph, selected, objects, &mut cut) {
                objects.cut = Some(cut);
            }
            return;
        }
        let p = ui.painter();
        let y = head.center().y;
        let start = if compact { 42. } else { 133. };
        divider(p, head.left() + start, y);
        let projection = hit(
            ui,
            Rect::from_center_size(head.left_center() + vec2(start + 62., 0.), vec2(112., 28.)),
            "projection",
        );
        let color = highlight(p, &projection, false);
        label(
            p,
            projection.rect.left_center() + vec2(8., 0.),
            if self.ortho {
                "Orthographic"
            } else {
                "Perspective"
            },
            14.,
            color,
        );
        Icon::Down.draw(
            p,
            projection.rect.right_center() - vec2(13., 0.),
            14.,
            color,
        );
        Popup::menu(&projection).show(|ui| {
            ui.selectable_value(&mut self.ortho, false, "Perspective");
            ui.selectable_value(&mut self.ortho, true, "Orthographic");
        });

        let filter_id = objects.preview_output.or_else(|| {
            selected.last().copied().filter(|&id| {
                graph
                    .get(id)
                    .is_some_and(|node| node.kind.attribute_filter())
            })
        });
        let active = selected.last().copied().filter(|&id| {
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
        let mode_rect =
            Rect::from_center_size(head.left_center() + vec2(start + 185., 0.), vec2(122., 28.));
        if filter_id.is_some() {
            label(
                p,
                mode_rect.left_center() + vec2(9., 0.),
                "Preview",
                14.,
                MUTED,
            );
        } else {
            let button = hit(ui, mode_rect, "object mode").on_hover_text(
                if is_attribute && !editable && active.is_some_and(|id| graph.is_curve(id)) {
                    "Connect a curve to the input."
                } else if is_attribute && !editable {
                    "Connect a mesh to the green input."
                } else if active.is_some() {
                    "Switch mode  (Tab)   •   Mode pie  (Ctrl+Tab)"
                } else {
                    "Select an object to edit it"
                },
            );
            let color = highlight(p, &button, editing);
            label(
                p,
                button.rect.left_center() + vec2(9., 0.),
                mode.name(),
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
            && ui.rect_contains_pointer(rect)
            && !Popup::is_any_open(ui.ctx())
            && !ui.ctx().text_edit_focused();
        let snap_toggle = !objects.menu_open()
            && (objects.busy() || shortcuts)
            && objects.adjustment.is_none()
            && ui.input_mut(|i| {
                pressed_once(i, Key::Tab, Modifiers::SHIFT)
                    && i.consume_key(Modifiers::SHIFT, Key::Tab)
            });
        if snap_toggle {
            objects.snapping.enabled = !objects.snapping.enabled;
            ui.ctx().request_repaint();
        }
        let mode_toggle = shortcuts
            && ui.rect_contains_pointer(body)
            && ui.input_mut(|i| {
                !i.pointer.any_down()
                    && !i.modifiers.any()
                    && i.consume_key(Modifiers::NONE, Key::Tab)
            });
        if snap_toggle || mode_toggle {
            ui.memory_mut(|m| {
                m.move_focus(FocusDirection::None);
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            if mode_toggle && editable {
                next = if editing { Mode::Object } else { Mode::Edit };
            }
        }
        if next != mode
            && let Some(id) = active
        {
            objects.set_mode(graph, id, next);
            ui.ctx().request_repaint();
        }
        let edit = active.filter(|&id| editable && objects.editing(id));
        let attribute = edit.filter(|_| is_attribute);
        let painting = attribute.is_some() && next == Mode::Paint;
        let pivot_edit = edit.is_some_and(|id| {
            matches!(
                graph.get(id).unwrap().kind,
                Kind::Transform(_) | Kind::Bone(_)
            )
        });
        let bone_edit = edit.is_some_and(|id| graph.get(id).unwrap().bone());
        let proportional = filter_id.is_none()
            && attribute.is_none()
            && !pivot_edit
            && !selected
                .iter()
                .any(|&id| graph.get(id).is_some_and(|n| n.bone()));
        if proportional && shortcuts && !objects.busy() {
            ui.input(|i| {
                for event in &i.events {
                    objects
                        .settings
                        .proportional
                        .shortcut(event, edit.is_some());
                }
            });
        }
        let loop_cut = active.is_some_and(|id| {
            let node = graph.get(id).unwrap();
            (node.visible || edit == Some(id)) && matches!(node.kind, Kind::LoopCut(_))
        });
        let mut scene = graph.models.preview(|| {
            if let Some(pin) = objects.preview_output {
                graph.attribute_preview(pin)
            } else {
                graph.interaction_scene(edit.or(filter_id), selected.iter().copied(), &[])
            }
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
            && ui.rect_contains_pointer(body)
            && ui.input(|i| !i.pointer.any_down() && pressed_once(i, Key::K, Modifiers::NONE))
        {
            objects.toggle_expose();
        }
        let pos = |dx| head.right_center() - vec2(dx, 0.);
        if tool(
            ui,
            pos(141.),
            Icon::Grid,
            "Toggle grid  (Shift+G)",
            self.grid,
        )
        .clicked()
        {
            self.grid = !self.grid;
        }
        if !painting {
            let button = tool(
                ui,
                pos(110.),
                Icon::Xray,
                "X-Ray · Select through meshes  (Alt+Z)",
                objects.selection.xray,
            );
            let toggle = shortcuts
                && !objects.busy()
                && ui.input(|i| !i.pointer.any_down() && pressed_once(i, Key::Z, Modifiers::ALT));
            if button.clicked() || toggle {
                objects.selection.xray = !objects.selection.xray;
                ui.ctx().request_repaint();
            }
        }
        let xray = objects.selection.xray && !painting;
        if tool(ui, pos(79.), Icon::Solid, "Solid shading", !self.wire).clicked() {
            self.wire = false;
        }
        if tool(ui, pos(48.), Icon::Cube, "Wire overlay  (W)", self.wire).clicked() {
            self.wire = true;
        }
        let fit_hint = if edit.is_some() {
            "Frame visible geometry"
        } else {
            "Frame visible geometry  (F)"
        };
        let fit = tool(ui, pos(17.), Icon::Fit, fit_hint, false);
        let response = ui.interact(body, Id::unique("orbit"), Sense::click_and_drag());
        if ui
            .data_mut(|d| d.remove_temp::<bool>(Id::unique("frame imported mesh")))
            .unwrap_or(false)
            || fit.clicked()
            || (edit.is_none()
                && !matches!(
                    objects.selection.active,
                    selection::ViewportTool::Circle | selection::ViewportTool::Lasso
                )
                && response.double_clicked())
        {
            self.frame(&scene, aspect);
        }
        if response.hovered() && ui.is_enabled() {
            let shortcuts = !ui.ctx().egui_wants_keyboard_input();
            ui.input(|i| {
                self.distance =
                    (self.distance * (-i.smooth_scroll_delta().y * 0.0025).exp()).clamp(0.001, 1e7);
                if shortcuts && i.modifiers.shift_only() && i.key_pressed(Key::G) {
                    self.grid = !self.grid;
                }
                if !i.modifiers.any() && shortcuts {
                    if edit.is_none() && !objects.busy() && pressed_once(i, Key::F, Modifiers::NONE)
                    {
                        self.frame(&scene, aspect);
                    }
                    if i.key_pressed(Key::W) {
                        self.wire = !self.wire;
                    }
                }
            });
        }
        let delta = response.drag_delta();
        let interacting = objects.menu_open()
            || filter_id.is_none()
                && objects.interact(&response, &self.view(body), &mut scene, graph, selected);
        if !interacting && response.dragged_by(PointerButton::Middle) {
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
        let view = self.view(body);
        let back = self.axes().2;
        let eye = if self.ortho {
            back
        } else {
            self.target + back * self.distance
        };
        let overlays = objects.overlays.enabled;
        // Sparse meshes need visible vertex targets even in Paint Mode.
        let show_points = painting
            && edit.is_some_and(|id| objects.domain(id) == Element::Vertex)
            && (self.wire || scene.counts().0 <= 128);
        let visible_edit = edit.filter(|_| !bone_edit && overlays && (!painting || show_points));
        let filtered = filter_id.and_then(|id| graph.evaluated_attribute(id).ok());
        let preview = attribute
            .and_then(|id| graph.attribute(id))
            .or(filtered.as_deref())
            .filter(|a| a.visualization() != crate::graph::Visualization::Off);
        let mesh = objects.display_mesh(&scene, edit.filter(|_| !painting), preview);
        let hidden_count = objects.hidden_count();
        let edge_count = mesh.edges.len() / 2;
        let face_count = mesh.faces.len();
        let triangle_count = mesh.indices.len() / 3;
        renderer::paint(
            &p,
            body,
            &scene,
            mesh,
            renderer::Display {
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
                    selected
                } else {
                    &[]
                },
                edit: visible_edit,
                domain: visible_edit.map(|id| objects.domain(id)).or_else(|| {
                    preview
                        .filter(|a| a.domain == Element::Edge)
                        .map(|a| a.domain)
                }),
            },
        );
        if filter_id.is_none() {
            objects.overlay(&p, &view, &scene, selected, graph);
        }
        let menus_in_header = head.width() >= 930.;
        let menus = if menus_in_header {
            head.left_center() + vec2(420., 0.)
        } else {
            let at = body.left_top() + vec2(12., 52.);
            p.rect_filled(
                Rect::from_min_size(at - vec2(4., 18.), vec2(397., 36.)),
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
        if let Some(id) = attribute {
            let a = graph.attribute(id).unwrap();
            let brush = objects.brushes.get_mut(&id).unwrap();
            brush.menu(ui, menus, a, painting, &mut objects.typed_values, id);
            if let Some(control) = &objects.adjustment {
                control.show(&p, *brush);
            } else if painting && objects.pie.is_none() {
                let brush = *brush;
                if brush.symmetry.contains(&true)
                    && (paint::over_canvas(&response) || objects.busy())
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                    && let Some(hit) = objects.paint_picker(&scene, &view).surface(pos)
                {
                    brush.mirror_cursors(&p, &scene, &view, hit);
                }
                brush.cursor(&p, &response, a.data_type, objects.busy());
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
            objects
                .snapping
                .menu(ui, left + vec2(290., 0.), objects.busy());
        }
        let overlay_x = if !menus_in_header && attribute.is_none() && filter_id.is_none() {
            345.
        } else {
            316.
        };
        objects.overlays.menu(ui, menus + vec2(overlay_x, 0.));
        let extra_row = !menus_in_header && edit.is_some();
        let tools = body.left_top() + vec2(30., if extra_row { 128. } else { 94. });
        if filter_id.is_none() && attribute.is_none() {
            objects
                .gizmo
                .toolbar(ui, tools, &mut objects.selection.active, pivot_edit);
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
                .toolbar(ui, tools + vec2(0., offset), edit.is_some());
            if expose {
                let at = tools + vec2(0., offset + 142.);
                p.rect_filled(Rect::from_center_size(at, vec2(37., 39.)), 7, BAR);
                if tool(
                    ui,
                    at,
                    Icon::ExposeKnots,
                    "Expose NURBS knots  (K)",
                    objects.selection.active == selection::ViewportTool::Expose,
                )
                .clicked()
                {
                    objects.toggle_expose();
                    ui.ctx().request_repaint();
                }
            }
            if !objects.busy() || objects.selecting() {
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
            } else if edit == Some(node.id) {
                let info = if node.visible {
                    ""
                } else {
                    "   •   Local preview"
                };
                if pivot_edit && objects.count() == 0 {
                    format!("{}   •   Edit Pivot{info}", node.name)
                } else {
                    let mode = if pivot_edit {
                        "Edit Pivot"
                    } else if graph.is_curve(node.id) {
                        "Point"
                    } else {
                        objects.domain(node.id).name()
                    };
                    format!(
                        "{}   •   {mode}   •   {} selected{info}",
                        node.name,
                        objects.count()
                    )
                }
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
        let mut row = body.left_top() + vec2(12., if extra_row { 86. } else { 52. });
        if painting && let Some(id) = attribute {
            let brush = objects.brushes.get_mut(&id).unwrap();
            p.rect_filled(
                Rect::from_min_size(row - vec2(4., 17.), vec2(318., 34.)),
                6,
                BAR,
            );
            label(&p, row + vec2(5., 0.), "Symmetry", 13., LABEL);
            brush.symmetry_buttons(
                ui,
                Rect::from_min_size(row + vec2(74., -13.), vec2(94., 26.)),
            );
            let field = Rect::from_min_size(row + vec2(176., -13.), vec2(134., 26.));
            let data_type = graph.attribute(id).unwrap().data_type;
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
            && !bone_edit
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
        self.orientation(ui, &p, body.right_top() + vec2(-60., 60.));

        objects.overlays.performance(&p, body);
        if overlays && objects.overlays.statistics && !scene.parts.is_empty() {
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
                if selected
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
            if edit.is_none()
                || painting
                || objects.busy()
                || ui.input(|i| i.time >= until || i.pointer.any_pressed())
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
        if let Some(menu) = objects.pie.take() {
            menu.show(ui, body, graph, objects);
        }
        if let Some(menu) = objects.edit_menu.take() {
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
