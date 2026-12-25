use super::*;
use uv3d::{drivers::Clock, parameters::Registry};

struct Series {
    start: f64,
    end: f64,
    current: f64,
    samples: Vec<(f64, f64, bool)>,
}

fn sample(
    registry: &mut Registry,
    target: &ParameterRef,
    channel: usize,
    x: f64,
) -> (f64, f64, bool) {
    registry.evaluate();
    let value = registry
        .get(target)
        .unwrap()
        .evaluated
        .component(channel)
        .unwrap();
    (x, value, registry.driver_error(target).is_some())
}

fn over_time(
    g: &Graph,
    registry: &mut Registry,
    target: &ParameterRef,
    channel: usize,
    steps: i32,
) -> Series {
    let clock = g.timeline;
    let start = clock.start.min(clock.frame);
    let end = clock.end.max(clock.frame).max(start + 1);
    let span = end - start;
    let step_count = steps.min(span);
    let tracks: Vec<_> = registry
        .iter()
        .filter_map(|(id, p)| {
            let node = g.get(id.node)?;
            node.track_value(&p.descriptor, None)?;
            Some((node, id.clone(), p.descriptor.clone()))
        })
        .collect();
    let mut frames: Vec<_> = (0..=step_count)
        .map(|i| start + ((i as f64 / step_count as f64) * span as f64).round() as i32)
        .collect();
    if let Err(i) = frames.binary_search(&clock.frame) {
        frames.insert(i, clock.frame);
    }
    let samples = frames
        .into_iter()
        .map(|frame| {
            let weights = g.mix_weights_at(Some(frame));
            for (node, id, spec) in &tracks {
                let value = node.track_value_with_weights(spec, Some(frame), weights.as_deref());
                let _ = registry.set_sample(id, value);
            }
            registry.set_clock(Clock {
                frame,
                fps: clock.fps,
            });
            sample(registry, target, channel, frame.into())
        })
        .collect();
    Series {
        start: start.into(),
        end: end.into(),
        current: clock.frame.into(),
        samples,
    }
}

// Override only the chosen source in the temporary graph. Any other input
// which also depends on that source continues to follow the same graph.
fn over_input(
    registry: &mut Registry,
    target: &ParameterRef,
    channel: usize,
    var: &Variable,
    steps: i32,
) -> Series {
    let source = &var.source;
    let p = registry.get(source).unwrap();
    let mut value = p.evaluated.clone();
    let i = var.component.unwrap_or(
        if value.channels() == registry.get(target).unwrap().base.channels() {
            channel
        } else {
            0
        },
    );
    let current = value.component(i).unwrap();
    let [min, max] = match value {
        Value::Bool(_) => [0., 1.],
        Value::Color(_) => [0., 255.],
        _ => p.descriptor.limits.unwrap_or([f64::MIN, f64::MAX]),
    };
    let radius = current.abs().max(1.);
    let start = (current - radius).max(min);
    let end = (current + radius).min(max);
    let (start, end) = if start >= end {
        (current - 1., current + 1.)
    } else {
        (start, end)
    };
    if p.descriptor.animatable {
        let _ = registry.set_sample(source, None);
    }
    let mut inputs = registry.inputs().clone();
    if inputs.remove(source).is_some() {
        registry
            .set_inputs(inputs)
            .expect("A subset of the validated graph stays acyclic");
    }
    let samples = (0..=steps)
        .map(|step| {
            let x = start + (end - start) * step as f64 / steps as f64;
            match &mut value {
                Value::Float(v) => *v = x as f32,
                Value::Integer(v) => *v = x.round() as i64,
                Value::Bool(v) => *v = x >= 0.5,
                Value::Color(v) => v[i] = x.round() as u8,
                Value::Vector(v) => v[i] = x as f32,
                _ => unreachable!(),
            }
            let _ = registry.set_base(source, value.clone());
            sample(registry, target, channel, x)
        })
        .collect();
    Series {
        start,
        end,
        current,
        samples,
    }
}

