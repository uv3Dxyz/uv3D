use super::*;

pub(crate) fn request_panel(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("open timeline"), true));
}

pub(super) fn take_panel(ctx: &Context) -> bool {
    ctx.data_mut(|d| {
        d.remove_temp::<bool>(Id::unique("open timeline"))
            .unwrap_or_default()
    })
}

pub(super) fn key_shortcut(ctx: &Context) -> Option<bool> {
    if ctx.egui_wants_keyboard_input() || Popup::is_any_open(ctx) {
        return None;
    }
    ctx.input_mut(|i| {
        for mods in [Modifiers::NONE, Modifiers::ALT] {
            if pressed_once(i, Key::I, mods) {
                i.consume_key(mods, Key::I);
                return Some(mods.alt);
            }
        }
        None
    })
}

pub(super) fn diamond(p: &Painter, at: Pos2, r: f32, fill: Color32, border: Color32) {
    let x = vec2(r, 0.);
    let y = vec2(0., r);
    p.add(Shape::convex_polygon(
        vec![at - x, at - y, at + x, at + y],
        fill,
        Stroke::new(1.2, border),
    ));
}

#[derive(Default)]
pub(crate) struct Buttons {
    pub group: String,
    states: Vec<(String, Color32)>,
    pub action: Option<(String, bool)>,
}
impl Buttons {
    pub(crate) fn new(node: &Node, frame: i32) -> Self {
        let states = node
            .keyable()
            .into_iter()
            .map(|c| {
                let color = match node.tracks.iter().find(|t| t.path == c.path) {
                    None => MUTED,
                    Some(t) if t.index(frame).is_err() => MINT,
                    Some(t) if t.sample(frame) == c.value => GOLD,
                    _ => Color32::from_rgb(255, 144, 72),
                };
                (c.path, color)
            })
            .collect();
        Self {
            states,
            ..Default::default()
        }
    }

    pub(crate) fn field(&mut self, ui: &mut Ui, title: &str, rect: Rect) {
        if self.states.is_empty() {
            return;
        }
        let path = if self.group.is_empty() {
            title.to_owned()
        } else {
            format!("{} {title}", self.group)
        };
        let Some(&(_, state)) = self.states.iter().find(|(p, _)| p == &path) else {
            return;
        };
        let at = rect.left_center() - vec2(13., 0.);
        let resp = hit(
            ui,
            Rect::from_center_size(at, vec2(19., 19.)),
            ("key", &path),
        );
        let color = if resp.hovered() { TEXT } else { state };
        diamond(
            ui.painter(),
            at,
            5.,
            if state == MUTED {
                Color32::TRANSPARENT
            } else {
                color
            },
            color,
        );
        let mut row = rect;
        row.set_left(ui.max_rect().left());
        let action = if resp.clicked() {
            Some(state == GOLD)
        } else if ui.is_enabled()
            && ui.rect_contains_pointer(row)
            && !ui.input(|i| i.pointer.any_down())
        {
            key_shortcut(ui.ctx())
        } else {
            None
        };
        if let Some(remove) = action {
            self.action = Some((path, remove));
            ui.data_mut(|d| d.insert_temp(Id::unique("timeline stop"), true));
        }
        resp.on_hover_text(if state == GOLD {
            "Delete keyframe  Alt+I"
        } else {
            "Insert or update keyframe  I"
        });
    }
}

pub(crate) fn node_controls(ui: &mut Ui, graph: &mut Graph) {
    crate::properties::section(ui, "Playback", |ui| {
        let mut t = graph.timeline;
        for (name, value, range) in [
            ("Frame", &mut t.frame, MIN..=MAX),
            ("Start", &mut t.start, MIN..=graph.timeline.end),
            ("End", &mut t.end, graph.timeline.start..=MAX),
        ] {
            let r = crate::properties::property(ui, name);
            ui.place(r, DragValue::new(value).range(range));
        }
        let r = crate::properties::property(ui, "FPS");
        ui.place(r, DragValue::new(&mut t.fps).range(1..=240));
        ui.horizontal(|ui| {
            ui.add_space(12.);
            ui.checkbox(&mut t.looping, "Loop");
            ui.checkbox(&mut t.auto_key, "Auto Key");
        });
        let frame = graph.timeline.frame;
        graph.timeline = t;
        if t.frame != frame {
            graph.seek(t.frame);
            ui.data_mut(|d| d.insert_temp(Id::unique("timeline stop"), true));
        }
        ui.horizontal(|ui| {
            ui.add_space(12.);
            if ui.button("Play / Pause").clicked() {
                ui.data_mut(|d| d.insert_temp(Id::unique("timeline node play"), true));
            }
            if ui.button("Open timeline").clicked() {
                request_panel(ui.ctx())
            }
            ui.weak(format!("{:.2} s", t.seconds()));
        });
    });
}
