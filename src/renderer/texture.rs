//! PNG display maps. Image decoding and mip generation run outside the UI
//! thread. An immutable image can be shared by split panels and snapshots.
use super::*;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

// WebGPU guarantees at least 256 layers. Only occupied tiles take a layer.
const MAX_LAYERS: usize = 256;
const PIXEL_BUDGET: u64 = 8192 * 8192;

// Keep both sides of the last standalone four-digit token. This lets
// albedo.1001.paint.png coexist with normal.1001.paint.png.
pub(crate) fn pattern(path: &Path) -> Option<(&str, u32, &str)> {
    let stem = path.file_stem()?.to_str()?;
    let bytes = stem.as_bytes();
    bytes.windows(4).enumerate().rev().find_map(|(i, digits)| {
        if !digits.iter().all(u8::is_ascii_digit)
            || (i > 0 && bytes[i - 1].is_ascii_digit())
            || bytes.get(i + 4).is_some_and(u8::is_ascii_digit)
        {
            return None;
        }
        let tile = stem[i..i + 4].parse().ok()?;
        (tile >= 1001).then_some((&stem[..i], tile, &stem[i + 4..]))
    })
}

pub(crate) fn tile_number(path: &Path) -> Option<u32> {
    pattern(path).map(|(_, tile, _)| tile)
}

pub(crate) fn discover(path: &Path) -> Result<Vec<(u32, PathBuf)>, String> {
    let (prefix, _, suffix) =
        pattern(path).ok_or("Choose a numbered PNG, such as albedo.1001.png")?;
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut files = vec![];
    for entry in fs::read_dir(folder).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let file = entry.path();
        if file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            && let Some((a, number, b)) = pattern(&file)
            && (a, b) == (prefix, suffix)
            && entry.file_type().map_err(|e| e.to_string())?.is_file()
        {
            files.push((number, file));
            if files.len() > MAX_LAYERS {
                return Err(format!(
                    "Workbench supports up to {MAX_LAYERS} occupied UDIM tiles per set"
                ));
            }
        }
    }
    files.sort_unstable_by_key(|p| p.0);
    if files.is_empty() {
        return Err("No matching UDIM tiles found".into());
    }
    if let Some(pair) = files.windows(2).find(|p| p[0].0 == p[1].0) {
        return Err(format!("Duplicate UDIM tile {}", pair[0].0));
    }
    Ok(files)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[repr(u8)]
pub(crate) enum Map {
    #[default]
    Color = 1,
    Normal,
    Occlusion,
    Displacement,
}

pub(crate) struct Image {
    layers: Vec<Vec<RgbaImage>>,
    // Empty for the freely positioned single-image mode.
    pub tiles: Vec<u32>,
    pub resized: bool,
}

