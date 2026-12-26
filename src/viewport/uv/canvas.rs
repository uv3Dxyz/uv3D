use super::*;
use crate::keymap::Action as Shortcut;

#[derive(Clone, Copy)]
struct Canvas {
    rect: Rect,
    origin: Pos2,
    scale: f32,
}

impl Canvas {
    fn new(rect: Rect, center: Vec2, zoom: f32) -> Self {
        let scale = (rect.size().min_elem() - 48.).max(40.) * zoom;
        Self {
            rect,
            scale,
            origin: rect.center() - vec2(center.x, -center.y) * scale,
        }
    }

    fn pos(self, uv: [f32; 2]) -> Pos2 {
        self.origin + vec2(uv[0], -uv[1]) * self.scale
    }
    fn uv(self, p: Pos2) -> Vec2 {
        let v = (p - self.origin) / self.scale;
        vec2(v.x, -v.y)
    }

    fn grid(self, p: &Painter, tiles: &[(u32, u32)]) {
        p.rect_filled(self.rect, 0., CANVAS);
        let unit = Rect::from_two_pos(self.pos([0., 0.]), self.pos([1., 1.]));
        let tile = unit.width() / 16.;
        let mut checks = eframe::egui::Mesh::default();
        for &(u, v) in tiles {
            let bounds = unit.translate(vec2(u as f32, -(v as f32)) * self.scale);
            if !bounds.intersects(self.rect) {
                continue;
            }
            if tile < 2. {
                checks.add_colored_rect(bounds, PANEL);
                continue;
            }
            for j in 0..16 {
                for i in 0..16 {
                    let r = Rect::from_min_size(
                        bounds.min + vec2(i as f32, j as f32) * tile,
                        Vec2::splat(tile),
                    );
                    if r.intersects(self.rect) {
                        checks.add_colored_rect(r, if (i + j) % 2 == 0 { PANEL } else { HEADER });
                    }
                }
            }
        }
        p.add(Shape::mesh(checks));
        let step = self.scale * (10_f32).powf((48. / self.scale).log10().ceil());
        for i in -1..=(self.rect.width() / step) as i32 {
            let x = self.rect.left()
                + (self.origin.x - self.rect.left()).rem_euclid(step)
                + i as f32 * step;
            p.vline(x, self.rect.y_range(), Stroke::new(1., LINE));
        }
        for j in -1..=(self.rect.height() / step) as i32 {
            let y = self.rect.top()
                + (self.origin.y - self.rect.top()).rem_euclid(step)
                + j as f32 * step;
            p.hline(self.rect.x_range(), y, Stroke::new(1., LINE));
        }
        for &(u, v) in tiles {
            let bounds = unit.translate(vec2(u as f32, -(v as f32)) * self.scale);
            p.rect_stroke(bounds, 0., Stroke::new(1., MUTED), StrokeKind::Inside);
            if self.scale > 48. {
                p.text(
                    bounds.left_top() + vec2(4., -4.),
                    Align2::LEFT_BOTTOM,
                    1001 + u + 10 * v,
                    FontId::monospace(11.),
                    LABEL,
                );
            }
        }
        for (pt, text) in [
            (unit.left_bottom(), "0"),
            (unit.right_bottom(), "1 U"),
            (unit.left_top(), "1 V"),
        ] {
            p.text(
                pt - vec2(4., -3.),
                Align2::RIGHT_TOP,
                text,
                FontId::monospace(11.),
                LABEL,
            );
        }
    }
}

fn inside(p: Pos2, face: &[u32], pos: &[Pos2]) -> bool {
    let mut a = pos[*face.last().unwrap() as usize];
    let mut hit = false;
    for &i in face {
        let b = pos[i as usize];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            hit = !hit;
        }
        a = b;
    }
    hit
}

