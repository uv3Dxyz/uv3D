use super::*;
use crate::nodes::{self, MenuItem, WireCut};

mod canvas;
mod inspector;
mod layout;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Port {
    node: usize,
    output: bool,
    slot: usize,
}
impl Port {
    fn socket(self, tree: &Tree) -> Option<&'static Socket> {
        let s = tree.nodes.get(self.node)?.spec();
        if self.output {
            s.outputs.get(self.slot)
        } else {
            s.inputs.get(self.slot)
        }
    }
}

#[derive(Default)]
struct View {
    nodes: NodeEditor,
    cut: WireCut<usize>,
}

// Add and duplicate previews live outside the project until the placement click.
struct Placement {
    slot: u32,
    nodes: Vec<Shader>,
    links: Vec<Link>,
    first_frame: bool,
}

pub(crate) struct Editor {
    target: NodeId,
    views: BTreeMap<u32, View>,
    selected: Vec<NodeId>,
    linking: Option<Port>,
    path: Vec<usize>,
    enter: Option<usize>,
    leave: bool,
    expand: bool,
    size: usize,
    warning: Option<String>,
    close: bool,
    pending: Option<Placement>,
    pub(crate) add_command: Option<(u32, Entry)>,
    pub(crate) duplicate: Option<u32>,
    pub(crate) delete: bool,
    preview: crate::viewport::MaterialPreview,
    show_preview: bool,
}

fn accent(category: &str) -> Color32 {
    match category {
        "Shader" => MINT,
        "Input" => PINK,
        "Color" => Color32::from_rgb(240, 201, 97),
        "Output" => Color32::from_rgb(255, 131, 101),
        "Texture" => Color32::from_rgb(251, 170, 96),
        "Math" | "Vector" => BLUE,
        _ => PURPLE,
    }
}

fn icon(category: &str) -> Icon {
    match category {
        "Shader" | "Color" => Icon::Material,
        "Texture" => Icon::GridFill,
        "Input" => Icon::Load,
        "Output" => Icon::Save,
        "Math" => Icon::Math,
        "Vector" | "Displacement" => Icon::Move,
        _ => Icon::Graph,
    }
}

