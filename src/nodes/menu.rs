use crate::{
    geometry::{
        Primitive, Tube,
        splines::{CurveDomain, CurvePrimitive, SplineType},
    },
    graph::{Element, Kind},
    ui::*,
};
use eframe::egui::*;

#[derive(Default)]
pub(super) struct NodeMenu {
    query: String,
    index: usize,
    at: Option<Pos2>,
}

#[derive(Clone)]
pub(super) struct NodeChoice {
    pub kind: Kind,
    pub standalone: bool,
}

impl NodeChoice {
    fn name(&self) -> &'static str {
        if self.standalone {
            "Empty Curve"
        } else {
            self.kind.name()
        }
    }
}

fn add_width(head: Rect) -> f32 {
    if head.width() >= 390. {
        88.
    } else if head.width() >= 340. {
        46.
    } else {
        28.
    }
}

pub(super) fn bake_button(ui: &Ui, head: Rect, curve: bool) -> Option<bool> {
    let width = if head.width() >= 425. { 72. } else { 28. };
    let rect = Rect::from_center_size(
        head.left_center() + vec2(160. + add_width(head) + width * 0.5, 0.),
        vec2(width, 28.),
    );
    let button = hit(ui, rect, "bake selection").on_hover_ui(|ui| {
        ui.strong(if curve { "Bake to Curve  (Ctrl+B)" } else { "Bake to Mesh  (Ctrl+B)" });
        ui.label("Combine selected outputs, materials and attributes. Include an empty destination to fill it.");
        ui.weak("Original branches are kept and hidden.");
    });
    let color = highlight(ui.painter(), &button, false);
    Icon::Save.draw(ui.painter(), rect.left_center() + vec2(14., 0.), 16., color);
    if width > 28. {
        label(
            ui.painter(),
            rect.left_center() + vec2(28., 0.),
            "Bake",
            14.,
            color,
        );
    }
    let mut choice = button.clicked().then_some(curve);
    if head.width() >= 450. {
        let arrow = hit(
            ui,
            Rect::from_center_size(rect.right_center() + vec2(11., 0.), vec2(22., 28.)),
            "bake options",
        )
        .on_hover_text("Choose bake destination");
        let color = highlight(ui.painter(), &arrow, false);
        Icon::Down.draw(ui.painter(), arrow.rect.center(), 14., color);
        Popup::menu(&arrow).show(|ui| {
            for (target, name) in [(false, "Bake to Mesh"), (true, "Bake to Curve")] {
                if ui.button(name).clicked() {
                    choice = Some(target);
                    ui.close();
                }
            }
        });
    }
    choice
}

