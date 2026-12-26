//! Modal key transforms shared by the Timeline and Graph Editor. Each preview
//! is rebuilt from the original tracks, including any keys it passes over.
use super::*;
use crate::keymap::Action as Shortcut;
use curves::Point;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Move,
    Scale,
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Both,
    Time,
    Value,
}

#[derive(Clone, Copy, PartialEq)]
struct Change {
    offset: Point,
    scale: Point,
}

impl Change {
    const IDENTITY: Self = Self {
        offset: [0.; 2],
        scale: [1.; 2],
    };
}

struct SourceNode {
    node: Node,
    // Only selected properties are transformed. Keep the limits from the
    // same channel definitions used by sampling and the property controls.
    channels: Vec<(usize, std::ops::RangeInclusive<f32>)>,
}

pub(super) struct KeyTransform {
    tool: Tool,
    graph_editor: bool,
    axis: Axis,
    area: Rect,
    start: Pos2,
    pointer: Pos2,
    units: Point,
    pivot: Point,
    anchor: Pos2,
    frames: [i32; 2],
    original: Vec<SourceNode>,
    selection: KeySelection,
    input: String,
    change: Change,
}

impl KeyTransform {
    fn begin(
        app: &Studio,
        tool: Tool,
        area: Rect,
        graph_editor: bool,
        mouse: Pos2,
        point: impl Fn(Pos2) -> Point,
    ) -> Option<Self> {
        let selection = &app.playback.selection;
        let clock = app.graph.timeline;
        let mut original = Vec::new();
        let mut frames = [MAX, MIN];
        let mut values = [f64::INFINITY, f64::NEG_INFINITY];
        for (&id, paths) in &selection.keys {
            let Some(node) = app.graph.get(id) else {
                continue;
            };
            let fields = node.keyable();
            let mut channels = Vec::new();
            for (index, track) in node.editor_tracks(clock).iter().enumerate() {
                let Some(selected) = paths.get(&track.path) else {
                    continue;
                };
                let Some(field) = fields.iter().find(|f| f.path == track.path) else {
                    continue;
                };
                for key in track.keys.iter().filter(|k| selected.contains(&k.frame)) {
                    frames[0] = frames[0].min(key.frame);
                    frames[1] = frames[1].max(key.frame);
                    for &value in &key.value[..track.components()] {
                        values[0] = values[0].min(value as f64);
                        values[1] = values[1].max(value as f64);
                    }
                }
                channels.push((index, field.range.clone()));
            }
            if !channels.is_empty() {
                original.push(SourceNode {
                    node: node.clone(),
                    channels,
                });
            }
        }
        if frames[0] > frames[1] {
            return None;
        }
        let pivot = if graph_editor {
            [
                f64::from(frames[0] + frames[1]) / 2.,
                (values[0] + values[1]) / 2.,
            ]
        } else {
            [clock.frame as f64, 0.]
        };
        let a = point(area.min);
        let b = point(area.max);
        let units = [
            (b[0] - a[0]) / area.width() as f64,
            (b[1] - a[1]) / area.height() as f64,
        ];
        let anchor = pos2(
            area.left() + ((pivot[0] - a[0]) / units[0]) as f32,
            if graph_editor {
                area.top() + ((pivot[1] - a[1]) / units[1]) as f32
            } else {
                mouse.y
            },
        );
        Some(Self {
            tool,
            graph_editor,
            area,
            start: mouse,
            pointer: mouse,
            units,
            pivot,
            anchor,
            axis: if graph_editor { Axis::Both } else { Axis::Time },
            frames,
            original,
            selection: selection.clone(),
            input: String::new(),
            change: Change::IDENTITY,
        })
    }

