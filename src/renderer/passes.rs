//! Optional single-sample Workbench passes. The main viewport retains its
//! four-sample depth buffer for selection, wires and the sculpt reference.
use super::*;

const SHADOW_SIZE: u32 = 2048;
const SURFACE: TextureFormat = TextureFormat::Rg32Uint;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;

// Bounds are local to the uploaded mesh. Camera motion and object transforms
// only visit the boxes, never the dense vertex buffer.
#[derive(Default)]
pub(super) struct Bounds {
    boxes: Vec<(Vec3, Vec3)>,
    models: Vec<[[f32; 4]; 4]>,
    sun: Option<Vec3>,
    projection: Mat4,
}

impl Bounds {
    fn new(vertices: &[Vertex]) -> Self {
        let mut bounds = Self::default();
        bounds.include(vertices);
        bounds
    }

    pub(super) fn invalidate(&mut self) {
        self.sun = None;
    }

    pub(super) fn include(&mut self, vertices: &[Vertex]) {
        for v in vertices {
            let i = v.part as usize;
            if self.boxes.len() <= i {
                self.boxes.resize(
                    i + 1,
                    (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                );
            }
            let p = Vec3::from(v.position);
            let (lo, hi) = &mut self.boxes[i];
            *lo = lo.min(p);
            *hi = hi.max(p);
        }
    }

    // Keep the map across camera moves and material changes. A mesh upload
    // creates fresh bounds and a live sculpt page invalidates the sun key.
    fn update(&mut self, parts: &[PartUniforms], sun: Vec3) -> bool {
        if self.sun == Some(sun) && self.models.iter().eq(parts.iter().map(|p| &p.model)) {
            return false;
        }
        self.sun = Some(sun);
        self.models.clear();
        self.models.extend(parts.iter().map(|p| p.model));
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        let light = Mat4::look_to_rh(Vec3::ZERO, -sun, Vec3::Z);
        for (&(lo, hi), part) in self.boxes.iter().zip(parts) {
            if !lo.is_finite() {
                continue;
            }
            let model = light * Mat4::from_cols_array_2d(&part.model);
            let center = model.transform_point3(lo.midpoint(hi));
            let half = (hi - lo) * 0.5;
            let extent = model.x_axis.truncate().abs() * half.x
                + model.y_axis.truncate().abs() * half.y
                + model.z_axis.truncate().abs() * half.z;
            min = min.min(center - extent);
            max = max.max(center + extent);
        }
        let center = min.midpoint(max);
        let radius = ((max - min).max_element() * 0.51).max(0.00001);
        self.projection = Mat4::orthographic_rh(-radius, radius, -radius, radius, -radius, radius)
            * Mat4::from_translation(-center)
            * light;
        true
    }
}

pub(super) struct Passes {
    pub layout: BindGroupLayout,
    sampler: Sampler,
    surface: RenderPipeline,
    shadow: RenderPipeline,
}

#[test]
fn shadow_cache_tracks_models_sun_and_live_edits() {
    use bytemuck::Zeroable;
    let mesh = Mesh::join(&[Primitive::CUBE]);
    let mut bounds = Bounds::new(&mesh.vertices);
    let mut part = PartUniforms {
        model: Mat4::IDENTITY.to_cols_array_2d(),
        ..PartUniforms::zeroed()
    };
    let sun = Vec3::new(0.5, -0.5, 0.7).normalize();
    assert!(bounds.update(&[part], sun));
    part.color = [0.5; 4];
    part.clip_from_local = Mat4::from_rotation_x(0.6).to_cols_array_2d();
    assert!(!bounds.update(&[part], sun));
    part.model = Mat4::from_translation(Vec3::X).to_cols_array_2d();
    assert!(bounds.update(&[part], sun));
    assert!(bounds.update(&[part], -sun));
    bounds.invalidate();
    assert!(bounds.update(&[part], -sun));
    for v in mesh.vertices {
        let p = bounds
            .projection
            .transform_point3(Vec3::from(v.position) + Vec3::X);
        assert!(p.x.abs() < 1. && p.y.abs() < 1. && (0.0..=1.).contains(&p.z));
    }
}

impl Passes {
    pub fn new(device: &Device, shader: &ShaderModule, layout: &PipelineLayout) -> Self {
        let texture = |binding, sample_type| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type,
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let inputs = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Workbench surface and shadow inputs"),
            entries: &[
                texture(0, TextureSampleType::Uint),
                texture(1, TextureSampleType::Depth),
                texture(2, TextureSampleType::Depth),
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Workbench shadow filter"),
            compare: Some(CompareFunction::LessEqual),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let targets = [Some(SURFACE.into())];
        let pipeline = |shadow: bool| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(if shadow {
                    "Workbench shadow"
                } else {
                    "Workbench normals and IDs"
                }),
                layout: Some(layout),
                vertex: VertexState {
                    module: shader,
                    entry_point: Some(if shadow { "shadow_vs" } else { "mesh_vs" }),
                    buffers: &[Some(vertex_layout(VertexStepMode::Vertex))],
                    compilation_options: Default::default(),
                },
                fragment: (!shadow).then_some(FragmentState {
                    module: shader,
                    entry_point: Some("surface_fs"),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: if shadow {
                        DepthBiasState {
                            constant: 2,
                            slope_scale: 1.6,
                            clamp: 0.,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            layout: inputs,
            sampler,
            surface: pipeline(false),
            shadow: pipeline(true),
        }
    }
}

pub(super) struct Targets {
    size: [u32; 2],
    shadow_size: u32,
    surface: TextureView,
    depth: TextureView,
    shadow: TextureView,
    pub group: BindGroup,
}

impl Targets {
    pub(super) fn bytes(&self) -> u64 {
        // RG32Uint normals and IDs, Depth32Float surface and shadow depth.
        self.size[0] as u64 * self.size[1] as u64 * 12 + (self.shadow_size as u64).pow(2) * 4
    }
    fn new(device: &Device, passes: &Passes, size: [u32; 2], shadow_size: u32) -> Self {
        // Disabled inputs use a single texel to keep the solid pipeline shared.
        let make = |label, format, [width, height]: [u32; 2]| {
            device
                .create_texture(&TextureDescriptor {
                    label: Some(label),
                    size: Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let surface = make("Workbench packed normals and object IDs", SURFACE, size);
        let depth = make("Workbench surface depth", DEPTH, size);
        let shadow = make("Workbench shadow depth", DEPTH, [shadow_size; 2]);
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Workbench inputs"),
            layout: &passes.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&surface),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(&depth),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(&shadow),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::Sampler(&passes.sampler),
                },
            ],
        });
        Self {
            size,
            shadow_size,
            surface,
            depth,
            shadow,
            group,
        }
    }
}

impl ViewBuffers {
    pub(super) fn prepare_effects(
        &mut self,
        device: &Device,
        encoder: &mut CommandEncoder,
        passes: &Passes,
        draw: &Draw,
        pixels_per_point: f32,
        uniforms: &mut Uniforms,
    ) {
        let settings = &mut uniforms.workbench;
        let surface = draw.nodes.as_ref().is_some_and(|f| f.program.screen)
            || settings.engine[3] > 0.
            || settings.detail[0] > 0.
            || settings.detail[1] > 0.
            || settings.outline[3] > 0.;
        let shadow = settings.sun[3] > 0.;
        let limit = device.limits().max_texture_dimension_2d;
        let size = if surface {
            [draw.size.x, draw.size.y]
                .map(|v| ((v * pixels_per_point).round() as u32).clamp(1, limit))
        } else {
            [1; 2]
        };
        let shadow_size = if shadow { SHADOW_SIZE.min(limit) } else { 1 };
        let recreated = self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != size || t.shadow_size != shadow_size);
        if recreated {
            self.targets = Some(Targets::new(device, passes, size, shadow_size));
        }
        let targets = self.targets.as_ref().unwrap();
        let Some(mesh) = &mut self.mesh else { return };
        let mut render_shadow = false;
        if shadow {
            let bounds = mesh.bounds.get_or_insert_with(|| match &draw.live {
                Some(live) => Bounds::new(&live.read().unwrap().mesh.vertices),
                None => Bounds::new(&mesh.mesh.vertices),
            });
            render_shadow =
                bounds.update(&draw.parts, Vec3::from_slice(&settings.sun)) || recreated;
            settings.light_matrix = bounds.projection.to_cols_array_2d();
        } else {
            mesh.bounds = None;
        }
        let mut render = |pipeline: &RenderPipeline, depth: &TextureView, colors: &[_]| {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Workbench prepass"),
                color_attachments: colors,
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.triangles.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.triangle_indices, 0, 0..1);
        };
        if render_shadow {
            render(&passes.shadow, &targets.shadow, &[]);
        }
        if surface {
            render(
                &passes.surface,
                &targets.depth,
                &[Some(RenderPassColorAttachment {
                    view: &targets.surface,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
            );
        }
    }
}
