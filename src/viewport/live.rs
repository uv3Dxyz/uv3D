//! Opt-in hardware test. Timestamp just the viewport callback inside egui's
//! live render pass and defer readback until all orbit frames are submitted.
use super::Viewport;
use crate::{
    geometry::{Mesh, Primitive, Tube},
    graph::{Element, Part, Scene},
    renderer::{DEPTH_BITS, Display, SAMPLES, install, paint},
};
use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, RenderState},
};
use glam::{Mat4, Vec3};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use wgpu::*;
use winit::platform::windows::EventLoopBuilderExtWindows;
mod sculpt;
mod sculpt_ui;
mod uv;

// winit permits one event loop per process and eframe reuses it per thread.
// The Rust test harness starts a fresh thread even with --test-threads=1.
// Run every native window on one worker and propagate failures to its test.
fn run_live(test: fn()) {
    use std::sync::{LazyLock, mpsc};
    type Job = (fn(), mpsc::Sender<std::thread::Result<()>>);
    static LIVE: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
        let (send, jobs) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            for (run, done) in jobs {
                let _ = done.send(std::panic::catch_unwind(run));
            }
        });
        send
    });
    let (done, result) = mpsc::channel();
    LIVE.send((test, done)).unwrap();
    if let Err(panic) = result.recv().unwrap() {
        std::panic::resume_unwind(panic);
    }
}

const MODES: [&str; 8] = [
    "solid",
    "outline",
    "wire",
    "vertices",
    "edges",
    "X-ray edges",
    "X-ray faces",
    "local weight edit",
];
const FRAMES: usize = 120;
const WARMUP: usize = 24;
const TOTAL: usize = MODES.len() * FRAMES;

struct Stamp(QuerySet, u32);
impl egui_wgpu::CallbackTrait for Stamp {
    fn paint(
        &self,
        _: egui::epaint::PaintCallbackInfo,
        pass: &mut RenderPass<'static>,
        _: &CallbackResources,
    ) {
        pass.write_timestamp(&self.0, self.1);
    }
}

struct Orbit {
    scene: Scene,
    mesh: Arc<Mesh>,
    queries: QuerySet,
    starts: Vec<Instant>,
    pixels: Arc<OnceLock<[egui::Color32; 4]>>,
    spline_pixels: Arc<OnceLock<[usize; 2]>>,
}

impl Orbit {
    fn new(
        state: &RenderState,
        pixels: Arc<OnceLock<[egui::Color32; 4]>>,
        spline_pixels: Arc<OnceLock<[usize; 2]>>,
    ) -> Self {
        let shape = Primitive::Tube(Tube {
            segments: 512,
            sides: 64,
            ..Tube::KNOT
        });
        let mut scene = Scene::default();
        for i in 0..3 {
            let mut part = Part::new(1, 1, vec![i], shape.clone(), Default::default());
            part.model = Mat4::from_translation(Vec3::X * (i as f32 - 1.) * 3.6);
            scene.parts.push(part);
        }
        let mesh = Arc::new(Mesh::join(&[shape.clone(), shape.clone(), shape]));
        let queries = state.device.create_query_set(&QuerySetDescriptor {
            label: Some("Viewport GPU time"),
            ty: QueryType::Timestamp,
            count: (TOTAL * 2) as u32,
        });
        Self {
            scene,
            mesh,
            queries,
            starts: Vec::with_capacity(TOTAL + 1),
            pixels,
            spline_pixels,
        }
    }

