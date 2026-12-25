//! Optional compute on the viewport Vulkan device. CPU and background callers
//! without a device keep the original evaluator. No GPU handles enter a graph.
use eframe::egui_wgpu::RenderState;
use glam::{Mat4, Vec3};
pub(crate) const MIN_WORK: usize = 131072;
use std::cell::RefCell;
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    *,
};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Settings {
    matrix: [f32; 16],
    flags: [u32; 4],
}

thread_local! {
    static COMPUTE:RefCell<Option<Compute>>=const{RefCell::new(None)};
}
struct Compute {
    device: Device,
    queue: Queue,
    pipeline: ComputePipeline,
    limit: u64,
    count: u64,
}

pub(crate) fn setup(state: Option<&RenderState>, enabled: bool, limit: u64) -> u64 {
    COMPUTE.with_borrow_mut(|slot| {
        if !enabled {
            *slot = None;
            return 0;
        }
        if let Some(g) = slot {
            g.limit = limit;
            return g.count;
        }
        let Some(state) = state else { return 0 };
        let device = &state.device;
        let l = device.limits();
        if l.max_storage_buffers_per_shader_stage < 4
            || l.max_compute_invocations_per_workgroup < 128
            || l.max_compute_workgroup_size_x < 128
        {
            return 0;
        }
        let module = device.create_shader_module(include_wgsl!("modifiers.wgsl"));
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("Geometry modifiers"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        *slot = Some(Compute {
            device: device.clone(),
            queue: state.queue.clone(),
            pipeline,
            limit,
            count: 0,
        });
        0
    })
}

pub(crate) fn available() -> bool {
    COMPUTE.with_borrow(|slot| slot.is_some())
}

impl Compute {
    fn accepts(&self, count: usize, edges: usize) -> bool {
        let l = self.device.limits();
        let size = count as u64 * 16;
        let adjacency = edges as u64 * 4;
        count > 0
            && count.div_ceil(128) <= l.max_compute_workgroups_per_dimension as usize
            && size.max(adjacency) <= l.max_storage_buffer_binding_size
            && size.max(adjacency) <= l.max_buffer_size
            && size * 3 + adjacency + (count as u64 + 1) * 4 + 128 <= self.limit
    }

    fn execute(
        &mut self,
        src: &[[f32; 4]],
        offsets: &[u32],
        neighbors: &[u32],
        settings: Settings,
        iterations: u32,
    ) -> Option<Vec<[f32; 3]>> {
        let device = &self.device;
        let upload = |contents: &[u8], usage| {
            device.create_buffer_init(&BufferInitDescriptor {
                label: Some("Modifier input"),
                contents,
                usage,
            })
        };
        let storage = BufferUsages::STORAGE;
        let rw = storage | BufferUsages::COPY_SRC;
        let a = upload(bytemuck::cast_slice(src), rw);
        let b = device.create_buffer(&BufferDescriptor {
            label: Some("Modifier output"),
            size: a.size(),
            usage: rw,
            mapped_at_creation: false,
        });
        let offsets = upload(bytemuck::cast_slice(offsets), storage);
        let neighbors = upload(bytemuck::cast_slice(neighbors), storage);
        let settings = upload(bytemuck::bytes_of(&settings), BufferUsages::UNIFORM);
        let bind = |r: &Buffer, w: &Buffer| {
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: r.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: w.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: offsets.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: neighbors.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: settings.as_entire_binding(),
                    },
                ],
            })
        };
        let groups = [bind(&a, &b), bind(&b, &a)];
        let read = device.create_buffer(&BufferDescriptor {
            label: Some("Geometry readback"),
            size: a.size(),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            for i in 0..iterations {
                pass.set_bind_group(0, &groups[(i % 2) as usize], &[]);
                pass.dispatch_workgroups(src.len().div_ceil(128) as u32, 1, 1);
            }
        }
        encoder.copy_buffer_to_buffer(
            if iterations.is_multiple_of(2) { &a } else { &b },
            0,
            &read,
            0,
            read.size(),
        );
        let index = self.queue.submit([encoder.finish()]);
        let (send, recv) = std::sync::mpsc::channel();
        read.slice(..).map_async(MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        device
            .poll(PollType::Wait {
                submission_index: Some(index),
                timeout: Some(std::time::Duration::from_secs(8)),
            })
            .ok()?;
        recv.try_recv().ok()?.ok()?;
        let data = read.slice(..).get_mapped_range().ok()?;
        let values: &[[f32; 4]] = bytemuck::try_cast_slice(&data).ok()?;
        let mut result = Vec::with_capacity(src.len());
        for v in values {
            let p = Vec3::new(v[0], v[1], v[2]);
            if !p.length_squared().is_finite() {
                return None;
            }
            result.push(p.to_array());
        }
        self.count += 1;
        Some(result)
    }
}

pub(crate) fn smooth(
    points: &[Vec3],
    offsets: &[usize],
    neighbors: &[u32],
    ids: &[u32],
    rates: &[f32],
    axes: [bool; 3],
    passes: u32,
) -> Option<Vec<[f32; 3]>> {
    if ids.len().saturating_mul(passes as usize) < MIN_WORK || neighbors.is_empty() {
        return None;
    }
    COMPUTE.with_borrow_mut(|slot| {
        let gpu = slot.as_mut()?;
        if !gpu.accepts(points.len(), neighbors.len()) {
            return None;
        }
        let mut src: Vec<_> = points.iter().map(|p| p.extend(0.).to_array()).collect();
        for (&id, &rate) in ids.iter().zip(rates) {
            src[id as usize][3] = rate;
        }
        let offsets: Vec<_> = offsets.iter().map(|&v| v as u32).collect();
        let [x, y, z] = axes.map(u32::from);
        let out = gpu.execute(
            &src,
            &offsets,
            neighbors,
            Settings {
                matrix: Mat4::IDENTITY.to_cols_array(),
                flags: [x, y, z, 0],
            },
            passes,
        )?;
        Some(ids.iter().map(|&i| out[i as usize]).collect())
    })
}

pub(crate) fn transform(
    matrix: Mat4,
    count: usize,
    input: impl FnOnce() -> Vec<[f32; 4]>,
) -> Option<Vec<[f32; 3]>> {
    if count < MIN_WORK {
        return None;
    }
    COMPUTE.with_borrow_mut(|slot| {
        let gpu = slot.as_mut()?;
        if !gpu.accepts(count, 1) {
            return None;
        }
        gpu.execute(
            &input(),
            &[0],
            &[0],
            Settings {
                matrix: matrix.to_cols_array(),
                flags: [0, 0, 0, 1],
            },
            1,
        )
    })
}
