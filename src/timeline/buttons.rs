use super::*;
use crate::keymap::Action as Shortcut;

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
    if Shortcut::InsertKey.take(ctx) {
        Some(false)
    } else if Shortcut::RemoveKey.take(ctx) {
        Some(true)
    } else {
        None
    }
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

struct FieldState {
    linkable: bool,
    label: String,
    key: String,
    color: Color32,
    source: Option<uv3d::parameters::ParameterRef>,
    driver: Option<(bool, Option<String>)>,
}

#[derive(Default)]
pub(crate) struct Buttons {
    pub group: String,
    node: NodeId,
    states: Vec<FieldState>,
    destination: Option<String>,
    pub action: Option<(String, bool)>,
}
impl Buttons {
    pub(crate) fn new(node: &Node, graph: &Graph) -> Self {
        let clock = graph.timeline;
        let frame = graph.key_frame(node.id);
        let separate = !node.is_merge() && clock.editing_id() != clock.active_id();
        let states = node
            .keyable()
            .into_iter()
            .map(|c| {
                let color = match node.editor_tracks(clock).iter().find(|t| t.path == c.path) {
                    None => MUTED,
                    Some(t) if t.index(frame).is_err() => MINT,
                    // A preview from another timeline can differ even when
                    // the user has made no manual change to the property.
                    Some(t) if separate || t.sample(frame) == c.value => GOLD,
                    _ => Color32::from_rgb(255, 144, 72),
                };
                FieldState {
                    linkable: c.linkable,
                    source: node
                        .bindings
                        .get(&c.path)
                        .and_then(|b| b.input.source().cloned()),
                    driver: node
                        .bindings
                        .get(&c.path)
                        .and_then(|b| b.input.driver())
                        .map(|d| {
                            let error = graph.parameter_cache.driver_error(
                                &uv3d::parameters::ParameterRef::new(node.id, &c.path),
                            );
                            (d.muted, error.map(str::to_owned))
                        }),
                    label: c.label,
                    key: c.path,
                    color,
                }
            })
            .collect();
        Self {
            node: node.id,
            states,
            destination: if node.is_merge() {
                Some(node.name.clone())
            } else {
                clock.editing_id().and_then(|id| graph.get(id)).map(|n| {
                    if !(MIN..=MAX).contains(&frame) {
                        format!("{} · outside the keyable frame range", n.name)
                    } else if frame != clock.frame {
                        format!("{} · source frame {frame}", n.name)
                    } else {
                        n.name.clone()
                    }
                })
            },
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
        let Some(field) = self.states.iter().find(|f| f.label == path) else {
            return;
        };
        let state = field.color;
        let at = rect.left_center() - vec2(13., 0.);
        let resp = hit(
            ui,
            Rect::from_center_size(at, vec2(19., 19.)),
            ("key", &path),
        );
        if (field.linkable && resp.secondary_clicked())
            || (field.driver.is_some() && resp.clicked())
        {
            crate::driver_editor::request(ui.ctx(), self.node, &field.key);
        }
        if let Some((muted, error)) = &field.driver {
            let tint = if resp.hovered() {
                TEXT
            } else if *muted {
                MUTED
            } else if error.is_some() {
                Color32::LIGHT_RED
            } else {
                PURPLE
            };
            ui.painter().text(
                at,
                Align2::CENTER_CENTER,
                "ƒ",
                FontId::proportional(17.),
                tint,
            );
            resp.on_hover_text(error.as_deref().unwrap_or(if *muted {
                "Muted driver · click to edit"
            } else {
                "Click to edit driver"
            }));
            return;
        }
        if let Some(source) = &field.source {
            let color = if resp.hovered() { TEXT } else { PURPLE };
            let d = vec2(4., -3.);
            ui.painter()
                .line_segment([at - d, at + d], Stroke::new(1.7, color));
            for center in [at - d, at + d] {
                ui.painter().circle_filled(center, 2.7, color);
            }
            if resp.clicked() {
                crate::parameter::inspect_link(ui.ctx(), self.node, &field.key);
            }
            resp.on_hover_text(format!("Linked from {source}\nClick to inspect the link"));
            return;
        }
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
            self.action = Some((field.key.clone(), remove));
            ui.data_mut(|d| d.insert_temp(Id::unique("timeline stop"), true));
        }
        let action = if state == GOLD {
            Shortcut::RemoveKey.tooltip(ui.ctx(), "Delete keyframe")
        } else {
            Shortcut::InsertKey.tooltip(ui.ctx(), "Insert or update keyframe")
        };
        resp.on_hover_ui(|ui| {
            ui.label(action);
            if field.linkable {
                ui.weak("Right-click to add a driver");
            }
            if let Some(name) = &self.destination {
                ui.weak(format!("Editing {name}"));
            }
        });
    }
}

pub(crate) fn node_controls(ui: &mut Ui, graph: &mut Graph, id: NodeId) {
    crate::properties::section(ui, "Playback", |ui| {
        let visible = graph.timeline.active_id() == Some(id);
        let r = crate::properties::property(ui, "Viewport");
        if ui
            .place(
                r,
                Button::new(if visible {
                    "Hide in viewport"
                } else {
                    "Show in viewport"
                }),
            )
            .clicked()
        {
            graph.activate_timeline((!visible).then_some(id));
        }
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
            ui.add_enabled(!t.muted(), Checkbox::new(&mut t.auto_key, "Auto Key"));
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
                graph.select_editor_timeline(id);
                request_panel(ui.ctx())
            }
            ui.weak(format!("{:.2} s", t.seconds()));
        });
    });
}
