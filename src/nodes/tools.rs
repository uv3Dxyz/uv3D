use super::*;

use crate::graph::Container;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use uv3d::parameters::{ParameterRef, Value};

#[derive(Default)]
pub(super) struct Tools {
    pub(super) caches: HashMap<NodeId, crate::viewport::MeshCache>,
    notice: Option<(String, f64, bool)>,
}

const PREFIX: &str = "uv3d.nodes.v1\n";

/// Native paste events carry the OS clipboard. Retain the last local copy
/// for menu commands and custom bindings that don't request an OS paste.
pub(crate) fn copy_nodes(
    ctx: &Context,
    prefix: &'static str,
    data: &impl Serialize,
) -> Result<(), String> {
    let text = format!(
        "{prefix}{}",
        serde_json::to_string(data).map_err(|e| e.to_string())?
    );
    ctx.copy_text(text.clone());
    ctx.data_mut(|d| d.insert_temp(Id::unique(prefix), std::sync::Arc::new(text)));
    Ok(())
}

pub(crate) fn paste_nodes<T: serde::de::DeserializeOwned>(
    ctx: &Context,
    prefix: &'static str,
) -> Result<T, String> {
    let map = crate::keymap::Keymap::current(ctx);
    let native = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::Paste(text) if map.event(Shortcut::PasteNodes, e) => {
                Some(std::sync::Arc::new(text.clone()))
            }
            _ => None,
        })
    });
    Shortcut::PasteNodes.take(ctx);
    let text = native
        .or_else(|| ctx.data(|d| d.get_temp::<std::sync::Arc<String>>(Id::unique(prefix))))
        .ok_or("Copy nodes first.")?;
    let payload = text
        .strip_prefix(prefix)
        .ok_or("Clipboard does not contain nodes for this editor.")?;
    serde_json::from_str(payload).map_err(|_| "Invalid node clipboard.".into())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    node_type: String,
    parameters: BTreeMap<String, Value>,
}

impl Preset {
    fn capture(n: &Node) -> Result<Self, String> {
        let parameters: BTreeMap<_, _> = n
            .parameter_fields()
            .into_iter()
            .map(|field| (field.spec.key, field.value))
            .collect();
        if parameters.is_empty() {
            return Err("This node has no preset parameters.".into());
        }
        let node_type = match &n.kind {
            Kind::Addon(a) => format!("{}.{}", a.addon, a.spec.key),
            other => other.name().to_owned(),
        };
        Ok(Self {
            node_type,
            parameters,
        })
    }

    fn apply(self, graph: &mut Graph, id: NodeId) -> Result<(), String> {
        let target = Self::capture(graph.get(id).ok_or("Select a node.")?)?;
        if target.node_type != self.node_type
            || !target.parameters.keys().eq(self.parameters.keys())
        {
            return Err(format!("Select a compatible {} node.", self.node_type));
        }
        let mut next = graph.clone();
        for (key, value) in self.parameters {
            next.set_parameter(&ParameterRef::new(id, key), value)
                .map_err(|e| e.to_string())?;
        }
        next.validate()?;
        *graph = next;
        Ok(())
    }
}

fn save_or_load_preset(graph: &mut Graph, id: NodeId, save: bool) -> Result<(), String> {
    let dialog = rfd::FileDialog::new().add_filter("uv3D node preset", &["uvpreset"]);
    if save {
        let preset = Preset::capture(graph.get(id).ok_or("Select a node.")?)?;
        if let Some(path) = dialog.set_file_name("Settings.uvpreset").save_file() {
            crate::files::write_file(&path, |w| serde_json::to_writer_pretty(w, &preset))?;
        }
    } else if let Some(path) = dialog.pick_file() {
        let preset: Preset =
            serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        preset.apply(graph, id)?;
    }
    Ok(())
}

