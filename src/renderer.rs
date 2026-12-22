use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, RenderState},
};
use glam::{Mat4, Vec3};
use std::sync::Arc;
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    *,
};

use crate::{
    geometry::{Mesh, Primitive, Vertex, splines::Spline},
    graph::{Element, NodeId, Scene},
};

pub const SAMPLES: u16 = 4;
pub const DEPTH_BITS: u8 = 32;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    inverse: [[f32; 4]; 4],
    eye: [f32; 4],
    settings: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PartUniforms {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
    color: [f32; 4],
    settings: [f32; 4],
}

type Splines = Vec<(u32, Arc<Spline>)>;

struct Draw {
    splines: Splines,
    uniforms: Uniforms,
    mesh: Arc<Mesh>,
    parts: Vec<PartUniforms>,
    xray: bool,
    wire: bool,
    outline: bool,
    domain: Option<Element>,
}

pub struct Display<'a> {
    pub view_proj: Mat4,
    pub eye: Vec3,
    pub grid: bool,
    pub xray: bool,
    pub wire: bool,
    pub selected: &'a [NodeId],
    pub edit: Option<NodeId>,
    pub domain: Option<Element>,
}

pub fn paint(
    painter: &egui::Painter,
    rect: egui::Rect,
    scene: &Scene,
    mesh: Arc<Mesh>,
    display: Display<'_>,
) {
    let Display {
        view_proj,
        eye,
        grid,
        xray,
        wire,
        selected,
        edit,
        domain,
    } = display;
    let uniforms = Uniforms {
        view_proj: view_proj.to_cols_array_2d(),
        inverse: view_proj.inverse().to_cols_array_2d(),
        eye: eye.extend(if xray { 0.42 } else { 1. }).to_array(),
        settings: [
            grid as u8 as f32,
            wire as u8 as f32,
            2. / rect.width(),
            2. / rect.height(),
        ],
    };
    let mut outline = false;
    let mut splines = Vec::new();
    let mut parts: Vec<_> = scene
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if let Some(s) = &part.spline {
                splines.push((index as u32, s.clone()));
            }
            let mat = part.material;
            let [r, g, b] = mat.color.map(|c| c as f32 / 255.);
            let smooth = mat.smooth && !matches!(part.shape, Primitive::Cube { .. });
            let mode = if edit == Some(part.owner) {
                2.
            } else if selected.contains(&part.owner) {
                outline = true;
                1.
            } else {
                0.
            };
            PartUniforms {
                model: part.model.to_cols_array_2d(),
                normal: part.model.inverse().transpose().to_cols_array_2d(),
                color: [r, g, b, mat.metallic],
                settings: [
                    mat.roughness,
                    if part.spline.is_some() {
                        2.
                    } else {
                        smooth as u8 as f32
                    },
                    mode,
                    part.model.determinant().signum(),
                ],
            }
        })
        .collect();
    for (index, part) in scene.parts.iter().enumerate() {
        for span in part.material_ranges.iter() {
            let mut uniform = parts[index];
            let mat = span.material;
            let [r, g, b] = mat.color.map(|c| c as f32 / 255.);
            uniform.color = [r, g, b, mat.metallic];
            uniform.settings[0] = mat.roughness;
            uniform.settings[1] = mat.smooth as u8 as f32;
            parts.push(uniform);
        }
    }
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Draw {
            splines,
            uniforms,
            mesh,
            parts,
            xray,
            wire: wire || edit.is_some(),
            outline,
            domain,
        },
    ));
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Segment {
    start: [f32; 3],
    end: [f32; 3],
    part: u32,
    weights: [f32; 2],
    colors: [[u8; 4]; 2],
}

