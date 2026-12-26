//! Animation Graph Editor. Views keep their own pan and channel visibility,
//! while selection, key data, playhead and undo belong to the project.
mod plot;
use super::*;
use crate::keymap::Action as Shortcut;
use curves::{Mode, Point};
use plot::{Bounds, Plot};
use std::collections::HashSet;
use std::ops::RangeInclusive;

const RED: Color32 = Color32::from_rgb(248, 108, 117);
const GREEN: Color32 = Color32::from_rgb(115, 219, 152);
const SKY: Color32 = Color32::from_rgb(104, 168, 255);
const RULER: f32 = 25.;

#[derive(Default)]
pub(super) struct View {
    handle: Option<(Mark, usize)>,
    cancelled: bool,
    active: Option<ChannelId>,
    visible: HashSet<ChannelId>,
    collapsed: HashSet<NodeId>,
    bounds: Option<Bounds>,
    drag: Option<Gesture>,
}

struct ChannelRow {
    rgb: bool,
    id: ChannelId,
    name: String,
    tint: Color32,
    range: RangeInclusive<f32>,
}

#[derive(Clone)]
struct Hit {
    id: ChannelId,
    index: usize,
    side: Option<usize>,
    at: Pos2,
}

struct Gesture {
    hit: Hit,
    source: Track,
    origin: Pos2,
    frame: i32,
    copy: bool,
    free: bool,
}

impl ChannelId {
    fn track<'a>(&self, g: &'a Graph) -> Option<&'a Track> {
        g.get(self.node)?
            .editor_tracks(g.timeline)
            .iter()
            .find(|t| t.path == self.path)
    }
    fn track_mut<'a>(&self, g: &'a mut Graph) -> Option<&'a mut Track> {
        let clock = g.timeline;
        g.get_mut(self.node)?
            .editor_tracks_mut(clock)
            .iter_mut()
            .find(|t| t.path == self.path)
    }
    fn mark(&self, frame: i32) -> Mark {
        Mark {
            node: self.node,
            path: Some(self.path.clone()),
            frame,
        }
    }
    fn matches(&self, m: &Mark) -> bool {
        self.node == m.node && m.path.as_ref().is_none_or(|p| p == &self.path)
    }
    fn family(&self) -> &str {
        match self.path.rsplit_once('_') {
            Some((group, "x" | "y" | "z")) => group,
            _ => &self.path,
        }
    }
}

fn channels(g: &Graph) -> Vec<ChannelRow> {
    let mut list = vec![];
    for node in g
        .nodes
        .iter()
        .filter(|n| !n.editor_tracks(g.timeline).is_empty())
    {
        let fields = node.keyable();
        for t in node.editor_tracks(g.timeline) {
            let Some(ch) = fields.iter().find(|f| f.path == t.path) else {
                continue;
            };
            for c in 0..t.components() {
                let id = ChannelId {
                    node: node.id,
                    path: t.path.clone(),
                    component: c,
                };
                let (name, tint) = if t.components() == 3 {
                    (
                        format!("{} · {}", ch.label, ["R", "G", "B"][c]),
                        [RED, GREEN, SKY][c],
                    )
                } else if let Some(target) = t.target().and_then(|id| g.get(id)) {
                    let tint = if node.is_merge() {
                        let slot = node
                            .inputs
                            .iter()
                            .position(|&i| i == Some(target.id))
                            .unwrap_or_default();
                        [MINT, PURPLE, SKY, PINK][slot % 4]
                    } else {
                        MINT
                    };
                    (format!("Weight · {}", target.name), tint)
                } else {
                    let tint = match ch.label.rsplit(' ').next() {
                        Some("X") => RED,
                        Some("Y") => GREEN,
                        Some("Z") => SKY,
                        _ => [PURPLE, MINT, PINK, SKY][list.len() % 4],
                    };
                    (ch.label.clone(), tint)
                };
                list.push(ChannelRow {
                    rgb: t.components() == 3,
                    id,
                    name,
                    tint,
                    range: ch.range.clone(),
                });
            }
        }
    }
    list
}