pub(crate) fn properties(ui: &mut Ui, graph: &mut Graph, current: NodeId) {
    for group in [true, false] {
        let Some(index) = graph.containing(current, group) else {
            continue;
        };
        let mut c = graph.containers[index].clone();
        let kind = if group { "Group" } else { "Frame" };
        ui.push_id(("container", index), |ui| {
            CollapsingHeader::new(format!("{kind}  ·  {}", c.name))
                .id_salt("controls")
                .default_open(c.closed)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut c.color);
                        ui.add(
                            TextEdit::singleline(&mut c.name)
                                .char_limit(96)
                                .desired_width(145.),
                        );
                        if group
                            && ui
                                .button(if c.closed { "Expand" } else { "Collapse" })
                                .clicked()
                        {
                            c.closed = !c.closed;
                        }
                    });
                    if !group {
                        return;
                    }
                    ui.menu_button("Expose parameter…", |ui| {
                        ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                            for &id in &c.members {
                                let Some(node) = graph.get(id) else { continue };
                                let fields = node.parameter_fields();
                                if fields.is_empty() {
                                    continue;
                                }
                                ui.strong(&node.name);
                                for field in fields {
                                    let pin = ParameterRef::new(id, &field.spec.key);
                                    let mut exposed = c.exposed.contains(&pin);
                                    if ui.checkbox(&mut exposed, &field.spec.label).changed() {
                                        if exposed {
                                            c.exposed.push(pin);
                                        } else {
                                            c.exposed.retain(|p| p != &pin);
                                        }
                                    }
                                }
                            }
                        });
                    });
                    for pin in &c.exposed {
                        ui.push_id((pin.node, &pin.key), |ui| {
                            let Ok(field) = graph.parameter_field(pin) else {
                                ui.weak("Parameter unavailable");
                                return;
                            };
                            let mut value = field.value.clone();
                            ui.label(format!(
                                "{} · {}",
                                graph.source_label(pin.node),
                                field.spec.label
                            ));
                            if graph.input(pin).is_some() {
                                ui.weak(format!("Driven or linked  ·  {value:?}"));
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    crate::parameter::edit_base(ui, &field, &mut value)
                                });
                                if value != field.value {
                                    let _ = graph.set_parameter(pin, value);
                                }
                            }
                        });
                    }
                    ui.weak("Edit keys and drivers on the original node.");
                });
        });
        graph.containers[index] = c;
    }
}

/// Only push cards downstream of a newly expanded card. Other columns and
/// manually positioned nodes stay where the user placed them.
pub(super) fn space_nodes(graph: &mut Graph, changed: &[NodeId], grid: SnapGrid) {
    if !graph.nodes.iter().any(|n| inspect::extra_height(n) > 0.) {
        return;
    }
    let mut order: Vec<_> = (0..graph.nodes.len()).collect();
    order.sort_by(|&a, &b| graph.nodes[a].position[1].total_cmp(&graph.nodes[b].position[1]));
    let mut above: Vec<(Rect, bool)> = Vec::new();
    for index in order {
        let n = &mut graph.nodes[index];
        let mut affected = changed.contains(&n.id);
        let rect = node_bounds(n);
        let mut top = rect.top();
        for &(other, moved) in &above {
            if (affected || moved) && other.right() > rect.left() && other.left() < rect.right() {
                top = top.max(other.bottom() + 22.);
            }
        }
        if top > rect.top() {
            let y = top + rect.height() * 0.5;
            n.position[1] = if grid.enabled {
                (y / grid.step().y).ceil() * grid.step().y
            } else {
                y
            };
            affected = true;
        }
        above.push((node_bounds(n), affected));
    }
}

pub(super) fn arrange(graph: &mut Graph, selected: &[NodeId], grid: SnapGrid) {
    let ids: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| selected.len() < 2 || selected.contains(&n.id))
        .map(|n| n.id)
        .collect();
    if ids.is_empty() {
        return;
    }
    let mut incoming: HashMap<_, _> = ids.iter().map(|&id| (id, 0usize)).collect();
    let mut out: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    let mut left = f32::INFINITY;
    let mut top = f32::INFINITY;
    let mut column = 235_f32;
    for &id in &ids {
        let n = graph.get(id).unwrap();
        left = left.min(n.position[0]);
        top = top.min(n.position[1]);
        column = column.max(node_size(n).x + 58.);
        for link in n.links() {
            if let Some(src) = graph.source_node(link.from)
                && incoming.contains_key(&src.id)
            {
                *incoming.get_mut(&id).unwrap() += 1;
                out.entry(src.id).or_default().push(id);
            }
        }
    }
    let mut row: Vec<_> = ids.into_iter().filter(|id| incoming[id] == 0).collect();
    let mut rows = Vec::new();
    while !row.is_empty() {
        row.sort_by(|a, b| {
            graph.get(*a).unwrap().position[0].total_cmp(&graph.get(*b).unwrap().position[0])
        });
        let mut next = vec![];
        for id in &row {
            for target in out.get(id).into_iter().flatten() {
                let degree = incoming.get_mut(target).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    next.push(*target);
                }
            }
        }
        rows.push(row);
        row = next;
    }
    let gap = if grid.enabled {
        grid.step()
    } else {
        Vec2::ZERO
    };
    if grid.enabled {
        column = (column / gap.x).ceil() * gap.x;
    }
    let center = left + (rows.iter().map(Vec::len).max().unwrap_or(1) - 1) as f32 * column * 0.5;
    for row in rows {
        let height = row
            .iter()
            .map(|&id| node_size(graph.get(id).unwrap()).y)
            .fold(36., f32::max);
        for (i, &id) in row.iter().enumerate() {
            let x = center + (i as f32 - (row.len() - 1) as f32 * 0.5) * column;
            graph.get_mut(id).unwrap().position = grid.snap(vec2(x, top + (height - 36.) * 0.5));
        }
        top += height + 65. + gap.y;
    }
}

