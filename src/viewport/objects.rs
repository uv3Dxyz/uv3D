use super::{
    controls::Overlays,
    elements::{Edit, MeshCache},
    gizmo::Gizmo,
    operation::{Frame as TransformFrame, NodeTransform, Operation, Pivot, Settings, Target, Tool},
    paint::{Adjustment, Brush, Mirrors, Stroke as PaintStroke},
    pick::{Picker, View},
    selection::{EditCommand, Gesture, SelectionTools, ViewportTool},
    snap::Snapping,
    topology::{Step, Strip},
};
use crate::keymap::Action as Shortcut;
use crate::{
    geometry::Mesh,
    graph::{Attribute, AttributeType, Element, Graph, Kind, NodeId, Scene, Transform, Value},
    ui::SelectionCommand,
};
use eframe::egui::*;
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Object,
    Edit,
    Paint,
    Sculpt,
}

// Show new nodes and their properties immediately, while picking, snapping
// and proportional falloff continue to use the geometry before the gesture.
struct Activation {
    original: Option<Box<Graph>>,
    selected: Vec<NodeId>,
    outputs: BTreeMap<NodeId, NodeId>,
    previous: Vec<(NodeId, Option<Arc<Edit>>, bool)>,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Object => "Object Mode",
            Self::Edit => "Edit Mode",
            Self::Paint => "Paint Mode",
            Self::Sculpt => "Sculpt Mode",
        }
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Objects {
    #[serde(skip)]
    pub(crate) adaptive: super::adaptive::Adaptive,
    // Modal tools continue to use their starting view even across a divider.
    #[serde(skip)]
    pub tool_view: u32,
    #[serde(skip)]
    pub preview_output: Option<NodeId>,
    #[serde(default)]
    pub selection: SelectionTools,
    #[serde(default, skip_serializing)]
    pub gizmo: Gizmo,
    pub settings: Settings,
    pub snapping: Snapping,
    pub overlays: Overlays,
    // MeshCache holds a weak reference. Arc::make_mut invalidates the
    // display on edits without copying an otherwise unshared selection.
    pub(super) editing: BTreeMap<NodeId, Arc<Edit>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pivot_edits: BTreeSet<NodeId>,
    pub brushes: BTreeMap<NodeId, Brush>,
    #[serde(default)]
    pub library: super::sculpt::Library,
    #[serde(default)]
    pub sculpt_display: super::sculpt::SculptDisplay,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub typed_values: BTreeMap<NodeId, (AttributeType, Value)>,
    #[serde(skip)]
    projection: Option<(Arc<Picker>, Vec<glam::Mat4>)>,
    #[serde(skip)]
    stroke: Option<PaintStroke>,
    #[serde(skip)]
    pub(super) sculpt: Option<Box<super::sculpt::Stroke>>,
    #[serde(skip)]
    pub(super) sculpt_cache: Option<Box<super::sculpt::Cache>>,
    #[serde(skip)]
    pub(super) sculpt_build: Option<std::thread::JoinHandle<Box<super::sculpt::Cache>>>,
    #[serde(skip)]
    pub(super) sculpt_inputs: super::sculpt::SculptInputs,
    #[serde(skip)]
    pub(super) adjustment: Option<Adjustment>,
    #[serde(skip)]
    operation: Option<Operation>,
    #[serde(skip)]
    activation: Option<Activation>,
    #[serde(skip)]
    pub(super) bezier: Option<super::bezier::Handle>,
    #[serde(skip)]
    marquee: Option<Gesture>,
    #[serde(skip)]
    pub(super) cut: Option<super::cut::PickCut>,
    #[serde(skip)]
    pub(super) modeling: Option<Box<super::model_tool::Preview>>,
    #[serde(skip)]
    pub(super) pie: Option<super::mode_pie::ModePie>,
    #[serde(skip)]
    pub(super) edit_menu: Option<super::edit_menu::EditMenu>,
    #[serde(skip)]
    pub(super) edit_warning: Option<(&'static str, f64)>,
    #[serde(skip)]
    tool_scroll: bool,
    #[serde(skip)]
    pub(super) cache: MeshCache,
    #[serde(skip)]
    pub(crate) viewer_cache: Option<Box<MeshCache>>,
    #[serde(skip)]
    pub(super) pairs: Option<Box<super::pairs::PairView>>,
    #[serde(skip)]
    pub(super) uv: Option<Box<super::uv::Editor>>,
}

// Compare persistent settings without cloning render buffers, picks, or
// temporary selections on each frame. Entering Paint creates a default brush.
pub struct SavedTools {
    selection: SelectionTools,
    pivot_edits: BTreeSet<NodeId>,
    settings: Settings,
    snapping: Snapping,
    overlays: [bool; 4],
    brushes: BTreeMap<NodeId, Brush>,
    library: super::sculpt::Library,
    sculpt_display: super::sculpt::SculptDisplay,
    typed_values: BTreeMap<NodeId, (AttributeType, Value)>,
}

impl Default for SavedTools {
    fn default() -> Self {
        Self::capture(&Objects::default())
    }
}

impl SavedTools {
    pub fn capture(tools: &Objects) -> Self {
        Self {
            selection: tools.selection,
            pivot_edits: tools.pivot_edits.clone(),
            settings: tools.settings,
            snapping: tools.snapping,
            overlays: tools.overlays.flags(),
            brushes: tools.brushes.clone(),
            library: tools.library.clone(),
            sculpt_display: tools.sculpt_display,
            typed_values: tools.typed_values.clone(),
        }
    }

    pub fn matches(&self, tools: &Objects) -> bool {
        self.typed_values == tools.typed_values
            && self.library == tools.library
            && self.sculpt_display == tools.sculpt_display
            && self.selection == tools.selection
            && self.pivot_edits == tools.pivot_edits
            && self.settings == tools.settings
            && self.snapping == tools.snapping
            && self.overlays == tools.overlays.flags()
            && tools
                .brushes
                .iter()
                .all(|(id, b)| self.brushes.get(id).copied().unwrap_or_default() == *b)
            && self
                .brushes
                .iter()
                .all(|(id, b)| tools.brushes.get(id).copied().unwrap_or_default() == *b)
    }
}

impl Objects {
    pub fn begin_cut(&mut self, id: NodeId, replace: bool) {
        self.cut = Some(super::cut::PickCut::new(id, replace));
    }

    pub fn picking_cut(&self) -> bool {
        self.cut.is_some()
    }

    // egui spreads a single wheel notch over multiple frames. Consume its
    // tail even after confirming a tool so the camera stays where it was.
    pub fn consume_tool_scroll(&mut self, ctx: &Context) {
        let active = self.modeling.is_some()
            || self.cut.is_some()
            || self.menu_open()
            || self.operation.as_ref().is_some_and(|op| {
                op.supports_proportional() && self.settings.proportional.active(op.mask.is_some())
            });
        if !active && !self.tool_scroll {
            return;
        }
        ctx.input_mut(|i| {
            if i.events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel { .. }))
            {
                self.tool_scroll = active;
            } else if !i.is_scrolling() && i.smooth_scroll_delta() == Vec2::ZERO {
                self.tool_scroll = false;
            }
            if active || self.tool_scroll {
                i.smooth_scroll_delta = Vec2::ZERO;
            }
        });
    }

    pub fn end_interaction(&mut self, graph: &mut Graph, selected: &mut Vec<NodeId>) {
        self.restore_activation(graph, selected);
        self.cut = None;
        self.modeling = None;
        self.pie = None;
        self.edit_menu = None;
        self.stroke = None;
        if self.sculpt.take().is_some() {
            self.sculpt_cache = None;
        }
        self.operation = None;
        self.adjustment = None;
        self.marquee = None;
    }

    pub fn validate(&self, graph: &Graph) -> Result<(), &'static str> {
        if !(4.0..=300.).contains(&self.selection.radius) {
            return Err("Invalid selection radius.");
        }
        for (&id, edit) in &self.editing {
            if edit.painting && graph.attribute(id).is_none() {
                return Err("Paint mode requires an attribute.");
            }
            if edit.sculpting && !Mode::available(graph, id).contains(&Mode::Sculpt) {
                return Err("Sculpt mode requires a Sculpt node.");
            }
            edit.validate()?;
        }
        if [
            self.snapping.distance,
            self.snapping.angle,
            self.snapping.scale,
        ]
        .into_iter()
        .any(|step| !step.is_finite() || step <= 0.)
            || !self.settings.cursor.is_finite()
            || !super::proportional::Proportional::RANGE
                .contains(&self.settings.proportional.radius)
        {
            return Err("Invalid viewport settings.");
        }
        if self
            .typed_values
            .values()
            .any(|(t, v)| !v.matches(*t) || !v.finite())
            || self.brushes.values().any(|b| !b.valid())
            || !self.library.valid()
            || !self.sculpt_display.valid()
        {
            return Err("Invalid paint settings.");
        }
        Ok(())
    }

    pub fn retain(&mut self, graph: &Graph) {
        if let Some(tool) = self.gizmo.legacy.take()
            && self.selection.active == ViewportTool::Box
        {
            self.selection.active = ViewportTool::Gizmo(tool);
        }
        self.brushes.retain(|id, _| {
            graph.attribute(*id).is_some()
                || graph
                    .get(*id)
                    .is_some_and(|n| matches!(n.kind, Kind::Sculpt(_)))
        });
        self.library.retain(&self.brushes);
        self.typed_values
            .retain(|id, _| graph.attribute(*id).is_some());
        if self.brushes.is_empty() {
            self.projection = None;
        }
        if self.sculpt_cache.is_none() && self.sculpt_build.is_none() {
            self.sculpt_inputs = Default::default();
        }
        self.pivot_edits
            .retain(|&id| graph.get(id).is_some_and(|n| n.pose_node()));
        self.editing.retain(|id, edit| {
            let Some(node) = graph.get(*id) else {
                return false;
            };
            if node.bone() {
                // Older projects stored rest editing as Bone Edit Mode.
                self.pivot_edits.insert(*id);
                return false;
            }
            let mode = if edit.sculpting {
                Mode::Sculpt
            } else {
                Mode::Edit
            };
            if !Mode::available(graph, *id).contains(&mode) {
                return false;
            }
            if edit.sculpting
                && let Some(source) = Mode::source(graph, *id)
            {
                self.brushes.entry(source.id).or_default();
            }
            if let Some(a) = node.kind.attribute_data() {
                if a.domain != edit.domain {
                    let edit = Arc::make_mut(edit);
                    edit.domain = a.domain;
                    edit.clear();
                }
                return node.inputs[0].is_some();
            }
            if edit.domain != Element::Vertex && graph.is_curve(*id) {
                let edit = Arc::make_mut(edit);
                edit.domain = Element::Vertex;
                edit.clear();
            }
            node.displayable()
        });
    }

    pub fn editing(&self, id: NodeId) -> bool {
        self.editing.contains_key(&id)
    }

    pub fn pivot_edit(&self, id: NodeId) -> bool {
        self.pivot_edits.contains(&id)
    }

    pub fn toggle_pivot(&mut self, id: NodeId) {
        if !self.pivot_edits.remove(&id) {
            self.pivot_edits.insert(id);
        }
        self.bezier = None;
    }

    pub fn inherit_mode(&mut self, source: NodeId, output: NodeId) {
        if source != output {
            if let Some(state) = self.editing.get(&source) {
                self.editing.insert(output, state.clone());
            } else {
                self.editing.remove(&output);
            }
            self.pivot_edits.remove(&output);
        }
    }
    pub fn selecting(&self) -> bool {
        self.marquee.is_some()
    }
    pub fn selecting_objects(&self) -> bool {
        self.marquee.as_ref().is_some_and(Gesture::objects)
    }
    pub fn menu_open(&self) -> bool {
        self.pie.is_some() || self.edit_menu.is_some()
    }

    pub fn busy(&self) -> bool {
        self.cut.is_some()
            || self.modeling.is_some()
            || self.menu_open()
            || self.operation.is_some()
            || self.stroke.is_some()
            || self.sculpt.is_some()
            || self.adjustment.is_some()
            || self.selecting()
    }

    pub(crate) fn preparing_sculpt(&self) -> bool {
        self.sculpt_build.is_some() || self.sculpt_inputs.loading()
    }

    #[cfg(test)]
    pub(crate) fn sculpt_preview(&self) -> Mesh {
        self.sculpt_cache
            .as_ref()
            .unwrap()
            .live
            .read()
            .unwrap()
            .mesh
            .clone()
    }
    pub fn hint(&self) -> Option<String> {
        if let Some(preview) = &self.modeling {
            return Some(preview.hint());
        }
        if self.pie.is_some() {
            return Some("Choose a mode    •    Click or release the shortcut over a mode    •    Right click or Esc  Cancel".to_owned());
        }
        if self.edit_menu.is_some() {
            return Some("Choose an operation    •    Click or press Enter    •    Right click or Esc  Cancel".to_owned());
        }
        if self.picking_cut() {
            return Some("Hover an edge to preview   •   Wheel  Cuts   •   Left click  Confirm   •   Right click or Esc  Cancel".to_owned());
        }
        if self.adjustment.is_some() {
            return Some("Move mouse  Adjust     •     Left click or Enter  Confirm     •     Right click or Esc  Cancel".to_owned());
        }
        self.operation.as_ref().map(Operation::hint)
    }

    pub fn preview_transform(&self, id: NodeId) -> Option<Transform> {
        let op = self.operation.as_ref()?;
        let target = op.frame.targets.iter().find(|t| {
            t.node.as_ref().is_some_and(|node| node.id == id)
                || self
                    .activation
                    .as_ref()
                    .is_some_and(|a| a.outputs.get(&t.id) == Some(&id))
        })?;
        Some(op.for_target(target))
    }
    pub fn domain(&self, id: NodeId) -> Element {
        self.editing.get(&id).map_or(Element::Vertex, |s| s.domain)
    }

    pub fn mode(&self, id: NodeId) -> Mode {
        match self.editing.get(&id) {
            None => Mode::Object,
            Some(edit) if edit.sculpting => Mode::Sculpt,
            Some(edit) if edit.painting => Mode::Paint,
            Some(_) => Mode::Edit,
        }
    }

    pub fn set_mode(&mut self, graph: &Graph, id: NodeId, mode: Mode) {
        if mode != Mode::Object && !Mode::available(graph, id).contains(&mode) {
            return;
        }
        self.bezier = None;
        self.pivot_edits.remove(&id);
        if mode == Mode::Object {
            self.editing.remove(&id);
        } else {
            // Return to the element selection captured by a masked transform.
            if !self.editing(id)
                && let Some(node) = graph.get(id)
                && matches!(node.kind, Kind::Transform(_))
                && let Ok(Some(mask)) = graph.transform_mask(node)
            {
                self.show_selection(id, &mask);
                // Keep a matching source selection's hidden elements and
                // active element when explicitly switching back to Edit.
                if let Some(source) = node.inputs[0].and_then(|i| self.editing.get(&i))
                    && source.domain == mask.domain
                    && source.selected == self.editing[&id].selected
                {
                    self.editing.insert(id, source.clone());
                }
            }
            let edit = Arc::make_mut(self.editing.entry(id).or_default());
            edit.sculpting = mode == Mode::Sculpt;
            if edit.sculpting
                && let Some(source) = Mode::source(graph, id)
            {
                self.brushes.entry(source.id).or_default();
            }
            if let Some(attribute) = graph.attribute(id) {
                edit.domain = attribute.domain;
                edit.painting = mode == Mode::Paint;
                self.brushes.entry(id).or_default();
            }
        }
        self.marquee = None;
    }

    pub fn typed_value(
        values: &mut BTreeMap<NodeId, (AttributeType, Value)>,
        id: NodeId,
        ty: AttributeType,
    ) -> &mut Value {
        let entry = values.entry(id).or_insert_with(|| (ty, ty.initial()));
        if entry.0 != ty {
            *entry = (ty, ty.initial());
        }
        &mut entry.1
    }

    pub fn assignment(&self, id: NodeId, attribute: &Attribute) -> Value {
        let ty = attribute.data_type;
        match ty {
            AttributeType::Boolean | AttributeType::Float => self.brushes[&id].value(ty).into(),
            _ => self
                .typed_values
                .get(&id)
                .filter(|(t, _)| *t == ty)
                .map_or_else(|| ty.initial(), |(_, v)| v.clone()),
        }
    }

    pub fn assign_field(&mut self, graph: &mut Graph, scene: &Scene, id: NodeId, value: Value) {
        let whole = graph.get(id).is_some_and(|n| n.kind.spline_field());
        let Some(attribute) = graph.attribute_mut(id) else {
            return;
        };
        let mesh = self.mesh(scene, Some(id));
        if let Some(edit) = self.editing.get(&id) {
            let mut changes: super::FieldChanges = edit
                .selected
                .iter()
                .filter(|(_, indices)| !indices.is_empty())
                .map(|(key, indices)| {
                    (
                        key.clone(),
                        indices.iter().map(|&i| (i, value.clone())).collect(),
                    )
                })
                .collect();
            if whole {
                for part in &scene.parts {
                    if let Some(values) = changes.get_mut(&part.key) {
                        values.extend((0..part.shape.counts().0).map(|i| (i, value.clone())));
                    }
                }
            }
            attribute.write_values(scene, &mesh, id, changes);
        }
    }

    pub fn count(&self) -> usize {
        self.cache.count
    }

    pub fn hidden_count(&self) -> usize {
        self.cache.hidden_count
    }

    pub fn hidden_vertices(&self) -> usize {
        self.cache.hidden_vertices
    }

    pub fn select_model_result(&mut self, graph: &Graph, id: NodeId) {
        let scene = graph.evaluate_node(id);
        self.editing
            .insert(id, Self::model_result(graph, id, &scene));
    }

    pub(super) fn model_result(graph: &Graph, id: NodeId, scene: &Scene) -> Arc<Edit> {
        let mut state = Edit {
            domain: Element::Face,
            ..Default::default()
        };
        for (index, part) in scene
            .parts
            .iter()
            .filter(|part| part.owner == id)
            .enumerate()
        {
            if let Some((domain, selected)) = graph.models.selection(id, index, &part.shape)
                && (state.selected.is_empty() || domain == state.domain)
            {
                state.domain = domain;
                if selected.is_empty() {
                    continue;
                }
                state
                    .selected
                    .insert(part.key.clone(), selected.iter().copied().collect());
            }
        }
        Arc::new(state)
    }

    pub fn active_control(
        &self,
        scene: &Scene,
        id: NodeId,
    ) -> Option<(crate::graph::SplineRef, u32)> {
        let edit = self.editing.get(&id)?;
        let (key, point) = edit.active(scene, id)?;
        Some((key.into(), point))
    }

    pub fn active_edge(&self, scene: &Scene, id: NodeId) -> Option<(u32, u32)> {
        let state = self.editing.get(&id)?;
        if state.domain != Element::Edge {
            return None;
        }
        let (key, index) = state.active(scene, id)?;
        let part = scene.parts.iter().position(|p| &p.key == key)?;
        Some((part as u32 + 1, index + 1))
    }

    pub(super) fn select_new_loops(
        &mut self,
        scene: &Scene,
        id: NodeId,
        cut: crate::modeling::LoopCut,
        old_vertices: usize,
    ) {
        let Some(part) = scene.parts.get(cut.part as usize - 1) else {
            return;
        };
        let crate::geometry::Primitive::Obj(Some(mesh)) = &part.shape else {
            return;
        };
        let old = old_vertices as u32;
        // New vertices are appended in groups, one group per split edge.
        // Only edges between groups belong to a new loop.
        let edges = mesh
            .topology
            .edges
            .iter()
            .enumerate()
            .filter_map(|(i, &[a, b])| {
                (a >= old && b >= old && (a - old) / cut.cuts != (b - old) / cut.cuts)
                    .then_some(i as u32)
            })
            .collect::<std::collections::BTreeSet<_>>();
        if edges.is_empty() {
            return;
        }
        let edit = Arc::make_mut(self.editing.entry(id).or_default());
        edit.clear();
        edit.domain = Element::Edge;
        edit.hidden.clear();
        edit.selected.insert(part.key.clone(), edges);
    }

    pub fn can_capture(&self, scene: &Scene, id: NodeId) -> bool {
        self.editing.get(&id).is_some_and(|edit| {
            scene
                .parts
                .iter()
                .any(|p| edit.selected.get(&p.key).is_some_and(|set| !set.is_empty()))
        })
    }

    pub(super) fn model_input(
        &mut self,
        graph: &Graph,
        id: NodeId,
    ) -> Option<(NodeId, Scene, Attribute)> {
        let (source, input) = if graph.get(id)?.mesh() {
            graph.edit_input(id)
        } else {
            (graph.attribute_mesh(id)?, graph.attribute_preview(id))
        };
        if !self.can_capture(&input, id) {
            return None;
        }
        let mask = self.capture(&input, id, false);
        (mask.count() > 0).then_some((source, input, mask))
    }

    pub fn capture(&mut self, scene: &Scene, id: NodeId, individual: bool) -> Attribute {
        let mesh = self.mesh(scene, Some(id));
        let Some(edit) = self.editing.get(&id) else {
            return Attribute::default();
        };
        let mut attribute = edit.attribute(scene, &mesh, id);
        if individual && let Some(pivot) = self.cache.selection_center() {
            attribute.group_islands(scene, &mesh, id, pivot);
        }
        attribute
    }

    pub fn show_selection(&mut self, id: NodeId, attribute: &Attribute) {
        let edit = Arc::make_mut(self.editing.entry(id).or_default());
        if !attribute.parts.is_empty() {
            edit.domain = attribute.domain;
            edit.hidden.clear();
            edit.history.clear();
            edit.selected = attribute
                .parts
                .iter()
                .map(|(key, part)| (key.clone(), part.elements.iter().copied().collect()))
                .collect();
        }
        self.marquee = None;
    }

    pub fn mesh(&mut self, scene: &Scene, edit: Option<NodeId>) -> Arc<Mesh> {
        self.cache.update(
            scene,
            edit.and_then(|id| self.editing.get(&id).map(|state| (id, state))),
        )
    }

    pub fn display_mesh(
        &mut self,
        scene: &Scene,
        edit: Option<NodeId>,
        attribute: Option<&Attribute>,
    ) -> Arc<Mesh> {
        let mesh = self.mesh(scene, edit);
        let display = match attribute {
            Some(a) => self.cache.preview(scene, mesh, a, self.overlays.enabled),
            None => mesh,
        };
        self.cache.visible(display)
    }

    // Hover previews and strokes use the same uncolored mesh projection.
    // Changing the painted values alone doesn't invalidate the depth tiles.
    pub(super) fn paint_picker(&mut self, scene: &Scene, view: &View) -> Arc<Picker> {
        let mesh = self.mesh(scene, None);
        if let Some((picker, models)) = &self.projection
            && picker.matches(view)
            && std::ptr::eq(picker.mesh(), mesh.as_ref())
            && scene.parts.iter().map(|p| &p.model).eq(models)
        {
            return picker.clone();
        }
        let picker = Arc::new(Picker::new(view, scene, mesh));
        self.projection = Some((
            picker.clone(),
            scene.parts.iter().map(|p| p.model).collect(),
        ));
        picker
    }

    pub fn switch(&mut self, graph: &Graph, scene: &Scene, id: NodeId, to: Element) {
        if graph.attribute(id).is_some() || graph.is_curve(id) {
            return;
        }
        let mesh = self.mesh(scene, Some(id));
        if let Some(state) = self.editing.get_mut(&id).map(Arc::make_mut) {
            state.switch(to, scene, &mesh, id);
        }
    }

    pub(super) fn gesture_selection<'a>(&'a self, selected: &'a [NodeId]) -> &'a [NodeId] {
        self.activation.as_ref().map_or(selected, |a| &a.selected)
    }

    pub(super) fn gesture_graph<'a>(&'a self, graph: &'a Graph) -> &'a Graph {
        self.activation
            .as_ref()
            .and_then(|a| a.original.as_deref())
            .unwrap_or(graph)
    }

    fn restore_activation(&mut self, graph: &mut Graph, selected: &mut Vec<NodeId>) {
        if let Some(a) = self.activation.take() {
            if let Some(original) = a.original {
                *graph = *original;
            }
            *selected = a.selected;
            for (id, edit, pivot) in a.previous {
                self.editing.remove(&id);
                if let Some(edit) = edit {
                    self.editing.insert(id, edit);
                }
                if pivot {
                    self.pivot_edits.insert(id);
                }
            }
        }
    }

    fn activate(&mut self, graph: &mut Graph, selected: &mut [NodeId], op: &Operation) {
        let mut a = Activation {
            original: None,
            selected: selected.to_vec(),
            outputs: BTreeMap::new(),
            previous: Vec::new(),
        };
        for target in op.frame.targets.iter().filter(|t| t.influence.is_none()) {
            let id = target.id;
            let output = if let Some(node) = target.node {
                node.id
            } else {
                if a.original.is_none() {
                    let draft = graph.clone();
                    a.original = Some(Box::new(std::mem::replace(graph, draft)));
                }
                let source = graph.transform_output(id);
                let output = graph.add_transform(source, Transform::default(), op.mask.clone());
                graph.get_mut(output).unwrap().viewport_transform = true;
                output
            };
            if id != output {
                a.previous.push((
                    output,
                    self.editing.get(&output).cloned(),
                    self.pivot_edit(output),
                ));
                self.inherit_mode(id, output);
            }
            a.outputs.insert(id, output);
        }
        for slot in selected {
            if let Some(&output) = a.outputs.get(slot) {
                *slot = output;
            }
        }
        self.activation = Some(a);
    }

    fn update_operation(
        &mut self,
        starting: bool,
        ctx: &Context,
        view: &View,
        scene: &mut Scene,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
    ) {
        let mut op = self.operation.take().unwrap();
        let keys = crate::keymap::Keymap::current(ctx);
        ctx.input(|i| op.input(&i.events, starting, &mut self.settings.proportional, &keys));
        let cancel = ctx.input(|i| {
            i.key_pressed(Key::Escape) || i.pointer.button_pressed(PointerButton::Secondary)
        });
        let confirm = ctx.input(|i| {
            if op.drag {
                i.pointer.button_released(PointerButton::Primary)
            } else {
                i.pointer.primary_clicked() || i.key_pressed(Key::Enter)
            }
        });
        if cancel
            || (confirm && op.drag && !op.valid())
            || ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
            })
        {
            self.restore_activation(graph, selected);
            ctx.request_repaint();
            return;
        }
        let options = &mut self.settings.proportional;
        if op.supports_proportional() && options.active(op.mask.is_some()) {
            ctx.input(|i| options.resize(&i.events));
        }
        let was_active = op.influence.is_some();
        op.update_influence(*options, scene, self.gesture_graph(graph), view);
        let activate = starting || (op.mask.is_some() && was_active != op.influence.is_some());
        if activate {
            self.restore_activation(graph, selected);
        }
        if activate && let Some(mask) = &op.mask {
            // A soft selection needs its own Float attribute. Restore the
            // original selection's transform if O is toggled off mid-drag.
            let target = &mut op.frame.targets[0];
            if op.influence.is_none()
                && let Some(n) = graph.matching_transform(target.id, Some(mask))
            {
                *target = Self::node_target(graph, target.id, n, false);
                target.rotation = op.frame.local;
            } else {
                target.node = None;
            }
        }
        let snap = self.snapping.effective(ctx.input(|i| i.modifiers.ctrl));
        op.preview(
            view,
            ctx.pointer_interact_pos(),
            scene,
            self.gesture_graph(graph),
            snap,
        );
        if activate && op.bezier.is_none() {
            self.activate(graph, selected, &op);
        }
        if confirm && op.valid() {
            if let Some(handle) = op.bezier {
                if let Err(message) = handle.commit(scene, graph) {
                    self.edit_warning = Some((message, ctx.input(|i| i.time) + 3.));
                }
                ctx.request_repaint();
                return;
            }
            let activation = self.activation.take().unwrap();
            if let Some(original) = activation.original {
                // Graph snapshots omit caches. Reuse the live geometry cache
                // instead of rebuilding upstream modifiers after every move.
                graph.models = original.models;
            }
            for target in &op.frame.targets {
                let id = target.id;
                let transform = op.for_target(target);
                let Some(output) = target
                    .node
                    .map(|node| node.id)
                    .or_else(|| activation.outputs.get(&id).copied())
                else {
                    // Proportional neighbors may change as the radius changes.
                    let source = graph.transform_output(id);
                    graph.add_transform(source, transform, None);
                    continue;
                };
                let node = graph.get_mut(output).unwrap();
                match &mut node.kind {
                    Kind::Transform(t) | Kind::Bone(t) => *t = transform,
                    Kind::Camera(c) => c.transform = transform,
                    _ => unreachable!(),
                }
                if target.node.is_none()
                    && op.influence.is_some()
                    && let (Some(mask), Some(field)) = (&op.mask, node.inputs[1])
                {
                    *graph.attribute_mut(field).unwrap() = mask.clone();
                }
            }
            ctx.request_repaint();
        } else {
            self.operation = Some(op);
        }
    }

    pub(super) fn node_target(
        graph: &Graph,
        owner: NodeId,
        node: &crate::graph::Node,
        edit: bool,
    ) -> Target {
        let (initial, basis, parent, origin, rotation) = match node.kind {
            Kind::Camera(c) => {
                let t = c.transform;
                (
                    t,
                    glam::Quat::IDENTITY,
                    None,
                    t.translation.into(),
                    t.rotation(),
                )
            }
            Kind::Bone(t) => {
                let parent = graph.bone_space(node.inputs[0], &[]);
                let world = parent.child(if edit {
                    t
                } else {
                    graph.posed_transform(node, &[])
                });
                let rotation = if edit {
                    parent.rotation * t.pivot_rotation()
                } else {
                    world.rotation
                };
                (
                    t,
                    parent.rotation,
                    Some(parent),
                    world.matrix.w_axis.truncate(),
                    rotation,
                )
            }
            Kind::Transform(t) => {
                let input = graph.input_orientation(node);
                let pose = if edit {
                    t
                } else {
                    graph.posed_transform(node, &[])
                };
                let basis = t.orientation.basis(input);
                let rotation = if edit {
                    basis * t.pivot_rotation()
                } else {
                    pose.world_rotation(basis) * input * t.pivot_rotation()
                };
                (
                    t,
                    basis,
                    None,
                    Vec3::from(t.pivot) + basis * Vec3::from(pose.translation),
                    rotation,
                )
            }
            _ => unreachable!(),
        };
        Target {
            influence: None,
            id: owner,
            origin,
            rotation: rotation.normalize(),
            node: Some(NodeTransform {
                id: node.id,
                initial,
                basis,
                parent,
            }),
        }
    }

    fn frame(
        &self,
        graph: &Graph,
        scene: &Scene,
        selected: &[NodeId],
        drag_elements: bool,
        tool: Tool,
    ) -> Option<TransformFrame> {
        let id = *selected.last()?;
        if let Some(handle) = self.active_bezier(scene, id) {
            return handle.frame(scene, tool);
        }
        let edit = self.editing.get(&id);
        let mut targets = Vec::new();
        let pivot_edit = self.pivot_edit(id) && !drag_elements;
        for &owner in selected {
            if (edit.is_some() || pivot_edit) && owner != id {
                continue;
            }
            if (edit.is_none() || pivot_edit)
                && let Some(node) = graph
                    .get(owner)
                    .filter(|n| n.pose_node() || n.camera())
                    .or_else(|| graph.matching_transform(owner, None))
            {
                // A selected ancestor already carries the child through
                // this gesture. Applying a second delta would move it twice.
                if !pivot_edit
                    && selected.len() > 1
                    && ((node.bone() && graph.selected_ancestor(node, selected))
                        || (node.id != owner && selected.contains(&node.id)))
                {
                    continue;
                }
                targets.push(Self::node_target(graph, owner, node, pivot_edit));
                continue;
            }
            let mut parts = scene.parts.iter().filter(|p| p.owner == owner);
            let Some(first) = parts.next() else { continue };
            let mut sum = first.model.w_axis.truncate();
            let mut count = 1;
            for part in parts {
                sum += part.model.w_axis.truncate();
                count += 1;
            }
            targets.push(Target {
                influence: None,
                id: owner,
                origin: sum / count as f32,
                rotation: first.orientation,
                node: None,
            });
        }
        let active = targets.last()?;
        let local = active.rotation;
        let pivot = if pivot_edit {
            active.origin
        } else if let Some(state) = edit {
            if self.cache.count == 0 {
                return None;
            }
            match self.settings.pivot {
                Pivot::Active => self.cache.active_center(scene, id, state)?,
                Pivot::Cursor => self.settings.cursor,
                _ => self.cache.selection_center()?,
            }
        } else {
            match self.settings.pivot {
                Pivot::Cursor => self.settings.cursor,
                Pivot::Active => active.origin,
                _ => targets.iter().map(|t| t.origin).sum::<Vec3>() / targets.len() as f32,
            }
        };
        Some(TransformFrame {
            targets,
            pivot,
            local,
            pivot_edit,
        })
    }

    pub fn overlay(
        &mut self,
        p: &Painter,
        view_id: Id,
        view: &View,
        scene: &Scene,
        selected: &[NodeId],
        graph: &Graph,
    ) {
        if let Some(m) = &self.marquee {
            m.draw(p);
        }
        if selected
            .last()
            .is_some_and(|&id| self.editing(id) && graph.attribute(id).is_some())
        {
            return;
        }
        if self.overlays.enabled {
            self.settings.draw_cursor(p, view);
        }
        if self.selection.active == ViewportTool::Expose
            && !self.busy()
            && let Some(&id) = selected.last()
        {
            self.draw_knots(p, view, scene, id);
            return;
        }
        let gizmo = self.selection.gizmo();
        let draw_pivot = selected.last().is_some_and(|&id| self.pivot_edit(id));
        let frame = if !self.busy() && (gizmo.is_some() || draw_pivot) {
            self.frame(graph, scene, selected, false, gizmo.unwrap_or(Tool::Move))
        } else {
            None
        };
        self.gizmo.show(
            p,
            (view_id, view),
            frame.as_ref(),
            self.settings.orientation,
            gizmo,
            self.operation.as_ref(),
        );
        if let Some(&id) = selected.last()
            && self.editing(id)
            && graph.is_curve(id)
            && !self.pivot_edit(id)
        {
            self.draw_handles(p, view, scene, id);
        }
    }

    // True when the current interaction owns the pointer instead of the camera.
    pub fn interact(
        &mut self,
        response: &Response,
        view: &View,
        scene: &mut Scene,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        camera: Option<NodeId>,
    ) -> bool {
        let ctx = &response.ctx;
        if let Some(gesture) = &mut self.marquee {
            if gesture.update(ctx, view.rect, scene, selected, &mut self.editing) {
                self.marquee = None;
            }
            return true;
        }
        if self.operation.is_some() {
            self.update_operation(false, ctx, view, scene, graph, selected);
            return true;
        }
        let edit = selected.last().copied().filter(|&id| self.editing(id));
        let attribute = edit.filter(|&id| graph.attribute(id).is_some());
        if self.bezier.is_some() && edit.and_then(|id| self.active_bezier(scene, id)).is_none() {
            self.bezier = None;
        }
        let whole = attribute
            .and_then(|id| graph.get(id))
            .is_some_and(|n| n.kind.spline_field());
        if let Some(id) = attribute.filter(|&id| self.mode(id) == Mode::Paint) {
            if let Some(adjustment) = &self.adjustment {
                if adjustment.update(ctx, self.brushes.get_mut(&id).unwrap()) {
                    self.adjustment = None;
                }
                return true;
            }
            let brush = self.brushes[&id];
            if self.stroke.is_none()
                && let Some(control) = Adjustment::begin(response, brush)
            {
                self.adjustment = Some(control);
                return true;
            }
            if self.stroke.is_none()
                && response.enabled()
                && super::paint::over_canvas(response)
                && (response.is_pointer_button_down_on() || response.clicked())
                && ctx.input(|i| i.pointer.primary_pressed())
            {
                let picker = if graph.is_curve(id) {
                    let mut picker = Picker::new(view, scene, self.mesh(scene, None));
                    picker.whole_splines = whole;
                    Arc::new(picker)
                } else {
                    self.paint_picker(scene, view)
                };
                self.stroke = Some(PaintStroke::new(
                    graph.attribute(id).unwrap(),
                    brush,
                    self.assignment(id, graph.attribute(id).unwrap()),
                    Mirrors::new(brush.symmetry, scene, &picker, self.cache.surface_brush()),
                    picker,
                ));
            }
            if let Some(stroke) = &mut self.stroke {
                if stroke.update(ctx, view, scene, graph.attribute_mut(id).unwrap(), id) {
                    self.stroke = None;
                }
                return true;
            }
        }
        let shift = ctx.input(|i| i.modifiers.shift);
        let ctrl = ctx.input(|i| i.modifiers.command || i.modifiers.ctrl);
        let start = response.drag_started_by(PointerButton::Primary);
        let press = ctx.input(|i| i.pointer.press_origin());
        let pointer = ctx.pointer_interact_pos();
        if attribute.is_none()
            && shift
            && response.secondary_clicked()
            && let Some(pos) = pointer
        {
            let mesh = self.mesh(scene, edit);
            self.settings.cursor = Picker::new(view, scene, mesh).cursor(pos, self.settings.cursor);
            ctx.request_repaint();
            return true;
        }
        let can_select = response.enabled()
            && crate::keymap::search::hovered(response)
            && !ctx.egui_wants_keyboard_input()
            && !Popup::is_any_open(ctx)
            && ctx.input(|i| !i.pointer.any_down());
        let painting = attribute.is_some_and(|id| self.mode(id) == Mode::Paint);
        if can_select
            && !painting
            && let Some(id) = edit
            && let Some(command) = EditCommand::shortcut(ctx)
        {
            let mesh = self.mesh(scene, edit);
            let state = Arc::make_mut(self.editing.get_mut(&id).unwrap());
            match command {
                EditCommand::LinkedUnderCursor => {
                    let picker = Picker::new(view, scene, mesh).with_xray(self.selection.xray);
                    if let Some(pos) = crate::keymap::search::origin(ctx).or(pointer)
                        && let Some(hit) = picker.linked_seed(scene, pos, id, state.domain)
                    {
                        state.select_linked(scene, picker.mesh(), id, Some(hit));
                    }
                }
                EditCommand::LinkedToSelection => state.select_linked(scene, &mesh, id, None),
                EditCommand::HideSelected => state.hide(scene, &mesh, id, false),
                EditCommand::HideUnselected => state.hide(scene, &mesh, id, true),
                EditCommand::Reveal => state.reveal(scene, id),
                EditCommand::Lasso => self.selection.active = ViewportTool::Lasso,
            }
            ctx.request_repaint();
            return true;
        }
        if can_select
            && !painting
            && let Some(id) = edit
            && let Some(step) = Step::shortcut(ctx)
        {
            let mesh = self.mesh(scene, edit);
            Arc::make_mut(self.editing.get_mut(&id).unwrap())
                .step_selection(scene, &mesh, id, step);
            ctx.request_repaint();
            return true;
        }
        if can_select
            && !painting
            && let Some(command) = SelectionCommand::shortcut(ctx)
        {
            if let Some(id) = edit {
                let state = Arc::make_mut(self.editing.get_mut(&id).unwrap());
                match command {
                    SelectionCommand::Invert => state.invert(scene, id),
                    SelectionCommand::Deselect => state.clear(),
                }
            } else {
                command.apply_to_nodes(
                    selected,
                    scene
                        .parts
                        .iter()
                        .map(|p| p.owner)
                        .chain(super::camera::visible(graph, camera).map(|(id, _)| id)),
                );
            }
            ctx.request_repaint();
            return true;
        }
        let shortcuts = can_select;
        if shortcuts && !painting {
            self.selection.shortcuts(ctx, edit.is_some());
        }
        if self.selection.active == ViewportTool::Expose && edit.is_some() {
            if response.secondary_clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.selection.active = ViewportTool::Box;
                ctx.request_repaint();
                return true;
            }
            if response.clicked() || start {
                if let Some(pos) = press.or(pointer) {
                    self.pick_knot(ctx, view, scene, graph, selected, pos);
                }
                return true;
            }
            return false;
        }
        let tool = if shortcuts && attribute.is_none() {
            [
                (Shortcut::Move, Tool::Move),
                (Shortcut::Rotate, Tool::Rotate),
                (Shortcut::Scale, Tool::Scale),
            ]
            .into_iter()
            .find(|(k, _)| k.take(ctx))
            .map(|(_, tool)| tool)
        } else {
            None
        };
        // A number received in the same frame as G/R/S belongs to that transform.
        if shortcuts
            && tool.is_none()
            && let Some(id) = edit
        {
            for (key, to) in [
                (Shortcut::Vertex, Element::Vertex),
                (Shortcut::Edge, Element::Edge),
                (Shortcut::Face, Element::Face),
            ] {
                if key.take(ctx) {
                    self.switch(graph, scene, id, to);
                    ctx.request_repaint();
                }
            }
            if self.mode(id) == Mode::Paint {
                let brush = self.brushes.get_mut(&id).unwrap();
                brush.shortcuts(ctx);
            } else if Shortcut::SelectAll.take(ctx) {
                self.bezier = None;
                Arc::make_mut(self.editing.get_mut(&id).unwrap()).select_all(scene, id);
            } else if let Some(a) = graph.attribute(id)
                && (Shortcut::ClearAttribute.pressed(ctx) || Shortcut::AssignAttribute.take(ctx))
            {
                let value = if Shortcut::ClearAttribute.take(ctx) {
                    a.settings.default_value.clone()
                } else {
                    self.assignment(id, a)
                };
                self.assign_field(graph, scene, id, value);
                ctx.request_repaint();
            }
        }
        if painting {
            return false;
        }
        // Alt always targets an edge, whatever the current selection domain.
        let alt = ctx.input(|i| i.modifiers.alt);
        if let Some(id) = edit
            && !whole
            && (alt || (ctrl && response.clicked()))
        {
            if response.clicked()
                && let Some(pos) = pointer
            {
                let picker =
                    Picker::new(view, scene, self.mesh(scene, edit)).with_xray(self.selection.xray);
                let state = Arc::make_mut(self.editing.get_mut(&id).unwrap());
                let domain = if alt { Element::Edge } else { state.domain };
                if let Some(hit) = picker.element(scene, pos, id, domain) {
                    if alt {
                        let kind = if ctrl { Strip::Ring } else { Strip::Loop };
                        state.select_strip(scene, picker.mesh(), id, hit, kind, shift);
                    } else {
                        state.select_path(scene, picker.mesh(), id, hit);
                    }
                    ctx.request_repaint();
                }
                return true;
            }
            return false;
        }
        let active = self.selection.active;
        let tip = (response.clicked()
            || (start && matches!(active, ViewportTool::Tweak | ViewportTool::Gizmo(_))))
            && !shift
            && !ctrl
            && attribute.is_none()
            && !matches!(active, ViewportTool::Circle | ViewportTool::Lasso)
            && edit.zip(press.or(pointer)).is_some_and(|(id, pos)| {
                graph.is_curve(id) && !self.pivot_edit(id) && self.pick_handle(view, scene, id, pos)
            });
        if tip && !start {
            ctx.request_repaint();
            return true;
        }
        let handle = press
            .filter(|_| !tip && start && !shift && !ctrl && attribute.is_none())
            .and_then(|pos| self.gizmo.pick(response.id, pos, self.selection.gizmo()?));
        let mut drag = tip || handle.is_some();
        // Delay a Ctrl stroke until it moves, so Ctrl+click can pick a path.
        let circle_press = active == ViewportTool::Circle
            && !(edit.is_some() && ctrl)
            && super::paint::over_canvas(response)
            && response.is_pointer_button_down_on()
            && ctx.input(|i| i.pointer.primary_pressed());
        if !drag
            && (response.clicked() || start || circle_press)
            && let Some(pos) = if start || circle_press {
                press
            } else {
                response.interact_pointer_pos()
            }
        {
            self.bezier = None;
            let mesh = self.mesh(scene, edit);
            let mut picker = Picker::new(view, scene, mesh).with_xray(self.selection.xray);
            if edit.is_none() && self.overlays.enabled {
                for (id, camera) in super::camera::visible(graph, camera) {
                    picker
                        .camera_guides
                        .extend(super::camera::guide(view, camera).map(|line| (id, line)));
                }
            }
            picker.whole_splines = whole;
            let tweak = active == ViewportTool::Tweak;
            let mut region = active == ViewportTool::Circle || (start && !tweak);
            if active != ViewportTool::Circle
                && (!start || tweak || self.selection.gizmo().is_some())
            {
                if let Some(id) = edit {
                    let state = Arc::make_mut(self.editing.get_mut(&id).unwrap());
                    let hit = picker.element(scene, pos, id, state.domain);
                    let already = hit.as_ref().is_some_and(|(key, index)| {
                        state
                            .selected
                            .get(key)
                            .is_some_and(|set| set.contains(index))
                    });
                    // A direct drag on an existing selection keeps the group intact.
                    if start
                        && attribute.is_none()
                        && !shift
                        && !ctrl
                        && hit.is_some()
                        && (tweak || already)
                    {
                        if !already && let Some(hit) = hit {
                            state.click(hit, false);
                        }
                        drag = true;
                        region = false;
                    } else if !region && !ctrl {
                        if let Some(hit) = hit {
                            if whole {
                                let key = hit.0;
                                if !shift {
                                    state.clear();
                                }
                                if !(shift && state.selected.remove(&key).is_some())
                                    && let Some(part) =
                                        scene.parts.iter().find(|p| p.key == key && p.owner == id)
                                {
                                    state
                                        .selected
                                        .insert(key, (0..part.shape.counts().0).collect());
                                }
                            } else {
                                state.click(hit, shift);
                            }
                        } else if !start
                            && let Some(other) = picker.object(pos)
                            && other != id
                        {
                            *selected = vec![other];
                        } else if !start && !shift {
                            state.clear();
                        }
                    }
                } else if (!start || tweak || ctrl)
                    && let Some(owner) = picker.object(pos)
                {
                    if start && !shift && (tweak || ctrl) && !self.editing(owner) {
                        if !selected.contains(&owner) {
                            *selected = vec![owner];
                        }
                        drag = true;
                        region = false;
                    } else if !region {
                        if shift || ctrl {
                            if selected.contains(&owner) {
                                selected.retain(|&id| id != owner);
                            } else if !ctrl {
                                selected.push(owner);
                            }
                        } else {
                            *selected = vec![owner];
                        }
                    }
                } else if !start && !shift && !ctrl {
                    selected.clear();
                }
            }
            if region {
                // Starting a rectangle away from a handle also switches the
                // toolbar to Box, so the resulting selection has no gizmo.
                if self.selection.gizmo().is_some() {
                    self.selection.active = ViewportTool::Box;
                }
                self.marquee = Some(Gesture::begin(
                    self.selection,
                    picker,
                    pos,
                    ctx.input(|i| i.modifiers),
                    selected,
                    edit.map(|id| (id, self.editing[&id].as_ref())),
                ));
            }
            ctx.request_repaint();
        }
        if let Some(gesture) = &mut self.marquee {
            if gesture.update(ctx, view.rect, scene, selected, &mut self.editing) {
                self.marquee = None;
            }
            return true;
        }
        if let Some(tool) = handle
            .map(|(mode, _)| mode)
            .or(tool)
            .or(drag.then_some(Tool::Move))
            && let Some(pos) = if drag { press } else { pointer }
        {
            let mesh = self.mesh(scene, edit);
            // Directly dragging elements still moves the selection. Only
            // shortcuts and gizmo handles operate on a Transform's pivot.
            let drag_elements = edit.is_some() && drag && handle.is_none();
            let Some(frame) = self.frame(graph, scene, selected, drag_elements, tool) else {
                return false;
            };
            if frame.pivot_edit && tool == Tool::Scale {
                return false;
            }
            let bezier = edit.and_then(|id| self.active_bezier(scene, id)).cloned();
            let mask = edit
                .filter(|_| !frame.pivot_edit && bezier.is_none())
                .map(|id| {
                    let state = &self.editing[&id];
                    let mut attribute = state.attribute(scene, &mesh, id);
                    if self.settings.pivot == Pivot::Individual {
                        attribute.group_islands(scene, &mesh, id, frame.pivot);
                    }
                    attribute
                });
            let mut op = Operation::new(frame, mask, mesh, self.settings, tool, pos, drag);
            op.bezier = bezier;
            if let Some((_, constraint)) = handle {
                op.constraint = constraint;
            }
            self.operation = Some(op);
            self.update_operation(true, ctx, view, scene, graph, selected);
            ctx.request_repaint();
            return true;
        }
        false
    }
}
