//! Session-only profiling, user cache budgets and disk cache management.
use crate::{Studio, files, modeling::disk, modifiers, project, renderer, ui::*};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MIB: u64 = 1024 * 1024;
fn mb(bytes: u64) -> f64 {
    bytes as f64 / MIB as f64
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    ram: u32,
    vram: u32,
    navigation: bool,
    triangles: u32,
    compute: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ram: 2048,
            vram: 1024,
            navigation: true,
            triangles: 250,
            compute: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct Performance {
    settings: Settings,
    ram: u64,
    vram: u64,
    gpu_runs: u64,
    evictions: u64,
    samples: VecDeque<f32>,
    panels: f32,
    paused: bool,
    purge: bool,
    message: String,
    job: Option<disk::Bake>,
    folder: Option<PathBuf>,
}

impl Performance {
    pub(crate) fn desktop() -> Self {
        let mut settings: Settings = project::settings_dir()
            .and_then(|d| std::fs::read(d.join("performance.json")).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        settings.ram = settings.ram.clamp(16, 65536);
        settings.vram = settings.vram.clamp(16, 32768);
        settings.triangles = settings.triangles.clamp(10, 2000);
        Self {
            settings,
            ..Default::default()
        }
    }

    pub(crate) fn inherit(&mut self, old: &Self) {
        self.settings = old.settings;
    }
    fn save(&self) -> Result<(), String> {
        let dir = project::settings_dir().ok_or("No settings directory available.")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        files::write_file(&dir.join("performance.json"), |w| {
            serde_json::to_writer(w, &self.settings)
        })
    }
    pub(crate) fn measure_views(&mut self, state: &eframe::egui_wgpu::RenderState) {
        let limit = if self.purge {
            0
        } else {
            self.settings.vram as u64 * MIB
        };
        let (used, n) = renderer::trim_views(state, limit);
        self.vram = used;
        self.evictions += n as u64;
    }

    pub(crate) fn bake_status(&self) -> Option<String> {
        self.job.as_ref().map(|job| {
            format!(
                "Caching geometry   ·   {} / {} frames   ·   View / Performance Profiler",
                job.done(),
                job.total
            )
        })
    }
    fn chart(&self, ui: &mut Ui) {
        let avg = self.samples.iter().sum::<f32>() / self.samples.len().max(1) as f32;
        let peak = self.samples.iter().fold(0f32, |a, &x| a.max(x));
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "CPU frame   {:.2} ms",
                self.samples.back().copied().unwrap_or_default()
            ));
            ui.weak(format!(
                "Panels  {:.2} ms     Mean  {avg:.2} ms     Peak  {peak:.2} ms",
                self.panels
            ));
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 5., CANVAS);
        let r = r.shrink(5.);
        let at = |ms: f32| r.bottom() - ms * r.height() / peak.max(20.);
        let line = at(1000. / 60.);
        p.hline(r.x_range(), line, Stroke::new(1., LINE));
        p.text(
            pos2(r.left(), (line - 2.).max(r.top() + 10.)),
            Align2::LEFT_BOTTOM,
            "16.7 ms",
            FontId::proportional(10.),
            MUTED,
        );
        let points: Vec<_> = self
            .samples
            .iter()
            .rev()
            .enumerate()
            .map(|(i, &ms)| pos2(r.right() - r.width() * i as f32 / 119., at(ms)))
            .collect();
        if points.len() > 1 {
            p.add(Shape::line(points, Stroke::new(1.7, MINT)));
        }
    }
}

impl Studio {
    fn attach_cache(graph: &crate::Graph, performance: &mut Performance, path: &Path) {
        performance.message = match disk::Attached::attach(graph, path) {
            Ok(cache) => {
                *graph.models.disk.borrow_mut() = Some(cache);
                performance.folder = Some(path.into());
                "Using disk cache".into()
            }
            Err(e) => format!("{} · {e}", path.display()),
        };
    }

    pub(crate) fn performance_begin(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let p = &mut self.performance;
        let s = p.settings;
        let gpu = frame.wgpu_render_state();
        let limit = s.vram as u64 * MIB;
        p.gpu_runs = modifiers::setup(gpu, s.compute, limit);
        if let Some(state) = gpu {
            p.measure_views(state);
        }
        let adaptive = &mut self.objects.adaptive;
        adaptive.target = if s.navigation {
            s.triangles as usize * 1000
        } else {
            0
        };
        adaptive.displayed = None;
        if p.purge {
            self.graph.models.clear();
            self.graph.trim_caches(0);
            self.objects.viewer_cache = None;
            adaptive.trim(0);
            self.editor.trim_previews(&mut 0);
            for e in self.extra_editors.values_mut() {
                e.trim_previews(&mut 0);
            }
            p.purge = false;
        }
        if let Some(job) = &mut p.job {
            ctx.request_repaint_after(Duration::from_millis(70));
            if let Some(result) = job.poll() {
                p.job = None;
                match result {
                    Ok(path) => Self::attach_cache(&self.graph, p, &path),
                    Err(message) => p.message = message,
                }
            }
        }
    }