#[derive(Clone, Copy)]
enum Command {
    Key(Shortcut),
    Toggle,
    RemoveFrame,
    SaveGroup,
    LoadGroup,
    Preset(bool),
}

impl NodeEditor {
    pub(crate) fn trim_previews(&mut self, remaining: &mut u64) {
        self.tools.caches.retain(|_, cache| {
            let bytes = cache.retained_bytes();
            if bytes > *remaining {
                return false;
            }
            *remaining -= bytes;
            true
        });
    }
    fn execute(
        &mut self,
        ctx: &Context,
        command: Command,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
    ) -> Result<bool, String> {
        use Shortcut::*;
        let id = selected.last().copied();
        let active = || id.ok_or("Select a node first.");
        let mut fit = false;
        let mut note = None;
        let mut paste = None;
        match command {
            Command::Key(GroupNodes | FrameSelection) => {
                let group = matches!(command, Command::Key(GroupNodes));
                graph.organize(selected, group)?;
                fit = true;
            }
            Command::Key(UngroupNodes) | Command::RemoveFrame | Command::Toggle => {
                let group = !matches!(command, Command::RemoveFrame);
                let idx = graph
                    .containing(active()?, group)
                    .ok_or("Select a member first.")?;
                let c = &mut graph.containers[idx];
                *selected = c.members.clone();
                if matches!(command, Command::Toggle) {
                    c.closed = !c.closed;
                } else {
                    graph.containers.remove(idx);
                }
                fit = true;
            }
            Command::Key(SelectNodes) => {
                *selected = graph.nodes.iter().map(|n| n.id).collect();
            }
            Command::Key(CopyNodes) => {
                let fragment = graph.fragment(selected)?;
                copy_nodes(ctx, PREFIX, &fragment)?;
                note = Some(format!(
                    "Copied {} node{}",
                    selected.len(),
                    if selected.len() == 1 { "" } else { "s" }
                ));
            }
            Command::Key(PasteNodes) => {
                paste = Some(paste_nodes(ctx, PREFIX)?);
            }
            Command::SaveGroup => {
                let fragment = graph.fragment(selected)?;
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("uv3D nodes", &["uvnodes"])
                    .set_file_name("Selection.uvnodes")
                    .save_file()
                {
                    crate::files::write_file(&path, |w| serde_json::to_writer(w, &fragment))?;
                }
            }
            Command::LoadGroup => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("uv3D nodes", &["uvnodes"])
                    .pick_file()
                {
                    let data = std::fs::read(path).map_err(|e| e.to_string())?;
                    paste = Some(serde_json::from_slice(&data).map_err(|e| e.to_string())?);
                }
            }
            Command::Preset(save) => save_or_load_preset(graph, active()?, save)?,
            Command::Key(MuteNodes) => {
                if !selected
                    .iter()
                    .any(|&id| graph.get(id).is_some_and(Node::can_mute))
                {
                    return Err("Select a geometry modifier or constraint to bypass.".into());
                }
                graph.toggle_mute(selected);
            }
            Command::Key(ArrangeNodes) => {
                arrange(graph, selected, self.grid);
                fit = true;
            }
            Command::Key(PreviewNodes | ProfileNodes) => {
                let preview = matches!(command, Command::Key(PreviewNodes));
                let eligible = |n: &Node| {
                    if preview {
                        n.mesh() && !matches!(n.kind, Kind::Viewer)
                    } else {
                        n.mesh() || n.attribute()
                    }
                };
                let turn_on = graph.nodes.iter().any(|n| {
                    selected.contains(&n.id)
                        && eligible(n)
                        && if preview { !n.thumbnail } else { !n.profile }
                });
                for n in &mut graph.nodes {
                    if selected.contains(&n.id) && eligible(n) {
                        if preview {
                            n.thumbnail = turn_on;
                        } else {
                            n.profile = turn_on;
                        }
                    }
                }
                if turn_on {
                    space_nodes(graph, selected, self.grid);
                }
                fit = true;
            }
            Command::Key(ViewGeometry) => {
                let source = active()?;
                if !graph.get(source).is_some_and(Node::mesh) {
                    return Err("Select a mesh or curve.".into());
                }
                let id = graph.add(Kind::Viewer, Some(source));
                *selected = vec![id];
                space_nodes(graph, selected, self.grid);
                fit = true;
            }
            Command::Key(_) => {}
        }
        if let Some(fragment) = paste {
            let before = graph.clone();
            let ids = graph.paste(fragment)?;
            let previous = std::mem::replace(selected, ids);
            self.start_placement(before, previous, graph, selected);
        }
        if let Some(note) = note {
            self.tools.notice = Some((note, ctx.input(|i| i.time) + 2., false));
        }
        Ok(fit)
    }

    pub(super) fn commands(
        &mut self,
        ui: &mut Ui,
        head: Rect,
        body: Rect,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
    ) -> bool {
        use Shortcut::*;
        const ACTIONS: &[(Shortcut, &str)] = &[
            (GroupNodes, "Group selection"),
            (UngroupNodes, "Ungroup"),
            (FrameSelection, "Create frame"),
            (ArrangeNodes, "Auto layout"),
            (SelectNodes, "Select all"),
            (CopyNodes, "Copy nodes"),
            (PasteNodes, "Paste nodes"),
            (MuteNodes, "Mute or unmute"),
            (PreviewNodes, "Toggle previews"),
            (ProfileNodes, "Evaluation statistics"),
            (ViewGeometry, "Geometry Viewer"),
        ];
        let ctx = ui.ctx().clone();
        let hot = ui.is_enabled()
            && crate::keymap::search::hot(ui, body)
            && !self.placing()
            && self.drag.is_none()
            && !ctx.egui_wants_keyboard_input()
            && !Popup::is_any_open(&ctx)
            && !ui.input(|i| i.pointer.any_down());
        if self.placing() {
            return false;
        }
        let mut command = None;
        if hot {
            command = ACTIONS
                .iter()
                .find(|(k, _)| {
                    if *k == PasteNodes {
                        k.pressed(&ctx)
                    } else {
                        k.take(&ctx)
                    }
                })
                .map(|(key, _)| Command::Key(*key));
        }
        let pos = head.right_center() - vec2(117., 0.);
        let button = tool(
            ui,
            pos,
            Icon::Sliders,
            &NodeTools.tooltip(&ctx, "Node tools"),
            false,
        );
        if hot && NodeTools.take(&ctx) {
            Popup::open_id(&ctx, Popup::default_response_id(&button));
        }
        Popup::from_toggle_button_response(&button).show(|ui| {
            ui.set_min_width(215.);
            let active = selected.last().copied();
            let group = active.and_then(|id| graph.containing(id, true));
            let frame = active.and_then(|id| graph.containing(id, false));
            for &(key, name) in ACTIONS {
                if matches!(key, CopyNodes | MuteNodes) {
                    ui.separator();
                }
                let enabled = match key {
                    UngroupNodes => group.is_some(),
                    PasteNodes | ArrangeNodes | SelectNodes => true,
                    ViewGeometry => active.and_then(|id| graph.get(id)).is_some_and(Node::mesh),
                    MuteNodes => selected.iter().any(|&id|graph.get(id).is_some_and(Node::can_mute)),
                    _ => active.is_some(),
                };
                let response = ui.add_enabled(enabled, Button::new(name).shortcut_text(key.hint(&ctx)));
                let response = match key {
                    ProfileNodes => response.on_hover_text(
                        "Time includes upstream work. Memory estimates mesh or attribute buffers."
                    ),
                    ArrangeNodes => response.on_hover_text(
                        "Arrange the selected nodes. Select fewer than two to arrange the whole graph."
                    ),
                    PasteNodes => response.on_hover_text(
                        "Paste the last nodes copied in this window. Use Ctrl+V for the system clipboard."
                    ),
                    _ => response,
                };
                if response.clicked() {
                    command = Some(Command::Key(key));
                    ui.close();
                }
                if key == GroupNodes && let Some(i) = group {
                    let text = if graph.containers[i].closed { "Expand group" } else { "Collapse group" };
                    if ui.button(text).clicked() {
                        command = Some(Command::Toggle);
                        ui.close();
                    }
                }
                if key == FrameSelection && frame.is_some() && ui.button("Remove frame").clicked() {
                    command = Some(Command::RemoveFrame);
                    ui.close();
                }
            }
            ui.separator();
            for (name, cmd) in [
                ("Save selection…", Command::SaveGroup),
                ("Load nodes…", Command::LoadGroup),
                ("Save parameter preset…", Command::Preset(true)),
                ("Load parameter preset…", Command::Preset(false)),
            ] {
                let enabled = active.is_some() || matches!(cmd, Command::LoadGroup);
                if ui.add_enabled(enabled, Button::new(name)).clicked() {
                    command = Some(cmd);
                    ui.close();
                }
            }
        });
        if let Some(cmd) = command {
            ctx.request_repaint();
            match self.execute(&ctx, cmd, graph, selected) {
                Ok(fit) => return fit,
                Err(message) => {
                    self.tools.notice = Some((message, ctx.input(|i| i.time) + 3., true))
                }
            }
        }
        false
    }

    pub(super) fn notice(&mut self, p: &Painter, body: Rect) {
        if let Some((text, until, error)) = &self.tools.notice {
            let time = p.ctx().input(|i| i.time);
            if *until <= time {
                self.tools.notice = None;
                return;
            }
            let r = Rect::from_center_size(
                body.center_bottom() - vec2(0., 24.),
                vec2(body.width() - 20., 32.),
            );
            p.rect_filled(r, 5, BAR);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(12.),
                if *error { PINK } else { MINT },
            );
            p.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(*until - time));
        }
    }
}