    // At high orthographic zoom the front (blue) object is farther from the
    // target than the zoom distance. It must still occlude the red cube.
    fn check_zoom(&self, ui: &mut egui::Ui) {
        let camera = Viewport {
            distance: 0.25,
            ortho: true,
            target: Vec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            ..Default::default()
        };
        let mut rect = ui.max_rect();
        rect.max.x = rect.center().x;
        let fixed = rect.translate(egui::vec2(rect.width(), 0.));
        let mut scene = Scene::default();
        for (i, color) in [[255, 0, 0], [0, 0, 255]].into_iter().enumerate() {
            let mut p = Part::new(1, 1, vec![i], Primitive::CUBE, Default::default());
            p.material.color = color;
            p.model = Mat4::from_translation(-3. * i as f32 * Vec3::Y);
            scene.parts.push(p);
        }
        // A selected vertex-only OBJ in front should draw a point without
        // entering vertex edit mode, including when it follows other meshes.
        let point = Vec3::new(0.03, -5., 0.);
        let obj =
            crate::obj::ObjMesh::generated(vec![point.into()], vec![], vec![], vec![], vec![])
                .unwrap();
        let shape = Primitive::Obj(Some(Arc::new(obj)));
        scene
            .parts
            .push(Part::new(2, 2, vec![], shape.clone(), Default::default()));
        let mesh = Arc::new(Mesh::join(&[Primitive::CUBE, Primitive::CUBE, shape]));
        let view = camera.view(rect);
        paint(
            &ui.painter().with_clip_rect(rect),
            rect,
            &scene,
            mesh,
            Display {
                workbench: Default::default(),
                view_proj: view.vp,
                eye: -Vec3::Y,
                grid: false,
                xray: false,
                wire: false,
                selected: &[2],
                edit: None,
                domain: None,
            },
        );
        // A nested split requires three independent uploads in the same pass.
        for (area, color) in [
            (
                egui::Rect::from_min_max(fixed.min, fixed.right_center()),
                [0, 255, 0],
            ),
            (
                egui::Rect::from_min_max(fixed.left_center(), fixed.max),
                [255, 0, 0],
            ),
        ] {
            let mut cube = Part::new(3, 3, vec![], Primitive::CUBE, Default::default());
            cube.material.color = color;
            paint(
                &ui.painter().with_clip_rect(area),
                area,
                &Scene { parts: vec![cube] },
                Arc::new(Mesh::join(&[Primitive::CUBE])),
                Display {
                    workbench: Default::default(),
                    view_proj: camera.view(area).vp,
                    eye: -Vec3::Y,
                    grid: false,
                    xray: false,
                    wire: false,
                    selected: &[],
                    edit: None,
                    domain: None,
                },
            );
        }
        if self.starts.len() == TOTAL + 1 {
            let pixels = self.pixels.clone();
            let pos = view.screen(point) * ui.ctx().pixels_per_point();
            ui.ctx().request_screenshot(move |img| {
                let _ = pixels.set([
                    img[(img.width() / 4, img.height() / 2)],
                    img[(pos.x as usize, pos.y as usize)],
                    img[(img.width() * 3 / 4, img.height() / 4)],
                    img[(img.width() * 3 / 4, img.height() * 3 / 4)],
                ]);
            });
        }
        ui.ctx().request_repaint();
    }

    fn check_splines(&self, ui: &mut egui::Ui) {
        use crate::graph::{Graph, Kind};
        let mut graph = Graph::empty();
        let meshes = [0, 1].map(|_| graph.add(Kind::Source(Primitive::CUBE), None));
        let id = graph.add_from_selection(Kind::SplinesToPointPairs(Default::default()), &meshes);
        let scenes = graph.pair_scenes(graph.get(id).unwrap());
        let lines = graph.models.draw_surfaces(id, &scenes).map(|surface| {
            let surface = surface.unwrap();
            let points = [(-0.75, -0.25), (0., 0.4), (0.75, -0.25)]
                .map(|(x, z)| surface.hit(Vec3::new(x, -3., z), Vec3::Y).unwrap());
            crate::modeling::SurfaceSpline {
                points: points.into(),
                closed: false,
            }
        });
        let Kind::SplinesToPointPairs(s) = &mut graph.get_mut(id).unwrap().kind else {
            unreachable!()
        };
        s.drawn.push(lines);
        Viewport::default().show(
            ui,
            ui.max_rect(),
            0,
            &mut graph,
            &mut vec![id],
            &mut Default::default(),
        );
        let counts = self.spline_pixels.clone();
        ui.ctx().request_screenshot(move |img| {
            let mut found = [0; 2];
            let mint = crate::ui::MINT;
            for (i, pixel) in img.pixels().iter().enumerate() {
                if pixel.r().abs_diff(mint.r()) < 8
                    && pixel.g().abs_diff(mint.g()) < 8
                    && pixel.b().abs_diff(mint.b()) < 8
                {
                    found[usize::from(i % img.width() >= img.width() / 2)] += 1;
                }
            }
            let _ = counts.set(found);
        });
        ui.ctx().request_repaint();
    }

    fn report(&self, state: &RenderState) {
        let device = &state.device;
        let buffer = |usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some("Viewport timestamps"),
                size: (TOTAL * 16) as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolve = buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC);
        let read = buffer(BufferUsages::COPY_DST | BufferUsages::MAP_READ);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&self.queries, 0..(TOTAL * 2) as u32, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, read.size());
        state.queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let data = slice.get_mapped_range().unwrap();
        let stamps: &[[u64; 2]] = bytemuck::cast_slice(&data);
        let ms = state.queue.get_timestamp_period() as f64 / 1e6;
        for (i, label) in MODES.iter().enumerate() {
            let mut gpu = Vec::new();
            let mut frames = Vec::new();
            for f in i * FRAMES + WARMUP..(i + 1) * FRAMES {
                let [a, b] = stamps[f];
                if b > a {
                    gpu.push((b - a) as f64 * ms);
                    frames.push((self.starts[f + 1] - self.starts[f]).as_secs_f64() * 1000.);
                }
            }
            assert!(
                gpu.len() >= (FRAMES - WARMUP) * 9 / 10,
                "missing GPU timestamps"
            );
            gpu.sort_by(f64::total_cmp);
            frames.sort_by(f64::total_cmp);
            let mid = gpu.len() / 2;
            println!(
                "{label}: GPU {:.4} ms, frame {:.4} ms ({} samples)",
                gpu[mid],
                frames[mid],
                gpu.len()
            );
        }
    }
}

