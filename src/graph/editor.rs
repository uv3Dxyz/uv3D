//! Non-destructive canvas structure. Members keep real IDs and links so a
//! collapsed interface never changes the graph evaluated by the viewport.
use super::*;
use uv3d::parameters::ParameterRef;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Container {
    pub name: String,
    pub color: [u8; 3],
    pub members: Vec<NodeId>,
    pub group: bool,
    pub closed: bool,
    #[serde(default)]
    pub exposed: Vec<ParameterRef>,
}

impl Attribute {
    pub(crate) fn buffer_bytes(&self) -> usize {
        use super::attributes::Payload;
        use std::mem::size_of_val;
        self.parts
            .values()
            .map(|p| {
                size_of_val(&*p.elements)
                    + size_of_val(&*p.vertices)
                    + size_of_val(&*p.values)
                    + size_of_val(&*p.weights)
                    + match &p.payload {
                        Payload::Scalar => 0,
                        Payload::Integers(v) => size_of_val(&**v),
                        Payload::Channels(_, v) => size_of_val(&**v),
                        Payload::Text(v) => {
                            size_of_val(&**v) + v.iter().map(|s| s.len()).sum::<usize>()
                        }
                    }
            })
            .sum()
    }
}

impl Node {
    pub(crate) fn can_mute(&self) -> bool {
        self.constraint()
            || self.mesh()
                && !self.inputs.is_empty()
                && !self.kind.converts_geometry()
                && !matches!(self.kind, Kind::Reroute | Kind::Viewer | Kind::Curve(_))
    }
}