pub(super) fn on_wire(curve: &CubicBezierShape, pos: Pos2) -> bool {
    if !Rect::from_points(&curve.points).expand(7.).contains(pos) {
        return false;
    }
    let mut last = curve.points[0];
    let mut hit = false;
    curve.for_each_flattened_with_t(0.25, &mut |point, _| {
        let delta = point - last;
        let t = ((pos - last).dot(delta) / delta.length_sq().max(0.001)).clamp(0., 1.);
        hit |= (last + delta * t).distance(pos) < 7.;
        last = point;
    });
    hit
}

/// Project a folded group onto its real boundary sockets. Never manufacture
/// graph nodes or rewrite links when the user expands or collapses a group.
#[derive(Default)]
pub(super) struct Layout {
    owners: HashMap<NodeId, usize>,
    boxes: BTreeMap<usize, Rect>,
    pins: HashMap<Socket, Pos2>,
}

impl Layout {
    pub(super) fn new(graph: &Graph) -> Self {
        let mut layout = Self::default();
        for (index, c) in graph
            .containers
            .iter()
            .enumerate()
            .filter(|(_, c)| c.closed)
        {
            for &id in &c.members {
                let owner = layout.owners.entry(id).or_insert(index);
                if graph.containers[*owner].members.len() < c.members.len() {
                    *owner = index;
                }
            }
        }
        let mut ordered: Vec<_> = graph.containers.iter().enumerate().collect();
        ordered.sort_by_key(|(_, c)| (!c.closed, c.members.len()));
        for (i, c) in ordered {
            if c.members
                .iter()
                .all(|id| layout.owners.get(id).is_some_and(|&o| o != i))
            {
                continue;
            }
            let mut bounds = Rect::NOTHING;
            for &id in &c.members {
                if let Some(&o) = layout.owners.get(&id)
                    && o != i
                {
                    if let Some(rect) = layout.boxes.get(&o) {
                        bounds = bounds.union(*rect);
                    }
                } else if let Some(n) = graph.get(id) {
                    bounds = bounds.union(node_bounds(n));
                }
            }
            if !bounds.is_positive() {
                continue;
            }
            if c.closed {
                layout.fold(graph, i, c, bounds);
            } else {
                let nested = graph
                    .containers
                    .iter()
                    .filter(|other| {
                        !other.closed
                            && other.members.len() < c.members.len()
                            && other.members.iter().all(|m| c.members.contains(m))
                    })
                    .count();
                let mut frame = bounds.expand(18. + nested as f32 * 9.);
                frame.min.y -= 27. * (1 + nested) as f32;
                layout.boxes.insert(i, frame);
            }
        }
        layout
    }

