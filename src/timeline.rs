//! Project clock and per-node animation channels. Seeking writes the same values
//! the property editor writes, so evaluation, export and all renderers agree.
mod bake;
pub(crate) use bake::request_fk_bake;
mod buttons;
mod curves;
mod editor;
mod merge;
pub(crate) use merge::{Layer, Mix, merge_controls};
mod panel;
mod selection;
use crate::keymap::Action as Shortcut;
pub(crate) use selection::KeyClipboard;
use selection::KeySelection;
mod sources;
mod transform;
use sources::Source;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) use buttons::{Buttons, node_controls, request_panel};

pub(crate) fn reveal_key(ctx: &Context, node: NodeId, path: Option<String>, frame: i32) {
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::unique("reveal animation key"),
            Mark { node, path, frame },
        )
    });
}

use crate::{
    Graph, NodeId, Studio,
    graph::{Kind, Node},
    ui::*,
};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MIN: i32 = -100_000;
const MAX: i32 = 1_000_000;
const GOLD: Color32 = Color32::from_rgb(255, 202, 92);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Interpolation {
    Constant,
    Linear,
    Bezier,
    #[default]
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Timeline {
    pub frame: i32,
    source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    editor: Option<NodeId>,
    pub(crate) start: i32,
    pub(crate) end: i32,
    pub(crate) fps: u32,
    looping: bool,
    auto_key: bool,
    interpolation: Interpolation,
    #[serde(skip)]
    revision: u64,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            frame: 1,
            source: Source::Project,
            editor: None,
            start: 1,
            end: 250,
            fps: 24,
            looping: true,
            auto_key: false,
            interpolation: Interpolation::default(),
            revision: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ShaderTime {
    pub frame: i32,
    pub seconds: f32,
}

impl From<Timeline> for ShaderTime {
    fn from(t: Timeline) -> Self {
        Self {
            frame: t.frame,
            seconds: t.seconds(),
        }
    }
}

impl Default for ShaderTime {
    fn default() -> Self {
        Timeline::default().into()
    }
}

impl Timeline {
    pub(crate) fn seconds(self) -> f32 {
        (self.frame - 1) as f32 / self.fps as f32
    }
}

type Value = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Keyframe {
    frame: i32,
    value: Value,
    interpolation: Interpolation,
    #[serde(default, skip_serializing_if = "curves::automatic")]
    handles: [curves::Handles; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ChannelId {
    node: NodeId,
    path: String,
    component: usize,
}

// Earlier projects stored English labels as identifiers.
fn read_path<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    Ok(String::deserialize(de)?
        .to_ascii_lowercase()
        .replace(' ', "_"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Track {
    // Older projects only exposed one RGB channel, Material base_color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rgb: Option<bool>,
    #[serde(deserialize_with = "read_path")]
    path: String,
    keys: Vec<Keyframe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rest: Option<Value>,
}

impl Track {
    fn rest(&self) -> Value {
        self.rest.unwrap_or_else(|| self.keys[0].value)
    }

    fn target(&self) -> Option<NodeId> {
        self.path.strip_prefix("weight_")?.parse().ok()
    }

    fn index(&self, frame: i32) -> Result<usize, usize> {
        self.keys.binary_search_by_key(&frame, |k| k.frame)
    }

    fn set(&mut self, key: Keyframe) {
        match self.index(key.frame) {
            Ok(i) => self.keys[i] = key,
            Err(i) => self.keys.insert(i, key),
        }
    }

    fn sample(&self, frame: i32) -> Value {
        self.sample_at(f64::from(frame))
    }

    fn sample_at(&self, frame: f64) -> Value {
        let i = self.keys.partition_point(|k| f64::from(k.frame) < frame);
        if i == self.keys.len() {
            return self.keys[i - 1].value;
        }
        if i == 0 || f64::from(self.keys[i].frame) == frame {
            return self.keys[i].value;
        }
        let mut value = [0.; 3];
        for (c, v) in value.iter_mut().enumerate().take(self.components()) {
            *v = self.segment(i - 1, c).value(frame) as f32;
        }
        value
    }
}

struct Channel {
    linkable: bool,
    rgb: bool,
    path: String,
    label: String,
    value: Value,
    range: std::ops::RangeInclusive<f32>,
}

fn channels(fields: Vec<crate::parameter::Field>) -> Vec<Channel> {
    use uv3d::parameters::Value as Param;
    fields
        .into_iter()
        .filter(|f| f.spec.animatable)
        .filter_map(|f| {
            let value = match f.value {
                Param::Float(x) => [x, 0., 0.],
                Param::Color(rgb) => rgb.map(f32::from),
                _ => return None,
            };
            let [lo, hi] = f.spec.limits?;
            Some(Channel {
                linkable: f.spec.linkable,
                rgb: matches!(f.spec.default, Param::Color(_)),
                path: f.spec.key,
                label: f.spec.label,
                value,
                range: lo as f32..=hi as f32,
            })
        })
        .collect()
}

fn properties(kind: &Kind) -> Vec<Channel> {
    channels(crate::parameter::settings_fields(kind))
}

impl Node {
    fn keyable(&self) -> Vec<Channel> {
        channels(self.parameter_fields())
    }

    pub(crate) fn remap_weight_keys(&mut self, mut remap: impl FnMut(NodeId) -> Option<NodeId>) {
        for tracks in std::iter::once(&mut self.tracks)
            .chain(self.timeline_tracks.values_mut().map(Arc::make_mut))
        {
            tracks.retain_mut(|track| {
                let Some(target) = track.target() else {
                    return true;
                };
                let Some(id) = remap(target) else {
                    return false;
                };
                if target != id {
                    track.path = format!("weight_{id}");
                }
                true
            });
        }
        self.timeline_tracks.retain(|_, tracks| !tracks.is_empty());
    }

    fn sample_keys(&mut self, frame: i32) {
        self.apply_tracks(Some(frame));
    }

    pub(crate) fn track_value(
        &self,
        spec: &uv3d::parameters::Descriptor,
        frame: Option<i32>,
    ) -> Option<uv3d::parameters::Value> {
        self.track_value_with_weights(spec, frame, None)
    }

    pub(crate) fn track_value_with_weights(
        &self,
        spec: &uv3d::parameters::Descriptor,
        frame: Option<i32>,
        weights: Option<&[merge::Contribution]>,
    ) -> Option<uv3d::parameters::Value> {
        use uv3d::parameters::Value as Param;
        let value = if let Some(mix) = &self.mix {
            mix.value(self, &spec.key, frame, weights)?
        } else {
            let track = self.tracks.iter().find(|t| t.path == spec.key)?;
            frame.map_or_else(|| track.rest(), |f| track.sample(f))
        };
        spec.constrained(match spec.default {
            Param::Color(_) => Param::Color(value.map(|x| x.round() as u8)),
            Param::Float(_) => Param::Float(value[0]),
            _ => return None,
        })
    }

    pub(crate) fn set_track_base(&mut self, key: &str, value: &uv3d::parameters::Value) -> bool {
        use uv3d::parameters::Value as Param;
        let base = match value {
            Param::Color(rgb) => rgb.map(f32::from),
            Param::Float(x) => [*x, 0., 0.],
            _ => return false,
        };
        if let Some(v) = self.mix.as_mut().and_then(|m| m.base.get_mut(key)) {
            *v = base;
        } else if let Some(track) = self.tracks.iter_mut().find(|t| t.path == key) {
            track.rest = Some(base);
        } else {
            return false;
        }
        true
    }

    pub(crate) fn apply_tracks(&mut self, frame: Option<i32>) {
        if self.tracks.is_empty() && self.mix.is_none() {
            return;
        }
        let values = self
            .parameter_fields()
            .into_iter()
            .filter_map(|f| {
                let value = self.track_value(&f.spec, frame)?;
                Some((f.spec.key, value))
            })
            .collect();
        self.apply_parameters(&values);
    }

    fn record(
        &mut self,
        mut channel: Channel,
        clock: Timeline,
        frame: i32,
        initial: Value,
        weights: Option<&merge::Weights>,
    ) {
        if !self.is_merge() {
            self.unmix_key(&mut channel, clock, frame, initial, weights);
        }
        let track = if let Some(track) = self
            .editor_tracks_mut(clock)
            .iter_mut()
            .find(|t| t.path == channel.path)
        {
            track
        } else {
            let rest = self
                .tracks
                .iter()
                .chain(
                    self.timeline_tracks
                        .values()
                        .flat_map(|tracks| tracks.iter()),
                )
                .find(|t| t.path == channel.path)
                .map_or(initial, Track::rest);
            self.add_editor_track(
                clock,
                Track {
                    rgb: (channel.rgb != (channel.path == "base_color")).then_some(channel.rgb),
                    path: channel.path,
                    keys: vec![],
                    rest: Some(rest),
                },
            )
        };
        if let Ok(i) = track.index(frame) {
            track.keys[i].value = channel.value;
        } else {
            track.set(Keyframe {
                frame,
                value: channel.value,
                interpolation: clock.interpolation,
                handles: Default::default(),
            });
        }
    }
}

impl Graph {
    pub(crate) fn validate_timeline(&self) -> Result<(), &'static str> {
        let t = self.timeline;
        if !(MIN..=MAX).contains(&t.frame)
            || t.start < MIN
            || t.end > MAX
            || t.start > t.end
            || !(1..=240).contains(&t.fps)
        {
            return Err("Invalid timeline range or frame rate.");
        }
        self.validate_sources()?;
        for node in self
            .nodes
            .iter()
            .filter(|n| !n.tracks.is_empty() || !n.timeline_tracks.is_empty())
        {
            let channels = node.keyable();
            for tracks in
                std::iter::once(&node.tracks).chain(node.timeline_tracks.values().map(Arc::as_ref))
            {
                for (i, track) in tracks.iter().enumerate() {
                    let Some(c) = channels.iter().find(|c| c.path == track.path) else {
                        return Err("Unknown animation property.");
                    };
                    let invalid = |value: Value| {
                        !c.range.contains(&value[0])
                            || if c.rgb {
                                value
                                    .iter()
                                    .any(|v| !c.range.contains(v) || v.fract() != 0.)
                            } else {
                                value[1..] != [0., 0.]
                            }
                    };
                    if track.keys.is_empty()
                        || (track.components() == 3) != c.rgb
                        || track.rest.is_some_and(invalid)
                        || tracks[..i].iter().any(|t| t.path == track.path)
                        || track.keys.windows(2).any(|p| p[0].frame >= p[1].frame)
                        || track.keys.iter().any(|key| {
                            !(MIN..=MAX).contains(&key.frame)
                                || !key.handles.iter().all(curves::Handles::valid)
                                || invalid(key.value)
                        })
                    {
                        return Err("Invalid animation keys.");
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn seek(&mut self, frame: i32) {
        self.timeline.frame = frame.clamp(MIN, MAX);
        self.timeline.revision = self.timeline.revision.wrapping_add(1);
        // A merge can appear after its animated objects in the node list.
        // Materialize its weights before evaluating any of the source poses.
        for node in self.nodes.iter_mut().filter(|n| n.is_merge()) {
            node.sample_keys(self.timeline.frame);
        }
        self.sample_pose();
    }

    fn sample_pose(&mut self) {
        let weights = self.mix_weights();
        for node in self.nodes.iter_mut().filter(|n| !n.is_merge()) {
            node.prepare_mix(weights.as_ref());
            node.sample_keys(self.timeline.frame);
        }
        self.refresh_parameters();
    }

    // Undo snapshots and the saved-project check ignore only the playhead
    // and values that follow it. An unkeyed manual edit is still an edit.
    pub(crate) fn same_animation_state(&self, other: &Self) -> bool {
        let a = self.timeline;
        let b = other.timeline;
        if (Timeline {
            frame: b.frame,
            revision: b.revision,
            ..a
        }) != b
            || self.nodes.len() != other.nodes.len()
            || self.containers != other.containers
        {
            return false;
        }
        if a.frame != b.frame
            && self
                .nodes
                .iter()
                .any(|n| !n.bindings.is_empty() || (n.is_merge() && !n.tracks.is_empty()))
        {
            let mut left = self.clone();
            let mut right = other.clone();
            left.seek(b.frame);
            right.seek(a.frame);
            return left.nodes == other.nodes && right.nodes == self.nodes;
        }
        let matches_at = |node: &Node, target: &Node, frame| {
            let mut n = node.clone();
            n.sample_keys(frame);
            &n == target
        };
        self.nodes.iter().zip(&other.nodes).all(|(left, right)| {
            left == right
                || (a.frame != b.frame
                    && (!left.tracks.is_empty() || left.mix.is_some())
                    && left.tracks == right.tracks
                    && matches_at(left, right, b.frame)
                    && matches_at(right, left, a.frame))
        })
    }

    pub(crate) fn key_node(&mut self, id: NodeId, path: Option<&str>, remove: bool) -> bool {
        let clock = self.timeline;
        let frame = self.key_frame(id);
        if (clock.muted() && !remove) || !(MIN..=MAX).contains(&frame) {
            return false;
        }
        let weights = self.mix_weights();
        let Some(node) = self.get_mut(id) else {
            return false;
        };
        let is_merge = node.is_merge();
        let mut changed = false;
        if remove {
            for track in node.editor_tracks_mut(clock) {
                if path.is_none_or(|p| {
                    p == track.path || p.to_ascii_lowercase().replace(' ', "_") == track.path
                }) && let Ok(i) = track.index(frame)
                {
                    track.keys.remove(i);
                    changed = true;
                }
            }
            if changed {
                node.prune_editor_tracks(clock);
                if is_merge || clock.editing_id() == clock.active_id() {
                    node.sample_keys(clock.frame);
                }
            }
        } else {
            for channel in node.keyable() {
                if !node.bindings.contains_key(&channel.path)
                    && path.map_or(
                        !channel.path.starts_with("pivot_") || matches!(node.kind, Kind::Addon(_)),
                        |p| p == channel.path || p == channel.label,
                    )
                {
                    let initial = channel.value;
                    node.record(channel, clock, frame, initial, weights.as_ref());
                    changed = true;
                }
            }
        }
        if changed && (remove || is_merge) {
            self.timeline.revision = self.timeline.revision.wrapping_add(1);
        }
        if changed && is_merge {
            if clock.active_id() == Some(id) {
                self.sample_pose();
            }
        } else if changed && self.active_merge().is_some() {
            self.seek(clock.frame);
        }
        changed
    }

    // Record a pose switch as one edit. Use the same editing take, retiming
    // and additive layer conversion as the property editor. Pin the previous
    // sample so a new switch doesn't interpolate back through earlier frames.
    // Return the destination ID if it is parked outside the viewport.
    pub(crate) fn record_snap(
        &mut self,
        before: &Graph,
        channels: &[(NodeId, &str)],
        explicit: bool,
    ) -> Result<Option<NodeId>, String> {
        let clock = self.timeline;
        if !explicit && (!clock.auto_key || clock.muted()) {
            return Ok(None);
        }
        if clock.muted() {
            return Err("Activate a timeline before recording a switch.".into());
        }
        let frame = self.source_key_frame();
        if !(MIN..=MAX).contains(&frame) {
            return Err("The retimed switch falls outside the supported frame range.".into());
        }
        let weights = self.mix_weights();
        for &(id, prefix) in channels {
            let node = self.get_mut(id).unwrap();
            let old = before.get(id).unwrap().keyable();
            for c in node.keyable() {
                if !c.path.starts_with(prefix) || node.bindings.contains_key(&c.path) {
                    continue;
                }
                let initial = if c.path == "influence" && before.get(id).unwrap().muted {
                    [0.; 3]
                } else {
                    old.iter().find(|p| p.path == c.path).unwrap().value
                };
                let path = c.path.clone();
                let track = node.editor_tracks(clock).iter().find(|t| t.path == path);
                let hold = (frame > MIN
                    && clock.frame > clock.start
                    && track.is_none_or(|t| t.index(frame - 1).is_err()))
                .then(|| {
                    let mut value = track.map_or(initial, |t| t.sample(frame - 1));
                    value[0] = value[0].clamp(*c.range.start(), *c.range.end());
                    value
                });
                node.record(c, clock, frame, initial, weights.as_ref());
                if let Some(value) = hold {
                    let track = node
                        .editor_tracks_mut(clock)
                        .iter_mut()
                        .find(|t| t.path == path)
                        .unwrap();
                    if track.sample(frame - 1) != value {
                        track.set(Keyframe {
                            frame: frame - 1,
                            value,
                            interpolation: Interpolation::Constant,
                            handles: Default::default(),
                        });
                    }
                }
            }
        }
        // The entire switch is already keyed. Suppress the frame's regular
        // Auto Key pass, which would otherwise record the same changes twice.
        self.timeline.revision = self.timeline.revision.wrapping_add(1);
        if weights.is_some() {
            self.sample_pose();
            return Ok(None);
        }
        Ok(clock
            .editing_id()
            .filter(|&id| Some(id) != clock.active_id()))
    }

    fn adjacent_key(&self, forward: bool) -> Option<i32> {
        let frame = self.timeline.frame;
        self.nodes
            .iter()
            .flat_map(|n| n.editor_tracks(self.timeline))
            .filter_map(|t| {
                let i = t.keys.partition_point(|k| {
                    if forward {
                        k.frame <= frame
                    } else {
                        k.frame < frame
                    }
                });
                t.keys
                    .get(if forward { i } else { i.checked_sub(1)? })
                    .map(|k| k.frame)
            })
            .min_by_key(|key| key.abs_diff(frame))
    }
}

#[derive(Default)]
pub(crate) struct Playback {
    bake: Option<bake::Dialog>,
    transform: Option<transform::KeyTransform>,
    graphs: std::collections::HashMap<u32, editor::View>,
    reverse: bool,
    started: Option<(f64, i32, u32)>,
    selection: KeySelection,
    drag: Option<Drag>,
}

impl Playback {
    pub(crate) fn clear_editor_selection(&mut self) {
        self.graphs.clear();
        self.selection.clear();
        self.drag = None;
    }
}

#[derive(Clone, PartialEq, Default)]
struct Mark {
    node: NodeId,
    path: Option<String>,
    frame: i32,
}
impl Mark {
    fn includes(&self, track: &Track) -> bool {
        self.path.as_ref().is_none_or(|p| p == &track.path) && track.index(self.frame).is_ok()
    }
}

struct Drag {
    mark: Mark,
    to: i32,
    copy: bool,
}

pub(crate) struct Snapshot {
    revision: u64,
    transforming: bool,
    values: std::collections::HashMap<NodeId, Vec<Channel>>,
}

impl Studio {
    pub(crate) fn jump(&mut self, frame: i32) {
        self.playback.started = None;
        self.graph.seek(frame);
    }

    fn toggle_play(&mut self, ctx: &Context) {
        self.play(ctx, false);
    }

    fn play(&mut self, ctx: &Context, reverse: bool) {
        if self.playback.started.take().is_none() {
            self.playback.reverse = reverse;
            let t = self.graph.timeline;
            if reverse && (t.frame <= t.start || t.frame > t.end) {
                self.graph.seek(t.end);
            } else if !reverse && (t.frame < t.start || t.frame >= t.end) {
                self.graph.seek(t.start)
            }
            self.playback.started = Some((ctx.input(|i| i.time), self.graph.timeline.frame, t.fps));
        }
        ctx.request_repaint();
    }

    pub(crate) fn advance_timeline(&mut self, ctx: &Context) {
        if self.project.pending.is_some() || self.placing_nodes() || self.objects.busy() {
            self.playback.started = None;
        }
        let Some((start, frame, fps)) = self.playback.started else {
            return;
        };
        let t = self.graph.timeline;
        let now = ctx.input(|i| i.time);
        if fps != t.fps {
            self.playback.started = Some((now, t.frame, t.fps));
            ctx.request_repaint();
            return;
        }
        let elapsed = (now - start).max(0.) * fps as f64;
        let reverse = self.playback.reverse;
        let offset = i64::from(if reverse {
            t.end - frame
        } else {
            frame - t.start
        }) + elapsed.floor() as i64;
        let length = i64::from(t.end - t.start + 1);
        let next = if !t.looping && offset >= length - 1 {
            self.playback.started = None;
            if reverse { t.start } else { t.end }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                (1. - elapsed.fract()) / fps as f64,
            ));
            let step = offset.rem_euclid(length) as i32;
            if reverse {
                t.end - step
            } else {
                t.start + step
            }
        };
        if next != t.frame {
            self.graph.seek(next)
        }
    }

    pub(crate) fn time_shortcuts(&mut self, ctx: &Context, over: bool) {
        let t = self.graph.timeline;
        if Shortcut::Play.take(ctx) {
            self.toggle_play(ctx);
        } else if Shortcut::Reverse.take(ctx) {
            self.play(ctx, true);
        }
        let jump = if Shortcut::FirstFrame.presses(ctx) > 0 {
            Some(t.start)
        } else if Shortcut::LastFrame.presses(ctx) > 0 {
            Some(t.end)
        } else if Shortcut::PrevFrame.presses(ctx) > 0 {
            Some(t.frame - 1)
        } else if Shortcut::NextFrame.presses(ctx) > 0 {
            Some(t.frame + 1)
        } else if Shortcut::NextKey.presses(ctx) > 0 {
            self.graph.adjacent_key(true)
        } else if Shortcut::PrevKey.presses(ctx) > 0 {
            self.graph.adjacent_key(false)
        } else {
            None
        };
        if let Some(frame) = jump {
            self.jump(frame);
        }
        if over {
            self.key_selection_shortcuts(ctx);
        }
    }

    pub(crate) fn before_keys(&self) -> Option<Snapshot> {
        (self.graph.timeline.auto_key
            && !self.graph.timeline.muted()
            && self.playback.started.is_none()
            && !self.placing_nodes())
        .then(|| Snapshot {
            revision: self.graph.timeline.revision,
            transforming: self.objects.busy(),
            values: self
                .graph
                .nodes
                .iter()
                .map(|n| {
                    (
                        n.id,
                        n.keyable()
                            .into_iter()
                            .filter(|c| !n.bindings.contains_key(&c.path))
                            .collect(),
                    )
                })
                .collect(),
        })
    }

    // Viewport transforms may live downstream of the active source. Use
    // the same target as G/R/S and make the initial pose keyable, too.
    pub(crate) fn key_viewport(&mut self, ctx: &Context) {
        if self.graph.timeline.muted() {
            return;
        }
        let Some(remove) = buttons::key_shortcut(ctx) else {
            return;
        };
        self.playback.started = None;
        for &id in &self.selected {
            let Some(n) = self.graph.get(id) else {
                continue;
            };
            let target = if matches!(n.kind, Kind::Transform(_) | Kind::Bone(_)) {
                id
            } else if let Some(transform) = self.graph.matching_transform(id, None) {
                transform.id
            } else if !remove && n.mesh() && n.visible {
                let output = self.graph.add_transform(id, Default::default(), None);
                self.graph.get_mut(output).unwrap().viewport_transform = true;
                output
            } else {
                continue;
            };
            if self.graph.key_node(target, None, remove) {
                reveal_key(ctx, target, None, self.graph.key_frame(target));
            }
        }
    }

    fn key_selected(&mut self, remove: bool) -> bool {
        self.playback.started = None;
        let mut any = false;
        for &id in &self.selected {
            any |= self.graph.key_node(id, None, remove);
        }
        any
    }

    pub(crate) fn finish_keys(&mut self, ctx: &Context, before: Option<Snapshot>, allow_key: bool) {
        let clock = self.graph.timeline;
        if clock.auto_key
            && !clock.muted()
            && let Some(snapshot) = before
            && snapshot.revision == clock.revision
        {
            let mut recorded = false;
            let weights = self.graph.mix_weights();
            let source_frame = self.graph.source_key_frame();
            for node in &mut self.graph.nodes {
                let frame = if node.is_merge() {
                    clock.frame
                } else {
                    source_frame
                };
                if !(MIN..=MAX).contains(&frame) {
                    continue;
                }
                let default_transform;
                let old = if let Some(values) = snapshot.values.get(&node.id) {
                    values
                } else if node.viewport_transform
                    || (snapshot.transforming && matches!(node.kind, Kind::Transform(_)))
                {
                    default_transform = properties(&Kind::Transform(Default::default()));
                    &default_transform
                } else {
                    continue;
                };
                if old.is_empty() {
                    continue;
                }
                for c in node.keyable() {
                    if node.bindings.contains_key(&c.path) {
                        continue;
                    }
                    if let Some(previous) =
                        old.iter().find(|o| o.path == c.path && o.value != c.value)
                    {
                        node.record(c, clock, frame, previous.value, weights.as_ref());
                        recorded = true;
                    }
                }
            }
            if recorded && self.graph.active_merge().is_some() {
                self.graph.seek(clock.frame);
            }
        }
        if allow_key
            && let Some(remove) = buttons::key_shortcut(ctx)
            && self.key_selected(remove)
            && let Some(&node) = self.selected.last()
        {
            reveal_key(ctx, node, None, self.graph.key_frame(node));
        }
        if let Some(id) =
            ctx.data_mut(|d| d.remove_temp::<NodeId>(Id::unique("edited merge weight")))
            && self.graph.timeline.active_id() == Some(id)
        {
            self.graph.sample_pose();
        }
        if let Some(mark) =
            ctx.data_mut(|d| d.remove_temp::<Mark>(Id::unique("reveal animation key")))
        {
            if self.has_panel(crate::Editor::Curves) {
                self.select_key(Some(mark));
                for view in self.playback.graphs.values_mut() {
                    view.fit();
                }
            } else {
                self.show_timeline();
            }
            ctx.request_repaint();
        }
        if buttons::take_panel(ctx) {
            self.show_timeline();
            ctx.request_repaint();
        }
        if ctx
            .data_mut(|d| d.remove_temp::<bool>(Id::unique("timeline node play")))
            .is_some()
        {
            self.toggle_play(ctx);
        }
        if ctx
            .data_mut(|d| d.remove_temp::<bool>(Id::unique("timeline stop")))
            .is_some()
        {
            self.playback.started = None;
        }
        self.playback.selection.retain_valid(&self.graph);
    }
}
