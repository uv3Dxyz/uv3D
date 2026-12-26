use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, RenderState},
};
use glam::{Mat4, Vec3};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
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
pub(crate) mod cycles;
mod matcap;
pub use matcap::MatCap;
mod nodes;
pub(crate) mod offscreen;
mod passes;
pub(crate) mod texture;
pub(crate) mod workbench;
#[cfg(test)]
pub(crate) mod workbench_gpu;
pub use workbench::Workbench;

#[derive(Clone, Default)]
pub(crate) struct Shading {
    pub transparent: bool,
    pub nodes: Option<crate::material::native::Frame>,
    pub texture: Option<texture::TextureMap>,
    pub sculpt: bool,
    pub matcap: MatCap,
    pub flip: bool,
    pub deviation: f32,
    pub reference: Option<([u8; 3], f32)>,
}

// Keep the ordinary vertex budget. Face attributes and UV seams can expand
// one vertex into several corners, so request room for those buffers too.
const CORNER_LIMIT: u64 = 2 << 30;
static CORNER_BUFFER: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

pub fn corner_capacity() -> usize {
    (CORNER_BUFFER.get().copied().unwrap_or(CORNER_LIMIT) / size_of::<Vertex>() as u64) as usize
}

pub fn configure_buffers(setup: &mut egui_wgpu::WgpuSetupCreateNew) {
    let descriptor = setup.device_descriptor.clone();
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut desc = descriptor(adapter);
        desc.required_limits.max_buffer_size = adapter.limits().max_buffer_size.min(CORNER_LIMIT);
        desc
    });
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    inverse: [[f32; 4]; 4],
    eye: [f32; 4],
    settings: [f32; 4],
    shading: [f32; 4],
    tint: [f32; 4],
    workbench: workbench::Parameters,
    image: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PartUniforms {
    model: [[f32; 4]; 4],
    clip_from_local: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
    color: [f32; 4],
    settings: [f32; 4],
}

type Splines = Vec<(u32, Arc<Spline>)>;
mod live_mesh;
pub(crate) use live_mesh::{Live, LiveMesh};

struct Draw {
    nodes: Option<crate::material::native::Frame>,
    image: Option<texture::TextureMap>,
    size: egui::Vec2,
    live: Option<Live>,
    slot: AtomicUsize,
    splines: Splines,
    uniforms: Uniforms,
    mesh: Arc<Mesh>,
    parts: Vec<PartUniforms>,
    xray: bool,
    wire: bool,
    wireframe: bool,
    outline: bool,
    domain: Option<Element>,
}

pub struct Display<'a> {
    pub workbench: Workbench,
    pub view_proj: Mat4,
    // Perspective eye position or the orthographic direction toward the viewer.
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
    paint_live(
        painter,
        rect,
        scene,
        mesh,
        display,
        None,
        Shading::default(),
    );
}

