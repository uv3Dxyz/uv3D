mod cut;
mod menu;

use crate::{
    geometry::Primitive,
    graph::{Connection, Graph, Kind, Node, NodeId},
    ui::*,
    viewport::Objects,
};
use eframe::egui::{epaint::CubicBezierShape, *};

const MASK: Color32 = Color32::from_rgb(255, 176, 81);
const NODE_SIZE: Vec2 = vec2(166., 36.);

impl Kind {
    pub fn style(&self) -> (Icon, Color32, &'static str) {
        match self {
            Self::Source(Primitive::Obj(_)) => (Icon::Load, MINT, "OBJ import"),
            Self::SaveObj(_) => (Icon::Save, MINT, "OBJ export"),
            Self::Source(Primitive::Tube(_)) => (Icon::Knot, PURPLE, "Mesh primitive"),
            Self::Source(Primitive::Cube { .. }) => (Icon::Cube, PURPLE, "Mesh primitive"),
            Self::Transform(_) => (Icon::Move, BLUE, "Geometry modifier"),
            Self::Material(_) => (Icon::Material, PINK, "Surface shading"),
            Self::JoinMesh => (Icon::Join, MINT, "Geometry modifier"),
            Self::Subset => (Icon::Subset, MINT, "Geometry modifier"),
            Self::ApplySubset(_) => (Icon::ApplySubset, MINT, "Geometry modifier"),
            Self::SurfaceDeform(_) => (Icon::SurfaceDeform, MINT, "Geometry modifier"),
            Self::Subdivision(_) => (Icon::Subdivision, MINT, "Geometry modifier"),
            Self::LoopCut(_) => (Icon::LoopCut, MINT, "Geometry modifier"),
            Self::Extrude(_) => (Icon::Extrude, MINT, "Geometry modifier"),
            Self::Inset(_) => (Icon::Inset, MINT, "Geometry modifier"),
            Self::Bevel(_) => (Icon::Bevel, MINT, "Geometry modifier"),
            Self::Delete(_) => (Icon::Delete, MINT, "Geometry modifier"),
            Self::Dissolve(_) => (Icon::Dissolve, MINT, "Geometry modifier"),
            Self::Merge(_) => (Icon::Merge, MINT, "Geometry modifier"),
            Self::Fill(_) => (Icon::Fill, MINT, "Geometry modifier"),
            Self::GridFill(_) => (Icon::GridFill, MINT, "Geometry modifier"),
            Self::TriangulateFaces(_) => (Icon::Triangulate, MINT, "Geometry modifier"),
            Self::TrisToQuads(_) => (Icon::TrisToQuads, MINT, "Geometry modifier"),
            Self::PokeFaces(_) => (Icon::PokeFaces, MINT, "Geometry modifier"),
            Self::Solidify(_) => (Icon::Solidify, MINT, "Geometry modifier"),
            Self::BridgeEdgeLoops(_) => (Icon::Bridge, MINT, "Geometry modifier"),
            Self::Attribute(_) => (Icon::Grid, MASK, "Attribute"),
            Self::GetAttribute(_) => (Icon::Grid, MASK, "Attribute filter"),
            Self::SmoothAttribute(_) => (Icon::Sliders, MASK, "Filter"),
            Self::ConvertAttribute(_) => (Icon::Convert, MASK, "Filter"),
            Self::AttributeMath(_) => (Icon::Math, MASK, "Filter"),
            Self::InvertAttribute => (Icon::Invert, MASK, "Filter"),
            Self::RemapAttribute(_) => (Icon::Curve, MASK, "Filter"),
            Self::SaveAttribute(_) => (Icon::Save, MASK, "JSON export"),
            Self::LoadAttribute(_) => (Icon::Load, MASK, "JSON import"),
        }
    }
}

fn node_size(node: &Node) -> Vec2 {
    let socket_width = 28. * (node.outputs.len() + 3) as f32;
    if matches!(
        node.kind,
        Kind::SaveAttribute(_)
            | Kind::LoadAttribute(_)
            | Kind::BridgeEdgeLoops(_)
            | Kind::SurfaceDeform(_)
            | Kind::TriangulateFaces(_)
    ) {
        return vec2(206_f32.max(socket_width), NODE_SIZE.y);
    }
    if node.attribute() {
        return vec2(182., NODE_SIZE.y);
    }
    vec2(NODE_SIZE.x.max(socket_width), NODE_SIZE.y)
}

fn node_bounds(node: &Node) -> Rect {
    Rect::from_center_size(node.position.into(), node_size(node))
}

#[derive(Clone, Copy, PartialEq, Debug, Hash)]
struct Socket {
    node: NodeId,
    port: Port,
}

#[derive(Clone, Copy, PartialEq, Debug, Hash)]
enum Port {
    Input(usize),
    Output,
    Attributes,
    Member(NodeId),
}

