//! Exercise the real egui callback, prepasses and MSAA resolve without a window.
use super::*;
use crate::{geometry::Tube, graph::Part};
use workbench::{Colors, Lighting};

const SIDE: u32 = 384;
pub(super) const WIDTH: u32 = 4 * SIDE;
pub(super) const HEIGHT: u32 = 2 * SIDE;

#[test]
#[ignore = "requires a Vulkan device"]
fn raycast_fields_see_hidden_back_faces() {
    let state = setup();
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
    let mut part = Part::new(1, 1, vec![], Primitive::CUBE, Default::default());
    part.shader = Some(crate::material::tests::traced_surface());
    let scene = Scene { parts: vec![part] };
    let mut cache = crate::viewport::MeshCache::default();
    let source = cache.update(&scene, None);
    for engine in [workbench::Engine::Workbench, workbench::Engine::Eevee] {
        let wb = Workbench {
            engine,
            ..Default::default()
        };
        let (mesh, nodes, status) = cache.material(&ctx, &scene, source.clone(), wb, None);
        assert!(nodes.is_some() && status.is_none(), "{status:?}");
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                paint_live(
                    ui.painter(),
                    rect,
                    &scene,
                    mesh.clone(),
                    Display {
                        workbench: wb,
                        view_proj: Mat4::orthographic_rh(-3., 3., -1.5, 1.5, 0.01, 10.)
                            * Mat4::from_translation(-4. * Vec3::Z),
                        eye: Vec3::Z,
                        grid: false,
                        xray: false,
                        wire: false,
                        selected: &[],
                        edit: None,
                        domain: None,
                    },
                    None,
                    Shading {
                        nodes: nodes.clone(),
                        ..Default::default()
                    },
                );
            },
        );
        let img = readback(&state, &ctx, output);
        let p = img.get_pixel(730, 400);
        assert!(p[0] > 220 && p[1] < 5 && p[2] < 5, "{engine:?} · {p:?}");
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn extended_nodes_both_engines() {
    let state = setup();
    let ctx = egui::Context::default();
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(WIDTH as f32, HEIGHT as f32),
            )),
            ..Default::default()
        },
        |ui| {
            for i in 0..8 {
                let shape = if i % 4 < 2 {
                    Primitive::CUBE
                } else {
                    Primitive::Tube(Tube::KNOT)
                };
                let mut part = Part::new(1, 1, vec![], shape, Default::default());
                part.shader = Some(crate::material::tests::extended_preview(i % 4));
                let scene = Scene { parts: vec![part] };
                let mut cache = crate::viewport::MeshCache::default();
                let original = cache.update(&scene, None);
                let wb = Workbench {
                    engine: if i < 4 {
                        workbench::Engine::Workbench
                    } else {
                        workbench::Engine::Eevee
                    },
                    ..Default::default()
                };
                let (mesh, nodes, status) = cache.material(&ctx, &scene, original, wb, None);
                assert!(nodes.is_some() && status.is_none(), "{i} · {status:?}");
                let at = egui::pos2((i % 4) as f32, (i / 4) as f32) * SIDE as f32;
                let rect = egui::Rect::from_min_size(at, egui::Vec2::splat(SIDE as f32));
                let eye = Vec3::new(1.3, -7.3, 2.4);
                let vp = Mat4::perspective_rh(0.72, 1., 0.01, 100.)
                    * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Z);
                paint_live(
                    &ui.painter().with_clip_rect(rect),
                    rect,
                    &scene,
                    mesh,
                    Display {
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
                    Shading {
                        nodes,
                        ..Default::default()
                    },
                );
            }
        },
    );
    let img = readback(&state, &ctx, output);
    if let Ok(path) = std::env::var("UV3D_EXTENDED_CAPTURE") {
        img.save(path).unwrap();
    }
    for row in 0..2 {
        let pixel = |col| {
            img.get_pixel(SIDE * col + SIDE / 2, SIDE * row + SIDE / 2)
                .0
        };
        let expected = if row == 0 { 207 } else { 217 };
        assert!(pixel(0)[0].abs_diff(expected) < 5, "{row} {:?}", pixel(0));
        assert!(
            pixel(1)[0] > 220 && pixel(1)[1] < 5 && pixel(1)[2] < 5,
            "{row} {:?}",
            pixel(1)
        );
        let mut warm = 0;
        let mut cool = 0;
        let mut scattering = 0;
        for y in row * SIDE..(row + 1) * SIDE {
            for x in 2 * SIDE..3 * SIDE {
                let [r, _, b, _] = img.get_pixel(x, y).0;
                warm += usize::from(r > b.saturating_add(30));
                cool += usize::from(b > r.saturating_add(30));
                let [r, g, b, _] = img.get_pixel(x + SIDE, y).0;
                scattering += usize::from(g > r.saturating_add(30) && g > b.saturating_add(30));
            }
        }
        assert!(
            warm > 500 && cool > 500 && scattering > 500,
            "{row} · {warm} {cool} {scattering}"
        );
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn native_material_vulkan() {
    use crate::material::tests::preview_tree;
    use eframe::App;
    use workbench::Engine;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = crate::Studio {
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    let frame = |app: &mut crate::Studio| {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32),
                )),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
        );
        readback(&state, &ctx, output)
    };
    app.graph.get_mut(3).unwrap().shader = Some(preview_tree([1., 0.01, 0.01, 1.], None));
    app.camera.select_engine(Engine::Workbench);
    frame(&mut app);
    let red = frame(&mut app);
    app.graph.get_mut(3).unwrap().shader = Some(preview_tree([0.01, 1., 0.01, 1.], None));
    let green = frame(&mut app);
    app.camera.select_engine(Engine::Eevee);
    let eevee = frame(&mut app);
    let recolored = red
        .pixels()
        .zip(green.pixels())
        .filter(|(a, b)| a[0] > a[1].saturating_add(40) && b[1] > b[0].saturating_add(40))
        .count();
    let relit = green
        .pixels()
        .zip(eevee.pixels())
        .filter(|(a, b)| a[1].abs_diff(b[1]) > 10)
        .count();
    println!("{recolored} recolored and {relit} relit pixels");
    assert!(recolored > 8000 && relit > 8000);
    app.open_material(3);
    let editor = frame(&mut app);
    assert!(
        editor
            .enumerate_pixels()
            .filter(|(x, _, p)| *x < WIDTH / 2 && p[1] > p[0].saturating_add(60))
            .count()
            > 1000
    );
    if let Ok(path) = std::env::var("UV3D_NATIVE_EXAMPLE") {
        let project = std::path::Path::new(&path);
        app.load_project(project).unwrap();
        let stem = project.file_stem().unwrap().to_string_lossy();
        app.camera.select_engine(Engine::Eevee);
        for _ in 0..5 {
            frame(&mut app);
        }
        frame(&mut app)
            .save(format!("target/{stem}-eevee.png"))
            .unwrap();
        let target = app
            .graph
            .nodes
            .iter()
            .find(|node| node.shader.is_some())
            .unwrap()
            .id;
        app.open_material(target);
        frame(&mut app);
        frame(&mut app)
            .save(format!("target/{stem}-editor.png"))
            .unwrap();
    }
}

