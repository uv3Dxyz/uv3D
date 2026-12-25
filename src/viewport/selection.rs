//! Selection gestures keep the original projection and selection until release.
use super::{
    elements::{Edit, Selection},
    operation::Tool,
    paint::over_canvas,
    pick::Picker,
    topology::Step,
};
use crate::keymap::Action as Shortcut;
use crate::{
    graph::{NodeId, Scene},
    ui::{self, BAR, Icon, PURPLE, TEXT},
};
use eframe::egui::*;
use std::{collections::BTreeMap, sync::Arc};

pub enum EditCommand {
    LinkedUnderCursor,
    LinkedToSelection,
    HideSelected,
    HideUnselected,
    Reveal,
    Lasso,
}

impl EditCommand {
    pub fn shortcut(ctx: &Context) -> Option<Self> {
        [
            (Shortcut::LinkedHover, Self::LinkedUnderCursor),
            (Shortcut::Linked, Self::LinkedToSelection),
            (Shortcut::EditLasso, Self::Lasso),
            (Shortcut::Hide, Self::HideSelected),
            (Shortcut::HideOthers, Self::HideUnselected),
            (Shortcut::Reveal, Self::Reveal),
        ]
        .into_iter()
        .find_map(|(key, command)| key.take(ctx).then_some(command))
    }
}

impl Step {
    // egui also binds these keys to application zoom at the end of the
    // frame. Consume only the presses claimed by the edited viewport.
    pub fn shortcut(ctx: &Context) -> Option<Self> {
        [
            (Shortcut::Grow, Self::Grow),
            (Shortcut::Shrink, Self::Shrink),
        ]
        .into_iter()
        .find_map(|(key, step)| key.take(ctx).then_some(step))
    }
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum ViewportTool {
    Gizmo(Tool),
    Expose,
    Tweak,
    Box,
    Circle,
    Lasso,
}

const TOOLS: [(ViewportTool, Icon, Shortcut, &str); 4] = [
    (ViewportTool::Tweak, Icon::Tweak, Shortcut::Tweak, "Tweak"),
    (
        ViewportTool::Box,
        Icon::SelectBox,
        Shortcut::Box,
        "Select Box",
    ),
    (
        ViewportTool::Circle,
        Icon::SelectCircle,
        Shortcut::Circle,
        "Select Circle",
    ),
    (
        ViewportTool::Lasso,
        Icon::SelectLasso,
        Shortcut::Lasso,
        "Select Lasso",
    ),
];

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SelectionTools {
    pub active: ViewportTool,
    pub radius: f32,
    #[serde(default)]
    pub xray: bool,
}

impl Default for SelectionTools {
    fn default() -> Self {
        Self {
            active: ViewportTool::Gizmo(Tool::Move),
            radius: 32.,
            xray: false,
        }
    }
}

impl SelectionTools {
    pub fn status(self, ctx: &Context) -> Option<String> {
        let text = self.hint()?;
        let mut result = text.to_owned();
        if self.active == ViewportTool::Circle {
            result.push_str(&format!(
                "    •    {}  {}  Radius",
                Shortcut::Smaller.hint(ctx),
                Shortcut::Larger.hint(ctx)
            ));
        }
        let box_key = Shortcut::Box.hint(ctx);
        if self.active != ViewportTool::Expose && !box_key.is_empty() {
            result.push_str(&format!("    •    {box_key}  Box"));
        }
        Some(result)
    }

    pub fn hint(self) -> Option<&'static str> {
        match self.active {
            ViewportTool::Circle => Some(
                "Select Circle    •    Drag  Select    •    Shift + Drag  Add    •    Ctrl + Drag  Subtract",
            ),
            ViewportTool::Lasso => Some(
                "Select Lasso    •    Drag  Trace outline    •    Shift + Drag  Add    •    Ctrl + Drag  Subtract",
            ),
            ViewportTool::Tweak => {
                Some("Tweak    •    Click  Select    •    Shift + Click  Toggle    •    Drag  Move")
            }
            ViewportTool::Expose => Some(
                "Expose Knots    •    Click anywhere on the curve to create a movable corner    •    Esc  Cancel",
            ),
            ViewportTool::Box | ViewportTool::Gizmo(_) => None,
        }
    }

    pub fn gizmo(self) -> Option<Tool> {
        match self.active {
            ViewportTool::Gizmo(tool) => Some(tool),
            _ => None,
        }
    }

    pub fn shortcuts(&mut self, ctx: &Context, editing: bool) {
        for (tool, _, key, _) in TOOLS {
            if editing && tool == ViewportTool::Lasso {
                continue;
            }
            if key.take(ctx) {
                self.active = tool;
                ctx.request_repaint();
            }
        }
        if self.active == ViewportTool::Circle {
            let steps =
                Shortcut::Larger.presses(ctx) as f32 - Shortcut::Smaller.presses(ctx) as f32;
            self.radius = (self.radius * 1.15_f32.powf(steps)).round().clamp(4., 300.);
        }
    }