impl Socket {
    fn position(self, rect: Rect, node: &Node) -> Pos2 {
        if let Port::Input(slot) = self.port {
            pos2(
                rect.left()
                    + rect.width() * (slot + 1) as f32 / (node.input_socket_count() + 1) as f32,
                rect.top(),
            )
        } else if !node.outputs.is_empty() {
            let index = match self.port {
                Port::Output => 1,
                Port::Member(id) => 2 + node.outputs.iter().position(|o| o.id == id).unwrap_or(0),
                _ => node.outputs.len() + 2,
            };
            pos2(
                rect.left() + rect.width() * index as f32 / (node.outputs.len() + 3) as f32,
                rect.bottom(),
            )
        } else if node.kind.transfers_attributes() {
            let x = if self.port == Port::Attributes {
                node.input_socket_count()
            } else {
                1
            };
            pos2(
                rect.left() + rect.width() * x as f32 / (node.input_socket_count() + 1) as f32,
                rect.bottom(),
            )
        } else {
            rect.center_bottom()
        }
    }

    fn connect(self, end: Self, graph: &mut Graph) {
        let (output, to, slot) = match (self.port, end.port) {
            (Port::Output | Port::Attributes | Port::Member(_), Port::Input(i)) => {
                (self, end.node, i)
            }
            (Port::Input(i), Port::Output | Port::Attributes | Port::Member(_)) => {
                (end, self.node, i)
            }
            _ => return,
        };
        let Some(target) = graph.get(to) else { return };
        if let Port::Member(id) = output.port {
            graph.connect(id, to, slot);
            return;
        }
        let group = target.attribute_group(slot) || matches!(target.kind, Kind::GetAttribute(_));
        if output.port == Port::Attributes && !group {
            graph.connect_member(output.node, to, slot);
            return;
        }
        if group
            && output.port == Port::Output
            && graph
                .get(output.node)
                .is_some_and(|n| n.kind.transfers_attributes())
        {
            return;
        }
        graph.connect(output.node, to, slot);
    }
}

fn group_socket_menu(
    port: &Response,
    graph: &Graph,
    node: &Node,
    attributes: bool,
) -> Option<Connection> {
    let links = || node.links().filter(|l| l.group == attributes);
    let mut connected = links();
    let first = connected.next()?;
    if connected.next().is_none() {
        return port.secondary_clicked().then_some(first);
    }
    let mut remove = None;
    port.context_menu(|ui| {
        ui.set_min_width(160.);
        ui.set_max_width(320.);
        ui.strong(if attributes {
            "Disconnect attributes"
        } else {
            "Disconnect mesh"
        });
        ui.separator();
        ScrollArea::vertical().max_height(280.).show(ui, |ui| {
            for link in links() {
                if ui
                    .add(Button::new(graph.source_label(link.from)).truncate())
                    .clicked()
                {
                    remove = Some(link);
                    ui.close();
                }
            }
        });
    });
    remove
}

enum LinkAction {
    Expose(NodeId, NodeId),
    RemoveOutput(NodeId),
    Disconnect(Connection),
}