impl eframe::App for Orbit {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let f = self.starts.len();
        self.starts.push(Instant::now());
        if f >= TOTAL {
            if f == TOTAL {
                self.report(frame.wgpu_render_state().unwrap());
            }
            if self.spline_pixels.get().is_some() || f > TOTAL + 120 {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.pixels.get().is_some() {
                self.check_splines(ui);
            } else {
                self.check_zoom(ui);
            }
            return;
        }
        let rect = ui.max_rect();
        if f == 0 {
            println!(
                "Viewport {:?}, {} pixels per point",
                rect.size(),
                ui.ctx().pixels_per_point()
            );
        }
        let mode = f / FRAMES;
        let domain = match mode {
            3 => Some(Element::Vertex),
            4 | 5 => Some(Element::Edge),
            6 => Some(Element::Face),
            _ => None,
        };
        if f.is_multiple_of(FRAMES) && domain.is_some() {
            let mesh = Arc::make_mut(&mut self.mesh);
            mesh.highlights = match domain {
                Some(Element::Edge) => mesh.edges.as_ref().clone(),
                Some(Element::Face) => mesh.indices.as_ref().clone(),
                _ => vec![],
            };
            for v in &mut mesh.vertices {
                v.selected = u32::from(domain == Some(Element::Vertex));
            }
        }
        if mode == 7 {
            let mesh = Arc::make_mut(&mut self.mesh);
            if f.is_multiple_of(FRAMES) {
                mesh.highlights.clear();
                for v in &mut mesh.vertices {
                    v.weight = 0.;
                }
            }
            for v in &mut mesh.vertices[49152..49280] {
                v.weight = (f % FRAMES) as f32 / FRAMES as f32;
            }
        }
        let angle = (f % FRAMES) as f32 * 0.01;
        let eye = Vec3::new(angle.sin(), -angle.cos(), 0.48) * 12.5;
        let view_proj = Mat4::perspective_rh(0.63, rect.aspect_ratio(), 0.01, 500.)
            * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Z);
        let stamp = |i| {
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                Stamp(self.queries.clone(), (2 * f) as u32 + i),
            ))
        };
        stamp(0);
        paint(
            ui.painter(),
            rect,
            &self.scene,
            self.mesh.clone(),
            Display {
                workbench: Default::default(),
                view_proj,
                eye,
                grid: true,
                xray: matches!(mode, 5 | 6),
                wire: mode == 2,
                selected: if mode == 1 { &[1] } else { &[] },
                edit: domain.map(|_| 1),
                domain,
            },
        );
        stamp(1);
        ui.ctx().request_repaint();
    }
}

#[test]
#[ignore = "opens a live Vulkan window and requires GPU timestamp support"]
fn live_vulkan_viewport() {
    run_live(run_orbit);
}

fn run_orbit() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = Backends::VULKAN;
    setup.power_preference = PowerPreference::HighPerformance;
    crate::renderer::configure_buffers(&mut setup);
    let descriptor = setup.device_descriptor;
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut desc = descriptor(adapter);
        desc.required_features |=
            Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_PASSES;
        desc
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180., 806.]),
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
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
    let pixels = Arc::new(OnceLock::new());
    let result = pixels.clone();
    let spline_pixels = Arc::new(OnceLock::new());
    let counts = spline_pixels.clone();
    eframe::run_native(
        "uv3D Vulkan test",
        options,
        Box::new(move |cc| {
            let state = cc.wgpu_render_state.as_ref().unwrap();
            let gpu = state.adapter.get_info();
            assert_eq!(gpu.backend, Backend::Vulkan);
            println!("{} {}", gpu.name, gpu.driver_info);
            install(state);
            Ok(Box::new(Orbit::new(state, result, counts)))
        }),
    )
    .unwrap();
    let [pixel, point, fixed, lower] = pixels.get().expect("missing orthographic capture");
    let counts = spline_pixels.get().expect("missing spline capture");
    println!("Surface spline pixels {counts:?}");
    assert!(
        counts.iter().all(|&count| count > 150),
        "missing spline overlay"
    );
    println!("Orthographic center {pixel:?}, point {point:?}, second view {fixed:?}");
    assert!(
        fixed.g() > fixed.b().saturating_add(50),
        "second viewport was overwritten"
    );
    assert!(
        lower.r() > lower.g().saturating_add(50),
        "third viewport was overwritten"
    );
    assert!(point.r() > 200 && point.b() < 100, "selected point missing");
    assert!(
        pixel.b() > pixel.r().saturating_add(50),
        "front cube clipped at high zoom"
    );
}