    fn fold(&mut self, graph: &Graph, i: usize, c: &Container, bounds: Rect) {
        let mut inputs = vec![];
        let mut outputs = vec![];
        for &id in &c.members {
            let Some(n) = graph.get(id) else {
                continue;
            };
            for slot in 0..n.input_socket_count() {
                let mut links = n.links().filter(|&l| n.link_socket(l) == slot).peekable();
                if links.peek().is_none()
                    || n.group_input()
                    || n.attribute_group(slot)
                    || (n.second_group() && slot == 1)
                    || (matches!(n.kind, Kind::Render(_)) && slot == 2)
                    || links.any(|l| {
                        graph
                            .source_node(l.from)
                            .is_some_and(|s| !c.members.contains(&s.id))
                    })
                {
                    inputs.push(Socket {
                        node: id,
                        port: Port::Input(slot),
                    });
                }
            }
            for port in n
                .has_output_port()
                .then_some(Port::Output)
                .into_iter()
                .chain(n.attribute_output().then_some(Port::Attributes))
                .chain(n.outputs.iter().map(|o| Port::Member(o.id)))
            {
                let (mut inside, mut outside) = (false, false);
                for other in &graph.nodes {
                    for l in other.links() {
                        let matched = match port {
                            Port::Member(pin) => l.from == pin,
                            Port::Attributes => l.from == id && other.is_collection_link(l),
                            Port::Output => {
                                l.from == id
                                    && (!n.attribute_output() || !other.is_collection_link(l))
                            }
                            _ => false,
                        };
                        if matched {
                            if c.members.contains(&other.id) {
                                inside = true;
                            } else {
                                outside = true;
                            }
                        }
                    }
                }
                if !inside || outside {
                    outputs.push(Socket { node: id, port });
                }
            }
        }
        let width = (26. * (inputs.len().max(outputs.len()) + 1) as f32).max(204.);
        let rect = Rect::from_center_size(bounds.center(), vec2(width, 60.));
        self.boxes.insert(i, rect);
        for (pins, y) in [(&inputs, rect.top()), (&outputs, rect.bottom())] {
            for (k, &socket) in pins.iter().enumerate() {
                self.pins.insert(
                    socket,
                    pos2(
                        rect.left() + rect.width() * (k + 1) as f32 / (pins.len() + 1) as f32,
                        y,
                    ),
                );
            }
        }
    }

