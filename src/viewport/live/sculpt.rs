//! Real wgpu uploads and presentation, with repeatable pointer input.
use super::*;
use crate::{Studio, graph::NodeId, viewport::Brush};
use egui::{Event, PointerButton, Pos2, vec2};

struct SculptCheck {
    studio: Studio,
    id: NodeId,
    step: usize,
    tool: usize,
    center: Pos2,
    frames: Vec<Instant>,
    started: Instant,
    finished: Arc<OnceLock<()>>,
}

const PRESS: usize = 6;
const RELEASE: usize = PRESS + 34;

impl eframe::App for SculptCheck {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        input.events.clear();
        let delta = self.step.saturating_sub(PRESS).min(RELEASE - PRESS - 1);
        let pos = self.center + vec2(4. * delta as f32 - 66., 0.);
        input.events.push(Event::PointerMoved(pos));
        if self.step == PRESS || self.step == RELEASE {
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: self.step == PRESS,
                modifiers: Default::default(),
            });
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.started.elapsed().as_secs() > 90 {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.tool == Brush::SCULPT_TOOLS.len() {
            let _ = self.finished.set(());
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let kind = Brush::SCULPT_TOOLS[self.tool];
        let b = self.studio.objects.brushes.get_mut(&self.id).unwrap();
        b.kind = kind;
        b.strength = 0.12;
        if (PRESS + 1..=RELEASE).contains(&self.step) {
            self.frames.push(Instant::now());
        }
        self.studio.ui(ui, frame);
        self.center = ui
            .ctx()
            .read_response(crate::ui::panel_id(0, "orbit"))
            .unwrap()
            .rect
            .center();
        ui.ctx().request_repaint();
        if self.studio.objects.preparing_sculpt() {
            return;
        }
        if self.step == PRESS {
            assert!(self.studio.objects.busy(), "{}", kind.name());
        }
        if self.step == RELEASE + 2 {
            let mut intervals: Vec<_> = self.frames[1..].windows(2).map(|p| p[1] - p[0]).collect();
            intervals.sort();
            println!(
                "{}: frame {:.2?} median / {:.2?} p95",
                kind.name(),
                intervals[16],
                intervals[30]
            );
            self.tool += 1;
            self.step = 0;
            self.frames.clear();
        } else {
            self.step += 1;
        }
    }
}

#[test]
#[ignore = "opens a live Vulkan window, needs several GB of RAM"]
fn live_sculpt_millions() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = Backends::VULKAN;
    setup.power_preference = PowerPreference::HighPerformance;
    crate::renderer::configure_buffers(&mut setup);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1920., 1080.]),
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        persist_window: false,
        multisampling: SAMPLES,
        depth_buffer: DEPTH_BITS,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup.into(),
            surface: eframe::SurfaceConfig {
                present_mode: PresentMode::AutoNoVsync,
                ..eframe::SurfaceConfig::HIGH_THROUGHPUT
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let finished = Arc::new(OnceLock::new());
    let signal = finished.clone();
    eframe::run_native(
        "uv3D sculpt performance test",
        options,
        Box::new(move |cc| {
            let state = cc.wgpu_render_state.as_ref().unwrap();
            install(state);
            let gpu = state.adapter.get_info();
            println!("{} {}", gpu.name, gpu.driver_info);
            crate::ui::style(&cc.egui_ctx);
            let mut studio = Studio::default();
            let id = crate::tests::performance::sculpt_grid(&mut studio);
            Ok(Box::new(SculptCheck {
                studio,
                id,
                step: 0,
                tool: 0,
                started: Instant::now(),
                center: Pos2::ZERO,
                frames: vec![],
                finished: signal,
            }))
        }),
    )
    .unwrap();
    assert!(finished.get().is_some());
}
