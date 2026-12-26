//! Docked editors share the graph, selection and tools, but keep their own views.
mod controls;
mod layout;

use crate::keymap::Action as Shortcut;
use crate::{NodeEditor, Studio, Viewport, Workspace, properties, ui::*};
use eframe::egui::*;
use layout::Tile;
pub(crate) use layout::{Editor, Layouts, Pane};

impl Studio {
    pub(crate) fn window_regions(full: Rect) -> (Rect, Rect, Rect) {
        let mut bar = full;
        bar.set_height(48.);
        let mut status = full;
        status.set_top(full.bottom() - 27.);
        let panels = Rect::from_min_max(
            bar.left_bottom() + vec2(0., 2.),
            status.right_top() - vec2(0., 2.),
        );
        (bar, panels, status)
    }

    pub(crate) fn command_pane(&self, ui: &Ui) -> Option<Pane> {
        let area = Self::window_regions(ui.max_rect()).1;
        if !ui.rect_contains_pointer(area) {
            return None;
        }
        self.maximized.or_else(|| {
            self.root()
                .geometry(area, (self.sidebar_width, self.editor_fraction))
                .panes
                .into_iter()
                .find(|(_, r)| ui.rect_contains_pointer(*r))
                .map(|(pane, _)| pane)
        })
    }

    pub(crate) fn toggle_timeline(&mut self) {
        self.toggle_animation_panel(Editor::Timeline);
    }

    pub(crate) fn toggle_animation_panel(&mut self, editor: Editor) {
        let visible = self.has_panel(editor);
        self.maximized = None;
        let root = &mut self.layouts.roots[self.workspace as usize];
        let pane = Pane::primary(editor);
        if let Some(pane) = root.first(|p| p.editor == editor) {
            if !visible {
                return;
            }
            if root.remove(pane) {
                self.retire(pane);
            } else {
                self.change_editor(pane, Editor::Viewport);
            }
        } else {
            let old = std::mem::replace(root, Tile::Leaf(pane));
            *root = Tile::Split {
                axis: layout::Axis::Y,
                fraction: Some(if editor == Editor::Timeline {
                    0.695
                } else {
                    0.56
                }),
                children: Box::new([old, Tile::Leaf(pane)]),
            };
            if !root.valid(0) {
                root.remove(pane);
            }
        }
    }

    pub(crate) fn show_timeline(&mut self) {
        if !self.has_panel(Editor::Timeline) {
            self.maximized = None;
            if !self.has_panel(Editor::Timeline) {
                self.toggle_timeline();
            }
        }
    }

    fn root(&self) -> &Tile {
        self.layouts.root(self.workspace)
    }

    pub(crate) fn has_panel(&self, editor: Editor) -> bool {
        self.maximized
            .map_or_else(|| self.root().has(editor), |p| p.editor == editor)
    }

    // Commands started outside the viewport may need its primary camera.
    pub(crate) fn show_primary_viewport(&mut self) {
        if self.maximized != Some(Pane::primary(Editor::Viewport)) {
            self.maximized = None;
        }
        if self.has_panel(Editor::Viewport) {
            return;
        }
        self.workspace = [Workspace::Layout, Workspace::Viewport, Workspace::Nodes]
            .into_iter()
            .find(|&w| self.layouts.root(w).has(Editor::Viewport))
            .unwrap_or(Workspace::Viewport);
        if !self.has_panel(Editor::Viewport)
            && let Some(from) = self
                .root()
                .first(|p| p.editor == Editor::Nodes)
                .or_else(|| self.root().first(|_| true))
        {
            self.change_editor(from, Editor::Viewport);
        }
    }

    pub(crate) fn placing_nodes(&self) -> bool {
        self.editor.placing()
            || self.extra_editors.values().any(NodeEditor::placing)
            || self
                .material_editor
                .as_ref()
                .is_some_and(|e| e.placing().is_some())
    }

    pub(crate) fn has_selected_nodes(&self) -> bool {
        self.material_editor.as_ref().map_or_else(
            || !self.selected.is_empty(),
            |editor| self.has_panel(Editor::Nodes) && editor.has_selection(),
        )
    }

