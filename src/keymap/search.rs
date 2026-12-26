//! Command search uses the same actions as the keymap. Capture the panel at
//! invocation so clicking a result over another panel does not retarget it.
use super::*;
use crate::{
    Studio,
    graph::Kind,
    material,
    modeling::{Process, process::BooleanOp},
    nodes::{self, MenuItem},
    panels::{Editor, Pane},
    ui::{self, Icon},
    viewport::{EditAction, Mode},
};

#[derive(Default)]
pub(crate) struct Search {
    pub open: bool,
    palette: Option<Palette>,
    pending: Option<(Command, Target)>,
}

#[derive(Clone, Copy)]
struct Target {
    pane: Option<Pane>,
    position: Option<Pos2>,
}

#[derive(Clone, Copy)]
struct Invocation {
    action: Option<Action>,
    position: Option<Pos2>,
}

fn invocation() -> Id {
    Id::unique("command invocation")
}

impl Action {
    pub(crate) fn invoked(self, ctx: &Context) -> bool {
        ctx.data(|d| {
            d.get_temp::<Invocation>(invocation())
                .is_some_and(|c| c.action == Some(self))
        })
    }
    pub(crate) fn take_invocation(self, ctx: &Context) -> bool {
        ctx.data_mut(|d| {
            if let Some(mut cmd) = d.get_temp::<Invocation>(invocation())
                && cmd.action == Some(self)
            {
                cmd.action = None;
                d.insert_temp(invocation(), cmd);
                true
            } else {
                false
            }
        })
    }
}

pub(crate) fn finish(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Invocation>(invocation()));
}

pub(crate) fn origin(ctx: &Context) -> Option<Pos2> {
    ctx.data(|d| {
        d.get_temp::<Invocation>(invocation())
            .and_then(|c| c.position)
    })
}

pub(crate) fn hot(ui: &Ui, rect: Rect) -> bool {
    origin(ui.ctx()).map_or_else(|| ui.rect_contains_pointer(rect), |pos| rect.contains(pos))
}

pub(crate) fn hovered(response: &Response) -> bool {
    origin(&response.ctx).map_or_else(|| response.hovered(), |pos| response.rect.contains(pos))
}

enum Command {
    Shortcut(Action),
    Geometry(Box<Kind>),
    Shader(material::Entry),
    Edit(EditAction),
}

struct Item {
    command: Command,
    name: String,
    category: &'static str,
    hint: String,
    icon: Option<(Icon, Color32)>,
}

impl Item {
    fn node<T: MenuItem>(
        node: T,
        category: &'static str,
        command: impl FnOnce(T) -> Command,
    ) -> Self {
        let (icon, color, _) = node.style();
        Self {
            name: node.name().into(),
            command: command(node),
            category,
            hint: String::new(),
            icon: Some((icon, color)),
        }
    }

    fn rank(&self, query: &str, compact: &str) -> Option<u8> {
        if query.is_empty() {
            return Some(0);
        }
        let name = self.name.to_lowercase();
        let flat = name.replace(' ', "");
        if flat == compact
            || self
                .hint
                .split(" / ")
                .any(|s| s.eq_ignore_ascii_case(query))
        {
            return Some(0);
        }
        if flat.starts_with(compact) {
            return Some(1);
        }
        if name.split_whitespace().any(|w| w.starts_with(query)) || flat.contains(compact) {
            return Some(2);
        }
        let category = self.category.to_lowercase();
        if query
            .split_whitespace()
            .all(|word| name.contains(word) || category.contains(word))
            || name
                .split_whitespace()
                .filter_map(|s| s.chars().next())
                .eq(compact.chars())
        {
            return Some(3);
        }
        let alias = match &self.command {
            Command::Geometry(kind) => {
                if matches!(**kind, Kind::Process(Process::Boolean(_))) {
                    self.name == "Boolean" && matches!(compact, "subtract" | "csg")
                } else {
                    kind.alias(compact)
                }
            }
            Command::Shader(entry) => entry.alias(compact),
            Command::Shortcut(Action::Help) => "help".starts_with(compact),
            _ => false,
        };
        alias.then_some(4)
    }
}