impl ChannelRow {
    fn limited(&self, y: f64) -> f32 {
        let v = (y as f32).clamp(*self.range.start(), *self.range.end());
        if self.rgb { v.round() } else { v }
    }
    fn insert(&self, app: &mut Studio, frame: i32, y: Option<f64>) {
        let Some(y) = y else {
            // I records any unsaved change in the property inspector.
            if app.graph.key_node(self.id.node, Some(&self.id.path), false) {
                app.select_key(Some(self.id.mark(app.graph.key_frame(self.id.node))));
                app.playback.started = None;
            }
            return;
        };
        let Some(t) = self.id.track(&app.graph) else {
            return;
        };
        let mut value = t.sample(frame);
        if self.rgb {
            value = value.map(|v| v.round().clamp(0., 255.));
        }
        value[self.id.component] = self.limited(y);
        let mode = app.graph.timeline.interpolation;
        let t = self.id.track_mut(&mut app.graph).unwrap();
        if let Ok(i) = t.index(frame) {
            t.keys[i].value = value;
        } else {
            t.set(Keyframe {
                frame,
                value,
                interpolation: mode,
                handles: Default::default(),
            });
        }
        app.select_key(Some(self.id.mark(frame)));
        app.jump(frame);
    }

    fn set_key(&self, app: &mut Studio, source: &Track, index: usize, point: Point, copy: bool) {
        let Some(t) = self.id.track_mut(&mut app.graph) else {
            return;
        };
        let mut key = source.keys[index];
        let frame = point[0].round().clamp(MIN as f64, MAX as f64) as i32;
        // Rebuild each preview from the original track, so passing over
        // another key during a drag never erases it on the way through.
        t.clone_from(source);
        if !copy {
            t.keys.remove(index);
        }
        key.frame = frame;
        key.value[self.id.component] = self.limited(point[1]);
        t.set(key);
        app.select_key(Some(self.id.mark(frame)));
        app.jump(frame);
    }
}

impl View {
    pub(super) fn fit(&mut self) {
        self.bounds = None;
    }

    fn focus(&mut self, id: &ChannelId, rows: &[ChannelRow]) {
        self.visible = rows
            .iter()
            .filter(|r| r.id.node == id.node && r.id.family() == id.family())
            .map(|r| r.id.clone())
            .collect();
        self.active = Some(id.clone());
        self.bounds = None;
    }

    fn sync(&mut self, app: &Studio, rows: &[ChannelRow]) {
        if self
            .handle
            .as_ref()
            .is_some_and(|(m, _)| app.playback.selection.active.as_ref() != Some(m))
        {
            self.handle = None;
        }
        self.visible.retain(|id| id.track(&app.graph).is_some());
        if self
            .active
            .as_ref()
            .is_some_and(|id| !self.visible.contains(id))
        {
            self.active = None;
            self.drag = None;
        }
        let mark = app.playback.selection.active.as_ref();
        if let Some(m) = mark
            && !self.active.as_ref().is_some_and(|id| id.matches(m))
            && let Some(row) = rows
                .iter()
                .find(|r| r.id.matches(m) && r.id.track(&app.graph).is_some_and(|t| m.includes(t)))
        {
            if self.visible.contains(&row.id) {
                self.active = Some(row.id.clone())
            } else {
                self.focus(&row.id, rows)
            }
        }
        if self.active.is_none()
            && let Some(row) = rows
                .iter()
                .find(|r| Some(&r.id.node) == app.selected.last())
                .or_else(|| rows.first())
        {
            self.focus(&row.id, rows);
        }
    }

    fn select(&mut self, app: &mut Studio, id: &ChannelId, frame: Option<i32>) {
        self.handle = None;
        self.active = Some(id.clone());
        self.visible.insert(id.clone());
        app.selected = vec![id.node];
        app.select_key(frame.map(|f| id.mark(f)));
    }