fn output_menu(port: &Response, graph: &Graph, node: &Node, kind: Port) -> Option<LinkAction> {
    let mut action = None;
    port.context_menu(|ui| {
        ui.set_min_width(196.);
        ui.set_max_width(360.);
        ScrollArea::vertical().max_height(344.).show(ui, |ui| {
            if kind == Port::Attributes {
                ui.strong("Expose attribute");
                let members = graph.attribute_members(node.id);
                if members.is_empty() {
                    ui.weak("Connect attributes to the wide orange input.");
                }
                let exposed: Vec<_> = node
                    .outputs
                    .iter()
                    .filter_map(|o| graph.output_member(o, &members))
                    .collect();
                for &member in &members {
                    let active = exposed.contains(&member);
                    if ui
                        .add_enabled(
                            !active && graph.attribute_domain(member).is_some(),
                            Button::new(graph.field_label(member))
                                .selected(active)
                                .truncate(),
                        )
                        .clicked()
                    {
                        action = Some(LinkAction::Expose(node.id, member));
                        ui.close();
                    }
                }
            }
            let id = match kind {
                Port::Member(id) => id,
                _ => node.id,
            };
            let mut found = false;
            for other in &graph.nodes {
                for link in other.links().filter(|l| l.from == id) {
                    let collection = node.kind.transfers_attributes()
                        && id == node.id
                        && other.is_collection_link(link);
                    if collection != (kind == Port::Attributes) {
                        continue;
                    }
                    if !found {
                        if kind == Port::Attributes {
                            ui.separator();
                        }
                        ui.strong("Disconnect");
                        found = true;
                    }
                    let name = format!("{} · {}", other.name, other.input_label(link));
                    if ui.add(Button::new(name).truncate()).clicked() {
                        action = Some(LinkAction::Disconnect(link));
                        ui.close();
                    }
                }
            }
            if let Port::Member(id) = kind {
                if found {
                    ui.separator();
                }
                if ui
                    .button("Remove output socket")
                    .on_hover_text("Also disconnects this socket’s wires.")
                    .clicked()
                {
                    action = Some(LinkAction::RemoveOutput(id));
                    ui.close();
                }
            } else if !found && kind == Port::Output {
                ui.weak("No connections");
            }
        });
    });
    action
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SnapGrid {
    enabled: bool,
    width: u32,
    height: u32,
}

impl Default for SnapGrid {
    fn default() -> Self {
        Self {
            enabled: true,
            width: 20,
            height: 20,
        }
    }
}

impl SnapGrid {
    fn step(self) -> Vec2 {
        vec2(self.width as f32, self.height as f32)
    }

    fn snap(self, position: Vec2) -> [f32; 2] {
        if !self.enabled {
            return position.into();
        }
        let step = self.step();
        ((position / step).round() * step).into()
    }

    fn show(&mut self, ui: &Ui, head: Rect) {
        let at = head.right_center() - vec2(80., 0.);
        if tool(ui, at, Icon::Magnet, "Snap to grid", self.enabled).clicked() {
            self.enabled = !self.enabled;
        }
        let arrow = hit(
            ui,
            Rect::from_center_size(at + vec2(26., 0.), vec2(20., 28.)),
            "grid settings",
        )
        .on_hover_text("Node grid settings");
        let color = highlight(ui.painter(), &arrow, false);
        Icon::Down.draw(ui.painter(), arrow.rect.center(), 14., color);
        Popup::from_toggle_button_response(&arrow)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(186.);
                let defaults = Self::default();
                let enabled = ui.checkbox(&mut self.enabled, "Snap to grid");
                toggle_shortcuts(ui, enabled.rect, &mut self.enabled, defaults.enabled);
                ui.separator();
                let mut fields = Parameters::begin(ui);
                for (title, value, default) in [
                    ("Grid width", &mut self.width, defaults.width),
                    ("Grid height", &mut self.height, defaults.height),
                ] {
                    ui.horizontal(|ui| {
                        ui.add_sized([100., 26.], Label::new(title));
                        let (_, rect) = ui.allocate_space(vec2(80., 26.));
                        fields.number(ui, rect, value, default, 4..=128, (0.5, 0, ""));
                    });
                }
                fields.finish(ui);
                if ui.button("Reset grid").clicked() {
                    *self = Self::default();
                }
            });
    }

    fn dots(self, p: &Painter, area: Rect, origin: Pos2, zoom: f32) {
        let mut step = self.step() * zoom;
        // Thin out dots at low zoom while keeping them on real grid points.
        while step.x < 9. {
            step.x *= 2.;
        }
        while step.y < 9. {
            step.y *= 2.;
        }
        let mut y = area.top() + (origin.y - area.top()).rem_euclid(step.y);
        while y < area.bottom() {
            let mut x = area.left() + (origin.x - area.left()).rem_euclid(step.x);
            while x < area.right() {
                p.circle_filled(pos2(x, y), 1., Color32::from_rgb(55, 57, 69));
                x += step.x;
            }
            y += step.y;
        }
    }
}

struct SelectionBox {
    start: Pos2,
    previous: Vec<NodeId>,
    additive: bool,
}

struct Placement {
    before: Graph,
    previous: Vec<NodeId>,
    offsets: Vec<(NodeId, Vec2)>,
    first_frame: bool,
}