// Curves use the same depth-tested screen-space strips as selected edges.
// Keep the sampled geometry on the GPU across camera and object motion.
fn line_segments(mesh: &Mesh, splines: &Splines) -> Vec<Segment> {
    let mut lines = Vec::new();
    for &edge in mesh.loose.iter() {
        let [a, b] = mesh.edges.as_chunks::<2>().0[edge].map(|v| mesh.vertices[v as usize]);
        if splines
            .binary_search_by_key(&a.part, |(part, _)| *part)
            .is_ok()
        {
            continue;
        }
        lines.push(Segment {
            start: a.position,
            end: b.position,
            part: a.material_part,
            colors: [a.preview, b.preview],
            weights: if a.weight >= 0. {
                [a.weight, b.weight]
            } else {
                [-3.; 2]
            },
        });
    }
    for &(part, ref spline) in splines {
        let first = mesh.vertices.partition_point(|v| v.part < part);
        let last = mesh.vertices.partition_point(|v| v.part <= part);
        let vertices = &mesh.vertices[first..last];
        if vertices.len() != spline.points.len() {
            continue;
        }
        let controls = vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect::<Vec<_>>();
        let path = spline.sample(&controls);
        let weighted = vertices[0].weight >= 0.;
        let weights = weighted.then(|| spline.sample_weights(vertices));
        let colors = (vertices[0].preview[3] != 0).then(|| {
            [0, 1, 2].map(|channel| {
                spline.sample_field(vertices.iter().map(|p| p.preview[channel] as f32))
            })
        });
        let tint = |i: usize| {
            colors.as_ref().map_or([0; 4], |rgb| {
                [rgb[0][i] as u8, rgb[1][i] as u8, rgb[2][i] as u8, 255]
            })
        };
        let selected = vertices.iter().all(|v| v.selected != 0);
        let mut append = |weight: f32, values: Option<&Vec<f32>>| {
            lines.extend(path.windows(2).enumerate().map(|(i, points)| Segment {
                start: points[0].into(),
                end: points[1].into(),
                part,
                weights: values.map_or([weight; 2], |v| [v[i], v[i + 1]]),
                colors: [tint(i), tint(i + 1)],
            }));
        };
        if weighted && selected {
            append(-2., None);
        }
        append(if selected { -1. } else { -3. }, weights.as_ref());
        if !weighted && spline.kind == crate::geometry::splines::SplineType::Bezier {
            for ((anchor, vertex), p) in controls.iter().zip(vertices).zip(&spline.points) {
                if vertex.selected != 0 {
                    for offset in [p.left, p.right] {
                        lines.push(Segment {
                            start: (*anchor).into(),
                            end: (*anchor + Vec3::from(offset)).into(),
                            part,
                            weights: [-4.; 2],
                            colors: [[0; 4]; 2],
                        });
                    }
                }
            }
        }
    }
    lines
}

struct MeshBuffers {
    splines: Splines,
    curves: Option<(Buffer, u32)>,
    mesh: Arc<Mesh>,
    domain: Option<Element>,
    vertices: Buffer,
    triangles: Buffer,
    edges: Buffer,
    highlight: Option<Buffer>,
    face_dots: Option<Buffer>,
    triangle_indices: u32,
    edge_indices: u32,
}

