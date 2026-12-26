use super::*;
use crate::keymap::Action as Shortcut;
use buttons::diamond;
use std::collections::{BTreeSet, HashSet};

const ROW: f32 = 23.;
const RULER: f32 = 26.;

#[derive(Default, Clone)]
struct View {
    zoom: f32,
    box_start: Option<Pos2>,
    pan: f32,
    scroll: f32,
    collapsed: HashSet<NodeId>,
}

#[derive(Clone, Copy)]
struct Scale {
    x: f32,
    pixels: f32,
}
impl Scale {
    fn new(plot: Rect, t: Timeline, v: &View) -> Self {
        let width = (plot.width() - 44.).max(12.);
        let pixels = width / (t.end - t.start).max(1) as f32 * v.zoom;
        Self {
            x: plot.left() + 22. + v.pan - t.start as f32 * pixels,
            pixels,
        }
    }
    fn pos(self, frame: i32) -> f32 {
        self.x + frame as f32 * self.pixels
    }
    fn frame(self, x: f32) -> i32 {
        ((x - self.x) / self.pixels)
            .round()
            .clamp(MIN as f32, MAX as f32) as i32
    }
}

pub(super) fn transport(ui: &mut Ui, at: Pos2, index: i32, playing: bool) -> bool {
    let (label, key) = match index {
        -3 => ("First frame", Shortcut::FirstFrame),
        -2 => ("Previous keyframe", Shortcut::PrevKey),
        -1 | 1 if playing => ("Pause", Shortcut::Play),
        -1 => ("Play backward", Shortcut::Reverse),
        1 => ("Play", Shortcut::Play),
        2 => ("Next keyframe", Shortcut::NextKey),
        _ => ("Last frame", Shortcut::LastFrame),
    };
    let tip = key.tooltip(ui.ctx(), label);
    let r = hit(
        ui,
        Rect::from_center_size(at, vec2(27., 26.)),
        ("transport", index),
    );
    let p = ui.painter();
    let mut col = highlight(p, &r, index.abs() == 1 && playing);
    if index.abs() == 1 {
        col = if playing { PURPLE } else { TEXT };
    }
    let d = if index < 0 { -1. } else { 1. };
    let stroke = Stroke::new(1.7, col);
    if index.abs() == 1 && playing {
        for x in [-3., 3.] {
            p.vline(at.x + x, at.y - 6.0..=at.y + 6., Stroke::new(3., col));
        }
    } else if index.abs() == 2 {
        diamond(p, at - vec2(d, 0.), 4.6, col, col);
    } else {
        let w = if index.abs() == 1 { 5.4 } else { 4. };
        p.add(Shape::convex_polygon(
            vec![
                at + vec2(-w * d, -6.),
                at + vec2(w * d, 0.),
                at + vec2(-w * d, 6.),
            ],
            col,
            Stroke::NONE,
        ));
    }
    if index.abs() != 1 {
        p.vline(at.x + 6.6 * d, at.y - 6.0..=at.y + 6., stroke);
    }
    r.on_hover_text(tip).clicked()
}

pub(super) fn interpolation_label(mode: Interpolation) -> &'static str {
    match mode {
        Interpolation::Smooth => "Smooth",
        Interpolation::Bezier => "Bézier",
        Interpolation::Linear => "Linear",
        Interpolation::Constant => "Constant",
    }
}

impl Studio {
    pub(super) fn interpolation_control(&mut self, ui: &mut Ui) -> Response {
        let selected = self.playback.selection.active.as_ref();
        let mut mode = selected
            .and_then(|m| {
                let track = self
                    .graph
                    .get(m.node)?
                    .editor_tracks(self.graph.timeline)
                    .iter()
                    .find(|t| m.includes(t))?;
                Some(track.keys[track.index(m.frame).ok()?].interpolation)
            })
            .unwrap_or(self.graph.timeline.interpolation);
        ComboBox::from_id_salt("interpolation")
            .width(97.)
            .selected_text(interpolation_label(mode))
            .show_ui(ui, |ui| {
                for option in [
                    Interpolation::Bezier,
                    Interpolation::Smooth,
                    Interpolation::Linear,
                    Interpolation::Constant,
                ] {
                    if ui
                        .selectable_value(&mut mode, option, interpolation_label(option))
                        .clicked()
                    {
                        self.graph.timeline.interpolation = option;
                        self.playback
                            .selection
                            .set_interpolation(&mut self.graph, option);
                    }
                }
            })
            .response
            .on_hover_text("Interpolation after selected keys and for new keys")
    }

