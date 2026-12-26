use super::*;
use crate::keymap::Action as Shortcut;
use crate::modeling::{Anchor, DrawSurface, Drawing, SplinePairs, SurfaceSpline};

type Surfaces = [Result<Arc<DrawSurface>, &'static str>; 2];

#[derive(Default)]
pub(super) struct Editor {
    selected: Option<usize>,
    requested: Option<usize>,
    drawing: Option<Draft>,
    drag: Option<Drag>,
    samples: bool,
}

struct Draft {
    side: usize,
    pair: usize,
    original: SurfaceSpline,
}

enum Drag {
    Control {
        side: usize,
        pair: usize,
        point: usize,
    },
    Sketch {
        side: usize,
        last: Pos2,
    },
}

fn tint(i: usize) -> Color32 {
    [MINT, Color32::GOLD, BLUE, PINK, PURPLE][i % 5]
}

fn hit(surface: &DrawSurface, view: &View, pos: Pos2) -> Option<Anchor> {
    if !view.rect.contains(pos) {
        return None;
    }
    let ndc = (pos - view.rect.center()) * 2. / view.rect.size();
    let origin = view
        .vp
        .inverse()
        .project_point3(Vec3::new(ndc.x, -ndc.y, 0.));
    surface.hit(origin, view.up.cross(view.right))
}

fn nearest(
    surface: &DrawSurface,
    view: &View,
    pos: Pos2,
    side: usize,
    s: &SplinePairs,
) -> Option<(usize, usize)> {
    let mut best = None;
    let mut distance = 81.;
    for (row, pair) in s.drawn.iter().enumerate() {
        for (i, &point) in pair[side].points.iter().enumerate() {
            let Some(p) = surface.position(point) else {
                continue;
            };
            let screen = view.screen(p);
            let d = screen.distance_sq(pos);
            if d <= distance && visible(surface, view, p) {
                best = Some((row, i));
                distance = d;
            }
        }
    }
    best
}

fn visible(surface: &DrawSurface, view: &View, p: Vec3) -> bool {
    let back = view.right.cross(view.up);
    // Start just in front of the point so its own triangle doesn't hide it.
    surface
        .hit(p + back * view.scale_at(p) * 0.4, back)
        .is_none()
}

// Dragging a visible span adds a control at that span, including the seam
// of a closed curve. The other pane's control count is independent.
fn span(
    surface: &DrawSurface,
    view: &View,
    pos: Pos2,
    side: usize,
    s: &SplinePairs,
    drawing: &Drawing,
) -> Option<(usize, usize)> {
    let mut best = None;
    let mut distance = 36.;
    for (row, paths) in drawing.paths.iter().enumerate() {
        let path = &paths[side];
        if path.len() < 2 {
            continue;
        }
        let line = &s.drawn[row][side];
        let spans = line.points.len() - usize::from(!line.closed);
        for (i, p) in path.windows(2).enumerate() {
            let a = view.screen(p[0]);
            let b = view.screen(p[1]);
            let ab = b - a;
            let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-8)).clamp(0., 1.);
            let d = pos.distance_sq(a + ab * t);
            if d < distance && visible(surface, view, p[0].lerp(p[1], t)) {
                distance = d;
                best = Some((row, i * spans / (path.len() - 1) + 1));
            }
        }
    }
    best
}

impl Editor {
    fn sync(&mut self, s: &SplinePairs) {
        self.selected = self.selected.filter(|&i| i < s.drawn.len());
        self.requested = self.requested.filter(|&i| i < s.drawn.len());
        if let Some(stroke) = &self.drawing
            && s.drawn
                .get(stroke.pair)
                .is_none_or(|p| p[stroke.side].closed || p[stroke.side].points.is_empty())
        {
            self.finish();
        }
    }

    fn finish(&mut self) {
        self.drawing = None;
        self.drag = None;
    }

    fn remove_empty(&mut self, s: &mut SplinePairs, i: usize) {
        if s.drawn[i].iter().all(|line| line.points.is_empty()) {
            s.drawn.remove(i);
            self.selected = None;
            self.requested = None;
            self.finish();
        }
    }

    fn begin(&mut self, s: &mut SplinePairs, side: usize) -> Option<usize> {
        if let Some(stroke) = &self.drawing
            && stroke.side == side
        {
            return Some(stroke.pair);
        }
        self.finish();
        let empty = |i: usize| s.drawn[i][side].points.is_empty();
        // Drawing all the left guides first still pairs them in creation
        // order. Only an explicit selection overrides the next empty slot.
        let i = if let Some(i) = self
            .requested
            .take()
            .filter(|&i| empty(i))
            .or_else(|| (0..s.drawn.len()).find(|&i| empty(i)))
        {
            i
        } else {
            if !s.can_add_pair() {
                return None;
            }
            s.drawn.push(Default::default());
            s.drawn.len() - 1
        };
        self.selected = Some(i);
        self.drawing = Some(Draft {
            side,
            pair: i,
            original: Default::default(),
        });
        Some(i)
    }