impl View {
    pub(super) fn plot(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        app: &mut Studio,
        target: &ParameterRef,
        slot: u32,
    ) {
        let pane = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        pane.rect_filled(area, 0., CANVAS);
        let draft = self.draft.as_ref().unwrap();
        let pending = self.original.as_ref().and_then(Input::driver) != Some(draft);
        let caption = if pending {
            "Draft preview"
        } else if draft.muted {
            "Muted"
        } else {
            "Driver output"
        };
        label(&pane, area.min + vec2(12., 17.), caption, 14., TEXT);
        let g = &app.graph;
        let mut registry = match g.driver_preview(target, draft) {
            Ok(r) => r,
            Err(e) => {
                let mut feedback = child(
                    ui,
                    Rect::from_min_max(area.min + vec2(12., 42.), area.max),
                    "feedback",
                );
                feedback.colored_label(Color32::LIGHT_RED, e.to_string());
                feedback
                    .weak("Fix the draft before applying. The scene keeps its previous settings.");
                return;
            }
        };
        let current = registry.get(target).unwrap();
        let count = current.evaluated.channels();
        if count > 1 {
            let at = area.min + vec2(121., 4.);
            let mut select = child(ui, Rect::from_min_size(at, vec2(122., 30.)), "components");
            select.horizontal(|ui| {
                for (i, key) in channel_names(&current.evaluated)
                    .iter()
                    .enumerate()
                    .take(count)
                {
                    ui.selectable_value(&mut self.component, i, *key);
                }
            });
        }
        let current_value = current
            .evaluated
            .component(self.component)
            .unwrap_or_default();
        let err = registry.driver_error(target).map(str::to_owned);
        if self.axis.is_some_and(|i| i >= draft.variables.len()) {
            self.axis = None;
        }
        if !draft.variables.is_empty() {
            let at = area.min + vec2(if count > 1 { 222. } else { 125. }, 4.);
            let mut select = child(ui, Rect::from_min_size(at, vec2(112., 30.)), "axis");
            let name = self
                .axis
                .map_or("Frame", |i| draft.variables[i].name.as_str());
            ComboBox::from_id_salt("x axis")
                .width(104.)
                .truncate()
                .selected_text(format!("X · {name}"))
                .show_ui(&mut select, |ui| {
                    ui.selectable_value(&mut self.axis, None, "Frame");
                    for (i, var) in draft.variables.iter().enumerate() {
                        ui.selectable_value(&mut self.axis, Some(i), &var.name);
                    }
                });
        }
        right(
            &pane,
            area.right_top() + vec2(-12., 17.),
            number(current_value),
            13.,
            if err.is_some() {
                Color32::LIGHT_RED
            } else {
                MINT
            },
        );
        let mut top = 39.;
        if let Some(message) = err {
            label(
                &pane,
                area.min + vec2(12., 44.),
                format!("{message} · using animation"),
                12.,
                Color32::LIGHT_RED,
            );
            top += 24.;
        }
        let plot = Rect::from_min_max(area.min + vec2(60., top), area.max - vec2(25., 26.));
        if plot.width() < 64. || plot.height() < 45. {
            return;
        }
        let steps = (plot.width() * 0.5).clamp(48., 180.) as i32;
        let Series {
            start,
            end,
            current,
            samples,
        } = if let Some(index) = self.axis {
            over_input(
                &mut registry,
                target,
                self.component,
                &draft.variables[index],
                steps,
            )
        } else {
            over_time(g, &mut registry, target, self.component, steps)
        };
        let span = end - start;
        let mut low = current_value;
        let mut high = current_value;
        for &(_, value, _) in &samples {
            low = low.min(value);
            high = high.max(value);
        }
        let pad = if low == high {
            (low.abs() * 0.1).max(0.5)
        } else {
            (high - low) * 0.1
        };
        low -= pad;
        high += pad;
        let x = |input: f64| plot.left() + plot.width() * ((input - start) / span) as f32;
        let y = |v: f64| plot.bottom() - ((v - low) / (high - low)) as f32 * plot.height();
        for i in 0..=4 {
            let val = low + (high - low) * i as f64 / 4.;
            pane.hline(plot.x_range(), y(val), Stroke::new(1., LINE));
            right(
                &pane,
                pos2(plot.left() - 7., y(val)),
                number(val),
                11.,
                MUTED,
            );
        }
        let mut steps = (plot.width() / 78.).clamp(2., 10.) as i32;
        if self.axis.is_none() {
            steps = steps.min(span as i32);
        }
        for i in 0..=steps {
            let f = start + span * i as f64 / steps as f64;
            let f = if self.axis.is_none() { f.round() } else { f };
            let at = x(f);
            pane.vline(at, plot.y_range(), Stroke::new(1., LINE));
            pane.text(
                pos2(at, plot.bottom() + 13.),
                Align2::CENTER_CENTER,
                number(f),
                FontId::proportional(11.),
                MUTED,
            );
        }
        let tint = if draft.muted { MUTED } else { PURPLE };
        let mut last = None;
        for &(input, v, failed) in &samples {
            let at = pos2(x(input), y(v));
            if failed {
                pane.circle_filled(at, 2.4, Color32::LIGHT_RED);
                last = None;
            } else {
                if let Some(prev) = last {
                    pane.line_segment([prev, at], Stroke::new(2., tint));
                }
                last = Some(at);
            }
        }
        let marker = pos2(x(current), y(current_value));
        pane.vline(marker.x, plot.y_range(), Stroke::new(1.3, BLUE));
        pane.circle_filled(marker, 4., MINT);
        pane.circle_stroke(marker, 4., Stroke::new(1., Color32::WHITE));
        let response = ui
            .interact(plot, panel_id(slot, "driver plot"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Crosshair);
        if self.axis.is_none()
            && (response.clicked() || response.dragged())
            && let Some(p) = response.interact_pointer_pos()
        {
            app.jump(
                (start + (((p.x - plot.left()) / plot.width()).clamp(0., 1.) as f64) * span).round()
                    as i32,
            );
        } else if let Some(p) = response.hover_pos() {
            let i = (((p.x - plot.left()) / plot.width()).clamp(0., 1.)
                * (samples.len() - 1) as f32)
                .round() as usize;
            let (a, b, failed) = samples[i];
            pane.circle_filled(pos2(x(a), y(b)), 3., TEXT);
            let name = self
                .axis
                .map_or("Frame", |i| draft.variables[i].name.as_str());
            response.on_hover_text(format!(
                "{name}  {}    →    {}{}",
                number(a),
                number(b),
                if failed { "  (animation fallback)" } else { "" }
            ));
        }
    }
}