pub(super) fn setup() -> RenderState {
    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = Backends::VULKAN;
    let instance = Instance::new(desc);
    let adapter =
        pollster::block_on(instance.request_adapter(&RequestAdapterOptions::default())).unwrap();
    println!("Workbench Vulkan adapter: {}", adapter.get_info().name);
    let (device, queue) =
        pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
    let target_format = TextureFormat::Rgba8Unorm;
    let renderer = egui_wgpu::Renderer::new(
        &device,
        target_format,
        egui_wgpu::RendererOptions {
            msaa_samples: SAMPLES as u32,
            depth_stencil_format: Some(TextureFormat::Depth32Float),
            ..Default::default()
        },
    );
    let state = RenderState {
        adapter,
        available_adapters: vec![],
        instance,
        device,
        queue,
        target_format,
        renderer: Arc::new(egui::epaint::mutex::RwLock::new(renderer)),
    };
    install(&state);
    state
}

fn render(state: &RenderState, settings: [Workbench; 8]) -> image::RgbaImage {
    let knot = Primitive::Tube(Tube::KNOT);
    let mut floor = Part::new(1, 1, vec![], Primitive::CUBE, Default::default());
    floor.material.color = [135, 147, 161];
    floor.model = Mat4::from_translation(Vec3::new(0., 0., -1.35))
        * Mat4::from_scale(Vec3::new(-2.2, 2.2, 0.1));
    let scene = Scene {
        parts: vec![
            floor,
            Part::new(2, 2, vec![], knot.clone(), Default::default()),
        ],
    };
    let mesh = Arc::new(Mesh::join(&[Primitive::CUBE, knot]));
    let eye = Vec3::new(2., -9., 4.);
    let view_proj =
        Mat4::perspective_rh(0.65, 1., 0.01, 100.) * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Z);
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(WIDTH as f32, HEIGHT as f32),
        )),
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        for (i, workbench) in settings.iter().copied().enumerate() {
            let at = egui::pos2((i % 4) as f32, (i / 4) as f32) * SIDE as f32;
            let rect = egui::Rect::from_min_size(at, egui::Vec2::splat(SIDE as f32));
            paint(
                &ui.painter().with_clip_rect(rect),
                rect,
                &scene,
                mesh.clone(),
                Display {
                    workbench,
                    view_proj,
                    eye,
                    grid: false,
                    xray: false,
                    wire: false,
                    selected: &[],
                    edit: None,
                    domain: None,
                },
            );
        }
    });
    readback(state, &ctx, output)
}

pub(super) fn readback(
    state: &RenderState,
    ctx: &egui::Context,
    mut output: egui::FullOutput,
) -> image::RgbaImage {
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [WIDTH, HEIGHT],
        pixels_per_point: 1.,
    };
    let jobs = ctx.tessellate(output.shapes, 1.);
    let device = &state.device;
    let mut renderer = state.renderer.write();
    for (id, updates) in &output.textures_delta.set {
        for delta in updates {
            renderer.update_texture(device, &state.queue, *id, delta);
        }
    }
    output.textures_delta.clear();
    let size = Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let texture = |format, samples| {
        device.create_texture(&TextureDescriptor {
            label: Some("Workbench test attachment"),
            size,
            mip_level_count: 1,
            sample_count: samples,
            dimension: TextureDimension::D2,
            format,
            usage: if samples == 1 {
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC
            } else {
                TextureUsages::RENDER_ATTACHMENT
            },
            view_formats: &[],
        })
    };
    let color = texture(state.target_format, SAMPLES as u32);
    let depth = texture(TextureFormat::Depth32Float, SAMPLES as u32);
    let resolved = texture(state.target_format, 1);
    let mut encoder = device.create_command_encoder(&Default::default());
    let commands = renderer.update_buffers(device, &state.queue, &mut encoder, &jobs, &screen);
    {
        let mut pass = encoder
            .begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &color.create_view(&Default::default()),
                    resolve_target: Some(&resolved.create_view(&Default::default())),
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            })
            .forget_lifetime();
        renderer.render(&mut pass, &jobs, &screen);
    }
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("Workbench readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        resolved.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: None,
            },
        },
        size,
    );
    state
        .queue
        .submit(commands.into_iter().chain([encoder.finish()]));
    buffer.slice(..).map_async(MapMode::Read, |r| r.unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    image::RgbaImage::from_raw(
        WIDTH,
        HEIGHT,
        buffer.slice(..).get_mapped_range().unwrap().to_vec(),
    )
    .unwrap()
}