impl NodeMenu {
    pub(super) fn show(
        &mut self,
        ui: &Ui,
        head: Rect,
        body: Rect,
        context_click: bool,
    ) -> Option<(NodeChoice, bool)> {
        divider(ui.painter(), head.left() + 148., head.center().y);
        let width = add_width(head);
        let add = hit(
            ui,
            Rect::from_center_size(
                head.left_center() + vec2(158. + width / 2., 0.),
                vec2(width, 28.),
            ),
            "add",
        )
        .on_hover_text("Add node  (Tab or right-click)");
        let col = highlight(ui.painter(), &add, false);
        Icon::Plus.draw(
            ui.painter(),
            add.rect.left_center() + vec2(14., 0.),
            15.,
            col,
        );
        if width > 46. {
            label(
                ui.painter(),
                add.rect.left_center() + vec2(29., 0.),
                "Add",
                14.,
                col,
            );
        }
        if width > 30. {
            Icon::Down.draw(
                ui.painter(),
                add.rect.right_center() - vec2(13., 0.),
                14.,
                col,
            );
        }

        let by_tab = ui.is_enabled()
            && ui.rect_contains_pointer(body)
            && !ui.ctx().text_edit_focused()
            && !Popup::is_any_open(ui.ctx())
            && ui.input_mut(|i| {
                !i.pointer.any_down()
                    && !i.modifiers.any()
                    && i.consume_key(Modifiers::NONE, Key::Tab)
            });
        let at_pointer = by_tab || context_click;
        if at_pointer {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&add));
        }
        let opening = at_pointer || add.clicked();
        if opening {
            self.query.clear();
            self.index = 0;
            self.at = if at_pointer {
                ui.ctx().pointer_interact_pos()
            } else {
                None
            };
        }
        let mut popup = Popup::from_toggle_button_response(&add)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(306.);
        if let Some(position) = self.at {
            popup = popup.at_position(position);
        }
        popup
            .show(|ui| self.search(ui, opening))?
            .inner
            .map(|kind| (kind, self.at.is_some()))
    }

    fn search(&mut self, ui: &mut Ui, opening: bool) -> Option<NodeChoice> {
        let wide = ui.ctx().content_rect().width() >= 920.;
        ui.set_width(if wide { 596. } else { 292. });
        let field = ui.make_persistent_id("node search");
        let (up, down, enter) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        if opening || up || down {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        let search = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(field)
                .hint_text("Search nodes…")
                .font(FontId::proportional(15.))
                .margin(Margin::symmetric(9, 7))
                .desired_width(f32::INFINITY),
        );
        if opening || up || down {
            search.request_focus();
        }
        if search.changed() {
            self.index = 0;
        }

        let query = self
            .query
            .to_lowercase()
            .replace('é', "e")
            .replace('-', "")
            .split_whitespace()
            .collect::<String>();
        let mut results = [
            Kind::Source(Primitive::CUBE),
            Kind::Mesh(None),
            Kind::Source(Primitive::Tube(Tube::KNOT)),
            Kind::Source(Primitive::Tube(Tube::TORUS)),
            Kind::Transform(Default::default()),
            Kind::Bone(Default::default()),
            Kind::BoneDeform(Default::default()),
            Kind::AutomaticWeights,
            Kind::JoinMesh,
            Kind::JoinCurve,
            Kind::CurveToMesh { fill_caps: false },
            Kind::MeshToCurve,
            Kind::Subset,
            Kind::ApplySubset(Default::default()),
            Kind::SurfaceDeform(Default::default()),
            Kind::MeshDeform(Default::default()),
            Kind::Shrinkwrap(Default::default()),
            Kind::SmoothMesh(Default::default()),
            Kind::LaplacianSmooth(Default::default()),
            Kind::CorrectiveSmooth(Default::default()),
            Kind::Subdivision(Default::default()),
            Kind::LoopCut(Default::default()),
            Kind::Extrude(Default::default()),
            Kind::Inset(Default::default()),
            Kind::Bevel(Default::default()),
            Kind::Delete(Default::default()),
            Kind::Dissolve(Default::default()),
            Kind::Merge(Default::default()),
            Kind::Fill(Default::default()),
            Kind::GridFill(Default::default()),
            Kind::TriangulateFaces(Default::default()),
            Kind::TrisToQuads(Default::default()),
            Kind::PokeFaces(Default::default()),
            Kind::Solidify(Default::default()),
            Kind::BridgeEdgeLoops(Default::default()),
            Kind::Material(Default::default()),
        ]
        .into_iter()
        .chain([
            Kind::Curve(Default::default()),
            Kind::CurvePrimitive(CurvePrimitive::CIRCLE),
            Kind::CurvePrimitive(CurvePrimitive::LINE),
        ])
        .chain(SplineType::ALL.map(Kind::spline))
        .chain(Element::ALL.map(Kind::attribute))
        .chain([
            Kind::curve_attribute(CurveDomain::Point),
            Kind::curve_attribute(CurveDomain::Spline),
        ])
        .chain([
            Kind::ConvertAttribute(Element::Vertex),
            Kind::AttributeMath(Default::default()),
            Kind::InvertAttribute,
            Kind::RemapAttribute(Default::default()),
            Kind::SmoothAttribute(Default::default()),
        ])
        .chain(Element::ALL.map(Kind::save))
        .chain(Element::ALL.map(Kind::load))
        .chain([Kind::Source(Primitive::Obj(None)), Kind::SaveObj(None)])
        .map(|kind| NodeChoice {
            kind,
            standalone: false,
        })
        .chain([NodeChoice {
            kind: Kind::Curve(Default::default()),
            standalone: true,
        }])
        .filter(|item| {
            let name = item
                .name()
                .to_lowercase()
                .replace('é', "e")
                .replace('-', "");
            (matches!(item.kind, Kind::Mesh(None)) && "emptymesh".contains(&query))
                || name.replace(' ', "").contains(&query)
                || self
                    .query
                    .split_whitespace()
                    .all(|word| name.contains(&word.to_ascii_lowercase()))
                || name
                    .split_whitespace()
                    .filter_map(|word| word.chars().next())
                    .eq(query.chars())
        })
        .collect::<Vec<_>>();
        results.sort_by_key(|kind| !kind.name().replace(' ', "").eq_ignore_ascii_case(&query));
        let count = results.len();
        self.index = self.index.min(count.saturating_sub(1));
        if count == 0 {
            ui.add_sized([ui.available_width(), 35.], Label::new("No matching nodes"));
            return None;
        }
        if up {
            self.index = (self.index + count - 1) % count;
        }
        if down {
            self.index = (self.index + 1) % count;
        }
        let mut choice = enter.then(|| results[self.index].clone());
        ui.spacing_mut().item_spacing.y = 2.;
        // Fit the unfiltered catalog below the panel header on typical
        // desktop windows. Smaller windows still scroll at a readable size.
        let available = (ui.ctx().content_rect().height() - 120.).max(120.);
        let columns = if wide && count > 26 { 2 } else { 1 };
        let rows = count.div_ceil(columns);
        let step = (available / rows as f32).clamp(22., 30.).floor();
        let height = (rows as f32 * step - 2.).min(available);
        ScrollArea::vertical()
            .min_scrolled_height(height)
            .max_height(height)
            .show(ui, |ui| {
                let (_, area) =
                    ui.allocate_space(vec2(ui.available_width(), rows as f32 * step - 2.));
                let stride = (area.width() + 10.) / columns as f32;
                for (index, item) in results.into_iter().enumerate() {
                    let r = Rect::from_min_size(
                        area.min
                            + vec2((index / rows) as f32 * stride, (index % rows) as f32 * step),
                        vec2(stride - 10., step - 2.),
                    );
                    let row = ui.interact(r, ui.scope_id().with(index), Sense::click());
                    let row = row.on_hover_cursor(CursorIcon::PointingHand);
                    if row.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                        self.index = index;
                    }
                    let p = ui.painter();
                    let (icon, accent, category) = item.kind.style();
                    highlight(p, &row, self.index == index);
                    icon.draw(p, r.left_center() + vec2(17., 0.), 17., accent);
                    label(p, r.left_center() + vec2(34., 0.), item.name(), 14., TEXT);
                    right(p, r.right_center() - vec2(9., 0.), category, 12., MUTED);
                    if self.index == index && (up || down || opening || search.changed()) {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        choice = Some(item);
                    }
                }
            });
        if choice.is_some() {
            search.surrender_focus();
            ui.close();
        }
        choice
    }
}