    pub fn toolbar(&mut self, ui: &mut Ui, start: Pos2, direction: Vec2, editing: bool) {
        let p = ui.painter();
        p.rect_filled(
            Rect::from_two_pos(start, start + direction * 96.).expand2(vec2(18.5, 19.5)),
            7,
            BAR,
        );
        for (i, (tool, icon, key, name)) in TOOLS.into_iter().enumerate() {
            let key = if editing && tool == ViewportTool::Lasso {
                Shortcut::EditLasso
            } else {
                key
            };
            let name = format!("{}  {}", name, key.hint(ui.ctx()));
            let at = start + direction * (i as f32 * 32.);
            if ui::tool(ui, at, icon, &name, self.active == tool).clicked() {
                self.active = tool;
                ui.ctx().request_repaint();
            }
            if self.active == ViewportTool::Circle && tool == self.active {
                let center = if direction == Vec2::X {
                    start + vec2(156., 0.)
                } else {
                    at + vec2(58., 0.)
                };
                let area = Rect::from_center_size(center, vec2(68., 26.));
                ui::numeric_shortcuts(
                    ui,
                    area,
                    &mut self.radius,
                    Self::default().radius,
                    4.0..=300.,
                );
                ui.place(
                    area,
                    DragValue::new(&mut self.radius)
                        .custom_parser(ui::evaluate_number)
                        .range(4.0..=300.)
                        .speed(1.)
                        .fixed_decimals(0)
                        .suffix(" px"),
                )
                .on_hover_text("Circle radius  [  ]");
            }
        }
    }

    pub fn cursor(&self, p: &Painter, response: &Response, dragging: bool) {
        if self.active != ViewportTool::Circle || !(dragging || over_canvas(response)) {
            return;
        }
        if let Some(pos) = response.ctx.pointer_interact_pos() {
            response.ctx.set_cursor_icon(CursorIcon::Crosshair);
            p.circle_stroke(
                pos,
                self.radius,
                Stroke::new(3., Color32::from_black_alpha(170)),
            );
            p.circle(
                pos,
                self.radius,
                Color32::from_rgba_unmultiplied(176, 150, 255, 22),
                Stroke::new(1.3, if dragging { PURPLE } else { TEXT }),
            );
        }
    }
}

pub enum Region {
    Box(Rect),
    Circle { start: Pos2, end: Pos2, radius: f32 },
    Lasso { points: Vec<Pos2>, bounds: Rect },
}

impl Region {
    pub fn contains(&self, pos: Pos2) -> bool {
        match self {
            Self::Box(area) => area.contains(pos),
            Self::Circle { start, end, radius } => {
                let v = *end - *start;
                let t = ((pos - *start).dot(v) / v.length_sq().max(0.001)).clamp(0., 1.);
                pos.distance_sq(*start + t * v) <= radius * radius
            }
            Self::Lasso { points, bounds } => {
                if points.len() < 3 || !bounds.contains(pos) {
                    return false;
                }
                // Even-odd fill also handles concave and self-crossing lassos.
                let mut inside = false;
                let mut a = points[points.len() - 1];
                for &b in points {
                    if (a.y > pos.y) != (b.y > pos.y)
                        && pos.x < a.x + (b.x - a.x) * (pos.y - a.y) / (b.y - a.y)
                    {
                        inside = !inside;
                    }
                    a = b;
                }
                inside
            }
        }
    }

    // Test the boundary as well as mesh vertices, so a small gesture entirely
    // inside a large face still selects that object.
    pub fn sample(&self, mut visit: impl FnMut(Pos2)) {
        let mut line = |a: Pos2, b: Pos2| {
            let steps = (a.distance(b) / 5.).ceil().max(1.) as usize;
            for i in 0..=steps {
                visit(a.lerp(b, i as f32 / steps as f32));
            }
        };
        match self {
            Self::Box(r) => {
                line(r.left_top(), r.right_top());
                line(r.right_top(), r.right_bottom());
                line(r.right_bottom(), r.left_bottom());
                line(r.left_bottom(), r.left_top());
                visit(r.center());
            }
            Self::Circle { start, end, radius } => {
                line(*start, *end);
                let normal = (*end - *start).normalized().rot90() * *radius;
                for d in [normal, -normal] {
                    line(*start + d, *end + d);
                }
                for i in 0..32 {
                    let d = Vec2::angled(std::f32::consts::TAU * i as f32 / 32.) * *radius;
                    visit(*start + d);
                    visit(*end + d);
                }
            }
            Self::Lasso { points, .. } if points.len() >= 3 => {
                for w in points.windows(2) {
                    line(w[0], w[1]);
                }
                line(points[points.len() - 1], points[0]);
            }
            _ => {}
        }
    }
}

