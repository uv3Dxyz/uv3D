use super::{
    composite::{Image, check, display},
    passes::Pass,
    *,
};
use crate::{
    graph::Scene,
    renderer::{self, cycles},
    viewport::{MeshCache, Viewport},
};
use eframe::{egui, egui_wgpu::RenderState};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

#[derive(Clone)]
pub(super) struct Preview {
    pub size: [usize; 2],
    pub bytes: Arc<[u8]>,
}
impl Preview {
    pub fn from_image(image: &Image) -> Self {
        Self {
            size: [image.width() as usize, image.height() as usize],
            bytes: display(image).into_raw().into(),
        }
    }
}
#[derive(Default, Clone)]
pub(super) struct Progress {
    pub status: String,
    pub fraction: f32,
    pub preview: Option<Preview>,
}
#[derive(Default)]
pub(super) struct Control {
    pub stop: AtomicBool,
    pub progress: Mutex<Progress>,
}
pub(super) struct ResultFrame {
    pub label: String,
    pub layers: Vec<(String, Image, Preview)>,
    pub message: String,
}
pub(super) fn save(
    path: &Path,
    format: Format,
    image: &Image,
    preview: Option<&Preview>,
    stop: &AtomicBool,
) -> Result<(), String> {
    use image::{ExtendedColorType, ImageEncoder};
    check(stop)?;
    crate::files::write_binary(path, |w| {
        let pixels = || {
            preview
                .map_or_else(|| Preview::from_image(image), Clone::clone)
                .bytes
        };
        match format {
            Format::Png => image::codecs::png::PngEncoder::new(w).write_image(
                &pixels(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgba8,
            ),
            Format::Jpeg => {
                let mut rgb = Vec::with_capacity(image.len() / 4 * 3);
                for p in pixels().as_chunks::<4>().0 {
                    rgb.extend_from_slice(&p[..3]);
                }
                image::codecs::jpeg::JpegEncoder::new_with_quality(w, 95).encode(
                    &rgb,
                    image.width(),
                    image.height(),
                    ExtendedColorType::Rgb8,
                )
            }
            Format::Exr => image::codecs::openexr::OpenExrEncoder::new(w).write_image(
                bytemuck::cast_slice(image.as_raw()),
                image.width(),
                image.height(),
                ExtendedColorType::Rgba32F,
            ),
        }
        .map_err(|e| e.to_string())?;
        check(stop)
    })
}
pub(super) fn file_path(settings: &Settings, frame: i32) -> Result<PathBuf, String> {
    let prefix = &settings.prefix;
    if settings.folder.as_os_str().is_empty()
        || prefix.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
    {
        return Err("Choose an output folder and a valid filename prefix".into());
    }
    Ok(settings.folder.join(format!(
        "{prefix}{frame:04}.{}",
        settings.format.extension()
    )))
}

// A specific preview always evaluates exactly that branch. F12 follows the
// active Render to Composite, or to the last connected output when absent.
pub(super) fn target(graph: &Graph, root: NodeId) -> NodeId {
    if !matches!(graph.get(root).map(|n| &n.kind), Some(Kind::Render(_))) {
        return root;
    }
    let reachable = graph.downstream(root);
    let used: HashSet<_> = graph
        .nodes
        .iter()
        .flat_map(|n| n.inputs.iter().flatten().copied())
        .collect();
    graph
        .nodes
        .iter()
        .filter_map(|n| {
            let Kind::Compositor(c) = &n.kind else {
                return None;
            };
            if !reachable.contains(&n.id) || used.contains(&n.id) {
                return None;
            }
            Some((n.id, c.op.priority()))
        })
        .max_by_key(|v| v.1)
        .filter(|v| v.1 > 0)
        .map_or(root, |v| v.0)
}

fn order(g: &Graph, output: NodeId, files: &[(NodeId, Format)]) -> Result<Vec<NodeId>, String> {
    let mut stack = vec![(output, false)];
    stack.extend(
        files
            .iter()
            .filter(|(id, _)| *id != output)
            .map(|&(id, _)| (id, false)),
    );
    let mut active = HashSet::new();
    let mut done = HashSet::new();
    let mut result = Vec::new();
    while let Some((id, visited)) = stack.pop() {
        if done.contains(&id) {
            continue;
        }
        if visited {
            active.remove(&id);
            done.insert(id);
            result.push(id);
        } else {
            if !active.insert(id) {
                return Err("Cyclic image connection".into());
            }
            let n = g.get(id).ok_or("Missing image node")?;
            stack.push((id, true));
            if let Kind::Compositor(_) = n.kind {
                stack.extend(n.inputs.iter().rev().flatten().map(|&id| (id, false)));
            }
        }
    }
    Ok(result)
}

struct Worker<'a> {
    control: &'a Control,
    gpu: Option<RenderState>,
    ctx: egui::Context,
    frame: i32,
    index: usize,
    total: usize,
    warning: Option<String>,
}
impl Worker<'_> {
    fn report(&self, stage: &str, t: f32, preview: Option<Preview>) {
        let mut p = self.control.progress.lock().unwrap();
        p.status = format!(
            "Frame {}   ·   {} / {}   ·   {stage}",
            self.frame,
            self.index + 1,
            self.total
        );
        p.fraction = (self.index as f32 + t) / self.total as f32;
        if preview.is_some() {
            p.preview = preview;
        }
    }
    fn trace(&mut self, frame: cycles::Frame, alpha: bool) -> Result<Image, String> {
        let frame = Arc::new(frame);
        let out = cycles::Output::start_job(&frame, Some(alpha));
        loop {
            if self.control.stop.load(Ordering::Relaxed) {
                out.cancel.store(true, Ordering::Relaxed);
                return Err("Render cancelled".into());
            }
            {
                let mut p = out.progress.lock().unwrap();
                let samples = frame.settings.cycles_samples;
                self.report(
                    &format!("Cycles   ·   {} / {samples} samples", p.samples),
                    p.samples as f32 / samples as f32 * 0.85,
                    p.pixels.clone().map(|bytes| Preview {
                        bytes,
                        size: frame.size,
                    }),
                );
                if p.finished {
                    if p.pixels.is_none() {
                        return Err(p
                            .message
                            .take()
                            .unwrap_or_else(|| "Cycles returned no image".into()));
                    }
                    self.warning = p.message.take();
                    return p
                        .linear
                        .take()
                        .map(Arc::new)
                        .ok_or("Missing Cycles pixels".into());
                }
            }
            thread::sleep(Duration::from_millis(32));
        }
    }
    fn render(
        &mut self,
        g: &Graph,
        n: &Node,
        s: &Settings,
        requested: &HashSet<Pass>,
    ) -> Result<HashMap<Pass, Image>, String> {
        let stop = &self.control.stop;
        check(stop)?;
        let mut scene = Scene::default();
        let geometry = &n.inputs[2..];
        if geometry.iter().all(Option::is_none) {
            for node in g.nodes.iter().filter(|n| n.visible && n.mesh()) {
                check(stop)?;
                scene.parts.extend(g.evaluate_node(node.id).parts);
            }
        } else {
            for &id in geometry.iter().flatten() {
                check(stop)?;
                scene.parts.extend(g.evaluate_node(id).parts);
            }
        }
        let camera = match n.inputs[0].and_then(|id| g.get(id)).map(|n| &n.kind) {
            Some(Kind::Camera(camera)) => *camera,
            _ => s.camera,
        };
        let size = s.size();
        let rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
        let (vp, eye, lens) = Viewport::render_camera(camera, rect);
        let mut cache = MeshCache::default();
        let source = cache.update(&scene, None);
        check(stop)?;
        let wb = s.shading;
        let mut combined = if wb.engine == Engine::Cycles {
            let (mesh, data) = cache.cycles_mesh(&scene, source.clone(), g);
            let frame =
                cycles::Frame::new(&scene, mesh, data.uv, lens, wb, size.map(|v| v as usize), 0)
                    .with_time(data.time)
                    .with_fields(data.fields);
            self.trace(frame, s.transparent)?
        } else {
            self.report(
                if wb.engine == Engine::Eevee {
                    "EEVEE"
                } else {
                    "Workbench"
                },
                0.25,
                None,
            );
            if self.gpu.is_none() {
                self.gpu = Some(renderer::offscreen::setup()?);
            }
            let (mesh, nodes, warning) =
                cache.material(&self.ctx, &scene, source.clone(), wb, Some(g));
            self.warning = warning;
            check(stop)?;
            let output = self.ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    renderer::paint_live(
                        ui.painter(),
                        rect,
                        &scene,
                        mesh.clone(),
                        renderer::Display {
                            workbench: wb,
                            view_proj: vp,
                            eye,
                            grid: false,
                            xray: false,
                            wire: false,
                            selected: &[],
                            edit: None,
                            domain: None,
                        },
                        None,
                        renderer::Shading {
                            nodes: nodes.clone(),
                            transparent: s.transparent,
                            ..Default::default()
                        },
                    );
                },
            );
            let mut image =
                renderer::offscreen::readback(self.gpu.as_ref().unwrap(), &self.ctx, output, size)?;
            if s.transparent {
                for p in image.pixels_mut() {
                    let a = p[3];
                    if a != 0 && a != 255 {
                        for c in &mut p.0[..3] {
                            *c = (*c as f32 * 255. / a as f32).round() as u8;
                        }
                    }
                }
            }
            composite::linear(&image, stop)?
        };
        if s.denoise {
            self.report("Denoising", 0.86, None);
            combined =
                composite::apply(&Compositor::new(Op::Denoise), &[Some(combined)], size, stop)?;
        }
        let mut layers = HashMap::new();
        for &pass in requested {
            check(stop)?;
            layers.insert(
                pass,
                passes::extract(pass, &combined, &scene, &source, vp, stop)?,
            );
        }
        layers.insert(Pass::Combined, combined);
        Ok(layers)
    }

    fn evaluate(
        &mut self,
        g: &mut Graph,
        root: NodeId,
        order: &[NodeId],
        size: [u32; 2],
        files: &HashMap<NodeId, (PathBuf, Format)>,
    ) -> Result<Vec<(String, Image)>, String> {
        let mut images = HashMap::new();
        let mut layers = HashMap::new();
        let mut remaining = HashMap::<NodeId, usize>::new();
        let mut wanted = HashMap::<NodeId, HashSet<Pass>>::new();
        let mut boundaries = HashSet::new();
        let mut views = vec![];
        for &id in order {
            let n = g.get(id).unwrap();
            if let Kind::Compositor(c) = &n.kind {
                for from in n.inputs.iter().flatten() {
                    *remaining.entry(*from).or_default() += 1;
                    if !blender::bridged(g, id) {
                        boundaries.insert(*from);
                    }
                }
                if c.op.is_pass() {
                    let from = n.inputs[0].ok_or("Connect a Render node to Render Pass")?;
                    wanted.entry(from).or_default().insert(c.pass);
                }
            }
        }
        let timeline = g.timeline.active_id();
        for &id in order {
            check(&self.control.stop)?;
            let n = g.get(id).unwrap();
            let image = match &n.kind {
                Kind::Render(s) => {
                    let requested = wanted.remove(&id).unwrap_or_default();
                    let mut passes = if let Some(source) =
                        n.inputs[1].filter(|&source| Some(source) != timeline)
                    {
                        let mut local = g.clone();
                        g.models.share_processed_with(&mut local.models);
                        local.activate_timeline(Some(source));
                        local.refresh_parameters();
                        let node = local.get(id).unwrap();
                        let Kind::Render(settings) = &node.kind else {
                            unreachable!()
                        };
                        self.render(&local, node, settings, &requested)?
                    } else {
                        self.render(g, n, s, &requested)?
                    };
                    let image = passes.remove(&Pass::Combined).unwrap();
                    if id == root && Some(&id) != order.last() {
                        views.push(("Combined".into(), image.clone()));
                    }
                    for (pass, value) in passes {
                        layers.insert((id, pass), value);
                    }
                    image
                }
                Kind::Compositor(c) => {
                    self.report(c.op.name(), 0.9, None);
                    // Keep non-image sockets (matrices, bundles, strings, etc.)
                    // in the Blender graph until an image is actually requested.
                    if blender::bridged(g, id) {
                        if boundaries.contains(&id) || Some(&id) == order.last() {
                            let image = blender::evaluate(
                                g,
                                root,
                                id,
                                order,
                                &images,
                                size,
                                &self.control.stop,
                            )?;
                            images.insert(id, image);
                        }
                        continue;
                    }
                    let inputs: Vec<_> = n
                        .inputs
                        .iter()
                        .map(|i| i.and_then(|id| images.get(&id).cloned()))
                        .collect();
                    let result = if n.muted {
                        inputs
                            .first()
                            .cloned()
                            .flatten()
                            .ok_or("Muted node has no image")?
                    } else if c.op.is_pass() && c.pass != Pass::Combined {
                        layers
                            .get(&(n.inputs[0].unwrap(), c.pass))
                            .cloned()
                            .ok_or("Missing render pass")?
                    } else if c.op.is_pass() {
                        inputs[0].clone().ok_or("Missing render")?
                    } else if c.op.backend().is_some() {
                        inputs
                            .first()
                            .cloned()
                            .flatten()
                            .ok_or_else(|| format!("Connect an image to {}", c.op.name()))?
                    } else {
                        composite::apply(c, &inputs, size, &self.control.stop)?
                    };
                    if c.op.is_pass() && Some(&id) != order.last() && c.pass != Pass::Combined {
                        views.push((c.pass.name().into(), result.clone()));
                    }
                    if let Some((path, format)) = files.get(&id) {
                        save(path, *format, &result, None, &self.control.stop)?;
                    }
                    for from in n.inputs.iter().flatten() {
                        let count = remaining.get_mut(from).unwrap();
                        *count -= 1;
                        if *count == 0 {
                            images.remove(from);
                        }
                    }
                    result
                }
                _ => return Err("Expected an image node".into()),
            };
            if remaining.contains_key(&id) || Some(&id) == order.last() {
                images.insert(id, image);
            }
        }
        let id = *order.last().ok_or("No output")?;
        views.insert(
            0,
            (
                g.get(id).unwrap().kind.name().into(),
                images.remove(&id).unwrap(),
            ),
        );
        Ok(views)
    }
}

