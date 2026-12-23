//! Captured view-space lighting. The picker and GPU sample the same maps.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum MatCap {
    #[default]
    Material,
    Porcelain,
    Clay,
    Graphite,
    Copper,
    Pearl,
    Chrome,
}
const SIDE: u32 = 256;
impl MatCap {
    pub const ALL: [Self; 7] = [
        Self::Material,
        Self::Porcelain,
        Self::Clay,
        Self::Graphite,
        Self::Copper,
        Self::Pearl,
        Self::Chrome,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Porcelain => "Porcelain",
            Self::Clay => "Clay",
            Self::Graphite => "Graphite",
            Self::Copper => "Copper",
            Self::Pearl => "Pearl",
            Self::Chrome => "Chrome",
        }
    }

    fn shade(self, n: Vec3) -> Vec3 {
        let v = Vec3::Z;
        let reflection = 2. * n.z * n - v;
        let key = Vec3::new(-0.54, 0.64, 0.55).normalize();
        let fill = Vec3::new(0.65, 0.04, 0.76).normalize();
        let sky = 0.5 + 0.5 * n.y;
        let rim = (1. - n.z).powi(3);
        let diffuse = (n.dot(key) * 0.82 + 0.18).max(0.);
        let bounce = n.dot(fill).max(0.);
        let sheen = reflection.dot(key).max(0.);
        let strip = |center: f32, width: f32| {
            ((width - (reflection.x - center).abs()) * 24. + 0.5).clamp(0., 1.)
                * ((0.95 - reflection.y.abs()) * 18.).clamp(0., 1.)
        };
        let studio = (0.18 + 0.34 * reflection.y + 0.26 * reflection.y.abs()).max(0.04)
            + 0.74 * strip(-0.72, 0.10)
            + 0.4 * strip(0.61, 0.035)
            + 0.36 * strip(0.76, 0.045)
            + 0.64 * sheen.powi(22)
            + 0.12 * rim;
        match self {
            Self::Material => {
                Vec3::new(0.72, 0.67, 0.94) * (0.4 + diffuse * 0.56 + bounce * 0.13)
                    + Vec3::splat(sheen.powi(14) * 0.22)
            }
            Self::Porcelain => {
                Vec3::splat(
                    0.16 + sky * 0.20 + 0.53 * diffuse + 0.14 * bounce + 0.15 * sheen.powi(12),
                ) + Vec3::new(0.09, 0.14, 0.20) * rim
                    + Vec3::new(0.04, 0.02, 0.) * (1. - sky)
            }
            Self::Clay => {
                Vec3::new(0.92, 0.48, 0.32) * (0.23 + 0.65 * diffuse + 0.19 * sky)
                    + Vec3::new(0.32, 0.18, 0.12) * sheen.powi(7)
                    + Vec3::new(0.10, 0.17, 0.2) * rim
            }
            Self::Graphite => {
                Vec3::new(0.64, 0.72, 0.84) * (0.095 + 0.26 * diffuse + 0.10 * sky + 0.30 * rim)
                    + Vec3::splat(
                        0.51 * sheen.powi(29) + 0.24 * reflection.dot(fill).max(0.).powi(16),
                    )
            }
            Self::Copper => {
                Vec3::new(1.0, 0.53, 0.24) * (0.12 + studio * 0.88 + 0.19 * diffuse)
                    + Vec3::new(0.15, 0.24, 0.24) * (studio - 0.65).max(0.)
            }
            Self::Pearl => {
                Vec3::new(0.34, 0.64, 0.71) * (0.3 + 0.58 * diffuse + 0.32 * bounce)
                    + Vec3::new(0.88, 0.32, 0.62) * (0.14 + rim * 0.65)
                    + Vec3::splat(0.46 * sheen.powi(16) + 0.25 * sheen.powi(3))
            }
            Self::Chrome => {
                Vec3::new(0.88, 0.94, 1.) * studio
                    + Vec3::new(0.25, 0.16, 0.09) * (-reflection.y).max(0.)
            }
        }
    }
    fn pixels(self) -> &'static [u8] {
        static MAPS: [OnceLock<Vec<u8>>; MatCap::ALL.len()] =
            [const { OnceLock::new() }; MatCap::ALL.len()];
        MAPS[self as usize].get_or_init(|| {
            let mut bytes = Vec::with_capacity((SIDE * SIDE * 4) as usize);
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let p = (glam::vec2(x as f32 + 0.5, y as f32 + 0.5) * (2. / SIDE as f32)
                        - glam::Vec2::ONE)
                        * glam::vec2(1., -1.);
                    let n = p
                        .extend((1. - p.length_squared()).max(0.).sqrt())
                        .normalize_or_zero();
                    let rgb = self.shade(n).clamp(Vec3::ZERO, Vec3::ONE);
                    bytes.extend((rgb * 255.).round().to_array().map(|x| x as u8));
                    bytes
                        .push(((1. - p.length()) * SIDE as f32 * 0.5 * 255.).clamp(0., 255.) as u8);
                }
            }
            bytes
        })
    }
    pub fn thumbnail(self, ui: &egui::Ui) -> egui::TextureHandle {
        let key = egui::Id::unique(("Sculpt lighting", self as u8));
        if let Some(texture) = ui.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
            return texture;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([SIDE as usize; 2], self.pixels());
        let texture = ui
            .ctx()
            .load_texture(self.name(), image, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(key, texture.clone()));
        texture
    }
}

pub(super) struct Maps {
    pub view: TextureView,
    pub sampler: Sampler,
}
impl Maps {
    pub(super) fn new(state: &RenderState) -> Self {
        let texture = state.device.create_texture(&TextureDescriptor {
            label: Some("Sculpt MatCaps"),
            size: Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: MatCap::ALL.len() as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for cap in MatCap::ALL {
            state.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: cap as u32,
                    },
                    aspect: TextureAspect::All,
                },
                cap.pixels(),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * SIDE),
                    rows_per_image: Some(SIDE),
                },
                Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: 1,
                },
            );
        }
        let sampler = state.device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        Self {
            view: texture.create_view(&Default::default()),
            sampler,
        }
    }
}
