//! Selection and clipboard are editor state. Only applying an edit changes
//! the graph. Every key is identified by its node, property and frame.
use super::*;
use crate::keymap::Action as Shortcut;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
pub(super) struct KeySelection {
    // A summary diamond expands immediately, so selecting a summary and one
    // of its children never copies the same key twice.
    pub(super) keys: BTreeMap<NodeId, BTreeMap<String, BTreeSet<i32>>>,
    pub(super) active: Option<Mark>,
}

impl KeySelection {
    pub(super) fn clear(&mut self) {
        self.keys.clear();
        self.active = None;
    }

    fn len(&self) -> usize {
        self.keys
            .values()
            .flat_map(|m| m.values())
            .map(BTreeSet::len)
            .sum()
    }

    pub(super) fn contains(&self, node: NodeId, path: Option<&str>, frame: i32) -> bool {
        self.keys.get(&node).is_some_and(|paths| match path {
            None => paths.values().any(|frames| frames.contains(&frame)),
            Some(path) => paths
                .get(path)
                .is_some_and(|frames| frames.contains(&frame)),
        })
    }

    pub(super) fn insert(&mut self, node: NodeId, path: &str, frame: i32) {
        self.keys
            .entry(node)
            .or_default()
            .entry(path.to_owned())
            .or_default()
            .insert(frame);
    }

    fn focus_remaining(&mut self) {
        self.active = self.keys.iter().next().and_then(|(&node, paths)| {
            let (path, frames) = paths.iter().next()?;
            Some(Mark {
                node,
                path: Some(path.clone()),
                frame: *frames.first()?,
            })
        });
    }

    pub(super) fn retain_valid(&mut self, graph: &Graph) {
        self.keys.retain(|node, paths| {
            let Some(n) = graph.get(*node) else {
                return false;
            };
            paths.retain(|path, frames| {
                let Some(t) = n
                    .editor_tracks(graph.timeline)
                    .iter()
                    .find(|t| t.path == *path)
                else {
                    return false;
                };
                frames.retain(|f| t.index(*f).is_ok());
                !frames.is_empty()
            });
            !paths.is_empty()
        });
        if self
            .active
            .as_ref()
            .is_none_or(|m| !self.contains(m.node, m.path.as_deref(), m.frame))
        {
            self.focus_remaining();
        }
    }

    pub(super) fn add(&mut self, graph: &Graph, mark: Mark, toggle: bool) {
        let Some(node) = graph.get(mark.node) else {
            return;
        };
        let matching = node
            .editor_tracks(graph.timeline)
            .iter()
            .filter(|t| mark.includes(t));
        let remove = toggle
            && matching
                .clone()
                .all(|t| self.contains(mark.node, Some(&t.path), mark.frame));
        for track in matching {
            if remove {
                if let Some(frames) = self
                    .keys
                    .get_mut(&mark.node)
                    .and_then(|m| m.get_mut(&track.path))
                {
                    frames.remove(&mark.frame);
                }
            } else {
                self.insert(mark.node, &track.path, mark.frame);
            }
        }
        if remove {
            self.retain_valid(graph);
        } else {
            self.active = Some(mark);
        }
    }

    pub(super) fn set_interpolation(&self, graph: &mut Graph, mode: Interpolation) {
        let clock = graph.timeline;
        for (id, paths) in &self.keys {
            let Some(node) = graph.get_mut(*id) else {
                continue;
            };
            for t in node.editor_tracks_mut(clock) {
                if let Some(frames) = paths.get(&t.path) {
                    for &frame in frames {
                        if let Ok(i) = t.index(frame) {
                            t.keys[i].interpolation = mode;
                        }
                    }
                }
            }
        }
        if !self.keys.is_empty() {
            graph.seek(clock.frame);
        }
    }

    fn snapshot(&self, graph: &Graph) -> KeyClipboard {
        let mut clip = KeyClipboard::default();
        for (&id, paths) in &self.keys {
            let Some(node) = graph.get(id) else { continue };
            for t in node.editor_tracks(graph.timeline) {
                let Some(frames) = paths.get(&t.path) else {
                    continue;
                };
                let keys: Vec<_> = frames
                    .iter()
                    .filter_map(|f| t.index(*f).ok().map(|i| t.keys[i]))
                    .collect();
                if keys.is_empty() {
                    continue;
                }
                clip.count += keys.len();
                clip.tracks.push((
                    id,
                    Track {
                        rgb: t.rgb,
                        path: t.path.clone(),
                        keys,
                        rest: t.rest,
                    },
                ));
            }
        }
        clip
    }

