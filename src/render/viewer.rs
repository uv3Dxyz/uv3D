use super::{
    job::{Control, Preview, ResultFrame},
    *,
};
use crate::{
    Editor, Studio,
    ui::{self, Icon},
};
use eframe::egui::*;
use std::{
    sync::{Arc, atomic::Ordering},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

struct Running {
    control: Arc<Control>,
    handle: JoinHandle<Result<Option<ResultFrame>, String>>,
    start: Instant,
    snapshot: Graph,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
    }
}
#[derive(Default)]
struct Texture(Option<(Arc<[u8]>, TextureHandle)>);
impl Texture {
    fn get(&mut self, ctx: &Context, preview: &Preview) -> TextureId {
        if self
            .0
            .as_ref()
            .is_none_or(|(bytes, _)| !Arc::ptr_eq(bytes, &preview.bytes))
        {
            let image = ColorImage::from_rgba_unmultiplied(preview.size, &preview.bytes);
            self.0 = Some((
                preview.bytes.clone(),
                ctx.load_texture("Render", image, TextureOptions::LINEAR),
            ));
        }
        self.0.as_ref().unwrap().1.id()
    }
}
#[derive(Default)]
pub(crate) struct Session {
    running: Option<Running>,
    history: Vec<(ResultFrame, Graph)>,
    selected: usize,
    layer: usize,
    format: Format,
    compare: bool,
    split: f32,
    pan: Vec2,
    zoom: Option<f32>,
    textures: [Texture; 2],
    message: String,
    saving: Option<JoinHandle<Result<String, String>>>,
}
impl Session {
    pub(crate) fn busy(&self) -> bool {
        self.running.is_some()
    }
    fn cancel(&self) {
        if let Some(r) = &self.running {
            r.control.stop.store(true, Ordering::Relaxed);
        }
    }
    pub(crate) fn status(&self) -> Option<String> {
        let r = self.running.as_ref()?;
        let status = if r.control.stop.load(Ordering::Relaxed) {
            "Cancelling…".into()
        } else {
            r.control.progress.lock().unwrap().status.clone()
        };
        Some(format!(
            "{status}   ·   {:.1} s   ·   Esc to cancel",
            r.start.elapsed().as_secs_f32()
        ))
    }
    fn start(
        &mut self,
        graph: &Graph,
        root: NodeId,
        animation: bool,
        export: Option<(PathBuf, Format)>,
    ) {
        let control = Arc::new(Control::default());
        control.progress.lock().unwrap().status = "Preparing render…".into();
        let mut g = graph.clone();
        graph.models.share_processed_with(&mut g.models);
        let worker = control.clone();
        let handle = thread::Builder::new()
            .name("Render".into())
            .stack_size(8 << 20)
            .spawn(move || job::run(g, root, animation, export, &worker));
        match handle {
            Ok(handle) => {
                self.running = Some(Running {
                    control,
                    handle,
                    start: Instant::now(),
                    snapshot: graph.clone(),
                });
                self.compare = false;
                self.message.clear();
                self.textures = Default::default();
            }
            Err(e) => self.message = e.to_string(),
        }
    }
    pub(crate) fn poll(&mut self, ctx: &Context) {
        if self.saving.as_ref().is_some_and(|h| h.is_finished()) {
            self.message = self
                .saving
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Image save failed".into()))
                .unwrap_or_else(|e| e);
        }
        if self
            .running
            .as_ref()
            .is_some_and(|r| r.handle.is_finished())
        {
            let r = self.running.take().unwrap();
            let elapsed = r.start.elapsed().as_secs_f32();
            match r
                .handle
                .join()
                .unwrap_or_else(|_| Err("Render worker failed".into()))
            {
                Ok(Some(frame)) => {
                    self.message = format!("{}   ·   {elapsed:.2} s", frame.message);
                    self.history.insert(0, (frame, r.snapshot));
                    let mut bytes = 0;
                    let mut keep = 0;
                    for (result, _) in self.history.iter().take(6) {
                        bytes += result
                            .layers
                            .iter()
                            .map(|(_, _, p)| p.bytes.len() * 5)
                            .sum::<usize>();
                        if keep > 0 && bytes > 512 << 20 {
                            break;
                        }
                        keep += 1;
                    }
                    self.history.truncate(keep);
                    self.selected = 0;
                    self.layer = 0;
                }
                Ok(None) => self.message = "All output frames already exist".into(),
                Err(error) => self.message = error,
            }
            self.textures = Default::default();
        }
        ctx.data_mut(|d| d.insert_temp(Id::unique("render active"), self.busy()));
        if self.busy() || self.saving.is_some() {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
    }
    pub(crate) fn show(&mut self, ui: &mut Ui, rect: Rect, _slot: u32, graph: &Graph) {
        ui.painter().rect_filled(rect, 0, ui::CANVAS);
        let head = ui::header(ui, rect, Icon::Camera, "Render Viewer");
        let body = Rect::from_min_max(head.left_bottom() + vec2(8., 4.), rect.max - vec2(8., 4.));
        let mut bar = ui.new_child(UiBuilder::new().max_rect(body));
        let progress = self
            .running
            .as_ref()
            .map(|r| r.control.progress.lock().unwrap().clone());
        let busy = self.busy();
        bar.horizontal_wrapped(|ui| {
            if busy {
                if ui.button("Cancel").clicked() {
                    self.cancel();
                }
            } else if ui.button("Render").clicked() {
                request(ui.ctx(), Request::Still(None));
            }
            if ui.button("Fit").clicked() {
                self.zoom = None;
                self.pan = Vec2::ZERO;
            }
            if ui.button("1:1").clicked() {
                self.zoom = Some(1. / ui.ctx().pixels_per_point());
                self.pan = Vec2::ZERO;
            }
            if busy || self.history.is_empty() {
                return;
            }
            ComboBox::from_id_salt("recent renders")
                .width(150.)
                .selected_text(&self.history[self.selected].0.label)
                .show_ui(ui, |ui| {
                    for (i, (frame, _)) in self.history.iter().enumerate() {
                        if ui
                            .selectable_value(
                                &mut self.selected,
                                i,
                                format!("{}   {}", i + 1, frame.label),
                            )
                            .changed()
                        {
                            self.layer = 0;
                        }
                    }
                });
            let layers = &self.history[self.selected].0.layers;
            if layers.len() > 1 {
                ComboBox::from_id_salt("pass")
                    .width(92.)
                    .selected_text(&layers[self.layer].0)
                    .show_ui(ui, |ui| {
                        for (i, (label, ..)) in layers.iter().enumerate() {
                            ui.selectable_value(&mut self.layer, i, label);
                        }
                    });
            }
            settings::format_picker(ui, &mut self.format);
            if ui
                .add_enabled(self.saving.is_none(), Button::new("Save As…"))
                .clicked()
                && let Some(path) = settings::destination(self.format)
            {
                let image = layers[self.layer].1.clone();
                let preview = layers[self.layer].2.clone();
                let format = self.format;
                self.message = "Saving…".into();
                self.saving = Some(thread::spawn(move || {
                    job::save(&path, format, &image, Some(&preview), &false.into())?;
                    Ok(format!("Saved {}", path.display()))
                }));
            }
            if self.history.len() > 1 {
                if ui.toggle_value(&mut self.compare, "Compare").changed() {
                    self.split = 0.5;
                }
                if self.compare {
                    ui.add(Slider::new(&mut self.split, 0.0..=1.).show_value(false))
                        .on_hover_text("Wipe against the previous render");
                }
            }
        });
        if let Some(p) = &progress {
            bar.add(ProgressBar::new(p.fraction).text(self.status().unwrap_or_default()));
        } else {
            let stale = self
                .history
                .get(self.selected)
                .is_some_and(|(_, g)| g.timeline.frame != graph.timeline.frame || g != graph);
            let text = if stale {
                format!("Scene changed   ·   {}", self.message)
            } else {
                self.message.clone()
            };
            bar.add(Label::new(text).truncate());
        }
        let canvas = Rect::from_min_max(
            pos2(body.left(), bar.next_widget_position().y + 3.),
            body.max,
        );
        if !canvas.is_positive() {
            return;
        }
        let painter = ui.painter().with_clip_rect(canvas);
        let selected = self
            .history
            .get(self.selected)
            .map(|(f, _)| &f.layers[self.layer].2);
        let Some(preview) = progress
            .as_ref()
            .and_then(|p| p.preview.as_ref())
            .or(selected)
        else {
            painter.text(
                canvas.center(),
                Align2::CENTER_CENTER,
                if busy {
                    "Preparing image…"
                } else {
                    "F12   Render Image       Ctrl+F12   Render Animation"
                },
                FontId::proportional(15.),
                ui::MUTED,
            );
            return;
        };
        let response = ui.interact(canvas, ui.scope_id().with("render canvas"), Sense::drag());
        let size = vec2(preview.size[0] as f32, preview.size[1] as f32);
        let mut scale = self
            .zoom
            .unwrap_or_else(|| (canvas.size() / size).min_elem());
        self.pan += response.drag_delta();
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.
                && let Some(cursor) = response.hover_pos()
            {
                let next = (scale * (scroll * 0.004).exp()).clamp(0.005, 64.);
                self.pan += (cursor - canvas.center() - self.pan) * (1. - next / scale);
                self.zoom = Some(next);
                scale = next;
            }
        }
        let dest = Rect::from_center_size(canvas.center() + self.pan, size * scale);
        let clip = dest.intersect(canvas);
        if clip.is_positive() {
            let p = painter.with_clip_rect(clip);
            p.rect_filled(clip, 0, ui::FIELD);
            for y in 0..(clip.height() / 12.).ceil() as i32 {
                for x in ((y % 2)..(clip.width() / 12.).ceil() as i32).step_by(2) {
                    p.rect_filled(
                        Rect::from_min_size(
                            clip.min + vec2(x as f32, y as f32) * 12.,
                            Vec2::splat(12.),
                        ),
                        0,
                        ui::LINE,
                    );
                }
            }
        }
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        painter.image(
            self.textures[0].get(ui.ctx(), preview),
            dest,
            uv,
            Color32::WHITE,
        );
        if self.compare && !busy && self.history.len() > 1 {
            let index = (self.selected + 1) % self.history.len();
            let other = &self.history[index].0.layers[0].2;
            let x = dest.left() + self.split * dest.width();
            let mut left = dest;
            left.max.x = x;
            painter.with_clip_rect(left.intersect(canvas)).image(
                self.textures[1].get(ui.ctx(), other),
                dest,
                uv,
                Color32::WHITE,
            );
            painter.vline(x, dest.y_range(), Stroke::new(1.5, Color32::WHITE));
        }
        let text = format!(
            "{} × {}     {:.0}%",
            preview.size[0],
            preview.size[1],
            scale * ui.ctx().pixels_per_point() * 100.
        );
        painter.text(
            canvas.left_bottom() + vec2(5., -4.),
            Align2::LEFT_BOTTOM,
            text,
            FontId::monospace(12.),
            Color32::WHITE,
        );
    }
}