#[test]
#[ignore = "requires a Vulkan device"]
fn workbench_vulkan() {
    let state = setup();
    let base = Workbench::default();
    let flat = Workbench {
        lighting: Lighting::Flat,
        ..base
    };
    let settings = [
        base,
        Workbench {
            lighting: Lighting::MatCap,
            matcap: MatCap::Clay,
            ..base
        },
        flat,
        Workbench {
            colors: Colors::Random,
            ..base
        },
        Workbench {
            shadows: true,
            ..base
        },
        Workbench {
            cavity: true,
            ..base
        },
        Workbench {
            outline: true,
            ..base
        },
        Workbench {
            cavity: true,
            outline: true,
            shadows: true,
            cull: true,
            ..base
        },
    ];
    let img = render(&state, settings);
    if let Some(path) = std::env::var_os("UV3D_WORKBENCH_CAPTURE") {
        img.save(path).unwrap();
    }
    let pixel = |i: u32, x, y| img.get_pixel(x + i % 4 * SIDE, y + i / 4 * SIDE).0;
    let count = |predicate: &dyn Fn(u32, u32) -> bool| {
        (0..SIDE)
            .map(|y| (0..SIDE).filter(|&x| predicate(x, y)).count())
            .sum::<usize>()
    };
    assert!(count(&|x, y| pixel(2, x, y) == [182, 170, 239, 255]) > 5000);
    for i in 1..8 {
        let changed = count(&|x, y| pixel(0, x, y)[0].abs_diff(pixel(i, x, y)[0]) > 3);
        assert!(changed > 150, "view {i} only changed {changed} pixels");
        assert_eq!(
            pixel(0, 5, 5),
            pixel(i, 5, 5),
            "effects leaked outside geometry"
        );
    }
    let cast = count(&|x, y| {
        pixel(2, x, y) == [135, 147, 161, 255]
            && pixel(0, x, y)[0].saturating_sub(pixel(4, x, y)[0]) > 15
    });
    assert!(
        cast > 100,
        "missing cast shadow on mirrored floor ({cast} pixels)"
    );
    // Reuse the same callback slots, releasing full-sized targets.
    let mut second = [flat; 8];
    second[1] = Workbench {
        lighting: Lighting::Wireframe,
        custom_background: true,
        background: [16, 24, 32],
        ..base
    };
    second[2] = Workbench {
        colors: Colors::Single,
        single: [17, 155, 94],
        ..flat
    };
    second[3] = Workbench {
        flip: true,
        ..settings[1]
    };
    second[4] = Workbench { cull: true, ..base };
    second[5] = Workbench {
        highlights: false,
        ..base
    };
    second[6] = Workbench {
        rotation: 90.,
        ..base
    };
    second[7] = Workbench {
        colors: Colors::Vertex,
        ..flat
    };
    let reset = render(&state, second);
    assert_eq!(
        img.get_pixel(2 * SIDE + 148, 183),
        reset.get_pixel(148, 183)
    );
    let sample = |i: u32, x, y| reset.get_pixel(x + i % 4 * SIDE, y + i / 4 * SIDE).0;
    let wires = count(&|x, y| sample(1, x, y) != [16, 24, 32, 255]);
    assert!(wires > 1000 && wires < count(&|x, y| pixel(2, x, y) == [182, 170, 239, 255]));
    assert!(count(&|x, y| sample(2, x, y) == [17, 155, 94, 255]) > 5000);
    assert!(count(&|x, y| sample(7, x, y) == [255; 4]) > 5000);
    assert!(count(&|x, y| sample(3, x, y)[0].abs_diff(pixel(1, x, y)[0]) > 10) > 500);
    // Mirroring the floor changes winding, but should keep its front face.
    assert!(
        count(&|x, y| pixel(2, x, y) == [135, 147, 161, 255] && sample(4, x, y) == pixel(0, x, y))
            > 1000
    );
    for i in [5, 6] {
        assert!(count(&|x, y| sample(i, x, y)[0].abs_diff(pixel(0, x, y)[0]) > 3) > 200);
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn workbench_texture_vulkan() {
    use super::texture::{Image, Map, TextureMap};
    use crate::{obj::ObjMesh, viewport::MeshCache};
    use smallvec::smallvec;
    let state = setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quadrants.png");
    let palette = [
        [224, 36, 23, 255],
        [43, 203, 70, 255],
        [36, 94, 225, 255],
        [241, 181, 31, 255],
    ];
    image::RgbaImage::from_fn(32, 32, |x, y| {
        image::Rgba(palette[(x / 16 + 2 * (y / 16)) as usize])
    })
    .save(&path)
    .unwrap();
    let image = Image::load(&path).unwrap();
    // Two quads share the center edge in space. Each independently covers
    // all of tile 1002, so the two sides of that edge must disagree.
    let uv = smallvec![Some(0), Some(1), Some(2), Some(3)];
    let obj = ObjMesh::generated(
        vec![
            [-2., -1., 0.],
            [0., -1., 0.],
            [2., -1., 0.],
            [-2., 1., 0.],
            [0., 1., 0.],
            [2., 1., 0.],
        ],
        vec![smallvec![0, 1, 4, 3], smallvec![1, 2, 5, 4]],
        vec![],
        vec![[1., 0.], [2., 0.], [2., 1.], [1., 1.]],
        vec![uv.clone(), uv],
    )
    .unwrap();
    let scene = Scene {
        parts: vec![Part::new(
            1,
            1,
            vec![],
            Primitive::Obj(Some(Arc::new(obj))),
            Default::default(),
        )],
    };
    let mut cache = MeshCache::default();
    let original = cache.update(&scene, None);
    let mesh = cache.textured(&scene, &original).unwrap();
    assert_eq!(original.vertices.len(), 6);
    assert_eq!(mesh.vertices.len(), 8);
    assert!(Arc::ptr_eq(
        &mesh,
        &cache.textured(&scene, &original).unwrap()
    ));
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
    let render_map = |mesh: &Arc<crate::geometry::Mesh>, tile, map, lighting, image: Arc<Image>| {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                paint_live(
                    ui.painter(),
                    rect,
                    &scene,
                    mesh.clone(),
                    Display {
                        workbench: Workbench {
                            colors: Colors::Texture,
                            lighting,
                            ..Default::default()
                        },
                        view_proj: Mat4::orthographic_rh(-2., 2., -1., 1., 0.01, 10.)
                            * Mat4::from_translation(-4. * Vec3::Z),
                        eye: Vec3::Z,
                        grid: false,
                        xray: false,
                        wire: false,
                        selected: &[],
                        edit: None,
                        domain: None,
                    },
                    None,
                    Shading {
                        texture: Some(TextureMap {
                            image: image.clone(),
                            tile,
                            map,
                        }),
                        ..Default::default()
                    },
                );
            },
        );
        readback(&state, &ctx, output)
    };
    // Two rows of sparse tiles across the interior of each quad. Check
    // both sides of the wrap and the hole at 1011 in a single frame.
    let mut across = (*mesh).clone();
    for vertex in &mut across.vertices {
        vertex.set_uv([vertex.position[0] * 0.5 + 1., vertex.position[1] + 1.]);
    }
    let seed = dir.path().join("skin.1001.png");
    for (number, color) in [(1001, palette[0]), (1002, palette[1]), (1012, palette[2])] {
        image::RgbaImage::from_pixel(32, 32, image::Rgba(color))
            .save(dir.path().join(format!("skin.{number}.png")))
            .unwrap();
    }
    let across = Arc::new(across);
    let set = render_map(
        &across,
        1001,
        Map::Color,
        Lighting::Flat,
        Image::udim(&seed).unwrap(),
    );
    assert_eq!(set.get_pixel(120, 600).0, palette[0]);
    assert_eq!(set.get_pixel(1100, 600).0, palette[1]);
    assert_eq!(set.get_pixel(1100, 120).0, palette[2]);
    assert_eq!(set.get_pixel(120, 120).0, [182, 170, 239, 255]);
    // Sample the same sparse array via a live Image Texture → Principled
    // graph. This path has independent image and tile table bindings.
    let mut linked = Scene {
        parts: scene.parts.clone(),
    };
    linked.parts[0].shader = Some(crate::material::tests::preview_tree(
        [1.; 4],
        Some(seed.clone()),
    ));
    let wb = Workbench {
        lighting: Lighting::Flat,
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let nodes = loop {
        let (_, nodes, status) = cache.material(&ctx, &linked, original.clone(), wb, None);
        if status.is_none() {
            break nodes.unwrap();
        }
        assert!(std::time::Instant::now() < deadline, "{status:?}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(nodes.has_uv);
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ui| {
            paint_live(
                ui.painter(),
                rect,
                &linked,
                across.clone(),
                Display {
                    workbench: wb,
                    view_proj: Mat4::orthographic_rh(-2., 2., -1., 1., 0.01, 10.)
                        * Mat4::from_translation(-4. * Vec3::Z),
                    eye: Vec3::Z,
                    grid: false,
                    xray: false,
                    wire: false,
                    selected: &[],
                    edit: None,
                    domain: None,
                },
                None,
                Shading {
                    nodes: Some(nodes.clone()),
                    ..Default::default()
                },
            );
        },
    );
    let node_set = readback(&state, &ctx, output);
    for (x, y, i) in [(120, 600, 0), (1100, 600, 1), (1100, 120, 2)] {
        assert_eq!(node_set.get_pixel(x, y).0, palette[i]);
    }
    let render_map = |tile, map, lighting, image| render_map(&mesh, tile, map, lighting, image);
    let flat = render_map(1002, Map::Color, Lighting::Flat, image.clone());
    for (x, y, i) in [
        (180, 180, 0),
        (710, 180, 1),
        (820, 180, 0),
        (1370, 180, 1),
        (180, 590, 2),
        (1350, 590, 3),
    ] {
        assert_eq!(flat.get_pixel(x, y).0, palette[i]);
    }
    let missing = render_map(1001, Map::Color, Lighting::Flat, image.clone());
    assert_eq!(missing.get_pixel(180, 180).0, [182, 170, 239, 255]);
    let shaded = render_map(1002, Map::Color, Lighting::Studio, image.clone());
    let red = shaded.get_pixel(180, 180);
    assert!(red[0] > red[1] + 50 && red.0 != palette[0]);
    let normals = render_map(1002, Map::Normal, Lighting::Studio, image.clone());
    assert_ne!(normals.get_pixel(180, 180), normals.get_pixel(710, 180));
    let height = render_map(1002, Map::Displacement, Lighting::Flat, image.clone());
    assert_eq!(height.get_pixel(180, 180).0, [224, 224, 224, 255]);
    let ao = render_map(1002, Map::Occlusion, Lighting::Studio, image.clone());
    assert!(ao.get_pixel(180, 180)[0] > ao.get_pixel(710, 180)[0] + 50);
    let raw = render_map(1002, Map::Normal, Lighting::Flat, image);
    assert_eq!(raw, flat);
    // A replacement PNG of the same dimensions must invalidate the GPU upload.
    image::RgbaImage::from_pixel(32, 32, image::Rgba([91, 81, 4, 255]))
        .save(&path)
        .unwrap();
    let replaced = render_map(
        1002,
        Map::Color,
        Lighting::Flat,
        Image::load(&path).unwrap(),
    );
    assert_eq!(replaced.get_pixel(180, 180).0, [91, 81, 4, 255]);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn timeline_capture() {
    capture_timelines(false);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn timelines_capture() {
    capture_timelines(true);
}

#[cfg(test)]
fn capture_timelines(multiple: bool) {
    use crate::{Studio, graph::Kind};
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        selected: vec![2],
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    app.camera.select_engine(workbench::Engine::Eevee);
    app.show_timeline();
    let g = &mut app.graph;
    let id = g.add(Kind::Timeline, None);
    g.get_mut(id).unwrap().position = [221., 80.];
    for (frame, angle, thickness, color) in [
        (1, 0., 0.22, [124, 104, 235]),
        (50, 72., 0.32, [88, 190, 242]),
        (100, 144., 0.24, [84, 213, 181]),
        (150, 216., 0.37, [255, 162, 100]),
        (200, 288., 0.29, [243, 112, 166]),
        (250, 360., 0.22, [124, 104, 235]),
    ] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.rotation[2] = angle;
        let Kind::Material(m) = &mut g.get_mut(3).unwrap().kind else {
            unreachable!()
        };
        m.color = color;
        let Kind::Source(Primitive::Tube(t)) = &mut g.get_mut(1).unwrap().kind else {
            unreachable!()
        };
        t.thickness = thickness;
        for (node, path) in [(1, "Tube radius"), (2, "Rotation Z"), (3, "Base color")] {
            assert!(g.key_node(node, Some(path), false));
        }
    }
    let (name, shots) = if multiple {
        let orbit = g.get_mut(id).unwrap();
        orbit.name = "Orbit".into();
        orbit.position = [220., 40.];
        let other = g.add(Kind::Timeline, None);
        let sway = g.get_mut(other).unwrap();
        sway.name = "Sway".into();
        sway.position = [220., 120.];
        for (frame, tilt) in [(1, 0.), (63, 48.), (125, 0.), (187, -48.), (250, 0.)] {
            g.seek(frame);
            let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
                unreachable!()
            };
            t.rotation[0] = tilt;
            assert!(g.key_node(2, Some("Rotation X"), false));
        }
        (
            "Timelines",
            vec![(other, other, 68), (id, id, 68), (id, other, 68)],
        )
    } else {
        ("Timeline", vec![(id, id, 1), (id, id, 68)])
    };
    let mut images = vec![];
    for (viewport, editor, frame) in shots {
        app.graph.activate_timeline(Some(viewport));
        app.graph.seek(frame);
        app.graph.select_editor_timeline(editor);
        for pass in 0..3 {
            let mut events = Vec::new();
            if viewport != editor {
                let area = ctx
                    .read_response(egui::Id::unique("timeline"))
                    .unwrap()
                    .rect;
                let key = |pressed| egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                match pass {
                    0 => events.extend([egui::Event::PointerMoved(area.center()), key(true)]),
                    1 => events.extend([key(false), egui::Event::Copy]),
                    _ => events.push(egui::Event::PointerGone),
                }
            }
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(WIDTH as f32, HEIGHT as f32),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            if viewport != editor && pass == 1 {
                assert!(output.platform_output.commands.iter().any(|cmd| {
                    matches!(cmd, egui::OutputCommand::CopyText(text) if text.contains("5 animation keys"))
                }));
            }
            let img = readback(&state, &ctx, output);
            if pass == 2 {
                images.push(img);
            }
        }
    }
    let changed = (100..500)
        .flat_map(|y| (200..800).map(move |x| (x, y)))
        .filter(|&(x, y)| images[0].get_pixel(x, y) != images[1].get_pixel(x, y))
        .count();
    assert!(changed > 5000, "animated viewport did not update");
    if multiple {
        let changed = (100..500)
            .flat_map(|y| (200..800).map(move |x| (x, y)))
            .filter(|&(x, y)| images[1].get_pixel(x, y) != images[2].get_pixel(x, y))
            .count();
        assert_eq!(
            changed, 0,
            "editing a different timeline changed the viewport"
        );
        assert_ne!(
            app.graph.timeline.active_id(),
            app.graph.timeline.editing_id()
        );
    }
    images
        .last()
        .unwrap()
        .save(format!("target/{name}.png"))
        .unwrap();
    let path = std::path::PathBuf::from(format!("target/{name}.uv"));
    app.write_project_copy(&path).unwrap();
    let saved = Studio::read_project(&path).unwrap();
    assert_eq!(saved.graph, app.graph);
    assert_eq!(saved.graph.timeline.frame, 68);
    assert_eq!(saved.graph.timeline.active_id(), Some(id));
}

#[test]
#[ignore = "requires a Vulkan device"]
fn keymap_capture() {
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = crate::Studio {
        selected: vec![1],
        ..Default::default()
    };
    crate::keymap::open(&ctx);
    for pass in 0..4 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32),
                )),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
        );
        let image = readback(&state, &ctx, output);
        if pass == 3 {
            image.save("target/Keymap.png").unwrap();
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn node_tools_capture() {
    use crate::{
        Studio, Workspace,
        graph::{Kind, Material},
    };
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        workspace: Workspace::Nodes,
        ..Default::default()
    };
    let g = &mut app.graph;
    g.get_mut(3).unwrap().kind = Kind::Material(Material {
        color: [80, 177, 222],
        roughness: 0.35,
        smooth: true,
        ..Default::default()
    });
    g.get_mut(1).unwrap().thumbnail = true;
    g.get_mut(1).unwrap().profile = true;
    g.get_mut(2).unwrap().position = [0., 160.];
    g.get_mut(3).unwrap().position = [0., 306.];
    g.get_mut(3).unwrap().thumbnail = true;
    let viewer = g.add(Kind::Viewer, Some(3));
    g.get_mut(viewer).unwrap().position = [0., 500.];
    g.get_mut(viewer).unwrap().profile = true;
    let branch = g.duplicate(&[1, 2, 3]);
    for (id, x) in [(2, -3.4), (branch[1], 3.4)] {
        if let Kind::Transform(t) = &mut g.get_mut(id).unwrap().kind {
            t.translation[0] = x;
        }
    }
    if let Kind::Material(m) = &mut g.get_mut(branch[2]).unwrap().kind {
        m.color = [237, 141, 63];
    }
    for &id in &branch {
        g.get_mut(id).unwrap().position[0] = 300.;
    }
    let group = g.organize(&branch, true).unwrap();
    g.containers[group].name = "Knot generator".into();
    g.containers[group]
        .exposed
        .push(uv3d::parameters::ParameterRef::new(branch[0], "radius"));
    let second = g.add(Kind::Viewer, Some(branch[2]));
    g.get_mut(second).unwrap().position = [300., 500.];
    let key = g.evaluate_node(1).parts[0].key.clone();
    let vertices = std::sync::Arc::<[u32]>::from([0, 4, 8, 12, 16, 20, 24, 28]);
    let mask = crate::graph::Attribute {
        parts: [(
            key,
            crate::graph::SelectionPart {
                elements: vertices.clone(),
                vertices,
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    let field = g.add(Kind::Attribute(mask), Some(1));
    let n = g.get_mut(field).unwrap();
    n.name = "Ring selection".into();
    n.position = [-232., 160.];
    let wire = g.get(3).unwrap().links().next().unwrap();
    let dot = g.reroute(wire, [0., 208.]).unwrap();
    let frame = g.organize(&[1, 2, dot, 3], false).unwrap();
    g.containers[frame].name = "Shape and shading".into();
    app.selected = vec![viewer];
    for pass in 0..4 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32),
                )),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
        );
        let image = readback(&state, &ctx, output);
        if pass == 3 {
            image.save("target/Node-Tools.png").unwrap();
            let shaded = image
                .enumerate_pixels()
                .filter(|(x, y, p)| {
                    *x < WIDTH / 2
                        && *y > HEIGHT / 2
                        && p[2] > 140
                        && p[1] > 105
                        && p[2] > p[0].saturating_add(55)
                })
                .count();
            assert!(
                shaded > 550,
                "Expected blue material in node thumbnails, got {shaded} pixels"
            );
        }
    }
    let path = std::path::Path::new("target/Node-Tools.uv");
    app.write_project_copy(path).unwrap();
    assert_eq!(Studio::read_project(path).unwrap().graph, app.graph);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn native_addon_capture() {
    use crate::{
        Graph, Studio,
        graph::{Kind, Material},
    };
    use eframe::App;
    use uv3d::{drivers::Driver, parameters::ParameterRef};
    let _guard = crate::addons::wave();
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        graph: Graph::empty(),
        selected: vec![2],
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    app.camera.select_engine(workbench::Engine::Eevee);
    let mut camera = serde_json::to_value(&app.camera).unwrap();
    camera["pitch"] = 0.77.into();
    camera["yaw"] = 0.56.into();
    camera["distance"] = 8.2.into();
    camera["target"] = serde_json::json!([0., 0., 0.]);
    app.camera = serde_json::from_value(camera).unwrap();
    let mut nodes = crate::addons::catalog().into_iter();
    let grid = app.graph.add(nodes.next().unwrap(), None);
    let ripple = app.graph.add(nodes.next().unwrap(), Some(grid));
    app.graph.add(
        Kind::Material(Material {
            color: [69, 165, 221],
            roughness: 0.35,
            smooth: true,
            ..Default::default()
        }),
        Some(ripple),
    );
    app.graph
        .set_driver(
            &ParameterRef::new(ripple, "amplitude"),
            Some(Driver::new("base + 0.06 * sin(pi * time)")),
        )
        .unwrap();
    let mut images = vec![];
    for frame in [1, 25] {
        app.graph.seek(frame);
        for pass in 0..3 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(WIDTH as f32, HEIGHT as f32),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            let img = readback(&state, &ctx, output);
            if pass == 2 {
                images.push(img);
            }
        }
    }
    let changed = (100..550)
        .flat_map(|y| (200..800).map(move |x| (x, y)))
        .filter(|&(x, y)| images[0].get_pixel(x, y) != images[1].get_pixel(x, y))
        .count();
    assert!(changed > 5000, "Wave modifier did not animate the mesh");
    let path = std::path::Path::new("target/Wave-Tools.uv");
    app.write_project_copy(path).unwrap();
    let saved = Studio::read_project(path).unwrap();
    assert_eq!(saved.graph, app.graph);
    assert_eq!(saved.graph.evaluate().parts.len(), 1);
    images[1].save("target/Wave-Tools.png").unwrap();
}