struct Palette {
    target: Target,
    items: Vec<Item>,
    results: Vec<usize>,
    query: String,
    index: usize,
}

impl Studio {
    fn command_scope(&self, pane: Option<Pane>) -> u16 {
        let id = self.selected.last().copied();
        let Some(pane) = pane else {
            return 0;
        };
        match pane.editor {
            Editor::Nodes if self.material_editor.is_some() => MATERIAL,
            Editor::Nodes => NODES,
            Editor::Viewport => {
                if pane.slot == 0
                    && let Some(n) = id.and_then(|id| self.graph.get(id))
                {
                    if matches!(n.kind, Kind::Uv(_)) {
                        return UV;
                    }
                    if n.kind.point_pairs() {
                        return PAIRS;
                    }
                }
                match id.map(|id| self.objects.mode(id)).unwrap_or(Mode::Object) {
                    Mode::Object => OBJECT,
                    Mode::Edit => EDIT,
                    Mode::Sculpt => SCULPT,
                    Mode::Paint => PAINT,
                }
            }
            Editor::Timeline => TIME,
            Editor::Curves => GRAPH,
            Editor::Properties => PROPS,
            _ => 0,
        }
    }

    fn command_items(&self, ctx: &Context, target: Target) -> Vec<Item> {
        let map = Keymap::current(ctx);
        let scope = self.command_scope(target.pane);
        let active = self.selected.last().and_then(|&id| self.graph.get(id));
        let mesh = active.is_some_and(|n| n.mesh() && !self.graph.is_curve(n.id));
        let mut items = Vec::new();
        for &a in Action::ALL {
            if a.scope() & scope == 0 && !(scope == 0 && a.scope() == MAIN) {
                continue;
            }
            let enabled = match a {
                Action::CommandSearch => false,
                Action::CancelRender => self.renders.busy(),
                Action::RenderImage | Action::RenderAnimation => !self.renders.busy(),
                Action::Maximize => target.pane.is_some(),
                Action::Undo => self.history.has_undo(&self.graph),
                Action::Redo => self.history.has_redo(&self.graph),
                Action::Delete | Action::Duplicate => {
                    self.has_selected_nodes() && self.has_panel(Editor::Nodes)
                }
                Action::GroupNodes | Action::FrameSelection | Action::PreviewNodes => {
                    active.is_some()
                }
                Action::UngroupNodes => {
                    active.is_some_and(|n| self.graph.containing(n.id, true).is_some())
                }
                Action::MuteNodes => self
                    .selected
                    .iter()
                    .any(|&id| self.graph.get(id).is_some_and(|n| n.can_mute())),
                Action::ViewGeometry => active.is_some_and(|n| n.mesh()),
                Action::PairDraw => active.is_some_and(|n| self.graph.surface_splines(n)),
                Action::ToggleMode | Action::ModePie => {
                    active.is_some_and(|n| Mode::available(&self.graph, n.id).len() > 1)
                }
                Action::AssignAttribute | Action::ClearAttribute => {
                    active.is_some_and(|n| n.attribute())
                }
                Action::Expose => active.is_some_and(|n| self.graph.is_curve(n.id)),
                Action::LoopCut
                | Action::Extrude
                | Action::Inset
                | Action::Bevel
                | Action::Fill
                | Action::Triangulate
                | Action::Quads
                | Action::Faces
                | Action::Edges
                | Action::Dissolve
                | Action::Merge => mesh,
                Action::Move | Action::Rotate | Action::Scale => active.is_some_and(|n| {
                    !n.attribute() && (a != Action::Scale || !self.objects.pivot_edit(n.id))
                }),
                Action::InsertKey | Action::RemoveKey => {
                    self.material_editor.is_none()
                        && active.is_some()
                        && !self.graph.timeline.muted()
                }
                _ => true,
            };
            if enabled {
                items.push(Item {
                    command: Command::Shortcut(a),
                    name: a.name().into(),
                    category: a.group(),
                    hint: map.label(a),
                    icon: None,
                });
            }
        }
        if scope == EDIT
            && mesh
            && let Some(node) = active
        {
            for edit in EditAction::commands(self.objects.domain(node.id)) {
                let (name, icon, color) = edit.row();
                let name = match edit {
                    EditAction::Delete(_) => format!("Delete {name}"),
                    EditAction::Merge(_) => format!("Merge {name}"),
                    EditAction::Dissolve(crate::modeling::DissolveMode::Loops) => {
                        format!("Dissolve {name}")
                    }
                    _ => name.into(),
                };
                items.push(Item {
                    command: Command::Edit(edit),
                    name,
                    category: "Edit Mode",
                    hint: String::new(),
                    icon: Some((icon, color)),
                });
            }
        }
        if self.material_editor.is_none() {
            let geometry = |kind: Kind| {
                let category = if kind.blender() {
                    "Blender Compositor"
                } else if kind.compositor() {
                    "Compositor"
                } else {
                    "Add Node"
                };
                let mut item = Item::node(kind, category, |kind| Command::Geometry(Box::new(kind)));
                if category == "Blender Compositor" && item.name == "Boolean" {
                    item.name = "Boolean · Constant".into();
                }
                item
            };
            for kind in nodes::geometry() {
                if let Kind::Process(Process::Boolean(_)) = kind {
                    let mut item = geometry(kind);
                    item.hint = "A − B".into();
                    items.push(item);
                    for op in [
                        BooleanOp::Union,
                        BooleanOp::Intersection,
                        BooleanOp::Difference,
                    ] {
                        let mut item = geometry(Kind::Process(Process::Boolean(op)));
                        item.name = format!("Boolean · {}", op.name());
                        items.push(item);
                    }
                } else {
                    items.push(geometry(kind));
                }
            }
        } else if self.has_panel(Editor::Nodes) {
            for entry in material::catalog() {
                items.push(Item::node(entry, "Add Shader Node", Command::Shader));
            }
        }
        items
    }