    fn sidebar(&mut self, app: &mut Studio, ui: &mut Ui, area: Rect, rows: &[ChannelRow]) {
        let p = ui.painter_at(area);
        p.rect_filled(area, 0, PANEL);
        let head = Rect::from_min_size(area.min, vec2(area.width(), RULER));
        p.rect_filled(head, 0, FIELD);
        let name = app
            .graph
            .timeline
            .editing_id()
            .and_then(|id| app.graph.get(id));
        node_label(
            &p,
            head.left_center() + vec2(13., 0.),
            name.map_or("Channels", |n| n.name.as_str()),
            13.,
            (head.width() - 75.).max(40.),
        );
        right(
            &p,
            head.right_center() - vec2(12., 0.),
            format!("{} / {}", self.visible.len(), rows.len()),
            12.,
            MUTED,
        );
        let body = Rect::from_min_max(head.left_bottom(), area.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.shrink_clip_rect(body);
        child.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical()
            .id_salt("curves")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let mut last = None;
                for row in rows {
                    let id = &row.id;
                    if last != Some(id.node) {
                        let (_, r) = ui.allocate_space(vec2(ui.available_width(), 25.));
                        let res = hit(ui, r, ("group", id.node));
                        if res.clicked() && !self.collapsed.remove(&id.node) {
                            self.collapsed.insert(id.node);
                        }
                        let p = ui.painter();
                        p.rect_filled(r, 0, if res.hovered() { HOVER } else { HEADER });
                        let icon = if self.collapsed.contains(&id.node) {
                            Icon::Right
                        } else {
                            Icon::Down
                        };
                        icon.draw(p, r.left_center() + vec2(14., 0.), 14., MUTED);
                        node_label(
                            p,
                            r.left_center() + vec2(28., 0.),
                            &app.graph.get(id.node).unwrap().name,
                            13.5,
                            r.width() - 37.,
                        );
                        last = Some(id.node);
                    }
                    if self.collapsed.contains(&id.node) {
                        continue;
                    }
                    let (_, r) = ui.allocate_space(vec2(ui.available_width(), 24.));
                    let at = r.right_center() - vec2(15., 0.);
                    let mut name_rect = r;
                    name_rect.set_right(at.x - 12.);
                    let select = hit(ui, name_rect, ("channel", id));
                    let toggle = hit(
                        ui,
                        Rect::from_center_size(at, vec2(24., 22.)),
                        ("visible", id),
                    );
                    let active = self.active.as_ref() == Some(id);
                    let visible = self.visible.contains(id);
                    let p = ui.painter();
                    if active || select.hovered() {
                        p.rect_filled(r, 0, if active { ACTIVE } else { HEADER });
                    }
                    if active {
                        p.rect_filled(
                            Rect::from_min_size(r.min, vec2(3., r.height())),
                            0,
                            row.tint,
                        );
                    }
                    p.circle_filled(r.left_center() + vec2(20., 0.), 4., row.tint);
                    let p = p.with_clip_rect(p.clip_rect().intersect(name_rect));
                    label(
                        &p,
                        r.left_center() + vec2(33., 0.),
                        &row.name,
                        13.,
                        if active {
                            TEXT
                        } else if visible {
                            LABEL
                        } else {
                            MUTED
                        },
                    );
                    let icon = if visible { Icon::Eye } else { Icon::Hidden };
                    icon.draw(
                        ui.painter(),
                        at,
                        15.,
                        if toggle.hovered() {
                            TEXT
                        } else if visible {
                            row.tint
                        } else {
                            MUTED
                        },
                    );
                    if select
                        .on_hover_text("Select channel and frame related curves")
                        .clicked()
                    {
                        self.focus(id, rows);
                        let f = app.graph.timeline.frame;
                        self.select(
                            app,
                            id,
                            id.track(&app.graph).unwrap().index(f).ok().map(|_| f),
                        );
                    }
                    if toggle
                        .on_hover_text("Show or hide curve · Alt-click to isolate")
                        .clicked()
                    {
                        if ui.input(|i| i.modifiers.alt) || (visible && self.visible.len() == 1) {
                            self.visible.clear();
                            self.select(app, id, None);
                        } else if visible {
                            self.visible.remove(id);
                            if active
                                && let Some(next) =
                                    rows.iter().find(|r| self.visible.contains(&r.id))
                            {
                                self.select(app, &next.id, None);
                            }
                        } else {
                            self.visible.insert(id.clone());
                        }
                        self.bounds = None;
                    }
                }
            });
        p.vline(area.right(), area.y_range(), Stroke::new(1., BORDER));
    }

    fn header(&mut self, app: &mut Studio, ui: &mut Ui, area: Rect, rows: &[ChannelRow]) {
        let shortcuts = ui.is_enabled()
            && crate::keymap::search::hot(ui, area)
            && !ui.ctx().egui_wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
            && !ui.input(|i| i.pointer.any_down());
        let shortcut = |key: Shortcut, button: Response| {
            if shortcuts && key.take(&button.ctx) {
                Popup::open_id(&button.ctx, button.id.with("popup"));
                button.ctx.request_repaint();
            }
        };
        let head = header(ui, area, Icon::Curves, "Graph Editor");
        let bounds = Rect::from_min_max(head.min + vec2(147., 4.), head.max - vec2(45., 4.));
        let mut bar = ui.new_child(
            UiBuilder::new()
                .max_rect(bounds)
                .layout(Layout::left_to_right(Align::Center)),
        );
        bar.shrink_clip_rect(bounds);
        bar.spacing_mut().item_spacing.x = 6.;
        bar.spacing_mut().interact_size = vec2(46., 23.);
        ScrollArea::horizontal()
            .id_salt("curve settings")
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut bar, |ui| {
                let (_, r) = ui.allocate_space(vec2(29., 26.));
                if panel::transport(ui, r.center(), 1, app.playback.started.is_some()) {
                    app.toggle_play(ui.ctx());
                }
                let mut current = app.graph.timeline.frame;
                if ui
                    .add(DragValue::new(&mut current).range(MIN..=MAX))
                    .on_hover_text("Playhead frame")
                    .changed()
                {
                    app.jump(current);
                }
                let (_, r) = ui.allocate_space(vec2(29., 26.));
                if tool(
                    ui,
                    r.center(),
                    Icon::Fit,
                    "Fit visible curves    Home",
                    false,
                )
                .clicked()
                {
                    self.bounds = None;
                }
                ui.separator();
                app.key_clipboard_controls(ui);
                ui.separator();
                let Some(row) = rows.iter().find(|r| Some(&r.id) == self.active.as_ref()) else {
                    ui.weak(if app.graph.timeline.muted() {
                        "Show a timeline in the viewport to record new keys"
                    } else {
                        "Insert a keyframe to start editing curves"
                    });
                    return;
                };
                let id = &row.id;
                let (_, r) = ui.allocate_space(vec2(29., 26.));
                let insert = hit(ui, r, "insert curve key");
                let col = highlight(ui.painter(), &insert, false);
                buttons::diamond(
                    ui.painter(),
                    r.center(),
                    6.,
                    Color32::TRANSPARENT,
                    if insert.hovered() { col } else { GOLD },
                );
                if insert
                    .on_hover_text("Insert on active curve at playhead    I")
                    .clicked()
                {
                    row.insert(app, current, None);
                }
                shortcut(Shortcut::Interpolation, app.interpolation_control(ui));
                let Some(mark) = app
                    .playback
                    .selection
                    .active
                    .clone()
                    .filter(|m| id.matches(m))
                else {
                    ui.weak("Select a key to edit handles and values");
                    return;
                };
                let track = id.track(&app.graph).unwrap();
                let Ok(i) = track.index(mark.frame) else {
                    return;
                };
                let key = track.keys[i];
                let mut mode = key.handles[id.component].mode;
                let mut chosen = false;
                let button = ComboBox::from_id_salt("handle mode")
                    .width(127.)
                    .selected_text(mode.label())
                    .show_ui(ui, |ui| {
                        for option in Mode::ALL {
                            if ui
                                .selectable_value(&mut mode, option, option.label())
                                .clicked()
                            {
                                chosen = true;
                            }
                        }
                    })
                    .response
                    .on_hover_text(
                        "Handle type for this key    V · Converts adjoining segments to Bézier",
                    );
                shortcut(Shortcut::Handles, button);
                if chosen {
                    let track = id.track_mut(&mut app.graph).unwrap();
                    track.change_mode(i, id.component, mode);
                    if i > 0 {
                        track.keys[i - 1].interpolation = Interpolation::Bezier;
                    }
                    if i + 1 < track.keys.len() {
                        track.keys[i].interpolation = Interpolation::Bezier;
                    }
                    app.jump(current);
                }
                ui.separator();
                let t = id.track(&app.graph).unwrap();
                let mut side = self.handle.as_ref().map(|(_, s)| *s);
                let segments = [i.checked_sub(1), (i + 1 < t.keys.len()).then_some(i)].map(|s| {
                    s.filter(|&j| {
                        matches!(
                            t.keys[j].interpolation,
                            Interpolation::Bezier | Interpolation::Smooth
                        )
                    })
                });
                if side.is_some_and(|s| segments[s].is_none()) {
                    side = None;
                }
                ComboBox::from_id_salt("edit coordinates")
                    .width(97.)
                    .selected_text(match side {
                        Some(0) => "Left handle",
                        Some(_) => "Right handle",
                        None => "Key",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut side, None, "Key");
                        for (n, title) in ["Left handle", "Right handle"].iter().enumerate() {
                            if segments[n].is_some() {
                                ui.selectable_value(&mut side, Some(n), *title);
                            }
                        }
                    });
                self.handle = side.map(|s| (mark, s));
                if let Some(side) = side {
                    let seg = t.segment(segments[side].unwrap(), id.component);
                    let [mut x, mut y] = seg.points[2 - side];
                    let x_field = ui
                        .add(
                            DragValue::new(&mut x)
                                .prefix("X ")
                                .range(seg.points[0][0]..=seg.points[3][0])
                                .speed(0.1)
                                .max_decimals(4),
                        )
                        .on_hover_text("Handle frame");
                    let y_field = ui
                        .add(
                            DragValue::new(&mut y)
                                .prefix("Y ")
                                .speed(0.05)
                                .max_decimals(5),
                        )
                        .on_hover_text("Handle value");
                    if (x_field.changed() || y_field.changed()) && x.is_finite() && y.is_finite() {
                        id.track_mut(&mut app.graph).unwrap().move_handle(
                            i,
                            id.component,
                            side,
                            [x, y],
                            false,
                        );
                        app.jump(current);
                    }
                } else {
                    let mut frame = key.frame;
                    let mut val = key.value[id.component];
                    let lo = i.checked_sub(1).map_or(MIN, |j| t.keys[j].frame + 1);
                    let hi = t.keys.get(i + 1).map_or(MAX, |k| k.frame - 1);
                    let x = ui
                        .add(DragValue::new(&mut frame).range(lo..=hi))
                        .on_hover_text("Selected keyframe");
                    ui.label("Value");
                    let y = ui
                        .add(
                            DragValue::new(&mut val)
                                .range(row.range.clone())
                                .speed(if row.rgb { 1. } else { 0.01 })
                                .max_decimals(5),
                        )
                        .on_hover_text("Selected key value");
                    if (x.changed() || y.changed()) && val.is_finite() {
                        let source = id.track(&app.graph).unwrap().clone();
                        row.set_key(app, &source, i, [frame as f64, val as f64], false);
                    }
                }
                let (_, r) = ui.allocate_space(vec2(29., 26.));
                if tool(
                    ui,
                    r.center(),
                    Icon::Delete,
                    "Delete selected keys    X",
                    false,
                )
                .clicked()
                {
                    app.delete_keys();
                    ui.ctx().request_repaint();
                }
            });
    }

    fn gesture(
        &mut self,
        app: &mut Studio,
        ui: &Ui,
        plot: Plot,
        rows: &[ChannelRow],
        response: &Response,
    ) {
        let Some(row) = rows.iter().find(|r| Some(&r.id) == self.active.as_ref()) else {
            return;
        };
        if row.id.track(&app.graph).is_none() {
            return;
        }
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.hover_pos()));
        let start = response.drag_started_by(PointerButton::Primary);
        let release = response.drag_stopped_by(PointerButton::Primary);
        let moving = response.dragged_by(PointerButton::Primary);
        if self.cancelled {
            self.cancelled = ui.input(|i| i.pointer.primary_down());
            return;
        }
        let origin = if start {
            ui.input(|i| i.pointer.press_origin())
        } else if response.clicked_by(PointerButton::Primary) {
            pointer
        } else {
            None
        };
        let hovered = if response.hovered() || origin.is_some() {
            origin
                .or(pointer)
                .and_then(|pos| plot.hit(app, self, rows, pos))
        } else {
            None
        };
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        if let Some(pos) = origin {
            let target = plot.point(pos);
            let frame = target[0].round().clamp(MIN as f64, MAX as f64) as i32;
            if let Some(hit) = hovered {
                let t = hit.id.track(&app.graph).unwrap();
                let key = t.keys[hit.index];
                let source = t.clone();
                let old = app.graph.timeline.frame;
                if !start && hit.side.is_none() && ui.input(|i| i.modifiers.shift) {
                    self.active = Some(hit.id.clone());
                    app.selected = vec![hit.id.node];
                    app.playback
                        .selection
                        .add(&app.graph, hit.id.mark(key.frame), true);
                } else {
                    self.select(app, &hit.id, Some(key.frame));
                }
                self.handle = hit.side.map(|s| (hit.id.mark(key.frame), s));
                app.playback.started = None;
                if hit.side.is_none() {
                    app.jump(key.frame);
                }
                if start {
                    let mods = ui.input(|i| i.modifiers);
                    self.drag = Some(Gesture {
                        hit,
                        source,
                        origin: pos,
                        frame: old,
                        copy: mods.shift,
                        free: mods.alt,
                    });
                }
            } else if plot.rect.contains(pos)
                && (ui.input(|i| i.modifiers.command || i.modifiers.ctrl)
                    || response.double_clicked())
            {
                row.insert(app, frame, Some(target[1]));
            } else {
                app.jump(frame);
                app.playback.selection.clear();
            }
            ui.ctx().request_repaint();
        }
        if self.drag.is_some()
            && ui.input(|i| i.key_pressed(Key::Escape) || i.pointer.secondary_clicked())
        {
            let drag = self.drag.take().unwrap();
            self.cancelled = true;
            let id = &drag.hit.id;
            let mark = id.mark(drag.source.keys[drag.hit.index].frame);
            if let Some(t) = id.track_mut(&mut app.graph) {
                *t = drag.source;
            }
            app.select_key(Some(mark));
            app.jump(drag.frame);
            ui.ctx().request_repaint();
            return;
        }
        if (moving || release)
            && let Some(pos) = pointer
        {
            if let Some(drag) = &self.drag {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let hit = &drag.hit;
                let id = &hit.id;
                let target = plot.point(hit.at + (pos - drag.origin));
                if let Some(side) = hit.side {
                    if let Some(t) = id.track_mut(&mut app.graph) {
                        t.clone_from(&drag.source);
                        t.move_handle(hit.index, id.component, side, target, drag.free);
                        app.jump(drag.frame);
                    }
                } else if let Some(channel) = rows.iter().find(|r| &r.id == id) {
                    channel.set_key(app, &drag.source, hit.index, target, drag.copy);
                }
            } else if moving {
                app.jump(plot.point(pos)[0].round() as i32);
            }
            ui.ctx().request_repaint();
        }
        if release {
            self.drag = None
        }
    }
}

