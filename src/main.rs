#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod addons;
mod attribute_file;
mod curve;
mod driver_editor;
mod files;
mod geometry;
mod graph;
mod keymap;
mod material;
mod mesh_tools;
mod modeling;
mod modifiers;
mod nodes;
mod obj;
mod panels;
mod parameter;
mod performance;
mod project;
#[cfg(windows)]
mod project_files;
mod properties;
mod render;
mod renderer;
#[cfg(test)]
mod tests;
mod timeline;
mod ui;
mod viewport;

use crate::keymap::Action as Shortcut;
use eframe::{
    egui::{self, *},
    egui_wgpu,
};
use graph::{Graph, NodeId};
use nodes::NodeEditor;
use panels::{Editor, Layouts};
use project::{ProjectAction, ProjectSession};
use ui::*;
use viewport::{Objects, Viewport};

fn main() -> eframe::Result {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--register-project-files"))
    {
        return project_files::register().map_err(|e| eframe::Error::AppCreation(Box::new(e)));
    }
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    renderer::configure_buffers(&mut setup);
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1440., 920.])
            .with_min_inner_size([940., 620.])
            .with_icon(ui::window_icon()),
        centered: true,
        multisampling: renderer::SAMPLES,
        depth_buffer: renderer::DEPTH_BITS,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "uv3D",
        options,
        Box::new(|cc| {
            let state = cc
                .wgpu_render_state
                .as_ref()
                .expect("Vulkan renderer required");
            let gpu = state.adapter.get_info();
            eprintln!("uv3D running on {:?} – {}", gpu.backend, gpu.name);
            renderer::install(state);
            ui::style(&cc.egui_ctx);
            keymap::startup(&cc.egui_ctx);
            addons::startup(&cc.egui_ctx);
            let mut studio = Studio {
                performance: performance::Performance::desktop(),
                project: ProjectSession::desktop(),
                gpu: gpu.name,
                selected: vec![1],
                ..Default::default()
            };
            if let Some(action) = std::env::args_os().nth(1).and_then(ProjectAction::startup) {
                studio.project_action(action, &cc.egui_ctx);
            }
            Ok(Box::new(studio))
        }),
    )
}

#[derive(Default, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum Workspace {
    #[default]
    Layout,
    Viewport,
    Nodes,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Studio {
    #[serde(skip)]
    renders: render::Session,
    #[serde(skip)]
    commands: keymap::search::Search,
    #[serde(skip)]
    performance: performance::Performance,
    #[serde(skip)]
    driver_editors: std::collections::BTreeMap<u32, driver_editor::View>,
    #[serde(skip)]
    playback: timeline::Playback,
    #[serde(skip)]
    key_clipboard: timeline::KeyClipboard,
    #[serde(skip)]
    material_editor: Option<material::Editor>,
    #[serde(skip)]
    mesh_tools: mesh_tools::Tools,
    #[serde(skip)]
    project: ProjectSession,
    #[serde(skip)]
    rename: properties::Rename,
    graph: Graph,
    // Click order determines the active node shown in the properties panel.
    selected: Vec<NodeId>,
    #[serde(skip)]
    history: egui::util::undoer::Undoer<Graph>,
    camera: Viewport,
    objects: Objects,
    editor: NodeEditor,
    workspace: Workspace,
    #[serde(skip)]
    maximized: Option<panels::Pane>,
    #[serde(skip)]
    scroll_panel: Option<(Workspace, panels::Pane)>,
    #[serde(default)]
    layouts: Layouts,
    #[serde(default)]
    extra_editors: std::collections::BTreeMap<u32, NodeEditor>,
    sidebar_width: Option<f32>,
    editor_fraction: Option<f32>,
    #[serde(skip)]
    gpu: String,
    #[serde(skip)]
    help: bool,
}

impl Studio {
    fn reset_layout(&mut self) {
        self.maximized = None;
        self.workspace = Workspace::Layout;
        self.layouts = Layouts::default();
        self.extra_editors.clear();
        self.sidebar_width = None;
        self.editor_fraction = None;
        self.editor.reset_view();
    }

