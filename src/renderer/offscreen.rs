//! Offscreen Vulkan target shared by final rendering and GPU tests.
use super::*;

pub(crate) fn setup() -> Result<RenderState, String> {
    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = Backends::VULKAN;
    let instance = Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|e| e.to_string())?;
    let mut device_desc = DeviceDescriptor::default();
    device_desc.required_limits.max_buffer_size =
        adapter.limits().max_buffer_size.min(CORNER_LIMIT);
    let (device, queue) =
        pollster::block_on(adapter.request_device(&device_desc)).map_err(|e| e.to_string())?;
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
    Ok(state)
}

pub(crate) fn readback(
    state: &RenderState,
    ctx: &egui::Context,
    mut output: egui::FullOutput,
    [width, height]: [u32; 2],
) -> Result<image::RgbaImage, String> {
    let stride = (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [width, height],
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

    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = |format, samples| {
        device.create_texture(&TextureDescriptor {
            label: Some("Render attachment"),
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
                        load: LoadOp::Clear(Color::TRANSPARENT),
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
        size: u64::from(stride * height),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        resolved.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        size,
    );
    state
        .queue
        .submit(commands.into_iter().chain([encoder.finish()]));

    for id in &output.textures_delta.free {
        renderer.free_texture(id);
    }
    output.textures_delta.clear();
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let mut image = image::RgbaImage::new(width, height);
    for (row, src) in image
        .chunks_exact_mut(width as usize * 4)
        .zip(data.chunks_exact(stride as usize))
    {
        row.copy_from_slice(&src[..row.len()]);
    }
    Ok(image)
}
