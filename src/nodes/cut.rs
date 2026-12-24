use super::*;
use std::collections::HashSet;

/// Keep the graph untouched during the gesture. Each frame only tests new
/// segments, including intermediate pointer samples on fast strokes.
pub(crate) struct WireCut<T = Connection> {
    path: Vec<Pos2>,
    checked: usize,
    hits: HashSet<T>,
    cancelled: bool,
}

impl NodeEditor {
    pub fn cut_hint(&self) -> Option<String> {
        if !self.cut.active() || self.cut.cancelled {
            return None;
        }
        let count = self.cut.hits.len();
        let unit = if count == 1 { "wire" } else { "wires" };
        Some(format!(
            "Cut {count} {unit}     •     Release right button  Confirm     •     Esc  Cancel"
        ))
    }
}

impl<T> Default for WireCut<T> {
    fn default() -> Self {
        Self {
            path: vec![],
            checked: 0,
            hits: HashSet::new(),
            cancelled: false,
        }
    }
}

impl<T: Eq + std::hash::Hash + Copy> WireCut<T> {
    pub fn active(&self) -> bool {
        !self.path.is_empty()
    }

    pub fn update(&mut self, ui: &Ui, body: Rect, enabled: bool) {
        if !enabled {
            *self = Self::default();
            return;
        }
        let starting = !self.active();
        ui.input(|i| {
            for event in &i.events {
                match *event {
                    Event::PointerButton {
                        button: PointerButton::Secondary,
                        pressed: true,
                        modifiers,
                        pos,
                    } if modifiers.ctrl && body.contains(pos) && !self.active() => {
                        self.path.push(pos);
                    }
                    Event::PointerMoved(pos)
                    | Event::PointerButton {
                        button: PointerButton::Secondary,
                        pressed: false,
                        pos,
                        ..
                    } if self.active() => {
                        // Ignore click jitter before the stroke begins.
                        if self.path.last() != Some(&pos)
                            && (self.path.len() > 1 || self.path[0].distance_sq(pos) >= 9.)
                        {
                            self.path.push(pos);
                        }
                        if matches!(event, Event::PointerButton { .. }) {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if self.active() {
                // Keep ownership until release, even after Esc, so the rest
                // of a cancelled drag cannot pan the canvas or open search.
                self.cancelled |=
                    i.key_pressed(Key::Escape) || i.events.contains(&Event::WindowFocused(false));
            }
        });
        if starting && self.active() && ui.ctx().layer_id_at(self.path[0]) != Some(ui.layer_id()) {
            *self = Self::default();
        }
    }

    pub fn preview(
        &mut self,
        link: T,
        curve: &mut CubicBezierShape,
        visible: impl Fn(Pos2) -> bool,
    ) {
        if self.cancelled || !self.active() {
            return;
        }
        let samples = &self.path[self.checked..];
        let mut hit = self.hits.contains(&link);
        if !hit
            && samples.len() >= 2
            && Rect::from_points(&curve.points).intersects(Rect::from_points(samples))
        {
            let mut last = curve.points[0];
            curve.for_each_flattened_with_t(0.25, &mut |point, _| {
                if !hit
                    && samples
                        .windows(2)
                        .any(|s| intersection(last, point, s[0], s[1]).is_some_and(&visible))
                {
                    hit = true;
                    self.hits.insert(link);
                }
                last = point;
            });
        }
        if hit {
            curve.stroke = Stroke::new(
                curve.stroke.width.max(2.5),
                Color32::from_rgb(255, 103, 113),
            )
            .into();
        }
    }

    pub fn finish_frame(&mut self, p: &Painter, disconnect: impl FnOnce(&mut Vec<T>)) {
        if !self.active() {
            return;
        }
        let ctx = p.ctx();
        if !ctx.input(|i| i.pointer.secondary_down()) {
            if !self.cancelled
                && !self.hits.is_empty()
                && ctx.input(|i| i.pointer.button_released(PointerButton::Secondary))
            {
                disconnect(&mut self.hits.drain().collect());
            }
            *self = Self::default();
            ctx.request_repaint();
        } else if !self.cancelled {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            self.checked = self.path.len() - 1;
            if self.path.len() >= 2 {
                p.add(Shape::line(
                    self.path.clone(),
                    Stroke::new(4., Color32::from_black_alpha(185)),
                ));
                p.add(Shape::line(self.path.clone(), Stroke::new(1.6, TEXT)));
            }
        }
    }
}

// Include segment endpoints so a crossing exactly at a sample isn't lost.
// Parallel segments (including a drag along a wire) don't cross.
fn intersection(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> Option<Pos2> {
    let ab = b - a;
    let cd = d - c;
    let det = ab.rot90().dot(cd);
    if det == 0. {
        return None;
    }
    let t = (c - a).rot90().dot(cd) / det;
    let u = (c - a).rot90().dot(ab) / det;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| a + t * ab)
}