impl MeshBuffers {
    fn new(
        device: &Device,
        queue: &Queue,
        mesh: &Arc<Mesh>,
        splines: &Splines,
        domain: Option<Element>,
        need_dots: bool,
        previous: Option<&Self>,
    ) -> Self {
        let upload = |name, usage: BufferUsages, contents: &[u8], old: Option<&Buffer>| {
            // Animated weights, edits and deformations update buffers in place.
            if let Some(buffer) = old
                && buffer.size() >= contents.len() as u64
                && buffer.usage().contains(usage)
            {
                if !contents.is_empty() {
                    queue.write_buffer(buffer, 0, contents);
                }
                return buffer.clone();
            }
            // An isolated vertex or edge has no triangles. Keep empty
            // bindings valid while their draw counts stay at zero.
            let contents = if contents.is_empty() {
                &[0; 4]
            } else {
                contents
            };
            device.create_buffer_init(&BufferInitDescriptor {
                label: Some(name),
                usage: usage | BufferUsages::COPY_DST,
                contents,
            })
        };
        // Topology usually stays unchanged during a stroke or drag. Avoid
        // sending either index buffer again unless its contents changed.
        let indices = |name, data: &[u32], old: Option<(&Buffer, &[u32])>| {
            if let Some((buffer, prior)) = old
                && (std::ptr::eq(prior, data) || prior == data)
            {
                return buffer.clone();
            }
            upload(
                name,
                BufferUsages::INDEX,
                bytemuck::cast_slice(data),
                old.map(|(b, _)| b),
            )
        };
        Self {
            splines: splines.clone(),
            curves: if splines.is_empty() && mesh.loose.is_empty() {
                None
            } else {
                let segments = line_segments(mesh, splines);
                let old = previous.and_then(|m| m.curves.as_ref()).map(|(b, _)| b);
                Some((
                    upload(
                        "Curve and loose edge segments",
                        BufferUsages::VERTEX,
                        bytemuck::cast_slice(&segments),
                        old,
                    ),
                    segments.len() as u32,
                ))
            },
            mesh: mesh.clone(),
            domain,
            triangle_indices: mesh.indices.len() as u32,
            edge_indices: mesh.edges.len() as u32,
            vertices: if let Some(last) = previous
                && Arc::ptr_eq(mesh, &last.mesh)
            {
                last.vertices.clone()
            } else {
                upload(
                    "Vertices",
                    BufferUsages::VERTEX,
                    bytemuck::cast_slice(&mesh.vertices),
                    previous.map(|m| &m.vertices),
                )
            },
            triangles: indices(
                "Triangles",
                &mesh.indices,
                previous.map(|m| (&m.triangles, m.mesh.indices.as_slice())),
            ),
            face_dots: need_dots.then(|| {
                // Both lists are in mesh order. The attribute preview may
                // have split vertices, so use its final triangle indices.
                let mut selected = mesh.highlights.as_slice();
                let dots = mesh
                    .faces
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let mut dot = mesh.vertices[f[0] as usize];
                        dot.position = (f
                            .iter()
                            .map(|&v| Vec3::from(mesh.vertices[v as usize].position))
                            .sum::<Vec3>()
                            / f.len() as f32)
                            .to_array();
                        let tris = &mesh.indices[mesh.faces.indices(i)];
                        let active = selected.starts_with(tris);
                        if active {
                            selected = &selected[tris.len()..];
                        }
                        dot.selected = active as u32;
                        dot
                    })
                    .collect::<Vec<_>>();
                upload(
                    "Face centers",
                    BufferUsages::VERTEX,
                    bytemuck::cast_slice(&dots),
                    previous.and_then(|m| m.face_dots.as_ref()),
                )
            }),
            highlight: (domain.is_some() && !mesh.highlights.is_empty()).then(|| {
                let old = previous.and_then(|m| m.highlight.as_ref());
                if domain == Some(Element::Edge) {
                    let segments = mesh
                        .highlights
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .enumerate()
                        .map(|(i, &[a, b])| {
                            let start = mesh.vertices[a as usize];
                            Segment {
                                start: start.position,
                                end: mesh.vertices[b as usize].position,
                                part: start.material_part,
                                weights: [mesh.edge_weights.get(i).copied().unwrap_or(-1.); 2],
                                colors: [mesh.edge_colors.get(i).copied().unwrap_or_default(); 2],
                            }
                        })
                        .collect::<Vec<_>>();
                    return upload(
                        "Selected edge endpoints",
                        BufferUsages::VERTEX,
                        bytemuck::cast_slice(&segments),
                        old,
                    );
                }
                upload(
                    "Selected elements",
                    BufferUsages::INDEX,
                    bytemuck::cast_slice(&mesh.highlights),
                    old,
                )
            }),
            edges: indices(
                "Edges",
                &mesh.edges,
                previous.map(|m| (&m.edges, m.mesh.edges.as_slice())),
            ),
        }
    }
}

struct OverlayPipelines {
    wire: RenderPipeline,
    handles: RenderPipeline,
    selected_faces: RenderPipeline,
    selected_edges: RenderPipeline,
}

struct Renderer {
    background: RenderPipeline,
    depth: RenderPipeline,
    solid: RenderPipeline,
    outline: RenderPipeline,
    visible: OverlayPipelines,
    hidden: OverlayPipelines,
    uniforms: Buffer,
    parts: Buffer,
    group: BindGroup,
    mesh: Option<MeshBuffers>,
}

fn part_bindings(
    device: &Device,
    layout: &BindGroupLayout,
    uniforms: &Buffer,
    count: usize,
) -> (Buffer, BindGroup) {
    let parts = device.create_buffer(&BufferDescriptor {
        label: Some("Mesh transforms and materials"),
        size: (count * size_of::<PartUniforms>()) as u64,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&BindGroupDescriptor {
        label: Some("Viewport bindings"),
        layout,
        entries: &[
            BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            },
            BindGroupEntry {
                binding: 1,
                resource: parts.as_entire_binding(),
            },
        ],
    });
    (parts, group)
}

