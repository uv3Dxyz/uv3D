//! Native material pipelines share the viewport bindings, depth and overlays.
//! Numerical edits only change a storage buffer. Rebuild the shader when
//! the connected operations change, and reuse image uploads across edits.
use super::*;
use crate::material::native::{Frame, MAX_IMAGES, Program};
use std::collections::VecDeque;

pub(super) struct Pipelines {
    format: TextureFormat,
    layout: PipelineLayout,
    inputs: BindGroupLayout,
    empty: TextureView,
    recent: VecDeque<(Arc<str>, RenderPipeline)>,
}

pub(super) struct Bindings {
    pub pipeline: RenderPipeline,
    pub group: BindGroup,
    data: Buffer,
    program: Arc<Program>,
    images: Vec<Option<(Arc<texture::Image>, TextureView)>>,
}

impl Bindings {
    pub(super) fn bytes(&self) -> u64 {
        self.data.size()
            + self
                .images
                .iter()
                .flatten()
                .map(|(img, _)| img.bytes())
                .sum::<u64>()
    }
}

impl Pipelines {
    pub fn new(
        device: &Device,
        format: TextureFormat,
        scene: &BindGroupLayout,
        passes: &BindGroupLayout,
        image: &BindGroupLayout,
    ) -> Self {
        let mut entries = vec![];
        for binding in 0..MAX_IMAGES as u32 + 2 {
            entries.push(BindGroupLayoutEntry {
                binding,
                visibility: ShaderStages::FRAGMENT,
                ty: if binding < 2 {
                    BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    }
                } else {
                    BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    }
                },
                count: None,
            });
        }
        let inputs = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Material graph inputs"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Material graph pipeline"),
            bind_group_layouts: &[Some(scene), Some(passes), Some(image), Some(&inputs)],
            immediate_size: 0,
        });
        let empty = device
            .create_texture(&TextureDescriptor {
                label: Some("Unused material map"),
                size: Extent3d::default(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..Default::default()
            });
        Self {
            format,
            layout,
            inputs,
            empty,
            recent: VecDeque::new(),
        }
    }

    fn pipeline(&mut self, device: &Device, program: &Program) -> RenderPipeline {
        if let Some(i) = self
            .recent
            .iter()
            .position(|(text, _)| text == &program.source)
        {
            let hit = self.recent.remove(i).unwrap();
            let pipeline = hit.1.clone();
            self.recent.push_front(hit);
            return pipeline;
        }
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Native material graph"),
            source: ShaderSource::Wgsl(program.source.as_ref().into()),
        });
        let mut target: ColorTargetState = self.format.into();
        target.blend = Some(BlendState::ALPHA_BLENDING);
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Native material graph"),
            layout: Some(&self.layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("mesh_vs"),
                buffers: &[Some(vertex_layout(VertexStepMode::Vertex))],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("solid_fs"),
                targets: &[Some(target)],
                compilation_options: Default::default(),
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: DepthBiasState {
                    constant: 2,
                    slope_scale: 1.,
                    clamp: 0.,
                },
            }),
            multisample: MultisampleState {
                count: u32::from(SAMPLES),
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        self.recent
            .push_front((program.source.clone(), pipeline.clone()));
        self.recent.truncate(12);
        pipeline
    }

    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        cached: &mut Option<Bindings>,
        frame: Option<&Frame>,
    ) {
        let Some(frame) = frame else {
            *cached = None;
            return;
        };
        let program = &frame.program;
        let bytes = bytemuck::cast_slice(&program.values);
        if let Some(last) = cached
            && last.images.len() == frame.images.len()
            && last
                .images
                .iter()
                .zip(&frame.images)
                .all(|(a, b)| match (a, b) {
                    (None, None) => true,
                    (Some((a, _)), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                })
            && last.data.size() >= bytes.len() as u64
        {
            if !Arc::ptr_eq(&last.program, program) {
                if last.program.source != program.source {
                    last.pipeline = self.pipeline(device, program);
                }
                if last.program.values != program.values {
                    queue.write_buffer(&last.data, 0, bytes);
                }
                last.program = program.clone();
            }
            return;
        }
        let pipeline = self.pipeline(device, program);
        let data = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Material values"),
            contents: bytes,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        });
        let mut tiles = vec![0u32; (texture::TILES * frame.images.len()).max(1)];
        let images: Vec<_> = frame
            .images
            .iter()
            .enumerate()
            .map(|(i, image)| {
                let image = image.as_ref()?;
                texture::tile_indices(image, &mut tiles[i * texture::TILES..]);
                let view = cached
                    .as_ref()
                    .and_then(|b| {
                        b.images
                            .iter()
                            .flatten()
                            .find(|(old, _)| Arc::ptr_eq(old, image))
                    })
                    .map_or_else(
                        || texture::array_view(device, queue, image),
                        |(_, view)| view.clone(),
                    );
                Some((image.clone(), view))
            })
            .collect();
        let indices = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Material UDIM indices"),
            contents: bytemuck::cast_slice(&tiles),
            usage: BufferUsages::STORAGE,
        });
        let mut entries = vec![
            BindGroupEntry {
                binding: 0,
                resource: data.as_entire_binding(),
            },
            BindGroupEntry {
                binding: 1,
                resource: indices.as_entire_binding(),
            },
        ];
        for i in 0..MAX_IMAGES {
            let view = images
                .get(i)
                .and_then(Option::as_ref)
                .map_or(&self.empty, |(_, v)| v);
            entries.push(BindGroupEntry {
                binding: i as u32 + 2,
                resource: BindingResource::TextureView(view),
            });
        }
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Material inputs"),
            layout: &self.inputs,
            entries: &entries,
        });
        *cached = Some(Bindings {
            pipeline,
            group,
            data,
            images,
            program: program.clone(),
        });
    }
}
