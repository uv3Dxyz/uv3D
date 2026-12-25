//! A dockable editor for per-parameter drivers. Drafts are local to a panel.
//! Only a validated Apply, Mute or Remove edits the project.
mod plot;

use crate::{Editor, Graph, NodeId, Studio, ui::*};
use eframe::egui::*;
use uv3d::{
    drivers::{Driver, Variable},
    parameters::{Input, ParameterRef, Value},
};

#[derive(Default)]
pub(crate) struct View {
    target: Option<ParameterRef>,
    original: Option<Input>,
    draft: Option<Driver>,
    filter: String,
    error: Option<String>,
    component: usize,
    axis: Option<usize>,
}

pub(crate) fn request(ctx: &Context, node: NodeId, key: &str) {
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::unique("open driver"),
            Some(ParameterRef::new(node, key)),
        )
    });
}

fn child(ui: &mut Ui, area: Rect, salt: &str) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(area));
    child.shrink_clip_rect(area);
    child
}

fn fields(graph: &Graph, node: NodeId) -> impl Iterator<Item = crate::parameter::Field> {
    graph
        .get(node)
        .into_iter()
        .flat_map(|n| n.parameter_fields())
        .filter(|f| f.spec.linkable && f.value.channels() > 0)
}

fn candidates<'a>(
    graph: &'a Graph,
    exclude: Option<&'a ParameterRef>,
) -> impl Iterator<Item = ParameterRef> + 'a {
    graph
        .nodes
        .iter()
        .flat_map(move |n| fields(graph, n.id).map(move |f| ParameterRef::new(n.id, f.spec.key)))
        .filter(move |id| Some(id) != exclude)
}

fn pick(ui: &mut Ui, g: &Graph, id: &mut ParameterRef, exclude: Option<&ParameterRef>, width: f32) {
    let before = id.clone();
    let allowed = |node: NodeId| {
        fields(g, node)
            .filter(move |f| !exclude.is_some_and(|e| e.node == node && e.key == f.spec.key))
    };
    let name = g.get(id.node).map_or("Missing", |n| &n.name);
    ComboBox::from_id_salt("node")
        .selected_text(name)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for n in &g.nodes {
                if let Some(first) = allowed(n.id).next()
                    && ui.selectable_label(n.id == id.node, &n.name).clicked()
                    && id.node != n.id
                {
                    *id = ParameterRef::new(n.id, first.spec.key);
                }
            }
        });
    let label = g
        .parameter_field(id)
        .map(|f| f.spec.label)
        .unwrap_or_else(|_| before.key.clone());
    ComboBox::from_id_salt("field")
        .selected_text(label)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for f in allowed(id.node) {
                ui.selectable_value(&mut id.key, f.spec.key, f.spec.label);
            }
        });
}

