//! A viewport owns its render. Camera snapshots for undo or a new panel
//! intentionally start without a worker, GPU texture or pending export.
use super::*;
use crate::{
    geometry::Mesh,
    renderer::cycles::{Camera, Frame, Output},
    renderer::workbench::CyclesDevice,
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Preview(Option<Box<Job>>);

impl Clone for Preview {
    fn clone(&self) -> Self {
        Self::default()
    }
}
impl PartialEq for Preview {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

struct Job {
    frame: Arc<Frame>,
    changed: Instant,
    output: Option<Arc<Output>>,
    image: Option<(Arc<[u8]>, TextureHandle)>,
    saved: Option<String>,
}
impl Drop for Job {
    fn drop(&mut self) {
        if let Some(render) = &self.output {
            render.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Preview {
    pub(super) fn controls(&mut self, ui: &mut Ui, settings: renderer::Workbench) {
        let Some(job) = self.0.as_mut().filter(|j| j.frame.settings == settings) else {
            return;
        };
        let [w, h] = job.frame.size;
        ui.horizontal(|ui| {
            ui.label(format!("{w} × {h}"));
            if ui.button("Restart").clicked() {
                self.0 = None;
            }
        });
        let Some(job) = &mut self.0 else {
            return;
        };
        if let Some(reason) = job.output.as_ref().and_then(|out| {
            out.progress
                .lock()
                .unwrap()
                .active
                .as_ref()?
                .fallback
                .clone()
        }) {
            ui.weak("Auto switched devices. Hover for details.")
                .on_hover_text(reason);
        }
        let Some((pixels, _)) = &job.image else {
            return;
        };
        if ui
            .button("Save PNG…")
            .on_hover_text("Save the current samples without viewport overlays")
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("PNG", &["png"])
                .set_file_name("Cycles.png")
                .save_file()
        {
            use image::ImageEncoder;
            job.saved = Some(
                match crate::files::write_binary(&path, |wtr| {
                    image::codecs::png::PngEncoder::new(wtr).write_image(
                        pixels,
                        w as u32,
                        h as u32,
                        image::ExtendedColorType::Rgba8,
                    )
                }) {
                    Ok(()) => format!("Saved {}", path.display()),
                    Err(e) => e,
                },
            );
        }
        if let Some(text) = &job.saved {
            ui.label(text);
        }
    }
}

impl Viewport {
    pub(super) fn cycles_camera(&self) -> Camera {
        let (r, u, b) = self.axes();
        let eye = if self.orthographic() {
            self.ortho_origin() + b * (4. * self.view_distance()).max(500.)
        } else {
            self.eye()
        };
        Camera {
            matrix: [
                r.x, u.x, -b.x, eye.x, r.y, u.y, -b.y, eye.y, r.z, u.z, -b.z, eye.z,
            ],
            height: if self.orthographic() {
                self.ortho_height()
            } else {
                self.fov()
            },
            ortho: self.orthographic(),
        }
    }

    // Fall through to the interactive mesh until the first complete sample.
    pub(super) fn draw_cycles(
        &mut self,
        p: &Painter,
        rect: Rect,
        scene: &Scene,
        mesh: Arc<Mesh>,
        data: crate::material::native::CyclesChannels,
    ) -> (bool, String) {
        let ctx = p.ctx();
        let scale = (ctx.pixels_per_point() * self.workbench.cycles_scale as f32 / 100.)
            .min((4_194_304. / rect.area()).sqrt())
            .min(8192. / rect.width().max(rect.height()));
        let size = [rect.width(), rect.height()].map(|v| (v * scale).round().max(1.) as usize);
        let frame = Frame::new(
            scene,
            mesh,
            data.uv,
            self.cycles_camera(),
            self.workbench,
            size,
            crate::material::native::revision(ctx),
        )
        .with_time(data.time)
        .with_fields(data.fields);
        if self.cycles.0.as_ref().is_none_or(|job| *job.frame != frame) {
            self.cycles.0 = Some(Box::new(Job {
                frame: Arc::new(frame),
                changed: Instant::now(),
                output: None,
                image: None,
                saved: None,
            }));
        }
        let job = self.cycles.0.as_mut().unwrap();
        let device = self.workbench.cycles_device.label();
        let mut status = format!("Cycles · {device}");
        if let Some(delay) = Duration::from_millis(130).checked_sub(job.changed.elapsed()) {
            ctx.request_repaint_after(delay);
            return (false, format!("{status} · Navigation preview"));
        }
        let out = job.output.get_or_insert_with(|| Output::start(&job.frame));
        let (pixels, samples, finished, message, animated) = {
            let progress = out.progress.lock().unwrap();
            if self.workbench.cycles_device == CyclesDevice::Auto
                && let Some(active) = &progress.active
            {
                status.push_str(" (");
                status.push_str(active.mode.label());
                status.push(')');
                if !active.name.is_empty() && active.mode != CyclesDevice::Cpu {
                    status.push_str(" · ");
                    status.push_str(&active.name);
                }
                if active.fallback.is_some() {
                    status.push_str(" · Fallback");
                    if progress.pixels.is_none() {
                        job.image = None;
                    }
                }
            }
            (
                progress.pixels.clone(),
                progress.samples,
                progress.finished,
                progress.message.clone(),
                progress.animated,
            )
        };
        if animated {
            status.push_str(&format!(" · Frame {}", data.time.frame));
        }
        if !finished {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if let Some(bytes) = pixels
            && job
                .image
                .as_ref()
                .is_none_or(|(last, _)| !Arc::ptr_eq(last, &bytes))
        {
            let image = ColorImage::from_rgba_unmultiplied(size, &bytes);
            let texture = ctx.load_texture("Cycles", image, TextureOptions::LINEAR);
            job.image = Some((bytes, texture));
        }
        if let Some((_, texture)) = &job.image {
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            status.push_str(&format!(
                " · {samples} / {} samples",
                self.workbench.cycles_samples
            ));
        } else if !finished {
            status.push_str(" · Preparing scene");
            let seconds = job.changed.elapsed().as_secs();
            if seconds >= 2 {
                status.push_str(&format!(" · {seconds} s"));
            }
        }
        if let Some(msg) = message.or(data.warning) {
            status.push_str(&format!(" · {msg}"));
        }
        (job.image.is_some(), status)
    }
}

pub(super) fn status(p: &Painter, rect: Rect, message: String) {
    let galley = p.layout(
        message,
        FontId::proportional(12.),
        Color32::WHITE,
        (rect.width() - 24.).max(40.),
    );
    let pos = rect.center_bottom() - vec2(galley.size().x / 2., galley.size().y + 10.);
    p.rect_filled(
        Rect::from_min_size(pos, galley.size()).expand2(vec2(7., 4.)),
        4.,
        Color32::from_black_alpha(185),
    );
    p.galley(pos, galley, Color32::WHITE);
}
