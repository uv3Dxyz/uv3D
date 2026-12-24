//! Explicit mesh commands use detached graph snapshots. The exclusive tool
//! screen keeps their source nodes stable while work runs off the UI thread.
mod bake;
mod exchange;
#[cfg(test)]
mod tests;
use crate::{
    graph::{Kind, MeshData, PaintField, Scene, Sculpt},
    modeling::{Process, surface_map},
    obj::ObjMesh,
    viewport::retopo::Retopo,
    *,
};
use std::{path::PathBuf, sync::Arc, thread::JoinHandle, time::Duration};

#[derive(Default)]
pub(crate) struct Tools {
    job: Option<(&'static str, JoinHandle<Result<Output, String>>)>,
    retopo: Option<Box<Retopo>>,
    notice: Option<(String, bool)>,
    bake: bake::Settings,
    baked: Option<(PathBuf, NodeId, bake::Settings)>,
    progress: Option<Arc<bake::Progress>>,
    distance: f32,
}

enum Output {
    Mesh(Box<ObjMesh>, Vec<[u8; 4]>, String),
    Projected(NodeId, NodeId, Sculpt, usize),
    View(Box<Retopo>),
    Message(String),
    Baked(String, PathBuf, NodeId, bake::Settings),
}

impl Tools {
    fn start(
        &mut self,
        label: &'static str,
        f: impl FnOnce() -> Result<Output, String> + Send + 'static,
    ) {
        self.baked = None;
        match std::thread::Builder::new().name(label.into()).spawn(f) {
            Ok(job) => self.job = Some((label, job)),
            Err(e) => self.notice = Some((e.to_string(), true)),
        }
    }
}

fn mesh(graph: &Graph, id: NodeId) -> Result<Scene, String> {
    let scene = graph.evaluate_node(id);
    if let Some(error) = graph.models.error(id, 0) {
        return Err(error.into());
    }
    if scene.parts.is_empty() {
        return Err("Select a mesh with geometry.".into());
    }
    Ok(scene)
}

fn levels(graph: &Graph, id: NodeId) -> (Option<NodeId>, Option<NodeId>) {
    let input = |id| graph.get(id)?.inputs.first().copied().flatten();
    let lower = input(id)
        .filter(|&i| matches!(graph.get(i).unwrap().kind, Kind::Subdivision(_)))
        .and_then(input)
        .filter(|&i| matches!(graph.get(i).unwrap().kind, Kind::Sculpt(_)));
    let higher = graph
        .nodes
        .iter()
        .find(|node| {
            matches!(node.kind, Kind::Sculpt(_))
                && input(node.id).is_some_and(|j| {
                    matches!(graph.get(j).unwrap().kind, Kind::Subdivision(_))
                        && input(j) == Some(id)
                })
        })
        .map(|n| n.id);
    (lower, higher)
}

fn subdivide(graph: &mut Graph, id: NodeId) -> Result<NodeId, &'static str> {
    let scene = graph
        .models
        .preview(|| {
            let scene = graph.evaluate_node(id);
            (!graph.models.preview_incomplete()).then_some(scene)
        })
        .ok_or("Wait for the current mesh preview to finish.")?;
    if scene.parts.is_empty() {
        return Err("Connect a mesh before adding a level.");
    }
    let mut vertices = 0;
    let mut faces = 0;
    for p in &scene.parts {
        let (v, t) = p.shape.counts();
        let (edges, polys, corners) = match &p.shape {
            geometry::Primitive::Obj(Some(o)) => (
                o.topology.edges.len(),
                o.topology.faces.len(),
                o.topology.faces.iter().map(|f| f.len()).sum::<usize>(),
            ),
            _ => (t as usize, t as usize / 2, t as usize * 2),
        };
        vertices += v as usize + edges + polys;
        faces += corners;
    }
    modeling::check_size(vertices, faces)?;
    let base = if matches!(graph.get(id).unwrap().kind, Kind::Sculpt(_)) {
        id
    } else {
        graph.add_branch(Kind::Sculpt(Default::default()), vec![Some(id)], 1, 0)
    };
    let sub = graph.add_branch(
        Kind::Subdivision(Default::default()),
        vec![Some(base)],
        1,
        0,
    );
    let next = graph.add_branch(Kind::Sculpt(Default::default()), vec![Some(sub)], 1, 0);
    let mut level = 0;
    let mut current = next;
    while let Some(prev) = levels(graph, current).0 {
        level += 1;
        current = prev;
    }
    graph.rename(next, &format!("Sculpt · Level {level}"));
    Ok(next)
}

