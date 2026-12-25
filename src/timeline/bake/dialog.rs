use super::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

pub(crate) fn request_fk_bake(ui: &mut Ui) {
    if ui
        .button("Bake to FK…")
        .on_hover_text("Convert constrained motion into editable keyframes over a frame range")
        .clicked()
    {
        ui.data_mut(|d| d.insert_temp(Id::unique("request FK bake"), true));
    }
}

pub(in crate::timeline) struct Dialog {
    options: Options,
    selected: Option<(i32, i32)>,
    job: Option<JoinHandle<Result<Graph, String>>>,
    progress: Arc<AtomicU32>,
    error: Option<String>,
}

impl Playback {
    pub(crate) fn baking_fk(&self) -> bool {
        self.bake.is_some()
    }

    pub(super) fn selected_range(&self) -> Option<(i32, i32)> {
        let frames = self
            .selection
            .keys
            .values()
            .flat_map(|m| m.values())
            .flatten();
        Some((*frames.clone().min()?, *frames.max()?))
    }
}

impl Studio {
    pub(super) fn open_fk_bake(&mut self) {
        self.playback.started = None;
        self.playback.selection.retain_valid(&self.graph);
        let t = self.graph.timeline;
        let selected = self.playback.selected_range();
        let (start, end) = selected.filter(|(a, b)| a != b).unwrap_or((t.start, t.end));
        let all = self
            .graph
            .constraint_bake_plan(&self.selected, false)
            .owners
            .is_empty();
        self.playback.bake = Some(Dialog {
            options: Options {
                start,
                end,
                step: 1,
                all,
                new_take: self.graph.active_merge().is_some(),
            },
            selected,
            job: None,
            progress: Arc::default(),
            error: None,
        });
    }

    pub(crate) fn fk_bake_dialog(&mut self, ctx: &Context) {
        if ctx
            .data_mut(|d| d.remove_temp::<bool>(Id::unique("request FK bake")))
            .is_some()
        {
            self.open_fk_bake();
        }
        let Some(mut dialog) = self.playback.bake.take() else {
            return;
        };
        let mut start = false;
        let mut cancel = false;
        let id = Id::unique("FK bake");
        let modal = Modal::new(id)
            .area(Modal::default_area(id).fade_in(false))
            .frame(
                Frame::popup(&ctx.global_style())
                    .fill(crate::ui::PANEL)
                    .inner_margin(18.)
                    .corner_radius(10.),
            )
            .show(ctx, |ui| {
                ui.set_width(408.);
                ui.heading("Bake constraints to FK");
                ui.add_space(8.);
                let ready = if dialog.job.is_some() {
                    let progress = dialog.progress.load(Ordering::Relaxed) as f32 / 1000.;
                    ui.label(if progress < 0.5 {
                        "Sampling constrained poses…"
                    } else {
                        "Checking baked poses…"
                    });
                    ui.add(ProgressBar::new(progress).show_percentage());
                    false
                } else {
                    dialog.configure(ui, &self.graph, &self.selected)
                };
                ui.add_space(12.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if dialog.job.is_none() {
                        start = ui
                            .add_enabled(
                                ready,
                                Button::new("Bake FK keyframes")
                                    .fill(crate::ui::ACTIVE)
                                    .min_size(vec2(156., 30.)),
                            )
                            .clicked();
                    }
                    cancel = ui.add_sized([84., 30.], Button::new("Cancel")).clicked();
                });
            });
        if cancel || modal.should_close() {
            // Dropping the dialog releases the progress owner. The worker
            // checks its weak reference between frames and discards its draft.
            return;
        }
        if start {
            let options = dialog.options;
            let graph = self.graph.clone();
            let selected = self.selected.clone();
            let progress = Arc::downgrade(&dialog.progress);
            dialog.progress.store(0, Ordering::Relaxed);
            dialog.error = None;
            match std::thread::Builder::new()
                .name("Bake FK".into())
                .spawn(move || {
                    graph.bake_fk(&selected, options, |fraction| {
                        let Some(p) = progress.upgrade() else {
                            return false;
                        };
                        p.store((fraction * 1000.) as u32, Ordering::Relaxed);
                        true
                    })
                }) {
                Ok(job) => dialog.job = Some(job),
                Err(e) => dialog.error = Some(e.to_string()),
            }
        }
        if dialog.job.as_ref().is_some_and(JoinHandle::is_finished) {
            let job = dialog.job.take().unwrap();
            match job
                .join()
                .unwrap_or_else(|_| Err("The FK bake stopped unexpectedly.".into()))
            {
                Ok(graph) => {
                    self.history.add_undo(&self.graph);
                    self.graph = graph;
                    self.playback.clear_editor_selection();
                    self.show_timeline();
                    ctx.request_repaint();
                    return;
                }
                Err(error) => dialog.error = Some(error),
            }
        }
        if dialog.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
        self.playback.bake = Some(dialog);
    }
}

impl Dialog {
    fn configure(&mut self, ui: &mut Ui, graph: &Graph, selected: &[NodeId]) -> bool {
        let t = graph.timeline;
        let o = &mut self.options;
        ui.horizontal(|ui| {
            ui.label("Scope");
            ui.selectable_value(&mut o.all, false, "Selected nodes");
            ui.selectable_value(&mut o.all, true, "All constraints");
        });
        let plan = graph.constraint_bake_plan(selected, o.all);
        let names = plan
            .owners
            .keys()
            .filter_map(|&id| graph.get(id))
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if names.is_empty() {
            ui.colored_label(PINK, "Select an enabled constraint or a constrained node.");
        } else {
            ui.add(Label::new(RichText::new(&names).color(PURPLE)).truncate())
                .on_hover_text(&names);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Start");
            ui.add(DragValue::new(&mut o.start).range(MIN..=MAX));
            ui.label("End");
            ui.add(DragValue::new(&mut o.end).range(MIN..=MAX));
            ui.label("Step");
            ui.add(DragValue::new(&mut o.step).range(1..=MAX - MIN));
        });
        ui.horizontal(|ui| {
            if ui.button("Playback range").clicked() {
                (o.start, o.end) = (t.start, t.end);
            }
            if ui
                .add_enabled(self.selected.is_some(), Button::new("Selected keys"))
                .on_hover_text("Use the first and last selected key")
                .clicked()
                && let Some(range) = self.selected
            {
                (o.start, o.end) = range;
            }
            if o.start <= o.end {
                ui.weak(format!("{} samples", o.count()));
            }
        });
        ui.separator();
        let merge = graph.active_merge().is_some();
        ui.add_enabled(!merge, Checkbox::new(&mut o.new_take, "New FK timeline"));
        let source = if o.new_take {
            t.active_id()
        } else {
            t.editing_id()
        };
        let name = source
            .and_then(|id| graph.get(id))
            .map_or("Project", |n| &n.name);
        if merge {
            ui.label(format!("Sample the merged motion of {name} into a separate timeline. Source layers stay intact."));
        } else if o.new_take {
            ui.label(format!(
                "Copy {name} and activate the baked timeline. The original keeps its animation."
            ));
        } else {
            ui.label(format!(
                "Replace affected keys in {name} inside the range. Other timelines stay intact."
            ));
        }
        ui.weak("Include full stacks and IK chains. Set influence to zero within the range and restore it on the following frame.");
        if t.muted() {
            ui.colored_label(PINK, "Activate a timeline before baking.");
        } else if o.start > o.end {
            ui.colored_label(PINK, "Start must be at or before End.");
        } else if let Some(error) = &self.error {
            ui.colored_label(PINK, error);
        }
        !t.muted() && !names.is_empty() && o.start <= o.end
    }
}
