//! The eye selects the viewport tracks. The editors can read and modify
//! another timeline at the same playhead without swapping the scene's pose.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub(super) enum Source {
    /// Keyframing works even before a Timeline node is created.
    #[default]
    Project,
    Timeline(NodeId),
    Muted,
}

impl Timeline {
    pub(crate) fn active_id(self) -> Option<NodeId> {
        match self.source {
            Source::Timeline(id) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn muted(self) -> bool {
        self.source == Source::Muted
    }

    pub(crate) fn editing_id(self) -> Option<NodeId> {
        self.editor.or(self.active_id())
    }
}

impl Node {
    // Merge weights stay on the merge itself, alongside whichever take is
    // open in the editors. They never enter a source timeline's track map.
    fn parked_editor(&self, t: Timeline) -> Option<NodeId> {
        t.editing_id()
            .filter(|&id| !self.is_merge() && Some(id) != t.active_id())
    }

    pub(crate) fn editor_tracks(&self, t: Timeline) -> &[Track] {
        match self.parked_editor(t) {
            Some(id) => self.timeline_tracks.get(&id).map_or(&[], |v| v.as_slice()),
            None => &self.tracks,
        }
    }

    pub(super) fn editor_tracks_mut(&mut self, t: Timeline) -> &mut [Track] {
        match self.parked_editor(t) {
            Some(id) => self
                .timeline_tracks
                .get_mut(&id)
                .map_or(&mut [], |v| Arc::make_mut(v).as_mut_slice()),
            None => &mut self.tracks,
        }
    }

    pub(super) fn add_editor_track(&mut self, t: Timeline, track: Track) -> &mut Track {
        let tracks = match self.parked_editor(t) {
            Some(id) => Arc::make_mut(self.timeline_tracks.entry(id).or_default()),
            None => &mut self.tracks,
        };
        tracks.push(track);
        tracks.last_mut().unwrap()
    }

    pub(super) fn prune_editor_tracks(&mut self, t: Timeline) {
        if let Some(id) = self.parked_editor(t) {
            if let Some(tracks) = self.timeline_tracks.get_mut(&id) {
                Arc::make_mut(tracks).retain(|t| !t.keys.is_empty());
                if tracks.is_empty() {
                    self.timeline_tracks.remove(&id);
                }
            }
        } else {
            self.tracks.retain(|t| !t.keys.is_empty());
        }
    }
}

impl Graph {
    pub(crate) fn timelines(&self) -> impl Iterator<Item = &Node> {
        self.nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Timeline))
    }

    pub(crate) fn select_editor_timeline(&mut self, id: NodeId) -> bool {
        if self.timeline.editing_id() == Some(id)
            || !self
                .get(id)
                .is_some_and(|node| matches!(node.kind, Kind::Timeline))
        {
            return false;
        }
        self.timeline.editor = Some(id);
        self.timeline.revision = self.timeline.revision.wrapping_add(1);
        true
    }

    pub(crate) fn activate_timeline(&mut self, choice: Option<NodeId>) -> bool {
        let next = choice.map_or(Source::Muted, Source::Timeline);
        if self.timeline.source == next
            || self.timelines().next().is_none()
            || choice.is_some_and(|id| !self.get(id).is_some_and(|n| n.kind.timeline_node()))
        {
            return false;
        }
        let previous = self.timeline.active_id();
        for node in &mut self.nodes {
            if node.is_merge() {
                continue;
            }
            node.clear_mix();
            node.restore_bindings();
            // Restore outgoing properties before sampling. The new timeline
            // may animate a completely different set of channels.
            if let Some(id) = previous
                && !node.tracks.is_empty()
            {
                node.apply_tracks(None);
                node.timeline_tracks
                    .insert(id, Arc::new(std::mem::take(&mut node.tracks)));
            }
            if let Some(id) = choice
                && let Some(tracks) = node.timeline_tracks.remove(&id)
            {
                // This is the unanimated pose, including any edits made
                // while these channels were hidden.
                let base = node.keyable();
                node.tracks = Arc::unwrap_or_clone(tracks);
                for track in &mut node.tracks {
                    if let Some(c) = base.iter().find(|c| c.path == track.path) {
                        track.rest = Some(c.value);
                    }
                }
            }
        }
        self.timeline.source = next;
        self.seek(self.timeline.frame);
        true
    }

    pub(crate) fn reset_timeline_source(&mut self) {
        self.timeline.source = Source::Project;
        self.timeline.editor = None;
        self.timeline.revision = self.timeline.revision.wrapping_add(1);
    }