    fn timeline_picker(&mut self, ui: &mut Ui, view: &mut View) {
        let Some(current) = self.graph.timeline.editing_id() else {
            return;
        };
        let Some(node) = self.graph.get(current) else {
            return;
        };
        let name = &node.name;
        let mut choice = current;
        ui.weak("Edit");
        ComboBox::from_id_salt("timeline editor")
            .selected_text(name)
            .width(130.)
            .truncate()
            .show_ui(ui, |ui| {
                for node in self.graph.timelines() {
                    ui.selectable_value(&mut choice, node.id, &node.name);
                }
            })
            .response
            .on_hover_text(format!("Edit keys and curves for {name}"));
        if choice != current && self.graph.select_editor_timeline(choice) {
            self.playback.clear_editor_selection();
            view.scroll = 0.;
            ui.ctx().request_repaint();
        }
        let preview = self
            .graph
            .timeline
            .active_id()
            .and_then(|id| self.graph.get(id));
        let name = preview.map_or("Base pose", |n| n.name.as_str());
        let (icon, color) = if preview.is_some() {
            (Icon::Eye, MINT)
        } else {
            (Icon::Hidden, MUTED)
        };
        ui.separator();
        let (_, eye) = ui.allocate_space(vec2(17., 20.));
        icon.draw(ui.painter(), eye.center(), 16., color);
        ui.weak("Viewport");
        ui.add_sized(
            vec2(102., 22.),
            Label::new(RichText::new(name).color(color)).truncate(),
        )
        .on_hover_text(format!(
            "Viewport  ·  {name}\nUse the eye on a Timeline or Merge Timeline node to change the preview"
        ));
        ui.separator();
    }

    fn time_header(&mut self, ui: &mut Ui, area: Rect, view: &mut View) {
        let picker = self.graph.timeline.source != Source::Project;
        let head = header(
            ui,
            area,
            Icon::Timeline,
            if picker { "" } else { "Timeline" },
        );
        let mut bar = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    head.min + vec2(if picker { 44. } else { 119. }, 4.),
                    head.max - vec2(45., 4.),
                ))
                .layout(Layout::left_to_right(Align::Center)),
        );
        bar.shrink_clip_rect(bar.max_rect());
        bar.spacing_mut().item_spacing.x = 6.;
        bar.spacing_mut().interact_size = vec2(46., 23.);
        ScrollArea::horizontal()
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut bar, |ui| {
                if picker {
                    self.timeline_picker(ui, view);
                }
                let t = self.graph.timeline;
                let (_, row) = ui.allocate_space(vec2(171., 27.));
                for (j, i) in [-3, -2, -1, 1, 2, 3].into_iter().enumerate() {
                    if transport(
                        ui,
                        row.center() + vec2((j as f32 - 2.5) * 28., 0.),
                        i,
                        self.playback.started.is_some() && self.playback.reverse == (i < 0),
                    ) {
                        match i {
                            -3 => self.jump(t.start),
                            3 => self.jump(t.end),
                            -1 | 1 => {
                                if self.playback.reverse != (i < 0) {
                                    self.playback.started = None;
                                }
                                self.play(ui.ctx(), i < 0)
                            }
                            _ => {
                                if let Some(frame) = self.graph.adjacent_key(i > 0) {
                                    self.jump(frame)
                                }
                            }
                        }
                    }
                }
                let mut frame = t.frame;
                if ui
                    .add(DragValue::new(&mut frame).range(MIN..=MAX))
                    .on_hover_text("Current frame")
                    .changed()
                {
                    self.jump(frame);
                }
                ui.separator();
                if !t.muted() {
                    let (_, buttons) = ui.allocate_space(vec2(60., 27.));
                    let at = buttons.center() - vec2(15., 0.);
                    let r = hit(
                        ui,
                        Rect::from_center_size(at, vec2(28., 26.)),
                        "key selection",
                    );
                    let c = highlight(ui.painter(), &r, false);
                    diamond(
                        ui.painter(),
                        at,
                        6.,
                        Color32::TRANSPARENT,
                        if r.hovered() { c } else { GOLD },
                    );
                    if r.on_hover_text("Insert keys on selected nodes    I")
                        .clicked()
                    {
                        self.key_selected(false);
                    }
                    let at = at + vec2(30., 0.);
                    let r = hit(ui, Rect::from_center_size(at, vec2(28., 26.)), "auto key");
                    let c = highlight(ui.painter(), &r, t.auto_key);
                    let red = Color32::from_rgb(255, 97, 111);
                    ui.painter().circle_stroke(
                        at,
                        6.6,
                        Stroke::new(1.5, if t.auto_key { red } else { c }),
                    );
                    ui.painter()
                        .circle_filled(at, 3.8, if t.auto_key { red } else { MUTED });
                    if r.on_hover_text("Auto Key    Record changes to supported properties")
                        .clicked()
                    {
                        self.graph.timeline.auto_key = !t.auto_key;
                    }
                }
                ui.toggle_value(&mut self.graph.timeline.looping, "Loop")
                    .on_hover_text("Loop playback");
                ui.separator();
                ui.label("Start");
                ui.add(DragValue::new(&mut self.graph.timeline.start).range(MIN..=t.end));
                ui.label("End");
                ui.add(DragValue::new(&mut self.graph.timeline.end).range(t.start..=MAX));
                ui.add(
                    DragValue::new(&mut self.graph.timeline.fps)
                        .range(1..=240)
                        .suffix(" fps"),
                )
                .on_hover_text("Frames per second");
                ui.separator();
                let _ = self.interpolation_control(ui);
                self.key_clipboard_controls(ui);
                if self.graph.nodes.iter().any(Node::constraint) {
                    request_fk_bake(ui);
                }
                let (_, r) = ui.allocate_space(vec2(32., 28.));
                if tool(
                    ui,
                    r.center(),
                    Icon::Fit,
                    "Frame playback range    Home",
                    false,
                )
                .clicked()
                {
                    view.zoom = 1.;
                    view.pan = 0.;
                }
            });
    }
}