#[test]
#[ignore = "requires a Vulkan device"]
fn driver_editor_capture() {
    use crate::{Editor, Studio};
    use eframe::App;
    use uv3d::{drivers::Driver, parameters::ParameterRef as Id};
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        selected: vec![1],
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    app.camera.select_engine(workbench::Engine::Eevee);
    app.toggle_animation_panel(Editor::Drivers);
    let radius = Id::new(1, "tube_radius");
    app.graph
        .set_driver(
            &radius,
            Some(
                Driver::new("depth * 0.4 + 0.14 * sin(pi * time)")
                    .with_variable("depth", Id::new(1, "depth")),
            ),
        )
        .unwrap();
    app.graph
        .set_driver(
            &Id::new(3, "roughness"),
            Some(Driver::new("clamp(2 * width, 0, 1)").with_variable("width", radius)),
        )
        .unwrap();
    let mut images = vec![];
    for frame in [37, 61] {
        app.graph.seek(frame);
        for pass in 0..3 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(WIDTH as f32, HEIGHT as f32),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            let img = readback(&state, &ctx, output);
            if pass == 2 {
                images.push(img);
            }
        }
    }
    let changed = (100..385)
        .flat_map(|y| (200..800).map(move |x| (x, y)))
        .filter(|&(x, y)| images[0].get_pixel(x, y) != images[1].get_pixel(x, y))
        .count();
    assert!(
        changed > 5000,
        "Driver did not update geometry in the viewport"
    );
    let path = std::path::Path::new("target/Driver-Editor.uv");
    app.write_project_copy(path).unwrap();
    let saved = Studio::read_project(path).unwrap();
    assert_eq!(saved.graph, app.graph);
    assert!(saved.has_panel(Editor::Drivers));
    images[1].save("target/Driver-Editor.png").unwrap();
}

