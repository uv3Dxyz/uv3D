use super::{layout::*, *};

#[derive(Clone, Copy)]
enum Action {
    Change(Editor),
    Close,
    Split(Axis, bool, f32),
    Dock(Pane, Axis, bool),
    Swap(Pane),
}

impl Studio {
    pub(super) fn change_editor(&mut self, pane: Pane, editor: Editor) {
        if pane.editor == editor {
            return;
        }
        let mut next = Pane::primary(editor);
        if self.has_panel(editor) {
            next.slot = self.layouts.free_slot(editor);
            self.add_copy(next, Pane::primary(editor));
        }
        *self.layouts.roots[self.workspace as usize]
            .find(pane)
            .unwrap() = Tile::Leaf(next);
        self.retire(pane);
    }

    fn apply_panel_action(&mut self, pane: Pane, action: Action) {
        let root = &mut self.layouts.roots[self.workspace as usize];
        match action {
            Action::Change(editor) => self.change_editor(pane, editor),
            Action::Close => {
                if root.remove(pane) {
                    self.retire(pane);
                }
            }
            Action::Split(axis, before, fraction) => {
                let copy = Pane {
                    slot: self.layouts.free_slot(pane.editor),
                    ..pane
                };
                let root = &mut self.layouts.roots[self.workspace as usize];
                root.insert(pane, copy, axis, before, fraction);
                if !root.valid(0) {
                    root.remove(copy);
                    return;
                }
                self.add_copy(copy, pane);
            }
            Action::Dock(target, axis, before) => {
                root.remove(pane);
                root.insert(target, pane, axis, before, 0.5);
            }
            Action::Swap(target) => root.swap(pane, target),
        }
    }
}

#[derive(Default)]
pub(super) struct Controls {
    drag: Option<(Pane, Option<Pos2>, bool)>,
    context: Option<Pane>,
    hint: Option<&'static str>,
}

fn can_split(pane: Pane, rect: Rect, axis: Axis) -> bool {
    let i = axis as usize;
    rect.size()[i] >= 2. * pane.editor.minimum()[i] + GAP
}

fn menu(ui: &mut Ui, pane: Pane, rect: Rect, single: bool) -> Option<Action> {
    ui.set_min_width(186.);
    let mut action = None;
    for editor in Editor::ALL {
        let current = pane.editor == editor;
        let icon = Atom::paint(Vec2::splat(16.), move |ui, args| {
            editor.icon().draw(
                ui.painter(),
                args.rect.center(),
                15.,
                if current { PURPLE } else { LABEL },
            );
        });
        if ui
            .add(Button::new((icon, editor.title())).selected(current))
            .clicked()
        {
            action = Some(Action::Change(editor));
        }
    }
    ui.separator();
    for (axis, text, tip) in [
        (Axis::X, "Split Vertical", "Place a copy to the right"),
        (Axis::Y, "Split Horizontal", "Place a copy below"),
    ] {
        let enabled = can_split(pane, rect, axis);
        let icon = Atom::paint(Vec2::splat(16.), move |ui, args| {
            let rect = Rect::from_center_size(args.rect.center(), vec2(15., 12.));
            let stroke = Stroke::new(1.2, LABEL);
            ui.painter()
                .rect_stroke(rect, 2, stroke, StrokeKind::Inside);
            match axis {
                Axis::X => ui.painter().vline(rect.center().x, rect.y_range(), stroke),
                Axis::Y => ui.painter().hline(rect.x_range(), rect.center().y, stroke),
            };
        });
        let button = ui
            .add_enabled(enabled, Button::new((icon, text)))
            .on_hover_text(tip)
            .on_disabled_hover_text("Enlarge this panel to split it in this direction.");
        if button.clicked() {
            action = Some(Action::Split(axis, false, 0.5));
        }
    }
    ui.separator();
    if ui
        .add_enabled(!single, Button::new("Close Panel"))
        .on_hover_text("Expand the neighboring panel into this space")
        .clicked()
    {
        action = Some(Action::Close);
    }
    if action.is_some() {
        ui.close();
    }
    action
}

impl Controls {
    fn handle_drag(&mut self, r: &Response, pane: Pane, corner: Option<Pos2>) {
        let released = r.drag_stopped_by(PointerButton::Primary);
        if r.dragged_by(PointerButton::Primary) || released {
            self.drag = Some((pane, corner, released));
        }
        if r.secondary_clicked() {
            self.context = Some(pane);
        }
    }