    pub(crate) fn ensure_nodes_panel(&mut self) {
        if self.has_panel(Editor::Nodes) {
            return;
        }
        self.maximized = None;
        if !self.has_panel(Editor::Nodes) {
            if let Some(workspace) = [Workspace::Nodes, Workspace::Layout, Workspace::Viewport]
                .into_iter()
                .find(|&w| self.layouts.root(w).has(Editor::Nodes))
            {
                self.workspace = workspace;
            } else if let Some(from) = self
                .root()
                .first(|p| p.editor == Editor::Properties)
                .or_else(|| self.root().first(|_| true))
            {
                self.change_editor(from, Editor::Nodes);
            }
        }
    }

    pub(crate) fn reset_node_views(&mut self) {
        self.editor.reset_view();
        for editor in self.extra_editors.values_mut() {
            editor.reset_view();
        }
    }

    pub(crate) fn reset_extra_cameras(&mut self) {
        for camera in self.layouts.cameras.values_mut() {
            *camera = Viewport::default();
        }
    }

    pub(crate) fn over_animation(&self, ui: &Ui, editor: Editor) -> bool {
        self.root().any(|p| {
            self.maximized.is_none_or(|visible| visible == p)
                && p.editor == editor
                && ui
                    .ctx()
                    .read_response(panel_id(
                        p.slot,
                        if editor == Editor::Timeline {
                            "timeline"
                        } else if editor == Editor::Drivers {
                            "driver editor"
                        } else {
                            "graph editor"
                        },
                    ))
                    .is_some_and(|r| {
                        let mut rect = r.rect;
                        rect.min.y -= HEADER_H;
                        crate::keymap::search::hot(ui, rect)
                    })
        })
    }

    pub(crate) fn over_viewport(&self, ui: &Ui) -> bool {
        self.root().any(|p| {
            self.maximized.is_none_or(|visible| visible == p)
                && p.editor == Editor::Viewport
                && ui
                    .ctx()
                    .read_response(panel_id(p.slot, "orbit"))
                    .is_some_and(|view| crate::keymap::search::hot(ui, view.rect))
        })
    }

    pub(crate) fn over_curve(&self, ui: &Ui, node: crate::NodeId) -> bool {
        self.root().any(|p| {
            self.maximized.is_none_or(|visible| visible == p)
                && p.editor == Editor::Properties
                && properties::over_curve(ui, node, p.slot)
        })
    }

    pub(crate) fn duplicate_nodes(&mut self, ui: &Ui) {
        let slot = self
            .maximized
            .or_else(|| {
                self.root().first(|p| {
                    p.editor == Editor::Nodes
                        && ui
                            .ctx()
                            .read_response(panel_id(p.slot, "canvas"))
                            .is_some_and(|canvas| crate::keymap::search::hot(ui, canvas.rect))
                })
            })
            .map_or(0, |p| p.slot);
        if let Some(editor) = &mut self.material_editor {
            editor.duplicate = Some(slot);
            return;
        }
        let editor = self
            .extra_editors
            .get_mut(&slot)
            .unwrap_or(&mut self.editor);
        editor.duplicate(&mut self.graph, &mut self.selected);
    }

    fn add_copy(&mut self, pane: Pane, from: Pane) {
        match pane.editor {
            Editor::Viewport => {
                let camera = self.layouts.cameras.get(&from.slot).unwrap_or(&self.camera);
                self.layouts.cameras.insert(pane.slot, camera.clone());
            }
            Editor::Nodes => {
                let editor = self
                    .extra_editors
                    .get(&from.slot)
                    .unwrap_or(&self.editor)
                    .copy_view();
                self.extra_editors.insert(pane.slot, editor);
                if let Some(material) = &mut self.material_editor {
                    material.split_view(from.slot, pane.slot);
                }
            }
            Editor::Properties
            | Editor::Timeline
            | Editor::Curves
            | Editor::Drivers
            | Editor::Profiler
            | Editor::RenderViewer => (),
        }
    }

