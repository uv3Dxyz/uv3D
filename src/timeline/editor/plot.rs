use super::*;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    x: [f64; 2],
    y: [f64; 2],
}

impl Bounds {
    pub(super) fn fit(g: &Graph, rows: &[ChannelRow], visible: &HashSet<ChannelId>) -> Self {
        let mut x = [f64::INFINITY, f64::NEG_INFINITY];
        let mut y = x;
        for row in rows.iter().filter(|r| visible.contains(&r.id)) {
            let Some(t) = row.id.track(g) else { continue };
            let c = row.id.component;
            for (i, key) in t.keys.iter().enumerate() {
                let [frame, value] = key.point(c);
                x = [x[0].min(frame), x[1].max(frame)];
                y = [y[0].min(value), y[1].max(value)];
                if key.interpolation == Interpolation::Bezier && i + 1 < t.keys.len() {
                    for [_, v] in &t.segment(i, c).points[1..3] {
                        y = [y[0].min(*v), y[1].max(*v)];
                    }
                }
            }
        }
        let t = g.timeline;
        if x[0] > x[1] {
            x = [t.start as f64, t.end as f64];
            y = [0., 1.];
        }
        if x[0] == x[1] {
            x = [x[0].min(t.start as f64), x[1].max(t.end as f64)];
        }
        let dx = (x[1] - x[0]).max(1.) * 0.065;
        let dy = if y[1] > y[0] {
            (y[1] - y[0]) * 0.16
        } else {
            (y[0].abs() * 0.25).max(1.)
        };
        Self {
            x: [x[0] - dx, x[1] + dx],
            y: [y[0] - dy, y[1] + dy],
        }
    }

