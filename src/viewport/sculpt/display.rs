use super::*;
use crate::{
    graph::Part,
    renderer::{Live, MatCap, Shading},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SculptDisplay {
    pub matcap: MatCap,
    pub flip: bool,
    pub show: bool,
    pub xray: bool,
    pub tint: [u8; 3],
    pub opacity: f32,
    pub deviation: bool,
    pub range: f32,
}
impl Default for SculptDisplay {
    fn default() -> Self {
        Self {
            matcap: MatCap::Material,
            flip: false,
            show: false,
            xray: false,
            tint: [77, 213, 225],
            opacity: 0.38,
            deviation: false,
            range: 0.05,
        }
    }
}
impl SculptDisplay {
    pub fn valid(self) -> bool {
        (0.0..=1.).contains(&self.opacity) && (0.000001..=1e9).contains(&self.range)
    }
    pub fn needs_reference(self) -> bool {
        self.show || self.deviation
    }
    pub fn shading(self, ready: bool) -> Shading {
        Shading {
            sculpt: true,
            matcap: self.matcap,
            flip: self.flip,
            deviation: if self.deviation && ready {
                self.range
            } else {
                0.
            },
            ..Default::default()
        }
    }
    pub fn panel(&mut self, ui: &mut Ui, connected: bool) {
        ui.strong("MatCap");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            for cap in MatCap::ALL {
                let map = cap.thumbnail(ui);
                let response = ui
                    .add(Button::image((map.id(), vec2(32., 32.))).selected(self.matcap == cap))
                    .on_hover_text(cap.name());
                if response.clicked() {
                    self.matcap = cap;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(self.matcap.name());
            if self.matcap != MatCap::Material {
                ui.checkbox(&mut self.flip, "Flip lighting");
            }
        });
        ui.separator();
        ui.strong("Reference mesh");
        if !connected {
            ui.weak("Connect a mesh to the second Sculpt input.");
        }
        ui.add_enabled_ui(connected, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.show, "Show reference");
                ui.add_enabled(self.show, Checkbox::new(&mut self.xray, "X-ray"));
                ui.color_edit_button_srgb(&mut self.tint);
            });
            if self.show {
                ui.add(Slider::new(&mut self.opacity, 0.0..=1.).text("Opacity"));
            }
            ui.checkbox(&mut self.deviation, "Surface deviation")
                .on_hover_text("Signed distance to the closest triangle in world units.");
            if self.deviation {
                ui.horizontal(|ui| {
                    ui.label("Full color at ±");
                    ui.add(
                        DragValue::new(&mut self.range)
                            .range(0.000001..=1e9)
                            .speed(0.001)
                            .max_decimals(6),
                    );
                });
                ui.weak("Blue is behind the reference, orange is in front.");
                ui.weak("Face winding defines the sign.");
            }
        });
    }
    pub fn menu(&mut self, ui: &Ui, center: Pos2, connected: bool) {
        if ui.clip_rect().right() - center.x < 15. {
            return;
        }
        let rect = Rect::from_center_size(center, vec2(30., 28.));
        let button = hit(ui, rect, "Sculpt shading").on_hover_text("MatCaps and reference overlay");
        let p = ui.painter();
        highlight(
            p,
            &button,
            self.matcap != MatCap::Material || self.needs_reference(),
        );
        let image = self.matcap.thumbnail(ui);
        p.image(
            image.id(),
            rect.shrink2(vec2(4., 3.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(318.);
                ui.spacing_mut().button_padding = vec2(4., 3.);
                self.panel(ui, connected);
            });
    }
    pub fn legend(&self, p: &Painter, body: Rect, ready: bool) {
        let area = Rect::from_min_size(body.right_bottom() - vec2(226., 65.), vec2(210., 48.));
        p.rect_filled(area, 6., BAR);
        if !ready {
            label(
                p,
                area.left_center() + vec2(12., 0.),
                "Measuring deviation…",
                13.,
                TEXT,
            );
            return;
        }
        let a = area.left_top() + vec2(10., 10.);
        let colors = [
            Color32::from_rgb(39, 107, 255),
            Color32::from_rgb(82, 230, 161),
            Color32::from_rgb(255, 71, 33),
        ];
        for i in 0..95 {
            let t = i as f32 / 47.;
            let j = usize::from(t >= 1.);
            p.rect_filled(
                Rect::from_min_size(a + vec2(i as f32 * 2., 0.), vec2(2.1, 8.)),
                0.,
                colors[j].lerp_to_gamma(colors[j + 1], t - j as f32),
            );
        }
        let extent = format!("{}", self.range);
        for (x, align, s) in [
            (0., Align2::LEFT_CENTER, format!("−{extent}")),
            (95., Align2::CENTER_CENTER, "0".to_owned()),
            (190., Align2::RIGHT_CENTER, format!("+{extent}")),
        ] {
            p.text(a + vec2(x, 21.), align, s, FontId::proportional(12.), TEXT);
        }
    }
}