impl Studio {
    pub(crate) fn run_material(
        &mut self,
        id: NodeId,
        job: material::Job,
        settings: renderer::Workbench,
    ) {
        let graph = self.mesh_snapshot();
        self.mesh_tools.start(job.label(), move || {
            let tree = graph
                .get(id)
                .and_then(|n| n.shader.as_ref())
                .ok_or("Missing material tree")?;
            let scene = match job {
                material::Job::Export(_) => Scene::default(),
                material::Job::ExportMesh(_) | material::Job::Bake { .. } => mesh(&graph, id)?,
            };
            Ok(match job.run(tree, scene, &graph, settings)? {
                material::ResultFile::Material(path) => {
                    Output::Message(format!("Saved uv3D material\n{}", path.display()))
                }
                material::ResultFile::Tiles {
                    first,
                    count,
                    size,
                    tile,
                } => {
                    let mut settings = bake::Settings::default();
                    settings.tile = tile;
                    settings.size = size;
                    settings.map = renderer::texture::Map::Color;
                    Output::Baked(
                        format!(
                            "Baked {count} surface tiles at {size} × {size}\n{}",
                            first.display()
                        ),
                        first,
                        id,
                        settings,
                    )
                }
            })
        });
    }

    fn mesh_snapshot(&self) -> Graph {
        let mut graph = self.graph.clone();
        self.graph.models.share_processed_with(&mut graph.models);
        graph
    }
    fn selected_meshes(&self) -> Vec<NodeId> {
        self.selected
            .iter()
            .copied()
            .filter(|&id| self.graph.get(id).is_some_and(|n| n.mesh()) && !self.graph.is_curve(id))
            .collect()
    }
    fn activate_level(&mut self, id: NodeId) {
        if let Some(&old) = self.selected.last()
            && let Some(n) = self.graph.get_mut(old)
        {
            n.visible = false;
        }
        self.graph.get_mut(id).unwrap().visible = true;
        self.selected = vec![id];
        self.objects
            .set_mode(&self.graph, id, viewport::Mode::Sculpt);
    }
    pub(crate) fn exchange_menu(&mut self, ui: &mut Ui) {
        ui.separator();
        if ui.button("Import PLY or GLB…").clicked() {
            ui.close();
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Polygon meshes", &["ply", "glb"])
                .pick_file()
            {
                self.mesh_tools
                    .start("Importing mesh", move || exchange::load(&path));
            }
        }
        let selected = self.selected_meshes().last().copied();
        for ext in ["ply", "glb"] {
            let name = ext.to_uppercase();
            if ui
                .add_enabled(
                    selected.is_some(),
                    Button::new(format!("Export selected {name}…")),
                )
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(&name, &[ext])
                    .set_file_name(format!("mesh.{ext}"))
                    .save_file()
                {
                    let graph = self.mesh_snapshot();
                    self.mesh_tools.start("Exporting mesh", move || {
                        let scene = mesh(&graph, selected.unwrap())?;
                        exchange::save(&path.with_extension(ext), &scene.parts, ext)?;
                        Ok(Output::Message(format!("{name} exported")))
                    });
                }
            }
        }
    }
    pub(crate) fn mesh_tools_menu(&mut self, ui: &mut Ui) {
        let selected = self.selected_meshes();
        let last = selected.last().copied();
        ui.menu_button("Mesh processing", |ui| {
            for process in Process::ALL {
                if ui
                    .add_enabled(
                        selected.len() >= process.inputs(),
                        Button::new(process.name()),
                    )
                    .clicked()
                {
                    let id = self
                        .graph
                        .add_from_selection(Kind::Process(process), &selected);
                    self.selected = vec![id];
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Clear evaluated meshes").on_hover_text("Release temporary results. Visible nodes rebuild on demand. Frozen geometry stays in the project.").clicked(){
                self.graph.models.clear();
                ui.close();
            }
        });
        ui.menu_button("Multiresolution sculpt", |ui| {
            let Some(id) = last else {
                ui.label("Select a mesh or Sculpt node.");
                return;
            };
            let (lower, higher) = levels(&self.graph, id);
            for (name, to) in [("Lower level", lower), ("Higher level", higher)] {
                if ui.add_enabled(to.is_some(), Button::new(name)).clicked() {
                    self.activate_level(to.unwrap());
                    ui.close();
                }
            }
            if ui
                .add_enabled(higher.is_none(), Button::new("Subdivide and sculpt"))
                .clicked()
            {
                match subdivide(&mut self.graph, id) {
                    Ok(next) => self.activate_level(next),
                    Err(msg) => self.mesh_tools.notice = Some((msg.into(), true)),
                }
                ui.close();
            }
            ui.small("Each level has its own sculpt layers. Edits flow from coarse to fine.");
        });
        if ui
            .add_enabled(last.is_some(), Button::new("Manual retopology…"))
            .clicked()
        {
            let graph = self.mesh_snapshot();
            self.mesh_tools
                .start("Indexing reference surface", move || {
                    Ok(Output::View(Box::new(Retopo::new(mesh(
                        &graph,
                        last.unwrap(),
                    )?)?)))
                });
            ui.close();
        }
        ui.menu_button("Reproject sculpt", |ui| {
            let &[source, target] = selected.as_slice() else {
                ui.label("Select the source, then the destination mesh.");
                return;
            };
            let src = self.graph.get(source).unwrap();
            ui.label(format!(
                "{} → {}",
                src.name,
                self.graph.get(target).unwrap().name
            ));
            ui.add(
                DragValue::new(&mut self.mesh_tools.distance)
                    .speed(0.001)
                    .range(0.0..=1e6)
                    .prefix("Max distance  "),
            );
            ui.small("Zero allows any distance.");
            let is_sculpt = matches!(src.kind, Kind::Sculpt(_));
            for (layers, label) in [
                (false, "Project surface detail"),
                (true, "Transfer layers, masks and paint"),
            ] {
                if ui
                    .add_enabled(!layers || is_sculpt, Button::new(label))
                    .clicked()
                {
                    let graph = self.mesh_snapshot();
                    let distance = self.mesh_tools.distance;
                    self.mesh_tools.start("Projecting sculpt detail", move || {
                        let node = graph.get(source).unwrap();
                        let (base, sculpt) = match &node.kind {
                            Kind::Sculpt(s) if layers => {
                                (node.inputs[0].ok_or("Connect a sculpt input.")?, Some(s))
                            }
                            _ => (source, None),
                        };
                        let (s, hits) = Sculpt::project(
                            &mesh(&graph, base)?,
                            sculpt,
                            &mesh(&graph, target)?,
                            distance,
                        )?;
                        Ok(Output::Projected(source, target, s, hits))
                    });
                    ui.close();
                }
            }
        });
        ui.menu_button("Bake texture", |ui| {
            if !(1..=2).contains(&selected.len()) {
                ui.label("Select a UV mesh, optionally preceded by a high-resolution source.");
                return;
            }
            let target = last.unwrap();
            let source = selected[0];
            ui.label(format!(
                "{} → {}",
                self.graph.get(source).unwrap().name,
                self.graph.get(target).unwrap().name
            ));
            if let Some(path) = self.mesh_tools.bake.ui(ui) {
                let settings = self.mesh_tools.bake;
                let graph = self.mesh_snapshot();
                let progress = Arc::new(bake::Progress::default());
                self.mesh_tools.progress = Some(progress.clone());
                self.mesh_tools.start("Baking texture", move || {
                    let low = mesh(&graph, target)?;
                    let high = if source == target {
                        None
                    } else {
                        Some(mesh(&graph, source)?)
                    };
                    settings
                        .write(&path, &low, high.as_ref(), &progress)
                        .map(|message| Output::Baked(message, path, target, settings))
                });
                ui.close();
            }
        });
    }

    fn finish_mesh(&mut self, out: Output) {
        match out {
            Output::Mesh(obj, colors, name) => {
                let data = MeshData {
                    geometry: Arc::new(*obj),
                    material: Default::default(),
                    ranges: Default::default(),
                };
                let mut id = self.graph.add(Kind::Mesh(Some(data)), None);
                self.graph.rename(id, &name);
                if !colors.is_empty() {
                    let key = self.graph.evaluate_node(id).parts[0].key.clone();
                    let mut sculpt = Sculpt::default();
                    sculpt.surface_mut(&key).colors = PaintField::from_values(&colors);
                    id = self.graph.add(Kind::Sculpt(sculpt), Some(id));
                    self.graph.rename(id, "Vertex colors");
                }
                self.selected = vec![id];
            }
            Output::Projected(src, dst, s, hits) => {
                let id = self.graph.add_from_selection(Kind::Sculpt(s), &[dst, src]);
                self.graph.rename(id, "Reprojected sculpt");
                self.activate_level(id);
                self.mesh_tools.notice = Some((format!("Projected {hits} vertices"), false));
            }
            Output::View(view) => self.mesh_tools.retopo = Some(view),
            Output::Baked(message, path, target, settings) => {
                self.mesh_tools.baked = Some((path, target, settings));
                self.mesh_tools.notice = Some((message, false));
            }
            Output::Message(msg) => self.mesh_tools.notice = Some((msg, false)),
        }
    }

    pub(crate) fn mesh_tools_ui(&mut self, ui: &mut Ui) -> bool {
        let ctx = &ui.ctx().clone();
        if let Some((label, worker)) = &self.mesh_tools.job {
            if !worker.is_finished() {
                Window::new(*label)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        if let Some(progress) = &self.mesh_tools.progress {
                            progress.show(ui, self.mesh_tools.bake.size);
                        } else {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Processing mesh…");
                            });
                        }
                    });
                ctx.request_repaint_after(Duration::from_millis(32));
                return true;
            }
            let (_, worker) = self.mesh_tools.job.take().unwrap();
            self.mesh_tools.progress = None;
            match worker
                .join()
                .unwrap_or_else(|_| Err("The mesh worker stopped unexpectedly.".into()))
            {
                Ok(out) => self.finish_mesh(out),
                Err(msg) if msg == "Bake cancelled." => {}
                Err(msg) => self.mesh_tools.notice = Some((msg, true)),
            }
        }
        if let Some(view) = &mut self.mesh_tools.retopo {
            let action = view.show(ui);
            if let Some(mesh) = action {
                self.mesh_tools.retopo = None;
                if let Some(obj) = mesh {
                    if let Some(id) = self.selected_meshes().last() {
                        self.graph.get_mut(*id).unwrap().visible = false;
                    }
                    self.finish_mesh(Output::Mesh(Box::new(obj), vec![], "Retopology".into()));
                }
                ctx.request_repaint();
            }
            return true;
        }
        if let Some((msg, error)) = &self.mesh_tools.notice {
            let mut open = true;
            let mut preview = false;
            Window::new(if *error {
                "Mesh operation failed"
            } else {
                "Mesh operation complete"
            })
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(360.);
                ui.label(msg.as_str());
                if !*error
                    && self.mesh_tools.baked.is_some()
                    && ui
                        .button("Preview on mesh")
                        .on_hover_text(
                            "Show the baked tiles on the destination in the primary viewport",
                        )
                        .clicked()
                {
                    preview = true;
                    ui.close();
                }
                if ui.button("OK").clicked() {
                    ui.close();
                }
            })
            .inspect(|r| {
                if r.response.should_close() {
                    open = false;
                }
            });
            if !open || preview {
                self.mesh_tools.notice = None;
                if let Some((path, target, settings)) = self.mesh_tools.baked.take()
                    && preview
                    && self.graph.get(target).is_some()
                {
                    self.material_editor = None;
                    self.show_primary_viewport();
                    self.selected = vec![target];
                    self.objects
                        .set_mode(&self.graph, target, viewport::Mode::Object);
                    self.objects.prepare_texture_preview();
                    self.camera
                        .preview_bake(path, target, settings.tile, settings.map);
                    ctx.request_repaint();
                }
            }
        }
        false
    }
}
