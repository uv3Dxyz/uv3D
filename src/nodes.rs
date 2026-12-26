mod cut;
mod inspect;
mod tools;
pub(crate) use inspect::viewer;
pub(crate) use tools::{copy_nodes, paste_nodes, properties as container_properties};
mod menu;
pub(crate) use cut::WireCut;
pub(crate) use menu::{MenuItem, geometry};

use crate::keymap::Action as Shortcut;
use crate::{
    geometry::{Primitive, splines::CurvePrimitive},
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
            Self::Timeline => (Icon::Timeline, BLUE, "Animation"),
            Self::MergeTimeline(_) => (Icon::Timeline, BLUE, "Additive animation layers"),
            Self::Viewer => (Icon::Eye, MINT, "Geometry inspection"),
            Self::Reroute => (Icon::Graph, MINT, "Wire routing"),
            Self::Addon(a) if a.generator() => (Icon::GridFill, PURPLE, "Add-on generator"),
            Self::Addon(_) => (Icon::Graph, MINT, "Add-on modifier"),
            Self::Mesh(_) => (Icon::GridFill, PURPLE, "Mesh data"),
            Self::Source(Primitive::Obj(_)) => (Icon::Load, MINT, "OBJ import"),
            Self::SaveObj(_) => (Icon::Save, MINT, "OBJ export"),
            Self::Source(Primitive::Tube(_)) => (Icon::Knot, PURPLE, "Mesh primitive"),
            Self::Source(Primitive::Cube { .. }) => (Icon::Cube, PURPLE, "Mesh primitive"),
            Self::Transform(_) => (Icon::Move, BLUE, "Geometry modifier"),
            Self::Bone(_) => (Icon::Bone, BLUE, "Rigging"),
            Self::Camera(_) => (Icon::Camera, BLUE, "View"),
            Self::Render(_) => (Icon::Camera, GOLD, "Rendering"),
            Self::Compositor(c) => (Icon::Material, GOLD, c.op.category()),
            Self::Constraint(_) => (Icon::Bone, PURPLE, "Constraint"),
            Self::BoneDeform(_) => (Icon::Bone, MINT, "Mesh deformation"),
            Self::BlendShape(_) => (Icon::BlendShape, MINT, "Mesh deformation"),
            Self::AutomaticWeights => (Icon::Bone, MASK, "Rigging"),
            Self::Material(_) => (Icon::Material, PINK, "Surface shading"),
            Self::Curve(_) => (Icon::Spline, MINT, "Curve"),
            Self::Spline(_) => (Icon::Spline, BLUE, "Curve primitive"),
            Self::CurvePrimitive(CurvePrimitive::Circle { .. }) => {
                (Icon::CurveCircle, BLUE, "Curve primitive")
            }
            Self::CurvePrimitive(CurvePrimitive::Line { .. }) => {
                (Icon::CurveLine, BLUE, "Curve primitive")
            }
            Self::CurveAttribute(..) => (Icon::Spline, MASK, "Curve attribute"),
            Self::JoinMesh => (Icon::Join, MINT, "Geometry modifier"),
            Self::JoinCurve => (Icon::Join, MINT, "Curve modifier"),
            Self::CurveToMesh { .. } => (Icon::GridFill, MINT, "Conversion"),
            Self::ExtrudeCurve { .. } => (Icon::Extrude, MINT, "Conversion"),
            Self::MeshToCurve => (Icon::Spline, MINT, "Conversion"),
            Self::Subset => (Icon::Subset, MINT, "Geometry modifier"),
            Self::ApplySubset(_) => (Icon::ApplySubset, MINT, "Geometry modifier"),
            Self::SurfaceDeform(_) => (Icon::SurfaceDeform, MINT, "Geometry modifier"),
            Self::MeshDeform(_) => (Icon::MeshDeform, MINT, "Geometry modifier"),
            Self::Shrinkwrap(_) => (Icon::Shrinkwrap, MINT, "Geometry modifier"),
            Self::SelectPointPairs(_) => (Icon::Grid, PURPLE, "Correspondences"),
            Self::SplinesToPointPairs(_) => (Icon::Spline, PURPLE, "Correspondences"),
            Self::RigidAlignment(_) => (Icon::Move, MINT, "Mesh alignment"),
            Self::SoftAlignment(_) => (Icon::Shrinkwrap, MINT, "Mesh alignment"),
            Self::FixSymmetry(_) => (Icon::FixSymmetry, MINT, "Mesh alignment"),
            Self::TransferMorphs(_) => (Icon::BlendShape, MINT, "Morph transfer"),
            Self::TransferAttributes(_) => (Icon::SurfaceDeform, MASK, "Attribute transfer"),
            Self::Uv(_) => (Icon::Grid, BLUE, "UV mapping"),
            Self::Sculpt(_) => (Icon::Brush, MINT, "Mesh deformation"),
            Self::SmoothMesh(_) => (Icon::SmoothMesh, MINT, "Geometry modifier"),
            Self::Process(_) => (Icon::SmoothMesh, MINT, "Mesh processing"),
            Self::LaplacianSmooth(_) => (Icon::LaplacianSmooth, MINT, "Geometry modifier"),
            Self::CorrectiveSmooth(_) => (Icon::CorrectiveSmooth, MINT, "Geometry modifier"),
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
    if matches!(node.kind, Kind::Reroute) && !node.thumbnail && !node.profile {
        return vec2(30., 24.);
    }
    let base = base_size(node);
    vec2(base.x, base.y + inspect::extra_height(node))
}
fn base_size(node: &Node) -> Vec2 {
    if matches!(&node.kind,Kind::Compositor(c) if matches!(c.op,crate::render::Op::Catalog(_))) {
        return vec2(
            216_f32.max((node.inputs.len() + 1) as f32 * 25.),
            NODE_SIZE.y,
        );
    }
    if matches!(node.kind, Kind::MergeTimeline(_)) {
        return vec2(
            248_f32.max((node.inputs.len() + 1) as f32 * 28.),
            NODE_SIZE.y,
        );
    }
    if node.kind.point_pairs() {
        return vec2(232., NODE_SIZE.y);
    }
    let socket_width = 28. * (node.outputs.len() + 3) as f32;
    if matches!(
        node.kind,
        Kind::SaveAttribute(_)
            | Kind::LoadAttribute(_)
            | Kind::BridgeEdgeLoops(_)
            | Kind::LaplacianSmooth(_)
            | Kind::CorrectiveSmooth(_)
            | Kind::SurfaceDeform(_)
            | Kind::TransferMorphs(_)
            | Kind::TransferAttributes(_)
            | Kind::AutomaticWeights
            | Kind::Constraint(_)
            | Kind::TriangulateFaces(_)
            | Kind::Timeline
            | Kind::Viewer
            | Kind::Addon(_)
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

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
struct Socket {
    node: NodeId,
    port: Port,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Port {
    Input(usize),
    Output,
    Attributes,
    Member(NodeId),
}

impl Socket {
    fn position(self, rect: Rect, node: &Node) -> Pos2 {
        if let Port::Input(slot) = self.port {
            if node.pose_node() {
                // Preserve both existing socket positions for older layouts.
                let fraction = [1. / 3., 2. / 3., 0.88][slot];
                return pos2(rect.left() + fraction * rect.width(), rect.top());
            }
            pos2(
                rect.left()
                    + rect.width() * (slot + 1) as f32 / (node.input_socket_count() + 1) as f32,
                rect.top(),
            )
        } else if node.automatic_weights() {
            let index = match self.port {
                Port::Member(id) => node.outputs.iter().position(|o| o.id == id).unwrap_or(0),
                _ => node.outputs.len(),
            };
            pos2(
                rect.left() + rect.width() * (index + 1) as f32 / (node.outputs.len() + 2) as f32,
                rect.bottom(),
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
        } else if node.attribute_output() {
            let slots = node.input_socket_count().max(2);
            let x = if self.port == Port::Attributes {
                slots
            } else {
                1
            };
            pos2(
                rect.left() + rect.width() * x as f32 / (slots + 1) as f32,
                rect.bottom(),
            )
        } else {
            rect.center_bottom()
        }
    }

    fn connect(self, end: Self, graph: &mut Graph, objects: &mut Objects) {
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
            && graph.get(output.node).is_some_and(|n| n.attribute_output())
        {
            return;
        }
        let transform_input = slot == 0 && matches!(target.kind, Kind::Transform(_));
        if graph.connect(output.node, to, slot) && transform_input {
            objects.inherit_mode(output.node, to);
        }
    }
}

fn group_socket_menu(
    port: &Response,
    graph: &Graph,
    node: &Node,
    socket: usize,
) -> Option<Connection> {
    let links = || {
        node.links()
            .filter(|&link| node.link_socket(link) == socket)
    };
    let mut connected = links();
    let first = connected.next()?;
    if connected.next().is_none() {
        return port.secondary_clicked().then_some(first);
    }
    let mut remove = None;
    port.context_menu(|ui| {
        ui.set_min_width(160.);
        ui.set_max_width(320.);
        ui.strong(if node.attribute_group(socket) {
            "Disconnect attributes"
        } else if matches!(node.kind, Kind::BlendShape(_)) {
            "Disconnect blend shape"
        } else if node.bone_group() {
            "Disconnect bone"
        } else if matches!(node.kind, Kind::JoinCurve | Kind::Curve(_)) {
            "Disconnect curve"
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
                    ui.weak(if node.automatic_weights() {
                        "Connect bones to the blue input."
                    } else {
                        "Connect attributes to the wide orange input."
                    });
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
                    let collection =
                        node.attribute_output() && id == node.id && other.is_collection_link(link);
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

    pub(crate) fn snap(self, position: Vec2) -> [f32; 2] {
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
    #[serde(skip)]
    tools: tools::Tools,
    #[serde(with = "editor_vec")]
    pan: Vec2,
    zoom: f32,
    #[serde(skip)]
    drag: Option<Socket>,
    #[serde(skip)]
    cut: cut::WireCut,
    #[serde(skip)]
    pub(crate) drag_origin: Vec2,
    #[serde(skip)]
    marquee: Option<SelectionBox>,
    #[serde(skip)]
    pub(crate) menu: menu::NodeMenu,
    #[serde(skip)]
    placement: Option<Placement>,
    #[serde(skip)]
    reveal: Option<NodeId>,
    #[serde(with = "editor_vec")]
    last_size: Vec2,
    #[serde(default)]
    manual_view: bool,
    #[serde(skip)]
    pub(crate) maximized: bool,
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
        self.manual_view = false;
        self.last_size = Vec2::ZERO;
        self.drag = None;
        self.cut = Default::default();
        self.marquee = None;
    }

    pub(crate) fn navigation(&self) -> Option<(Vec2, f32)> {
        self.manual_view.then_some((self.pan, self.zoom))
    }

    pub(crate) fn copy_view(&self) -> Self {
        Self {
            pan: self.pan,
            zoom: self.zoom,
            last_size: self.last_size,
            manual_view: self.manual_view,
            grid: self.grid,
            ..Default::default()
        }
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
        let last = *selected.last().unwrap();
        let anchor = if graph.containers.is_empty() {
            Vec2::from(graph.get(last).unwrap().position)
        } else {
            tools::Layout::new(graph)
                .node(graph.get(last).unwrap())
                .center()
                .to_vec2()
        };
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
                    if selected
                        .last()
                        .and_then(|&id| graph.get(id))
                        .is_some_and(|n| n.kind.timeline_node())
                    {
                        crate::timeline::request_panel(ui.ctx());
                    }
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    pub(crate) fn select_box(
        &mut self,
        canvas: &Response,
        selected: &mut Vec<NodeId>,
        nodes: impl Iterator<Item = (NodeId, Rect)>,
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
            for (id, bounds) in nodes {
                if rect.intersects(bounds) && !selected.contains(&id) {
                    selected.push(id);
                }
            }
        }
        if !canvas.dragged_by(PointerButton::Primary) {
            self.marquee = None;
            return None;
        }
        rect
    }

    pub(crate) fn begin_canvas(
        &mut self,
        ui: &Ui,
        rect: Rect,
        slot: u32,
        title: &str,
        bar_height: f32,
    ) -> (Rect, Response, bool) {
        let title = if rect.width() < 360. { "" } else { title };
        let head = header(ui, rect, Icon::Graph, title);
        let body = Rect::from_min_max(head.left_bottom() + vec2(0., bar_height), rect.max);
        // Keep a manually chosen center and zoom through splits, docking and
        // window resizes. F returns the editor to automatic framing.
        let fit = self.last_size == Vec2::ZERO
            || (!self.manual_view && !self.maximized && self.last_size != body.size());
        if !self.maximized || self.last_size == Vec2::ZERO {
            self.last_size = body.size();
        }
        let canvas = ui.interact(body, panel_id(slot, "canvas"), Sense::click_and_drag());

        (head, canvas, fit)
    }

    pub(crate) fn navigate(
        &mut self,
        ui: &Ui,
        head: Rect,
        canvas: &Response,
        mut fit: bool,
        cutting: bool,
        bounds: impl FnOnce() -> Rect,
    ) -> (Painter, f32, Option<SelectionCommand>) {
        let body = canvas.rect;
        let menu_open = Popup::is_any_open(ui.ctx());
        let mut selection = None;
        self.grid.show(ui, head);
        fit |= tool(
            ui,
            head.right_center() - vec2(22., 0.),
            Icon::Fit,
            &Shortcut::FrameNodes.tooltip(ui.ctx(), "Frame all nodes"),
            false,
        )
        .clicked();
        let p = ui.painter().with_clip_rect(body);
        p.rect_filled(body, 0, CANVAS);
        // A node or socket can own the drag response. Middle-button panning
        // still belongs to the canvas where the gesture started.
        if !cutting
            && ui.is_enabled()
            && !menu_open
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
            && body.contains(start)
            && ui.ctx().layer_id_at(start) == Some(ui.layer_id())
            && ui.input(|i| {
                i.pointer.button_down(PointerButton::Middle)
                    && !i.pointer.button_pressed(PointerButton::Middle)
                    && i.pointer.delta() != Vec2::ZERO
            })
        {
            self.pan += ui.input(|i| i.pointer.delta());
            self.manual_view = true;
        } else if !cutting && canvas.dragged_by(PointerButton::Secondary) {
            self.pan += canvas.drag_delta();
            self.manual_view = true;
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if ui.is_enabled()
            && crate::keymap::search::hot(ui, body)
            && !cutting
            && !ui.ctx().egui_wants_keyboard_input()
            && !menu_open
            && !self.placing()
            && !ui.input(|i| i.pointer.any_down())
        {
            fit |= Shortcut::FrameNodes.take(ui.ctx());
            selection = SelectionCommand::shortcut(ui.ctx());
            if let Some(pos) = pointer
                && self.zoom > 0.
            {
                let scroll = ui.input(|i| i.smooth_scroll_delta().y);
                let zoom = (self.zoom * (scroll * 0.0025).exp()).clamp(0.15, 2.0);
                self.manual_view |= zoom != self.zoom;
                self.pan += (pos - body.center() - self.pan) * (1. - zoom / self.zoom);
                self.zoom = zoom;
            }
        }
        if fit {
            self.manual_view = false;
            let bounds = bounds();
            if bounds.is_positive() {
                let scale = (body.size() - vec2(48., 32.)) / bounds.size();
                self.zoom = scale.x.min(scale.y).clamp(0.15, 1.10);
                self.pan = -bounds.center().to_vec2() * self.zoom;
            } else {
                self.pan = Vec2::ZERO;
                self.zoom = 1.;
            }
        }
        let z = self.zoom;

        if head.width() >= 448. {
            right(
                ui.painter(),
                head.right_center() - vec2(141., 0.),
                format!("{:.0}%", 100. * z),
                13.,
                MUTED,
            );
        }

        (p, z, selection)
    }

    pub(crate) fn draw_grid(&self, p: &Painter, body: Rect) -> Pos2 {
        let origin = body.center() + self.pan;
        self.grid.dots(p, body, origin, self.zoom);
        origin
    }

    // Tab can start interactive placement. Command Search and the Add button
    // use the same initialization but place the node immediately.
    pub(crate) fn add_choice(
        &mut self,
        ctx: &Context,
        (mut kind, interactive): (Kind, bool),
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
        view: &crate::viewport::Viewport,
    ) {
        if let Kind::Camera(camera) = &mut kind {
            *camera = view.capture_camera(graph);
        }
        if let Kind::Render(s) = &mut kind {
            s.camera = view.capture_camera(graph);
        }
        if let Kind::Bone(t) = &mut kind
            && selected
                .iter()
                .any(|&id| graph.get(id).is_some_and(Node::bone))
        {
            // Place a new child at the tip of the unit parent shape.
            t.pivot = [0., 1., 0.];
        }
        let before = interactive.then(|| graph.clone());
        let curve = kind.curve_domain().is_some();
        let whole = kind.spline_field();
        if let Kind::Attribute(attribute) | Kind::CurveAttribute(_, attribute) = &mut kind
            && let Some(&id) = selected.last()
            && graph.get(id).is_some_and(Node::mesh)
            && objects.editing(id)
            && graph.is_curve(id) == curve
            && objects.domain(id) == attribute.domain
        {
            let (_, scene) = graph.edit_input(id);
            *attribute = objects.capture(&scene, id, false);
            if whole {
                attribute.select_splines(&scene);
            }
        }
        if let Kind::LoopCut(cut) = &mut kind
            && let Some(&id) = selected.last()
            && graph.get(id).is_some_and(Node::mesh)
            && let Some((part, edge)) = objects.active_edge(&graph.edit_input(id).1, id)
        {
            cut.part = part;
            cut.edge = edge;
        }
        let id = if matches!(kind, Kind::Subset | Kind::MeshToCurve)
            && let Some(&id) = selected.last()
            && graph.get(id).is_some_and(Node::mesh)
            && !graph.is_curve(id)
            && objects.editing(id)
            && Some(objects.domain(id)) == kind.mask_domain()
            && let (source, scene) = graph.edit_input(id)
            && objects.can_capture(&scene, id)
        {
            let mask = objects.capture(&scene, id, false);
            let selection = graph.add(Kind::Attribute(mask), Some(source));
            graph.add(kind, Some(selection))
        } else {
            graph.add_from_selection(kind, selected)
        };
        if matches!(graph.get(id).unwrap().kind, Kind::Sculpt(_)) {
            objects.set_mode(graph, id, crate::viewport::Mode::Sculpt);
        } else if let Some(node) = graph.get(id)
            && matches!(node.kind, Kind::Transform(_))
            && let Some(input) = node.primary_input()
        {
            objects.inherit_mode(input, id);
        }
        let previous = std::mem::replace(selected, vec![id]);
        if let Some(before) = before {
            self.start_placement(before, previous, graph, selected);
        } else {
            let node = graph.get_mut(id).unwrap();
            node.position = self.grid.snap(node.position.into());
            let timeline = node.kind.timeline_node();
            tools::space_nodes(graph, &[id], self.grid);
            if timeline {
                crate::timeline::request_panel(ctx);
            }
        }
    }

    /// Returns true when the user explicitly changes preview visibility.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        (rect, slot): (Rect, u32),
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
        view: &crate::viewport::Viewport,
    ) -> bool {
        let (head, canvas, mut fit) = self.begin_canvas(ui, rect, slot, "Node Editor", 0.);
        let body = canvas.rect;
        fit |= self.commands(ui, head, body, graph, selected);
        let menu_open = Popup::is_any_open(ui.ctx());
        let already_placing = self.placing();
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
                        .read_response(panel_id(slot, ("node", node.id)))
                        .is_some_and(|r| r.secondary_clicked())
                }));
        if let Some(choice) = self
            .menu
            .show(ui, head, body, context_click, || menu::geometry().collect())
        {
            fit |= !choice.1;
            self.add_choice(ui.ctx(), choice, graph, selected, objects, view);
        }
        let mut layout = tools::Layout::new(graph);
        let (p, z, command) =
            self.navigate(ui, head, &canvas, fit, cutting, || layout.bounds(graph));
        if let Some(command) = command {
            command.apply_to_nodes(selected, graph.nodes.iter().map(|n| n.id));
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if let Some(id) = self.reveal.take()
            && let Some(node) = graph.get(id)
        {
            let center = layout.node(node).center().to_vec2() * z;
            if !body.contains_rect(Rect::from_center_size(
                body.center() + self.pan + center,
                node_size(node) * z,
            )) {
                self.pan = -center;
            }
        }
        self.place(ui, body, graph, selected);
        if already_placing {
            layout = tools::Layout::new(graph);
        }
        let origin = self.draw_grid(&p, body);
        if graph.nodes.is_empty() {
            p.text(
                body.center(),
                Align2::CENTER_CENTER,
                match Shortcut::AddNode.hint(ui.ctx()) {
                    keys if !keys.is_empty() => {
                        format!("Right-click or press {keys} to add a node")
                    }
                    _ => "Right-click to add a node".to_owned(),
                },
                FontId::proportional(14.),
                MUTED,
            );
        }
        let node_rect = |node: &Node| {
            let bounds = layout.node(node);
            Rect::from_center_size(origin + bounds.center().to_vec2() * z, bounds.size() * z)
        };
        let selection_rect = if menu_open || already_placing || cutting {
            None
        } else {
            self.select_box(
                &canvas,
                selected,
                graph.nodes.iter().map(|n| (n.id, node_rect(n))),
            )
        };
        let (mut move_by, toggle_group) =
            layout.draw(ui, &p, slot, graph, selected, self, origin, z);
        let socket_pos = |s: Socket, n: &Node| {
            layout.pin(s).map_or_else(
                || s.position(node_rect(n), n),
                |pin| origin + pin.to_vec2() * z,
            )
        };
        let mut reroute = None;
        let add_dot = canvas.double_clicked() && !menu_open && !cutting && !already_placing;
        for node in &graph.nodes {
            for link in node.links() {
                if let Some(source) = graph.source_node(link.from) {
                    if layout.internal(node.id, source.id) {
                        continue;
                    }
                    let port = if source.id != link.from {
                        Port::Member(link.from)
                    } else if node.is_collection_link(link) && source.attribute_output() {
                        Port::Attributes
                    } else {
                        Port::Output
                    };
                    let from = socket_pos(
                        Socket {
                            node: source.id,
                            port,
                        },
                        source,
                    );
                    let to = socket_pos(
                        Socket {
                            node: node.id,
                            port: Port::Input(node.link_socket(link)),
                        },
                        node,
                    );
                    let mut curve = wire(
                        from,
                        to,
                        z,
                        if matches!(node.kind, Kind::Compositor(_)) {
                            GOLD
                        } else if matches!(node.kind, Kind::Render(_)) && link.index < 2 {
                            BLUE
                        } else if link.group || node.mask_input(link.index) {
                            MASK
                        } else if node.pair_input(link.index) || node.constraint_input(link.index) {
                            PURPLE
                        } else if node.bone_input(link.index)
                            || node.kind.timeline_node()
                            || node.constraint()
                        {
                            BLUE
                        } else {
                            MINT
                        },
                    );
                    if add_dot
                        && !node.kind.image_node()
                        && !node.kind.timeline_node()
                        && !node.constraint()
                        && !node.constraint_input(link.index)
                        && let Some(pos) = pointer
                        && tools::on_wire(&curve, pos)
                    {
                        reroute = Some((link, self.grid.snap((pos - origin) / z)));
                    }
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
        let mut timeline_choice = None;
        let mut open_timeline = None;
        let mut nodes: Vec<_> = graph.nodes.iter().collect();
        nodes.sort_by_key(|node| selected.contains(&node.id));
        let shift = ui.input(|i| i.modifiers.shift);
        self.tools.caches.retain(|id, _| {
            graph
                .get(*id)
                .is_some_and(|n| inspect::extra_height(n) > 0.)
        });
        for node in nodes {
            let area = node_rect(node);
            let folded = layout.hidden(node.id);
            if !folded {
                let drag = ui
                    .interact(
                        area.intersect(body),
                        panel_id(slot, ("node", node.id)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Grab);
                if drag.double_clicked() && !menu_open && matches!(node.kind, Kind::Material(_)) {
                    crate::material::request(ui.ctx(), node.id);
                }
                if drag.double_clicked() && !menu_open && node.kind.timeline_node() {
                    open_timeline = Some(node.id);
                    crate::timeline::request_panel(ui.ctx());
                }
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
                let top = Rect::from_min_size(area.min, base_size(node) * z);
                if inspect::extra_height(node) > 0. && area.intersects(body) {
                    let content = Rect::from_min_max(top.left_bottom(), area.max);
                    inspect::draw(
                        self.tools.caches.entry(node.id).or_default(),
                        &p,
                        content,
                        z,
                        graph,
                        node,
                    );
                }
                let area = top;
                let timeline = node.kind.timeline_node();
                let visible = if timeline {
                    graph.timeline.active_id() == Some(node.id)
                } else {
                    node.visible
                };
                if timeline {
                    if visible {
                        right(
                            &p,
                            area.right_center() - vec2(36. * z, 0.),
                            graph.timeline.frame,
                            12. * z,
                            BLUE,
                        );
                    }
                    if matches!(node.kind, Kind::MergeTimeline(_)) {
                        drag.on_hover_text(format!(
                            "{} layers · Adjust weights in Node Properties",
                            node.inputs.iter().flatten().count()
                        ));
                    } else {
                        drag.on_hover_text(format!(
                            "{}  ·  Double-click to edit its keys",
                            node.name
                        ));
                    }
                } else if matches!(node.kind, Kind::Material(_)) {
                    drag.on_hover_text("Double-click to edit material nodes");
                } else if let Kind::Addon(a) = &node.kind {
                    if let Some(message) = a.problem() {
                        p.rect_stroke(
                            area.shrink(1.),
                            5.,
                            Stroke::new(1.4, PINK),
                            StrokeKind::Inside,
                        );
                        drag.on_hover_text(message);
                    } else {
                        drag.on_hover_text(format!(
                            "{} · {}\n{}",
                            a.addon, a.spec.label, a.spec.description
                        ));
                    }
                } else if node.name != node.kind.name() {
                    drag.on_hover_text(format!("{}  ·  {}", node.name, node.kind.name()));
                }
                if (node.displayable() && !matches!(node.kind, Kind::Reroute)) || timeline {
                    let eye = area.right_center() - vec2(18. * z, 0.);
                    let toggle = ui
                        .interact(
                            Rect::from_center_size(eye, Vec2::splat(27. * z)).intersect(body),
                            panel_id(slot, ("visibility", node.id)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(if timeline && visible {
                            "Hide this timeline and show the base pose"
                        } else if matches!(node.kind, Kind::MergeTimeline(_)) {
                            "Use the combined layers in the viewport"
                        } else if timeline {
                            "Use only this timeline’s keys in the viewport"
                        } else if node.visible {
                            "Hide preview   •   Ctrl+click to show only this node"
                        } else {
                            "Show preview   •   Ctrl+click to show only this node"
                        });
                    if toggle.clicked() {
                        if timeline {
                            timeline_choice = Some((!visible).then_some(node.id));
                        } else {
                            let solo = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                            visibility = Some((node.id, solo));
                        }
                    }
                    let icon = if visible { Icon::Eye } else { Icon::Hidden };
                    let color = if toggle.hovered() {
                        TEXT
                    } else if visible {
                        MINT
                    } else {
                        MUTED
                    };
                    icon.draw(&p, eye, 17. * z, color);
                }
            }
            let count = node.input_socket_count();
            let output = node.has_output_port().then_some(Port::Output);
            let attributes = node.attribute_output().then_some(Port::Attributes);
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
                if folded && layout.pin(socket).is_none() {
                    continue;
                }
                let pos = socket_pos(socket, node);
                let attribute_group = input.is_some_and(|i| node.attribute_group(i));
                let group = attribute_group
                    || (matches!(node.kind, Kind::Render(_)) && input == Some(2))
                    || input.is_some() && node.group_input()
                    || node.second_group() && input == Some(1);
                let wide = group || kind == Port::Attributes;
                let extra_width = if wide { 9. * z.max(0.7) } else { 0. };
                let hit_size = Vec2::splat(20. * z.max(0.5)) + vec2(extra_width, 0.);
                let region = Rect::from_center_size(pos, hit_size).intersect(body);
                let port = ui
                    .interact(region, panel_id(slot, socket), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::Crosshair);
                let port = if folded {
                    let role =
                        input.map_or_else(|| "Output".to_owned(), |i| format!("Input {}", i + 1));
                    port.on_hover_text(format!("{} · {role}", node.name))
                } else {
                    port
                };
                if port.drag_started_by(PointerButton::Primary) {
                    self.drag = Some(socket);
                }
                let clicked = if cutting {
                    None
                } else if group {
                    group_socket_menu(&port, graph, node, input.unwrap())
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
                let tint = if matches!(node.kind, Kind::Compositor(_))
                    || (matches!(node.kind, Kind::Render(_)) && input.is_none())
                {
                    GOLD
                } else if node.camera()
                    || (matches!(node.kind, Kind::Render(_)) && matches!(input, Some(0 | 1)))
                {
                    BLUE
                } else if mask {
                    MASK
                } else if input.map_or_else(
                    || node.constraint() || node.kind.point_pairs(),
                    |slot| node.constraint_input(slot) || node.pair_input(slot),
                ) {
                    PURPLE
                } else if node.kind.timeline_node()
                    || node.constraint()
                    || input.map_or_else(|| node.bone(), |slot| node.bone_input(slot))
                {
                    BLUE
                } else {
                    MINT
                };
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
                } else if node.kind.image_node() {
                    port.on_hover_text(node.kind.render_socket(input));
                } else if node.camera() {
                    port.on_hover_text("Camera · connect to Render");
                } else if node.constraint() {
                    port.on_hover_text(match input {
                        Some(0) => {
                            "Previous constraints · Connect another constraint to apply it first"
                        }
                        Some(2) => "Pole target · Optional Bone or Transform to guide the bend",
                        Some(_) => "Target · Connect a Bone or Transform output",
                        None if node.ik() => {
                            "Connect to the purple input of the last bone in the chain"
                        }
                        None => {
                            "Connect to the purple input of a Bone, Transform or another constraint"
                        }
                    });
                } else if input.is_some_and(|slot| node.constraint_input(slot)) {
                    port.on_hover_text("Constraints · Connect the last constraint in a stack");
                } else if node.kind.timeline_node() {
                    if let Some(i) = input {
                        let label = node.inputs[i]
                            .and_then(|id| graph.get(id))
                            .map_or("Connect a Timeline", |n| n.name.as_str());
                        port.on_hover_text(format!("Layer {} · {label}", i + 1));
                    } else {
                        port.on_hover_text("Connect to a Merge Timeline layer");
                    }
                } else if attribute_group && node.weight_group() {
                    port.on_hover_ui(|ui| {
                        let fields = graph.weight_fields(node);
                        ui.strong(format!("Vertex Attributes · {} available", fields.len()));
                        ui.label("Connect vertex weights or an attribute group. Pair them in Node Properties.");
                        for field in fields.iter().take(8) {
                            ui.label(graph.field_name(field.member));
                        }
                    });
                } else if node.kind.point_pairs() || node.kind.alignment() {
                    port.on_hover_text(match input {
                        Some(0) if matches!(node.kind, Kind::SplinesToPointPairs(_)) => {
                            "Floating · Mesh to draw on, or existing splines"
                        }
                        Some(1) if matches!(node.kind, Kind::SplinesToPointPairs(_)) => {
                            "Fixed · Mesh to draw on, or existing splines"
                        }
                        Some(0) => "Floating · Mesh to move",
                        Some(1) => "Fixed · Target geometry",
                        Some(2) if matches!(node.kind, Kind::SoftAlignment(_)) => {
                            "Point pairs · Optional landmarks"
                        }
                        Some(2) => "Point pairs · Matching landmarks",
                        Some(_) => "Influence · Optional vertex attribute from Floating",
                        None if node.kind.point_pairs() => {
                            "Point pairs · Connect to Rigid or Soft Alignment"
                        }
                        None => "Aligned floating mesh",
                    });
                } else if matches!(node.kind, Kind::BlendShape(_)) {
                    port.on_hover_ui(|ui| match input {
                        Some(0) => { ui.label("Deform · The base mesh at zero weight"); }
                        Some(_) => {
                            ui.strong(format!("Blend Shapes · {} connected", node.inputs.len() - 2));
                            ui.label("Add meshes with matching vertex order. Adjust each weight and pair its vertex attribute in Node Properties.");
                        }
                        None => { ui.label("Deformed mesh"); }
                    });
                } else if node.bone_group() && kind != Port::Attributes {
                    port.on_hover_ui(|ui| match input {
                        Some(0) if node.automatic_weights() => {
                            ui.label("Mesh · Geometry to weight in the rest pose");
                        }
                        Some(0) => {
                            ui.label("Mesh · Geometry to deform");
                        }
                        Some(_) => {
                            ui.strong(format!("Bones · {} connected", node.bones().count()));
                            ui.label("Connect bone outputs. Right-click to disconnect a bone.");
                        }
                        None => {
                            ui.label("Deformed mesh");
                        }
                    });
                } else if attribute_group || kind == Port::Attributes {
                    port.on_hover_ui(|ui| {
                        let members = graph.attribute_members(node.id);
                        ui.strong(format!("{} · {}", if attribute_group {"Attributes input"} else {"Attributes output"}, members.len()));
                        ui.label(if !attribute_group {
                            "Right-click to expose a single attribute or disconnect a wire. Drag to pass the group."
                        } else if matches!(node.kind, Kind::JoinCurve) {
                            "Connect Point or Spline attributes from the input curves. Right-click to disconnect."
                        } else {
                            "Connect attributes from the input mesh. Right-click to disconnect."
                        });
                        for &id in members.iter().take(8) {
                            ui.label(graph.field_label(id));
                        }
                    });
                } else if group {
                    port.on_hover_ui(|ui| {
                        let curve = matches!(node.kind, Kind::Curve(_) | Kind::JoinCurve);
                        ui.strong(format!(
                            "{} inputs · {} connected",
                            if curve { "Curve" } else { "Mesh" },
                            node.inputs.iter().flatten().count()
                        ));
                        ui.label(
                            if curve {"Drag a curve output here to add its splines. Right-click to disconnect."} else {"Drag a mesh output here to add it. Right-click to disconnect a mesh."},
                        );
                    });
                } else if mask {
                    port.on_hover_text(match (&node.kind, input) {
                        (_, None) => "Attribute output",
                        (Kind::GetAttribute(_), _) => "Connect a modifier’s attributes output",
                        (Kind::AttributeMath(_), Some(0)) => "Attribute A",
                        (Kind::Subdivision(_), Some(1)) => "Vertex Crease · Connect a Vertex Attribute. 0 smooths a vertex and 1 pins it in place.",
                        (Kind::Subdivision(_), Some(2)) => "Edge Crease · Connect an Edge Attribute. 0 smooths an edge and 1 keeps it sharp at every level.",
                        (Kind::MeshToCurve, Some(1)) => "Selection · Edge Attribute from the input mesh. Leave empty to convert all edges.",
                        (Kind::AttributeMath(_), Some(_)) => "Attribute B",
                        (Kind::SaveAttribute(_), _) => "Attribute to save",
                        (Kind::SmoothAttribute(_), _) => "Attribute to smooth",
                        (Kind::ConvertAttribute(_), _) => "Attribute to convert",
                        (Kind::InvertAttribute, _) => "Attribute to invert",
                        (Kind::RemapAttribute(_), _) => "Attribute to remap",
                        (Kind::Shrinkwrap(_), _) => "Influence · Optional Vertex Attribute from Source",
                        (Kind::TransferMorphs(_),_)=>"Influence · Vertex Attribute on Destination",
                        (Kind::FixSymmetry(_), _) => "Influence · A Vertex Attribute scales the symmetry correction",
                        (Kind::LaplacianSmooth(_), _) => "Influence · A Vertex Attribute scales Factor and Border on each pass",
                        (Kind::SmoothMesh(_) | Kind::CorrectiveSmooth(_), _) => "Influence · A Vertex Attribute multiplies Factor on each pass",
                        (Kind::SurfaceDeform(_) | Kind::MeshDeform(_), _) => {
                            "Influence · Optional Vertex Attribute from Deform. Zero pins a vertex and one applies full strength."
                        }
                        (Kind::Subset | Kind::ApplySubset(_), _) => {
                            "Face Attribute defining the subset"
                        }
                        _ => "Selection mask",
                    });
                } else if node.bone() {
                    port.on_hover_text(match input {
                        Some(0) => "Bone Parent · Inherit the parent bone’s transform",
                        Some(_) => "Mesh Display · Optional custom shape in bone space",
                        None => "Bone output · Connect to another bone’s parent input",
                    });
                } else if matches!(node.kind, Kind::CurveToMesh { .. }) {
                    port.on_hover_text(match input {
                        Some(0) => "Curve · Paths to convert",
                        Some(_) => "Profile Curve · Optional cross section swept along every path",
                        None => "Mesh output",
                    });
                } else if matches!(node.kind, Kind::ExtrudeCurve { .. }) {
                    port.on_hover_text(if input.is_some() {
                        "Curve · Open or closed paths to extrude"
                    } else {
                        "Mesh output"
                    });
                } else if matches!(node.kind, Kind::MeshToCurve) {
                    port.on_hover_text(if input.is_some() {
                        "Mesh · Edges to trace"
                    } else {
                        "Curve · Polyline splines"
                    });
                } else if matches!(node.kind, Kind::JoinCurve) {
                    port.on_hover_text(
                        "Joined curves with their original spline types and materials",
                    );
                } else if matches!(node.kind, Kind::FixSymmetry(_)) {
                    port.on_hover_text(if input.is_some() {
                        "Mesh with matching topology across the symmetry plane"
                    } else {
                        "Symmetric mesh with the original vertex order"
                    });
                } else if node.kind.single_mesh_deform() {
                    port.on_hover_text(if input.is_some() {
                        "Mesh to smooth"
                    } else {
                        "Smoothed mesh"
                    });
                } else if let Kind::Process(crate::modeling::Process::Boolean(op)) = node.kind {
                    port.on_hover_text(match input {
                        Some(0) => "Mesh A · Base solid and output material",
                        Some(_) => "Mesh B · Second solid or cutter for Difference",
                        None => op.name(),
                    });
                } else if matches!(node.kind, Kind::Sculpt(_)) {
                    port.on_hover_text(match input {
                        Some(0) => "Mesh · Geometry to sculpt",
                        Some(1) => "Reference · Projection surface and default clone source",
                        Some(_) => {
                            "Clone Source · Optional matching mesh for Clone and CloneProject"
                        }
                        None => "Sculpted mesh",
                    });
                } else if matches!(node.kind, Kind::Shrinkwrap(_)) {
                    port.on_hover_text(match input {
                        Some(0) => "Source · Mesh to wrap",
                        Some(_) => "Target · Surface to wrap onto",
                        None => "Wrapped mesh",
                    });
                } else if matches!(node.kind, Kind::MeshDeform(_)) {
                    port.on_hover_text(match input {
                        Some(0) => "Source · Closed rest cage",
                        Some(1) => "Target · Edited cage with the same topology as Source",
                        Some(_) => "Deform · Mesh inside the Source cage",
                        None => "Deformed mesh",
                    });
                } else if matches!(node.kind, Kind::TransferMorphs(_)) {
                    port.on_hover_text(match input {
                        Some(0) => "Base · Original source mesh",
                        Some(1) => "Morph · Edited source with matching vertex order",
                        Some(_) => "Destination · Mesh receiving the morph",
                        None => "Morphed destination mesh",
                    });
                } else if matches!(node.kind, Kind::TransferAttributes(_)) {
                    port.on_hover_text(if input.is_some() {
                        "Destination · Mesh to receive attributes"
                    } else {
                        "Destination mesh"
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
                    port.on_hover_text(if matches!(node.kind, Kind::CurveAttribute(..)) {
                        "Curve input"
                    } else {
                        "Mesh input"
                    });
                }
                let empty = if attribute_group {
                    node.attributes.is_empty()
                } else if matches!(node.kind, Kind::Render(_)) && group {
                    node.inputs[2].is_none()
                } else if node.second_group() && group {
                    node.inputs[1].is_none()
                } else if group {
                    node.inputs.iter().all(Option::is_none)
                } else {
                    input.is_some_and(|i| node.inputs.get(i).is_none_or(Option::is_none))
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
        if let Some(i) = toggle_group {
            graph.containers[i].closed = !graph.containers[i].closed;
            ui.ctx().request_repaint();
        }
        if let Some((link, pos)) = reroute
            && let Some(id) = graph.reroute(link, pos)
        {
            *selected = vec![id];
            ui.ctx().request_repaint();
        }
        if let Some(id) = open_timeline {
            graph.select_editor_timeline(id);
        }
        if let Some(choice) = timeline_choice {
            graph.activate_timeline(choice);
            ui.ctx().request_repaint();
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
                let anchor = socket_pos(start, node);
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
                start.connect(end, graph, objects);
            }
            if ui.input(|i| !i.pointer.primary_down() || i.key_pressed(Key::Escape)) {
                self.drag = None;
            }
        }
        self.cut
            .finish_frame(&p, |hits| graph.disconnect_links(hits));
        self.notice(&p, body);
        visibility.is_some()
    }
}

pub(crate) fn wire(from: Pos2, to: Pos2, z: f32, color: Color32) -> CubicBezierShape {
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
    if matches!(node.kind, Kind::Reroute) && inspect::extra_height(node) == 0. {
        p.rect(
            rect,
            8.,
            PANEL,
            Stroke::new(1.5, if selected { TEXT } else { MINT }),
            StrokeKind::Inside,
        );
        p.line_segment(
            [rect.center_top(), rect.center_bottom()],
            Stroke::new(z * 2., MINT),
        );
        return;
    }
    let (icon, accent, _) = node.kind.style();
    let accent = if node.muted { MUTED } else { accent };
    node_body(p, rect, z, (icon, accent), selected, active, hover);
    if node.muted {
        p.rect_filled(rect.shrink(2.), 5, BAR.gamma_multiply(0.65));
        p.line_segment(
            [
                rect.left_center() + vec2(4., 0.),
                rect.left_center() + vec2(38. * z, 0.),
            ],
            Stroke::new(2., PINK),
        );
    }
    let rect = Rect::from_min_size(rect.min, base_size(node) * z);
    let width = rect.width()
        - if node.kind.timeline_node() {
            130.
        } else if node.displayable() {
            78.
        } else {
            54.
        } * z;
    node_label(
        p,
        rect.left_center() + vec2(46. * z, 0.),
        &if node.muted {
            format!("Bypass · {}", node.name)
        } else {
            node.name.clone()
        },
        14.5 * z,
        width,
    );
}

pub(crate) fn node_body(
    p: &Painter,
    rect: Rect,
    z: f32,
    (icon, accent): (Icon, Color32),
    selected: bool,
    active: bool,
    hover: bool,
) {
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
        Rect::from_min_max(rect.min, at(36., 0.) + vec2(0., rect.height() * 0.5)),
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
    icon.draw(p, rect.min + vec2(18., 18.) * z, 18. * z, accent);
}