impl SculptInputs {
    pub(in crate::viewport) fn overlay(
        &mut self,
        graph: &Graph,
        id: NodeId,
    ) -> Option<Arc<SculptReference>> {
        let source = graph.get(id)?.inputs[1]?;
        let parts = graph.models.preview(|| {
            let scene = graph.evaluate_node(source);
            (!graph.models.preview_incomplete() && !scene.parts.is_empty()).then_some(scene.parts)
        })?;
        if let Some(s) = &self.reference
            && s.matches(&parts)
            && s.indexed()
        {
            return s.validate_project().ok().map(|_| s.clone());
        }
        // Large sources are prepared by the same worker as Project.
        if parts.iter().map(|p| p.shape.counts().0 as u64).sum::<u64>() >= 100_000 {
            return None;
        }
        let surface = Arc::new(SculptReference::new(parts).ok()?);
        surface.validate_project().ok()?;
        self.reference = Some(surface.clone());
        Some(surface)
    }
}

#[derive(Default)]
pub(in crate::viewport) struct Heat {
    source: Option<Arc<SculptReference>>,
    job: Option<std::thread::JoinHandle<Vec<f32>>>,
    active: Arc<()>,
    changed: Vec<u32>,
    ready: bool,
    pending: Vec<u32>,
    patch: Option<Patch>,
}

struct Patch {
    ids: Vec<u32>,
    worker: std::thread::JoinHandle<Vec<f32>>,
}

fn distances(
    source: &SculptReference,
    points: &[Vec3],
    active: Option<&std::sync::Weak<()>>,
) -> Vec<f32> {
    let mut result = vec![0.; points.len()];
    batches(&mut result, 128, |first, out| {
        for (points, output) in points[first..].chunks(512).zip(out.chunks_mut(512)) {
            if active.is_some_and(|job| job.strong_count() == 0) {
                return;
            }
            for (p, d) in points.iter().zip(output) {
                *d = source.deviation(*p);
            }
        }
    });
    result
}
fn world(parts: &[Part], vertex: &crate::geometry::Vertex) -> Vec3 {
    parts[vertex.part as usize]
        .model
        .transform_point3(vertex.position.into())
}

// Sculpt mode has no editable vertex selection. Store the signed distance
// in that existing GPU lane and reserve the low bit for handle selection.
fn encode(d: f32) -> u32 {
    d.to_bits() & !1
}
impl Heat {
    pub fn ready(&self) -> bool {
        self.ready
    }
    pub fn record(&mut self, ids: &[u32]) {
        if self.job.is_some() {
            self.changed.extend_from_slice(ids);
        }
    }

    // Keep at most one measurement in flight. A newer drag can supersede
    // any number of intermediate requests without queuing copies of a mesh.
    pub fn preview(&mut self, parts: &[Part], mesh: &mut Mesh, frozen: &Mesh, ids: &[u32]) {
        if !self.ready {
            return;
        }
        if ids.len() < 512 && self.patch.is_none() && self.pending.is_empty() {
            self.update(parts, mesh, ids);
            return;
        }
        for &i in ids {
            let v = &mut mesh.vertices[i as usize];
            let base = &frozen.vertices[i as usize];
            if v.position == base.position {
                v.selected = base.selected;
            } else {
                self.pending.push(i);
            }
        }
    }