    fn history_step(&mut self, redo: bool) {
        let previous = if redo {
            self.history.redo(&self.graph)
        } else {
            self.history.undo(&self.graph)
        };
        if let Some(graph) = previous {
            let changed_count = self.graph.nodes.len() != graph.nodes.len();
            if changed_count {
                let restored: Vec<_> = graph
                    .nodes
                    .iter()
                    .filter(|node| self.graph.get(node.id).is_none())
                    .map(|node| node.id)
                    .collect();
                let viewport_layers: Vec<_> = restored
                    .iter()
                    .copied()
                    .filter(|&id| graph.get(id).is_some_and(|n| n.viewport_transform))
                    .collect();
                if redo && !viewport_layers.is_empty() {
                    for id in &mut self.selected {
                        let source = self.graph.transform_output(*id);
                        if let Some(&output) = viewport_layers.iter().find(|&&layer| {
                            graph.get(layer).unwrap().primary_input() == Some(source)
                        }) {
                            self.objects.inherit_mode(*id, output);
                            *id = output;
                        }
                    }
                } else if !restored.is_empty() {
                    self.selected = restored;
                    if let Some(&id) = self.selected.last()
                        && let Some(n) = graph.get(id)
                        && matches!(n.kind, graph::Kind::Transform(_))
                        && let Some(parent) = n.primary_input()
                    {
                        self.objects.inherit_mode(parent, id);
                    }
                    if let Some(&id) = self.selected.last()
                        && let Some(n) = graph.get(id)
                        && n.kind.masked_modifier()
                        && let [Some(parent), Some(mask)] = n.inputs.as_slice()
                        && self.selected.contains(mask)
                    {
                        if matches!(n.kind, graph::Kind::MeshToCurve) {
                            self.objects.set_mode(graph, id, viewport::Mode::Object);
                        } else if !matches!(n.kind, graph::Kind::Transform(_))
                            && self.objects.editing(*parent)
                        {
                            self.objects.select_model_result(graph, id);
                        }
                        self.selected = vec![id];
                    }
                } else {
                    for id in &mut self.selected {
                        if graph.get(*id).is_none()
                            && let Some(node) = self.graph.get(*id)
                            && node.kind.masked_modifier()
                            && let Some(source) = node.primary_input()
                        {
                            *id = source;
                        }
                    }
                }
            }
            if let Some(&id) = self.selected.last()
                && self.objects.mode(id) == viewport::Mode::Edit
                && self.objects.domain(id) == graph::Element::Face
                && let (Some(a), Some(b)) = (self.graph.get(id), graph.get(id))
                && b.kind.tracks_face_selection()
                && a.kind != b.kind
            {
                self.objects.select_model_result(graph, id);
            }
            let frame = self.graph.timeline.frame;
            self.graph.clone_from(graph);
            self.playback = timeline::Playback::default();
            if self.graph.timeline.frame != frame {
                self.graph.seek(frame);
            }
            if changed_count {
                self.reset_node_views();
            }
            self.selected.retain(|&id| self.graph.get(id).is_some());
        }
    }

    fn delete(&mut self) {
        if let Some(editor) = &mut self.material_editor {
            editor.delete = true;
            return;
        }
        self.graph.remove(&self.selected);
        self.selected.clear();
    }

