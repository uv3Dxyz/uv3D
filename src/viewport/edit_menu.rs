use super::*;
use crate::keymap::Action as Shortcut;
use crate::modeling::{Delete, Dissolve, DissolveMode, Merge, MergeMode};

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Delete(Delete),
    Dissolve(DissolveMode),
    Merge(MergeMode),
    Bridge,
    GridFill,
    TriangulateFaces,
    TrisToQuads,
    PokeFaces,
    Solidify,
    Subset,
    Fill,
}

impl Action {
    pub(crate) fn commands(domain: Element) -> impl Iterator<Item = Self> {
        [
            Self::GridFill,
            Self::PokeFaces,
            Self::Solidify,
            Self::Subset,
            Self::Bridge,
        ]
        .into_iter()
        .chain(Self::deletions())
        .chain(Self::merges(domain))
    }

    fn deletions() -> impl Iterator<Item = Self> {
        Delete::OPTIONS.into_iter().skip(1).map(Self::Delete).chain(
            DissolveMode::OPTIONS
                .into_iter()
                .skip(1)
                .map(Self::Dissolve),
        )
    }

    fn merges(domain: Element) -> impl Iterator<Item = Self> {
        MergeMode::OPTIONS
            .into_iter()
            .filter(move |m| {
                domain == Element::Vertex || !matches!(m, MergeMode::First | MergeMode::Last)
            })
            .map(Self::Merge)
    }

    pub(super) fn shortcut(ctx: &Context) -> Option<Self> {
        if Shortcut::Fill.take(ctx) {
            Some(Self::Fill)
        } else if Shortcut::Triangulate.take(ctx) {
            Some(Self::TriangulateFaces)
        } else if Shortcut::Quads.take(ctx) {
            Some(Self::TrisToQuads)
        } else {
            None
        }
    }

    pub(crate) fn row(self) -> (&'static str, Icon, Color32) {
        match self {
            Self::Delete(mode) => (mode.name(), Icon::Delete, PINK),
            Self::Dissolve(mode) => (mode.name(), Icon::Dissolve, MINT),
            Self::Merge(mode) => (mode.name(), Icon::Merge, MINT),
            Self::Bridge => ("Bridge Edge Loops", Icon::Bridge, MINT),
            Self::GridFill => ("Grid Fill", Icon::GridFill, MINT),
            Self::TriangulateFaces => ("Triangulate Faces", Icon::Triangulate, MINT),
            Self::TrisToQuads => ("Tris to Quads", Icon::TrisToQuads, MINT),
            Self::PokeFaces => ("Poke Faces", Icon::PokeFaces, MINT),
            Self::Solidify => ("Solidify", Icon::Solidify, MINT),
            Self::Subset => ("Subset", Icon::Subset, MINT),
            Self::Fill => ("Fill", Icon::Fill, MINT),
        }
    }

    pub(crate) fn apply(
        self,
        ctx: &Context,
        graph: &mut Graph,
        id: NodeId,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
    ) {
        objects.edit_warning = match self.create(graph, id, objects) {
            Ok(output) => {
                *selected = vec![output];
                None
            }
            Err(message) => {
                ctx.request_repaint_after(std::time::Duration::from_secs(3));
                Some((message, ctx.input(|i| i.time) + 3.))
            }
        };
        ctx.request_repaint();
    }