fn number(n: f64) -> String {
    if n.abs() >= 100000. || (n != 0. && n.abs() < 0.0001) {
        format!("{n:.2e}")
    } else {
        format!("{n:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn channel_names(v: &Value) -> &'static [&'static str] {
    match v {
        Value::Vector(values) => &["X", "Y", "Z", "W"][..values.len().min(4)],
        _ => &["R", "G", "B"],
    }
}

fn describe(v: &Value) -> String {
    (0..v.channels())
        .filter_map(|i| v.component(i))
        .map(number)
        .collect::<Vec<_>>()
        .join(", ")
}

impl View {
    fn select(&mut self, graph: &Graph, id: ParameterRef) {
        self.original = graph.input(&id).cloned();
        self.draft = Some(match &self.original {
            Some(Input::Driver(d)) => d.clone(),
            Some(Input::Source(source)) => Driver::new("var").with_variable("var", source.clone()),
            None => Driver::new("animated"),
        });
        self.target = Some(id);
        self.error = None;
        self.component = 0;
        self.axis = None;
    }

    fn sync(&mut self, app: &Studio) {
        let g = &app.graph;
        if let Some(id) = &self.target
            && g.parameter_field(id)
                .is_ok_and(|f| f.spec.linkable && f.value.channels() > 0)
        {
            if self.original.as_ref() != g.input(id) {
                self.select(g, id.clone());
            }
            return;
        }
        let existing = g.nodes.iter().find_map(|n| {
            n.bindings
                .iter()
                .find(|(_, b)| b.input.driver().is_some())
                .map(|(key, _)| ParameterRef::new(n.id, key))
        });
        let selected = app.selected.last().and_then(|&node| {
            fields(g, node)
                .next()
                .map(|f| ParameterRef::new(node, f.spec.key))
        });
        if let Some(id) = existing.or(selected).or_else(|| candidates(g, None).next()) {
            self.select(g, id);
        } else {
            self.target = None;
            self.draft = None;
        }
    }

    fn channels(&mut self, ui: &mut Ui, g: &Graph) {
        ui.add(
            TextEdit::singleline(&mut self.filter)
                .hint_text("Filter drivers")
                .desired_width(f32::INFINITY),
        );
        let query = self.filter.to_lowercase();
        ScrollArea::vertical().id_salt("channels").show(ui, |ui| {
            let mut found = false;
            for n in &g.nodes {
                let mut heading = false;
                for (key, binding) in &n.bindings {
                    let Some(driver) = binding.input.driver() else {
                        continue;
                    };
                    let id = ParameterRef::new(n.id, key);
                    let Ok(field) = g.parameter_field(&id) else {
                        continue;
                    };
                    if !format!("{} {} {key}", n.name, field.spec.label)
                        .to_lowercase()
                        .contains(&query)
                    {
                        continue;
                    }
                    if !heading {
                        ui.label(RichText::new(&n.name).color(TEXT).strong());
                        heading = true;
                    }
                    found = true;
                    let tint = if driver.muted {
                        MUTED
                    } else if g.parameter_cache.driver_error(&id).is_some() {
                        Color32::LIGHT_RED
                    } else {
                        PURPLE
                    };
                    let text = RichText::new(format!("  ƒ   {}", field.spec.label)).color(tint);
                    if ui
                        .selectable_label(self.target.as_ref() == Some(&id), text)
                        .on_hover_text(&driver.expression)
                        .clicked()
                    {
                        self.select(g, id);
                    }
                }
            }
            if !found {
                ui.weak(if query.is_empty() {
                    "Choose a target above and apply an expression to add a driver."
                } else {
                    "No matching drivers"
                });
            }
        });
    }

    fn commit(&mut self, g: &mut Graph, target: &ParameterRef, driver: Option<Driver>) {
        match g.set_driver(target, driver) {
            Ok(()) => self.select(g, target.clone()),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn controls(&mut self, ui: &mut Ui, g: &mut Graph, target: &ParameterRef) {
        let original = self.original.as_ref().and_then(Input::driver);
        let draft = self.draft.as_mut().unwrap();
        let mut apply = false;
        let mut revert = false;
        let mut mute = false;
        let mut remove = false;
        let mut changed = false;
        ui.horizontal_wrapped(|ui|{
            ui.label(RichText::new("Expression").strong().color(TEXT));
            ui.menu_button("Presets",|ui|{
                let names:Vec<_>=draft.variables.iter().map(|v|v.name.as_str()).collect();
                let mut options=vec![
                    ("Animated value","animated".into()),
                    ("Sine wave","animated + sin(tau * time)".into()),
                    ("Pulse","0.5 + 0.5 * sin(tau * time)".into()),
                    ("Linear rotation","base + 90 * time".into()),
                ];
                if !names.is_empty(){
                    let sum=names.join(" + ");
                    options.push(("Sum",sum.clone()));
                    options.push(("Average",format!("({sum}) / {}",names.len())));
                    for (label,f) in [("Minimum","min"),("Maximum","max")]{
                        let expr=names.iter().skip(1).fold(names[0].to_owned(),|a,b|format!("{f}({a}, {b})"));
                        options.push((label,expr));
                    }
                }
                for (name,expr) in options{
                    if ui.button(name).clicked(){draft.expression=expr;changed=true;ui.close();}
                }
            });
            ui.menu_button("Help",|ui|{
                ui.set_max_width(320.);
                ui.label("Use frame, time in seconds, fps, base, animated or a named variable.");
                ui.label("RGB uses 0–255. channel is 0 for red, 1 for green and 2 for blue.");
                ui.label("Operators   +  −  *  /  %  ^  **  <  <=  >  >=  ==  !=  !  &&  ||");
                ui.label("Constants   pi, tau, e, true, false");
                ui.label("Functions   sin, cos, tan, asin, acos, atan, atan2, radians, degrees, abs, sqrt, exp, log, log10, floor, ceil, round, trunc, fract, sign, pow, min, max, step, clamp, saturate, mix, lerp, smoothstep, if");
                ui.monospace("animated + 0.2 * sin(tau * time)");
                ui.monospace("1 if frame >= 24 else 0");
            });
        });
        let response = ui.add(
            TextEdit::singleline(&mut draft.expression)
                .id_salt(("expression", target))
                .font(TextStyle::Monospace)
                .char_limit(1024)
                .desired_width(f32::INFINITY),
        );
        changed |= response.changed();
        apply |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.horizontal_wrapped(|ui| {
            apply |= ui.add(Button::new("Apply Driver").fill(ACTIVE)).clicked();
            revert = ui.button("Revert").clicked();
            if let Some(old) = original {
                mute = ui
                    .button(if old.muted { "Unmute" } else { "Mute" })
                    .clicked();
                remove = ui.button("Remove").clicked();
            } else if matches!(self.original, Some(Input::Source(_))) {
                ui.weak("Apply replaces the direct link.");
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Variables").strong().color(TEXT));
            if ui
                .add_enabled(draft.variables.len() < 32, Button::new("+ Variable"))
                .clicked()
            {
                if let Some(source) = candidates(g, Some(target)).next() {
                    let name = (1..)
                        .map(|i| {
                            if i == 1 {
                                "var".to_string()
                            } else {
                                format!("var{i}")
                            }
                        })
                        .find(|name| draft.variables.iter().all(|v| v.name != *name))
                        .unwrap();
                    if draft.expression == "animated" && draft.variables.is_empty() {
                        draft.expression = name.clone();
                    }
                    draft.variables.push(Variable::new(name, source));
                    changed = true;
                } else {
                    self.error = Some("Add another parameter to use as a variable.".into());
                }
            }
        });
        let mut delete = None;
        for (i, v) in draft.variables.iter_mut().enumerate() {
            let before = v.clone();
            ui.push_id(i, |ui| {
                let width = ((ui.available_width() - 174.) * 0.5).clamp(72., 210.);
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut v.name)
                            .char_limit(64)
                            .desired_width(65.),
                    );
                    let old = v.source.clone();
                    pick(ui, g, &mut v.source, Some(target), width);
                    if v.source != old {
                        v.component = None;
                    }
                    if let Ok(f) = g.parameter_field(&v.source) {
                        if f.value.channels() > 1 {
                            let components = channel_names(&f.value);
                            ComboBox::from_id_salt("channel")
                                .width(65.)
                                .selected_text(
                                    v.component.map_or("Auto", |n| {
                                        components.get(n).copied().unwrap_or("?")
                                    }),
                                )
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut v.component, None, "Auto");
                                    for (i, c) in components.iter().enumerate() {
                                        ui.selectable_value(&mut v.component, Some(i), *c);
                                    }
                                });
                        }
                        let value = v
                            .component
                            .and_then(|i| f.value.component(i))
                            .map(number)
                            .unwrap_or_else(|| describe(&f.value));
                        ui.colored_label(MINT, value)
                            .on_hover_text(v.source.to_string());
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text("Remove variable")
                        .clicked()
                    {
                        delete = Some(i);
                    }
                });
            });
            changed |= before != *v;
        }
        if let Some(i) = delete {
            draft.variables.remove(i);
            changed = true;
        }
        if changed {
            self.error = None;
        }
        if let Some(message) = &self.error {
            ui.colored_label(Color32::LIGHT_RED, message);
        }
        if apply {
            let d = draft.clone();
            self.commit(g, target, Some(d));
        } else if remove {
            self.commit(g, target, None);
        } else if mute {
            let mut d = original.unwrap().clone();
            d.muted = !d.muted;
            let mut edits = draft.clone();
            edits.muted = d.muted;
            self.commit(g, target, Some(d));
            self.draft = Some(edits);
        } else if revert {
            self.select(g, target.clone());
        }
    }
}