    pub(crate) fn performance_end(&mut self, start: Instant, panels: f32) {
        let p = &mut self.performance;
        let limit = p.settings.ram as u64 * MIB;
        let mut remaining = limit - self.objects.adaptive.trim(limit);
        if let Some(cache) = &self.objects.viewer_cache {
            let size = cache.retained_bytes();
            if size > remaining {
                self.objects.viewer_cache = None;
            } else {
                remaining -= size;
            }
        }
        let (used, n) = self.graph.trim_caches(remaining);
        p.evictions += n as u64;
        remaining -= used;
        self.editor.trim_previews(&mut remaining);
        for e in self.extra_editors.values_mut() {
            e.trim_previews(&mut remaining);
        }
        p.ram = limit - remaining;
        if !p.paused {
            if p.samples.len() >= 120 {
                p.samples.pop_front();
            }
            p.samples.push_back(start.elapsed().as_secs_f32() * 1000.);
            p.panels = panels;
        }
    }

    pub(crate) fn profile_panel(&mut self, ui: &mut Ui, area: Rect, slot: u32) {
        ui.painter().rect_filled(area, 0, PANEL);
        let head = header(ui, area, Icon::Curves, "Performance Profiler");
        let body = Rect::from_min_max(head.left_bottom(), area.max);
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(("profiler", slot))
                .max_rect(body.shrink2(vec2(12., 6.))),
        );
        child.set_clip_rect(body);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut child, |ui| self.profiler_content(ui, slot));
    }
    fn profiler_content(&mut self, ui: &mut Ui, slot: u32) {
        if ui.available_width() >= 1050. {
            ui.columns(2, |cols| {
                self.profile_controls(&mut cols[0]);
                self.modifier_timings(&mut cols[1], slot);
            });
        } else {
            self.profile_controls(ui);
            ui.separator();
            self.modifier_timings(ui, slot);
        }
    }

    fn profile_controls(&mut self, ui: &mut Ui) {
        let p = &mut self.performance;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.paused, false, "Record");
            ui.selectable_value(&mut p.paused, true, "Pause history");
            if ui.button("Clear history").clicked() {
                p.samples.clear();
            }
            ui.weak("Last 120 UI frames · excludes GPU execution and display wait");
        });
        p.chart(ui);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                MINT,
                format!("RAM   {:.1} / {} MiB", mb(p.ram), p.settings.ram),
            );
            ui.colored_label(
                BLUE,
                format!("VRAM   {:.1} / {} MiB", mb(p.vram), p.settings.vram),
            );
            ui.label(format!("{} evictions", p.evictions));
            ui.weak(format!("Vulkan modifier runs   {}", p.gpu_runs));
        });
        if let Some((shown, full)) = self.objects.adaptive.displayed {
            ui.weak(format!("Navigation    {shown} / {full} triangles"));
        }
        ui.separator();
        let jobs = self.graph.models.jobs();
        if !jobs.is_empty() {
            ui.strong("Background previews");
        }
        for (id, kind, seconds, progress, paused) in jobs {
            ui.push_id(id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} · {kind}", self.graph.source_label(id)));
                    if paused {
                        ui.weak("Cancelled · showing input");
                    } else if progress == 0 {
                        ui.spinner();
                        ui.label(format!("{seconds:.1} s"));
                    } else {
                        ui.add(
                            ProgressBar::new(progress as f32 / 1000.)
                                .desired_width(140.)
                                .show_percentage(),
                        );
                    }
                    if ui
                        .button(if paused { "Resume" } else { "Cancel" })
                        .clicked()
                    {
                        self.graph.models.pause_job(id, !paused);
                        ui.ctx().request_repaint();
                    }
                });
            });
        }
        ui.collapsing("Cache limits and acceleration", |ui| {
            let s = &mut p.settings;
            ui.add(
                Slider::new(&mut s.ram, 16..=65536)
                    .logarithmic(true)
                    .text("RAM budget · MiB"),
            );
            ui.add(
                Slider::new(&mut s.vram, 16..=32768)
                    .logarithmic(true)
                    .text("VRAM budget · MiB"),
            );
            ui.weak(
                "Estimates retained geometry, attributes, previews and viewport buffers. \
                    Scene, jobs, undo history and drivers use additional memory.",
            );
            ui.checkbox(&mut s.compute, "Vulkan modifiers");
            let note = if modifiers::available() {
                "Dense Smooth Mesh and weighted transforms · CPU fallback"
            } else {
                "CPU modifiers"
            };
            ui.weak(note);
            ui.checkbox(&mut s.navigation, "Adaptive navigation geometry");
            if s.navigation {
                ui.add(
                    Slider::new(&mut s.triangles, 10..=2000)
                        .logarithmic(true)
                        .text("Target · thousand triangles"),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Clear caches").clicked() {
                    p.purge = true;
                }
                if ui.button("Save preferences").clicked() {
                    p.message = p.save().err().unwrap_or_else(|| "Preferences saved".into());
                }
            });
        });
        ui.collapsing("Geometry and animation on disk", |ui| {
            let active = self
                .selected
                .last()
                .copied()
                .filter(|&id| disk::eligible(&self.graph, id));
            if let Some(id) = active {
                ui.strong(self.graph.source_label(id));
            }
            if let Some(job) = &p.job {
                ui.add(
                    ProgressBar::new(job.done() as f32 / job.total as f32).text(format!(
                        "{} / {} frames",
                        job.done(),
                        job.total
                    )),
                );
                if ui.button("Cancel bake").clicked() {
                    job.cancel();
                }
            } else {
                if active.is_none() {
                    ui.weak("Select a connected Geometry Cache node with a live input to bake.");
                }
                let t = self.graph.timeline;
                ui.horizontal_wrapped(|ui| {
                    for (title, start, end) in [
                        ("Bake frame…", t.frame, t.frame),
                        ("Bake timeline…", t.start, t.end),
                    ] {
                        if ui
                            .add_enabled(active.is_some(), Button::new(title))
                            .clicked()
                            && let Some(parent) = rfd::FileDialog::new()
                                .set_title("Choose parent folder for a new cache")
                                .pick_folder()
                        {
                            match disk::Bake::start(
                                &self.graph,
                                active.unwrap(),
                                start,
                                end,
                                parent,
                            ) {
                                Ok(job) => {
                                    p.job = Some(job);
                                    p.message.clear();
                                }
                                Err(e) => p.message = e,
                            }
                        }
                    }
                });
            }
            if p.job.is_none()
                && ui.button("Attach disk cache…").clicked()
                && let Some(dir) = rfd::FileDialog::new()
                    .set_title("Select the folder containing index.json")
                    .pick_folder()
            {
                Self::attach_cache(&self.graph, p, &dir);
            }
            let mut disk = self.graph.models.disk.borrow_mut();
            if let Some(cache) = disk.as_ref() {
                ui.label(cache.label());
                if let Some(path) = &p.folder {
                    ui.weak(path.display().to_string());
                }
                if ui.button("Resume live evaluation").clicked() {
                    *disk = None;
                }
            }
        });
        if !self.performance.message.is_empty() {
            ui.label(&self.performance.message);
        }
    }

    fn modifier_timings(&mut self, ui: &mut Ui, slot: u32) {
        ui.strong("Modifier evaluation");
        let rows = self.graph.models.profile();
        if rows.is_empty() {
            ui.weak("Evaluate a geometry modifier to measure its work.");
        } else {
            ui.weak(
                "Last and peak CPU time per evaluation, including cache lookups. \
                    Worker time is shown under background previews.",
            );
            Grid::new(("modifier times", slot))
                .striped(true)
                .show(ui, |ui| {
                    for label in ["Node", "Last", "Peak", "Calls", "Buffer estimate"] {
                        ui.strong(label);
                    }
                    ui.end_row();
                    for (id, bytes, last, peak, calls) in rows {
                        let Some(n) = self.graph.get(id) else {
                            continue;
                        };
                        if ui.link(&n.name).clicked() {
                            self.selected = vec![id];
                            self.editor.reveal(id);
                        }
                        ui.monospace(format!("{:.3} ms", last / 1000.));
                        ui.monospace(format!("{:.3} ms", peak / 1000.));
                        ui.label(calls.to_string());
                        ui.label(format!("{:.2} MiB", mb(bytes)));
                        ui.end_row();
                    }
                });
        }
    }
}