    fn create(
        self,
        graph: &mut Graph,
        id: NodeId,
        objects: &mut Objects,
    ) -> Result<NodeId, &'static str> {
        let (source, scene, mut mask) = objects
            .model_input(graph, id)
            .ok_or("Select elements first.")?;
        let kind = match self {
            Self::TriangulateFaces => Kind::TriangulateFaces(Default::default()),
            Self::TrisToQuads => Kind::TrisToQuads(Default::default()),
            Self::PokeFaces => Kind::PokeFaces(Default::default()),
            Self::Solidify => Kind::Solidify(Default::default()),
            Self::Subset => Kind::Subset,
            Self::Bridge | Self::GridFill => {
                // Convert on a copy so undo and cancellation keep the original selection.
                if mask.domain != Element::Edge {
                    let mesh = objects.mesh(&scene, Some(id));
                    let mut edit = (*objects.editing[&id]).clone();
                    edit.switch(Element::Edge, &scene, &mesh, id);
                    mask = edit.attribute(&scene, &mesh, id);
                }
                if matches!(self, Self::GridFill) {
                    if mask.count() < 2 {
                        return Err(
                            "Select an even edge loop or two opposite sides of a boundary.",
                        );
                    }
                    Kind::GridFill(Default::default())
                } else if mask.count() < 2 {
                    return Err("Select at least two separate edge loops or chains.");
                } else {
                    Kind::BridgeEdgeLoops(Default::default())
                }
            }
            Self::Fill => {
                if mask.domain == Element::Face {
                    return Err("Switch to vertex or edge selection to fill.");
                }
                if mask.count() < 2 {
                    return Err("Select at least two vertices or two edges.");
                }
                Kind::Fill(Default::default())
            }
            Self::Delete(mode) => Kind::Delete(mode),
            Self::Dissolve(mode) => Kind::Dissolve(Dissolve {
                mode,
                ..Default::default()
            }),
            Self::Merge(mode) => {
                let edit = &objects.editing[&id];
                let mut endpoints = vec![];
                if mask.domain == Element::Vertex && !edit.history.is_empty() {
                    for part in &scene.parts {
                        let mut history = edit.history.iter().filter_map(|(key, v)| {
                            (*key == part.key
                                && edit.selected.get(key).is_some_and(|s| s.contains(v)))
                            .then_some(*v)
                        });
                        endpoints.push(
                            history
                                .next()
                                .map(|first| [first, history.next_back().unwrap_or(first)]),
                        );
                    }
                }
                let mut clicked_parts = edit.history.iter().filter_map(|(key, v)| {
                    if mask.domain != Element::Vertex || !edit.selected.get(key)?.contains(v) {
                        return None;
                    }
                    scene.parts.iter().position(|p| p.key == *key)
                });
                let endpoint_parts = clicked_parts
                    .next()
                    .map(|first| [first, clicked_parts.next_back().unwrap_or(first)]);
                Kind::Merge(Merge {
                    endpoint_parts,
                    mode,
                    endpoints,
                    cursor: objects.settings.cursor.to_array(),
                    ..Default::default()
                })
            }
        };
        if kind.mask_domain() == Some(Element::Face) && mask.domain != Element::Face {
            let mesh = objects.mesh(&scene, Some(id));
            mask = mask.complete_faces(&scene, &mesh, id);
            if mask.count() == 0 {
                return Err("Select complete faces first.");
            }
        }
        // A rejected boundary must leave no mask, rewired connections or
        // extra undo step. Keep the evaluated input caches on success.
        let before =
            (kind.mask_domain().is_some() || matches!(self, Self::Fill)).then(|| graph.clone());
        let attribute = graph.add(Kind::Attribute(mask), Some(source));
        let output = graph.add(kind, Some(attribute));
        let result = graph.evaluate_node(output);
        if let Some(before) = before
            && let Some(message) =
                (0..scene.parts.len()).find_map(|i| graph.models.error(output, i))
        {
            *graph = before;
            return Err(message);
        }
        objects
            .editing
            .insert(output, Objects::model_result(graph, output, &result));
        Ok(output)
    }
}

pub(super) struct EditMenu {
    id: NodeId,
    start: Pos2,
    actions: Vec<Action>,
    index: usize,
}

impl EditMenu {
    pub fn shortcut(ui: &Ui, id: NodeId, domain: Element) -> Option<Self> {
        let start = ui.ctx().pointer_interact_pos()?;
        let (actions, index) = (if Shortcut::Faces.take(ui.ctx()) {
            let other = if domain == Element::Face {
                Action::Dissolve(DissolveMode::Faces)
            } else {
                Action::Fill
            };
            Some((
                vec![
                    Action::GridFill,
                    other,
                    Action::TriangulateFaces,
                    Action::TrisToQuads,
                    Action::PokeFaces,
                    Action::Solidify,
                    Action::Subset,
                ],
                0,
            ))
        } else if Shortcut::Edges.take(ui.ctx()) {
            let mut actions = vec![Action::Bridge];
            if domain == Element::Edge {
                actions.extend([Action::Fill, Action::Dissolve(DissolveMode::Edges)]);
            }
            Some((actions, 0))
        } else if Shortcut::Dissolve.take(ui.ctx()) {
            let actions = Action::deletions().collect();
            Some((
                actions,
                match domain {
                    Element::Vertex => 0,
                    Element::Edge => 1,
                    Element::Face => 2,
                },
            ))
        } else if Shortcut::Merge.take(ui.ctx()) {
            let actions = Action::merges(domain).collect();
            Some((actions, 0))
        } else {
            None
        })?;
        Some(Self {
            id,
            start,
            actions,
            index,
        })
    }