struct Row<'a> {
    node: &'a Node,
    track: Option<&'a Track>,
    y: f32,
}
impl Row<'_> {
    fn frames(&self, clock: Timeline) -> BTreeSet<i32> {
        if let Some(t) = self.track {
            t.keys.iter().map(|k| k.frame).collect()
        } else {
            self.node
                .editor_tracks(clock)
                .iter()
                .flat_map(|t| t.keys.iter().map(|k| k.frame))
                .collect()
        }
    }
    fn mark(&self, frame: i32) -> Mark {
        Mark {
            node: self.node.id,
            path: self.track.map(|t| t.path.clone()),
            frame,
        }
    }
}

fn grid(p: &Painter, plot: Rect, t: Timeline, s: Scale) {
    let ruler = Rect::from_min_size(plot.min, vec2(plot.width(), RULER));
    p.rect_filled(ruler, 0, HEADER);
    let mut range = plot;
    range.set_left(s.pos(t.start));
    range.set_right(s.pos(t.end).max(range.left() + 1.));
    p.rect_filled(range.intersect(plot), 0, Color32::from_white_alpha(7));
    let target = 62. / s.pixels;
    let base = 10f32.powf(target.log10().floor());
    let step = ([1., 2., 5., 10.]
        .into_iter()
        .map(|v| v * base)
        .find(|v| *v >= target)
        .unwrap_or(1.)
        .round() as i32)
        .max(1);
    let sub = if step % 5 == 0 {
        step / 5
    } else if step % 2 == 0 {
        step / 2
    } else {
        step
    };
    let mut f = s.frame(plot.left()).div_euclid(sub) * sub;
    let end = s.frame(plot.right());
    while f <= end {
        let x = s.pos(f);
        let major = f % step == 0;
        p.vline(
            x,
            ruler.bottom()..=plot.bottom(),
            Stroke::new(1., Color32::from_white_alpha(if major { 21 } else { 8 })),
        );
        if major {
            p.text(
                pos2(x, ruler.center().y),
                Align2::CENTER_CENTER,
                f.to_string(),
                FontId::proportional(12.),
                LABEL,
            );
        } else {
            p.vline(
                x,
                ruler.bottom() - 4.0..=ruler.bottom(),
                Stroke::new(1., LINE),
            );
        }
        f += sub;
    }
    for f in [t.start, t.end] {
        p.vline(
            s.pos(f),
            ruler.bottom()..=plot.bottom(),
            Stroke::new(1., BLUE.gamma_multiply(0.52)),
        );
    }
}