pub fn install(state: &RenderState) {
    let device = &state.device;
    let shader = device.create_shader_module(include_wgsl!("viewport.wgsl"));
    let uniforms = device.create_buffer(&BufferDescriptor {
        label: Some("Viewport uniforms"),
        size: size_of::<Uniforms>() as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bindings = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Viewport bindings"),
        entries: &[
            BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let (parts, group) = part_bindings(device, &bindings, &uniforms, 1);
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("Viewport layout"),
        bind_group_layouts: &[Some(&bindings)],
        immediate_size: 0,
    });
    #[derive(PartialEq)]
    enum Pass {
        Background,
        Depth,
        Solid,
        Wire,
        Outline,
        Handles,
        SelectedFaces,
        SelectedEdges,
    }

    let pipeline = |vertex, fragment, pass: Pass, hidden: bool| {
        let background = pass == Pass::Background;
        let solid = matches!(pass, Pass::Solid | Pass::Depth);
        let mut target: ColorTargetState = state.target_format.into();
        if pass == Pass::Depth {
            target.write_mask = ColorWrites::empty();
        } else if hidden {
            target.blend = Some(BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::Constant,
                    dst_factor: BlendFactor::OneMinusConstant,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent::OVER,
            });
        } else if matches!(pass, Pass::Solid | Pass::SelectedFaces) {
            target.blend = Some(BlendState::ALPHA_BLENDING);
        }
        let vertex_layout = [Some(if pass == Pass::SelectedEdges {
            VertexBufferLayout {
                array_stride: size_of::<Segment>() as u64,
                step_mode: VertexStepMode::Instance,
                attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,3=>Uint32,5=>Float32x2,6=>Unorm8x4,7=>Unorm8x4],
            }
        } else {
            VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: if pass == Pass::Handles {
                    VertexStepMode::Instance
                } else {
                    VertexStepMode::Vertex
                },
                attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Uint32, 4 => Uint32, 5 => Float32, 6 => Unorm8x4],
            }
        })];

        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(fragment),
            layout: Some(&layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some(vertex),
                buffers: if background { &[] } else { &vertex_layout },
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some(fragment),
                targets: &[Some(target)],
                compilation_options: Default::default(),
            }),
            primitive: PrimitiveState {
                topology: if pass == Pass::Wire {
                    PrimitiveTopology::LineList
                } else {
                    PrimitiveTopology::TriangleList
                },
                ..Default::default()
            },
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(solid),
                depth_compare: Some(if hidden {
                    CompareFunction::Greater
                } else {
                    CompareFunction::LessEqual
                }),
                stencil: Default::default(),
                // Offset filled triangles slightly so their edges remain visible.
                bias: if solid {
                    DepthBiasState {
                        constant: 2,
                        slope_scale: 1.,
                        clamp: 0.,
                    }
                } else {
                    Default::default()
                },
            }),
            multisample: MultisampleState {
                count: SAMPLES as u32,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
    };
    let overlays = |hidden| OverlayPipelines {
        wire: pipeline("mesh_vs", "wire_fs", Pass::Wire, hidden),
        handles: pipeline("handle_vs", "handle_fs", Pass::Handles, hidden),
        selected_faces: pipeline("mesh_vs", "selection_fs", Pass::SelectedFaces, hidden),
        selected_edges: pipeline("edge_vs", "edge_fs", Pass::SelectedEdges, hidden),
    };
    let renderer = Renderer {
        background: pipeline("screen_vs", "background_fs", Pass::Background, false),
        depth: pipeline("mesh_vs", "solid_fs", Pass::Depth, false),
        solid: pipeline("mesh_vs", "solid_fs", Pass::Solid, false),
        outline: pipeline("outline_vs", "outline_fs", Pass::Outline, false),
        visible: overlays(false),
        hidden: overlays(true),
        uniforms,
        parts,
        group,
        mesh: None,
    };
    state.renderer.write().callback_resources.insert(renderer);
}