pub(super) fn run(
    mut g: Graph,
    root: NodeId,
    animation: bool,
    export: Option<(PathBuf, Format)>,
    control: &Control,
) -> Result<Option<ResultFrame>, String> {
    check(&control.stop)?;
    let output = target(&g, root);
    let mut files = vec![];
    if animation {
        let reachable = g.downstream(root);
        for n in &g.nodes {
            if let Kind::Compositor(c) = &n.kind
                && c.op.is_file()
                && c.sequence
                && !n.muted
                && reachable.contains(&n.id)
            {
                files.push((n.id, c.format));
            }
        }
    }
    let nodes = order(&g, output, &files)?;
    if let Some(node) = std::iter::once(&root)
        .chain(&nodes)
        .filter_map(|&id| g.get(id))
        .find(|n| matches!(n.kind, Kind::Render(_)))
        && let Some(source) = node.inputs[1]
    {
        g.activate_timeline(Some(source));
    }
    let s = std::iter::once(&root)
        .chain(&nodes)
        .find_map(|&id| match &g.get(id)?.kind {
            Kind::Render(s) => Some(s.as_ref().clone()),
            _ => None,
        })
        .unwrap_or_default();
    let (start, end) = if !animation {
        (g.timeline.frame, g.timeline.frame)
    } else if s.timeline_range {
        (g.timeline.start, g.timeline.end)
    } else {
        (s.start, s.end)
    };
    if end < start {
        return Err("End frame must be at least the start frame".into());
    }
    let frames = (start..=end).step_by(s.step as usize);
    let total = (end - start) as usize / s.step as usize + 1;
    let mut worker = Worker {
        control,
        gpu: None,
        ctx: egui::Context::default(),
        frame: start,
        index: 0,
        total,
        warning: None,
    };
    let mut last = None;
    let mut written = 0;
    for (index, frame) in frames.enumerate() {
        check(&control.stop)?;
        let mut branches = HashMap::new();
        let dest = if animation {
            let path = file_path(&s, frame)?;
            for &(id, format) in &files {
                let branch = s
                    .folder
                    .join(format!("node_{id}_{frame:04}.{}", format.extension()));
                if path
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&branch.to_string_lossy())
                {
                    return Err(
                        "File Output and Render have the same filename. Change the Render prefix."
                            .into(),
                    );
                }
                if !s.resume || !branch.exists() {
                    branches.insert(id, (branch, format));
                }
            }
            if s.resume && path.exists() {
                if branches.is_empty() {
                    continue;
                }
                None
            } else {
                Some((path, s.format))
            }
        } else {
            export.clone()
        };
        worker.index = index;
        worker.frame = frame;
        worker.report("Evaluating scene", 0., None);
        if animation {
            g.seek(frame);
        }
        g.refresh_parameters();
        drop(last.take());
        let views = worker.evaluate(&mut g, root, &nodes, s.size(), &branches)?;
        let mut layers = vec![];
        for (name, image) in views {
            check(&control.stop)?;
            let preview = Preview::from_image(&image);
            check(&control.stop)?;
            layers.push((name, image, preview));
        }
        let mut message = "Render complete".to_string();
        if let Some((path, format)) = dest {
            worker.report("Saving", 0.98, Some(layers[0].2.clone()));
            save(
                &path,
                format,
                &layers[0].1,
                Some(&layers[0].2),
                &control.stop,
            )?;
            message = format!("Saved {}", path.display());
        }
        if animation {
            written += 1;
            message = format!("Saved {written} frames to {}", s.folder.display());
        }
        if let Some(warning) = worker.warning.take() {
            message.push_str(&format!("  ·  {warning}"));
        }
        last = Some(ResultFrame {
            label: format!("{} · Frame {frame}", g.get(root).unwrap().name),
            layers,
            message,
        });
    }
    Ok(last)
}
