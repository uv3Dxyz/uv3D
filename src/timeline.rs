//! Project clock and per-node animation channels. Seeking writes the same values
//! the property editor writes, so evaluation, export and all renderers agree.
mod buttons;
mod panel;
#[cfg(test)]
mod tests;
pub(crate) use buttons::{Buttons, node_controls, request_panel};

use crate::{
    Graph, NodeId, Studio,
    geometry::Primitive,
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
    #[default]
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Timeline {
    pub frame: i32,
    start: i32,
    end: i32,
    fps: u32,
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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Track {
    path: String,
    keys: Vec<Keyframe>,
}

impl Track {
    fn target(&self) -> Option<NodeId> {
        self.path.strip_prefix("Weight ")?.parse().ok()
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
        let i = match self.index(frame) {
            Ok(i) => return self.keys[i].value,
            Err(0) => return self.keys[0].value,
            Err(i) if i == self.keys.len() => return self.keys[i - 1].value,
            Err(i) => i,
        };
        let (a, b) = (self.keys[i - 1], self.keys[i]);
        let t = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
        let t = match a.interpolation {
            Interpolation::Constant => return a.value,
            Interpolation::Linear => t,
            Interpolation::Smooth => t * t * (3. - 2. * t),
        };
        std::array::from_fn(|j| (a.value[j] as f64 * (1. - t) + b.value[j] as f64 * t) as f32)
    }
}

struct Channel {
    path: String,
    value: Value,
    range: std::ops::RangeInclusive<f32>,
}

// One mapping for both immutable reads and mutable sampling. No copies of
// unrelated meshes, sculpt data or shader trees while recording.
macro_rules! channels {
    ($kind:expr, $scalar:ident, $color:ident) => {
        match $kind {
            Kind::Transform(t) | Kind::Bone(t) => {
                for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                    $scalar!(format!("Translation {axis}"), t.translation[i]);
                    $scalar!(format!("Rotation {axis}"), t.rotation[i]);
                    $scalar!(format!("Scale {axis}"), t.scale[i]);
                    $scalar!(format!("Pivot Location {axis}"), t.pivot[i]);
                    $scalar!(format!("Pivot Rotation {axis}"), t.pivot_rotation[i]);
                }
            }
            Kind::Source(Primitive::Cube { size }) => {
                $scalar!("Size", *size, f32::from_bits(1)..=f32::MAX)
            }
            Kind::Source(Primitive::Tube(t)) => {
                $scalar!("Radius", t.radius, f32::from_bits(1)..=f32::MAX);
                $scalar!("Tube radius", t.thickness, f32::from_bits(1)..=f32::MAX);
                if t.q > 0 {
                    $scalar!("Depth", t.height);
                }
            }
            Kind::Material(m) => {
                $color!("Base color", m.color);
                $scalar!("Metallic", m.metallic, 0.0..=1.);
                $scalar!("Roughness", m.roughness, 0.0..=1.);
            }
            Kind::LoopCut(c) => $scalar!("Slide", c.slide, -0.99..=0.99),
            Kind::Extrude(e) => $scalar!("Distance", e.distance),
            Kind::ExtrudeCurve { distance, .. } => $scalar!("Distance", *distance),
            Kind::Inset(s) => {
                $scalar!("Thickness", s.thickness, 0.0..=f32::MAX);
                $scalar!("Depth", s.depth);
            }
            Kind::Bevel(b) => $scalar!("Width", b.width, 0.0..=f32::MAX),
            Kind::Solidify(s) => {
                $scalar!("Thickness", s.thickness);
                $scalar!("Offset", s.offset, -1.0..=1.);
            }
            Kind::SmoothMesh(s) => $scalar!("Factor", s.factor),
            Kind::PokeFaces(p) => $scalar!("Offset", p.offset, -1000.0..=1000.),
            Kind::Merge(m) => $scalar!("Distance", m.distance, 0.0..=f32::MAX),
            Kind::Dissolve(d) => $scalar!("Max angle", d.angle, 0.0..=180.),
            Kind::TrisToQuads(q) => {
                $scalar!("Face Angle", q.face_angle, 0.0..=180.);
                $scalar!("Shape Angle", q.shape_angle, 0.0..=90.);
            }
            _ => {}
        }
    };
}

fn properties(kind: &Kind) -> Vec<Channel> {
    let mut list = Vec::new();
    macro_rules! scalar {
        ($name:expr,$v:expr) => {
            scalar!($name, $v, f32::MIN..=f32::MAX)
        };
        ($name:expr,$v:expr,$range:expr) => {
            list.push(Channel {
                path: $name.into(),
                value: [$v, 0., 0.],
                range: $range,
            })
        };
    }
    macro_rules! color {
        ($name:expr,$v:expr) => {
            list.push(Channel {
                path: $name.into(),
                value: $v.map(f32::from),
                range: 0.0..=255.,
            })
        };
    }
    channels!(kind, scalar, color);
    list
}

impl Node {
    fn keyable(&self) -> Vec<Channel> {
        let (mix, default) = match &self.kind {
            Kind::BoneDeform(s) => (&s.mix, 1.),
            Kind::BlendShape(s) => (&s.mix, 0.),
            _ => return properties(&self.kind),
        };
        self.inputs
            .iter()
            .skip(1)
            .flatten()
            .map(|&id| Channel {
                path: format!("Weight {id}"),
                value: [mix.weight(id, default), 0., 0.],
                range: 0.0..=1.,
            })
            .collect()
    }

    pub(crate) fn remap_weight_keys(&mut self, mut remap: impl FnMut(NodeId) -> Option<NodeId>) {
        self.tracks.retain_mut(|track| {
            let Some(target) = track.target() else {
                return true;
            };
            let Some(id) = remap(target) else {
                return false;
            };
            if target != id {
                track.path = format!("Weight {id}");
            }
            true
        });
    }

    fn sample_keys(&mut self, frame: i32) {
        if self.tracks.is_empty() {
            return;
        }
        let default = f32::from(self.bone_deform());
        if let Some(mix) = self.kind.target_mix_mut() {
            for track in &self.tracks {
                if let Some(id) = track.target() {
                    let value = track.sample(frame)[0];
                    if value == default {
                        mix.weights.remove(&id);
                    } else {
                        mix.weights.insert(id, value);
                    }
                }
            }
            return;
        }
        let sample = |path: &str| {
            self.tracks
                .iter()
                .find(|t| t.path == path)
                .map(|t| t.sample(frame))
        };
        macro_rules! scalar {
            ($name:expr,$v:expr $(,$range:expr)?) => {
                if let Some(value) = sample(&$name) {
                    $v = value[0];
                }
            };
        }
        macro_rules! color {
            ($name:expr,$v:expr) => {
                if let Some(value) = sample($name) {
                    $v = value.map(|c| c.round() as u8);
                }
            };
        }
        let before = if let Kind::Material(m) = self.kind {
            Some(m)
        } else {
            None
        };
        channels!(&mut self.kind, scalar, color);
        if let Kind::Material(m) = self.kind
            && before != Some(m)
            && let Some(tree) = &mut self.shader
        {
            Arc::make_mut(tree).sync_surface(m);
        }
    }

    fn record(&mut self, channel: Channel, clock: Timeline) {
        let track = if let Some(track) = self.tracks.iter_mut().find(|t| t.path == channel.path) {
            track
        } else {
            self.tracks.push(Track {
                path: channel.path,
                keys: vec![],
            });
            self.tracks.last_mut().unwrap()
        };
        let interpolation = track
            .index(clock.frame)
            .map_or(clock.interpolation, |i| track.keys[i].interpolation);
        track.set(Keyframe {
            frame: clock.frame,
            value: channel.value,
            interpolation,
        });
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
        for node in self.nodes.iter().filter(|n| !n.tracks.is_empty()) {
            let channels = node.keyable();
            for (i, track) in node.tracks.iter().enumerate() {
                let Some(c) = channels.iter().find(|c| c.path == track.path) else {
                    return Err("Unknown animation property.");
                };
                if track.keys.is_empty()
                    || node.tracks[..i].iter().any(|t| t.path == track.path)
                    || track.keys.windows(2).any(|p| p[0].frame >= p[1].frame)
                    || track.keys.iter().any(|key| {
                        !(MIN..=MAX).contains(&key.frame)
                            || !c.range.contains(&key.value[0])
                            || !key.value.iter().all(|v| v.is_finite())
                            || if track.path == "Base color" {
                                key.value
                                    .iter()
                                    .any(|v| !c.range.contains(v) || v.fract() != 0.)
                            } else {
                                key.value[1..] != [0., 0.]
                            }
                    })
                {
                    return Err("Invalid animation keys.");
                }
            }
        }
        Ok(())
    }

    pub(crate) fn seek(&mut self, frame: i32) {
        self.timeline.frame = frame.clamp(MIN, MAX);
        self.timeline.revision = self.timeline.revision.wrapping_add(1);
        for node in &mut self.nodes {
            node.sample_keys(self.timeline.frame);
        }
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
        {
            return false;
        }
        let matches_at = |node: &Node, target: &Node, frame| {
            let mut n = node.clone();
            n.sample_keys(frame);
            &n == target
        };
        self.nodes.iter().zip(&other.nodes).all(|(left, right)| {
            left == right
                || (a.frame != b.frame
                    && !left.tracks.is_empty()
                    && left.tracks == right.tracks
                    && matches_at(left, right, b.frame)
                    && matches_at(right, left, a.frame))
        })
    }

    pub(crate) fn key_node(&mut self, id: NodeId, path: Option<&str>, remove: bool) -> bool {
        let clock = self.timeline;
        let Some(node) = self.get_mut(id) else {
            return false;
        };
        let mut changed = false;
        if remove {
            for track in &mut node.tracks {
                if path.is_none_or(|p| p == track.path)
                    && let Ok(i) = track.index(clock.frame)
                {
                    track.keys.remove(i);
                    changed = true;
                }
            }
            if changed {
                node.tracks.retain(|t| !t.keys.is_empty());
                node.sample_keys(clock.frame);
                self.timeline.revision = self.timeline.revision.wrapping_add(1);
            }
        } else {
            for channel in node.keyable() {
                if path.map_or(!channel.path.starts_with("Pivot "), |p| p == channel.path) {
                    node.record(channel, clock);
                    changed = true;
                }
            }
        }
        changed
    }

    fn adjacent_key(&self, forward: bool) -> Option<i32> {
        let frame = self.timeline.frame;
        self.nodes
            .iter()
            .flat_map(|n| &n.tracks)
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
    reverse: bool,
    started: Option<(f64, i32, u32)>,
    selection: Option<Mark>,
    drag: Option<Drag>,
}

#[derive(Clone, PartialEq)]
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

impl Graph {
    fn edit_mark(&mut self, mark: &Mark, to: Option<i32>, copy: bool) -> bool {
        let Some(node) = self.get_mut(mark.node) else {
            return false;
        };
        let mut changed = false;
        for track in &mut node.tracks {
            if mark.includes(track) {
                let i = track.index(mark.frame).unwrap();
                let mut key = if copy {
                    track.keys[i]
                } else {
                    track.keys.remove(i)
                };
                if let Some(frame) = to {
                    key.frame = frame.clamp(MIN, MAX);
                    track.set(key);
                }
                changed = true;
            }
        }
        node.tracks.retain(|t| !t.keys.is_empty());
        if changed {
            self.seek(to.unwrap_or(self.timeline.frame));
        }
        changed
    }
}

pub(crate) struct Snapshot {
    revision: u64,
    transforming: bool,
    values: std::collections::HashMap<NodeId, Vec<Channel>>,
}

impl Studio {
    fn jump(&mut self, frame: i32) {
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
        if ctx.input(|i| pressed_once(i, Key::Space, Modifiers::NONE)) {
            self.toggle_play(ctx);
        } else if ctx.input(|i| pressed_once(i, Key::Space, Modifiers::SHIFT)) {
            self.play(ctx, true);
        }
        let jump = ctx.input(|i| {
            if i.modifiers.shift_only() {
                if i.key_pressed(Key::ArrowLeft) {
                    return Some(t.start);
                }
                if i.key_pressed(Key::ArrowRight) {
                    return Some(t.end);
                }
            }
            if i.modifiers.is_none() {
                if i.key_pressed(Key::ArrowLeft) {
                    return Some(t.frame - 1);
                }
                if i.key_pressed(Key::ArrowRight) {
                    return Some(t.frame + 1);
                }
                if i.key_pressed(Key::ArrowUp) {
                    return self.graph.adjacent_key(true);
                }
                if i.key_pressed(Key::ArrowDown) {
                    return self.graph.adjacent_key(false);
                }
            }
            None
        });
        if let Some(frame) = jump {
            self.jump(frame);
        }
        if over
            && ctx.input(|i| i.key_pressed(Key::Delete) || pressed_once(i, Key::X, Modifiers::NONE))
            && let Some(mark) = self.playback.selection.take()
        {
            self.playback.started = None;
            self.graph.edit_mark(&mark, None, false);
        }
    }

    pub(crate) fn before_keys(&self) -> Option<Snapshot> {
        (self.graph.timeline.auto_key && self.playback.started.is_none() && !self.placing_nodes())
            .then(|| Snapshot {
                revision: self.graph.timeline.revision,
                transforming: self.objects.busy(),
                values: self
                    .graph
                    .nodes
                    .iter()
                    .map(|n| (n.id, n.keyable()))
                    .collect(),
            })
    }

    // Viewport transforms may live downstream of the active source. Use
    // the same target as G/R/S and make the initial pose keyable, too.
    pub(crate) fn key_viewport(&mut self, ctx: &Context) {
        let Some(remove) = buttons::key_shortcut(ctx) else {
            return;
        };
        self.playback.started = None;
        let mut keyed = false;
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
            keyed |= self.graph.key_node(target, None, remove);
        }
        if keyed {
            request_panel(ctx);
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
            && let Some(snapshot) = before
            && snapshot.revision == clock.revision
        {
            for node in &mut self.graph.nodes {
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
                    if old.iter().any(|o| o.path == c.path && o.value != c.value) {
                        node.record(c, clock);
                    }
                }
            }
        }
        if allow_key
            && let Some(remove) = buttons::key_shortcut(ctx)
            && self.key_selected(remove)
        {
            request_panel(ctx);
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
        if self.playback.selection.as_ref().is_some_and(|mark| {
            !self
                .graph
                .get(mark.node)
                .is_some_and(|n| n.tracks.iter().any(|t| mark.includes(t)))
        }) {
            self.playback.selection = None;
        }
    }
}