impl Studio {
    pub(crate) fn open_requested_driver(&mut self, ctx: &Context) {
        let Some(Some(id)) =
            ctx.data_mut(|d| d.remove_temp::<Option<ParameterRef>>(Id::unique("open driver")))
        else {
            return;
        };
        if !self.has_panel(Editor::Drivers) {
            self.maximized = None;
            if !self.has_panel(Editor::Drivers) {
                self.toggle_animation_panel(Editor::Drivers);
            }
        }
        let slot = self.maximized.map_or(0, |p| p.slot);
        self.driver_editors
            .entry(slot)
            .or_default()
            .select(&self.graph, id);
        ctx.request_repaint();
    }

    pub(crate) fn driver_editor(&mut self, ui: &mut Ui, area: Rect, slot: u32) {
        let mut view = self.driver_editors.remove(&slot).unwrap_or_default();
        view.sync(self);
        let head = header(ui, area, Icon::Math, "Driver Editor");
        let body = Rect::from_min_max(head.left_bottom(), area.max);
        ui.interact(body, panel_id(slot, "driver editor"), Sense::hover());
        ui.painter().rect_filled(body, 0., PANEL);
        let Some(mut target) = view.target.clone() else {
            label(
                ui.painter(),
                body.left_center() + vec2(16., 0.),
                "Add a node with a numeric parameter to create a driver.",
                14.,
                MUTED,
            );
            return;
        };
        let mut bar = child(
            ui,
            Rect::from_min_max(head.min + vec2(152., 6.), head.max - vec2(8., 4.)),
            "bar",
        );
        bar.horizontal(|ui| {
            if area.width() > 600. {
                ui.weak("Target");
            }
            let width = ((area.width() - 224.) * 0.5).clamp(72., 205.);
            pick(ui, &self.graph, &mut target, None, width);
            if area.width() > 790. {
                ui.separator();
                ui.weak("Frame");
                let mut frame = self.graph.timeline.frame;
                if ui.add(DragValue::new(&mut frame)).changed() {
                    self.jump(frame);
                }
                ui.weak(format!("{} fps", self.graph.timeline.fps));
            }
        });
        if view.target.as_ref() != Some(&target) {
            view.select(&self.graph, target.clone());
        }
        let mut rest = body;
        if body.width() > 920. {
            let left = Rect::from_min_size(
                body.min,
                vec2((body.width() * 0.16).clamp(165., 244.), body.height()),
            );
            rest.min.x = left.max.x + 1.;
            ui.painter()
                .vline(left.max.x, left.y_range(), Stroke::new(1., BORDER));
            view.channels(&mut child(ui, left.shrink(9.), "drivers"), &self.graph);
        }
        if rest.width() > 720. {
            let w = (rest.width() * 0.49).clamp(385., 650.);
            let settings = Rect::from_min_max(rest.right_top() - vec2(w, 0.), rest.max);
            let area = Rect::from_min_max(rest.min, settings.left_bottom());
            let mut props = child(ui, settings.shrink(10.), "controls");
            ScrollArea::vertical()
                .id_salt("driver controls")
                .show(&mut props, |ui| {
                    view.controls(ui, &mut self.graph, &target);
                });
            view.plot(ui, area, self, &target, slot);
        } else {
            let mut panel = child(ui, rest.shrink(8.), "compact");
            ScrollArea::vertical()
                .id_salt("driver compact")
                .show(&mut panel, |ui| {
                    view.controls(ui, &mut self.graph, &target);
                    let (area, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 200.), Sense::hover());
                    view.plot(ui, area, self, &target, slot);
                });
        }
        self.driver_editors.insert(slot, view);
    }
}