fn playhead(p: &Painter, plot: Rect, s: Scale, frame: i32) {
    let x = s.pos(frame);
    let at = pos2(x, plot.top() + RULER * 0.5);
    let width = (frame.to_string().len() as f32 * 8. + 12.).max(28.);
    p.vline(
        x,
        plot.top() + RULER - 4.0..=plot.bottom(),
        Stroke::new(1.6, BLUE),
    );
    p.rect_filled(Rect::from_center_size(at, vec2(width, 21.)), 4, BLUE);
    p.text(
        at,
        Align2::CENTER_CENTER,
        frame.to_string(),
        FontId::proportional(13.),
        CANVAS,
    );
}

impl Studio {
    pub(crate) fn timeline_panel(&mut self, ui: &mut Ui, area: Rect, slot: u32) {
        self.select_all_shortcut(ui, area, |_, _| true);
        let id = panel_id(slot, "timeline");
        let mut v = ui.data_mut(|d| {
            d.get_temp::<View>(id).unwrap_or_else(|| View {
                zoom: 1.,
                ..Default::default()
            })
        });
        self.time_header(ui, area, &mut v);
        let body = Rect::from_min_max(area.min + vec2(0., HEADER_H), area.max);
        let width = (body.width() * 0.22).clamp(112., 182.);
        let plot = Rect::from_min_max(body.min + vec2(width, 0.), body.max);
        if plot.width() < 12. || plot.height() < RULER {
            return;
        }
        let response = ui.interact(body, id, Sense::click_and_drag());
        let pointer = ui.input(|i| i.pointer.hover_pos());
        if crate::keymap::search::hovered(&response)
            && let Some(pos) = pointer
        {
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            if pos.x < plot.left() || ui.input(|i| i.modifiers.shift) {
                v.scroll -= scroll.y + scroll.x;
            } else {
                let zoom = (v.zoom * (scroll.y * 0.005).exp()).clamp(0.08, 500.);
                let offset = pos.x - plot.left() - 22.;
                v.pan = offset - (offset - v.pan) * zoom / v.zoom + scroll.x;
                v.zoom = zoom;
            }
            if !ui.ctx().egui_wants_keyboard_input() && Shortcut::FitTimeline.take(ui.ctx()) {
                v.pan = 0.;
                v.zoom = 1.;
                v.scroll = 0.;
            }
        }
        if response.dragged_by(PointerButton::Middle) {
            v.pan += response.drag_delta().x;
            v.scroll -= response.drag_delta().y;
        }
        let bound = plot.width() * v.zoom.max(1.);
        v.pan = v.pan.clamp(-bound, plot.width());
        let t = self.graph.timeline;
        let s = Scale::new(plot, t, &v);
        self.begin_key_transform(ui, area, false, |p| {
            [f64::from(p.x - s.x) / f64::from(s.pixels), 0.]
        });
        let top = plot.top() + RULER;
        let tracks = Rect::from_min_max(pos2(area.left(), top), area.max);
        let nodes: Vec<_> = self
            .graph
            .nodes
            .iter()
            .filter(|n| !n.editor_tracks(t).is_empty())
            .collect();
        let count: usize = nodes
            .iter()
            .map(|n| {
                1 + if v.collapsed.contains(&n.id) {
                    0
                } else {
                    n.editor_tracks(t).len()
                }
            })
            .sum();
        let height = count as f32 * ROW;
        v.scroll = v.scroll.clamp(0., (height - tracks.height()).max(0.));
        let p = ui.painter();
        p.rect_filled(body, 0, CANVAS);
        let sidebar = Rect::from_min_max(body.min, pos2(plot.left(), body.bottom()));
        p.rect_filled(sidebar, 0, PANEL);
        p.rect_filled(
            Rect::from_min_size(sidebar.min, vec2(width, RULER)),
            0,
            FIELD,
        );
        label(
            p,
            sidebar.min + vec2(14., RULER / 2.),
            "Channels",
            13.,
            LABEL,
        );
        right(
            p,
            pos2(plot.left() - 12., body.top() + RULER / 2.),
            nodes.len(),
            12.,
            MUTED,
        );
        let chart = ui.painter_at(plot);
        grid(&chart, plot, t, s);
        let lines = ui.painter_at(tracks);
        let labels = ui.painter_at(tracks.intersect(sidebar));
        let keys = ui.painter_at(tracks.intersect(plot));
        let mut y = top + ROW / 2. - v.scroll;
        let mut rows = vec![];
        for node in nodes {
            rows.push(Row {
                node,
                track: None,
                y,
            });
            y += ROW;
            if !v.collapsed.contains(&node.id) {
                for track in node.editor_tracks(t) {
                    rows.push(Row {
                        node,
                        track: Some(track),
                        y,
                    });
                    y += ROW;
                }
            }
        }
        let origin = if response.drag_started_by(PointerButton::Primary) {
            ui.input(|i| i.pointer.press_origin())
        } else if response.clicked_by(PointerButton::Primary) {
            response.interact_pointer_pos()
        } else {
            None
        };
        let mut picked = None;
        let mut channel = None;
        let shift = ui.input(|i| i.modifiers.shift);
        let released = response.drag_stopped_by(PointerButton::Primary);
        let marquee = v
            .box_start
            .zip(pointer)
            .map(|(start, end)| Rect::from_two_pos(start, end).intersect(tracks.intersect(plot)));
        if rows.is_empty() {
            labels.text(
                pos2(sidebar.left() + 12., top + ROW),
                Align2::LEFT_CENTER,
                "No keys",
                FontId::proportional(13.),
                MUTED,
            );
            let msg = if self.graph.timeline.muted() {
                "Show a timeline in the viewport to record new keys"
            } else if plot.width() > 455. {
                "Select a node and press I, or click a diamond in Node Properties"
            } else {
                "Press I to insert keys"
            };
            keys.text(
                plot.intersect(tracks).center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(14.),
                MUTED,
            );
        }
        for row in &rows {
            let y = row.y;
            if y + ROW / 2. < top || y - ROW / 2. > area.bottom() {
                continue;
            }
            let rect =
                Rect::from_center_size(pos2(tracks.center().x, y), vec2(tracks.width(), ROW));
            let group = row.track.is_none();
            let active = self.selected.contains(&row.node.id);
            let hovered = pointer.is_some_and(|p| rect.contains(p)) && response.hovered();
            if group {
                lines.rect_filled(
                    rect,
                    0,
                    if active {
                        Color32::from_rgba_unmultiplied(126, 104, 219, 46)
                    } else {
                        Color32::from_white_alpha(12)
                    },
                );
            } else if hovered {
                lines.rect_filled(rect, 0, Color32::from_white_alpha(9));
            }
            lines.hline(
                rect.x_range(),
                rect.bottom(),
                Stroke::new(1., Color32::from_black_alpha(55)),
            );
            if let Some(track) = row.track {
                let target = track
                    .target()
                    .and_then(|id| self.graph.get(id))
                    .map(|n| format!("Weight · {}", n.name))
                    .or_else(|| {
                        row.node
                            .keyable()
                            .into_iter()
                            .find(|c| c.path == track.path)
                            .map(|c| c.label)
                    });
                label(
                    &labels,
                    pos2(area.left() + 32., y),
                    target.as_deref().unwrap_or(&track.path),
                    12.5,
                    LABEL,
                );
            } else {
                let icon = if v.collapsed.contains(&row.node.id) {
                    Icon::Right
                } else {
                    Icon::Down
                };
                icon.draw(
                    &labels,
                    pos2(area.left() + 15., y),
                    14.,
                    if active { PURPLE } else { MUTED },
                );
                node_label(
                    &labels,
                    pos2(area.left() + 30., y),
                    &row.node.name,
                    13.5,
                    width - 38.,
                );
            }
            let at = origin.filter(|p| tracks.contains(*p) && rect.contains(*p));
            if let Some(pos) = at
                && pos.x < plot.left()
            {
                channel = Some(row.node.id);
                if group && pos.x < area.left() + 27. && !v.collapsed.remove(&row.node.id) {
                    v.collapsed.insert(row.node.id);
                }
            }
            let mut closest = 8.;
            for frame in row.frames(t) {
                let x = s.pos(frame);
                if x < plot.left() - 8. || x > plot.right() + 8. {
                    continue;
                }
                if let Some(pos) = at
                    && pos.x >= plot.left()
                    && (x - pos.x).abs() < closest
                {
                    picked = Some(row.mark(frame));
                    closest = (x - pos.x).abs();
                }
                let center = pos2(x, y);
                let in_box = marquee.is_some_and(|r| r.contains(center));
                if in_box && released {
                    self.playback
                        .selection
                        .add(&self.graph, row.mark(frame), false);
                }
                let selected = self.playback.selection.contains(
                    row.node.id,
                    row.track.map(|t| t.path.as_str()),
                    frame,
                );
                let hot = hovered && pointer.is_some_and(|pos| pos.distance(center) < 8.);
                if hot {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                }
                let radius = if group { 6.5 } else { 5. };
                let fill = if hot {
                    TEXT
                } else if selected || in_box {
                    GOLD
                } else if group {
                    PURPLE
                } else {
                    LABEL
                };
                diamond(&keys, center, radius, fill, BORDER);
                if let Some(drag) = &self.playback.drag
                    && selected
                {
                    diamond(
                        &keys,
                        pos2(s.pos(frame + drag.to - drag.mark.frame), y),
                        radius + 1.,
                        GOLD,
                        TEXT,
                    );
                }
            }
        }
        if let Some(r) = marquee {
            keys.rect(
                r,
                1,
                Color32::from_rgba_unmultiplied(133, 111, 240, 32),
                Stroke::new(1., PURPLE),
                StrokeKind::Inside,
            );
        }
        if released || !ui.input(|i| i.pointer.primary_down()) {
            v.box_start = None;
        }
        if height > tracks.height() {
            let h = tracks.height();
            let thumb = (h * h / height).max(10.);
            let offset = v.scroll / (height - h) * (h - thumb);
            labels.rect_filled(
                Rect::from_min_size(pos2(plot.left() - 5., top + offset), vec2(3., thumb)),
                2,
                MUTED,
            );
        }
        p.vline(plot.left(), body.y_range(), Stroke::new(1., BORDER));
        p.hline(body.x_range(), top, Stroke::new(1., BORDER));
        let started = response.drag_started_by(PointerButton::Primary);
        if let Some(id) = channel {
            self.selected = vec![id];
            self.playback.selection.clear();
        } else if let Some(mark) = picked {
            self.jump(mark.frame);
            self.selected = vec![mark.node];
            if started
                && self
                    .playback
                    .selection
                    .contains(mark.node, mark.path.as_deref(), mark.frame)
            {
                self.playback.selection.active = Some(mark.clone());
            } else if shift && !started {
                self.playback.selection.add(&self.graph, mark.clone(), true);
            } else {
                self.select_key(Some(mark.clone()));
            }
            if started {
                self.playback.drag = Some(Drag {
                    to: mark.frame,
                    mark,
                    copy: shift,
                });
            }
        } else if let Some(pos) = origin
            && plot.contains(pos)
        {
            if started && tracks.contains(pos) {
                self.playback.started = None;
                if !shift {
                    self.playback.selection.clear();
                }
                v.box_start = Some(pos);
            } else {
                if tracks.contains(pos) && !shift {
                    self.playback.selection.clear();
                }
                self.jump(s.frame(pos.x));
            }
        }
        if response.dragged_by(PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            if let Some(drag) = &mut self.playback.drag {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                drag.to = s.frame(pos.x);
            } else if v.box_start.is_none()
                && ui.input(|i| i.pointer.press_origin().is_some_and(|o| plot.contains(o)))
            {
                self.jump(s.frame(pos.x));
            }
        }
        if released && let Some(drag) = self.playback.drag.take() {
            self.move_keys(drag);
            ui.ctx().request_repaint();
        }
        if origin.is_some() {
            ui.ctx().request_repaint();
        }
        playhead(
            &chart,
            plot,
            s,
            self.playback
                .drag
                .as_ref()
                .map_or(self.graph.timeline.frame, |d| d.to),
        );
        ui.data_mut(|d| d.insert_temp(id, v));
    }
}
