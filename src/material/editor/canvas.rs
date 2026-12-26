use super::*;
use crate::keymap::Action as Shortcut;
use layout::Card;

impl Editor {
    fn place(&mut self, ui: &Ui, body: Rect, tree: &mut Tree, view: &View, origin: Pos2, z: f32) {
        let Some(pending) = &mut self.pending else {
            return;
        };
        let started = std::mem::take(&mut pending.first_frame);
        if ui.input(|i| i.key_pressed(Key::Escape) || i.pointer.secondary_clicked()) {
            self.pending = None;
            ui.ctx().request_repaint();
            return;
        }
        let Some(pos) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        let anchor = Vec2::from(view.nodes.grid.snap((body.clamp(pos) - origin) / z));
        tree.nodes
            .extend(pending.nodes.iter().cloned().map(|mut n| {
                n.position = (anchor + Vec2::from(n.position)).into();
                n
            }));
        tree.links.extend_from_slice(&pending.links);
        if body.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if !started && ui.input(|i| i.pointer.primary_clicked()) {
                self.selected = ((tree.nodes.len() - pending.nodes.len()) as NodeId
                    ..tree.nodes.len() as NodeId)
                    .collect();
                self.pending = None;
                self.expand = false;
            }
        }
        ui.ctx().request_repaint();
    }

    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        head: Rect,
        canvas: Response,
        tree: &mut Tree,
        view: &mut View,
        (slot, mut fit): (u32, bool),
    ) {
        let body = canvas.rect;
        let menu = Popup::is_any_open(ui.ctx());
        let enabled = ui.is_enabled() && !menu && self.pending.is_none();
        let keys =
            enabled && !ui.ctx().egui_wants_keyboard_input() && !ui.input(|i| i.pointer.any_down());
        view.cut.update(ui, body, enabled && self.linking.is_none());
        let cutting = view.cut.active();
        let hover = crate::keymap::search::hot(ui, body);
        let target = self.target;
        let id = |index: usize| panel_id(slot, ("material node", target, index));
        let context_click = enabled
            && !cutting
            && self.linking.is_none()
            && ui.input(|i| i.pointer.secondary_clicked())
            && (canvas.secondary_clicked()
                || (0..tree.nodes.len()).any(|i| {
                    ui.ctx()
                        .read_response(id(i))
                        .is_some_and(|r| r.secondary_clicked())
                }));
        let prior = self.active();
        if let Some((entry, interactive)) = view
            .nodes
            .menu
            .show(ui, head, body, context_click, catalog)
            .or_else(|| {
                self.add_command
                    .take_if(|(target, _)| *target == slot)
                    .map(|(_, entry)| (entry, false))
            })
        {
            self.add(tree, entry, slot, interactive, view.nodes.grid);
            fit |= !interactive;
        } else if keys
            && !cutting
            && (hover || slot == 0)
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            && self.linking.take().is_none()
        {
            self.back();
        }
        if keys && hover && !cutting {
            if Shortcut::SelectNodes.take(ui.ctx()) {
                self.selected = (0..tree.nodes.len() as NodeId).collect();
            }
            let copy = Shortcut::CopyNodes.take(ui.ctx());
            if copy || Shortcut::PasteNodes.pressed(ui.ctx()) {
                self.warning = self.clipboard(ui.ctx(), tree, slot, copy).err();
            }
            if Shortcut::ArrangeNodes.take(ui.ctx()) {
                tree.arrange(0);
                fit = true;
            }
            self.delete |= Shortcut::Delete.take(ui.ctx());
            if Shortcut::Duplicate.take(ui.ctx()) {
                self.duplicate = Some(slot);
            }
        }
        if std::mem::take(&mut self.delete) {
            self.remove_selected(tree);
        }
        if self.duplicate == Some(slot) {
            self.duplicate = None;
            self.start_duplicate(tree, slot);
        }
        let expanded = self.active().filter(|_| self.expand);
        let mut cards = tree.cards(!self.path.is_empty(), expanded);
        let (p, z, command) = view.nodes.navigate(ui, head, &canvas, fit, cutting, || {
            let mut bounds = Rect::NOTHING;
            for (i, c) in cards.iter().enumerate() {
                bounds = bounds.union(c.bounds);
                if tree.nodes[i].id == "NodeFrame" {
                    bounds = bounds.union(frame_bounds(tree, &cards, i));
                }
            }
            bounds
        });
        let origin = view.nodes.draw_grid(&p, body);
        if let Some(command) = command {
            command.apply_to_nodes(&mut self.selected, 0..tree.nodes.len() as NodeId);
        }

        let old_nodes = tree.nodes.len();
        let old_links = tree.links.len();
        let placing = self.placing() == Some(slot);
        if placing {
            self.place(ui, body, tree, view, origin, z);
            cards = tree.cards(!self.path.is_empty(), expanded);
        }
        let screen =
            |r: Rect| Rect::from_center_size(origin + r.center().to_vec2() * z, r.size() * z);
        let point = |port: Port| {
            cards[port.node]
                .point(port)
                .map(|pos| origin + pos.to_vec2() * z)
        };
        if cards.is_empty() {
            p.text(
                body.center(),
                Align2::CENTER_CENTER,
                "Right-click or press Tab to add a node",
                FontId::proportional(14.),
                MUTED,
            );
        }
        let selection_rect = if enabled && !cutting && !placing && self.linking.is_none() {
            view.nodes.select_box(
                &canvas,
                &mut self.selected,
                cards
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (i as NodeId, screen(c.bounds))),
            )
        } else {
            None
        };
        for (i, _) in tree
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.id == "NodeFrame")
        {
            let r = screen(frame_bounds(tree, &cards, i));
            p.rect_filled(r, 8, Color32::from_rgba_unmultiplied(130, 113, 179, 30));
            p.rect_stroke(
                r,
                8,
                Stroke::new(1., PURPLE.gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
        }
        let pin = |index: usize, output: bool, key: &str| {
            cards[index]
                .ports
                .iter()
                .copied()
                .find(|port| port.output == output && port.socket(tree).unwrap().key == key)
        };
        for (i, link) in tree.links.iter().enumerate() {
            if let (Some(a), Some(b)) = (
                pin(link.from, true, &link.output),
                pin(link.to, false, &link.input),
            ) {
                let mut wire = nodes::wire(
                    point(a).unwrap(),
                    point(b).unwrap(),
                    z,
                    socket_color(&a.socket(tree).unwrap().kind),
                );
                view.cut.preview(i, &mut wire, |pos| {
                    body.contains(pos) && !cards.iter().any(|c| screen(c.bounds).contains(pos))
                });
                p.add(wire);
            }
        }
        if let Some(port) = self.linking
            && let Some(from) = point(port)
            && let Some(to) = ui.ctx().pointer_hover_pos()
        {
            let (a, b) = if port.output { (from, to) } else { (to, from) };
            p.add(nodes::wire(a, b, z, TEXT));
        }
        if canvas.clicked() || canvas.secondary_clicked() {
            self.linking = None;
            self.warning = None;
        }
        let mut stop = false;
        let mut hovered = None;
        let mut movement = Vec2::ZERO;
        let shift = ui.input(|i| i.modifiers.shift);
        let mut order: Vec<_> = (0..cards.len()).collect();
        order.sort_by_key(|&i| self.selected.contains(&(i as NodeId)) || i >= old_nodes);
        for index in order {
            let card = &cards[index];
            let rect = screen(card.bounds);
            let node_id = index as NodeId;
            let response = ui
                .interact(rect.intersect(body), id(index), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Grab);
            let shader = &tree.nodes[index];
            let spec = shader.spec();
            if enabled && !cutting && !placing {
                if response.double_clicked()
                    && shader.id == "ShaderNodeGroup"
                    && self.path.len() < 8
                {
                    tree.nodes[index]
                        .group
                        .get_or_insert_with(|| Box::new(Tree::group()));
                    self.enter = Some(index);
                }
                if response.clicked() {
                    if shift && self.selected.contains(&node_id) {
                        self.selected.retain(|&s| s != node_id);
                    } else {
                        if !shift {
                            self.selected.clear();
                        }
                        self.selected.push(node_id);
                    }
                }
                if response.drag_started_by(PointerButton::Primary) {
                    if !shift && !self.selected.contains(&node_id) {
                        self.selected.clear();
                    }
                    self.selected.retain(|&s| s != node_id);
                    self.selected.push(node_id);
                    view.nodes.drag_origin = tree.nodes[index].position.into();
                }
                if response.dragged_by(PointerButton::Primary)
                    && let Some(delta) = response.total_drag_delta()
                {
                    let anchor = view.nodes.grid.snap(view.nodes.drag_origin + delta / z);
                    movement = Vec2::from(anchor) - Vec2::from(tree.nodes[index].position);
                }
            }
            let active = self.active() == Some(index) || index >= old_nodes;
            let selected = active || self.selected.contains(&node_id);
            nodes::node_body(
                &p,
                rect,
                z,
                (icon(&spec.category), accent(&spec.category)),
                selected,
                active,
                response.hovered(),
            );
            let n = &tree.nodes[index];
            let title = match (self.path.is_empty(), index) {
                (false, 0) => "Group Input",
                (false, 1) => "Group Output",
                _ if spec.id == "NodeFrame" => &n.text,
                _ => &spec.name,
            };
            let size = n
                .settings
                .get("label_size")
                .and_then(Value::as_f64)
                .unwrap_or(14.5)
                .clamp(10., 24.) as f32;
            let space = if n.ramp.is_empty() { 54. } else { 107. };
            node_label(
                &p,
                rect.left_center() + vec2(46., 0.) * z,
                title,
                size * z,
                rect.width() - space * z,
            );
            if !n.ramp.is_empty() {
                inspector::gradient(
                    &p,
                    Rect::from_center_size(
                        rect.right_center() - vec2(32., 0.) * z,
                        vec2(44., 13.) * z,
                    ),
                    &n.ramp,
                    n.interpolation,
                );
            }
            if spec.id == "ShaderNodeGroup" {
                response.on_hover_text("Double-click to open the group");
            }
            for &port in &card.ports {
                let s = port.socket(tree).unwrap();
                let center = point(port).unwrap();
                let hit = Rect::from_center_size(center, Vec2::splat(18. * z)).intersect(body);
                let pin = ui
                    .interact(
                        hit,
                        panel_id(
                            slot,
                            (
                                "material socket",
                                self.target,
                                index,
                                port.output,
                                port.slot,
                            ),
                        ),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Crosshair);
                if ui
                    .ctx()
                    .pointer_hover_pos()
                    .is_some_and(|p| hit.contains(p))
                {
                    hovered = Some(port);
                }
                if enabled && !cutting && !placing {
                    if pin.clicked() {
                        self.connect(tree, port);
                    }
                    if pin.drag_started_by(PointerButton::Primary) {
                        self.linking = Some(port);
                    }
                    if pin.drag_stopped_by(PointerButton::Primary) {
                        stop = true;
                    }
                    if pin.secondary_clicked() {
                        self.linking = None;
                        tree.links.retain(|l| {
                            if port.output {
                                l.from != index || l.output != s.key
                            } else {
                                l.to != index || l.input != s.key
                            }
                        });
                    }
                }
                let color = if hovered == Some(port) || self.linking == Some(port) {
                    TEXT
                } else {
                    socket_color(&s.kind)
                };
                p.circle(center, 5. * z, color, Stroke::new(1.3 * z, BORDER));
                if pin.hovered() {
                    pin.on_hover_ui(|ui| {
                        ui.strong(if s.name.is_empty() { &s.key } else { &s.name });
                        let node = &tree.nodes[index];
                        let values = if port.output {
                            &node.outputs
                        } else {
                            &node.inputs
                        };
                        if !port.output
                            && let Some(l) = tree
                                .links
                                .iter()
                                .find(|l| l.to == index && l.input == s.key)
                        {
                            ui.label(format!("{} · {}", tree.nodes[l.from].spec().name, l.output));
                        } else if let Some(value) = values.get(&s.key).unwrap_or(&s.value).as_f64()
                        {
                            ui.label(format!("{value:.4}"));
                        }
                        ui.weak("Right-click to disconnect");
                    });
                }
            }
        }
        if stop {
            if let Some(end) = hovered {
                self.connect(tree, end);
            } else {
                self.linking = None;
            }
        }
        if movement != Vec2::ZERO {
            for (i, n) in tree.nodes.iter_mut().enumerate() {
                if self.selected.contains(&(i as NodeId))
                    || n.frame
                        .is_some_and(|f| self.selected.contains(&(f as NodeId)))
                {
                    n.position = (Vec2::from(n.position) + movement).into();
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
        if self.active() != prior {
            self.expand = false;
        }
        if let Some(port) = hovered.or(self.linking) {
            let socket = port.socket(tree).unwrap();
            let kind = if port.output { "Output" } else { "Input" };
            let socket_name = if socket.key == socket.name || socket.name.is_empty() {
                socket.key.clone()
            } else {
                format!("{} ({})", socket.name, socket.key)
            };
            hint(
                &p,
                body,
                &format!("{kind}  ·  {socket_name}  ·  {}", socket.kind),
                socket_color(&socket.kind),
            );
        } else if let Some(warning) = &self.warning {
            hint(&p, body, warning, PINK);
        }
        view.cut.finish_frame(&p, |ids| {
            ids.sort_unstable();
            for &i in ids.iter().rev() {
                tree.links.remove(i);
            }
        });
        if placing && self.pending.is_some() {
            tree.nodes.truncate(old_nodes);
            tree.links.truncate(old_links);
        }
    }
}

fn frame_bounds(tree: &Tree, cards: &[Card], index: usize) -> Rect {
    let mut bounds = cards[index].bounds;
    for (i, child) in tree.nodes.iter().enumerate() {
        if child.frame == Some(index) {
            bounds = bounds.union(cards[i].bounds);
        }
    }
    if tree.nodes[index].settings.get("shrink") == Some(&Value::Bool(false)) {
        bounds = bounds.union(Rect::from_min_size(
            cards[index].bounds.min,
            vec2(520., 300.),
        ));
    }
    bounds.expand(15.)
}

fn hint(p: &Painter, area: Rect, line: &str, color: Color32) {
    let text = p.layout_no_wrap(line.into(), FontId::proportional(13.), color);
    let at = area.left_bottom() + vec2(12., -12. - text.size().y);
    p.rect_filled(Rect::from_min_size(at, text.size()).expand(5.), 4, CANVAS);
    p.galley(at, text, TEXT);
}
