//! Each merge owns its weight curves on the shared project clock. The
//! source timelines retain their own motion and can be edited independently.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Timing {
    pub(crate) offset: i32,
    pub(crate) scale: f64,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            offset: 0,
            scale: 1.,
        }
    }
}

impl Timing {
    const OFFSET: std::ops::RangeInclusive<i32> = (MIN - MAX)..=(MAX - MIN);
    const SCALE: std::ops::RangeInclusive<f64> = 0.01..=100.;

    fn identity(&self) -> bool {
        *self == Self::default()
    }

    // Frame 1 is project time zero, independent of the playback range.
    // Apply the offset in project frames, after stretching the source.
    fn source_frame(self, frame: i32) -> f64 {
        if self.scale == 1. {
            return f64::from(frame) - f64::from(self.offset);
        }
        let delta = f64::from(frame) - 1. - f64::from(self.offset);
        let source = 1. + delta / self.scale;
        // Avoid falling just short of a stepped key at decimal scales.
        if (source - source.round()).abs() < 1e-9 {
            source.round()
        } else {
            source
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Layer {
    pub(crate) weight: f32,
    pub(super) mute: bool,
    pub(super) solo: bool,
    #[serde(default, skip_serializing_if = "Timing::identity")]
    pub(crate) timing: Timing,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            weight: 1.,
            mute: false,
            solo: false,
            timing: Timing::default(),
        }
    }
}

impl Layer {
    pub(crate) fn valid(&self) -> bool {
        (-2.0..=2.0).contains(&self.weight)
            && Timing::OFFSET.contains(&self.timing.offset)
            && Timing::SCALE.contains(&self.timing.scale)
    }
}

impl Kind {
    pub(crate) fn timeline_node(&self) -> bool {
        matches!(self, Self::Timeline | Self::MergeTimeline(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contribution {
    source: NodeId,
    weight: f32,
    timing: Timing,
}

pub(super) type Weights = Arc<[Contribution]>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mix {
    weights: Weights,
    pub(super) base: BTreeMap<String, Value>,
}

impl Mix {
    // All takes are absolute. Subtract the common unanimated value once per
    // contribution. Use a wide accumulator and clamp only the final result.
    pub(super) fn value(
        &self,
        n: &Node,
        path: &str,
        frame: Option<i32>,
        weights: Option<&[Contribution]>,
    ) -> Option<Value> {
        let base = *self.base.get(path)?;
        let Some(frame) = frame else {
            return Some(base);
        };
        let mut sum = base.map(f64::from);
        for input in weights.unwrap_or(&self.weights) {
            if input.weight == 0. {
                continue;
            }
            if let Some(track) = n
                .timeline_tracks
                .get(&input.source)
                .and_then(|v| v.iter().find(|t| t.path == path))
            {
                let sample = track.sample_at(input.timing.source_frame(frame));
                for i in 0..3 {
                    sum[i] += (sample[i] as f64 - base[i] as f64) * input.weight as f64;
                }
            }
        }
        Some(sum.map(|x| x.clamp(f32::MIN as f64, f32::MAX as f64) as f32))
    }
}

impl Node {
    pub(crate) fn is_merge(&self) -> bool {
        matches!(self.kind, Kind::MergeTimeline(_))
    }

    pub(crate) fn has_output_port(&self) -> bool {
        self.camera()
            || self.kind.timeline_node()
            || self.kind.image_output()
            || (!self.kind.sink() && !self.automatic_weights())
    }

    pub(crate) fn clear_mix(&mut self) {
        if self.mix.is_some() {
            self.apply_tracks(None);
            self.mix = None;
        }
    }

    pub(super) fn prepare_mix(&mut self, weights: Option<&Weights>) {
        self.clear_mix();
        let Some(weights) = weights else { return };
        if self.timeline_tracks.is_empty()
            || !weights
                .iter()
                .any(|input| self.timeline_tracks.contains_key(&input.source))
        {
            return;
        }
        self.restore_bindings();
        let base = self
            .keyable()
            .into_iter()
            .filter(|c| {
                weights.iter().any(|input| {
                    self.timeline_tracks
                        .get(&input.source)
                        .is_some_and(|tracks| tracks.iter().any(|t| t.path == c.path))
                })
            })
            .map(|c| (c.path, c.value))
            .collect();
        self.mix = Some(Box::new(Mix {
            weights: weights.clone(),
            base,
        }));
    }

    // Property widgets and gizmos edit the composite. Solve the selected
    // layer's contribution so inserting a key does not apply the other
    // layers a second time. Curve edits already use source-space values.
    pub(super) fn unmix_key(
        &mut self,
        channel: &mut Channel,
        clock: Timeline,
        key_frame: i32,
        initial: Value,
        weights: Option<&Weights>,
    ) {
        let Some(weights) = weights else { return };
        let Some(id) = clock.editing_id() else { return };
        let Some(input) = weights.iter().find(|input| input.source == id) else {
            return;
        };
        let weight = input.weight;
        // Auto Key may introduce an entirely new channel. Capture its pre-edit
        // pose before the next seek sees the edited value as the new base.
        let mix = self.mix.get_or_insert_with(|| {
            Box::new(Mix {
                weights: weights.clone(),
                base: BTreeMap::new(),
            })
        });
        mix.base.entry(channel.path.clone()).or_insert(initial);
        if weight == 0. {
            return;
        }
        let mix = self.mix.as_ref().unwrap();
        let Some(total) = mix.value(self, &channel.path, Some(clock.frame), None) else {
            return;
        };
        let current = self
            .timeline_tracks
            .get(&id)
            .and_then(|tracks| tracks.iter().find(|t| t.path == channel.path))
            // Apply the edit to the nearest whole source frame. Inserting
            // an unchanged property must not bake a subframe into a nearby key.
            .map_or(mix.base[&channel.path], |t| t.sample(key_frame));
        for ((value, total), current) in channel
            .value
            .iter_mut()
            .zip(total)
            .zip(current)
            .take(if channel.rgb { 3 } else { 1 })
        {
            let displayed = total.clamp(*channel.range.start(), *channel.range.end());
            let displayed = if channel.rgb {
                displayed.round()
            } else {
                displayed
            };
            let change = if displayed == *value {
                0.
            } else {
                (*value - total) / weight
            };
            let v = (current + change).clamp(*channel.range.start(), *channel.range.end());
            *value = if channel.rgb { v.round() } else { v };
        }
    }
}

impl Graph {
    pub(crate) fn active_merge(&self) -> Option<&Node> {
        self.timeline
            .active_id()
            .and_then(|id| self.get(id))
            .filter(|n| matches!(n.kind, Kind::MergeTimeline(_)))
    }

    // Recording a viewport or property edit targets the source under the
    // playhead. Direct curve edits already have explicit source coordinates.
    pub(super) fn source_key_frame(&self) -> i32 {
        let frame = self.timeline.frame;
        let Some(node) = self.active_merge() else {
            return frame;
        };
        let Kind::MergeTimeline(layers) = &node.kind else {
            return frame;
        };
        let Some(source) = self.timeline.editing_id() else {
            return frame;
        };
        node.inputs
            .iter()
            .zip(layers)
            .find(|(id, _)| **id == Some(source))
            .map_or(frame, |(_, layer)| {
                layer.timing.source_frame(frame).round() as i32
            })
    }

    pub(crate) fn key_frame(&self, id: NodeId) -> i32 {
        if self.get(id).is_some_and(Node::is_merge) {
            self.timeline.frame
        } else {
            self.source_key_frame()
        }
    }

    pub(super) fn mix_weights(&self) -> Option<Weights> {
        self.mix_weights_at(None)
    }

    // The driver plot samples other frames without moving the playhead.
    // Use materialized values (including unkeyed slider edits) for live draws.
    pub(crate) fn mix_weights_at(&self, frame: Option<i32>) -> Option<Weights> {
        let n = self.active_merge()?;
        let Kind::MergeTimeline(layers) = &n.kind else {
            return None;
        };
        let connected = n
            .inputs
            .iter()
            .zip(layers)
            .filter_map(|(&id, layer)| Some((id?, layer)));
        let solo = connected
            .clone()
            .any(|(_, layer)| layer.solo && !layer.mute);
        Some(
            connected
                .map(|(id, layer)| Contribution {
                    source: id,
                    timing: layer.timing,
                    weight: if layer.mute || (solo && !layer.solo) {
                        0.
                    } else if let Some(frame) = frame
                        && let Some(track) = n.tracks.iter().find(|t| t.target() == Some(id))
                    {
                        track.sample(frame)[0].clamp(-2., 2.)
                    } else {
                        layer.weight
                    },
                })
                .collect(),
        )
    }

    pub(crate) fn refresh_merge(&mut self, id: NodeId) {
        if self.active_merge().is_some_and(|n| n.id == id) {
            self.seek(self.timeline.frame);
        }
    }
}

fn controls(ui: &mut Ui, layer: &mut Layer, source: NodeId, keys: &mut Buttons) {
    ui.toggle_value(&mut layer.mute, "Mute")
        .on_hover_text("Exclude this layer from the preview");
    ui.toggle_value(&mut layer.solo, "Solo")
        .on_hover_text("Preview the solo layers together");
    ui.add_space(21.);
    ui.spacing_mut().slider_width = 88.;
    let response = ui
        .add(
            Slider::new(&mut layer.weight, -2.0..=2.0)
                .fixed_decimals(2)
                .text("Weight"),
        )
        .on_hover_text(
            "Add this share of the change from the base pose. Negative weights invert the change.",
        );
    keys.field(ui, &format!("Weight {source}"), response.rect);
}

fn timing_controls(ui: &mut Ui, timing: &mut Timing, frame: i32) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(15.);
        ui.label("Offset");
        ui.add(DragValue::new(&mut timing.offset).range(Timing::OFFSET).suffix(" f"))
            .on_hover_text("Delay this layer by project frames. Negative values start it earlier.");
        ui.add_space(4.);
        ui.label("Time Scale");
        ui.add(DragValue::new(&mut timing.scale).range(Timing::SCALE)
            .speed(0.01).min_decimals(2).max_decimals(4).suffix("×"))
            .on_hover_text("Stretch from frame 1 before applying the offset. 2× doubles the duration. 0.5× plays twice as fast.");
        ui.add_space(4.);
        if ui.add_enabled(!timing.identity(), Button::new("Reset Timing"))
            .on_hover_text("Restore this layer's original timing and keep its weight and keys")
            .clicked()
        {
            *timing = Timing::default();
        }
        ui.weak(format!("Source {:.2}", timing.source_frame(frame)))
            .on_hover_text("Frame sampled from the original timeline. Weight curves follow the project frame.");
    });
}

pub(crate) fn merge_controls(ui: &mut Ui, graph: &mut Graph, id: NodeId, keys: &mut Buttons) {
    crate::properties::section(ui, "Additive layers", |ui| {
        let n = graph.get(id).unwrap();
        let Kind::MergeTimeline(layers) = &n.kind else {
            return;
        };
        let mut settings = layers.clone();
        let inputs = n.inputs.clone();
        let visible = graph.timeline.active_id() == Some(id);
        let mut wire = None;
        let mut edit = None;
        let mut new_layer = false;
        let mut toggle = false;
        eframe::egui::Frame::new()
            .inner_margin(Margin::symmetric(12, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let title = if visible {
                        "Hide in viewport"
                    } else {
                        "Show in viewport"
                    };
                    toggle = ui
                        .add_enabled(graph.timelines().next().is_some(), Button::new(title))
                        .clicked();
                    new_layer = ui.button("+ New timeline").clicked();
                });
                for (slot, (layer, &input)) in settings.iter_mut().zip(&inputs).enumerate() {
                    ui.push_id(slot, |ui| {
                        ui.separator();
                        let mut selected = input;
                        let wide = ui.available_width() >= 460.;
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("{:02}", slot + 1));
                            let title = input
                                .and_then(|key| graph.get(key))
                                .map_or("Choose timeline…", |n| n.name.as_str());
                            let width = ui.available_width() - if wide { 388. } else { 85. };
                            ComboBox::from_id_salt("source")
                                .selected_text(title)
                                .width(width.clamp(95., 250.))
                                .truncate()
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut selected, None, "Disconnected");
                                    for src in graph.timelines() {
                                        if Some(src.id) == input || !inputs.contains(&Some(src.id))
                                        {
                                            ui.selectable_value(
                                                &mut selected,
                                                Some(src.id),
                                                &src.name,
                                            );
                                        }
                                    }
                                });
                            if let Some(key) = input {
                                let active = graph.timeline.editing_id() == input;
                                if ui
                                    .selectable_label(active, "Edit")
                                    .on_hover_text(
                                        "Edit keys and curves while keeping this preview",
                                    )
                                    .clicked()
                                {
                                    edit = Some(key);
                                }
                                if wide {
                                    controls(ui, layer, key, keys);
                                }
                            }
                        });
                        if selected != input {
                            wire = Some((slot, selected));
                        }
                        if let Some(source) = input {
                            if !wide {
                                ui.horizontal_wrapped(|ui| controls(ui, layer, source, keys));
                            }
                            timing_controls(ui, &mut layer.timing, graph.timeline.frame);
                        }
                    });
                }
            });
        if settings != *layers {
            let weight_changed = settings
                .iter()
                .zip(layers)
                .any(|(a, b)| a.weight != b.weight);
            graph.get_mut(id).unwrap().kind = Kind::MergeTimeline(settings);
            if weight_changed {
                // Auto Key must see the edited slider before its downstream
                // pose changes. A full seek would also undo a manual edit.
                ui.data_mut(|d| d.insert_temp(Id::unique("edited merge weight"), id));
            } else if visible {
                // Refresh the preview without reloading weight curves over
                // manual slider edits or auto-keying the resulting motion.
                graph.timeline.revision = graph.timeline.revision.wrapping_add(1);
                graph.sample_pose();
            }
            ui.ctx().request_repaint();
        }
        if let Some((slot, source)) = wire {
            if let Some(src) = source {
                graph.connect(src, id, slot);
            } else {
                graph.disconnect(id, slot);
            }
        }
        if new_layer {
            let src = graph.add(Kind::Timeline, None);
            let slot = inputs
                .iter()
                .position(Option::is_none)
                .unwrap_or(inputs.len());
            if graph.connect(src, id, slot) {
                graph.activate_timeline(Some(id));
                edit = Some(src);
            }
        } else if toggle {
            graph.activate_timeline((!visible).then_some(id));
        }
        if let Some(key) = edit {
            graph.select_editor_timeline(key);
            request_panel(ui.ctx());
        }
    });
}