impl Image {
    pub(super) fn bytes(&self) -> u64 {
        self.layers
            .iter()
            .flatten()
            .map(|img| img.as_raw().len() as u64)
            .sum()
    }
    fn reader(path: &Path) -> Result<image::ImageReader<std::io::BufReader<fs::File>>, String> {
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        let mut reader =
            image::ImageReader::with_format(std::io::BufReader::new(file), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(512 * 1024 * 1024);
        reader.limits(limits);
        Ok(reader)
    }

    pub fn load(path: &Path) -> Result<Arc<Self>, String> {
        let source = Self::reader(path)?
            .decode()
            .map_err(|e| e.to_string())?
            .into_rgba8();
        Ok(Arc::new(Self {
            layers: vec![Self::mips(source)],
            tiles: vec![],
            resized: false,
        }))
    }

    pub fn udim(path: &Path) -> Result<Arc<Self>, String> {
        let files = discover(path)?;
        let (mut width, mut height) = (0, 0);
        for (number, path) in &files {
            let (w, h) = Self::reader(path)?
                .into_dimensions()
                .map_err(|e| format!("Tile {number} · {e}"))?;
            if w == 0 || h == 0 || w > 8192 || h > 8192 {
                return Err(format!("Tile {number} exceeds the 8192 × 8192 limit"));
            }
            width = width.max(w);
            height = height.max(h);
        }
        // Bound memory for large sets and decode just one source at a time.
        // Array layers need a common size. The files on disk stay untouched.
        while u64::from(width) * u64::from(height) * files.len() as u64 > PIXEL_BUDGET {
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        let mut layers = Vec::with_capacity(files.len());
        let mut tiles = Vec::with_capacity(files.len());
        let mut resized = false;
        for (number, path) in files {
            let mut source = Self::reader(&path)?
                .decode()
                .map_err(|e| format!("Tile {number} · {e}"))?
                .into_rgba8();
            if source.dimensions() != (width, height) {
                resized = true;
                source = image::imageops::resize(
                    &source,
                    width,
                    height,
                    image::imageops::FilterType::Triangle,
                );
            }
            layers.push(Self::mips(source));
            tiles.push(number);
        }
        Ok(Arc::new(Self {
            layers,
            tiles,
            resized,
        }))
    }

    fn mips(source: RgbaImage) -> Vec<RgbaImage> {
        let mut levels = vec![source];
        loop {
            let prev = levels.last().unwrap();
            let (w, h) = prev.dimensions();
            if w == 1 && h == 1 {
                break;
            }
            levels.push(image::imageops::resize(
                prev,
                (w / 2).max(1),
                (h / 2).max(1),
                image::imageops::FilterType::Triangle,
            ));
        }
        levels
    }

    pub fn dimensions(&self) -> (u32, u32) {
        self.layers[0][0].dimensions()
    }
}

#[derive(Clone)]
pub(crate) struct TextureMap {
    pub image: Arc<Image>,
    pub map: Map,
    pub tile: u32,
}

impl TextureMap {
    pub(super) fn parameters(&self) -> [f32; 4] {
        let tile = self.tile - 1001;
        [
            (tile % 10) as f32,
            (tile / 10) as f32,
            self.map as u8 as f32,
            f32::from(!self.image.tiles.is_empty()),
        ]
    }
}

pub(super) struct Images {
    pub layout: BindGroupLayout,
    sampler: Sampler,
    pub fallback: BindGroup,
}

pub(super) fn array_view(device: &Device, queue: &Queue, image: &Image) -> TextureView {
    let (width, height) = image.dimensions();
    let tex = device.create_texture(&TextureDescriptor {
        label: Some("Workbench image texture"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: image.layers.len() as u32,
        },
        mip_level_count: image.layers[0].len() as u32,
        sample_count: 1,
        dimension: TextureDimension::D2,
        // The viewport and baked PNG colors use the same display encoding.
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, levels) in image.layers.iter().enumerate() {
        for (i, level) in levels.iter().enumerate() {
            queue.write_texture(
                TexelCopyTextureInfo {
                    mip_level: i as u32,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    ..tex.as_image_copy()
                },
                level.as_raw(),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(level.width() * 4),
                    rows_per_image: None,
                },
                Extent3d {
                    width: level.width(),
                    height: level.height(),
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    tex.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub(super) const TILES: usize = 9999 - 1001 + 1;

pub(super) fn tile_indices(image: &Image, lookup: &mut [u32]) {
    for (layer, number) in image.tiles.iter().enumerate() {
        lookup[(number - 1001) as usize] = layer as u32 + 1;
    }
}

fn upload(
    device: &Device,
    queue: &Queue,
    layout: &BindGroupLayout,
    sampler: &Sampler,
    image: &Image,
) -> BindGroup {
    let view = array_view(device, queue, image);
    let mut lookup = vec![0u32; TILES];
    tile_indices(image, &mut lookup);
    let indices = device.create_buffer_init(&BufferInitDescriptor {
        label: Some("UDIM layer indices"),
        contents: bytemuck::cast_slice(&lookup),
        usage: BufferUsages::STORAGE,
    });
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("Workbench image"),
        layout,
        entries: &[
            BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&view),
            },
            BindGroupEntry {
                binding: 1,
                resource: BindingResource::Sampler(sampler),
            },
            BindGroupEntry {
                binding: 2,
                resource: indices.as_entire_binding(),
            },
        ],
    })
}

impl Images {
    pub fn new(device: &Device, queue: &Queue) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Workbench image inputs"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Filtered Workbench image"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        let fallback = upload(
            device,
            queue,
            &layout,
            &sampler,
            &Image {
                layers: vec![vec![RgbaImage::new(1, 1)]],
                tiles: vec![],
                resized: false,
            },
        );
        Self {
            layout,
            sampler,
            fallback,
        }
    }

    pub fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        cached: &mut Option<(Arc<Image>, BindGroup)>,
        map: Option<&TextureMap>,
    ) {
        let Some(map) = map else {
            *cached = None;
            return;
        };
        if cached
            .as_ref()
            .is_none_or(|(last, _)| !Arc::ptr_eq(last, &map.image))
        {
            let group = upload(device, queue, &self.layout, &self.sampler, &map.image);
            *cached = Some((map.image.clone(), group));
        }
    }
}