#[test]
#[ignore = "requires a Vulkan device"]
fn parameter_links_capture() {
    use crate::{Studio, graph::Kind};
    use eframe::App;
    use uv3d::parameters::ParameterRef;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        selected: vec![1],
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    app.show_timeline();
    // Workbench geometry changes here can only come from the link. The
    // animation itself is on an independent, invisible controller.
    let g = &mut app.graph;
    let control = g.add(Kind::Transform(Default::default()), None);
    let controller = g.get_mut(control).unwrap();
    controller.visible = false;
    controller.name = "Pulse".into();
    controller.position = [245., 0.];
    let timeline = g.add(Kind::Timeline, None);
    g.get_mut(timeline).unwrap().position = [245., 240.];
    for (frame, x) in [(1, 0.12), (63, 0.42), (125, 0.12), (187, 0.42), (250, 0.12)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(control).unwrap().kind else {
            unreachable!()
        };
        t.translation[0] = x;
        assert!(g.key_node(control, Some("translation_x"), false));
    }
    let target = ParameterRef::new(1, "tube_radius");
    g.bind_parameter(&target, Some(ParameterRef::new(control, "translation_x")))
        .unwrap();
    g.bind_parameter(&ParameterRef::new(3, "roughness"), Some(target))
        .unwrap();
    let mut images = vec![];
    for frame in [1, 63] {
        app.graph.seek(frame);
        for pass in 0..3 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(WIDTH as f32, HEIGHT as f32),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            let img = readback(&state, &ctx, output);
            if pass == 2 {
                images.push(img);
            }
        }
    }
    let changed = (100..385)
        .flat_map(|y| (200..800).map(move |x| (x, y)))
        .filter(|&(x, y)| images[0].get_pixel(x, y) != images[1].get_pixel(x, y))
        .count();
    assert!(changed > 5000, "Linked geometry failed to update");
    let path = std::path::Path::new("target/Parameter-Links.uv");
    app.write_project_copy(path).unwrap();
    let saved = Studio::read_project(path).unwrap();
    assert_eq!(saved.graph, app.graph);
    images[1].save("target/Parameter-Links.png").unwrap();
}

