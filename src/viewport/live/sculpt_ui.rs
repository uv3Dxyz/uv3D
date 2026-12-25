use super::*;
use crate::{
    Studio,
    graph::{Graph, Kind},
    renderer::MatCap,
    viewport::Mode,
};

struct GalleryCheck {
    studio: Studio,
    step: usize,
    captures: Arc<[OnceLock<usize>; 3]>,
}

impl eframe::App for GalleryCheck {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if self.step == 14
            && let Some(view) = ctx.read_response(crate::ui::panel_id(0, "orbit"))
        {
            input
                .events
                .push(egui::Event::PointerMoved(view.rect.center()));
            input.events.push(egui::Event::Key {
                key: egui::Key::B,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            });
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.step += 1;
        if self.step > 60 || self.captures.iter().all(|c| c.get().is_some()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let display = &mut self.studio.objects.sculpt_display;
        display.matcap = MatCap::Copper;
        display.show = (8..=13).contains(&self.step);
        display.opacity = 0.93;
        display.xray = true;
        self.studio.ui(ui, frame);
        if matches!(self.step, 5 | 11 | 22) {
            let index = match self.step {
                5 => 0,
                11 => 1,
                _ => 2,
            };
            let captures = self.captures.clone();
            let rect = ui
                .ctx()
                .read_response(crate::ui::panel_id(0, "orbit"))
                .unwrap()
                .rect;
            let scale = ui.ctx().pixels_per_point();
            if index == 2 {
                assert!(egui::Popup::is_any_open(ui.ctx()));
            }
            ui.ctx().request_screenshot(move |img| {
                let mut count = 0;
                for (i, p) in img.pixels().iter().enumerate() {
                    let at = egui::pos2((i % img.width()) as f32, (i / img.width()) as f32) / scale;
                    let warm = p.r().saturating_sub(p.b()) > 35;
                    let cool = p.b().saturating_sub(p.r()) > 50;
                    if rect.shrink(60.).contains(at)
                        && match index {
                            0 => warm,
                            1 => cool,
                            _ => warm || cool,
                        }
                    {
                        count += 1;
                    }
                }
                if std::env::var_os("UV3D_SCULPT_PREVIEWS").is_some() {
                    let data: Vec<_> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                    image::save_buffer(
                        format!("target/sculpt-{index}.png"),
                        &data,
                        img.width() as u32,
                        img.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
                let _ = captures[index].set(count);
            });
        }
        ui.ctx().request_repaint();
    }
}

#[test]
#[ignore = "opens the sculpt brush gallery in a live Vulkan window"]
fn live_sculpt_gallery() {
    run_live(run_gallery);
}

fn run_gallery() {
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
    let captures = Arc::new(std::array::from_fn(|_| OnceLock::new()));
    let result = captures.clone();
    eframe::run_native(
        "Sculpt gallery",
        options,
        Box::new(move |cc| {
            install(cc.wgpu_render_state.as_ref().unwrap());
            crate::ui::style(&cc.egui_ctx);
            let mut graph = Graph::empty();
            let src = graph.add(Kind::Source(Primitive::Tube(Tube::KNOT)), None);
            let id = graph.add(Kind::Sculpt(Default::default()), Some(src));
            assert!(graph.connect(src, id, 1));
            let mut studio = Studio {
                graph,
                selected: vec![id],
                ..Default::default()
            };
            studio.objects.set_mode(&studio.graph, id, Mode::Sculpt);
            Ok(Box::new(GalleryCheck {
                studio,
                step: 0,
                captures,
            }))
        }),
    )
    .unwrap();
    for count in result.iter() {
        assert!(count.get().is_some_and(|&n| n > 1000), "{result:?}");
    }
}