impl Graph {
    pub(super) fn validate_containers(&self) -> Result<(), &'static str> {
        if self.nodes.iter().any(|n| n.muted && !n.can_mute()) {
            return Err("This node cannot be bypassed.");
        }
        let mut membership: HashMap<NodeId, Vec<usize>> = HashMap::new();
        for (i, c) in self.containers.iter().enumerate() {
            if c.members.is_empty()
                || (!c.group && (c.closed || !c.exposed.is_empty()))
                || c.name.contains(['\n', '\r'])
                || c.name.len() > 512
            {
                return Err("Invalid frame or group.");
            }
            let mut ids = HashSet::new();
            for &id in &c.members {
                if self.get(id).is_none() || !ids.insert(id) {
                    return Err("Missing or repeated group member.");
                }
                membership.entry(id).or_default().push(i);
            }
            let mut pins = HashSet::new();
            if c.exposed
                .iter()
                .any(|p| !ids.contains(&p.node) || !pins.insert(p) || p.key.is_empty())
            {
                return Err("Invalid group property.");
            }
        }
        // Groups can nest. Two partially overlapping groups would make it
        // ambiguous which collapsed socket owns a wire. Frames are annotations.
        for (i, c) in self.containers.iter().enumerate().filter(|(_, c)| c.group) {
            let mut overlaps = HashMap::<usize, usize>::new();
            for id in &c.members {
                for &j in &membership[id] {
                    if j < i && self.containers[j].group {
                        *overlaps.entry(j).or_default() += 1;
                    }
                }
            }
            for (j, count) in overlaps {
                let other = self.containers[j].members.len();
                if count != other.min(c.members.len()) || other == c.members.len() {
                    return Err("Groups must be separate or nested.");
                }
            }
        }
        Ok(())
    }

    pub(crate) fn organize(&mut self, ids: &[NodeId], group: bool) -> Result<usize, &'static str> {
        if ids.is_empty() {
            return Err("Select nodes first.");
        }
        if self.containers.iter().any(|c| {
            c.group == group
                && c.members.len() == ids.len()
                && ids.iter().all(|n| c.members.contains(n))
        }) {
            return Err("This selection already has a group or frame.");
        }
        let title = if group { "Group" } else { "Frame" };
        let number = self.containers.iter().filter(|c| c.group == group).count() + 1;
        self.containers.push(Container {
            name: format!("{title} {number}"),
            color: if group {
                [147, 124, 224]
            } else {
                [81, 166, 178]
            },
            members: ids.to_vec(),
            group,
            closed: group,
            exposed: vec![],
        });
        if let Err(e) = self.validate_containers() {
            self.containers.pop();
            return Err(e);
        }
        Ok(self.containers.len() - 1)
    }

    pub(crate) fn containing(&self, id: NodeId, group: bool) -> Option<usize> {
        self.containers
            .iter()
            .enumerate()
            .filter(|(_, c)| c.group == group && c.members.contains(&id))
            .min_by_key(|(_, c)| {
                if c.closed {
                    (0, usize::MAX - c.members.len())
                } else {
                    (1, c.members.len())
                }
            })
            .map(|(i, _)| i)
    }

    pub(super) fn trim_containers(&mut self, removed: &[NodeId]) {
        if self.containers.is_empty() {
            return;
        }
        let mut groups = HashSet::new();
        self.containers.retain_mut(|c| {
            c.members.retain(|id| !removed.contains(id));
            c.exposed.retain(|p| !removed.contains(&p.node));
            let mut key = c.members.clone();
            key.sort_unstable();
            !key.is_empty() && (!c.group || groups.insert(key))
        });
    }

    pub(super) fn copy_containers(
        &mut self,
        containers: &[Container],
        remap: &HashMap<NodeId, NodeId>,
    ) {
        for c in containers {
            if c.members.iter().all(|id| remap.contains_key(id)) {
                let mut copy = c.clone();
                for id in &mut copy.members {
                    *id = remap[id];
                }
                for p in &mut copy.exposed {
                    p.node = remap[&p.node];
                    if let Some(target) = p.key.strip_prefix("weight_").and_then(|s| s.parse().ok())
                        && let Some(id) = remap.get(&target)
                    {
                        p.key = format!("weight_{id}");
                    }
                }
                self.containers.push(copy);
            }
        }
    }

    pub(crate) fn toggle_mute(&mut self, ids: &[NodeId]) {
        for &id in ids {
            if let Some(n) = self.get_mut(id)
                && n.can_mute()
            {
                n.muted = !n.muted;
            }
        }
        self.filters.clear();
        self.models.clear();
    }

    pub(crate) fn reroute(&mut self, link: Connection, position: [f32; 2]) -> Option<NodeId> {
        let target = self.get(link.to)?;
        if link.group
            || !target.links().any(|l| l == link)
            || target.mask_input(link.index)
            || target.pair_input(link.index)
            || target.bone_input(link.index)
            || target.constraint()
            || !self.get(link.from)?.mesh()
        {
            return None;
        }
        let mut next = self.clone();
        let id = next.add(Kind::Reroute, None);
        let dot = next.get_mut(id).unwrap();
        dot.position = position;
        dot.inputs[0] = Some(link.from);
        dot.visible = false;
        next.get_mut(link.to)
            .unwrap()
            .replace_geometry_input(link.index, Some(id));
        for c in &mut next.containers {
            if c.members.contains(&link.from) && c.members.contains(&link.to) {
                c.members.push(id);
            }
        }
        next.validate().ok()?;
        *self = next;
        Some(id)
    }

    pub(crate) fn fragment(&self, selected: &[NodeId]) -> Result<Self, &'static str> {
        let selected: HashSet<_> = selected.iter().copied().collect();
        if selected.is_empty() {
            return Err("Select nodes to copy.");
        }
        let mut snapshot = self.clone();
        let other: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| !selected.contains(&n.id))
            .map(|n| n.id)
            .collect();
        snapshot
            .containers
            .retain(|c| c.members.iter().all(|id| selected.contains(id)));
        let mut external: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| selected.contains(&n.id))
            .flat_map(Node::links)
            .filter(|l| {
                self.source_node(l.from)
                    .is_none_or(|n| !selected.contains(&n.id))
            })
            .collect();
        snapshot.disconnect_links(&mut external);
        snapshot.remove(&other);
        snapshot.validate()?;
        Ok(snapshot)
    }

    // Work on a snapshot until every reference has been remapped and checked.
    // External numeric IDs must never bind to unrelated nodes in another file.
    pub(crate) fn paste(&mut self, mut source: Graph) -> Result<Vec<NodeId>, &'static str> {
        if source.nodes.is_empty() {
            return Err("No nodes to paste.");
        }
        source.validate()?;
        source.normalize_after_load();
        let mut next = self.clone();
        let active = source.timeline.active_id();
        let merged = source.active_merge().is_some();
        let editing = source.timeline.editing_id();
        for node in &mut source.nodes {
            node.clear_mix();
        }
        let destination = next.timeline.active_id();
        let parked = next.timeline.muted() || next.active_merge().is_some();
        let muted = next.timeline.muted();
        let first = next.nodes.len();
        let (ids, remap) = next.insert_copies(source.nodes, &source.containers);
        let incoming = active.and_then(|id| remap.get(&id).copied());
        for n in &mut next.nodes[first..] {
            if n.is_merge() {
                continue;
            }
            n.timeline_tracks = std::mem::take(&mut n.timeline_tracks)
                .into_iter()
                .filter_map(|(id, tracks)| Some((*remap.get(&id)?, tracks)))
                .collect();
            if let Some(id) = incoming
                .filter(|_| destination.is_some() || muted)
                .or_else(|| {
                    if parked {
                        next.timeline.editing_id()
                    } else {
                        None
                    }
                })
                && !n.tracks.is_empty()
            {
                n.apply_tracks(None);
                n.timeline_tracks
                    .insert(id, Arc::new(std::mem::take(&mut n.tracks)));
            }
        }
        if !muted
            && destination.is_none()
            && let Some(id) = incoming.or_else(|| {
                ids.iter()
                    .copied()
                    .find(|&id| matches!(next.get(id).unwrap().kind, Kind::Timeline))
            })
        {
            if merged {
                let editor = editing
                    .and_then(|key| remap.get(&key).copied())
                    .ok_or("Missing source timeline.")?;
                next.timeline_added(editor);
                next.activate_timeline(Some(id));
            } else {
                next.timeline_added(id);
            }
        }
        next.seek(next.timeline.frame);
        next.validate()?;
        *self = next;
        Ok(ids)
    }
}