    pub(super) fn navigate(&mut self, ui: &Ui, rect: Rect, r: &Response) {
        if r.dragged_by(PointerButton::Middle) {
            let delta = r.drag_delta();
            let x = (self.x[1] - self.x[0]) * f64::from(delta.x / rect.width());
            let y = (self.y[1] - self.y[0]) * f64::from(delta.y / rect.height());
            self.x = self.x.map(|v| v - x);
            self.y = self.y.map(|v| v + y);
        }
        if r.hovered()
            && let Some(pos) = ui.input(|i| i.pointer.hover_pos())
        {
            let (scroll, mods) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers));
            if scroll == Vec2::ZERO {
                return;
            }
            let zoom = (-f64::from(scroll.y + scroll.x) * 0.0045)
                .exp()
                .clamp(0.2, 5.);
            let [x, y] = Plot {
                rect,
                bounds: *self,
            }
            .point(pos);
            let scale = |bounds: [f64; 2], pivot: f64, min: f64, max: f64| {
                let span = bounds[1] - bounds[0];
                if span <= 0. {
                    return bounds;
                }
                let amount = (span * zoom).clamp(min.max(pivot.abs() * 1e-12), max) / span;
                bounds.map(|v| pivot + (v - pivot) * amount)
            };
            if !mods.alt {
                self.x = scale(self.x, x, 1., 4_000_000.);
            }
            if !mods.shift {
                self.y = scale(self.y, y, 1e-9, 1e40);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plot {
    pub rect: Rect,
    pub bounds: Bounds,
}

fn step(span: f64, size: f32, spacing: f32) -> f64 {
    let desired = span * f64::from(spacing / size);
    let base = 10f64.powf(desired.log10().floor());
    [1., 2., 5., 10.]
        .into_iter()
        .map(|n| n * base)
        .find(|s| *s >= desired)
        .unwrap_or(1.)
}

fn unit(v: f64, step: f64) -> String {
    if v.abs() < step * 1e-5 {
        return "0".into();
    }
    if v.abs() >= 1e6 || step < 0.0001 {
        return format!("{v:.2e}");
    }
    let digits = (-step.log10().floor()).clamp(0., 5.) as usize;
    format!("{v:.digits$}")
}

impl Plot {
    fn pos(self, [x, y]: Point) -> Pos2 {
        let [l, r] = self.bounds.x;
        let [b, t] = self.bounds.y;
        let u = ((x - l) / (r - l)).clamp(-1000., 1000.) as f32;
        let v = ((t - y) / (t - b)).clamp(-1000., 1000.) as f32;
        self.rect.min + self.rect.size() * vec2(u, v)
    }
    pub(super) fn point(self, pos: Pos2) -> Point {
        let [l, r] = self.bounds.x;
        let [b, t] = self.bounds.y;
        let f = (pos - self.rect.min) / self.rect.size();
        [l + (r - l) * f.x as f64, t - (t - b) * f.y as f64]
    }

    fn handles(self, t: &Track, c: usize, mut visit: impl FnMut(usize, usize, Pos2, Pos2)) {
        for i in 0..t.keys.len() - 1 {
            if !matches!(
                t.keys[i].interpolation,
                Interpolation::Bezier | Interpolation::Smooth
            ) {
                continue;
            }
            let [a, r, l, b] = t.segment(i, c).points.map(|v| self.pos(v));
            visit(i, 1, a, r);
            visit(i + 1, 0, b, l);
        }
    }

    pub(super) fn hit(
        self,
        app: &Studio,
        view: &View,
        rows: &[ChannelRow],
        pos: Pos2,
    ) -> Option<Hit> {
        if !self.rect.contains(pos) {
            return None;
        }
        let mut closest = 9.;
        let mut hit = None;
        for row in rows.iter().filter(|r| view.visible.contains(&r.id)) {
            let id = &row.id;
            let Some(t) = id.track(&app.graph) else {
                continue;
            };
            let active = view.active.as_ref() == Some(id);
            let mut check = |at: Pos2, index, side: Option<usize>| {
                let d = pos.distance(at) + if active { 0. } else { 1.5 };
                if d < closest {
                    closest = d;
                    hit = Some(Hit {
                        id: id.clone(),
                        index,
                        side,
                        at,
                    });
                }
            };
            for (i, k) in t.keys.iter().enumerate() {
                check(self.pos(k.point(id.component)), i, None);
            }
            if active {
                self.handles(t, id.component, |i, s, _, at| check(at, i, Some(s)));
            }
        }
        hit
    }

    fn grid(self, p: &Painter, t: Timeline, ruler: Rect) {
        let rect = self.rect;
        let [left, right] = self.bounds.x;
        let [bottom, top] = self.bounds.y;
        p.rect_filled(rect, 0, CANVAS);
        p.rect_filled(ruler, 0, HEADER);
        let x = |frame| self.pos([frame, 0.]).x;
        let mut range = rect;
        range.set_left(x(t.start as f64).max(rect.left()));
        range.set_right(x(t.end as f64).min(rect.right()));
        if range.is_positive() {
            p.rect_filled(range, 0, Color32::from_white_alpha(6));
        }
        let dx = step(right - left, rect.width(), 68.).max(1.);
        let dy = step(top - bottom, rect.height(), 42.);
        let minor = if dx >= 5. { dx / 5. } else { dx };
        let count = ((right - left) / minor).ceil() as usize;
        for i in 0..=count.min(1500) {
            let f = ((left / minor).ceil() + i as f64) * minor;
            let major = (f / dx - (f / dx).round()).abs() < 1e-6;
            p.vline(
                x(f),
                rect.y_range(),
                Stroke::new(1., Color32::from_white_alpha(if major { 20 } else { 7 })),
            );
            if major && (x(f) - x(t.frame as f64)).abs() > 30. {
                p.text(
                    pos2(x(f), ruler.center().y),
                    Align2::CENTER_CENTER,
                    format!("{f:.0}"),
                    FontId::proportional(12.),
                    LABEL,
                );
            }
        }
        let count = ((top - bottom) / dy).ceil() as usize;
        for j in 0..=count.min(500) {
            let v = ((bottom / dy).ceil() + j as f64) * dy;
            let y = self.pos([0., v]).y;
            if y < rect.top() || y > rect.bottom() {
                continue;
            }
            p.hline(
                rect.x_range(),
                y,
                Stroke::new(
                    1.,
                    if v.abs() < dy * 1e-5 {
                        LINE
                    } else {
                        Color32::from_white_alpha(18)
                    },
                ),
            );
            if y >= rect.top() + 9. && y <= rect.bottom() - 8. {
                label(p, pos2(rect.left() + 7., y - 7.), unit(v, dy), 11.5, MUTED);
            }
        }
        for f in [t.start, t.end] {
            p.vline(
                x(f as f64),
                rect.y_range(),
                Stroke::new(1., BLUE.gamma_multiply(0.4)),
            );
        }
        p.hline(ruler.x_range(), ruler.bottom(), Stroke::new(1., BORDER));
    }

    fn curve(self, p: &Painter, row: &ChannelRow, t: &Track, active: bool) {
        let c = row.id.component;
        let stroke = Stroke::new(
            if active { 2.25 } else { 1.65 },
            if active {
                row.tint
            } else {
                row.tint.gamma_multiply(0.79)
            },
        );
        let [left, right] = self.bounds.x;
        let first = t.keys[0].point(c);
        let last = t.keys.last().unwrap().point(c);
        let faint = Stroke::new(1.3, stroke.color.gamma_multiply(0.65));
        if first[0] > left {
            p.line_segment([self.pos([left, first[1]]), self.pos(first)], faint);
        }
        if last[0] < right {
            p.line_segment([self.pos(last), self.pos([right, last[1]])], faint);
        }
        let mut points = vec![];
        for (i, pair) in t.keys.windows(2).enumerate() {
            let a = pair[0].point(c);
            let b = pair[1].point(c);
            if b[0] < left || a[0] > right {
                continue;
            }
            let start = a[0].max(left);
            let end = b[0].min(right);
            let seg = t.segment(i, c);
            let value = |x| {
                seg.value(x)
                    .clamp(*row.range.start() as f64, *row.range.end() as f64)
            };
            if points.is_empty() {
                points.push(self.pos([start, value(start)]));
            }
            match pair[0].interpolation {
                Interpolation::Constant => {
                    points.push(self.pos([end, a[1]]));
                    if end == b[0] {
                        points.push(self.pos(b));
                    }
                }
                Interpolation::Linear => points.push(self.pos([end, value(end)])),
                _ => {
                    // Only tessellate the visible interval, at screen resolution.
                    let n = (((end - start) / (right - left)) * self.rect.width() as f64)
                        .ceil()
                        .max(2.) as usize;
                    for k in 1..=n {
                        let x = start + (end - start) * k as f64 / n as f64;
                        points.push(self.pos([x, value(x)]));
                    }
                }
            }
        }
        if points.len() > 1 {
            p.line(points, stroke);
        }
    }

    pub(super) fn paint(self, ui: &Ui, app: &Studio, view: &View, rows: &[ChannelRow]) {
        let mut ruler = self.rect;
        ruler.set_bottom(ruler.top());
        ruler.min.y -= RULER;
        let panel = ui.painter_at(self.rect.union(ruler));
        let p = ui.painter_at(self.rect);
        let t = app.graph.timeline;
        self.grid(&panel, t, ruler);
        let x = self.pos([t.frame as f64, 0.]).x;
        panel.vline(x, self.rect.y_range(), Stroke::new(1.6, BLUE));
        let at = pos2(x, ruler.center().y);
        let w = (t.frame.to_string().len() as f32 * 8. + 12.).max(28.);
        panel.rect_filled(Rect::from_center_size(at, vec2(w, 21.)), 4, BLUE);
        panel.text(
            at,
            Align2::CENTER_CENTER,
            t.frame.to_string(),
            FontId::proportional(13.),
            CANVAS,
        );
        let hover = ui
            .input(|i| i.pointer.hover_pos())
            .and_then(|pos| self.hit(app, view, rows, pos));
        for active in [false, true] {
            for row in rows.iter().filter(|r| {
                view.visible.contains(&r.id) && (view.active.as_ref() == Some(&r.id)) == active
            }) {
                let id = &row.id;
                let Some(t) = id.track(&app.graph) else {
                    continue;
                };
                self.curve(&p, row, t, active);
                let selected = |i: usize| {
                    app.playback
                        .selection
                        .contains(id.node, Some(&id.path), t.keys[i].frame)
                };
                let hot = |i, side| {
                    hover
                        .as_ref()
                        .is_some_and(|h| h.id == *id && h.index == i && h.side == side)
                };
                if active {
                    self.handles(t, id.component, |i, side, center, at| {
                        let lit = hot(i, Some(side));
                        let color = if lit {
                            TEXT
                        } else if selected(i) {
                            GOLD
                        } else {
                            MUTED
                        };
                        p.line_segment(
                            [center, at],
                            Stroke::new(
                                1.2,
                                color.gamma_multiply(if selected(i) { 0.98 } else { 0.65 }),
                            ),
                        );
                        p.circle(
                            at,
                            if lit {
                                5.
                            } else if selected(i) {
                                4.3
                            } else {
                                3.4
                            },
                            if selected(i)
                                && view
                                    .handle
                                    .as_ref()
                                    .is_some_and(|(m, s)| m.frame == t.keys[i].frame && *s == side)
                            {
                                GOLD
                            } else {
                                CANVAS
                            },
                            Stroke::new(1.5, color),
                        );
                    });
                }
                for (i, key) in t.keys.iter().enumerate() {
                    let at = self.pos(key.point(id.component));
                    if !self.rect.expand(9.).contains(at) {
                        continue;
                    }
                    let color = if hot(i, None) {
                        TEXT
                    } else if selected(i) {
                        GOLD
                    } else if active {
                        row.tint
                    } else {
                        row.tint.gamma_multiply(0.94)
                    };
                    buttons::diamond(
                        &p,
                        at,
                        if selected(i) {
                            6.7
                        } else if active {
                            5.3
                        } else {
                            4.3
                        },
                        color,
                        BORDER,
                    );
                }
            }
        }
        if let Some(hit) = hover {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            let [frame, value] = self.point(hit.at);
            let what = if hit.side.is_some() { "Handle" } else { "Key" };
            let pos = pos2(
                (hit.at.x + 12.).min(self.rect.right() - 144.),
                (hit.at.y - 28.).max(self.rect.top() + 2.),
            );
            p.rect_filled(Rect::from_min_size(pos, vec2(144., 23.)), 4, BORDER);
            label(
                &p,
                pos + vec2(7., 11.),
                format!("{what}   {frame:.2}   {value:.3}"),
                12.,
                TEXT,
            );
        }
    }
}