fn socket_color(kind: &str) -> Color32 {
    match kind {
        "SHADER" => MINT,
        "RGBA" => accent("Color"),
        "VECTOR" | "ROTATION" => PURPLE,
        "BOOLEAN" => PINK,
        _ => LABEL,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Entry {
    spec: &'static Spec,
    preset: Option<(&'static str, &'static str)>,
}

impl MenuItem for Entry {
    fn name(&self) -> &'static str {
        self.preset.map_or(&self.spec.name, |p| p.0)
    }
    fn style(&self) -> (Icon, Color32, &'static str) {
        let category = &self.spec.category;
        (icon(category), accent(category), category)
    }
    fn alias(&self, query: &str) -> bool {
        self.spec.id.to_ascii_lowercase().contains(query)
    }
    fn tooltip(&self) -> Option<String> {
        Some(format!("{}\n{}", self.spec.id, native::usage(self.spec)))
    }
}

pub(crate) fn catalog() -> Vec<Entry> {
    let mut items: Vec<_> = CATALOG
        .iter()
        .map(|spec| Entry { spec, preset: None })
        .collect();
    for (name, id, mode) in [
        ("Mix Color", "ShaderNodeMix", "RGBA"),
        ("Mix Vector", "ShaderNodeMix", "VECTOR"),
        ("Map Range (Vector)", "ShaderNodeMapRange", "FLOAT_VECTOR"),
    ] {
        items.push(Entry {
            spec: spec(id).unwrap(),
            preset: Some((name, mode)),
        });
    }
    items.sort_by(|a, b| {
        a.spec
            .category
            .cmp(&b.spec.category)
            .then_with(|| a.name().cmp(b.name()))
    });
    items
}

impl Studio {
    pub(crate) fn open_material(&mut self, target: NodeId) {
        let Some(node) = self.graph.get_mut(target) else {
            return;
        };
        let graph::Kind::Material(m) = node.kind else {
            return;
        };
        node.shader.get_or_insert_with(|| Arc::new(Tree::new(m)));
        self.selected = vec![target];
        self.ensure_nodes_panel();
        if self.has_panel(panels::Editor::Viewport) {
            self.camera.show_material_nodes();
        }
        self.material_editor = Some(Editor::new(target));
    }

    pub(crate) fn material_panel(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        pane: panels::Pane,
        standalone: bool,
    ) {
        let Some(mut editor) = self.material_editor.take() else {
            return;
        };
        let Some(node) = self.graph.get_mut(editor.target) else {
            return;
        };
        let (graph::Kind::Material(material), Some(original)) = (&mut node.kind, &node.shader)
        else {
            return;
        };
        // Keep the shared tree (and the renderer cache) intact on navigation.
        let mut tree = (**original).clone();
        let current = editor.current(&mut tree);
        let mut action = None;
        let mut preview_area = None;
        if pane.editor == panels::Editor::Nodes {
            let bar = Rect::from_min_size(
                area.min + vec2(0., header_height(Icon::Graph)),
                vec2(area.width(), 32.),
            );
            action = editor.toolbar(ui, bar, current, &node.name, standalone);
            let mut view = editor.views.remove(&pane.slot).unwrap_or_default();
            view.nodes.grid = self.editor.grid;
            view.nodes.maximized = self.maximized.is_some();
            let (head, canvas, fit) =
                view.nodes
                    .begin_canvas(ui, area, pane.slot, "Material nodes", bar.height());
            editor.canvas(ui, head, canvas, current, &mut view, (pane.slot, fit));
            self.editor.grid = view.nodes.grid;
            editor.views.insert(pane.slot, view);
        } else {
            let head = header(ui, area, Icon::Sliders, "Node Properties");
            let mut details = Rect::from_min_max(head.left_bottom(), area.max);
            if pane.slot == 0 && area.width() >= 282. && area.height() > 210. {
                if !standalone
                    && tool(
                        ui,
                        head.right_center() - vec2(22., 0.),
                        Icon::Eye,
                        "Preview the material on its input mesh",
                        editor.show_preview,
                    )
                    .clicked()
                {
                    editor.show_preview = !editor.show_preview;
                }
                if standalone || editor.show_preview {
                    let mut r = details;
                    r.set_height((details.height() * 0.4).min(260.));
                    details.set_top(r.bottom() + 1.);
                    preview_area = Some(r);
                }
            }
            ui.painter().rect_filled(details, 0, PANEL);
            let mut props = ui.new_child(
                UiBuilder::new()
                    .id_salt(("material inspector", editor.target, &editor.path))
                    .max_rect(details.shrink(10.)),
            );
            props.set_clip_rect(details.intersect(ui.clip_rect()));
            if editor.inspect(&mut props, current) {
                editor.remove_selected(current);
            }
        }
        if editor.enter.is_some() || editor.leave {
            editor.selected.clear();
            if editor.leave {
                if let Some(i) = editor.path.pop() {
                    editor.selected.push(i as NodeId);
                }
            } else if let Some(i) = editor.enter.take() {
                editor.path.push(i);
            }
            editor.leave = false;
            editor.enter = None;
            editor.reset_views();
            ui.ctx().request_repaint();
        }
        if tree != **original {
            tree.surface(material);
            node.shader = Some(Arc::new(tree));
            ui.ctx().request_repaint();
        }
        if let Some(area) = preview_area {
            let scene = self
                .graph
                .models
                .preview(|| self.graph.evaluate_node(editor.target));
            if editor
                .preview
                .show(ui, area, &scene, &self.graph, &mut self.camera)
            {
                self.show_primary_viewport();
                editor.close = true;
            }
        }
        if let Some(job) = action {
            let settings = if preview_area.is_some() {
                editor.preview.settings(&self.camera)
            } else {
                self.camera.material_settings()
            };
            self.run_material(editor.target, job, settings);
        }
        if !editor.close {
            self.material_editor = Some(editor);
        } else {
            ui.ctx().request_repaint();
        }
    }
}

impl Editor {
    pub(crate) fn new(target: NodeId) -> Self {
        Self {
            target,
            views: Default::default(),
            selected: vec![0],
            linking: None,
            path: vec![],
            enter: None,
            leave: false,
            expand: false,
            size: 1024,
            warning: None,
            close: false,
            pending: None,
            add_command: None,
            duplicate: None,
            delete: false,
            preview: Default::default(),
            show_preview: false,
        }
    }

    pub(crate) fn placing(&self) -> Option<u32> {
        self.pending.as_ref().map(|p| p.slot)
    }
    pub(crate) fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    pub(crate) fn split_view(&mut self, from: u32, slot: u32) {
        if let Some(view) = self.views.get(&from) {
            self.views.insert(
                slot,
                View {
                    nodes: view.nodes.copy_view(),
                    ..Default::default()
                },
            );
        }
    }

    pub(crate) fn retire_view(&mut self, slot: u32, promote: bool) {
        if let Some(view) = self.views.remove(&slot)
            && promote
        {
            self.views.insert(0, view);
        }
    }

    fn active(&self) -> Option<usize> {
        self.selected.last().map(|&id| id as usize)
    }

    fn reset_views(&mut self) {
        self.views.clear();
        self.linking = None;
        self.expand = false;
        self.warning = None;
        self.pending = None;
    }

    fn current<'a>(&mut self, tree: &'a mut Tree) -> &'a mut Tree {
        let mut current = tree;
        let mut valid = 0;
        for &i in &self.path {
            if current
                .nodes
                .get(i)
                .and_then(|n| n.group.as_ref())
                .is_none()
            {
                break;
            }
            current = current.nodes[i].group.as_mut().unwrap();
            valid += 1;
        }
        if valid < self.path.len() {
            self.path.truncate(valid);
            self.selected.clear();
            self.reset_views();
        }
        self.selected
            .retain(|&id| (id as usize) < current.nodes.len());
        self.linking = self.linking.filter(|p| p.socket(current).is_some());
        current
    }

    fn back(&mut self) {
        if self.path.is_empty() {
            self.close = true;
        } else {
            self.leave = true;
        }
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        tree: &mut Tree,
        name: &str,
        standalone: bool,
    ) -> Option<Job> {
        ui.painter().rect_filled(bar, 0, PANEL);
        let mut row = ui.new_child(
            UiBuilder::new()
                .id_salt("material path")
                .max_rect(bar.shrink2(vec2(7., 2.))),
        );
        let mut action = None;
        row.horizontal_centered(|ui| {
            let back = if self.path.is_empty() || bar.width() < 310. {
                "‹  Back"
            } else {
                "‹  Parent graph"
            };
            if ui
                .button(back)
                .on_hover_text("Return to the parent graph  (Esc)")
                .clicked()
            {
                self.back();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("Tools", |ui| {
                    ui.set_min_width(170.);
                    if ui
                        .button("Arrange vertically")
                        .on_hover_text("Stack each branch above its outputs")
                        .clicked()
                    {
                        tree.arrange(0);
                        self.views.clear();
                        ui.close();
                    }
                    ui.separator();
                    if !self.path.is_empty() {
                        ui.weak("Return to the material to save or bake");
                        return;
                    }
                    ui.label("Material library");
                    if ui.button("Save material…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("uv3D material", &["uvmat"])
                            .set_file_name("material.uvmat")
                            .save_file()
                        {
                            action = Some(Job::Export(path.with_extension("uvmat")));
                        }
                        ui.close();
                    }
                    if ui.button("Export mesh and material…").on_hover_text("Save the evaluated mesh and its editable shader in a separate uv3D project").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("uv3D project", &["uv"])
                            .set_file_name("material.uv")
                            .save_file()
                        {
                            action = Some(Job::ExportMesh(path.with_extension("uv")));
                        }
                        ui.close();
                    }
                    if ui
                        .button("Load material…")
                        .on_hover_text("Replace this graph from a material file or single-material project")
                        .clicked()
                    {
                        if let Some(path) = library::pick() {
                            match library::load(&path) {
                                Ok(imported) => {
                                    *tree = imported;
                                    self.selected.clear();
                                    self.reset_views();
                                    self.warning = None;
                                }
                                Err(e) => self.warning = Some(e),
                            }
                        }
                        ui.close();
                    }
                    ui.separator();
                    ui.label("Cycles bake");
                    ComboBox::from_id_salt("tile size")
                        .selected_text(format!("{} px per tile", self.size))
                        .show_ui(ui, |ui| {
                            for size in [256, 512, 1024, 2048, 4096] {
                                ui.selectable_value(&mut self.size, size, size.to_string());
                            }
                        });
                    if ui
                        .button("Bake saved material…")
                        .on_hover_text(
                            "Bake a saved graph onto this mesh without replacing its material",
                        )
                        .clicked()
                    {
                        if let Some(path) = library::pick() {
                            action = self.bake(Some(path));
                        }
                        ui.close();
                    }
                    if ui
                        .button("Bake surface…")
                        .on_hover_text("Bake all occupied UV tiles with Cycles in a new folder")
                        .clicked()
                    {
                        action = self.bake(None);
                        ui.close();
                    }
                });
                if standalone {
                    let inspect = ui.button("Inputs").on_hover_text("Node Properties");
                    Popup::from_toggle_button_response(&inspect)
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(300.);
                            ui.set_max_height(
                                (ui.ctx().content_rect().height() - 190.).clamp(150., 560.),
                            );
                            if self.inspect(ui, tree) {
                                self.remove_selected(tree);
                                ui.close();
                            }
                        });
                }
                if ui.available_width() > 52. {
                    let title = if self.path.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{name}  /  Group {}", self.path.len())
                    };
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
                        Icon::Material.draw(ui.painter(), r.center(), 16., PINK);
                        ui.add(Label::new(title).truncate());
                    });
                }
            });
        });
        action
    }

    fn bake(&self, library: Option<PathBuf>) -> Option<Job> {
        let folder = rfd::FileDialog::new()
            .set_title("Choose a parent folder for a new UDIM set")
            .pick_folder()?;
        Some(Job::Bake {
            folder,
            size: self.size,
            library,
        })
    }

    fn connect(&mut self, tree: &mut Tree, b: Port) {
        let Some(a) = self.linking.take() else {
            self.linking = Some(b);
            self.warning = None;
            return;
        };
        if a == b {
            return;
        }
        if a.output == b.output {
            self.linking = Some(b);
            return;
        }
        let (a, b) = if a.output { (a, b) } else { (b, a) };
        let wire = Link {
            from: a.node,
            to: b.node,
            output: a.socket(tree).unwrap().key.clone(),
            input: b.socket(tree).unwrap().key.clone(),
        };
        self.warning = tree.wire(wire).err().map(String::from);
    }

    fn remove_selected(&mut self, tree: &mut Tree) {
        self.selected.sort_unstable();
        for id in self.selected.drain(..).rev() {
            if self.path.is_empty() || id > 1 {
                tree.remove(id as usize);
            }
        }
        self.linking = None;
        self.expand = false;
        self.warning = None;
    }

    fn add(
        &mut self,
        tree: &mut Tree,
        entry: Entry,
        slot: u32,
        interactive: bool,
        grid: nodes::SnapGrid,
    ) {
        let id = entry.spec.id.as_str();
        let mut node = Shader::new(id, [0., 0.]);
        if let Some((_, mode)) = entry.preset {
            node.settings.insert("data_type".into(), json!(mode));
        }
        let mut additions = vec![node];
        if let Some(prefix) = id
            .strip_suffix("Input")
            .filter(|p| matches!(*p, "GeometryNodeRepeat" | "NodeClosure"))
        {
            additions.push(Shader::new(
                &format!("{prefix}Output"),
                [0., 2. * layout::ROW],
            ));
        }
        self.linking = None;
        self.expand = false;
        self.warning = None;
        if interactive {
            self.pending = Some(Placement {
                slot,
                nodes: additions,
                links: vec![],
                first_frame: true,
            });
        } else {
            let below = interfaces::output(id) || entry.spec.outputs.is_empty();
            let anchor = tree.spare_position(self.active(), below, additions.len() > 1);
            let start = tree.nodes.len();
            for mut n in additions {
                n.position = grid.snap(Vec2::from(n.position) + anchor);
                tree.nodes.push(n);
            }
            self.selected = vec![start as NodeId];
        }
    }

    // Duplicates may keep a parent frame in the same graph. Clipboard
    // fragments must only refer to frames within the selection.
    fn selection_fragment(&self, tree: &Tree, offset: Option<usize>) -> Option<Tree> {
        let mut ids: Vec<_> = self
            .selected
            .iter()
            .map(|&id| id as usize)
            .filter(|&i| self.path.is_empty() || i > 1)
            .collect();
        let last = *ids.last()?;
        let anchor = Vec2::from(tree.nodes[last].position);
        // Repeat and closure pairs depend on their original creation order.
        ids.sort_unstable();
        ids.dedup();
        let mapping: BTreeMap<_, _> = ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, offset.unwrap_or_default() + i))
            .collect();
        let nodes = ids
            .iter()
            .map(|&i| {
                let mut n = tree.nodes[i].clone();
                n.position = (Vec2::from(n.position) - anchor).into();
                n.frame = n
                    .frame
                    .and_then(|f| mapping.get(&f).copied().or_else(|| offset.map(|_| f)));
                n.active = false;
                n
            })
            .collect();
        let links = tree
            .links
            .iter()
            .filter_map(|l| {
                Some(Link {
                    from: *mapping.get(&l.from)?,
                    to: *mapping.get(&l.to)?,
                    ..l.clone()
                })
            })
            .collect();
        Some(Tree { nodes, links })
    }

    fn start_duplicate(&mut self, tree: &Tree, slot: u32) {
        if let Some(fragment) = self.selection_fragment(tree, Some(tree.nodes.len())) {
            self.place_fragment(fragment, slot);
        }
    }

    fn place_fragment(&mut self, fragment: Tree, slot: u32) {
        self.linking = None;
        self.pending = Some(Placement {
            slot,
            nodes: fragment.nodes,
            links: fragment.links,
            first_frame: true,
        });
    }

    fn clipboard(
        &mut self,
        ctx: &Context,
        tree: &Tree,
        slot: u32,
        copy: bool,
    ) -> Result<(), String> {
        const PREFIX: &str = "uv3d.shaders.v1\n";
        if copy {
            let fragment = self
                .selection_fragment(tree, None)
                .ok_or("Select shader nodes to copy.")?;
            return nodes::copy_nodes(ctx, PREFIX, &fragment);
        }
        let mut fragment: Tree = nodes::paste_nodes(ctx, PREFIX)?;
        fragment.validate()?;
        if fragment.nodes.is_empty() {
            return Err("No shaders to paste.".into());
        }
        let offset = tree.nodes.len();
        for n in &mut fragment.nodes {
            n.active = false;
            n.frame = n.frame.map(|id| id + offset);
        }
        for link in &mut fragment.links {
            link.from += offset;
            link.to += offset;
        }
        self.place_fragment(fragment, slot);
        Ok(())
    }
}