impl Studio {
    pub(crate) fn graph_editor(&mut self, ui: &mut Ui, area: Rect, slot: u32) {
        let mut view = self.playback.graphs.remove(&slot).unwrap_or_default();
        let body = Rect::from_min_max(area.min + vec2(0., HEADER_H), area.max);
        ui.interact(body, panel_id(slot, "graph editor"), Sense::hover());
        let width = (area.width() * 0.22).clamp(128., 214.);
        let sidebar = Rect::from_min_size(body.min, vec2(width, body.height()));
        let chart = Rect::from_min_max(sidebar.right_top(), body.max);
        let rect = Rect::from_min_max(chart.min + vec2(0., RULER), chart.max);
        let rows = channels(&self.graph);
        view.sync(self, &rows);
        self.select_all_shortcut(ui, area, |node, path| {
            view.visible
                .iter()
                .any(|id| id.node == node && id.path == path)
        });
        view.sidebar(self, ui, sidebar, &rows);
        view.header(self, ui, area, &rows);
        let response = ui.interact(chart, panel_id(slot, "curve plot"), Sense::click_and_drag());
        if rows.is_empty() {
            ui.painter().rect_filled(chart, 0, CANVAS);
            let msg = if self.graph.timeline.muted() {
                "Show a timeline in the viewport to record new keys"
            } else if chart.width() > 470. {
                "Select a node and press I, or key a property using its diamond"
            } else {
                "Press I to add keys"
            };
            ui.painter_at(chart).text(
                chart.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(14.),
                LABEL,
            );
        }
        let hot = ui.is_enabled()
            && crate::keymap::search::hot(ui, body)
            && !ui.ctx().egui_wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
            && !ui.input(|i| i.pointer.any_down());
        if hot && Shortcut::FitGraph.take(ui.ctx()) {
            view.bounds = None;
        }
        if hot && let Some(remove) = buttons::key_shortcut(ui.ctx()) {
            if let Some(row) = rows.iter().find(|r| Some(&r.id) == view.active.as_ref()) {
                if remove {
                    self.graph.key_node(row.id.node, Some(&row.id.path), true);
                } else {
                    row.insert(self, self.graph.timeline.frame, None);
                }
            } else {
                self.key_selected(remove);
            }
            ui.ctx().request_repaint();
        }
        if rect.width() > 10.
            && rect.height() > 10.
            && view
                .active
                .as_ref()
                .and_then(|id| id.track(&self.graph))
                .is_some()
        {
            let bounds = view
                .bounds
                .get_or_insert_with(|| Bounds::fit(&self.graph, &rows, &view.visible));
            bounds.navigate(ui, rect, &response);
            let plot = Plot {
                bounds: *bounds,
                rect,
            };
            self.begin_key_transform(ui, area, true, |p| plot.point(p));
            if ui.is_enabled() {
                view.gesture(self, ui, plot, &rows, &response);
            }
            plot.paint(ui, self, &view, &rows);
        }
        self.playback.graphs.insert(slot, view);
    }
}