    fn run_command(&mut self, ctx: &Context, command: Command, target: Target) {
        let slot = target
            .pane
            .filter(|p| p.editor == Editor::Nodes)
            .map_or(0, |p| p.slot);
        match command {
            Command::Shortcut(action) => {
                ctx.data_mut(|d| {
                    d.insert_temp(
                        invocation(),
                        Invocation {
                            action: Some(action),
                            position: target.position,
                        },
                    )
                });
            }
            Command::Geometry(kind) => {
                let editor = self
                    .extra_editors
                    .get_mut(&slot)
                    .unwrap_or(&mut self.editor);
                editor.add_choice(
                    ctx,
                    (*kind, false),
                    &mut self.graph,
                    &mut self.selected,
                    &mut self.objects,
                    &self.camera,
                );
                editor.reset_view();
            }
            Command::Shader(entry) => {
                if let Some(editor) = &mut self.material_editor {
                    editor.add_command = Some((slot, entry));
                }
            }
            Command::Edit(edit) => {
                if let Some(&id) = self.selected.last() {
                    edit.apply(
                        ctx,
                        &mut self.graph,
                        id,
                        &mut self.selected,
                        &mut self.objects,
                    );
                }
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn command_search(&mut self, ui: &Ui, ready: bool) -> bool {
        let ctx = ui.ctx();
        if let Some((command, target)) = self.commands.pending.take() {
            if ready {
                self.run_command(ctx, command, target);
            }
            return false;
        }
        let opening =
            std::mem::take(&mut self.commands.open) || (ready && Action::CommandSearch.take(ctx));
        if opening {
            let target = Target {
                pane: self.command_pane(ui),
                position: ctx.pointer_hover_pos(),
            };
            let items = self.command_items(ctx, target);
            self.commands.palette = Some(Palette {
                target,
                results: (0..items.len()).collect(),
                items,
                query: String::new(),
                index: 0,
            });
        }
        let Some(mut palette) = self.commands.palette.take() else {
            return false;
        };
        let id = Id::unique("command search");
        let field = id.with("query");
        let modal = Modal::new(id)
            .area(Modal::default_area(id).fade_in(false))
            .frame(
                Frame::popup(&ctx.global_style())
                    .fill(ui::PANEL)
                    .inner_margin(12),
            )
            .show(ctx, |ui| palette.show(ui, field, opening));
        let cancel = modal.backdrop_response.clicked()
            || ctx.input(|i| i.key_pressed(Key::Escape) || !i.focused);
        if cancel || modal.inner.is_some() {
            ctx.memory_mut(|m| m.surrender_focus(field));
            if let Some(index) = modal.inner
                && !cancel
            {
                self.commands.pending =
                    Some((palette.items.swap_remove(index).command, palette.target));
            }
            ctx.request_repaint();
        } else {
            self.commands.palette = Some(palette);
        }
        ctx.input_mut(|i| i.events.retain(|e| !editor::keyboard_event(e)));
        true
    }
}

impl Palette {
    fn show(&mut self, ui: &mut Ui, field: Id, opening: bool) -> Option<usize> {
        ui.set_width((ui.ctx().content_rect().width() - 64.).clamp(280., 540.));
        ui.horizontal(|ui| {
            ui.strong("Command Search");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak("↑ ↓  Select     Enter  Run     Esc  Close");
            });
        });
        let (up, down, enter) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        if opening || up || down {
            ui.memory_mut(|m| {
                m.move_focus(FocusDirection::None);
                m.request_focus(field);
            });
        }
        let search = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(field)
                .font(FontId::proportional(16.))
                .margin(Margin::symmetric(10, 8))
                .hint_text("Search commands and nodes…")
                .desired_width(f32::INFINITY),
        );
        search.request_focus();
        if search.changed() {
            let query = self.query.trim().to_lowercase();
            let compact = query.split_whitespace().collect::<String>();
            let mut ranked = self
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| Some((item.rank(&query, &compact)?, i)))
                .collect::<Vec<_>>();
            ranked.sort_unstable();
            self.results = ranked.into_iter().map(|(_, i)| i).collect();
            self.index = 0;
        }
        let count = self.results.len();
        let height = (ui.ctx().content_rect().height() - 200.).clamp(100., 340.);
        if count == 0 {
            ui.add_sized(
                [ui.available_width(), height],
                Label::new("No matching commands"),
            );
            return None;
        }
        if up {
            self.index = (self.index + count - 1) % count;
        }
        if down {
            self.index = (self.index + 1) % count;
        }
        let mut choice = enter.then(|| self.results[self.index]);
        ui.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                for (index, &id) in self.results.iter().enumerate() {
                    let item = &self.items[id];
                    let (rect, row) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
                    if index == self.index && (up || down || opening || search.changed()) {
                        row.scroll_to_me(None);
                    }
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    if row.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                        self.index = index;
                    }
                    if row.clicked() {
                        choice = Some(id);
                    }
                    let p = ui.painter();
                    ui::highlight(p, &row, self.index == index);
                    if let Some((icon, color)) = item.icon {
                        icon.draw(p, rect.left_center() + vec2(16., 0.), 16., color);
                    }
                    let edge = rect.right_center() - vec2(10., 0.);
                    let tag = ui::right(p, edge, item.category, 12., ui::MUTED);
                    let keys =
                        ui::right(p, pos2(tag.left() - 16., edge.y), &item.hint, 13., ui::MINT);
                    let at = rect.left_center() + vec2(32., 0.);
                    ui::node_label(p, at, &item.name, 14., keys.left() - at.x - 6.);
                }
            });
        choice
    }
}
