use crate::keymap::Action as Shortcut;
use crate::{
    geometry::{
        Primitive, Tube,
        splines::{CurveDomain, CurvePrimitive, SplineType},
    },
    graph::{Constraint, ConstraintKind, Element, Kind},
    ui::*,
};
use eframe::egui::*;

#[derive(Default)]
pub(crate) struct NodeMenu {
    query: String,
    images: bool,
    catalog: bool,
    index: usize,
    at: Option<Pos2>,
}

fn add_width(head: Rect) -> f32 {
    if head.width() >= 390. {
        88.
    } else if head.width() >= 360. {
        64.
    } else if head.width() >= 272. {
        88.
    } else if head.width() >= 250. {
        64.
    } else if head.width() >= 232. {
        46.
    } else {
        28.
    }
}

pub(crate) trait MenuItem: Clone {
    fn catalog(&self) -> bool {
        false
    }
    fn compositor(&self) -> bool {
        false
    }
    fn name(&self) -> &str;
    fn style(&self) -> (Icon, Color32, &'static str);
    fn alias(&self, query: &str) -> bool;
    fn for_query(self, _query: &str) -> Self {
        self
    }
    fn tooltip(&self) -> Option<String> {
        None
    }
}

impl MenuItem for Kind {
    fn catalog(&self) -> bool {
        matches!(self,Kind::Compositor(c) if matches!(c.op,crate::render::Op::Catalog(_)))
    }
    fn compositor(&self) -> bool {
        matches!(self, Kind::Compositor(_))
    }
    fn for_query(mut self, query: &str) -> Self {
        use crate::modeling::{Process, process::BooleanOp};
        if let Kind::Process(Process::Boolean(op)) = &mut self
            && !query.is_empty()
        {
            if "union".starts_with(query) {
                *op = BooleanOp::Union;
            } else if "intersection".starts_with(query) {
                *op = BooleanOp::Intersection;
            }
        }
        self
    }
    fn name(&self) -> &str {
        self.name()
    }
    fn tooltip(&self) -> Option<String> {
        if let Kind::Compositor(c) = self
            && let crate::render::Op::Catalog(id) = c.op
        {
            return Some(format!(
                "Full Catalog · {}\n{}",
                id.identifier(),
                id.summary()
            ));
        }
        if matches!(self, Kind::Process(crate::modeling::Process::Boolean(_))) {
            return Some("Select two closed meshes in order. Difference cuts the second mesh out of the first. Choose Union or Intersection in Node Properties.".into());
        }
        if let Kind::Constraint(c) = self {
            return Some(if c.kind == ConstraintKind::Ik {
                "Select a target, optionally a pole, then the last bone in the chain. Rotate the chain to reach the target."
            } else if c.kind.limit() {
                "Select the Bone or Transform to limit. The constraint is appended to its stack."
            } else {
                "Select the target first and the Bone or Transform to constrain last. You can also wire the target later."
            }.into());
        }
        if matches!(self, Kind::MergeTimeline(_)) {
            return Some("Add animation from the selected Timeline nodes. Choose each layer's influence in Node Properties.".into());
        }
        if let Kind::Addon(a) = self {
            return Some(format!(
                "{}  ·  {}\n{}",
                a.addon, a.spec.key, a.spec.description
            ));
        }
        None
    }
    fn style(&self) -> (Icon, Color32, &'static str) {
        self.style()
    }
    fn alias(&self, query: &str) -> bool {
        if self.image_node() {
            return "compositor".starts_with(query)
                || match self {
                    Kind::Render(_) => "renderlayers".starts_with(query),
                    Kind::Compositor(c) => c.op.alias(query),
                    _ => false,
                };
        }
        if matches!(self, Kind::Process(crate::modeling::Process::Boolean(_))) {
            return ["union", "difference", "subtract", "intersection", "csg"]
                .iter()
                .any(|name| name.starts_with(query));
        }
        if let Kind::Constraint(c) = self {
            return "constraint".starts_with(query)
                || (c.kind == ConstraintKind::Ik && "ikconstraint".starts_with(query))
                || ("aim".starts_with(query) && c.kind == ConstraintKind::DampedTrack);
        }
        if matches!(self, Kind::MergeTimeline(_)) {
            return ["additive", "layers", "animationlayers", "timelinelayers"]
                .iter()
                .any(|a| a.starts_with(query));
        }
        matches!(self,Kind::Addon(a) if a.addon.contains(query)||a.spec.key.contains(query)||"addon".starts_with(query))
            || (matches!(self, Kind::Mesh(None)) && "emptymesh".contains(query))
            || (matches!(self, Kind::SoftAlignment(_))
                && ("fastwrapping".contains(query) || "nonrigidalignment".starts_with(query)))
            || (matches!(self, Kind::BlendShape(_))
                && [
                    "blendshapedeformer",
                    "blendshapes",
                    "shapekeys",
                    "morphtargets",
                ]
                .iter()
                .any(|name| name.starts_with(query)))
    }
}

pub(crate) fn geometry() -> impl Iterator<Item = Kind> {
    [
        Kind::Source(Primitive::CUBE),
        Kind::Mesh(None),
        Kind::Source(Primitive::Tube(Tube::KNOT)),
        Kind::Source(Primitive::Tube(Tube::TORUS)),
        Kind::Transform(Default::default()),
        Kind::Camera(Default::default()),
        Kind::Render(Default::default()),
        Kind::Bone(Default::default()),
        Kind::BoneDeform(Default::default()),
        Kind::BlendShape(Default::default()),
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
        Kind::SelectPointPairs(Default::default()),
        Kind::SplinesToPointPairs(Default::default()),
        Kind::RigidAlignment(Default::default()),
        Kind::SoftAlignment(Default::default()),
        Kind::FixSymmetry(Default::default()),
        Kind::TransferMorphs(Default::default()),
        Kind::TransferAttributes(Default::default()),
        Kind::Uv(Default::default()),
        Kind::Sculpt(Default::default()),
        Kind::SmoothMesh(Default::default()),
        Kind::LaplacianSmooth(Default::default()),
        Kind::CorrectiveSmooth(Default::default()),
        Kind::Subdivision(Default::default()),
        Kind::LoopCut(Default::default()),
        Kind::Extrude(Default::default()),
        Kind::EXTRUDE_CURVE,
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
        Kind::Timeline,
        Kind::MergeTimeline(Vec::new()),
        Kind::Reroute,
        Kind::Viewer,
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
    .chain(crate::modeling::Process::ALL.map(Kind::Process))
    .chain(ConstraintKind::ALL.map(|kind| Kind::Constraint(Constraint::new(kind))))
    .chain(crate::addons::catalog())
    .chain(crate::render::catalog())
}

impl NodeMenu {
    pub(crate) fn show<T: MenuItem>(
        &mut self,
        ui: &Ui,
        head: Rect,
        body: Rect,
        context_click: bool,
        catalog: impl FnOnce() -> Vec<T>,
    ) -> Option<(T, bool)> {
        let width = add_width(head);
        let start = if head.width() < 360. {
            46.
        } else {
            divider(ui.painter(), head.left() + 148., head.center().y);
            158.
        };
        let add = hit(
            ui,
            Rect::from_center_size(
                head.left_center() + vec2(start + width / 2., 0.),
                vec2(width, 28.),
            ),
            "add",
        )
        .on_hover_text(
            Shortcut::AddNode.tooltip(ui.ctx(), "Add node or right-click on the canvas"),
        );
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
        if width == 46. || width > 64. {
            Icon::Down.draw(
                ui.painter(),
                add.rect.right_center() - vec2(13., 0.),
                14.,
                col,
            );
        }

        let by_tab = ui.is_enabled()
            && crate::keymap::search::hot(ui, body)
            && !ui.ctx().text_edit_focused()
            && !Popup::is_any_open(ui.ctx())
            && !ui.input(|i| i.pointer.any_down())
            && Shortcut::AddNode.take(ui.ctx());
        let at_pointer = by_tab || context_click;
        if at_pointer {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&add));
        }
        let opening = at_pointer || add.clicked();
        if opening {
            self.query.clear();
            self.images = false;
            self.catalog = false;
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
            .show(|ui| self.search(ui, opening, catalog))?
            .inner
            .map(|kind| (kind, self.at.is_some()))
    }

    fn search<T: MenuItem>(
        &mut self,
        ui: &mut Ui,
        opening: bool,
        catalog: impl FnOnce() -> Vec<T>,
    ) -> Option<T> {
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
        let catalog = catalog();
        let tabs = catalog.iter().any(MenuItem::compositor);
        let mut tab_changed = false;
        let search = ui
            .horizontal(|ui| {
                if tabs && ui.toggle_value(&mut self.images, "Compositor").clicked() {
                    self.catalog = false;
                    tab_changed = true;
                    self.query.clear();
                    self.index = 0;
                }
                if tabs && ui.toggle_value(&mut self.catalog, "Full Catalog").clicked() {
                    self.images = false;
                    tab_changed = true;
                    self.query.clear();
                    self.index = 0;
                }
                ui.add(
                    TextEdit::singleline(&mut self.query)
                        .id(field)
                        .hint_text("Search nodes…")
                        .font(FontId::proportional(15.))
                        .margin(Margin::symmetric(9, 7))
                        .desired_width(f32::INFINITY),
                )
            })
            .inner;
        if opening || up || down || tab_changed {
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
        let mut results = catalog
            .into_iter()
            .filter(|item| {
                if query.is_empty() {
                    return if self.catalog {
                        item.catalog()
                    } else {
                        !item.catalog() && item.compositor() == self.images
                    };
                }
                if self.catalog && !item.catalog()
                    || self.images && (!item.compositor() || item.catalog())
                {
                    return false;
                }
                let name = item
                    .name()
                    .to_lowercase()
                    .replace('é', "e")
                    .replace('-', "");
                item.catalog() && format!("catalog{}", name.replace(' ', "")).contains(&query)
                    || item.alias(&query)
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
        let step = (available / rows as f32).clamp(21., 30.).floor();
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
                    let (icon, accent, category) = item.style();
                    highlight(p, &row, self.index == index);
                    icon.draw(p, r.left_center() + vec2(17., 0.), 17., accent);
                    let category = if item.catalog() && !self.catalog {
                        "Catalog"
                    } else {
                        category
                    };
                    let tag = right(p, r.right_center() - vec2(9., 0.), category, 12., MUTED);
                    let at = r.left_center() + vec2(34., 0.);
                    node_label(p, at, item.name(), 14., tag.left() - at.x - 6.);
                    if self.index == index
                        && (up || down || opening || tab_changed || search.changed())
                    {
                        row.scroll_to_me(None);
                    }
                    if row.hovered()
                        && let Some(tip) = item.tooltip()
                    {
                        row.clone().on_hover_text(tip);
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
        choice.map(|item| item.for_query(&query))
    }
}