    pub(super) fn bounds(&self, graph: &Graph) -> Rect {
        graph
            .nodes
            .iter()
            .filter(|n| !self.hidden(n.id))
            .map(node_bounds)
            .chain(self.boxes.values().copied())
            .fold(Rect::NOTHING, Rect::union)
    }

    pub(super) fn hidden(&self, id: NodeId) -> bool {
        self.owners.contains_key(&id)
    }
    pub(super) fn internal(&self, a: NodeId, b: NodeId) -> bool {
        self.hidden(a) && self.owners.get(&a) == self.owners.get(&b)
    }
    pub(super) fn node(&self, n: &Node) -> Rect {
        self.owners
            .get(&n.id)
            .and_then(|i| self.boxes.get(i))
            .copied()
            .unwrap_or_else(|| node_bounds(n))
    }
    pub(super) fn pin(&self, s: Socket) -> Option<Pos2> {
        self.pins.get(&s).copied()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        ui: &Ui,
        p: &Painter,
        slot: u32,
        graph: &Graph,
        selected: &mut Vec<NodeId>,
        editor: &mut NodeEditor,
        origin: Pos2,
        z: f32,
    ) -> (Vec2, Option<usize>) {
        let mut delta = Vec2::ZERO;
        let mut toggle = None;
        let mut boxes: Vec<_> = self.boxes.iter().collect();
        boxes.sort_by_key(|(i, _)| {
            (
                graph.containers[**i].closed,
                std::cmp::Reverse(graph.containers[**i].members.len()),
            )
        });
        for (&index, r) in boxes {
            let c = &graph.containers[index];
            let rect =
                Rect::from_min_max(origin + r.min.to_vec2() * z, origin + r.max.to_vec2() * z);
            let [r, g, b] = c.color;
            let tint = Color32::from_rgb(r, g, b);
            let chosen = c.members.iter().all(|id| selected.contains(id));
            let hit = if c.closed {
                rect
            } else {
                Rect::from_min_size(rect.min, vec2(rect.width(), 27. * z))
            };
            if !rect.intersects(p.clip_rect()) {
                continue;
            }
            let response = ui
                .interact(
                    hit.intersect(p.clip_rect()),
                    panel_id(slot, ("container", index)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            if response.clicked() || response.drag_started_by(PointerButton::Primary) {
                if !ui.input(|i| i.modifiers.shift) {
                    selected.clear();
                }
                for &id in &c.members {
                    if !selected.contains(&id) {
                        selected.push(id);
                    }
                }
                editor.drag_origin = graph.get(c.members[0]).unwrap().position.into();
            }
            if response.dragged_by(PointerButton::Primary)
                && let Some(d) = response.total_drag_delta()
            {
                let anchor = editor.grid.snap(editor.drag_origin + d / z);
                delta = Vec2::from(anchor) - Vec2::from(graph.get(c.members[0]).unwrap().position);
            }
            if c.group && response.double_clicked() {
                toggle = Some(index);
            }
            let border = if chosen { TEXT } else { tint };
            if c.closed {
                p.rect_filled(rect, 7, PANEL);
            }
            p.rect(
                rect,
                7,
                tint.gamma_multiply(if c.closed { 0.20 } else { 0.07 }),
                Stroke::new(if chosen { 1.8 } else { 1. }, border),
                StrokeKind::Inside,
            );
            if !c.closed {
                p.rect_filled(hit, 5, tint.gamma_multiply(0.20));
            }
            let at = hit.left_center() + vec2(12., if c.closed { -9. } else { 0. }) * z;
            let offset = if c.group {
                let icon = if c.closed { Icon::Right } else { Icon::Down };
                icon.draw(p, at + vec2(6. * z, 0.), 15. * z, tint);
                18. * z
            } else {
                0.
            };
            node_label(
                p,
                at + vec2(offset, 0.),
                &c.name,
                14. * z,
                hit.width() - 24. * z - offset,
            );
            if c.closed {
                label(
                    p,
                    at + vec2(0., 20. * z),
                    format!(
                        "{} node{}   ·   {} parameter{}",
                        c.members.len(),
                        if c.members.len() == 1 { "" } else { "s" },
                        c.exposed.len(),
                        if c.exposed.len() == 1 { "" } else { "s" }
                    ),
                    11. * z,
                    tint,
                );
            }
            response.on_hover_text(if c.group {
                "Double-click to expand or collapse. Edit exposed parameters in Node Properties."
            } else {
                "Drag to move the frame. Edit its name and color in Node Properties."
            });
        }
        (delta, toggle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_tools_presets_are_typed_and_atomic() {
        let mut g = Graph::default();
        let data = serde_json::to_string(&Preset::capture(g.get(1).unwrap()).unwrap()).unwrap();
        let preset = || serde_json::from_str::<Preset>(&data).unwrap();
        let r = ParameterRef::new(1, "radius");
        let initial = g.parameter_field(&r).unwrap().value;
        g.set_parameter(&r, Value::Float(2.5)).unwrap();
        assert_ne!(g.parameter_field(&r).unwrap().value, initial);
        let before = g.clone();
        assert!(preset().apply(&mut g, 2).is_err());
        let mut broken = preset();
        broken
            .parameters
            .insert("tube_radius".into(), Value::Text("bad".into()));
        assert!(broken.apply(&mut g, 1).is_err());
        assert_eq!(g, before);
        preset().apply(&mut g, 1).unwrap();
        assert_eq!(g.parameter_field(&r).unwrap().value, initial);
    }

    #[test]
    fn node_tools_group_pins_follow_original_links() {
        let mut g = Graph::default();
        let i = g.organize(&[2, 3], true).unwrap();
        let layout = Layout::new(&g);
        let pin = |node, port| Socket { node, port };
        assert!(layout.pin(pin(2, Port::Input(0))).is_some());
        assert!(layout.pin(pin(2, Port::Output)).is_none());
        assert!(layout.pin(pin(3, Port::Input(0))).is_none());
        assert!(layout.pin(pin(3, Port::Output)).is_some());
        assert!(layout.internal(2, 3));
        g.containers[i].closed = false;
        assert!(!Layout::new(&g).hidden(2));
        g.validate().unwrap();
    }
}