    pub fn tick(&mut self, parts: &[Part], frozen: &Mesh, live: &Live, ctx: &Context) {
        if let Some(patch) = &self.patch {
            if !patch.worker.is_finished() {
                ctx.request_repaint_after(std::time::Duration::from_millis(12));
                return;
            }
            let Patch { ids, worker } = self.patch.take().unwrap();
            if let Ok(distances) = worker.join() {
                let mut live = live.write().unwrap();
                for (&i, d) in ids.iter().zip(distances) {
                    let v = &mut live.mesh.vertices[i as usize];
                    // Drag Dot and Line can restore a vertex before the
                    // previous footprint's measurement arrives.
                    if v.position != frozen.vertices[i as usize].position {
                        v.selected = encode(d);
                    }
                }
                live.mark(&ids, &[]);
            } else {
                self.pending.extend(ids);
            }
        }
        if self.pending.is_empty() {
            return;
        }
        self.pending.sort_unstable();
        self.pending.dedup();
        let Some(source) = self.source.clone() else {
            return;
        };
        let ids = std::mem::take(&mut self.pending);
        let points: Vec<_> = {
            let state = live.read().unwrap();
            ids.iter()
                .map(|&i| world(parts, &state.mesh.vertices[i as usize]))
                .collect()
        };
        let active = Arc::downgrade(&self.active);
        let worker = std::thread::Builder::new()
            .name("Sculpt patch distances".into())
            .spawn(move || distances(&source, &points, Some(&active)));
        if let Ok(worker) = worker {
            self.patch = Some(Patch { ids, worker });
            ctx.request_repaint_after(std::time::Duration::from_millis(12));
        } else {
            let mut state = live.write().unwrap();
            self.update(parts, &mut state.mesh, &ids);
            state.mark(&ids, &[]);
        }
    }

    pub fn stop_preview(&mut self) -> Vec<u32> {
        if let Some(patch) = self.patch.take() {
            self.active = Arc::new(());
            self.pending.extend(patch.ids);
        }
        std::mem::take(&mut self.pending)
    }

    pub fn update(&self, parts: &[Part], mesh: &mut Mesh, ids: &[u32]) {
        if !self.ready {
            return;
        }
        let Some(source) = &self.source else {
            return;
        };
        let set = |v: &mut crate::geometry::Vertex| {
            v.selected = encode(source.deviation(world(parts, v)))
        };
        if ids.len() < 224 {
            for &i in ids {
                set(&mut mesh.vertices[i as usize]);
            }
        } else {
            let points: Vec<_> = ids
                .iter()
                .map(|&i| world(parts, &mesh.vertices[i as usize]))
                .collect();
            for (&i, d) in ids.iter().zip(distances(source, &points, None)) {
                mesh.vertices[i as usize].selected = encode(d);
            }
        }
    }
    pub fn sync(
        &mut self,
        source: Option<Arc<SculptReference>>,
        parts: &[Part],
        frozen: &mut Arc<Mesh>,
        live: &Live,
        ctx: &Context,
    ) {
        let Some(source) = source else {
            if self.source.is_some() {
                *self = Self::default();
            }
            return;
        };
        if self
            .source
            .as_ref()
            .is_none_or(|s| !Arc::ptr_eq(s, &source))
        {
            *self = Self {
                source: Some(source.clone()),
                ..Default::default()
            };
        }
        if self.ready {
            return;
        }
        let values = if let Some(job) = &self.job {
            if !job.is_finished() {
                return;
            }
            let Ok(result) = self.job.take().unwrap().join() else {
                return;
            };
            result
        } else {
            let points: Vec<_> = frozen.vertices.iter().map(|v| world(parts, v)).collect();
            if points.len() > 16384 {
                let ctx = ctx.clone();
                let active = Arc::downgrade(&self.active);
                self.job = std::thread::Builder::new()
                    .name("Reference deviation".into())
                    .spawn(move || {
                        let result = distances(&source, &points, Some(&active));
                        ctx.request_repaint();
                        result
                    })
                    .ok();
                return;
            }
            points.iter().map(|p| source.deviation(*p)).collect()
        };
        self.ready = true;
        let mesh = Arc::make_mut(frozen);
        for (v, d) in mesh.vertices.iter_mut().zip(values) {
            v.selected = encode(d);
        }
        self.changed.sort_unstable();
        self.changed.dedup();
        self.update(parts, mesh, &self.changed);
        self.changed.clear();
        let mut live = live.write().unwrap();
        for (a, b) in live.mesh.vertices.iter_mut().zip(&mesh.vertices) {
            a.selected = b.selected;
        }
        live.mark_all_vertices();
    }
}