    fn remove(&self, graph: &mut Graph, prune_empty: bool) {
        let clock = graph.timeline;
        for (&id, paths) in &self.keys {
            let Some(node) = graph.get_mut(id) else {
                continue;
            };
            for t in node.editor_tracks_mut(clock) {
                if let Some(frames) = paths.get(&t.path) {
                    t.keys.retain(|k| !frames.contains(&k.frame));
                }
            }
            // A move immediately repopulates these tracks. Keep their row
            // order and base values even when every key is moving.
            if prune_empty {
                node.prune_editor_tracks(clock);
            }
        }
    }
}

// Kept outside undo history and the .uv file. The native clipboard carries
// a readable summary. Only this project owns the node IDs and curve data.
#[derive(Default)]
pub(crate) struct KeyClipboard {
    tracks: Vec<(NodeId, Track)>,
    count: usize,
}

impl KeyClipboard {
    fn bounds(&self) -> Option<(i32, i32)> {
        let lo = self.tracks.iter().map(|(_, t)| t.keys[0].frame).min()?;
        let hi = self
            .tracks
            .iter()
            .map(|(_, t)| t.keys.last().unwrap().frame)
            .max()?;
        Some((lo, hi))
    }

    fn summary(&self) -> String {
        let (lo, hi) = self.bounds().unwrap_or_default();
        format!("uv3D · {} animation keys · frames {lo}–{hi}", self.count)
    }

    // Snapshot first, then merge by property. This also handles a move or
    // paste that overlaps the source frames without overwriting later keys.
    fn apply(&self, graph: &mut Graph, delta: i32) -> KeySelection {
        let clock = graph.timeline;
        let mut result = KeySelection::default();
        for (id, src) in &self.tracks {
            let Some(node) = graph.get_mut(*id) else {
                continue;
            };
            let dest = if let Some(track) = node
                .editor_tracks_mut(clock)
                .iter_mut()
                .find(|t| t.path == src.path)
            {
                track
            } else {
                // A node or a weight socket may have been deleted after copy.
                let Some(channel) = node.keyable().into_iter().find(|c| c.path == src.path) else {
                    continue;
                };
                let rest = node
                    .tracks
                    .iter()
                    .find(|t| t.path == src.path)
                    .map(Track::rest)
                    .or_else(|| node.mix.as_ref()?.base.get(&src.path).copied())
                    .unwrap_or(channel.value);
                node.add_editor_track(
                    clock,
                    Track {
                        rgb: src.rgb,
                        path: src.path.clone(),
                        keys: Vec::new(),
                        rest: Some(rest),
                    },
                )
            };
            dest.keys.retain(|k| src.index(k.frame - delta).is_err());
            for mut key in src.keys.iter().copied() {
                key.frame += delta;
                result.insert(*id, &src.path, key.frame);
                dest.keys.push(key);
            }
            dest.keys.sort_unstable_by_key(|k| k.frame);
        }
        result.focus_remaining();
        result
    }
}

impl Studio {
    pub(super) fn select_key(&mut self, mark: Option<Mark>) {
        self.playback.selection.clear();
        if let Some(mark) = mark {
            self.playback.selection.add(&self.graph, mark, false);
        }
    }

    pub(super) fn select_all_shortcut(
        &mut self,
        ui: &Ui,
        area: Rect,
        visible: impl Fn(NodeId, &str) -> bool,
    ) {
        if !ui.is_enabled()
            || !crate::keymap::search::hot(ui, area)
            || ui.ctx().egui_wants_keyboard_input()
            || Popup::is_any_open(ui.ctx())
            || ui.input(|i| i.pointer.any_down())
            || !Shortcut::SelectKeys.take(ui.ctx())
        {
            return;
        }
        let selection = &mut self.playback.selection;
        selection.clear();
        for n in &self.graph.nodes {
            for t in n.editor_tracks(self.graph.timeline) {
                if !visible(n.id, &t.path) {
                    continue;
                }
                for k in &t.keys {
                    selection.insert(n.id, &t.path, k.frame);
                }
            }
        }
        selection.focus_remaining();
    }