impl egui_wgpu::CallbackTrait for Draw {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        _: &egui_wgpu::ScreenDescriptor,
        _: &mut CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        let renderer = resources.get_mut::<Renderer>().unwrap();
        queue.write_buffer(&renderer.uniforms, 0, bytemuck::bytes_of(&self.uniforms));
        if !self.parts.is_empty() && !self.mesh.vertices.is_empty() {
            let bytes = bytemuck::cast_slice(&self.parts);
            if renderer.parts.size() < bytes.len() as u64 {
                (renderer.parts, renderer.group) = part_bindings(
                    device,
                    &renderer.solid.get_bind_group_layout(0),
                    &renderer.uniforms,
                    self.parts.len(),
                );
            }
            queue.write_buffer(&renderer.parts, 0, bytes);
            let need_dots = self.xray && self.domain == Some(Element::Face);
            if renderer.mesh.as_ref().is_none_or(|m| {
                !Arc::ptr_eq(&m.mesh, &self.mesh)
                    || m.domain != self.domain
                    || m.splines != self.splines
                    || (need_dots && m.face_dots.is_none())
            }) {
                renderer.mesh = Some(MeshBuffers::new(
                    device,
                    queue,
                    &self.mesh,
                    &self.splines,
                    self.domain,
                    need_dots,
                    renderer.mesh.as_ref(),
                ));
            }
        } else {
            renderer.mesh = None;
        }
        Vec::new()
    }

    fn paint(
        &self,
        _: egui::epaint::PaintCallbackInfo,
        pass: &mut RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let renderer = resources.get::<Renderer>().unwrap();
        pass.set_pipeline(&renderer.background);
        pass.set_bind_group(0, &renderer.group, &[]);
        pass.draw(0..3, 0..1);
        if self.parts.is_empty() || self.mesh.vertices.is_empty() {
            return;
        }
        let mesh = renderer.mesh.as_ref().unwrap();
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        pass.set_index_buffer(mesh.triangles.slice(..), IndexFormat::Uint32);
        if self.xray {
            // Resolve the nearest surface before blending it over the grid.
            // This keeps opacity independent of triangle submission order.
            pass.set_pipeline(&renderer.depth);
            pass.draw_indexed(0..mesh.triangle_indices, 0, 0..1);
            pass.set_blend_constant(Color {
                r: 0.44,
                g: 0.44,
                b: 0.44,
                a: 1.,
            });
        }
        pass.set_pipeline(&renderer.solid);
        pass.draw_indexed(0..mesh.triangle_indices, 0, 0..1);
        if self.outline {
            pass.set_pipeline(&renderer.outline);
            pass.draw_indexed(0..mesh.triangle_indices, 0, 0..1);
        }
        // Dim occluded geometry against the same depth buffer as the
        // regular overlays. Draw dots last so a face never hides its target.
        let layers = [
            self.xray.then_some(&renderer.hidden),
            Some(&renderer.visible),
        ];
        for layer in layers.into_iter().flatten() {
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            if self.domain == Some(Element::Face)
                && let Some(indices) = &mesh.highlight
            {
                pass.set_pipeline(&layer.selected_faces);
                pass.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh.highlights.len() as u32, 0, 0..1);
            }
            if self.wire {
                pass.set_pipeline(&layer.wire);
                pass.set_index_buffer(mesh.edges.slice(..), IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.edge_indices, 0, 0..1);
            }
            if let Some((segments, count)) = &mesh.curves {
                pass.set_pipeline(&layer.selected_edges);
                pass.set_vertex_buffer(0, segments.slice(..));
                pass.draw(0..6, 0..*count);
            }
            if self.domain == Some(Element::Edge)
                && let Some(indices) = &mesh.highlight
            {
                pass.set_pipeline(&layer.selected_edges);
                pass.set_vertex_buffer(0, indices.slice(..));
                pass.draw(0..6, 0..self.mesh.highlights.len() as u32 / 2);
            }
        }
        let handles = match self.domain {
            Some(Element::Vertex) => Some((&mesh.vertices, self.mesh.vertices.len() as u32)),
            Some(Element::Face) if self.xray => mesh
                .face_dots
                .as_ref()
                .map(|dots| (dots, self.mesh.faces.len() as u32)),
            _ => None,
        };
        if let Some((vertices, count)) = handles {
            pass.set_vertex_buffer(0, vertices.slice(..));
            for layer in layers.into_iter().flatten() {
                pass.set_pipeline(&layer.handles);
                pass.draw(0..6, 0..count);
            }
        }
    }
}