enum Before {
    Objects(Vec<NodeId>),
    Elements(NodeId, Selection),
}

pub struct Gesture {
    picker: Picker,
    before: Before,
    region: Region,
    origin: Pos2,
    previous: Option<Pos2>,
    extend: bool,
    subtract: bool,
}

impl Gesture {
    pub fn begin(
        tools: SelectionTools,
        picker: Picker,
        origin: Pos2,
        modifiers: Modifiers,
        selected: &[NodeId],
        edit: Option<(NodeId, &Edit)>,
    ) -> Self {
        let region = match tools.active {
            ViewportTool::Box => Region::Box(Rect::from_two_pos(origin, origin)),
            ViewportTool::Circle => Region::Circle {
                start: origin,
                end: origin,
                radius: tools.radius,
            },
            ViewportTool::Lasso => Region::Lasso {
                points: vec![origin],
                bounds: Rect::from_two_pos(origin, origin),
            },
            ViewportTool::Tweak | ViewportTool::Expose | ViewportTool::Gizmo(_) => {
                unreachable!("This tool has no region")
            }
        };
        let before = match edit {
            Some((id, state)) => Before::Elements(id, state.selected.clone()),
            None => Before::Objects(selected.to_vec()),
        };
        let subtract = modifiers.ctrl || modifiers.command;
        Self {
            picker,
            before,
            region,
            origin,
            previous: None,
            extend: modifiers.shift || subtract,
            subtract,
        }
    }

    pub fn objects(&self) -> bool {
        matches!(self.before, Before::Objects(_))
    }

    pub fn draw(&self, p: &Painter) {
        let stroke = Stroke::new(1.4, PURPLE);
        match &self.region {
            Region::Box(area) => {
                p.rect(
                    *area,
                    2,
                    Color32::from_rgba_unmultiplied(176, 150, 255, 36),
                    stroke,
                    StrokeKind::Inside,
                );
            }
            Region::Lasso { points, .. } if points.len() >= 2 => {
                p.add(Shape::closed_line(
                    points.clone(),
                    Stroke::new(3., Color32::from_black_alpha(170)),
                ));
                p.add(Shape::closed_line(points.clone(), stroke));
            }
            _ => {}
        }
    }

    pub fn update(
        &mut self,
        ctx: &Context,
        view: Rect,
        scene: &Scene,
        selected: &mut Vec<NodeId>,
        editing: &mut BTreeMap<NodeId, Arc<Edit>>,
    ) -> bool {
        ctx.request_repaint();
        if ctx.input(|i| {
            i.key_pressed(Key::Escape)
                || i.pointer.secondary_pressed()
                || i.events.contains(&Event::WindowFocused(false))
        }) {
            match &self.before {
                Before::Objects(old) => selected.clone_from(old),
                Before::Elements(id, old) => {
                    if let Some(edit) = editing.get_mut(id).map(Arc::make_mut) {
                        edit.selected.clone_from(old);
                    }
                }
            }
            return true;
        }
        let done = ctx.input(|i| !i.pointer.primary_down());
        if let Some(pos) = ctx.pointer_interact_pos().map(|pos| view.clamp(pos))
            && self.previous != Some(pos)
        {
            let last = self.previous.replace(pos);
            let mut accumulate = false;
            match &mut self.region {
                Region::Box(rect) => *rect = Rect::from_two_pos(self.origin, pos),
                Region::Circle { start, end, .. } => {
                    *start = *end;
                    *end = pos;
                    accumulate = last.is_some();
                }
                Region::Lasso { points, bounds } => {
                    if done || points.last().unwrap().distance_sq(pos) >= 4. {
                        points.push(pos);
                        bounds.extend_with(pos);
                    }
                }
            }
            match &self.before {
                Before::Objects(old) => {
                    if !accumulate {
                        selected.clear();
                        if self.extend {
                            selected.extend_from_slice(old);
                        }
                    }
                    let mut hits = self.picker.objects_in(&self.region);
                    if self.subtract {
                        selected.retain(|id| !hits.contains(id));
                    } else {
                        for id in selected.iter() {
                            if hits.is_empty() {
                                break;
                            }
                            hits.remove(id);
                        }
                        selected.extend(hits);
                    }
                }
                Before::Elements(id, old) => {
                    let Some(edit) = editing.get_mut(id).map(Arc::make_mut) else {
                        return true;
                    };
                    if !accumulate {
                        edit.selected.clear();
                        if self.extend {
                            edit.selected.clone_from(old);
                        }
                    }
                    self.picker.select_region(
                        scene,
                        &self.region,
                        *id,
                        edit.domain,
                        &mut edit.selected,
                        self.subtract,
                    );
                }
            }
        }
        if done
            && !self.extend
            && let Before::Elements(id, _) = &self.before
            && let Some(edit) = editing.get_mut(id).map(Arc::make_mut)
        {
            edit.history.clear();
        }
        done
    }
}