    fn input(&mut self, input: &InputState) {
        if let Some(pos) = input.pointer.latest_pos() {
            self.pointer = pos;
        }
        let text = input.events.iter().any(|e| matches!(e, Event::Text(_)));
        for e in &input.events {
            match e {
                Event::Text(s) | Event::Paste(s) => {
                    if self.input.len() + s.len() <= 64
                        && s.chars().all(|c| "0123456789.,-−+*/() ".contains(c))
                    {
                        self.input.push_str(s);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if !modifiers.command && !modifiers.ctrl && !modifiers.alt => match key {
                    Key::X | Key::Y if self.graph_editor && !repeat => {
                        let axis = if *key == Key::X {
                            Axis::Time
                        } else {
                            Axis::Value
                        };
                        self.axis = if self.axis == axis { Axis::Both } else { axis };
                    }
                    Key::Backspace => {
                        self.input.pop();
                    }
                    Key::Delete => self.input.clear(),
                    _ if !text && self.input.len() < 64 => {
                        let s = key.symbol_or_name();
                        if s.chars().count() == 1 && "0123456789.,-−+*/()".contains(s) {
                            self.input.push_str(s);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }

    fn change(&self, precise: bool) -> Option<Change> {
        let number = if self.input.is_empty() {
            None
        } else {
            Some(evaluate_number(&self.input)?)
        };
        let delta = self.pointer - self.start;
        let speed = if precise { 0.1 } else { 1. };
        let mut change = Change::IDENTITY;
        match self.tool {
            Tool::Move => {
                if self.axis != Axis::Value {
                    change.offset[0] = number
                        .unwrap_or(delta.x as f64 * self.units[0] * speed)
                        .round()
                        .clamp((MIN - self.frames[0]) as f64, (MAX - self.frames[1]) as f64);
                }
                if self.axis != Axis::Time {
                    change.offset[1] = match number {
                        Some(value) if self.axis == Axis::Value => value,
                        Some(_) => 0.,
                        None => delta.y as f64 * self.units[1] * speed,
                    };
                }
            }
            Tool::Scale => {
                let from = self.start - self.anchor;
                let to = self.pointer - self.anchor;
                let ratio = match self.axis {
                    Axis::Time if from.x.abs() >= 5. => to.x / from.x,
                    Axis::Value if from.y.abs() >= 5. => to.y / from.y,
                    Axis::Both if from.length() >= 5. => {
                        let sign = if to.dot(from) < 0. { -1. } else { 1. };
                        sign * to.length() / from.length()
                    }
                    // Starting directly on the pivot still gives a usable gesture.
                    Axis::Value => 1. - delta.y / 100.,
                    _ => 1. + delta.x / 100.,
                };
                let factor = number
                    .unwrap_or(1. + (ratio as f64 - 1.) * speed)
                    .clamp(-1e9, 1e9);
                if self.axis != Axis::Value {
                    change.scale[0] = factor;
                }
                if self.axis != Axis::Time {
                    change.scale[1] = factor;
                }
            }
        }
        Some(change)
    }

    fn preview(&mut self, app: &mut Studio, change: Change) {
        if self.change == change {
            return;
        }
        self.change = change;
        let clock = app.graph.timeline;
        let mut selection = KeySelection::default();
        for src in &self.original {
            let id = src.node.id;
            let Some(node) = app.graph.get_mut(id) else {
                continue;
            };
            if change == Change::IDENTITY {
                node.clone_from(&src.node);
                continue;
            }
            let tracks = node.editor_tracks_mut(clock);
            for (index, range) in &src.channels {
                let original = &src.node.editor_tracks(clock)[*index];
                let chosen = &self.selection.keys[&id][&original.path];
                let mut fixed = BTreeMap::new();
                let mut moving = Vec::new();
                for &k in &original.keys {
                    if chosen.contains(&k.frame) {
                        moving.push(k);
                    } else {
                        fixed.insert(k.frame, k);
                    }
                }
                if change.scale[0] < 0. {
                    moving.reverse();
                    // Interpolation belongs to the segment after a key. On
                    // reversal the other endpoint starts that segment.
                    if moving.len() > 1 {
                        let end = moving[0].interpolation;
                        for i in 1..moving.len() {
                            moving[i - 1].interpolation = moving[i].interpolation;
                        }
                        moving.last_mut().unwrap().interpolation = end;
                    }
                }
                let targets = target_frames(&moving, self.pivot[0], change);
                for (mut key, frame) in moving.into_iter().zip(targets) {
                    if let Some(mark) = &self.selection.active
                        && mark.node == id
                        && mark.frame == key.frame
                        && mark.path.as_ref().is_none_or(|p| p == &original.path)
                    {
                        selection.active = Some(Mark {
                            frame,
                            ..mark.clone()
                        });
                    }
                    key.frame = frame;
                    for c in 0..original.components() {
                        let y = key.value[c] as f64;
                        let v = if change.scale[1] == 1. {
                            y
                        } else {
                            self.pivot[1] + (y - self.pivot[1]) * change.scale[1]
                        };
                        let v = (v + change.offset[1])
                            .clamp(*range.start() as f64, *range.end() as f64);
                        key.value[c] = if original.components() == 3 {
                            v.round() as f32
                        } else {
                            v as f32
                        };
                        key.handles[c].scale(change.scale);
                    }
                    selection.insert(id, &original.path, frame);
                    fixed.insert(frame, key);
                }
                tracks[*index].keys = fixed.into_values().collect();
            }
            if clock.active_id() == clock.editing_id() || node.mix.is_some() {
                node.sample_keys(clock.frame);
            }
        }
        if self.original.iter().any(|src| src.node.is_merge()) {
            app.graph.seek(clock.frame);
        } else {
            app.graph.refresh_parameters();
        }
        app.playback.selection = if change == Change::IDENTITY {
            self.selection.clone()
        } else {
            selection
        };
    }

    fn cancel(self, app: &mut Studio) {
        let restore_mix = self.original.iter().any(|src| src.node.is_merge());
        for src in self.original {
            if let Some(node) = app.graph.get_mut(src.node.id) {
                *node = src.node;
            }
        }
        if restore_mix {
            app.graph.seek(app.graph.timeline.frame);
        }
        app.playback.selection = self.selection;
    }
}

// Quantize to whole frames from the pivot outwards. A tight scale must not
// silently discard two selected keys that round to the same frame.
fn target_frames(keys: &[Keyframe], pivot: f64, change: Change) -> Vec<i32> {
    let count = keys.len();
    let mut frames: Vec<_> = keys
        .iter()
        .map(|k| {
            let x = pivot + (k.frame as f64 - pivot) * change.scale[0] + change.offset[0];
            x.round().clamp(MIN as f64, MAX as f64) as i32
        })
        .collect();
    if count <= 1 {
        return frames;
    }
    let center = keys
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a.frame as f64 - pivot)
                .abs()
                .total_cmp(&(b.frame as f64 - pivot).abs())
        })
        .unwrap()
        .0;
    frames[center] = frames[center].clamp(MIN + center as i32, MAX - (count - center - 1) as i32);
    for i in (0..center).rev() {
        frames[i] = frames[i].clamp(MIN + i as i32, frames[i + 1] - 1);
    }
    for i in center + 1..count {
        frames[i] = frames[i].clamp(frames[i - 1] + 1, MAX - (count - i - 1) as i32);
    }
    frames
}

impl Studio {
    pub(super) fn begin_key_transform(
        &mut self,
        ui: &Ui,
        area: Rect,
        graph_editor: bool,
        point: impl Fn(Pos2) -> Point,
    ) {
        if !ui.is_enabled()
            || !crate::keymap::search::hot(ui, area)
            || self.playback.transform.is_some()
            || ui.ctx().egui_wants_keyboard_input()
            || Popup::is_any_open(ui.ctx())
        {
            return;
        }
        let Some(mouse) = ui.input(|i| i.pointer.hover_pos().filter(|_| !i.pointer.any_down()))
        else {
            return;
        };
        let tool = if Shortcut::MoveKeys.take(ui.ctx()) {
            Tool::Move
        } else if Shortcut::ScaleKeys.take(ui.ctx()) {
            Tool::Scale
        } else {
            return;
        };
        if let Some(transform) = KeyTransform::begin(self, tool, area, graph_editor, mouse, point) {
            self.playback.started = None;
            self.playback.transform = Some(transform);
            ui.ctx().request_repaint();
        }
    }

    pub(crate) fn transforming_keys(&self) -> bool {
        self.playback.transform.is_some()
    }

    pub(crate) fn update_key_transform(&mut self, ctx: &Context) -> bool {
        let Some(mut transform) = self.playback.transform.take() else {
            return false;
        };
        let (cancel, confirm, precise) = ctx.input(|i| {
            transform.input(i);
            (
                i.key_pressed(Key::Escape)
                    || i.pointer.secondary_pressed()
                    || i.viewport().close_requested()
                    || !i.focused,
                i.key_pressed(Key::Enter) || i.pointer.primary_pressed(),
                i.modifiers.shift,
            )
        });
        if cancel {
            transform.cancel(self);
        } else {
            let change = transform.change(precise);
            if let Some(change) = change {
                transform.preview(self, change);
            }
            if !confirm || change.is_none() {
                self.playback.transform = Some(transform);
            }
        }
        if !self.transforming_keys() {
            ctx.request_repaint();
        }
        true
    }
}

impl Studio {
    pub(crate) fn draw_key_transform(&self, ui: &Ui, status: Rect) {
        let Some(t) = &self.playback.transform else {
            return;
        };
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let painter = ui.painter_at(t.area);
        if t.tool == Tool::Scale {
            let at = t.anchor;
            if at.is_finite() && at.distance(t.area.center()) < 50_000. {
                painter.line_segment([at, t.pointer], Stroke::new(1., GOLD.gamma_multiply(0.65)));
                painter.circle_filled(at, 4., CANVAS);
                painter.circle_stroke(at, 4., Stroke::new(1.5, GOLD));
                for d in [vec2(8., 0.), vec2(0., 8.)] {
                    painter.line_segment([at - d, at + d], Stroke::new(1., GOLD));
                }
            }
        }
        let axis = match t.axis {
            Axis::Time => "X · Time",
            Axis::Value => "Y · Value",
            Axis::Both if t.tool == Tool::Move && !t.input.is_empty() => "X · Time",
            Axis::Both => "Time + Value",
        };
        let title = if t.tool == Tool::Move {
            "Move keys"
        } else {
            "Scale keys"
        };
        let amount = if !t.input.is_empty() {
            if evaluate_number(&t.input).is_some() {
                t.input.clone()
            } else {
                format!("{} …", t.input)
            }
        } else if t.tool == Tool::Scale {
            format!("{:.3}×", t.change.scale[usize::from(t.axis == Axis::Value)])
        } else {
            let [x, y] = t.change.offset;
            match t.axis {
                Axis::Time => format!("{x:+.0} frames"),
                Axis::Value => format!("{y:+.3}"),
                Axis::Both => format!("{x:+.0} frames   {y:+.3}"),
            }
        };
        let p = ui.painter_at(status);
        p.rect_filled(status, 0, BAR);
        let info = format!("{title}    {axis}    {amount}");
        let at = status.left_center() + vec2(16., 0.);
        let r = p.text(
            at,
            Align2::LEFT_CENTER,
            info,
            FontId::proportional(13.),
            GOLD,
        );
        let axes = if t.graph_editor {
            "X / Y  Lock axis     •     "
        } else {
            ""
        };
        label(
            &p,
            r.right_center() + vec2(24., 0.),
            format!(
                "{axes}Type amount     •     Shift  Precision     •     Enter or click  Confirm     •     Esc or right-click  Cancel"
            ),
            12.5,
            TEXT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scale_operation(app: &Studio) -> KeyTransform {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(200., 100.));
        KeyTransform::begin(app, Tool::Scale, area, true, area.center(), |p| {
            [p.x as f64, -p.y as f64]
        })
        .unwrap()
    }

    #[test]
    fn merge_timeline_weights_transform_and_cancel_update_the_entire_pose() {
        let mut app = Studio {
            graph: crate::timeline::tests::animated(),
            ..Default::default()
        };
        let a = app.graph.add(Kind::Timeline, None);
        let merge = app
            .graph
            .add_from_selection(Kind::MergeTimeline(vec![]), &[a]);
        for (frame, value) in [(1, 0.), (21, 1.)] {
            app.jump(frame);
            let Kind::MergeTimeline(layers) = &mut app.graph.get_mut(merge).unwrap().kind else {
                unreachable!()
            };
            layers[0].weight = value;
            assert!(app.graph.key_node(merge, None, false));
            app.playback.selection.add(
                &app.graph,
                Mark {
                    node: merge,
                    frame,
                    path: None,
                },
                false,
            );
        }
        let before = app.graph.clone();
        let position = |app: &Studio| app.graph.evaluate().parts[0].model.w_axis.x;
        assert_eq!(position(&app), 8.);
        let mut op = scale_operation(&app);
        op.preview(
            &mut app,
            Change {
                scale: [1., -1.],
                ..Change::IDENTITY
            },
        );
        // The helper animation uses the first recorded value (20) as its rest pose.
        assert_eq!(position(&app), 20.);
        op.cancel(&mut app);
        assert_eq!(position(&app), 8.);
        assert_eq!(app.graph, before);
    }

    #[test]
    fn scaling_bezier_keys_scales_handles_and_can_mirror_the_segment() {
        let mut app = Studio {
            graph: crate::timeline::tests::animated(),
            ..Default::default()
        };
        let t = &mut app.graph.get_mut(2).unwrap().tracks[0];
        t.move_handle(0, 0, 1, [3., 8.], true);
        t.move_handle(1, 0, 0, [11., 8.], true);
        let original = t.segment(0, 0).points;
        for frame in [1, 21] {
            app.playback.selection.add(
                &app.graph,
                Mark {
                    node: 2,
                    frame,
                    path: None,
                },
                false,
            );
        }
        let mut op = scale_operation(&app);
        let before = app.graph.clone();
        op.preview(
            &mut app,
            Change {
                scale: [2., 0.5],
                ..Change::IDENTITY
            },
        );
        let scaled = app.graph.get(2).unwrap().tracks[0].segment(0, 0).points;
        assert_eq!(
            scaled,
            original.map(|[x, y]| [11. + 2. * (x - 11.), 4. + 0.5 * (y - 4.)])
        );
        op.preview(
            &mut app,
            Change {
                scale: [-1., 1.],
                ..Change::IDENTITY
            },
        );
        let mirrored = &app.graph.get(2).unwrap().tracks[0];
        assert_eq!(mirrored.keys[0].interpolation, Interpolation::Bezier);
        let mut expected = original.map(|[x, y]| [22. - x, y]);
        expected.reverse();
        assert_eq!(mirrored.segment(0, 0).points, expected);
        app.graph.validate().unwrap();
        op.cancel(&mut app);
        assert_eq!(app.graph, before);
    }

    #[test]
    fn selected_keys_stay_distinct_at_limits_and_color_components_stay_valid() {
        let mut app = Studio::default();
        for (frame, color) in [(0, [0, 100, 255]), (1, [90, 90, 90]), (5, [255, 0, 10])] {
            app.graph.seek(frame);
            let Kind::Material(m) = &mut app.graph.get_mut(3).unwrap().kind else {
                unreachable!()
            };
            m.color = color;
            app.graph.key_node(3, Some("Base color"), false);
            app.playback.selection.add(
                &app.graph,
                Mark {
                    node: 3,
                    frame,
                    path: None,
                },
                false,
            );
        }
        let mut op = scale_operation(&app);
        for factor in [0., 0.01, 1e9, -1e9] {
            op.preview(
                &mut app,
                Change {
                    scale: [factor, 4.],
                    ..Change::IDENTITY
                },
            );
            let t = &app.graph.get(3).unwrap().tracks[0];
            assert_eq!(t.keys.len(), 3);
            assert!(t.keys.iter().all(|k| app.playback.selection.contains(
                3,
                Some("base_color"),
                k.frame
            )));
            app.graph.validate().unwrap();
        }
    }
}