pub fn paint_live(
    painter: &egui::Painter,
    rect: egui::Rect,
    scene: &Scene,
    mesh: Arc<Mesh>,
    display: Display<'_>,
    live: Option<Live>,
    shading: Shading,
) {
    let Display {
        mut workbench,
        view_proj,
        eye,
        grid,
        xray,
        wire,
        selected,
        edit,
        domain,
    } = display;
    if workbench.engine == workbench::Engine::Eevee {
        workbench.lighting = workbench::Lighting::Studio;
    }
    // Sculpt has an optional local MatCap. Its Material entry follows
    // this panel's lighting, just like ordinary object and edit modes.
    if shading.matcap != MatCap::Material {
        workbench.lighting = workbench::Lighting::MatCap;
        workbench.matcap = shading.matcap;
        workbench.flip = shading.flip;
    }
    let wireframe = workbench.lighting == workbench::Lighting::Wireframe
        && !mesh.uv_preview
        && shading.reference.is_none()
        && shading.deviation == 0.;
    let effects = !wireframe
        && !xray
        && !mesh.uv_preview
        && shading.reference.is_none()
        && shading.deviation == 0.
        && !mesh.indices.is_empty();
    let uniforms = Uniforms {
        image: shading.texture.as_ref().map_or_else(
            || {
                if shading.nodes.as_ref().is_some_and(|f| f.has_uv) {
                    [0., 0., -1., 0.]
                } else {
                    [0.; 4]
                }
            },
            texture::TextureMap::parameters,
        ),
        workbench: workbench.uniforms(view_proj, effects, shading.sculpt),
        shading: [
            if workbench.lighting == workbench::Lighting::MatCap {
                workbench.matcap as u8 as f32
            } else {
                0.
            },
            if workbench.flip { -1. } else { 1. },
            shading.deviation,
            f32::from(shading.reference.is_some()),
        ],
        tint: shading.reference.map_or(
            shading
                .nodes
                .as_ref()
                .map_or([0.; 4], |f| [0., 0., f.time.frame as f32, f.time.seconds]),
            |(rgb, a)| {
                let [r, g, b] = rgb.map(|c| c as f32 / 255.);
                [r, g, b, a]
            },
        ),
        view_proj: view_proj.to_cols_array_2d(),
        inverse: view_proj.inverse().to_cols_array_2d(),
        eye: eye
            .extend(if xray { workbench.xray_opacity } else { 1. })
            .to_array(),
        settings: [
            if shading.transparent {
                -1.
            } else {
                grid as u8 as f32
            },
            if wireframe { 2. } else { f32::from(wire) },
            2. / rect.width(),
            2. / rect.height(),
        ],
    };
    let mut outline = false;
    let mut objects = ahash::HashMap::default();
    let mut splines = Vec::new();
    let mut parts: Vec<_> = scene
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if let Some(s) = &part.spline
                && !(part.shader.is_some()
                    && shading.nodes.as_ref().is_some_and(|f| f.program.proxies))
            {
                splines.push((index as u32, s.clone()));
            }
            let mat = part.material;
            // Store a compact nonzero object ID in the magnitude of the
            // winding sign. Joined parts and all their material slots agree.
            let object = if shading.nodes.is_some()
                || (effects && (workbench.cavity || workbench.outline))
            {
                *objects.entry(part.owner).or_insert(index + 1) as f32
            } else {
                1.
            };
            let smooth = mat.smooth && !matches!(part.shape, Primitive::Cube { .. });
            let points =
                matches!(&part.shape, Primitive::Obj(Some(data)) if data.topology.edges.is_empty());
            let mode = if mesh.uv_preview {
                -1.
            } else if edit == Some(part.owner) {
                2.
            } else if selected.contains(&part.owner) {
                outline |= part.shape.counts().1 > 0;
                1.
            } else {
                0.
            };
            PartUniforms {
                model: part.model.to_cols_array_2d(),
                clip_from_local: (view_proj * part.model).to_cols_array_2d(),
                normal: part.model.inverse().transpose().to_cols_array_2d(),
                color: workbench.color(part.owner, mat),
                settings: [
                    mat.roughness,
                    if points {
                        3.
                    } else if part.spline.is_some() {
                        2.
                    } else {
                        smooth as u8 as f32
                    },
                    mode,
                    object * part.model.determinant().signum(),
                ],
            }
        })
        .collect();
    for (index, part) in scene.parts.iter().enumerate() {
        for span in part.material_ranges.iter() {
            let mut uniform = parts[index];
            let mat = span.material;
            uniform.color = workbench.color(part.owner, mat);
            uniform.settings[0] = mat.roughness;
            if uniform.settings[1] <= 1. {
                uniform.settings[1] = mat.smooth as u8 as f32;
            }
            parts.push(uniform);
        }
    }
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Draw {
            nodes: shading.nodes,
            image: shading.texture,
            size: rect.size(),
            live,
            slot: AtomicUsize::new(0),
            splines,
            uniforms,
            mesh,
            parts,
            xray,
            wire: wireframe || wire || edit.is_some(),
            wireframe,
            outline: outline && !wireframe,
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
        if vertices.len() < 2 || vertices.len() != spline.points.len() {
            continue;
        }
        let controls = vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect::<Vec<_>>();
        let path = spline.sample(&controls);
        let weighted = vertices[0].weight >= 0.;
        // RGB previews use weight zero to select the field shader. Sample
        // their three components together and skip the constant weight pass.
        let colors = (vertices[0].preview[3] != 0).then(|| spline.sample_colors(vertices));
        let weights = (weighted && colors.is_none()).then(|| spline.sample_weights(vertices));
        let tint = |i: usize| {
            colors.as_ref().map_or([0; 4], |rgb| {
                [rgb[i].x as u8, rgb[i].y as u8, rgb[i].z as u8, 255]
            })
        };
        let selected = vertices.iter().all(|v| v.selected != 0);
        lines.reserve((path.len() - 1) * (1 + usize::from(weighted && selected)));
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
        let fallback = if weighted {
            0.
        } else if selected {
            -1.
        } else {
            -3.
        };
        append(fallback, weights.as_ref());
        if !weighted && spline.kind == crate::geometry::splines::SplineType::Bezier {
            for (i, ((anchor, vertex), p)) in controls
                .iter()
                .zip(vertices)
                .zip(&spline.points)
                .enumerate()
            {
                if vertex.selected != 0 {
                    for (side, offset) in [p.left, p.right].into_iter().enumerate() {
                        if !spline.cyclic
                            && ((side == 0 && i == 0) || (side == 1 && i + 1 == controls.len()))
                        {
                            continue;
                        }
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
    bounds: Option<passes::Bounds>,
    upload: live_mesh::Upload,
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

// Skip unchanged prefixes and suffixes in one contiguous, aligned upload.
// Most brush dabs change a small patch. A full deformation only compares
// the first and last blocks before taking the regular upload path.
fn changed_bytes(old: &[u8], new: &[u8]) -> std::ops::Range<usize> {
    const BLOCK: usize = 4096;
    if old.len() != new.len() {
        return 0..new.len();
    }
    let Some(first) = old
        .chunks(BLOCK)
        .zip(new.chunks(BLOCK))
        .position(|(a, b)| a != b)
    else {
        return 0..0;
    };
    let start = first * BLOCK;
    let trailing = old[start..]
        .rchunks(BLOCK)
        .zip(new[start..].rchunks(BLOCK))
        .take_while(|(a, b)| a == b)
        .count();
    start..new.len() - trailing * BLOCK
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
            bounds: None,
            upload: Default::default(),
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
                && mesh.vertices.len() == last.mesh.vertices.len()
            {
                if !Arc::ptr_eq(mesh, &last.mesh) {
                    let bytes = bytemuck::cast_slice(&mesh.vertices);
                    let range = changed_bytes(bytemuck::cast_slice(&last.mesh.vertices), bytes);
                    if !range.is_empty() {
                        queue.write_buffer(&last.vertices, range.start as u64, &bytes[range]);
                    }
                }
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
    nodes: nodes::Pipelines,
    images: texture::Images,
    passes: passes::Passes,
    maps: matcap::Maps,
    reset_depth: RenderPipeline,
    background: RenderPipeline,
    depth: RenderPipeline,
    solid: RenderPipeline,
    outline: RenderPipeline,
    visible: OverlayPipelines,
    hidden: OverlayPipelines,
    views: Vec<ViewBuffers>,
    prepared: usize,
}

// egui prepares every callback before drawing any of them. Split views
// share pipelines but must retain distinct uniforms and mesh uploads.
struct ViewBuffers {
    nodes: Option<nodes::Bindings>,
    image: Option<(Arc<texture::Image>, BindGroup)>,
    targets: Option<passes::Targets>,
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
    maps: &matcap::Maps,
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
                binding: 2,
                resource: BindingResource::TextureView(&maps.view),
            },
            BindGroupEntry {
                binding: 3,
                resource: BindingResource::Sampler(&maps.sampler),
            },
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

fn view_buffers(device: &Device, layout: &BindGroupLayout, maps: &matcap::Maps) -> ViewBuffers {
    let uniforms = device.create_buffer(&BufferDescriptor {
        label: Some("Viewport uniforms"),
        size: size_of::<Uniforms>() as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let (parts, group) = part_bindings(device, layout, &uniforms, 1, maps);
    ViewBuffers {
        nodes: None,
        image: None,
        targets: None,
        uniforms,
        parts,
        group,
        mesh: None,
    }
}

fn vertex_layout(step_mode: VertexStepMode) -> VertexBufferLayout<'static> {
    const ATTRIBUTES: [VertexAttribute; 7] = vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Uint32, 4 => Uint32, 5 => Float32, 6 => Unorm8x4];
    VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode,
        attributes: &ATTRIBUTES,
    }
}

impl ViewBuffers {
    fn bytes(&self) -> u64 {
        self.uniforms.size()
            + self.parts.size()
            + self.image.as_ref().map_or(0, |(i, _)| i.bytes())
            + self.targets.as_ref().map_or(0, passes::Targets::bytes)
            + self.nodes.as_ref().map_or(0, nodes::Bindings::bytes)
            + self.mesh.as_ref().map_or(0, |m| {
                m.vertices.size()
                    + m.triangles.size()
                    + m.edges.size()
                    + m.highlight.as_ref().map_or(0, Buffer::size)
                    + m.face_dots.as_ref().map_or(0, Buffer::size)
                    + m.curves.as_ref().map_or(0, |(b, _)| b.size())
            })
    }
}

/// Between submissions the driver owns outstanding draws. Never drop
/// resources between egui's preparation and paint callbacks.
pub(crate) fn trim_views(state: &RenderState, limit: u64) -> (u64, usize) {
    let mut lock = state.renderer.write();
    let Some(renderer) = lock.callback_resources.get_mut::<Renderer>() else {
        return (0, 0);
    };
    let mut bytes = renderer.views.iter().map(ViewBuffers::bytes).sum::<u64>();
    let count = renderer.views.len();
    while bytes > limit && renderer.prepared == 0 {
        let Some(view) = renderer.views.pop() else {
            break;
        };
        bytes -= view.bytes();
    }
    (bytes, count - renderer.views.len())
}

pub fn install(state: &RenderState) {
    let _ = CORNER_BUFFER.set(state.device.limits().max_buffer_size.min(CORNER_LIMIT));
    let device = &state.device;
    let shader = device.create_shader_module(include_wgsl!("viewport.wgsl"));
    let bindings = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Viewport bindings"),
        entries: &[
            BindGroupLayoutEntry {
                binding: 2,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            BindGroupLayoutEntry {
                binding: 3,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Sampler(SamplerBindingType::Filtering),
                count: None,
            },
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
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("Viewport layout"),
        bind_group_layouts: &[Some(&bindings)],
        immediate_size: 0,
    });
    let passes = passes::Passes::new(device, &shader, &layout);
    let images = texture::Images::new(device, &state.queue);
    let solid_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("Workbench solid layout"),
        bind_group_layouts: &[Some(&bindings), Some(&passes.layout), Some(&images.layout)],
        immediate_size: 0,
    });
    #[derive(PartialEq)]
    enum Pass {
        Background,
        ResetDepth,
        Depth,
        Solid,
        Wire,
        Outline,
        Handles,
        SelectedFaces,
        SelectedEdges,
    }

    let pipeline = |vertex, fragment, pass: Pass, hidden: bool| {
        let background = matches!(pass, Pass::Background | Pass::ResetDepth);
        let solid = matches!(pass, Pass::Solid | Pass::Depth);
        let mut target: ColorTargetState = state.target_format.into();
        if matches!(pass, Pass::Depth | Pass::ResetDepth) {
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
            vertex_layout(if pass == Pass::Handles {
                VertexStepMode::Instance
            } else {
                VertexStepMode::Vertex
            })
        })];

        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(fragment),
            layout: Some(if pass == Pass::Solid {
                &solid_layout
            } else {
                &layout
            }),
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
                topology: match pass {
                    Pass::Wire => PrimitiveTopology::LineList,
                    Pass::SelectedEdges | Pass::Handles => PrimitiveTopology::TriangleStrip,
                    _ => PrimitiveTopology::TriangleList,
                },
                ..Default::default()
            },
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(solid || pass == Pass::ResetDepth),
                depth_compare: Some(if pass == Pass::ResetDepth {
                    CompareFunction::Always
                } else if hidden {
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
        wire: pipeline("wire_vs", "wire_fs", Pass::Wire, hidden),
        handles: pipeline("handle_vs", "handle_fs", Pass::Handles, hidden),
        selected_faces: pipeline("mesh_vs", "selection_fs", Pass::SelectedFaces, hidden),
        selected_edges: pipeline("edge_vs", "edge_fs", Pass::SelectedEdges, hidden),
    };
    let renderer = Renderer {
        nodes: nodes::Pipelines::new(
            device,
            state.target_format,
            &bindings,
            &passes.layout,
            &images.layout,
        ),
        images,
        passes,
        maps: matcap::Maps::new(state),
        reset_depth: pipeline("screen_vs", "background_fs", Pass::ResetDepth, false),
        background: pipeline("screen_vs", "background_fs", Pass::Background, false),
        depth: pipeline("depth_vs", "depth_fs", Pass::Depth, false),
        solid: pipeline("mesh_vs", "solid_fs", Pass::Solid, false),
        outline: pipeline("outline_vs", "outline_fs", Pass::Outline, false),
        visible: overlays(false),
        hidden: overlays(true),
        views: Vec::new(),
        prepared: 0,
    };
    state.renderer.write().callback_resources.insert(renderer);
}

impl egui_wgpu::CallbackTrait for Draw {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        let shared = resources.get_mut::<Renderer>().unwrap();
        let slot = shared.prepared;
        shared.prepared += 1;
        self.slot.store(slot, Ordering::Relaxed);
        if slot == shared.views.len() {
            shared.views.push(view_buffers(
                device,
                &shared.solid.get_bind_group_layout(0),
                &shared.maps,
            ));
        }
        let renderer = &mut shared.views[slot];
        shared
            .nodes
            .prepare(device, queue, &mut renderer.nodes, self.nodes.as_ref());
        shared
            .images
            .prepare(device, queue, &mut renderer.image, self.image.as_ref());
        let mut uniforms = self.uniforms;
        if !self.parts.is_empty() && !self.mesh.vertices.is_empty() {
            let bytes = bytemuck::cast_slice(&self.parts);
            if renderer.parts.size() < bytes.len() as u64 {
                (renderer.parts, renderer.group) = part_bindings(
                    device,
                    &shared.solid.get_bind_group_layout(0),
                    &renderer.uniforms,
                    self.parts.len(),
                    &shared.maps,
                );
            }
            queue.write_buffer(&renderer.parts, 0, bytes);
            let need_dots = self.xray && self.domain == Some(Element::Face);
            // A buffer with sculpt edits no longer contains its static source.
            if renderer
                .mesh
                .as_ref()
                .is_some_and(|m| m.upload.replaced(self.live.as_ref()))
            {
                renderer.mesh = None;
            }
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
            if let Some(live) = &self.live {
                renderer.mesh.as_mut().unwrap().refresh(queue, live);
            }
            renderer.prepare_effects(
                device,
                encoder,
                &shared.passes,
                self,
                screen.pixels_per_point,
                &mut uniforms,
            );
        } else {
            renderer.mesh = None;
            renderer.targets = None;
        }
        queue.write_buffer(&renderer.uniforms, 0, bytemuck::bytes_of(&uniforms));
        Vec::new()
    }

    fn finish_prepare(
        &self,
        _: &Device,
        _: &Queue,
        _: &mut CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        // All draws have been counted. Release buffers from closed panels once.
        let shared = resources.get_mut::<Renderer>().unwrap();
        if shared.prepared != 0 {
            shared.views.truncate(std::mem::take(&mut shared.prepared));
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
        let view = &renderer.views[self.slot.load(Ordering::Relaxed)];
        pass.set_bind_group(0, &view.group, &[]);
        let overlay = self.uniforms.shading[3] > 0.;
        if !overlay || self.xray {
            // X-ray reference has its own depth, restricted to this panel.
            pass.set_pipeline(if overlay {
                &renderer.reset_depth
            } else {
                &renderer.background
            });
            pass.draw(0..3, 0..1);
        }
        if self.parts.is_empty() || self.mesh.vertices.is_empty() {
            return;
        }
        let mesh = view.mesh.as_ref().unwrap();
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        pass.set_index_buffer(mesh.triangles.slice(..), IndexFormat::Uint32);
        if self.xray || overlay || self.wireframe {
            // Resolve the nearest surface before blending it over the grid.
            // This keeps opacity independent of triangle submission order.
            pass.set_pipeline(&renderer.depth);
            pass.draw_indexed(0..mesh.triangle_indices, 0, 0..1);
            let opacity = if self.wireframe {
                f64::from(self.uniforms.eye[3])
            } else {
                0.44
            };
            pass.set_blend_constant(Color {
                r: opacity,
                g: opacity,
                b: opacity,
                a: 1.,
            });
        }
        if !self.wireframe {
            if let Some(nodes) = &view.nodes {
                pass.set_pipeline(&nodes.pipeline);
                pass.set_bind_group(3, &nodes.group, &[]);
            } else {
                pass.set_pipeline(&renderer.solid);
            }
            pass.set_bind_group(1, &view.targets.as_ref().unwrap().group, &[]);
            pass.set_bind_group(
                2,
                view.image
                    .as_ref()
                    .map_or(&renderer.images.fallback, |(_, group)| group),
                &[],
            );
            pass.draw_indexed(0..mesh.triangle_indices, 0, 0..1);
        }
        if overlay {
            return;
        }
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
                pass.draw(0..4, 0..*count);
            }
            if self.domain == Some(Element::Edge)
                && let Some(indices) = &mesh.highlight
            {
                pass.set_pipeline(&layer.selected_edges);
                pass.set_vertex_buffer(0, indices.slice(..));
                pass.draw(0..4, 0..self.mesh.highlights.len() as u32 / 2);
            }
        }
        if self.domain != Some(Element::Vertex) && !self.mesh.point_clouds.is_empty() {
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            for layer in layers.into_iter().flatten() {
                pass.set_pipeline(&layer.handles);
                for range in &self.mesh.point_clouds {
                    pass.draw(0..4, range.clone());
                }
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
                pass.draw(0..4, 0..count);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::splines::SplineType, tests::performance};

    #[test]
    fn viewport_shader_validates_and_matches_host_buffers() {
        use wgpu::naga::{
            self,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let source = include_str!("viewport.wgsl");
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::default())
            .validate(&module)
            .unwrap();
        for (name, bytes) in [
            ("Uniforms", size_of::<Uniforms>()),
            ("Part", size_of::<PartUniforms>()),
            ("Workbench", size_of::<workbench::Parameters>()),
        ] {
            let ty = module
                .types
                .iter()
                .find(|(_, ty)| ty.name.as_deref() == Some(name))
                .unwrap()
                .1;
            let naga::TypeInner::Struct { span, .. } = ty.inner else {
                panic!("expected struct")
            };
            assert_eq!(span as usize, bytes, "{name}");
        }
    }

    #[test]
    fn partial_uploads_preserve_changes_at_buffer_and_block_boundaries() {
        let old = vec![0u8; 3 * 4096 + 48];
        assert!(changed_bytes(&old, &old).is_empty());
        assert_eq!(changed_bytes(&old, &old[..128]), 0..128);
        for (start, end) in [
            (0, 0),
            (4095, 4096),
            (5140, 5140),
            (0, 8192),
            (8192, old.len() - 1),
        ] {
            let mut new = old.clone();
            new[start] = 1;
            new[end] = 2;
            let range = changed_bytes(&old, &new);
            assert_eq!(range.start % 4, 0);
            assert_eq!(range.end % 4, 0);
            let mut gpu = old.clone();
            gpu[range.clone()].copy_from_slice(&new[range]);
            assert_eq!(gpu, new);
        }
    }

    fn preview(spline: Spline) -> (Mesh, Splines) {
        let mut mesh = Mesh::join(&[spline.controls()]);
        for (i, v) in mesh.vertices.iter_mut().enumerate() {
            v.weight = 0.;
            v.preview = [i as u8, 255 - i as u8, (i * 17) as u8, 255];
        }
        (mesh, vec![(0, Arc::new(spline))])
    }

    #[test]
    fn selected_curve_colors_match_scalar_interpolation_and_keep_the_outline() {
        for kind in SplineType::ALL {
            let mut s = Spline::new(kind);
            s.cyclic = true;
            s.points[1].weight = 2.;
            let (mut mesh, splines) = preview(s);
            for v in &mut mesh.vertices {
                v.selected = 1;
            }
            let s = &splines[0].1;
            let channels = [0, 1, 2]
                .map(|c| s.sample_field(mesh.vertices.iter().map(|v| v.preview[c] as f32)));
            let lines = line_segments(&mesh, &splines);
            let (outline, fill) = lines.split_at(s.mesh_vertex_count());
            assert!(outline.iter().all(|line| line.weights == [-2.; 2]));
            assert_eq!(fill.len(), outline.len());
            for (i, line) in fill.iter().enumerate() {
                assert_eq!(line.weights, [0.; 2]);
                for j in 0..2 {
                    let [r, g, b] = [0, 1, 2].map(|c| channels[c][i + j] as u8);
                    assert_eq!(line.colors[j], [r, g, b, 255]);
                }
            }
        }
    }

    #[test]
    #[ignore = "release performance measurements"]
    fn benchmark_curve_preview() {
        let (mesh, splines) = preview(performance::long_nurbs());
        performance::measure("NURBS color preview", 21, || {
            std::hint::black_box(line_segments(&mesh, &splines));
        });
    }
}
