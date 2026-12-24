//! Native Cycles combined-pass baking. Rasterize the UVs into triangle
//! references, then let Cycles shade the original scene at those points.
use super::*;
use crate::{graph::Graph, renderer::workbench, viewport::MeshCache};
use glam::Vec2;
use std::{collections::BTreeMap, path::Path};

const BLOCK: usize = 1024;
const EMPTY: u32 = u32::MAX;

struct Face {
    index: u32,
    uv: [Vec2; 3],
}

type Parts = BTreeMap<usize, Vec<Face>>;

fn tiles(mesh: &Mesh, size: usize) -> Result<BTreeMap<u32, Parts>, String> {
    let mut result = BTreeMap::<u32, Parts>::new();
    let mut local = BTreeMap::<usize, u32>::new();
    // bridge.cpp groups triangles by part without reordering within a part.
    for tri in mesh.indices.as_chunks::<3>().0 {
        let part = mesh.vertices[tri[0] as usize].part as usize;
        let next = local.entry(part).or_default();
        let index = *next;
        *next += 1;
        let uv = tri.map(|v| Vec2::from(mesh.vertices[v as usize].texture_uv()));
        if uv.iter().any(|&p| p == Vec2::splat(-1.) || !p.is_finite()) {
            continue;
        }
        let [a, b, c] = uv;
        if (a - c).perp_dot(b - c).abs() < 1e-12 {
            continue;
        }
        let lo = a.min(b).min(c).floor().max(Vec2::ZERO).as_ivec2();
        let hi = a.max(b).max(c).ceil().min(Vec2::new(10., 900.)).as_ivec2();
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let id = (1001 + 10 * y + x) as u32;
                if id > 9999 {
                    continue;
                }
                let offset = Vec2::new(x as f32, y as f32);
                result
                    .entry(id)
                    .or_default()
                    .entry(part)
                    .or_default()
                    .push(Face {
                        index,
                        uv: uv.map(|p| (p - offset) * size as f32),
                    });
                if result.len() > 256 || result.len() * size * size > 128 * 1024 * 1024 {
                    return Err(
                        "Too many UV tiles for this resolution. Reduce the size or tile count."
                            .into(),
                    );
                }
            }
        }
    }
    Ok(result)
}

struct Passes {
    primitive: Vec<[f32; 3]>,
    differential: Vec<[f32; 4]>,
}

impl Passes {
    fn rasterize(faces: &[Face], offset: Vec2, width: usize, height: usize) -> Option<Self> {
        let mut passes = None;
        for face in faces {
            let [a, b, c] = face.uv.map(|p| p - offset);
            let lo = a.min(b).min(c).floor().max(Vec2::ZERO).as_uvec2();
            let hi = a
                .max(b)
                .max(c)
                .ceil()
                .min(Vec2::new(width as f32, height as f32))
                .max(Vec2::ZERO)
                .as_uvec2();
            if lo.x >= hi.x || lo.y >= hi.y {
                continue;
            }
            let ac = a - c;
            let bc = b - c;
            let area = ac.perp_dot(bc);
            if !area.is_finite() || area.abs() < 1e-12 {
                continue;
            }
            // Cycles' input convention stores weights of vertices A and B.
            // Their partial derivatives drive shader filtering and sample jitter.
            let du = Vec2::new(bc.y, -bc.x) / area;
            let dv = Vec2::new(-ac.y, ac.x) / area;
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - c;
                    let (u, v) = (p.dot(du), p.dot(dv));
                    if u >= -1e-6 && v >= -1e-6 && u + v <= 1.000001 {
                        let data = passes.get_or_insert_with(|| Self {
                            primitive: vec![[0., 0., f32::from_bits(EMPTY)]; width * height],
                            differential: vec![[0.; 4]; width * height],
                        });
                        let i = y as usize * width + x as usize;
                        data.primitive[i] = [u, v, f32::from_bits(face.index)];
                        data.differential[i] = [du.x, du.y, dv.x, dv.y];
                    }
                }
            }
        }
        passes
    }
}

// Use a geometric coverage mask so transparent texels stay transparent.
// Pad after joining the blocks, including seams between adjacent blocks.
fn margin(rgba: &mut [[u8; 4]], coverage: &mut [u8], size: usize) {
    for step in 1..=4 {
        for i in 0..coverage.len() {
            if coverage[i] != 0 {
                continue;
            }
            let x = i % size;
            for j in [
                (x > 0).then(|| i - 1),
                (x + 1 < size).then_some(i + 1),
                i.checked_sub(size),
                (i + size < coverage.len()).then_some(i + size),
            ]
            .into_iter()
            .flatten()
            {
                if (1..=step).contains(&coverage[j]) {
                    rgba[i] = rgba[j];
                    coverage[i] = step + 1;
                    break;
                }
            }
        }
    }
}

pub(crate) fn surface(
    scene: &Scene,
    graph: &Graph,
    mut wb: Workbench,
    size: usize,
    folder: &Path,
) -> Result<Vec<u32>, String> {
    if !(1..=4096).contains(&size) {
        return Err("Invalid bake resolution".into());
    }
    let mut cache = MeshCache::default();
    let source = cache.update(scene, None);
    let (mesh, channels) = cache.cycles_mesh(scene, source, graph);
    if !channels.uv {
        return Err("Connect UV or UV Unwrap before Material to bake the surface.".into());
    }
    if let Some(message) = channels.warning {
        return Err(message);
    }
    let atlas = tiles(&mesh, size)?;
    wb.engine = workbench::Engine::Cycles;
    wb.nodes = true;
    // BakeManager samples along the surface normal rather than casting
    // camera rays. The session still requires a valid camera transform.
    let camera = Camera {
        matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -1., 4.],
        height: 0.8,
        ortho: false,
    };
    let mut frame = Frame::new(scene, mesh, true, camera, wb, [size; 2], 0)
        .with_time(channels.time)
        .with_fields(channels.fields);
    let mut written = vec![];
    for (number, parts) in atlas {
        let mut rgba = vec![[0u8; 4]; size * size];
        let mut coverage = vec![0u8; size * size];
        for (part, faces) in parts {
            for y in (0..size).step_by(BLOCK) {
                for x in (0..size).step_by(BLOCK) {
                    let (w, h) = (BLOCK.min(size - x), BLOCK.min(size - y));
                    let Some(data) = Passes::rasterize(&faces, Vec2::new(x as f32, y as f32), w, h)
                    else {
                        continue;
                    };
                    frame.size = [w, h];
                    let mut out = Output::new(&frame);
                    out.bake = true;
                    // The backend reads these two buffers synchronously during render_pass.
                    out.render_pass(
                        &frame,
                        Some(&Bake {
                            part: part as i32,
                            primitive: data.primitive.as_ptr().cast(),
                            differential: data.differential.as_ptr().cast(),
                        }),
                    )?;
                    let progress = out.progress.lock().unwrap();
                    let pixels = progress.pixels.as_ref().ok_or("Missing baked pixels")?;
                    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        let row = h - 1 - i / w;
                        if data.primitive[row * w + i % w][2].to_bits() != EMPTY {
                            let dest = (size - 1 - y - row) * size + x + i % w;
                            rgba[dest] = *p;
                            coverage[dest] = 1;
                        }
                    }
                }
            }
        }
        if !coverage.contains(&1) {
            continue;
        }
        margin(&mut rgba, &mut coverage, size);
        let path = folder.join(format!("surface.{number}.png"));
        image::save_buffer(
            path,
            rgba.as_flattened(),
            size as u32,
            size as u32,
            image::ColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
        written.push(number);
    }
    Ok(written)
}