    pub(super) fn tools(&mut self, ui: &mut Ui, s: &mut SplinePairs) {
        self.sync(s);
        Frame::NONE.inner_margin(Margin::symmetric(14, 3)).show(ui, |ui| {
            ui.weak("Click to place points or drag to sketch. Right-click or Enter finishes. Click the first point to close.");
            ui.weak("Drag a point to move it or a line to insert a point. Ctrl-click deletes a point. Shift-click an endpoint to continue.");
            ui.horizontal_wrapped(|ui| {
                let finish=Button::new("Finish spline");
                if ui.add_enabled(self.drawing.is_some(), finish).clicked() {
                    self.finish();
                }
                if ui.toggle_value(&mut self.samples, "Show samples (D)").changed() {
                    self.finish();
                }
            });
            if !s.drawn.is_empty() {
                self.pair_options(ui,s);
            }
        });
    }

    fn pair_options(&mut self, ui: &mut Ui, s: &mut SplinePairs) {
        let current = self.selected.unwrap_or(0);
        let name = |i: usize| {
            let [a, b] = &s.drawn[i];
            format!(
                "Pair {}   ·   {} / {} points",
                i + 1,
                a.points.len(),
                b.points.len()
            )
        };
        ComboBox::from_id_salt("surface pair")
            .selected_text(name(current))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for i in 0..s.drawn.len() {
                    let text = RichText::new(name(i)).color(tint(i));
                    if ui.selectable_label(i == current, text).clicked() {
                        self.selected = Some(i);
                        self.requested = Some(i);
                        self.finish();
                    }
                }
            });
        let i = self.selected.unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            let reverse = Button::new("Reverse fixed spline");
            if ui
                .add_enabled(s.drawn[i][1].points.len() >= 2, reverse)
                .clicked()
            {
                self.finish();
                let line = &mut s.drawn[i][1];
                line.points[usize::from(line.closed)..].reverse();
            }
            if ui.button("Delete pair").clicked() {
                self.finish();
                self.selected = i.checked_sub(1);
                self.requested = None;
                s.drawn.remove(i);
            }
            if ui.button("Clear all").clicked() {
                *self = Self::default();
                s.drawn.clear();
            }
        });
    }

    pub(super) fn edit(
        &mut self,
        ui: &mut Ui,
        r: &Response,
        views: &[View; 2],
        surfaces: &Surfaces,
        s: &mut SplinePairs,
        before: Option<&Drawing>,
    ) {
        self.sync(s);
        if !ui.is_enabled() || Popup::is_any_open(ui.ctx()) {
            return;
        }
        if !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                if let Some(stroke) = self.drawing.take() {
                    s.drawn[stroke.pair][stroke.side] = stroke.original;
                    self.remove_empty(s, stroke.pair);
                }
                self.finish();
                self.samples = false;
                return;
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) || r.secondary_clicked() {
                self.finish();
                return;
            }
            if crate::keymap::search::hovered(r) && Shortcut::PairDraw.take(ui.ctx()) {
                self.finish();
                self.samples = !self.samples;
            }
        }
        if self.samples {
            return;
        }
        let primary = PointerButton::Primary;
        let mods = ui.input(|i| i.modifiers);
        let drag = r.drag_started_by(primary);
        let pos = r.interact_pointer_pos().or_else(|| r.hover_pos());
        if (drag || r.clicked_by(primary))
            && let Some(start) = if drag {
                ui.input(|i| i.pointer.press_origin())
            } else {
                pos
            }
            && let Some(side) = views.iter().position(|v| v.rect.contains(start))
            && let Ok(surface) = &surfaces[side]
        {
            let view = &views[side];
            let existing = nearest(surface, view, start, side, s);
            if mods.command || mods.ctrl {
                if let Some((pair, i)) = existing {
                    self.finish();
                    let line = &mut s.drawn[pair][side];
                    line.points.remove(i);
                    if line.points.len() < 3 {
                        line.closed = false;
                    }
                    self.selected = Some(pair);
                    self.remove_empty(s, pair);
                }
            } else if let Some((pair, point)) = existing.filter(|_| !mods.alt) {
                self.selected = Some(pair);
                let line = &mut s.drawn[pair][side];
                if drag {
                    self.drag = Some(Drag::Control { side, pair, point });
                } else if mods.shift && (point == 0 || point + 1 == line.points.len()) {
                    self.drawing = Some(Draft {
                        side,
                        pair,
                        original: line.clone(),
                    });
                    if point == 0 && !line.closed {
                        line.points.reverse();
                    }
                    line.closed = false;
                } else if point == 0
                    && line.points.len() >= 3
                    && self
                        .drawing
                        .as_ref()
                        .is_some_and(|d| d.side == side && d.pair == pair)
                {
                    line.closed = true;
                    self.finish();
                } else {
                    self.requested = Some(pair);
                    self.finish();
                }
            } else if let Some(anchor) = hit(surface, view, start) {
                if mods.alt {
                    self.finish();
                }
                if !mods.alt
                    && self.drawing.is_none()
                    && let Some(paths) = before
                    && let Some((pair, point)) = span(surface, view, start, side, s, paths)
                    && s.drawn[pair][side].insert(point, anchor)
                {
                    self.selected = Some(pair);
                    self.drag = Some(Drag::Control { side, pair, point });
                } else if let Some(pair) = self.begin(s, side) {
                    s.drawn[pair][side].push(anchor);
                    if drag {
                        self.drag = Some(Drag::Sketch { side, last: start });
                    }
                }
            } else {
                self.finish();
            }
        }
        let stopped = r.drag_stopped_by(primary);
        if let Some(pos) = pos {
            match &mut self.drag {
                Some(Drag::Control { side, pair, point }) => {
                    if let Ok(surface) = &surfaces[*side]
                        && let Some(a) = hit(surface, &views[*side], pos)
                        && let Some(control) = s
                            .drawn
                            .get_mut(*pair)
                            .and_then(|row| row[*side].points.get_mut(*point))
                    {
                        *control = a;
                    }
                }
                Some(Drag::Sketch { side, last }) => {
                    if let Some(stroke) = &self.drawing
                        && let Ok(surface) = &surfaces[*side]
                    {
                        let view = &views[*side];
                        let line = &mut s.drawn[stroke.pair][*side];
                        let step = 14.;
                        let distance = last.distance(pos);
                        let dir = (pos - *last).normalized();
                        for _ in 0..(distance / step) as usize {
                            *last += dir * step;
                            let Some(a) = hit(surface, view, *last) else {
                                // End at the silhouette. Never bridge the gap
                                // to another surface when the pointer returns.
                                self.finish();
                                return;
                            };
                            line.push(a);
                        }
                        if stopped
                            && (line.points.len() < 2 || last.distance(pos) > 3.)
                            && let Some(a) = hit(surface, view, pos)
                        {
                            if line.points.len() > 2
                                && let Some(first) = surface.position(line.points[0])
                                && view.screen(first).distance(pos) < 9.
                            {
                                line.closed = true;
                            } else {
                                line.push(a);
                            }
                        }
                    }
                }
                None => {}
            }
        }
        if stopped || !ui.input(|i| i.pointer.primary_down()) {
            if matches!(self.drag, Some(Drag::Sketch { .. })) {
                self.finish();
            }
            self.drag = None;
        }
    }

    pub(super) fn overlay(
        &self,
        ui: &Ui,
        head: Rect,
        views: &[View; 2],
        surfaces: &Surfaces,
        s: &SplinePairs,
        drawing: &Drawing,
    ) {
        let pointer = ui.ctx().pointer_hover_pos();
        let hover = views.iter().enumerate().find_map(|(side, view)| {
            let pos = pointer.filter(|&p| view.rect.contains(p))?;
            nearest(surfaces[side].as_ref().ok()?, view, pos, side, s).map(|(i, _)| i)
        });
        for (side, view) in views.iter().enumerate() {
            let rect = view.rect;
            let p = ui.painter().with_clip_rect(rect);
            let active = self.drawing.as_ref().filter(|d| d.side == side);
            let title = if side == 0 { "Floating" } else { "Fixed" };
            let status = if self.samples {
                format!(
                    "{} samples",
                    drawing.pairs.as_ref().map_or(0, |p| p.points[side].len())
                )
            } else if let Some(stroke) = active {
                format!("Drawing {}", stroke.pair + 1)
            } else {
                let count = s
                    .drawn
                    .iter()
                    .filter(|row| !row[side].points.is_empty())
                    .count();
                format!("{count} spline{}", if count == 1 { "" } else { "s" })
            };
            let top = rect.left_top() + vec2(12., 12.);
            p.rect_filled(
                Rect::from_min_size(top, vec2(176., 24.)),
                4.,
                Color32::from_black_alpha(175),
            );
            p.text(
                top + vec2(8., 12.),
                Align2::LEFT_CENTER,
                format!("{title}   ·   {status}"),
                FontId::proportional(14.),
                TEXT,
            );
            let Ok(surface) = &surfaces[side] else {
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Connect a mesh with faces",
                    FontId::proportional(14.),
                    MUTED,
                );
                continue;
            };
            if self.samples {
                match &drawing.pairs {
                    Ok(points) => {
                        let samples = &points.points[side];
                        for (i, &a) in samples.iter().enumerate() {
                            let Some(world) = surface.position(a) else {
                                continue;
                            };
                            let pos = view.screen(world);
                            if !rect.contains(pos) || !visible(surface, view, world) {
                                continue;
                            }
                            let hot = pointer.is_some_and(|p| pos.distance(p) <= 8.);
                            p.circle(
                                pos,
                                if hot { 5. } else { 3. },
                                tint(i / s.samples as usize),
                                Stroke::new(1., Color32::BLACK),
                            );
                            if hot || samples.len() <= 24 {
                                marker(&p, pos, i + 1);
                            }
                        }
                    }
                    Err(_) => {
                        p.text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "Finish both sides · D to draw",
                            FontId::proportional(14.),
                            TEXT,
                        );
                    }
                }
                continue;
            }
            for (i, pair) in s.drawn.iter().enumerate() {
                let color = tint(i);
                let hot = hover.or(self.selected) == Some(i);
                let line = &drawing.paths[i][side];
                let mut run = Vec::new();
                let paint = |run: &mut Vec<Pos2>| {
                    if run.len() > 1 {
                        p.line(
                            run.clone(),
                            Stroke::new(
                                if hot { 4.5 } else { 3.5 },
                                Color32::from_black_alpha(185),
                            ),
                        );
                        p.line(
                            std::mem::take(run),
                            Stroke::new(if hot { 2.6 } else { 1.8 }, color),
                        );
                    }
                    run.clear();
                };
                for &world in line {
                    if visible(surface, view, world) {
                        run.push(view.screen(world));
                    } else {
                        paint(&mut run);
                    }
                }
                paint(&mut run);
                for (j, &anchor) in pair[side].points.iter().enumerate() {
                    let Some(world) = surface.position(anchor) else {
                        continue;
                    };
                    let pos = view.screen(world);
                    if !rect.contains(pos) || !visible(surface, view, world) {
                        continue;
                    }
                    let over = pointer.is_some_and(|p| pos.distance(p) < 9.);
                    let size = if over {
                        6.
                    } else if j == 0 {
                        5.
                    } else {
                        3.8
                    };
                    p.circle(
                        pos,
                        size,
                        if over { Color32::WHITE } else { color },
                        Stroke::new(1.5, Color32::BLACK),
                    );
                    if j == 0 {
                        p.circle_stroke(pos, size + 2., Stroke::new(1., color));
                        marker(&p, pos, i + 1);
                    }
                }
            }
            if let Some(pos) = pointer.filter(|&p| rect.contains(p))
                && let Some(a) = hit(surface, view, pos)
                && let Some(world) = surface.position(a)
            {
                let tint = active.map_or(MINT, |d| tint(d.pair));
                p.circle_stroke(view.screen(world), 5., Stroke::new(1., tint));
                if let Some(stroke) = active
                    && let Some(&last) = drawing.paths[stroke.pair][side].last()
                {
                    p.extend(Shape::dashed_line(
                        &[view.screen(last), pos],
                        Stroke::new(1.2, tint),
                        5.,
                        4.,
                    ));
                }
            }
        }
        if head.width() > 360. {
            right(
                ui.painter(),
                head.right_center() - vec2(12., 0.),
                if self.samples {
                    "D to draw splines   ·   F to frame"
                } else if self.drawing.is_some() {
                    "Enter or right-click to finish   ·   Esc to cancel"
                } else {
                    "Click or drag to draw   ·   D for samples   ·   F to frame"
                },
                13.,
                MUTED,
            );
        }
    }
}

fn marker(p: &Painter, pos: Pos2, index: usize) {
    let pos = pos + vec2(10., -9.);
    for (offset, color) in [(vec2(1., 1.), Color32::BLACK), (Vec2::ZERO, Color32::WHITE)] {
        p.text(
            pos + offset,
            Align2::LEFT_CENTER,
            index,
            FontId::proportional(13.),
            color,
        );
    }
}