    pub fn show(
        mut self,
        ui: &Ui,
        body: Rect,
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
    ) {
        let ctx = ui.ctx();
        let pointer = ctx.pointer_interact_pos();
        if modal_cancelled(ctx) || selected.last() != Some(&self.id) {
            ctx.request_repaint();
            return;
        }
        let count = self.actions.len();
        let (title, gap) = match self.actions[0] {
            Action::Delete(_) => ("Delete", 9.),
            Action::Bridge => ("Edge", 0.),
            Action::GridFill => ("Face", 0.),
            _ => ("Merge", 0.),
        };
        let step = ((body.height() - 68. - gap) / count as f32).clamp(16., 30.);
        let width = if matches!(self.actions[0], Action::GridFill) {
            248.
        } else {
            228.
        };
        let size = vec2(width, 46. + step * count as f32 + gap);
        let center = body
            .shrink2((size * 0.5 + Vec2::splat(6.)).min(body.size() * 0.49))
            .clamp(self.start + size * 0.5 - vec2(26., 20.));
        let rect = Rect::from_center_size(center, size);
        let row = |index: usize| {
            let y = 39. + step * index as f32 + if index >= 5 { gap } else { 0. };
            Rect::from_min_size(rect.min + vec2(6., y), vec2(size.x - 12., step - 1.))
        };
        let hover = pointer.and_then(|pos| (0..count).find(|&i| row(i).contains(pos)));
        if let Some(i) = hover
            && ctx.input(|i| i.pointer.delta() != Vec2::ZERO)
        {
            self.index = i;
        }
        let enabled = objects.count() > 0;
        ctx.input(|i| {
            if i.key_pressed(Key::ArrowUp) {
                self.index = (self.index + count - 1) % count;
            }
            if i.key_pressed(Key::ArrowDown) {
                self.index = (self.index + 1) % count;
            }
        });
        let click = ctx.input(|i| i.pointer.primary_clicked());
        let number = ctx.input(|i| {
            [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                Key::Num0,
            ]
            .into_iter()
            .take(count)
            .position(|k| pressed_once(i, k, Modifiers::NONE))
        });
        let choice = if click {
            hover
        } else {
            number.or_else(|| {
                ctx.input(|i| i.key_pressed(Key::Enter))
                    .then_some(self.index)
            })
        };
        if let Some(index) = choice
            && enabled
        {
            self.actions[index].apply(ctx, graph, self.id, selected, objects);
            return;
        }
        if click {
            ctx.request_repaint();
            return;
        }
        let p = ui.painter().with_clip_rect(body);
        p.rect_filled(
            rect.translate(vec2(1., 4.)).expand(4.),
            10,
            Color32::from_black_alpha(60),
        );
        p.rect(rect, 8, PANEL, Stroke::new(1., LINE), StrokeKind::Inside);
        label(&p, rect.min + vec2(15., 19.), title, 15., TEXT);
        let info = if enabled {
            format!("{} selected", objects.count())
        } else {
            "Select elements first".to_owned()
        };
        right(
            &p,
            rect.right_top() + vec2(-14., 19.),
            info,
            12.,
            if enabled { MINT } else { MUTED },
        );
        let line = |y| {
            p.hline(
                rect.left() + 9. ..=rect.right() - 9.,
                y,
                Stroke::new(1., LINE),
            );
        };
        line(rect.top() + 34.);
        if gap > 0. {
            line(row(5).top() - 5.);
        }
        for (i, &action) in self.actions.iter().enumerate() {
            let r = row(i);
            let active = enabled && self.index == i;
            if active {
                p.rect_filled(r, 5, ACTIVE);
            }
            let (name, icon, color) = action.row();
            let at = r.left_center();
            icon.draw(
                &p,
                at + vec2(16., 0.),
                15.,
                if enabled { color } else { MUTED },
            );
            label(
                &p,
                at + vec2(33., 0.),
                name,
                14.,
                if enabled { TEXT } else { MUTED },
            );
            let shortcut = match action {
                Action::TriangulateFaces => Some(Shortcut::Triangulate),
                Action::TrisToQuads => Some(Shortcut::Quads),
                Action::Fill => Some(Shortcut::Fill),
                _ => None,
            };
            if let Some(keys) = shortcut {
                right(
                    &p,
                    r.right_center() - vec2(35., 0.),
                    keys.hint(ctx),
                    12.,
                    if active { TEXT } else { MUTED },
                );
            }
            right(
                &p,
                r.right_center() - vec2(11., 0.),
                ((i + 1) % 10).to_string(),
                12.,
                if active { PURPLE } else { MUTED },
            );
        }
        objects.edit_menu = Some(self);
    }
}