mod editor_vec {
    use super::Vec2;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Vec2, serializer: S) -> Result<S::Ok, S::Error> {
        [v.x, v.y].serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec2, D::Error> {
        Ok(<[f32; 2]>::deserialize(d)?.into())
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct NodeEditor {
    #[serde(with = "editor_vec")]
    pan: Vec2,
    zoom: f32,
    #[serde(skip)]
    drag: Option<Socket>,
    #[serde(skip)]
    cut: cut::WireCut,
    #[serde(skip)]
    drag_origin: Vec2,
    #[serde(skip)]
    marquee: Option<SelectionBox>,
    #[serde(skip)]
    menu: menu::NodeMenu,
    #[serde(skip)]
    placement: Option<Placement>,
    #[serde(skip)]
    reveal: Option<NodeId>,
    #[serde(with = "editor_vec")]
    last_size: Vec2,
    pub(crate) grid: SnapGrid,
}

impl NodeEditor {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(4..=128).contains(&self.grid.width)
            || !(4..=128).contains(&self.grid.height)
            || !self.pan.is_finite()
            || !self.last_size.is_finite()
            || !(0.15..=2.).contains(&self.zoom)
                && !(self.zoom == 0. && self.last_size == Vec2::ZERO)
        {
            return Err("Invalid node editor grid or zoom.");
        }
        Ok(())
    }

    pub fn reset_view(&mut self) {
        self.last_size = Vec2::ZERO;
        self.drag = None;
        self.cut = Default::default();
        self.marquee = None;
    }

    pub fn placing(&self) -> bool {
        self.placement.is_some()
    }

    pub fn cancel_placement(&mut self, graph: &mut Graph, selected: &mut Vec<NodeId>) {
        if let Some(pending) = self.placement.take() {
            *graph = pending.before;
            *selected = pending.previous;
        }
    }

    pub fn reveal(&mut self, id: NodeId) {
        self.reveal = Some(id);
    }

    pub fn duplicate(&mut self, graph: &mut Graph, selected: &mut Vec<NodeId>) {
        if selected.is_empty() || self.placing() {
            return;
        }
        let before = graph.clone();
        let copies = graph.duplicate(selected);
        let previous = std::mem::replace(selected, copies);
        self.start_placement(before, previous, graph, selected);
    }

    fn start_placement(
        &mut self,
        before: Graph,
        previous: Vec<NodeId>,
        graph: &Graph,
        selected: &[NodeId],
    ) {
        let anchor = Vec2::from(graph.get(*selected.last().unwrap()).unwrap().position);
        let offsets = selected
            .iter()
            .map(|&id| (id, Vec2::from(graph.get(id).unwrap().position) - anchor))
            .collect();
        self.placement = Some(Placement {
            before,
            previous,
            offsets,
            first_frame: true,
        });
    }

    fn place(&mut self, ui: &Ui, body: Rect, graph: &mut Graph, selected: &mut Vec<NodeId>) {
        let Some(pending) = &mut self.placement else {
            return;
        };
        // The click that chose the menu entry must not also place the node.
        let started = std::mem::take(&mut pending.first_frame);
        if ui.input(|i| i.key_pressed(Key::Escape) || i.pointer.secondary_clicked()) {
            self.cancel_placement(graph, selected);
            ui.ctx().request_repaint();
            return;
        }
        if let Some(pos) = ui.ctx().pointer_hover_pos() {
            let anchor = Vec2::from(
                self.grid
                    .snap((body.clamp(pos) - body.center() - self.pan) / self.zoom),
            );
            for &(id, offset) in &pending.offsets {
                graph.get_mut(id).unwrap().position = (anchor + offset).into();
            }
            if body.contains(pos) {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                if !started && ui.input(|i| i.pointer.primary_clicked()) {
                    self.placement = None;
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    fn select_box(
        &mut self,
        canvas: &Response,
        graph: &Graph,
        selected: &mut Vec<NodeId>,
        node_rect: impl Fn(&Node) -> Rect,
    ) -> Option<Rect> {
        let ctx = &canvas.ctx;
        let shift = ctx.input(|i| i.modifiers.shift);
        if canvas.clicked() && !shift {
            selected.clear();
        }
        if canvas.drag_started_by(PointerButton::Primary)
            && let Some(start) = ctx.input(|i| i.pointer.press_origin())
        {
            self.marquee = Some(SelectionBox {
                start,
                previous: selected.clone(),
                additive: shift,
            });
        }
        let marquee = self.marquee.as_ref()?;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            selected.clone_from(&marquee.previous);
            self.marquee = None;
            return None;
        }
        let rect = ctx
            .pointer_interact_pos()
            .map(|pos| Rect::from_two_pos(marquee.start, pos).intersect(canvas.rect));
        if let Some(rect) = rect {
            selected.clear();
            if marquee.additive {
                selected.extend_from_slice(&marquee.previous);
            }
            for node in &graph.nodes {
                if rect.intersects(node_rect(node)) && !selected.contains(&node.id) {
                    selected.push(node.id);
                }
            }
        }
        if !canvas.dragged_by(PointerButton::Primary) {
            self.marquee = None;
            return None;
        }
        rect
    }

    fn fit(&mut self, graph: &Graph, size: Vec2) {
        if graph.nodes.is_empty() {
            self.pan = Vec2::ZERO;
            self.zoom = 1.;
            return;
        }
        let bounds = graph
            .nodes
            .iter()
            .map(node_bounds)
            .fold(Rect::NOTHING, Rect::union);
        let scale = (size - vec2(48., 32.)) / bounds.size();
        self.zoom = scale.x.min(scale.y).clamp(0.15, 1.10);
        self.pan = -bounds.center().to_vec2() * self.zoom;
    }

    /// Returns true when the user explicitly changes preview visibility.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
    ) -> bool {
        let head = header(ui, rect, Icon::Graph, "Node Editor");
        let body = Rect::from_min_max(head.left_bottom(), rect.max);
        let mut fit = self.last_size != body.size();
        self.last_size = body.size();
        let menu_open = Popup::is_any_open(ui.ctx());
        let already_placing = self.placing();
        let canvas = ui.interact(body, Id::unique("canvas"), Sense::click_and_drag());
        self.cut.update(
            ui,
            body,
            ui.is_enabled()
                && !menu_open
                && !already_placing
                && self.drag.is_none()
                && self.marquee.is_none(),
        );
        let cutting = self.cut.active();
        // Only a completed click opens search. Right drags still pan and a
        // socket owns its own click, including when it overlaps a node.
        let context_click = ui.is_enabled()
            && !cutting
            && !menu_open
            && !already_placing
            && self.drag.is_none()
            && ui.input(|i| i.pointer.secondary_clicked())
            && (canvas.secondary_clicked()
                || graph.nodes.iter().any(|node| {
                    ui.ctx()
                        .read_response(Id::unique(("node", node.id)))
                        .is_some_and(|r| r.secondary_clicked())
                }));
        if let Some((mut kind, interactive)) = self.menu.show(ui, head, body, context_click) {
            let before = interactive.then(|| graph.clone());
            if let Kind::Attribute(attribute) = &mut kind
                && let Some(&id) = selected.last()
                && graph.get(id).is_some_and(Node::mesh)
                && objects.editing(id)
                && objects.domain(id) == attribute.domain
            {
                *attribute = objects.capture(&graph.evaluate_node(id), id, false);
            }
            if let Kind::LoopCut(cut) = &mut kind
                && let Some(&id) = selected.last()
                && graph.get(id).is_some_and(Node::mesh)
                && let Some((part, edge)) = objects.active_edge(&graph.evaluate_node(id), id)
            {
                cut.part = part;
                cut.edge = edge;
            }
            let id = if matches!(kind, Kind::Subset)
                && let Some(&id) = selected.last()
                && graph.get(id).is_some_and(Node::mesh)
                && objects.editing(id)
                && objects.domain(id) == crate::graph::Element::Face
                && let scene = graph.evaluate_node(id)
                && objects.can_capture(&scene, id)
            {
                let mask = objects.capture(&scene, id, false);
                let faces = graph.add(Kind::Attribute(mask), Some(id));
                graph.add(kind, Some(faces))
            } else {
                graph.add_from_selection(kind, selected)
            };
            let previous = std::mem::replace(selected, vec![id]);
            if let Some(before) = before {
                self.start_placement(before, previous, graph, selected);
            } else {
                fit = true;
                let node = graph.get_mut(id).unwrap();
                node.position = self.grid.snap(node.position.into());
            }
        }
        self.grid.show(ui, head);
        fit |= tool(
            ui,
            head.right_center() - vec2(22., 0.),
            Icon::Fit,
            "Frame all nodes  (F)",
            false,
        )
        .clicked();
        let p = ui.painter().with_clip_rect(body);
        p.rect_filled(body, 0, CANVAS);
        if !cutting
            && (canvas.dragged_by(PointerButton::Middle)
                || canvas.dragged_by(PointerButton::Secondary))
        {
            self.pan += canvas.drag_delta();
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if ui.rect_contains_pointer(body)
            && !cutting
            && !ui.ctx().egui_wants_keyboard_input()
            && !menu_open
            && !self.placing()
            && !ui.input(|i| i.pointer.any_down())
        {
            fit |= ui.input(|i| i.key_pressed(Key::F));
            if ui.is_enabled()
                && let Some(command) = SelectionCommand::shortcut(ui.ctx())
            {
                command.apply_to_nodes(selected, graph.nodes.iter().map(|n| n.id));
            }
            if let Some(pos) = pointer
                && self.zoom > 0.
            {
                let scroll = ui.input(|i| i.smooth_scroll_delta().y);
                let zoom = (self.zoom * (scroll * 0.0025).exp()).clamp(0.15, 2.0);
                self.pan += (pos - body.center() - self.pan) * (1. - zoom / self.zoom);
                self.zoom = zoom;
            }
        }
        if fit {
            self.fit(graph, body.size());
        }
        let z = self.zoom;
        if let Some(id) = self.reveal.take()
            && let Some(node) = graph.get(id)
        {
            let center = Vec2::from(node.position) * z;
            if !body.contains_rect(Rect::from_center_size(
                body.center() + self.pan + center,
                node_size(node) * z,
            )) {
                self.pan = -center;
            }
        }
        self.place(ui, body, graph, selected);
        if head.width() >= 406. {
            right(
                ui.painter(),
                head.right_center() - vec2(112., 0.),
                format!("{:.0}%", 100. * z),
                13.,
                MUTED,
            );
        }
        let origin = body.center() + self.pan;
        self.grid.dots(&p, body, origin, z);
        if graph.nodes.is_empty() {
            p.text(
                body.center(),
                Align2::CENTER_CENTER,
                "Right-click or press Tab to add a node",
                FontId::proportional(14.),
                MUTED,
            );
        }
        let node_rect = |node: &Node| {
            Rect::from_center_size(origin + Vec2::from(node.position) * z, node_size(node) * z)
        };
        let selection_rect = if menu_open || already_placing || cutting {
            None
        } else {
            self.select_box(&canvas, graph, selected, node_rect)
        };
        for node in &graph.nodes {
            for link in node.links() {
                if let Some(source) = graph.source_node(link.from) {
                    let port = if source.id != link.from {
                        Port::Member(link.from)
                    } else if node.is_collection_link(link) && source.kind.transfers_attributes() {
                        Port::Attributes
                    } else {
                        Port::Output
                    };
                    let from = Socket {
                        node: source.id,
                        port,
                    }
                    .position(node_rect(source), source);
                    let to = Socket {
                        node: node.id,
                        port: Port::Input(node.link_socket(link)),
                    }
                    .position(node_rect(node), node);
                    let mut curve = wire(
                        from,
                        to,
                        z,
                        if link.group || node.mask_input(link.index) {
                            MASK
                        } else {
                            MINT
                        },
                    );
                    self.cut.preview(link, &mut curve, |point| {
                        body.contains(point)
                            && !graph.nodes.iter().any(|n| node_rect(n).contains(point))
                    });
                    p.add(curve);
                }
            }
        }
        let mut target = None;
        let mut action = None;
        let mut visibility = None;
        let mut nodes: Vec<_> = graph.nodes.iter().collect();
        nodes.sort_by_key(|node| selected.contains(&node.id));
        let shift = ui.input(|i| i.modifiers.shift);
        let mut move_by = Vec2::ZERO;
        for node in nodes {
            let area = node_rect(node);
            let drag = ui
                .interact(
                    area.intersect(body),
                    Id::unique(("node", node.id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            if drag.clicked() && !menu_open {
                objects.preview_output = None;
                if shift {
                    if selected.contains(&node.id) {
                        selected.retain(|&id| id != node.id);
                    } else {
                        selected.push(node.id);
                    }
                } else {
                    *selected = vec![node.id];
                }
                ui.ctx().request_repaint();
            }
            if drag.drag_started_by(PointerButton::Primary) {
                if !shift && !selected.contains(&node.id) {
                    selected.clear();
                }
                selected.retain(|&id| id != node.id);
                selected.push(node.id);
                self.drag_origin = node.position.into();
            }
            // Accumulate unsnapped pointer movement from the original grab.
            // Rounding each frame's delta would lose small movements.
            if drag.dragged_by(PointerButton::Primary)
                && let Some(delta) = drag.total_drag_delta()
            {
                let anchor = self.grid.snap(self.drag_origin + delta / z);
                move_by = Vec2::from(anchor) - Vec2::from(node.position);
            }
            if !area.expand(12.).intersects(body) {
                continue;
            }
            draw_node(
                &p,
                area,
                node,
                z,
                selected.contains(&node.id),
                selected.last() == Some(&node.id),
                drag.hovered(),
            );
            if node.name != node.kind.name() {
                drag.on_hover_text(format!("{}  ·  {}", node.name, node.kind.name()));
            }
            if node.mesh() {
                let eye = area.right_center() - vec2(18. * z, 0.);
                let toggle = ui
                    .interact(
                        Rect::from_center_size(eye, Vec2::splat(27. * z)).intersect(body),
                        Id::unique(("visibility", node.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if node.visible {
                        "Hide preview   •   Ctrl+click to show only this node"
                    } else {
                        "Show preview   •   Ctrl+click to show only this node"
                    });
                if toggle.clicked() {
                    let solo = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    visibility = Some((node.id, solo));
                }
                let icon = if node.visible {
                    Icon::Eye
                } else {
                    Icon::Hidden
                };
                let color = if toggle.hovered() {
                    TEXT
                } else if node.visible {
                    MINT
                } else {
                    MUTED
                };
                icon.draw(&p, eye, 17. * z, color);
            }
            let count = node.input_socket_count();
            let output = (!node.kind.sink()).then_some(Port::Output);
            let attributes = node.kind.transfers_attributes().then_some(Port::Attributes);
            let members = node.outputs.iter().map(|p| Port::Member(p.id));
            for kind in (0..count)
                .map(Port::Input)
                .chain(output)
                .chain(attributes)
                .chain(members)
            {
                let socket = Socket {
                    node: node.id,
                    port: kind,
                };
                let input = if let Port::Input(i) = kind {
                    Some(i)
                } else {
                    None
                };
                let pos = socket.position(area, node);
                let attribute_group = input.is_some_and(|i| node.attribute_group(i));
                let group = attribute_group || input.is_some() && node.group_input();
                let wide = group || kind == Port::Attributes;
                let extra_width = if wide { 9. * z.max(0.7) } else { 0. };
                let hit_size = Vec2::splat(20. * z.max(0.5)) + vec2(extra_width, 0.);
                let region = Rect::from_center_size(pos, hit_size).intersect(body);
                let port = ui
                    .interact(region, Id::unique(socket), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::Crosshair);
                if port.drag_started_by(PointerButton::Primary) {
                    self.drag = Some(socket);
                }
                let clicked = if cutting {
                    None
                } else if group {
                    group_socket_menu(&port, graph, node, attribute_group)
                        .map(LinkAction::Disconnect)
                } else if let Some(slot) = input {
                    if port.secondary_clicked() {
                        node.links()
                            .find(|l| !l.group && l.index == slot)
                            .map(LinkAction::Disconnect)
                    } else {
                        None
                    }
                } else {
                    output_menu(&port, graph, node, kind)
                };
                action = clicked.or(action);
                let over = pointer.is_some_and(|point| region.contains(point));
                if over {
                    target = Some(socket);
                }
                let mask = attribute_group
                    || matches!(kind, Port::Attributes | Port::Member(_))
                    || input.map_or_else(|| node.attribute(), |slot| node.mask_input(slot));
                let tint = if mask { MASK } else { MINT };
                if let Port::Member(id) = kind {
                    if port.clicked() {
                        *selected = vec![node.id];
                        objects.preview_output = (objects.preview_output != Some(id)).then_some(id);
                        ui.ctx().request_repaint();
                    }
                    port.on_hover_ui(|ui| {
                        ui.strong(graph.field_label(id));
                        ui.label("Click to preview weights. Drag to connect. Right-click to disconnect or remove the socket.");
                    });
                } else if attribute_group || kind == Port::Attributes {
                    port.on_hover_ui(|ui| {
                        let members = graph.attribute_members(node.id);
                        ui.strong(format!("{} · {}", if attribute_group {"Attributes input"} else {"Attributes output"}, members.len()));
                        ui.label(if attribute_group {"Connect attributes from the input mesh. Right-click to disconnect."} else {"Right-click to expose a single attribute or disconnect a wire. Drag to pass the group."});
                        for &id in members.iter().take(8) {
                            ui.label(graph.field_label(id));
                        }
                    });
                } else if group {
                    port.on_hover_ui(|ui| {
                        ui.strong(format!(
                            "Mesh inputs · {} connected",
                            node.inputs.iter().flatten().count()
                        ));
                        ui.label(
                            "Drag a mesh output here to add it. Right-click to disconnect a mesh.",
                        );
                    });
                } else if mask {
                    port.on_hover_text(match (&node.kind, input) {
                        (_, None) => "Attribute output",
                        (Kind::GetAttribute(_), _) => "Connect a modifier’s attributes output",
                        (Kind::AttributeMath(_), Some(0)) => "Attribute A",
                        (Kind::AttributeMath(_), Some(_)) => "Attribute B",
                        (Kind::SaveAttribute(_), _) => "Attribute to save",
                        (Kind::SmoothAttribute(_), _) => "Attribute to smooth",
                        (Kind::ConvertAttribute(_), _) => "Attribute to convert",
                        (Kind::InvertAttribute, _) => "Attribute to invert",
                        (Kind::RemapAttribute(_), _) => "Attribute to remap",
                        (Kind::Subset | Kind::ApplySubset(_), _) => {
                            "Face Attribute defining the subset"
                        }
                        _ => "Selection mask",
                    });
                } else if matches!(node.kind, Kind::SurfaceDeform(_)) {
                    port.on_hover_text(match input {
                        Some(0) => "Source · Rest surface",
                        Some(1) => "Target · Edited surface with the same topology as Source",
                        Some(_) => "Deform · Mesh that follows the surface",
                        None => "Deformed mesh",
                    });
                } else if matches!(node.kind, Kind::Subset | Kind::ApplySubset(_)) {
                    port.on_hover_text(match input {
                        Some(0) => "Original mesh",
                        Some(_) => "Edited subset mesh",
                        None if matches!(node.kind, Kind::Subset) => "Subset mesh",
                        None => "Full mesh with subset edits",
                    });
                } else if node.attribute() || matches!(node.kind, Kind::SaveObj(_)) {
                    port.on_hover_text("Mesh input");
                }
                let empty = if attribute_group {
                    node.attributes.is_empty()
                } else if group {
                    node.inputs.iter().all(Option::is_none)
                } else {
                    input.is_some_and(|i| node.inputs[i].is_none())
                };
                let (fill, stroke) = if empty {
                    (CANVAS, tint)
                } else {
                    (tint, CANVAS)
                };
                let radius = (if over { 5.8 } else { 4.5 }) * z.max(0.7);
                let fill = if over { TEXT } else { fill };
                let stroke = Stroke::new(1.5 * z, stroke);
                if wide {
                    let size = vec2(2. * radius + extra_width, 2. * radius);
                    p.rect(
                        Rect::from_center_size(pos, size),
                        radius,
                        fill,
                        stroke,
                        StrokeKind::Middle,
                    );
                } else {
                    p.circle(pos, radius, fill, stroke);
                    if let Port::Member(id) = kind
                        && objects.preview_output == Some(id)
                    {
                        p.circle_stroke(pos, radius + 2.5 * z, Stroke::new(1.5 * z, TEXT));
                    }
                }
            }
        }
        if let Some((id, solo)) = visibility {
            objects.preview_output = None;
            if solo {
                for node in &mut graph.nodes {
                    node.visible = node.id == id;
                }
            } else if let Some(node) = graph.get_mut(id) {
                node.visible = !node.visible;
            }
            ui.ctx().request_repaint();
        }
        if move_by != Vec2::ZERO {
            for node in &mut graph.nodes {
                if selected.contains(&node.id) {
                    node.position = (Vec2::from(node.position) + move_by).into();
                }
            }
            ui.ctx().request_repaint();
        }
        if let Some(rect) = selection_rect {
            p.rect(
                rect,
                2,
                Color32::from_rgba_unmultiplied(176, 150, 255, 36),
                Stroke::new(1.2, PURPLE),
                StrokeKind::Inside,
            );
        }
        match action {
            Some(LinkAction::Expose(node, member)) => {
                graph.expose(node, member);
            }
            Some(LinkAction::RemoveOutput(id)) => graph.remove_output(id),
            Some(LinkAction::Disconnect(link)) => graph.disconnect_link(link),
            None => {}
        }
        if let Some(start) = self.drag {
            if let Some(pos) = pointer
                && let Some(node) = graph.get(start.node)
            {
                let anchor = start.position(node_rect(node), node);
                let (from, to) = if matches!(start.port, Port::Input(_)) {
                    (pos, anchor)
                } else {
                    (anchor, pos)
                };
                p.add(wire(from, to, z, TEXT));
            }
            if ui.input(|i| i.pointer.button_released(PointerButton::Primary))
                && let Some(end) = target
            {
                start.connect(end, graph);
            }
            if ui.input(|i| !i.pointer.primary_down() || i.key_pressed(Key::Escape)) {
                self.drag = None;
            }
        }
        self.cut.finish_frame(&p, graph);
        visibility.is_some()
    }
}

fn wire(from: Pos2, to: Pos2, z: f32, color: Color32) -> CubicBezierShape {
    let delta = vec2(0., ((to.y - from.y).abs() * 0.55).max(20. * z));
    CubicBezierShape::from_points_stroke(
        [from, from + delta, to - delta, to],
        false,
        Color32::TRANSPARENT,
        Stroke::new(2.1 * z, color),
    )
}

fn draw_node(
    p: &Painter,
    rect: Rect,
    node: &Node,
    z: f32,
    selected: bool,
    active: bool,
    hover: bool,
) {
    let (icon, accent, _) = node.kind.style();
    let at = |x, y| rect.left_center() + vec2(x, y) * z;
    let r = (7. * z).round() as u8;
    p.rect_filled(
        rect.translate(vec2(0., 4.) * z).expand(2. * z),
        r,
        Color32::from_black_alpha(65),
    );
    p.rect_filled(
        rect,
        r,
        if selected && !active {
            Color32::from_rgb(50, 46, 68)
        } else {
            HEADER
        },
    );
    let tint = accent.gamma_multiply(0.18);
    p.rect_filled(
        Rect::from_min_max(rect.min, at(36., NODE_SIZE.y * 0.5)),
        CornerRadius {
            nw: r,
            ne: 0,
            sw: r,
            se: 0,
        },
        tint,
    );
    let outline = if selected {
        PURPLE
    } else if hover {
        MUTED
    } else {
        LINE
    };
    p.rect_stroke(
        rect,
        r,
        Stroke::new(
            if active {
                2.
            } else if selected {
                1.5
            } else {
                1.
            },
            outline,
        ),
        StrokeKind::Middle,
    );
    icon.draw(p, at(18., 0.), 18. * z, accent);
    let width = rect.width() - if node.mesh() { 78. } else { 54. } * z;
    node_label(p, at(46., 0.), &node.name, 14.5 * z, width);
}