    pub(crate) fn adopt_legacy_timeline(&mut self) {
        for track in self.nodes.iter_mut().flat_map(|node| &mut node.tracks) {
            if track.rest.is_none() {
                track.rest = Some(track.rest());
            }
        }
        let first = self.timelines().next().map(|n| n.id);
        if self.timeline.source == Source::Project
            && let Some(id) = first
        {
            self.timeline.source = Source::Timeline(id);
        }
        self.timeline.editor = self
            .timeline
            .editing_id()
            .filter(|&id| self.timelines().any(|n| n.id == id))
            .or(first);
    }

    pub(crate) fn timeline_added(&mut self, id: NodeId) {
        self.timeline.editor = Some(id);
        if self.timeline.source == Source::Project {
            self.timeline.source = Source::Timeline(id);
        } else {
            self.activate_timeline(Some(id));
        }
    }

    pub(crate) fn duplicate_timelines(&mut self, ids: &[NodeId], remap: &HashMap<NodeId, NodeId>) {
        let mut last = None;
        for &id in ids {
            if !self
                .get(id)
                .is_some_and(|n| matches!(n.kind, Kind::Timeline))
            {
                continue;
            }
            let copy = remap[&id];
            last = Some(copy);
            for node in &mut self.nodes {
                if node.is_merge() {
                    continue;
                }
                let tracks = if self.timeline.active_id() == Some(id) {
                    (!node.tracks.is_empty()).then(|| Arc::new(node.tracks.clone()))
                } else {
                    node.timeline_tracks.get(&id).cloned()
                };
                if let Some(tracks) = tracks {
                    node.timeline_tracks.insert(copy, tracks);
                }
            }
        }
        if let Some(id) = last {
            self.timeline.editor = Some(id);
            self.activate_timeline(Some(id));
        }
        if let Some(copy) = ids.iter().rev().find_map(|id| {
            self.get(*id)
                .filter(|n| matches!(n.kind, Kind::MergeTimeline(_)))
                .and_then(|_| remap.get(id).copied())
        }) {
            self.activate_timeline(Some(copy));
        }
    }

    pub(crate) fn remove_timelines(&mut self, ids: &[NodeId]) {
        let removing_merge = self.active_merge().is_some_and(|n| ids.contains(&n.id));
        let mut removed = HashSet::new();
        let mut survivor = None;
        for node in self.timelines() {
            if ids.contains(&node.id) {
                removed.insert(node.id);
            } else {
                survivor.get_or_insert(node.id);
            }
        }
        if removed.is_empty() && !removing_merge {
            return;
        }
        if let Some(id) = survivor {
            if removing_merge
                || self
                    .timeline
                    .active_id()
                    .is_some_and(|id| removed.contains(&id))
            {
                // Removing a merge returns to its editing source. Ordinary
                // timelines retain their existing first-survivor behavior.
                let fallback = if removing_merge {
                    self.timeline
                        .editor
                        .filter(|x| !removed.contains(x))
                        .unwrap_or(id)
                } else {
                    id
                };
                self.activate_timeline(Some(fallback));
            }
            if self
                .timeline
                .editor
                .is_some_and(|editor| removed.contains(&editor))
            {
                self.timeline.editor = self
                    .timeline
                    .active_id()
                    .filter(|_| self.active_merge().is_none())
                    .or(Some(id));
            }
        } else {
            // Preserve the last take for projects that use the panel alone.
            if self.timeline.muted() || self.active_merge().is_some() {
                self.activate_timeline(ids.iter().copied().find(|id| removed.contains(id)));
            }
            self.reset_timeline_source();
        }
        for node in &mut self.nodes {
            node.timeline_tracks.retain(|id, _| !removed.contains(id));
        }
    }

    pub(super) fn validate_sources(&self) -> Result<(), &'static str> {
        let ids: HashSet<_> = self.timelines().map(|n| n.id).collect();
        let active = self.timeline.active_id();
        let merged = self.active_merge().is_some();
        if active.is_some_and(|id| !ids.contains(&id) && !merged)
            || (merged && (ids.is_empty() || self.timeline.editor.is_none()))
            || self.timeline.editor.is_some_and(|id| !ids.contains(&id))
            || (self.timeline.muted() && ids.is_empty())
            || self.nodes.iter().any(|node| {
                if node.is_merge() {
                    return !node.timeline_tracks.is_empty();
                }
                ((self.timeline.muted() || merged) && !node.tracks.is_empty())
                    || node.timeline_tracks.iter().any(|(id, tracks)| {
                        self.timeline.source == Source::Project
                            || Some(*id) == active
                            || !ids.contains(id)
                            || tracks.is_empty()
                    })
            })
        {
            return Err("Invalid animation timeline.");
        }
        Ok(())
    }
}