#[test]
#[ignore = "requires a Vulkan device"]
fn graph_editor_capture() {
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = crate::timeline::tests::graph_editor_example();
    app.gpu = state.adapter.get_info().name;
    app.camera.select_engine(workbench::Engine::Eevee);
    let mut images = vec![];
    for frame in [25, 49] {
        app.graph.seek(frame);
        for pass in 0..3 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(WIDTH as f32, HEIGHT as f32),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            let img = readback(&state, &ctx, output);
            if pass == 2 {
                images.push(img);
            }
        }
    }
    let changed = (100..385)
        .flat_map(|y| (200..800).map(move |x| (x, y)))
        .filter(|&(x, y)| images[0].get_pixel(x, y) != images[1].get_pixel(x, y))
        .count();
    assert!(changed > 5000);
    images[1].save("target/Graph-Editor.png").unwrap();
    let path = std::path::Path::new("target/Graph-Editor.uv");
    app.write_project_copy(path).unwrap();
    let saved = crate::Studio::read_project(path).unwrap();
    assert_eq!(saved.graph, app.graph);
    assert!(saved.has_panel(crate::Editor::Curves));

    // Exercise the real key transform preview while rendering the scene.
    let plot = ctx
        .read_response(egui::Id::unique("curve plot"))
        .unwrap()
        .rect;
    let mouse = plot.center() + egui::vec2(260., -60.);
    for (pass, key) in [
        Some(egui::Key::A),
        Some(egui::Key::S),
        Some(egui::Key::X),
        None,
        Some(egui::Key::Escape),
    ]
    .into_iter()
    .enumerate()
    {
        let mut events = vec![egui::Event::PointerMoved(mouse)];
        if let Some(key) = key {
            for pressed in [true, false] {
                events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        } else {
            events.push(egui::Event::Text("0.75".into()));
        }
        let output = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32),
                )),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
        );
        let img = readback(&state, &ctx, output);
        if pass == 3 {
            assert!(app.transforming_keys());
            assert_ne!(saved.graph, app.graph);
            img.save("target/Scale-Keys.png").unwrap();
        }
    }
    assert!(!app.transforming_keys());
    assert_eq!(saved.graph, app.graph);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn performance_compute_matches_cpu() {
    use crate::modifiers;
    let state = setup();
    modifiers::setup(Some(&state), true, 128 * 1024 * 1024);
    assert!(modifiers::available());
    let count = 131072usize;
    let matrix = Mat4::from_translation(Vec3::new(1., 2., -3.));
    let out = modifiers::transform(matrix, count, || vec![[1., 1., 1., 0.25]; count]).unwrap();
    assert_eq!(out[count - 1], [1.25, 1.5, 0.25]);
    let points: Vec<_> = (0..count).map(|i| Vec3::splat((i % 2) as f32)).collect();
    let ids: Vec<_> = (0..count as u32).collect();
    let offsets: Vec<_> = (0..=count).collect();
    let edges: Vec<_> = ids.iter().map(|&i| i ^ 1).collect();
    let out = modifiers::smooth(
        &points,
        &offsets,
        &edges,
        &ids,
        &vec![0.25; count],
        [true, false, true],
        2,
    )
    .unwrap();
    assert_eq!(out[0], [0.375, 0., 0.375]);
    assert_eq!(out[count - 1], [0.625, 1., 0.625]);
    assert_eq!(modifiers::setup(Some(&state), true, 1024), 2);
    assert!(modifiers::transform(matrix, count, || unreachable!()).is_none());
    modifiers::setup(None, false, 0);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn performance_capture() {
    use crate::{
        Editor, Studio,
        graph::Kind,
        modeling::{Process, SmoothMesh},
    };
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    app.toggle_animation_panel(Editor::Profiler);
    let smooth = app.graph.add(
        Kind::SmoothMesh(SmoothMesh {
            iterations: 18,
            ..Default::default()
        }),
        Some(2),
    );
    let cache = app
        .graph
        .add(Kind::Process(Process::Cache { frozen: None }), Some(3));
    app.selected = vec![cache];
    app.graph.timeline.start = 1;
    app.graph.timeline.end = 24;
    app.graph.seek(1);
    assert!(app.graph.key_node(1, Some("radius"), false));
    app.graph.seek(24);
    if let Kind::Source(crate::geometry::Primitive::Tube(t)) =
        &mut app.graph.get_mut(1).unwrap().kind
    {
        t.radius = 2.1;
    }
    assert!(app.graph.key_node(1, Some("radius"), false));
    app.graph.seek(1);
    app.camera.select_engine(workbench::Engine::Eevee);
    crate::modifiers::setup(Some(&state), true, 1024 * 1024 * 1024);
    for pass in 0..52 {
        app.performance.measure_views(&state);
        app.graph.seek(1 + pass % 24);
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32),
                )),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
        );
        let img = readback(&state, &ctx, output);
        if pass == 51 {
            img.save("target/Performance.png").unwrap();
        }
    }
    app.graph.seek(1);
    assert!(
        app.graph
            .models
            .profile()
            .iter()
            .any(|r| r.0 == smooth && r.1 > 0)
    );
    assert!(crate::modifiers::setup(Some(&state), true, 1024 * 1024 * 1024) > 0);
    let (used, _) = trim_views(&state, u64::MAX);
    assert!(used > 0);
    assert!(trim_views(&state, 0).1 > 0);
    crate::modifiers::setup(None, false, 0);
    let path = std::path::Path::new("target/Performance.uv");
    app.write_project_copy(path).unwrap();
    let saved = Studio::read_project(path).unwrap();
    assert!(saved.has_panel(Editor::Profiler));
    assert_eq!(saved.graph, app.graph);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn merge_timeline_capture() {
    use crate::{Studio, graph::Kind};
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut app = Studio {
        gpu: state.adapter.get_info().name,
        ..Default::default()
    };
    app.camera.select_engine(workbench::Engine::Eevee);
    app.show_timeline();
    let g = &mut app.graph;
    g.timeline.end = 121;
    let orbit = g.add(Kind::Timeline, None);
    g.rename(orbit, "Orbit");
    g.get_mut(orbit).unwrap().position = [240., 0.];
    for (frame, angle) in [(1, 0.), (31, 90.), (61, 180.), (91, 270.), (121, 360.)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.rotation[2] = angle;
        assert!(g.key_node(2, Some("Rotation Z"), false));
    }
    let sway = g.add(Kind::Timeline, None);
    g.rename(sway, "Sway");
    g.get_mut(sway).unwrap().position = [480., 0.];
    for (frame, angle) in [(1, 0.), (31, 40.), (61, 0.), (91, -40.), (121, 0.)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.rotation[0] = angle;
        t.rotation[2] = angle * 0.3;
        assert!(g.key_node(2, Some("Rotation X"), false));
        assert!(g.key_node(2, Some("Rotation Z"), false));
    }
    let merge = g.add_from_selection(Kind::MergeTimeline(vec![]), &[orbit, sway]);
    g.get_mut(merge).unwrap().position = [360., 130.];
    app.selected = vec![merge];
    g.seek(31);
    assert_eq!(g.timeline.active_id(), Some(merge));
    let Kind::Transform(t) = &g.get(2).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(t.rotation, [40., 0., 102.]);
    let capture = |app: &mut Studio, name: &str| {
        for pass in 0..5 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(WIDTH as f32, HEIGHT as f32),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            let img = readback(&state, &ctx, output);
            if pass == 4 {
                img.save(format!("target/{name}.png")).unwrap();
            }
        }
        let path = std::path::PathBuf::from(format!("target/{name}.uv"));
        app.write_project_copy(&path).unwrap();
        let saved = Studio::read_project(&path).unwrap();
        assert_eq!(saved.graph, app.graph);
        assert_eq!(saved.graph.timeline.editing_id(), Some(sway));
    };
    capture(&mut app, "Merge-Timeline");

    // Keep the original static merge example, and demonstrate a complete
    // crossfade on the same pair of source animations.
    for (frame, a, b) in [(1, 1., 0.), (61, 0., 1.), (121, 1., 0.)] {
        app.graph.seek(frame);
        let Kind::MergeTimeline(layers) = &mut app.graph.get_mut(merge).unwrap().kind else {
            unreachable!()
        };
        layers[0].weight = a;
        layers[1].weight = b;
        assert!(app.graph.key_node(merge, None, false));
    }
    app.graph.seek(31);
    let Kind::Transform(t) = &app.graph.get(2).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(t.rotation, [20., 0., 51.]);
    capture(&mut app, "Timeline-Crossfade");

    // At project frame 31 the same crossfade now combines frames 61 and 16.
    let Kind::MergeTimeline(layers) = &mut app.graph.get_mut(merge).unwrap().kind else {
        unreachable!()
    };
    layers[0].timing.scale = 0.5;
    layers[1].timing.offset = 15;
    app.graph.refresh_merge(merge);
    let Kind::Transform(t) = &app.graph.get(2).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(t.rotation, [10., 0., 93.]);
    capture(&mut app, "Timeline-Retime");
}