    // Keep a primary view for shortcuts, the focused tabs and node-specific
    // tools when the user closes the original and keeps a copy.
    fn retire(&mut self, pane: Pane) {
        let removed = if pane.slot == 0 {
            let root = &mut self.layouts.roots[self.workspace as usize];
            let Some(copy) = root.first(|p| p.editor == pane.editor) else {
                return;
            };
            *root.find(copy).unwrap() = Tile::Leaf(pane);
            copy
        } else {
            pane
        };
        match pane.editor {
            Editor::Viewport => {
                let camera = self.layouts.cameras.remove(&removed.slot).unwrap();
                if pane.slot == 0 {
                    self.camera = camera;
                }
            }
            Editor::Nodes => {
                let editor = self.extra_editors.remove(&removed.slot).unwrap();
                if let Some(material) = &mut self.material_editor {
                    material.retire_view(removed.slot, pane.slot == 0);
                }
                if pane.slot == 0 {
                    let grid = self.editor.grid;
                    self.editor = editor;
                    self.editor.grid = grid;
                }
            }
            Editor::Properties
            | Editor::Timeline
            | Editor::Curves
            | Editor::Profiler
            | Editor::RenderViewer => (),
            Editor::Drivers => {
                if let Some(view) = self.driver_editors.remove(&removed.slot)
                    && pane.slot == 0
                {
                    self.driver_editors.insert(0, view);
                }
            }
        }
    }

    fn nodes_panel(&mut self, ui: &mut Ui, area: Rect, slot: u32) {
        let grid = self.editor.grid;
        let editor = self
            .extra_editors
            .get_mut(&slot)
            .unwrap_or(&mut self.editor);
        editor.grid = grid;
        editor.maximized = self.maximized.is_some();
        let changed_visibility = editor.show(
            ui,
            (area, slot),
            &mut self.graph,
            &mut self.selected,
            &mut self.objects,
            &self.camera,
        );
        if grid != editor.grid {
            self.editor.grid = editor.grid;
            for other in self.extra_editors.values_mut() {
                other.grid = self.editor.grid;
            }
        }
        // An explicit visibility choice takes priority over a local edit preview.
        if changed_visibility
            && let Some(&id) = self.selected.last()
            && (self.objects.editing(id) || self.objects.pivot_edit(id))
            && self.graph.get(id).is_some_and(|n| !n.visible)
        {
            self.objects
                .set_mode(&self.graph, id, crate::viewport::Mode::Object);
        }
    }

    fn viewport(&mut self, ui: &mut Ui, area: Rect, slot: u32) {
        let active = self.selected.last().copied();
        let count = self.graph.nodes.len();
        let busy = self.objects.busy();
        let camera = self
            .layouts
            .cameras
            .get_mut(&slot)
            .unwrap_or(&mut self.camera);
        camera.show(
            ui,
            area,
            slot,
            &mut self.graph,
            &mut self.selected,
            &mut self.objects,
        );
        if !busy && self.objects.busy() {
            self.objects.tool_view = slot;
        }
        if self.graph.nodes.len() != count {
            self.reset_node_views();
        } else if active != self.selected.last().copied()
            && let Some(&id) = self.selected.last()
        {
            self.editor.reveal(id);
            for editor in self.extra_editors.values_mut() {
                editor.reveal(id);
            }
        }
    }