    pub(super) fn delete_keys(&mut self) {
        if self.playback.selection.keys.is_empty() {
            return;
        }
        self.playback.started = None;
        self.playback.selection.remove(&mut self.graph, true);
        self.playback.selection.clear();
        self.graph.seek(self.graph.timeline.frame);
    }

    pub(super) fn move_keys(&mut self, drag: Drag) {
        let clip = self.playback.selection.snapshot(&self.graph);
        let Some((lo, hi)) = clip.bounds() else {
            return;
        };
        let delta = (drag.to - drag.mark.frame).clamp(MIN - lo, MAX - hi);
        if delta == 0 {
            return;
        }
        if !drag.copy {
            self.playback.selection.remove(&mut self.graph, false);
        }
        self.playback.selection = clip.apply(&mut self.graph, delta);
        let frame = drag.mark.frame + delta;
        self.playback.selection.active = Some(Mark { frame, ..drag.mark });
        self.jump(frame);
    }

    pub(super) fn copy_keys(&mut self, ctx: &Context) {
        let clip = self.playback.selection.snapshot(&self.graph);
        if clip.count > 0 {
            ctx.copy_text(clip.summary());
            self.key_clipboard = clip;
            ctx.request_repaint();
        }
    }

    pub(super) fn paste_keys(&mut self) {
        let Some((lo, hi)) = self.key_clipboard.bounds() else {
            return;
        };
        let frame = self.graph.timeline.frame;
        if frame + (hi - lo) > MAX {
            return;
        }
        let pasted = self.key_clipboard.apply(&mut self.graph, frame - lo);
        if !pasted.keys.is_empty() {
            self.playback.selection = pasted;
            self.jump(frame);
            for view in self.playback.graphs.values_mut() {
                view.fit();
            }
        }
    }

    pub(super) fn key_selection_shortcuts(&mut self, ctx: &Context) {
        let map = crate::keymap::Keymap::current(ctx);
        let paste = Shortcut::PasteKeys.invoked(ctx)
            || ctx.input(|i| {
                i.events.iter().any(|e| {
                    map.event(Shortcut::PasteKeys, e)
                        && match e {
                            Event::Paste(text) => {
                                self.key_clipboard.count > 0
                                    && *text == self.key_clipboard.summary()
                            }
                            _ => true,
                        }
                })
            });
        if Shortcut::CopyKeys.take(ctx) {
            self.copy_keys(ctx);
        } else if paste && Shortcut::PasteKeys.take(ctx) {
            self.paste_keys();
        } else if ctx.input(|i| i.key_pressed(Key::Escape)) || Shortcut::DeselectKeys.take(ctx) {
            self.playback.selection.clear();
        } else if Shortcut::DeleteKeys.take(ctx) {
            self.delete_keys();
        }
    }

    pub(super) fn key_clipboard_controls(&mut self, ui: &mut Ui) {
        let selected = self.playback.selection.len();
        let copied = self.key_clipboard.count;
        let copy = if selected == 0 {
            "Copy".to_owned()
        } else {
            format!("Copy ({selected})")
        };
        let paste = if copied == 0 {
            "Paste".to_owned()
        } else {
            format!("Paste ({copied})")
        };
        if ui
            .add_enabled(selected > 0, Button::new(copy))
            .on_hover_text(Shortcut::CopyKeys.tooltip(ui.ctx(), "Copy selected keys"))
            .on_disabled_hover_text("Shift-click keys to select several, or press A to select all")
            .clicked()
        {
            self.copy_keys(ui.ctx());
        }
        if ui
            .add_enabled(
                self.key_clipboard
                    .bounds()
                    .is_some_and(|(lo, hi)| self.graph.timeline.frame + (hi - lo) <= MAX),
                Button::new(paste),
            )
            .on_hover_text(
                Shortcut::PasteKeys
                    .tooltip(ui.ctx(), "Paste into the Edit timeline at the playhead"),
            )
            .on_disabled_hover_text(if copied == 0 {
                "Copy keyframes from this project first"
            } else {
                "Move the playhead earlier to fit all copied keys"
            })
            .clicked()
        {
            self.paste_keys();
        }
    }
}