#[test]
#[ignore = "requires a Vulkan device"]
fn constraint_capture() {
    use crate::{
        Studio,
        graph::{Constraint, ConstraintKind, Kind, Transform},
    };
    let mut app = Studio::default();
    app.camera.select_engine(workbench::Engine::Eevee);
    app.show_timeline();
    let g = &mut app.graph;
    g.timeline.end = 97;
    g.rename(2, "Moving knot");
    let mut bounds = Constraint::new(ConstraintKind::LimitLocation);
    bounds.axes = [false, false, true];
    bounds.min[2] = -1.;
    bounds.max[2] = 1.4;
    let limit = g.add(Kind::Constraint(bounds), Some(2));
    let bone = g.add(
        Kind::Bone(Transform {
            pivot: [-2.7, 0., 0.],
            scale: [2.8; 3],
            ..Default::default()
        }),
        None,
    );
    g.rename(bone, "Pointer");
    let track = g.add_from_selection(
        Kind::Constraint(Constraint::new(ConstraintKind::DampedTrack)),
        &[2, bone],
    );
    for (frame, z) in [(1, 0.), (25, 2.), (49, 0.), (73, -1.6), (97, 0.)] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.translation = [1.65, 0., z];
        t.scale = [0.57; 3];
        assert!(g.key_node(2, Some("translation_z"), false));
    }
    for (id, pos) in [
        (1, [0., 0.]),
        (limit, [235., 0.]),
        (2, [108., 78.]),
        (3, [0., 156.]),
        (track, [260., 156.]),
        (bone, [196., 234.]),
    ] {
        g.get_mut(id).unwrap().position = pos;
    }
    g.seek(25);
    let direction = g.bone_space(Some(bone), &[]).rotation * glam::Vec3::Y;
    assert!(direction.abs_diff_eq(glam::Vec3::new(4.35, 0., 1.4).normalize(), 1e-5));
    app.selected = vec![track];
    let mut saved = save_constraint_example(app, "Constraints");
    saved.graph.seek(73);
    assert!((saved.graph.evaluate_node(3).parts[0].model.w_axis.z + 1.).abs() < 1e-6);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn ik_constraint_capture() {
    use crate::{
        Studio,
        geometry::{Primitive, Tube},
        graph::{Constraint, ConstraintKind, Kind, Transform},
    };
    let mut app = Studio::default();
    app.camera.select_engine(workbench::Engine::Eevee);
    app.show_timeline();
    let g = &mut app.graph;
    g.timeline.end = 97;
    g.get_mut(1).unwrap().kind = Kind::Source(Primitive::Tube(Tube::TORUS));
    g.rename(1, "Goal ring");
    g.rename(2, "Hand target");
    let Kind::Material(mat) = &mut g.get_mut(3).unwrap().kind else {
        unreachable!()
    };
    mat.color = [255, 170, 72];
    let shoulder = g.add(
        Kind::Bone(Transform {
            pivot: [-1.8, 0., -0.8],
            scale: [2.; 3],
            ..Default::default()
        }),
        None,
    );
    g.rename(shoulder, "Upper arm");
    let elbow = g.add(
        Kind::Bone(Transform {
            pivot: [0., 1., 0.],
            ..Default::default()
        }),
        Some(shoulder),
    );
    g.rename(elbow, "Forearm");
    let pole = g.add(
        Kind::Transform(Transform {
            translation: [-1.8, 0., 3.],
            ..Default::default()
        }),
        None,
    );
    g.rename(pole, "Elbow pole");
    let ik = g.add_from_selection(
        Kind::Constraint(Constraint::new(ConstraintKind::Ik)),
        &[2, pole, elbow],
    );
    for (frame, x, z) in [
        (1, 1.35, 0.1),
        (25, 0.45, 1.45),
        (49, 1.8, 0.35),
        (73, 0.55, -0.9),
        (97, 1.35, 0.1),
    ] {
        g.seek(frame);
        let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind else {
            unreachable!()
        };
        t.translation = [x, 0., z];
        t.scale = [0.2; 3];
        t.rotation[0] = 75.;
        for path in ["translation_x", "translation_z"] {
            assert!(g.key_node(2, Some(path), false));
        }
    }
    for (id, pos) in [
        (1, [170., 0.]),
        (2, [170., 72.]),
        (3, [0., 146.]),
        (pole, [438., 72.]),
        (shoulder, [550., 146.]),
        (ik, [277., 146.]),
        (elbow, [362., 220.]),
    ] {
        g.get_mut(id).unwrap().position = pos;
    }
    g.seek(1);
    app.selected = vec![ik];
    let mut saved = save_constraint_example(app, "IK");
    for frame in 1..=97 {
        saved.graph.seek(frame);
        let hand = saved
            .graph
            .bone_space(Some(elbow), &[])
            .matrix
            .transform_point3(glam::Vec3::Y);
        let goal = saved.graph.evaluate_node(3).parts[0]
            .model
            .w_axis
            .truncate();
        assert!(
            hand.abs_diff_eq(goal, 1e-4),
            "frame {frame}: {hand:?} should reach {goal:?}"
        );
    }

    // Take over the moving hand with FK, bend the forearm, then hand the
    // arm back to IK. Both switches must survive saving and scrubbing.
    use crate::graph::SnapMode;
    let g = &mut saved.graph;
    let matrices =
        |g: &crate::Graph| [shoulder, elbow].map(|id| g.bone_space(Some(id), &[]).matrix);
    g.seek(25);
    let fk = matrices(g);
    g.snap_ik(ik, SnapMode::Fk, true).unwrap();
    g.seek(49);
    let Kind::Bone(bone) = &mut g.get_mut(elbow).unwrap().kind else {
        unreachable!()
    };
    bone.rotation[0] += 28.;
    assert!(g.key_node(elbow, Some("rotation_x"), false));
    let matched = matrices(g);
    g.snap_ik(ik, SnapMode::Ik, true).unwrap();
    g.seek(25);
    let mut switched = save_constraint_example(saved, "IK-FK");
    for (frame, expected) in [(49, matched), (25, fk)] {
        switched.graph.seek(frame);
        for (now, before) in matrices(&switched.graph).into_iter().zip(expected) {
            assert!(now.abs_diff_eq(before, 1e-4));
        }
    }
}

pub(crate) fn save_constraint_example(mut app: crate::Studio, name: &str) -> crate::Studio {
    use eframe::App;
    let state = setup();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    app.gpu = state.adapter.get_info().name;
    for pass in 0..5 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32),
                )),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
        );
        let img = readback(&state, &ctx, output);
        if pass == 4 {
            img.save(format!("target/{name}.png")).unwrap();
        }
    }
    let path = std::path::PathBuf::from(format!("target/{name}.uv"));
    app.write_project_copy(&path).unwrap();
    let saved = crate::Studio::read_project(&path).unwrap();
    assert_eq!(saved.graph, app.graph);
    saved
}