impl Studio {
    pub(crate) fn render_requests(&mut self, ctx: &Context) {
        let Some(cmd) = ctx
            .data_mut(|d| d.remove_temp::<Option<Request>>(Id::unique("render command")))
            .flatten()
        else {
            return;
        };
        let (choice, animation, export) = match cmd {
            Request::Toggle => {
                self.toggle_animation_panel(Editor::RenderViewer);
                return;
            }
            Request::Cancel => {
                self.renders.cancel();
                return;
            }
            Request::Still(id) => (id, false, None),
            Request::Animation(id) => (id, true, None),
            Request::Export(id, format) => {
                let Some(path) = settings::destination(format) else {
                    return;
                };
                (Some(id), false, Some((path, format)))
            }
        };
        if self.renders.busy() {
            return;
        }
        let root = choice
            .or_else(|| self.graph.active_render())
            .unwrap_or_else(|| {
                let settings = Settings {
                    camera: self.camera.capture_camera(&self.graph),
                    ..Default::default()
                };
                self.graph
                    .add(Kind::Render(Box::new(settings)), self.camera.camera_node)
            });
        if animation
            && let Some(Node {
                kind: Kind::Render(settings),
                ..
            }) = self.graph.get_mut(root)
            && !settings.folder.is_dir()
        {
            let Some(folder) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            settings.folder = folder;
        }
        if !self.has_panel(Editor::RenderViewer) {
            self.toggle_animation_panel(Editor::RenderViewer);
        }
        self.renders.start(&self.graph, root, animation, export);
        ctx.request_repaint();
    }
}
