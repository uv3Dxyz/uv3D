use super::*;
use crate::{
    Studio,
    graph::{Graph, Kind},
};

struct UvCheck {
    studio: Studio,
    captured: Arc<OnceLock<[usize; 2]>>,
    frames: usize,
}

impl eframe::App for UvCheck {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.frames += 1;
        if self.captured.get().is_some() || self.frames > 60 {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.studio.ui(ui, frame);
        if self.frames == 4 {
            let captured = self.captured.clone();
            ui.ctx().request_screenshot(move |img| {
                let mut bright = 0;
                let mut wires = 0;
                for (i, p) in img.pixels().iter().enumerate() {
                    let x = (i % img.width()) as f32 / img.width() as f32;
                    let y = (i / img.width()) as f32 / img.height() as f32;
                    if !(0.18..0.92).contains(&y) {
                        continue;
                    }
                    if x < 0.26 && p.b() > 140 && p.g() > 100 {
                        bright += 1;
                    }
                    if (0.28..0.64).contains(&x) && p.b() > 180 && p.b().saturating_sub(p.r()) > 70
                    {
                        wires += 1;
                    }
                }
                let _ = captured.set([bright, wires]);
            });
        }
        ui.ctx().request_repaint();
    }
}

#[test]
#[ignore = "opens the UV editor in a live Vulkan window"]
fn live_uv_checker() {
    run_live(run_checker);
}

fn run_checker() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = Backends::VULKAN;
    crate::renderer::configure_buffers(&mut setup);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1440., 920.]),
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        persist_window: false,
        multisampling: SAMPLES,
        depth_buffer: DEPTH_BITS,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let captured = Arc::new(OnceLock::new());
    let result = captured.clone();
    eframe::run_native(
        "UV checker",
        options,
        Box::new(move |cc| {
            install(cc.wgpu_render_state.as_ref().unwrap());
            crate::ui::style(&cc.egui_ctx);
            let mut graph = Graph::empty();
            let src = if let Some(path) = std::env::var_os("UV3D_UV_OBJ") {
                let src = graph.add(Kind::Source(Primitive::Obj(None)), None);
                graph.load_obj(src, std::path::Path::new(&path)).unwrap();
                src
            } else {
                graph.add(Kind::Source(Primitive::CUBE), None)
            };
            let id = graph.add(Kind::Uv(Default::default()), Some(src));
            let studio = Studio {
                graph,
                selected: vec![id],
                ..Default::default()
            };
            Ok(Box::new(UvCheck {
                studio,
                captured,
                frames: 0,
            }))
        }),
    )
    .unwrap();
    let counts = result.get().unwrap();
    println!("Checker and UV pixels {counts:?}");
    assert!(counts.iter().all(|&n| n > 200));
}
