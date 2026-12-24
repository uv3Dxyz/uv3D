//! UV-space, tiled CPU baking. Each worker owns a strip of output scanlines.
use super::*;
use crate::{files, geometry::Mesh, modeling::surface_map::Surface, renderer::texture::Map};
use glam::{Vec2 as V2, Vec3};
use image::ImageEncoder;
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Progress {
    stopped: AtomicBool,
    rows: AtomicUsize,
}
impl Progress {
    pub(super) fn show(&self, ui: &mut Ui, size: usize) {
        let rows = self.rows.load(Ordering::Relaxed);
        ui.add(ProgressBar::new(rows as f32 / size as f32).show_percentage());
        if self.cancelled() {
            ui.weak("Cancelling…");
        } else if rows < size && ui.button("Cancel bake").clicked() {
            self.stopped.store(true, Ordering::Relaxed);
        }
    }
    fn cancelled(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

#[test]
fn bakes_png_in_all_modes_and_detects_empty_tiles() {
    let scene = super::tests::textured();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("texture.png");
    let mut settings = Settings {
        size: 64,
        rays: 4,
        ..Default::default()
    };
    for mode in [Map::Color, Map::Normal, Map::Displacement, Map::Occlusion] {
        settings.map = mode;
        settings
            .write(&path, &scene, Some(&scene), &Progress::default())
            .unwrap();
        let image = image::open(&path).unwrap();
        assert_eq!(image.width(), 64);
        let preview = crate::renderer::texture::Image::load(&path).unwrap();
        assert_eq!(preview.dimensions(), (64, 64));
        if mode == Map::Displacement {
            assert_eq!(image.color(), image::ColorType::L16);
            assert!(image.to_luma16().pixels().all(|v| v[0].abs_diff(32768) < 4));
        }
        if mode == Map::Normal {
            assert!(image.to_rgb8().pixels().any(|v| v[2] > 250));
        }
    }
    settings.tile = 1002;
    assert!(settings.raster(&scene, None, &Progress::default()).is_err());
    let progress = Progress::default();
    progress.stopped.store(true, Ordering::Relaxed);
    let before = std::fs::read(&path).unwrap();
    assert!(settings.write(&path, &scene, None, &progress).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[derive(Clone, Copy)]
pub(super) struct Settings {
    pub(super) map: Map,
    pub(super) size: usize,
    padding: u32,
    pub(super) tile: u32,
    distance: f32,
    range: f32,
    rays: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            map: Map::Normal,
            size: 1024,
            padding: 4,
            tile: 1001,
            distance: 0.,
            range: 0.1,
            rays: 16,
        }
    }
}
#[derive(Clone, Copy)]
struct Triangle {
    tri: [u32; 3],
    uv: [V2; 3],
}

fn occlusion(surface: &Surface, p: Vec3, n: Vec3, rays: u32, radius: f32) -> f32 {
    let (a, b) = n.any_orthonormal_pair();
    let mut visible = 0;
    for i in 0..rays {
        let r = (i as f32 + 0.5) / rays as f32;
        let (sin, cos) = (i as f32 * 2.3999631).sin_cos();
        let dir = (a * cos + b * sin) * r.sqrt() + n * (1. - r).sqrt();
        let start = p + n * (radius * 0.0001).max(1e-7);
        if surface.ray(start, dir, radius).is_none() {
            visible += 1;
        }
    }
    visible as f32 / rays as f32
}

fn colors(scene: &Scene, mesh: &Mesh) -> Vec<Vec3> {
    surface_map::colors(&scene.parts, mesh)
        .into_iter()
        .map(|[r, g, b, _]| Vec3::new(r as f32, g as f32, b as f32) / 255.)
        .collect()
}

fn dilate(pixels: &mut [u32], width: usize, steps: u32) {
    let mut changed = Vec::new();
    for _ in 0..steps {
        changed.clear();
        for (i, &v) in pixels.iter().enumerate() {
            if v != 0 {
                continue;
            }
            for j in [i.wrapping_sub(width), i + width, i.wrapping_sub(1), i + 1] {
                if let Some(&v) = pixels.get(j)
                    && v != 0
                    && (i / width == j / width || i % width == j % width)
                {
                    changed.push((i, v));
                    break;
                }
            }
        }
        if changed.is_empty() {
            break;
        }
        for &(i, v) in &changed {
            pixels[i] = v;
        }
    }
}

impl Settings {
    pub(super) fn ui(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        for (kind, label) in [
            (Map::Normal, "Tangent normal · +Y"),
            (Map::Displacement, "Displacement · 16 bit"),
            (Map::Color, "Vertex color"),
            (Map::Occlusion, "Ambient occlusion"),
        ] {
            ui.radio_value(&mut self.map, kind, label);
        }
        ui.horizontal(|ui| {
            for n in [512, 1024, 2048, 4096] {
                ui.selectable_value(&mut self.size, n, n.to_string());
            }
        });
        ui.add(
            DragValue::new(&mut self.tile)
                .range(1001..=9999)
                .prefix("Tile  "),
        );
        ui.add(Slider::new(&mut self.padding, 0..=32).text("Padding px"));
        ui.add(
            DragValue::new(&mut self.distance)
                .range(0.0..=1e6)
                .speed(0.001)
                .prefix("Max distance  "),
        );
        ui.small("Zero allows any distance.");
        if matches!(self.map, Map::Occlusion | Map::Displacement) {
            let label = if self.map == Map::Occlusion {
                "Ray length  "
            } else {
                "Displacement ± "
            };
            ui.add(
                DragValue::new(&mut self.range)
                    .range(0.000001..=1e6)
                    .speed(0.001)
                    .prefix(label),
            );
        }
        if self.map == Map::Occlusion {
            ui.add(Slider::new(&mut self.rays, 4..=64).text("Rays"));
        }
        if ui.button("Bake PNG…").clicked() {
            return rfd::FileDialog::new()
                .add_filter("PNG", &["png"])
                .set_file_name(format!(
                    "{}.{}.png",
                    match self.map {
                        Map::Color => "color",
                        Map::Normal => "normal",
                        Map::Occlusion => "ao",
                        Map::Displacement => "height",
                    },
                    self.tile
                ))
                .save_file()
                .map(|p| p.with_extension("png"));
        }
        None
    }

    fn raster(
        &self,
        low: &Scene,
        high: Option<&Scene>,
        progress: &Progress,
    ) -> Result<(Vec<u32>, usize), &'static str> {
        if progress.cancelled() {
            return Err("Bake cancelled.");
        }
        const ROWS: usize = 16;
        let (mesh, points) = surface_map::evaluated(&low.parts)?;
        let normals = surface_map::normals(&low.parts, &mesh);
        let (coords, rings) = surface_map::coordinates(&low.parts, &mesh);
        if rings.is_empty() {
            return Err("The destination needs UVs. Add UV Unwrap first.");
        }
        let surface = match high {
            Some(h) => Some(Surface::new(&h.parts)?),
            None if self.map == Map::Occlusion => Some(Surface::new(&low.parts)?),
            _ => None,
        };
        let colors = if self.map == Map::Color {
            colors(
                high.unwrap_or(low),
                surface.as_ref().map_or(&mesh, |s| &s.mesh),
            )
        } else {
            vec![]
        };
        let size = self.size;
        let tile = self.tile - 1001;
        let offset = V2::new((tile % 10) as f32, (tile / 10) as f32);
        let mut triangles = Vec::new();
        let mut bins = vec![vec![]; size.div_ceil(ROWS)];
        let mut references = 0usize;
        for (&f, &tri) in mesh
            .faces
            .triangle_faces
            .iter()
            .zip(mesh.indices.as_chunks::<3>().0)
        {
            let face = mesh.faces.get(f as usize);
            let lookup = |v| {
                let j = face.iter().position(|&i| i == v)?;
                let uv = V2::from(coords[rings[f as usize][j]? as usize]) - offset;
                Some(V2::new(uv.x, 1. - uv.y) * size as f32)
            };
            let [Some(a), Some(b), Some(c)] = tri.map(lookup) else {
                continue;
            };
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            if max.min_element() < 0.
                || min.max_element() >= size as f32
                || (b - a).perp_dot(c - a).abs() < 1e-9
            {
                continue;
            }
            let last = (max.y as usize / ROWS).min(bins.len() - 1);
            references += last + 1 - min.y as usize / ROWS;
            if references > 64_000_000 {
                return Err(
                    "UV overlap exceeds the bake memory limit. Repack the UVs or reduce resolution.",
                );
            }
            if progress.cancelled() {
                return Err("Bake cancelled.");
            }
            for bin in &mut bins[min.y as usize / ROWS..=last] {
                bin.push(triangles.len() as u32);
            }
            triangles.push(Triangle { tri, uv: [a, b, c] });
        }
        let mut pixels = vec![0u32; size * size];
        pixels
            .par_chunks_mut(size * ROWS)
            .enumerate()
            .for_each(|(bin, strip)| {
                let first = bin * ROWS;
                for &id in &bins[bin] {
                    if progress.cancelled() {
                        return;
                    }
                    let Triangle { tri, uv: [a, b, c] } = triangles[id as usize];
                    let lo = a.min(b).min(c);
                    let hi = a.max(b).max(c);
                    let d = b - a;
                    let e = c - a;
                    let det = d.perp_dot(e);
                    let [p, q, r] = tri.map(|i| points[i as usize]);
                    let tangent = ((q - p) * e.y - (r - p) * d.y) / det;
                    let bitangent = ((r - p) * d.x - (q - p) * e.x) / det;
                    for y in first.max(lo.y as usize)
                        ..(first + strip.len() / size).min(hi.y.ceil() as usize)
                    {
                        for x in lo.x as usize..size.min(hi.x.ceil() as usize) {
                            if x % 64 == 0 && progress.cancelled() {
                                return;
                            }
                            let px = &mut strip[(y - first) * size + x];
                            if *px != 0 {
                                continue;
                            }
                            let delta = V2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
                            let u = delta.perp_dot(e) / det;
                            let v = d.perp_dot(delta) / det;
                            if u.min(v).min(1. - u - v) < -1e-5 {
                                continue;
                            }
                            let blend = |data: &[Vec3]| {
                                let [a, b, c] = tri.map(|i| data[i as usize]);
                                a * (1. - u - v) + b * u + c * v
                            };
                            let pos = blend(&points);
                            let n = blend(&normals)
                                .try_normalize()
                                .unwrap_or_else(|| (q - p).cross(r - p).normalize_or_zero());
                            if n == Vec3::ZERO {
                                continue;
                            }
                            let hit = if let Some(source) = &surface {
                                let Some(s) = source.closest(pos) else {
                                    continue;
                                };
                                if self.distance > 0. && s.signed.abs() > self.distance {
                                    continue;
                                }
                                Some((source, s))
                            } else {
                                None
                            };
                            let normal = hit
                                .map_or(n, |(src, s)| s.normal(src).try_normalize().unwrap_or(n));
                            let point = hit.map_or(pos, |(src, s)| s.point(src));
                            let color = match self.map {
                                Map::Normal => {
                                    let t = (tangent - n * n.dot(tangent)).normalize_or_zero();
                                    let b = n.cross(t) * n.cross(t).dot(bitangent).signum();
                                    Vec3::new(normal.dot(t), normal.dot(b), normal.dot(n)) * 0.5
                                        + 0.5
                                }
                                Map::Color => hit.map_or_else(
                                    || blend(&colors),
                                    |(_, s)| s.blend(|i| colors[i as usize]),
                                ),
                                Map::Occlusion => Vec3::splat(occlusion(
                                    surface.as_ref().unwrap(),
                                    point,
                                    normal,
                                    self.rays,
                                    self.range,
                                )),
                                Map::Displacement => {
                                    let value = ((point - pos).dot(n) / self.range * 0.5 + 0.5)
                                        .clamp(0., 1.);
                                    *px = 0x1000000 | (value * 65535.).round() as u32;
                                    continue;
                                }
                            };
                            let [r, g, b] = color.to_array().map(|x| (x * 255.).round() as u8);
                            *px = u32::from_le_bytes([r, g, b, 1]);
                        }
                    }
                }
                progress
                    .rows
                    .fetch_add(strip.len() / size, Ordering::Relaxed);
            });
        if progress.cancelled() {
            return Err("Bake cancelled.");
        }
        drop(triangles);
        drop(bins);
        drop(surface);
        let covered = pixels.iter().filter(|&&v| v != 0).count();
        if covered == 0 {
            return Err("No covered pixels. Check UVs, tile and projection distance.");
        }
        dilate(&mut pixels, size, self.padding);
        Ok((pixels, covered))
    }
    pub(super) fn write(
        &self,
        path: &Path,
        low: &Scene,
        high: Option<&Scene>,
        progress: &Progress,
    ) -> Result<String, String> {
        let (pixels, count) = self.raster(low, high, progress)?;
        if progress.cancelled() {
            return Err("Bake cancelled.".into());
        }
        let size = self.size as u32;
        files::write_binary(path, |w| {
            let encoder = image::codecs::png::PngEncoder::new(w);
            if self.map == Map::Displacement {
                let values: Vec<_> = pixels
                    .iter()
                    .map(|&v| if v == 0 { 32768 } else { v as u16 })
                    .collect();
                encoder.write_image(
                    bytemuck::cast_slice(&values),
                    size,
                    size,
                    image::ExtendedColorType::L16,
                )
            } else {
                let values: Vec<_> = pixels
                    .iter()
                    .flat_map(|v| {
                        let [r, g, b, _] = v.to_le_bytes();
                        [r, g, b]
                    })
                    .collect();
                encoder.write_image(&values, size, size, image::ExtendedColorType::Rgb8)
            }
        })?;
        Ok(format!(
            "Baked {size} × {size} · {:.1}% coverage\n{}",
            count as f32 * 100. / (size * size) as f32,
            path.display()
        ))
    }
}