    pub(crate) fn panels(&mut self, ui: &mut Ui, area: Rect) -> Option<&'static str> {
        if !area.is_positive() {
            return None;
        }
        let legacy = (self.sidebar_width, self.editor_fraction);
        let mut geometry = self.root().geometry(area, legacy);
        if ui.is_enabled()
            && !ui.ctx().egui_wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
            && ui.input(|i| !i.pointer.any_down())
            && Shortcut::Maximize.take(ui.ctx())
        {
            self.maximized = if self.maximized.is_some() {
                None
            } else {
                geometry
                    .panes
                    .iter()
                    .find(|(_, rect)| crate::keymap::search::hot(ui, *rect))
                    .map(|&(pane, _)| pane)
            };
        }
        if let Some(pane) = self.maximized {
            geometry = Tile::Leaf(pane).geometry(area, legacy);
        }
        let mut hint = None;
        let mut controls = controls::Controls::default();
        if !self.objects.busy() {
            self.objects.tool_view = 0;
        }
        // A window resize during placement must not hide the owner of Esc.
        let collapsed = |rect: Rect| rect.width() < 210. || rect.height() < 100.;
        if let Some(&(owner, _)) = geometry.panes.iter().find(|(pane, rect)| {
            collapsed(*rect)
                && match pane.editor {
                    Editor::Viewport => self.objects.busy() && pane.slot == self.objects.tool_view,
                    Editor::Nodes => {
                        self.material_editor.as_ref().and_then(|e| e.placing()) == Some(pane.slot)
                            || self
                                .extra_editors
                                .get(&pane.slot)
                                .unwrap_or(&self.editor)
                                .placing()
                    }
                    Editor::Properties
                    | Editor::Timeline
                    | Editor::Curves
                    | Editor::Drivers
                    | Editor::Profiler
                    | Editor::RenderViewer => false,
                }
        }) {
            geometry = Tile::Leaf(owner).geometry(area, legacy);
        }
        // A wheel notch can generate several frames of smoothed input. End
        // the gesture at the panel boundary, even when crossing workspaces.
        ui.input_mut(|i| {
            let hovered = i.pointer.hover_pos().and_then(|pos| {
                geometry
                    .panes
                    .iter()
                    .find(|(_, rect)| rect.contains(pos))
                    .map(|(pane, _)| (self.workspace, *pane))
            });
            if i.events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel { .. }))
            {
                self.scroll_panel = hovered;
            } else if hovered != self.scroll_panel {
                self.scroll_panel = None;
                i.smooth_scroll_delta = Vec2::ZERO;
            }
        });
        // The shader graph uses the same docked editors and pane controls.
        let visible = |kind| {
            geometry
                .panes
                .iter()
                .any(|(p, r)| p.editor == kind && !collapsed(*r))
        };
        let has_props = visible(Editor::Properties);
        let has_view = visible(Editor::Viewport);
        // Evaluate graph edits before drawing the views, regardless of docking order.
        let mut switch = None;
        for kind in [
            Editor::Timeline,
            Editor::Curves,
            Editor::Drivers,
            Editor::Nodes,
            Editor::Properties,
            Editor::Viewport,
            Editor::Profiler,
            Editor::RenderViewer,
        ] {
            if kind == Editor::Viewport {
                self.graph.refresh_parameters();
            }
            for &(pane, rect) in &geometry.panes {
                if pane.editor != kind || rect.width() < 1. || rect.height() < 1. {
                    continue;
                }
                let mut child =
                    ui.new_child(UiBuilder::new().id_salt(("panel", pane)).max_rect(rect));
                child.set_clip_rect(rect.intersect(ui.clip_rect()));
                if self.maximized.is_none() {
                    controls.header(&child, pane, rect);
                }
                // A very densely split project can open in a much smaller window.
                // Leave the picker and close command accessible even then.
                if collapsed(rect) {
                    child.painter().rect_filled(rect, 0, HEADER);
                    label(
                        child.painter(),
                        rect.min + vec2(44., 18.),
                        kind.title(),
                        14.,
                        LABEL,
                    );
                    continue;
                }
                match kind {
                    Editor::Timeline => self.timeline_panel(&mut child, rect, pane.slot),
                    Editor::Curves => self.graph_editor(&mut child, rect, pane.slot),
                    Editor::Drivers => self.driver_editor(&mut child, rect, pane.slot),
                    Editor::Profiler => self.profile_panel(&mut child, rect, pane.slot),
                    Editor::RenderViewer => {
                        self.renders.show(&mut child, rect, pane.slot, &self.graph)
                    }
                    Editor::Nodes if self.material_editor.is_some() => {
                        self.material_panel(&mut child, rect, pane, !has_props);
                    }
                    Editor::Properties if self.material_editor.is_some() => {
                        self.material_panel(&mut child, rect, pane, !has_view);
                    }
                    Editor::Nodes => self.nodes_panel(&mut child, rect, pane.slot),
                    Editor::Properties => {
                        let active = self.selected.last().copied();
                        properties::show(
                            &mut child,
                            (rect, pane.slot),
                            &mut self.graph,
                            &mut self.selected,
                            &mut self.objects,
                            &mut self.rename,
                            &mut self.camera,
                        );
                        if let Some(&id) = self.selected.last()
                            && Some(id) != active
                        {
                            self.editor.reveal(id);
                            for editor in self.extra_editors.values_mut() {
                                editor.reveal(id);
                            }
                        }
                    }
                    Editor::Viewport => self.viewport(&mut child, rect, pane.slot),
                }
                if matches!(kind, Editor::Curves | Editor::Timeline) {
                    let (other, tip) = if kind == Editor::Timeline {
                        (Editor::Curves, "Switch to Graph Editor")
                    } else {
                        (Editor::Timeline, "Switch to Timeline")
                    };
                    if tool(
                        &child,
                        rect.right_top() + vec2(-24., HEADER_H / 2.),
                        other.icon(),
                        tip,
                        false,
                    )
                    .clicked()
                    {
                        switch = Some((pane, other));
                    }
                }
                if ui.rect_contains_pointer(rect) {
                    hint = match kind {
                        Editor::Drivers => Some(
                            "Enter  Apply expression     •     Drag plot  Scrub frames     •     Space  Play / Pause     •     Shift+F7  Toggle Driver Editor",
                        ),
                        Editor::Curves => Some(
                            "G  Move keys     •     S  Scale keys     •     X / Y  Axis     •     Ctrl + Click  Insert     •     Shift + Drag  Copy     •     Home  Fit",
                        ),
                        Editor::Timeline => Some(
                            "G  Move keys     •     S  Scale around playhead     •     Space  Play / Pause     •     I  Insert key     •     Scroll  Zoom     •     MMB  Pan",
                        ),
                        Editor::Nodes if self.material_editor.is_some() => Some(
                            "Tab or right-click  Add     •     Drag sockets to link     •     Ctrl + Right drag  Cut wires     •     F  Frame     •     Esc  Back",
                        ),
                        Editor::Properties if self.material_editor.is_some() => Some(
                            "Edit material inputs     •     Hover over a socket for its name and type",
                        ),
                        Editor::Nodes => Some(
                            "Drag  Box select     •     Shift + Click  Toggle     •     Ctrl + Right drag  Cut wires     •     Middle drag  Pan     •     Tab or right click  Add",
                        ),
                        Editor::Properties if !self.selected.is_empty() => {
                            Some(if ui.ctx().text_edit_focused() {
                                "Enter  Confirm     •     Esc  Cancel"
                            } else {
                                "Ctrl+C  Copy     •     Ctrl+V  Paste     •     Backspace  Reset     •     Drag vertically  Select values"
                            })
                        }
                        _ => None,
                    };
                }
            }
        }
        let panel_hint = if let Some(pane) = self.maximized {
            let center = area.min + vec2(22., header_height(pane.editor.icon()) * 0.5);
            if tool(
                ui,
                center,
                Icon::Layout,
                "Restore panel layout (Ctrl+Space)",
                true,
            )
            .clicked()
            {
                self.maximized = None;
                ui.ctx().request_repaint();
            }
            None
        } else {
            controls.show(self, ui, area, &geometry, legacy)
        };
        if let Some((pane, other)) = switch {
            let maximized = self.maximized.take().is_some();
            let slot = if self.has_panel(other) {
                self.layouts.free_slot(other)
            } else {
                0
            };
            self.change_editor(pane, other);
            if maximized {
                self.maximized = Some(Pane {
                    editor: other,
                    slot,
                });
            }
            ui.ctx().request_repaint();
        }
        if self.maximized.is_none() && !self.has_panel(Editor::Nodes) {
            self.material_editor = None;
        }
        if self.objects.picking_cut() && !self.has_panel(Editor::Viewport) {
            self.show_primary_viewport();
            ui.ctx().request_repaint();
        }
        panel_hint.or(hint)
    }
}