    // Register the background first so existing header buttons take precedence.
    pub(super) fn header(&mut self, ui: &Ui, pane: Pane, rect: Rect) {
        let head = Rect::from_min_size(
            rect.min,
            vec2(rect.width(), header_height(pane.editor.icon())),
        );
        let r = ui
            .interact(head, ui.make_persistent_id("move"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Grab);
        if r.hovered() {
            self.hint = Some(
                "Drag header  Move panel     •     Right click  Panel menu     •     Drag a corner  Split",
            );
        }
        self.handle_drag(&r, pane, None);
        r.on_hover_text(Shortcut::Maximize.tooltip(ui.ctx(), "Maximize or restore panel"));
    }

    fn picker(&mut self, ui: &Ui, pane: Pane, rect: Rect, single: bool) -> Option<Action> {
        let center = rect.min + vec2(22., header_height(pane.editor.icon()) * 0.5);
        let button = Rect::from_center_size(center, vec2(36., 25.)).intersect(rect);
        let response = ui
            .interact(
                button,
                Id::unique(("panel picker", pane)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Change editor, split or close panel\nDrag to move this panel");
        self.handle_drag(&response, pane, None);
        let popup = Popup::default_response_id(&response);
        if self.context == Some(pane) {
            Popup::open_id(ui.ctx(), popup);
        }
        let active = Popup::is_id_open(ui.ctx(), popup);
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(button, 4, FIELD);
        let color = highlight(&p, &response, active);
        pane.editor
            .icon()
            .draw(&p, center - vec2(5., 0.), 16., color);
        Icon::Down.draw(&p, center + vec2(10., 0.), 11., color);
        Popup::menu(&response)
            .show(|ui| menu(ui, pane, rect, single))
            .and_then(|r| r.inner)
    }

    fn corners(&mut self, ui: &Ui, pane: Pane, rect: Rect) {
        for (i, corner) in [
            rect.left_top(),
            rect.right_top(),
            rect.left_bottom(),
            rect.right_bottom(),
        ]
        .into_iter()
        .enumerate()
        {
            let delta = rect.center() - corner;
            let dir = vec2(delta.x.signum(), delta.y.signum());
            let grip = Rect::from_two_pos(corner, corner + dir * 12.);
            let response = ui
                .interact(grip, Id::unique(("panel corner", pane, i)), Sense::drag())
                .on_hover_cursor(CursorIcon::Crosshair);
            self.handle_drag(&response, pane, Some(corner));
            let hot = response.hovered() || response.dragged();
            if hot {
                self.hint = Some(
                    "Drag inward  Split panel     •     Drag across a divider  Join panels     •     Esc  Cancel",
                );
            }
            if hot || i == 3 {
                for d in [5., 9.] {
                    ui.painter().line_segment(
                        [corner + dir * vec2(d, 2.), corner + dir * vec2(2., d)],
                        Stroke::new(1.5, if hot { PURPLE } else { MUTED }),
                    );
                }
            }
        }
    }

    pub(super) fn show(
        mut self,
        studio: &mut Studio,
        ui: &Ui,
        area: Rect,
        geometry: &Geometry,
        legacy: LegacySize,
    ) -> Option<&'static str> {
        let mut change = None;
        for bar in &geometry.dividers {
            let id = match bar.path {
                1 => Id::unique("width"),
                3 => Id::unique("height"),
                path => Id::unique(("divider", path)),
            };
            let r = ui
                .interact(bar.rect, id, Sense::click_and_drag())
                .on_hover_cursor(match bar.axis {
                    Axis::X => CursorIcon::ResizeHorizontal,
                    Axis::Y => CursorIcon::ResizeVertical,
                });
            if r.hovered() || r.dragged() {
                ui.painter().rect_filled(bar.rect, 0, PURPLE);
                self.hint = Some("Drag  Resize panels     •     Double click  Equal sizes");
            }
            if r.double_clicked() {
                studio.layouts.roots[studio.workspace as usize].resize(bar.path, 0.5);
                ui.ctx().request_repaint();
            } else if bar.limits[0] < bar.limits[1]
                && r.dragged_by(PointerButton::Primary)
                && let Some(at) = r.interact_pointer_pos()
            {
                let i = bar.axis as usize;
                let size =
                    (at[i] - bar.parent.min[i] - GAP * 0.5).clamp(bar.limits[0], bar.limits[1]);
                studio.layouts.roots[studio.workspace as usize]
                    .resize(bar.path, size / (bar.parent.size()[i] - GAP));
                ui.ctx().request_repaint();
            }
        }
        for &(pane, rect) in &geometry.panes {
            if rect.width() < 12. || rect.height() < 12. {
                continue;
            }
            if let Some(action) = self.picker(ui, pane, rect, geometry.panes.len() == 1) {
                change = Some((pane, action));
            }
            self.corners(ui, pane, rect);
        }
        if let Some((source, corner, released)) = self.drag {
            if ui.input(|i| {
                i.key_pressed(Key::Escape) || i.pointer.secondary_pressed() || !i.focused
            }) {
                ui.ctx().stop_dragging();
                return None;
            }
            ui.ctx().set_cursor_icon(if corner.is_some() {
                CursorIcon::Crosshair
            } else {
                CursorIcon::Grabbing
            });
            self.hint = Some(if corner.is_some() {
                "Drag inward  Split     •     Drag across a divider  Join     •     Esc  Cancel"
            } else {
                "Drop at an edge  Dock     •     Drop in the center  Swap     •     Esc  Cancel"
            });
            if let Some(at) = ui.ctx().pointer_interact_pos()
                && let Some(&(target, rect)) = geometry.panes.iter().find(|(_, r)| r.contains(at))
                && let Some((action, preview, text)) = drop_target(
                    studio.root(),
                    source,
                    corner,
                    (target, rect),
                    at,
                    area,
                    legacy,
                )
            {
                let p = ui.painter();
                p.rect_filled(preview, 4, PURPLE.gamma_multiply(0.18));
                p.rect_stroke(preview, 4, (2., PURPLE), StrokeKind::Inside);
                p.rect_filled(
                    Rect::from_center_size(preview.center(), vec2(158., 32.)),
                    6,
                    BAR,
                );
                p.text(
                    preview.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(14.),
                    TEXT,
                );
                if released {
                    change = Some((source, action));
                }
            }
        }
        if let Some((pane, action)) = change {
            studio.apply_panel_action(pane, action);
            ui.ctx().request_repaint();
        }
        self.hint
    }
}

fn drop_target(
    root: &Tile,
    source: Pane,
    corner: Option<Pos2>,
    (target, rect): (Pane, Rect),
    at: Pos2,
    area: Rect,
    legacy: LegacySize,
) -> Option<(Action, Rect, &'static str)> {
    if let Some(origin) = corner {
        let delta = (at - origin).abs();
        if delta.max_elem() < 18. {
            return None;
        }
        if target != source {
            let mut merged = root.clone();
            merged.remove(source);
            let preview = merged
                .geometry(area, legacy)
                .panes
                .into_iter()
                .find(|(p, _)| *p == target)?
                .1;
            return (preview != rect).then_some((Action::Close, preview, "Join panels"));
        }
        let axis = if delta.x > delta.y { Axis::X } else { Axis::Y };
        let i = axis as usize;
        if !can_split(source, rect, axis) {
            return None;
        }
        let before = origin[i] < rect.center()[i];
        let minimum = source.editor.minimum()[i];
        let available = rect.size()[i] - GAP;
        let size = (at[i] - rect.min[i] - GAP * 0.5).clamp(minimum, available - minimum);
        let mut preview = rect;
        if before {
            preview.max[i] = rect.min[i] + size;
        } else {
            preview.min[i] = rect.min[i] + size + GAP;
        }
        return Some((
            Action::Split(axis, before, size / available),
            preview,
            "Split panel",
        ));
    }
    if source == target {
        return None;
    }
    let offset = (at - rect.center()) / rect.size();
    if offset.abs().max_elem() < 0.26 {
        return Some((Action::Swap(target), rect, "Swap panels"));
    }
    let axis = if offset.x.abs() > offset.y.abs() {
        Axis::X
    } else {
        Axis::Y
    };
    let before = offset[axis as usize] < 0.;
    // Removing the source may expand the destination. Preview the actual
    // final bounds, including any dividers pushed by minimum sizes.
    let mut docked = root.clone();
    docked.remove(source);
    docked.insert(target, source, axis, before, 0.5);
    let min = docked.minimum();
    if !docked.valid(0) || min.x > area.width() || min.y > area.height() {
        return None;
    }
    let preview = docked
        .geometry(area, legacy)
        .panes
        .into_iter()
        .find(|(p, _)| *p == source)?
        .1;
    Some((Action::Dock(target, axis, before), preview, "Dock panel"))
}