impl Editor {
    fn hit(&self, p: Pos2, pos: &[Pos2]) -> Option<usize> {
        if self.mode == Mode::Vertex {
            return pos
                .iter()
                .enumerate()
                .map(|(i, q)| (i, q.distance_sq(p)))
                .filter(|&(_, d)| d < 81.)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|v| v.0);
        }
        let i = self
            .atlas
            .faces
            .iter()
            .rposition(|face| inside(p, face, pos))?;
        Some(if self.mode == Mode::Face {
            i
        } else {
            self.atlas.faces[i][0] as usize
        })
    }

    fn select_box(&mut self, rect: Rect, add: bool, pos: &[Pos2]) {
        if !add {
            self.all(false);
        }
        match self.mode {
            Mode::Face => {
                for (i, f) in self.atlas.faces.iter().enumerate() {
                    let center = f
                        .iter()
                        .fold(Vec2::ZERO, |s, &j| s + pos[j as usize].to_vec2())
                        / f.len() as f32;
                    self.faces[i] |= rect.contains(center.to_pos2());
                }
                self.faces_to_points();
            }
            Mode::Vertex | Mode::Island => {
                for (yes, p) in self.selected.iter_mut().zip(pos) {
                    *yes |= rect.contains(*p);
                }
                if self.mode == Mode::Island {
                    for (i, &root) in self.islands.iter().enumerate() {
                        self.selected[root] |= self.selected[i];
                    }
                    for (i, &root) in self.islands.iter().enumerate() {
                        self.selected[i] = self.selected[root];
                    }
                }
            }
        }
        self.checker = None;
    }

    pub(super) fn canvas(&mut self, ui: &mut Ui, area: Rect, s: &mut Uv) {
        let rect = Rect::from_min_max(area.min, area.max - vec2(0., 26.));
        let r = ui.interact(rect, Id::unique("uv-canvas"), Sense::click_and_drag());
        let shift = ui.input(|i| i.modifiers.shift);
        let pointer = r.interact_pointer_pos().or_else(|| r.hover_pos());
        if crate::keymap::search::hovered(&r)
            && self.drag.is_none()
            && !ui.ctx().egui_wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
        {
            let ctx = ui.ctx();
            if Shortcut::UvSelect.take(ctx) {
                self.all(true);
            }
            if Shortcut::UvClear.take(ctx) {
                self.all(false);
            }
            if Shortcut::UvFrame.take(ctx) {
                self.fit(true);
            }
            if Shortcut::UvHome.take(ctx) {
                self.fit(false);
            }
            if Shortcut::UvMove.take(ctx) {
                self.tool = Tool::Move;
            }
            if Shortcut::UvRotate.take(ctx) {
                self.tool = Tool::Rotate;
            }
            if Shortcut::UvScale.take(ctx) {
                self.tool = Tool::Scale;
            }
            ui.input(|i| {
                if let Some(p) = pointer
                    && i.smooth_scroll_delta.y != 0.
                {
                    let at = Canvas::new(rect, self.center, self.zoom).uv(p);
                    self.zoom =
                        (self.zoom * (i.smooth_scroll_delta.y * 0.003).exp()).clamp(0.00001, 1e4);
                    self.center += at - Canvas::new(rect, self.center, self.zoom).uv(p);
                }
            });
        }
        if r.dragged_by(PointerButton::Middle) || r.dragged_by(PointerButton::Secondary) {
            let d = r.drag_delta();
            self.center -= vec2(d.x, -d.y) / Canvas::new(rect, self.center, self.zoom).scale;
        }
        let map = Canvas::new(rect, self.center, self.zoom);
        let mut positions: Vec<_> = self.points().iter().map(|&p| map.pos(p)).collect();
        if r.clicked()
            && let Some(p) = pointer
        {
            self.pick(self.hit(p, &positions), shift, false);
        }
        if r.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
        {
            let hit = self.hit(start, &positions);
            let transforming = self.tool != Tool::Move && self.selected.contains(&true) && !shift;
            if hit.is_some() && !transforming {
                self.pick(hit, shift, true);
            }
            self.drag = Some(
                if (transforming || hit.is_some())
                    && let Some(pivot) = self.pivot()
                {
                    Drag::Transform {
                        start,
                        pivot,
                        points: self.atlas.points.clone(),
                    }
                } else {
                    Drag::Box(start)
                },
            );
        }
        let primary =
            r.dragged_by(PointerButton::Primary) || r.drag_stopped_by(PointerButton::Primary);
        if self.drag.is_some() && (modal_cancelled(ui.ctx()) || !primary) {
            self.drag = None;
            self.checker = None;
            ui.ctx().request_repaint();
        }
        if let Some(Drag::Transform {
            start,
            pivot,
            points,
        }) = &mut self.drag
            && let Some(p) = pointer
        {
            let a = map.uv(*start) - *pivot;
            let b = map.uv(p) - *pivot;
            let scale = if a.length() * map.scale > 5. {
                b.length() / a.length()
            } else {
                ((p.x - start.x) * 0.01).exp()
            };
            let mut angle = if a.length() * map.scale > 5. {
                a.rot90().dot(b).atan2(a.dot(b))
            } else {
                (p.x - start.x) * 0.01
            };
            let mut delta = b - a;
            if ui.input(|i| i.modifiers.ctrl) {
                let step = 15_f32.to_radians();
                angle = (angle / step).round() * step;
                delta = (delta * 100.).round() / 100.;
            }
            let (sin, cos) = angle.sin_cos();
            for (i, (&v, &yes)) in self.atlas.points.iter().zip(&self.selected).enumerate() {
                if !yes {
                    continue;
                }
                let local = Vec2::from(v) - *pivot;
                let q = *pivot
                    + match self.tool {
                        Tool::Move => local + delta,
                        Tool::Rotate => cos * local + sin * local.rot90(),
                        Tool::Scale => local * scale.clamp(1e-5, 1e5),
                    };
                if q.is_finite() {
                    points[i] = q.into();
                    positions[i] = map.pos(points[i]);
                }
            }
            self.checker = None;
        }
        if r.drag_stopped_by(PointerButton::Primary)
            && let Some(drag) = self.drag.take()
        {
            match drag {
                Drag::Box(start) => {
                    if let Some(p) = pointer {
                        self.select_box(Rect::from_two_pos(start, p), shift, &positions);
                    }
                }
                Drag::Transform { points, .. } => {
                    let mut a = self.atlas.clone();
                    Arc::make_mut(&mut a).points = points;
                    s.edits = Some(a);
                }
            }
            ui.ctx().request_repaint();
        }
        let painter = ui.painter().with_clip_rect(rect);
        map.grid(&painter, &self.tiles);
        self.wire(&painter, &positions);
        if let Some(Drag::Box(start)) = self.drag
            && let Some(p) = pointer
        {
            let selection = Rect::from_two_pos(start, p);
            painter.rect_filled(selection, 0., PURPLE.gamma_multiply(0.2));
            painter.rect_stroke(selection, 0., Stroke::new(1., PURPLE), StrokeKind::Inside);
        }
        let footer = Rect::from_min_max(rect.left_bottom(), area.max);
        let p = ui.painter().with_clip_rect(footer);
        p.rect_filled(footer, 0., BAR);
        let count = self.selected.iter().filter(|&&b| b).count();
        let text = format!("{count} / {} UVs", self.selected.len());
        label(&p, footer.left_center() + vec2(10., 0.), text, 12., LABEL);
        if let Some(pos) = pointer
            && footer.width() > 265.
        {
            let v = map.uv(pos);
            right(
                &p,
                footer.right_center() - vec2(10., 0.),
                format!("U {:.3}   V {:.3}", v.x, v.y),
                12.,
                MUTED,
            );
        }
    }

    // Batch the wireframe into one mesh instead of allocating an egui
    // shape for each of the tens of thousands of edges on a character.
    fn wire(&self, p: &Painter, pos: &[Pos2]) {
        let mut mesh = eframe::egui::Mesh::default();
        let clip = p.clip_rect().expand(4.);
        for &Wire {
            points: [i, j],
            faces: [left, right],
        } in &self.edges
        {
            let (a, b) = (pos[i], pos[j]);
            let active = if self.mode == Mode::Face {
                self.faces[left] || self.faces[right]
            } else {
                self.selected[i] && self.selected[j]
            };
            if !clip.intersects(Rect::from_two_pos(a, b)) || a == b {
                continue;
            }
            let border = left == right;
            let offset = (b - a).normalized().rot90()
                * if active {
                    1.
                } else if border {
                    0.7
                } else {
                    0.45
                };
            let start = mesh.vertices.len() as u32;
            for pt in [a - offset, a + offset, b + offset, b - offset] {
                mesh.colored_vertex(
                    pt,
                    if active {
                        Color32::from_rgb(255, 176, 77)
                    } else if border {
                        MINT
                    } else {
                        BLUE.gamma_multiply(0.82)
                    },
                );
            }
            mesh.add_triangle(start, start + 1, start + 2);
            mesh.add_triangle(start, start + 2, start + 3);
        }
        if self.mode == Mode::Vertex {
            for (&q, &on) in pos.iter().zip(&self.selected) {
                if clip.contains(q) {
                    let size = if on { 6. } else { 3.5 };
                    mesh.add_colored_rect(
                        Rect::from_center_size(q, Vec2::splat(size)),
                        if on { Color32::GOLD } else { TEXT },
                    );
                }
            }
        }
        p.add(Shape::mesh(mesh));
    }
}