    fn toolbar(&mut self, ui: &Ui, rect: Rect, frame: &mut eframe::Frame) -> Option<ProjectAction> {
        let p = ui.painter();
        p.rect_filled(rect, 0, BAR);
        let y = rect.center().y;
        let logo = rect.left_center() + vec2(27., 0.);
        draw_logo(p, logo);
        label(p, logo + vec2(21., 0.), "uv3D", 20., TEXT);
        divider(p, rect.left() + 113., y);
        let menu = |offset, width, text: &str| {
            let res = hit(
                ui,
                Rect::from_center_size(rect.left_center() + vec2(offset, 0.), vec2(width, 28.)),
                text,
            );
            let col = highlight(p, &res, false);
            p.text(
                res.rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(14.),
                col,
            );
            Popup::menu(&res)
        };
        let mut action = None;
        menu(143., 40., "File").show(|ui| {
            for (name, shortcut, command) in [
                ("New Project", Shortcut::NewProject, ProjectAction::New),
                ("Open Project…", Shortcut::OpenProject, ProjectAction::Open),
            ] {
                if shortcut.menu(ui, Button::new(name), true) {
                    action = Some(command);
                    ui.close();
                }
            }
            if let Some(recent) = self.project.recent_menu(ui) {
                action = Some(recent);
                ui.close();
            }
            if let Some(copy) = self.recovery_menu(ui) {
                action = Some(copy);
                ui.close();
            }
            if let Some(cmd) = self.version_menu(ui) {
                action = Some(cmd);
                ui.close();
            }
            if Shortcut::MissingAssets.menu(ui, Button::new("Missing Assets…"), true) {
                self.open_assets();
                ui.close();
            }
            self.exchange_menu(ui);
            if Shortcut::Addons.menu(ui, Button::new("Add-ons…"), true) {
                addons::open(ui.ctx());
                ui.close();
            }
            ui.separator();
            for (name, shortcut, command) in [
                ("Save", Shortcut::Save, ProjectAction::Save),
                ("Save As…", Shortcut::SaveAs, ProjectAction::SaveAs),
            ] {
                if shortcut.menu(ui, Button::new(name), true) {
                    action = Some(command);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Quit").clicked() {
                action = Some(ProjectAction::Quit);
                ui.close();
            }
        });
        menu(193., 56., "Scene").show(|ui| {
            for (key, name, cmd) in [
                (
                    Shortcut::RenderImage,
                    "Render Image",
                    render::Request::Still(None),
                ),
                (
                    Shortcut::RenderAnimation,
                    "Render Animation",
                    render::Request::Animation(None),
                ),
                (
                    Shortcut::CancelRender,
                    "Cancel Render",
                    render::Request::Cancel,
                ),
            ] {
                if key.menu(
                    ui,
                    Button::new(name),
                    self.renders.busy() == matches!(cmd, render::Request::Cancel),
                ) {
                    render::request(ui.ctx(), cmd);
                    ui.close();
                }
            }
            ui.separator();
            self.mesh_tools_menu(ui);
            ui.separator();
            if ui.button("Reset demo scene").clicked() {
                self.graph = Graph::default();
                self.playback = Default::default();
                self.key_clipboard = Default::default();
                self.camera = Viewport::default();
                self.reset_extra_cameras();
                self.objects = Objects::default();
                self.reset_node_views();
                self.selected = vec![1];
            }
            if ui.button("Clear graph").clicked() {
                self.graph.clear();
                self.playback = Default::default();
                self.key_clipboard = Default::default();
                self.selected.clear();
                self.reset_node_views();
            }
            ui.separator();
            if ui.button("Quit").clicked() {
                action = Some(ProjectAction::Quit);
                ui.close();
            }
        });
        menu(244., 44., "Edit").show(|ui| {
            if Shortcut::CommandSearch.menu(ui, Button::new("Command Search…"), true) {
                self.commands.open = true;
                ui.close();
            }
            ui.separator();
            if Shortcut::Undo.menu(ui, Button::new("Undo"), self.history.has_undo(&self.graph)) {
                self.history_step(false);
            }
            if Shortcut::Redo.menu(ui, Button::new("Redo"), self.history.has_redo(&self.graph)) {
                self.history_step(true);
            }
            ui.separator();
            if Shortcut::Duplicate.menu(
                ui,
                Button::new("Duplicate selection"),
                self.has_panel(Editor::Nodes) && self.has_selected_nodes(),
            ) {
                self.duplicate_nodes(ui);
            }
            if Shortcut::Delete.menu(
                ui,
                Button::new("Delete selection"),
                self.has_selected_nodes(),
            ) {
                self.delete();
            }
            ui.separator();
            if Shortcut::Preferences.menu(ui, Button::new("Keymap…"), true) {
                keymap::open(ui.ctx());
                ui.close();
            }
        });
        menu(292., 50., "View").show(|ui| {
            if Shortcut::RenderViewer.menu(ui,Button::selectable(self.has_panel(Editor::RenderViewer),"Render Viewer"),true) {
                render::request(ui.ctx(),render::Request::Toggle);
                ui.close();
            }
            if Shortcut::Profiler.menu(ui, Button::selectable(self.has_panel(Editor::Profiler), "Performance Profiler"), true) {
                self.toggle_animation_panel(Editor::Profiler);
                ui.close();
            }
            for (panel, name, key) in [
                (Editor::Drivers, "Driver Editor", Shortcut::ShowDrivers),
                (Editor::Curves, "Graph Editor", Shortcut::ShowGraph),
                (Editor::Timeline, "Timeline", Shortcut::ShowTimeline),
            ] {
                if key.menu(ui, Button::selectable(self.has_panel(panel), name), true) {
                    self.toggle_animation_panel(panel);
                    ui.close();
                }
            }
            if Shortcut::ResetCamera.menu(ui, Button::new("Reset camera"), true) {
                self.camera = Viewport::default();
                self.reset_extra_cameras();
            }
            if Shortcut::ResetLayout.menu(ui, Button::new("Reset panel layout"), true) {
                self.reset_layout();
            }
            if let Some(mut surface)=frame.wgpu_surface_config() {
                ui.separator();
                let mut vsync=surface.present_mode!=wgpu::PresentMode::AutoNoVsync;
                if ui.checkbox(&mut vsync, "VSync")
                    .on_hover_text("Sync frames to your display. Turn off to uncap rendering where supported. This may cause screen tearing.")
                    .changed()
                {
                    surface.present_mode=if vsync {wgpu::PresentMode::AutoVsync} else {wgpu::PresentMode::AutoNoVsync};
                    frame.set_wgpu_surface_config(surface);
                }
            }
        });
        let help = hit(
            ui,
            Rect::from_center_size(rect.left_center() + vec2(343., 0.), vec2(46., 28.)),
            "help",
        );
        let col = highlight(p, &help, self.help);
        p.text(
            help.rect.center(),
            Align2::CENTER_CENTER,
            "Help",
            FontId::proportional(14.),
            col,
        );
        if help.clicked() {
            self.help = !self.help;
        }

        let center_x = rect.center().x.max(rect.left() + 525.);
        for (dx, w, icon, text, space) in [
            (-96., 92., Icon::Layout, "Layout", Workspace::Layout),
            (5., 106., Icon::Cube, "Viewport", Workspace::Viewport),
            (105., 90., Icon::Graph, "Nodes", Workspace::Nodes),
        ] {
            let r = Rect::from_center_size(pos2(center_x + dx, y), vec2(w, 30.));
            let res = hit(ui, r, text);
            let col = highlight(p, &res, self.workspace == space);
            icon.draw(p, r.left_center() + vec2(18., 0.), 16., col);
            label(p, r.left_center() + vec2(34., 0.), text, 14., col);
            if res.clicked() {
                self.maximized = None;
                self.workspace = space;
                if !self.has_panel(Editor::Nodes) {
                    self.material_editor = None;
                }
            }
        }
        if tool(
            ui,
            rect.right_center() - vec2(139., 0.),
            Icon::Timeline,
            &Shortcut::ShowTimeline.tooltip(ui.ctx(), "Toggle timeline"),
            self.has_panel(Editor::Timeline),
        )
        .clicked()
        {
            self.toggle_timeline();
        }
        for (redo, icon, dx, title, enabled) in [
            (
                false,
                Icon::Undo,
                101.,
                Shortcut::Undo.tooltip(ui.ctx(), "Undo"),
                self.history.has_undo(&self.graph),
            ),
            (
                true,
                Icon::Redo,
                67.,
                Shortcut::Redo.tooltip(ui.ctx(), "Redo"),
                self.history.has_redo(&self.graph),
            ),
        ] {
            let at = rect.right_center() - vec2(dx, 0.);
            if enabled {
                if tool(ui, at, icon, &title, false).clicked() {
                    self.history_step(redo);
                }
            } else {
                icon.draw(p, at, 17., Color32::from_gray(95));
            }
        }
        divider(p, rect.right() - 46., y);
        if tool(
            ui,
            rect.right_center() - vec2(24., 0.),
            Icon::Reset,
            "Reset panel layout",
            false,
        )
        .clicked()
        {
            self.reset_layout();
        }
        action
    }

    fn status(&self, ui: &Ui, rect: Rect, panel_hint: Option<&str>) {
        let p = ui.painter();
        p.rect_filled(rect, 0, BAR);
        let start = rect.left_center() + vec2(20., 0.);
        Icon::Mouse.draw(p, start, 14., MUTED);
        let operation = self
            .editor
            .cut_hint()
            .or_else(|| self.extra_editors.values().find_map(NodeEditor::cut_hint))
            .or_else(|| self.objects.hint());
        let key = |action: Shortcut| {
            let s = action.hint(ui.ctx());
            if s.is_empty() { "–".to_owned() } else { s }
        };
        let selection_hint = self.objects.selection.status(ui.ctx());
        let hints = if let Some(hint) = operation.as_deref() {
            hint
        } else if self.placing_nodes() {
            "Left click  Place nodes     •     Right click or Esc  Cancel"
        } else if let Some(hint) = panel_hint {
            hint
        } else if self
            .selected
            .last()
            .and_then(|&id| self.graph.get(id))
            .is_some_and(|node| matches!(node.kind, graph::Kind::Uv(_)))
        {
            &format!(
                "Shift + Click  Toggle     •     {}  Select all     •     {} {} {}  Transform     •     Ctrl  Snap     •     {}  Frame     •     {}  All UVs",
                key(Shortcut::UvSelect),
                key(Shortcut::UvMove),
                key(Shortcut::UvRotate),
                key(Shortcut::UvScale),
                key(Shortcut::UvFrame),
                key(Shortcut::UvHome)
            )
        } else if let Some(&id) = self.selected.last()
            && self.objects.pivot_edit(id)
        {
            &format!(
                "{}  Move pivot     •     {}  Rotate pivot     •     X Y Z  Lock axis",
                key(Shortcut::Move),
                key(Shortcut::Rotate)
            )
        } else if let Some(node) = self.selected.last().and_then(|&id| self.graph.get(id))
            && (node.bone()
                || node.camera()
                || (node.pose_node() && node.primary_input().is_none()))
        {
            &format!(
                "{}  Move     •     {}  Rotate     •     {}  Scale     •     {}",
                key(Shortcut::Move),
                key(Shortcut::Rotate),
                key(Shortcut::Scale),
                if node.bone() {
                    "Edit Rest Pose switches to the rest frame"
                } else if node.camera() {
                    "Camera View looks through this camera"
                } else {
                    "Edit Pivot moves the origin and axes"
                }
            )
        } else if self
            .selected
            .last()
            .and_then(|&id| self.graph.get(id))
            .is_some_and(|node| node.kind.attribute_filter())
        {
            &format!(
                "Middle drag  Orbit     •     Shift + Middle drag  Pan     •     Scroll  Zoom     •     {}  Frame preview",
                key(Shortcut::Frame)
            )
        } else if self
            .selected
            .last()
            .is_some_and(|&id| self.objects.mode(id) == viewport::Mode::Sculpt)
        {
            &format!(
                "Drag  Sculpt     •     Shift  Smooth     •     {}  Radius     •     {}  Strength     •     Esc  Cancel stroke     •     {}  Object Mode",
                key(Shortcut::Radius),
                key(Shortcut::Strength),
                key(Shortcut::ToggleMode)
            )
        } else if let Some(hint) = selection_hint.as_deref()
            && self
                .selected
                .last()
                .is_none_or(|&id| self.graph.attribute(id).is_none())
        {
            hint
        } else if let Some(&id) = self.selected.last()
            && self.graph.attribute(id).is_some()
        {
            match self.objects.mode(id) {
                viewport::Mode::Paint => &format!(
                    "Drag  Paint     •     Shift  Smooth     •     Ctrl  Erase     •     {}  Radius     •     {}  Strength",
                    key(Shortcut::Radius),
                    key(Shortcut::Strength)
                ),
                viewport::Mode::Edit => &format!(
                    "{}  Box    •    {}  Circle    •    {}  Lasso    •    {}  Linked    •    {}  Hide    •    {}  Assign    •    {}  Remove",
                    key(Shortcut::Box),
                    key(Shortcut::Circle),
                    key(Shortcut::EditLasso),
                    key(Shortcut::LinkedHover),
                    key(Shortcut::Hide),
                    key(Shortcut::AssignAttribute),
                    key(Shortcut::ClearAttribute)
                ),
                viewport::Mode::Object | viewport::Mode::Sculpt => {
                    "Choose Edit Mode to assign values or Paint Mode to brush them onto the input geometry."
                }
            }
        } else if self
            .selected
            .last()
            .is_some_and(|&id| self.graph.is_curve(id) && self.objects.editing(id))
        {
            &format!(
                "Click  Select point     •     Shift + Click  Extend     •     {}  Move     •     {}  Rotate     •     {}  Scale     •     {}  Object Mode",
                key(Shortcut::Move),
                key(Shortcut::Rotate),
                key(Shortcut::Scale),
                key(Shortcut::ToggleMode)
            )
        } else if self
            .selected
            .last()
            .is_some_and(|&id| self.objects.editing(id))
        {
            &format!(
                "{}  Fill   •   {}  Face menu   •   {}  Edge menu   •   {}  Extrude   •   {}  Inset   •   {}  Bevel   •   {}  Loop Cut   •   {}  Delete / Dissolve   •   {}  Merge   •   {}  Hide   •   {}  Reveal",
                key(Shortcut::Fill),
                key(Shortcut::Faces),
                key(Shortcut::Edges),
                key(Shortcut::Extrude),
                key(Shortcut::Inset),
                key(Shortcut::Bevel),
                key(Shortcut::LoopCut),
                key(Shortcut::Dissolve),
                key(Shortcut::Merge),
                key(Shortcut::Hide),
                key(Shortcut::Reveal)
            )
        } else {
            &format!(
                "Click  Select     •     {}  Move     •     {}  Rotate     •     {}  Scale     •     {}  Edit Mode",
                key(Shortcut::Move),
                key(Shortcut::Rotate),
                key(Shortcut::Scale),
                key(Shortcut::ToggleMode)
            )
        };
        let (hints, tint) = self.project.feedback(ui).unwrap_or((hints, MUTED));
        label(p, start + vec2(16., 0.), hints, 12.5, tint);
        let name = right(
            p,
            rect.right_center() - vec2(15., 0.),
            &self.gpu,
            12.5,
            MUTED,
        );
        divider(p, name.left() - 14., name.center().y);
        let vk = right(p, name.left_center() - vec2(28., 0.), "Vulkan", 12.5, LABEL);
        p.circle_filled(vk.left_center() - vec2(10., 0.), 3.5, MINT);
    }
}

impl eframe::App for Studio {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        // eframe can receive a close request while minimized, without running ui.
        if !self.project.closing
            && ctx.input(|i| i.viewport().close_requested())
            && (self.dirty() || self.project.pending.is_some() || self.rename.active())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let frame_start = std::time::Instant::now();
        self.renders.poll(&ctx);
        self.performance_begin(&ctx, frame);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, BORDER);
        if keymap::show(&ctx) {
            ui.disable();
            ui.set_opacity(1.);
        }
        if self.mesh_tools_ui(ui) {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            return;
        }
        let timeline = self.graph.timeline;
        let key_modal = self.playback.baking_fk() || self.update_key_transform(&ctx);
        self.advance_timeline(&ctx);
        let mut allow_key = false;
        let shortcuts = ui.is_enabled()
            && !key_modal
            && self.project.pending.is_none()
            && !self.objects.busy()
            && !self.placing_nodes()
            && !ctx.egui_wants_keyboard_input()
            && !Popup::is_any_open(&ctx)
            && !ui.input(|i| i.pointer.any_down());
        if self.command_search(ui, shortcuts) {
            ui.disable();
            ui.set_opacity(1.);
        } else if shortcuts {
            for (key, cmd) in [
                (Shortcut::RenderAnimation, render::Request::Animation(None)),
                (Shortcut::RenderImage, render::Request::Still(None)),
                (Shortcut::RenderViewer, render::Request::Toggle),
                (Shortcut::CancelRender, render::Request::Cancel),
            ] {
                if key.take(&ctx) {
                    render::request(&ctx, cmd);
                }
            }
            if self.renders.busy() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                render::request(&ctx, render::Request::Cancel);
            }
            if Shortcut::Profiler.take(&ctx) {
                self.toggle_animation_panel(Editor::Profiler);
            }
            if Shortcut::MissingAssets.take(&ctx) {
                self.open_assets();
            }
            if Shortcut::Undo.take(&ctx) {
                self.history_step(false);
            }
            if Shortcut::Redo.take(&ctx) {
                self.history_step(true);
            }
            if Shortcut::ResetCamera.take(&ctx) {
                self.camera = Viewport::default();
                self.reset_extra_cameras();
            }
            if Shortcut::ResetLayout.take(&ctx) {
                self.reset_layout();
            }
            if Shortcut::ShowTimeline.take(&ctx) {
                self.toggle_timeline();
            }
            if Shortcut::Addons.take(&ctx) {
                addons::open(&ctx);
            }
            if Shortcut::Preferences.take(&ctx) {
                keymap::open(&ctx);
            }
            let editing_mesh = self
                .selected
                .last()
                .is_some_and(|&id| self.objects.editing(id))
                && self.over_viewport(ui);
            if Shortcut::ShowGraph.take(&ctx) {
                self.toggle_animation_panel(Editor::Curves);
            }
            if Shortcut::ShowDrivers.take(&ctx) {
                self.toggle_animation_panel(Editor::Drivers);
            }
            let over_graph = self.over_animation(ui, Editor::Curves);
            let over_drivers = self.over_animation(ui, Editor::Drivers);
            let over_time = self.over_animation(ui, Editor::Timeline) || over_graph || over_drivers;
            allow_key = !editing_mesh
                && !over_graph
                && !over_drivers
                && (self.material_editor.is_none() || over_time);
            if !editing_mesh {
                self.time_shortcuts(&ctx, over_time);
            }
            if allow_key
                && self.over_viewport(ui)
                && self
                    .selected
                    .last()
                    .is_some_and(|&id| self.objects.mode(id) == viewport::Mode::Object)
            {
                self.key_viewport(&ctx);
            }
            if self.material_editor.is_none()
                && !over_time
                && self.has_panel(Editor::Nodes)
                && !self.selected.is_empty()
                && !editing_mesh
            {
                if Shortcut::Delete.pressed(&ctx)
                    && !self
                        .selected
                        .last()
                        .is_some_and(|&id| self.over_curve(ui, id))
                {
                    self.delete();
                } else if Shortcut::Duplicate.take(&ctx) {
                    self.duplicate_nodes(ui);
                }
            }
            if Shortcut::Help.take(&ctx) {
                self.help = !self.help;
            }
        }

        if key_modal
            || self.placing_nodes()
            || self.objects.busy()
            || self.project.pending.is_some()
        {
            // Modal placement owns the next click, including over sockets and other panels.
            ui.disable();
            ui.set_opacity(1.);
        }
        let (bar, panels, status) = Self::window_regions(full);
        let close_requested =
            !self.project.closing && ctx.input(|i| i.viewport().close_requested());
        if close_requested {
            self.editor
                .cancel_placement(&mut self.graph, &mut self.selected);
            for editor in self.extra_editors.values_mut() {
                editor.cancel_placement(&mut self.graph, &mut self.selected);
            }
            self.objects
                .end_interaction(&mut self.graph, &mut self.selected);
        }
        let action = self.toolbar(ui, bar, frame).or_else(|| {
            if key_modal {
                None
            } else {
                ProjectAction::shortcut(ui)
            }
        });
        let action = if close_requested {
            Some(ProjectAction::Quit)
        } else {
            action
        };
        if action.is_some() {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        self.objects.retain(&self.graph);
        self.objects.consume_tool_scroll(&ctx);
        let before = if key_modal { None } else { self.before_keys() };
        let panel_timer = std::time::Instant::now();
        let panel_hint = self.panels(ui, panels);
        let panels_ms = panel_timer.elapsed().as_secs_f32() * 1000.;
        self.open_requested_driver(&ctx);
        if timeline.editing_id() != self.graph.timeline.editing_id() {
            self.playback.clear_editor_selection();
            ctx.request_repaint();
        }
        self.graph.refresh_parameters();
        self.finish_keys(&ctx, before, allow_key);
        self.render_requests(&ctx);
        keymap::search::finish(&ctx);
        self.fk_bake_dialog(&ctx);
        if let Some(target) = material::take_request(&ctx) {
            self.open_material(target);
            ctx.request_repaint();
        }
        self.rename.finish(&ctx, &mut self.graph, &self.selected);
        if close_requested && (self.dirty() || self.project.pending.is_some()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if let Some(action) = action {
            self.project_action(action, &ctx);
        }
        self.update_project_title(&ctx);
        if !self.transforming_keys() {
            self.autosave(&ctx);
        }
        if self.graph.models.take_preview_refresh() {
            ctx.request_repaint();
        }
        let progress = self.graph.models.finish_previews().map(|name| {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            format!(
                "Computing {name}…   Showing input mesh   ·   View / Performance Profiler to cancel"
            )
        });
        let bake_status = self.performance.bake_status();
        let render_status = self.renders.status();
        self.status(
            ui,
            status,
            bake_status
                .as_deref()
                .or(progress.as_deref())
                .or(render_status.as_deref())
                .or(panel_hint),
        );
        self.performance_end(frame_start, panels_ms);
        self.draw_key_transform(ui, status);
        self.save_prompt(&ctx);
        self.asset_window(&ctx);
        addons::window(&ctx);

        Window::new("uv3D controls")
            .open(&mut self.help)
            .collapsible(false)
            .resizable(false)
            .vscroll(true)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(&ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                if ui.button("Edit Keymap…").clicked() { keymap::open(&ctx); }
                ui.weak("These instructions show the default shortcuts.");
                ui.label("Ctrl+N starts a blank project. Ctrl+O opens a project. File lists recent projects.");
                ui.label("Ctrl+S saves the project. Ctrl+Shift+S saves to a new .uv file.");
                ui.strong("Panels");
                ui.label("Click a header icon to change editors, split or close a panel. Drag a corner inward to split.");
                ui.label("Drag a header to an edge to dock or to the center to swap. Esc cancels the drag.");
                ui.label("Drag dividers to resize. View → Reset panel layout restores all three workspaces.");
                ui.label("Ctrl+Space maximizes the panel under the pointer. Press it again to restore the layout.");
                ui.strong("Timeline");
                ui.label("A Timeline node’s eye controls viewport playback. The Edit dropdown chooses which keys and curves to edit.");
                ui.label("Double-click a Timeline node to edit it. Turn off the active eye to show the base pose.");
                ui.label("View → Timeline opens the editor. Space plays or pauses. Left / Right step frames. Up / Down jump between keys.");
                ui.label("I keys the selected nodes or hovered property. Alt+I removes keys. Click a diamond beside a property to toggle a key.");
                ui.label("Shift-click keys or drag a box in the Timeline. A selects all. Drag selected keys to move them, Shift-drag to duplicate.");
                ui.label("G moves selected keys. S scales time around the playhead. Move the mouse or type a number. Enter confirms and Esc cancels.");
                ui.label("Ctrl+C copies keys. Choose another Edit timeline, set the playhead and press Ctrl+V. Delete removes selected keys.");
                ui.label("Bake to FK samples constraint stacks and IK chains over a frame range. Use Selected keys to take the range from a key selection.");
                ui.strong("Graph Editor");
                ui.label("G moves keys in time and value. S scales around the selection center. Press X for time or Y for value.");
                ui.label("Shift+F6 opens the Graph Editor. Choose a channel, select a key and choose Bézier to edit its handles.");
                ui.label("Shift+F7 opens the Driver Editor. Right-click a key diamond to drive its parameter.");
                ui.label("Drag a key to change time and value. Ctrl+click inserts a key. Alt-drag a handle to move it independently.");
                ui.label("Scroll to zoom, middle-drag to pan and press Home to fit visible curves.");
                ui.label("Use Command Search (Edit menu) to find actions and nodes for the panel under the pointer.");
                ui.strong("Node Editor");
                ui.label("Use Tab or right-click to add a node. Ctrl + right drag cuts connections.");
                ui.label("Select two closed meshes and add Boolean. Difference subtracts the second mesh from the first.");
                ui.label("Double-click Material to edit its shader graph here. Connect bottom outputs to top inputs. Esc returns to the parent graph.");
                ui.strong("Node Properties");
                ui.label("Hover over a parameter to copy with Ctrl+C, paste with Ctrl+V or reset with Backspace.");
                ui.label("Click a numeric field and enter an expression such as (2 + 3) / 4 or sin(pi / 2).");
                ui.label("Drag vertically across numeric fields to select them. Drag sideways to adjust them together.");
                ui.label("Release after selecting to type one value for all selected fields. Enter confirms and Esc cancels.");
                ui.strong("3D Viewport");
                ui.label("Click a mesh to select its node. Tab switches Object and Edit modes.");
                ui.label("Ctrl+Tab opens the mode pie. Click a mode or move toward it and release Tab.");
                ui.label("O toggles proportional editing. Scroll during G, R or S to change the radius.");
                ui.label("Shift+O cycles falloff. Alt+O toggles Connected Only in Edit Mode.");
                ui.label("1 selects vertices, 2 edges and 3 faces. A selects all, Ctrl+I inverts and Alt+A clears.");
                ui.label("Alt+Z toggles X-Ray. Click a face center dot to pick a face behind another.");
                ui.label("Alt-click an edge for a loop or Ctrl+Alt-click for a ring. Hold Shift to toggle it.");
                ui.label("E extrudes, I insets and Ctrl+B bevels the Edit Mode selection. Move or type a value. Scroll for bevel segments.");
                ui.label("Left-click or Enter confirms the modifier and mask. Right-click or Esc cancels.");
                ui.label("F connects two selected vertices with an edge or fills selected vertices or edges with a face.");
                ui.label("Ctrl+F opens the Face menu. Grid Fill makes quads inside an even edge loop. Adjust Span and Offset in Node Properties.");
                ui.label("Ctrl+T triangulates selected faces. Alt+J joins pairs of selected triangles into quads.");
                ui.label("Ctrl+F → Poke Faces adds a center vertex to each selected face. Adjust Offset to raise or lower the centers.");
                ui.label("Ctrl+F → Solidify gives the selected faces thickness. Offset 0 centers the shell on the original surface.");
                ui.label("Ctrl+E opens the Edge menu. Bridge Edge Loops joins separate loops or chains. Adjust cuts and twist in Node Properties.");
                ui.label("X opens Delete and Dissolve. M opens Merge. Click a choice or use the arrow keys and Enter.");
                ui.label("Merge by Distance can weld joined parts. Dissolve Edges or Faces turns a connected region into one polygon.");
                ui.label("Each operation saves your selection in an Attribute node. Ctrl+Z undoes both nodes together.");
                ui.label("Ctrl+R previews a Loop Cut. Scroll to adjust the count, click to confirm or Esc to cancel.");
                ui.label("Ctrl-click to extend a shortest path from the active vertex, edge or face.");
                ui.label("Ctrl+Numpad + grows the selection by one layer. Ctrl+Numpad − shrinks it.");
                ui.label("L selects linked geometry under the pointer. Ctrl+L expands from the selection.");
                ui.label("H hides selected elements. Shift+H isolates them. Alt+H reveals and selects hidden elements.");
                ui.label("T selects Tweak, B selects Box and C selects Circle. Lasso uses Shift+L in Edit Mode and L in Object Mode.");
                ui.label("Shift-drag adds and Ctrl-drag subtracts. Use [ and ] to resize the circle. Esc cancels a drag.");
                ui.label("G moves, R rotates and S scales. X, Y or Z locks an axis. Shift excludes it.");
                ui.label("G, R and S activate the Transform and keep the input mode. Repeating a selection reuses its Transform.");
                ui.label("Enable Edit Pivot or Edit Rest Pose in Node Properties to move or rotate the origin and axes.");
                ui.label("Add a Camera to capture the primary view. Choose a camera in the projection menu to look through it.");
                ui.label("Bone Parent inherits a bone’s transform. Mesh Display supplies an optional custom shape.");
                ui.label("Select a mesh and bones, add Automatic Weights, then add Bone Deform and click Pair by Name.");
                ui.label("Preserve Volume reduces pinching at twisting joints. Use Edit Rest Pose to adjust bone rest positions.");
                ui.label("Repeat the axis to switch Global / Local. A third press clears the constraint.");
                ui.label("Type a number or expression like 360/8. Tab advances to the next axis.");
                ui.label("Shift+Tab toggles snapping. Hold Ctrl during a transform to invert it.");
                ui.label("The magnet menu offers increments, vertices, edges, midpoints and faces.");
                ui.label("Click or Enter confirms. Right-click or Esc cancels. Delete clears the value.");
                ui.label("Pick a tool on the left and drag a gizmo handle. Click the tool again to hide it.");
                ui.label("Vertex, Edge and Face Attribute take a mesh and output a mask for Transform.");
                ui.label("In Attribute Edit Mode, Enter assigns a value and Delete removes it.");
                ui.label("Paint Mode offers Draw, Add, Subtract and Smooth. Hold Shift to smooth or Ctrl to erase.");
                ui.label("Paint follows connected faces around corners. A gap stops the brush.");
                ui.label("Add Sculpt to a mesh. Choose a brush in the viewport or Node Properties. Hold Shift to smooth.");
                ui.label("Grab pulls the starting patch. Inflate expands the surface along each vertex normal. Ctrl deflates.");
                ui.label("Flatten levels the surface. Ctrl increases contrast. Crease pinches a groove. Ctrl raises a ridge.");
                ui.label("Clay Strips builds ribbons. Pinch draws edges together. Scrape removes peaks. Snake Hook pulls a curved tip.");
                ui.label("CloneProject clones detail and projects it onto Reference along vertex normals in one stroke.");
                ui.label("Clone and CloneProject need matching vertex order. Connect a separate Clone Source or use Reference for both steps.");
                ui.label("Sculpt moves existing vertices. Add Subdivision before Sculpt for finer detail.");
                ui.label("Combine X, Y and Z to mirror strokes. Open Falloff to choose or edit a curve.");
                ui.label("F adjusts brush radius and Shift+F adjusts strength. Click to accept or Esc to cancel.");
                ui.label("Choose a pivot beside Global / Local. Shift-right-click places the 3D cursor.");
                ui.label("Middle-drag orbits. Shift-middle-drag pans. Scroll zooms.");
                ui.label("Shift+G toggles the grid and W toggles edges.");
                ui.label("Use Show Overlays to toggle info, mesh statistics and live performance.");
                ui.separator();
                ui.strong("Node Editor");
                ui.label("Drag a box to select. Shift-click toggles a node. Shift-drag adds a box.");
                ui.label("Drag any selected node to move the group. Shift+D duplicates it. Del deletes it.");
                ui.label("Middle- or right-drag to pan. Scroll to zoom. Tab or right-click opens node search.");
                ui.label("Hold Ctrl and right-drag across wires. Release to cut the highlighted wires or press Esc to cancel.");
                ui.label("Connect an Edge Attribute to Loop Cut to choose one or more rings.");
                ui.label("Ctrl+F → Subset extracts selected faces. Add Apply Subset after editing to merge positions and choose which mesh controls the shared vertices.");
                ui.label("Surface Deform transfers changes from Source to Target onto a third mesh. Select Source, Target and Deform in that order. Keep the first two meshes’ vertex indices and connectivity the same.");
                ui.label("Mesh Deform uses a closed Source cage around Deform. Shape a matching Target cage to move vertices inside it. Exterior vertices stay fixed.");
                ui.label("Connect a Vertex Attribute from Deform to the orange Influence input. A weight of 0 pins the vertex and 1 applies full Strength.");
                ui.label("Shrinkwrap moves Source onto Target. Use a Vertex Attribute from Source to control influence. Project leaves vertices in place when they miss Target.");
                ui.label("Smooth Mesh relaxes vertices along the enabled local axes. Connect a Vertex Attribute to control how far each vertex moves per iteration.");
                ui.label("Laplacian Smooth uses Factor for the interior and Border for open edges. Set Border to zero to hold the outline. Preserve Volume compensates for shrinkage on closed shells.");
                ui.label("Place Corrective Smooth after a deformation. Only Smooth previews the relaxed surface. Scale controls how much detail is restored from the rest shape.");
                ui.label("Subdivision smooths with Catmull-Clark. Choose Simple to keep the original shape.");
                ui.label("Right-click a wide orange output to expose an attribute. Click the new socket to preview its weights.");
                ui.label("Convert Attribute averages connected elements on a new domain.");
                ui.label("Select two attributes in A, B order and add Attribute Math to combine their weights.");
                ui.label("Enter a number on an empty input. Two mesh attributes need matching domains and geometry.");
                ui.label("Invert Attribute computes 1 − weight. Click and drag points on Remap Attribute’s curve.");
                ui.label("Use Load OBJ or Save OBJ in Node Properties to import or export a mesh.");
                ui.label("Select a UV node to open the split editor. Click either pane to select. In the UV pane, use G, R or S and drag to transform. F frames the selection.");
                ui.label("Blue means 0, green means 0.5 and red means 1.");
                ui.label("Smooth Attribute blends neighboring weights. Select it to preview the result.");
                ui.label("Choose the matching Vertex, Edge or Face Save and Load nodes for JSON files.");
                ui.label("Type to filter, use the arrow keys to choose, then press Enter.");
                ui.label("After Tab or Shift+D, left-click to place. Right-click or Esc cancels.");
                ui.label(
                    "The magnet toggles snapping. Use its arrow to set grid width and height.",
                );
                ui.label(
                    "Click an eye to preview a node. Ctrl-click to show only that node.",
                );
                ui.label(
                    "Join Mesh and Join Curve combine geometry on green and attributes on orange. Matching names and domains merge. Missing values are zero.",
                );
                ui.label(
                    "Drag from an output to an input. Right-click a socket or use × in Connections to disconnect a wire.",
                );
                ui.label(
                    "Click a name in Node Properties to rename it. Enter confirms and Esc cancels.",
                );
                ui.label("F frames the graph or the viewport in Object Mode. Ctrl+Z / Ctrl+Y undo and redo.");
            });
        // A pause during a drag should never split a group move into two undos.
        if !self.transforming_keys()
            && !self.objects.busy()
            && !self.placing_nodes()
            && !ui.input(|i| i.pointer.any_down())
        {
            self.history.feed_state(ui.input(|i| i.time), &self.graph);
            self.history.add_undo(&self.graph);
        }
    }
}
