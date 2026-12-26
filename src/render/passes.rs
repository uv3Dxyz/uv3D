//! Geometry passes share the final camera and evaluated triangles. Only linked
//! passes are generated, so ordinary stills need no extra depth buffer.
use super::composite::{Image, check, process};
use crate::{geometry::Mesh, graph::Scene};
use glam::{Mat4, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, atomic::AtomicBool};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) enum Pass {
    Combined,
    Alpha,
    Depth,
    Normal,
    Albedo,
    ObjectIndex,
    MaterialIndex,
}

impl Pass {
    pub const ALL: [Self; 7] = [
        Self::Combined,
        Self::Alpha,
        Self::Depth,
        Self::Normal,
        Self::Albedo,
        Self::ObjectIndex,
        Self::MaterialIndex,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Combined => "Combined",
            Self::Depth => "Depth",
            Self::Normal => "Normal",
            Self::Albedo => "Albedo",
            Self::Alpha => "Alpha",
            Self::ObjectIndex => "Object Index",
            Self::MaterialIndex => "Material Index",
        }
    }
}

pub(super) fn extract(
    pass: Pass,
    image: &Image,
    scene: &Scene,
    mesh: &Mesh,
    vp: Mat4,
    stop: &AtomicBool,
) -> Result<Image, String> {
    let (w, h) = image.dimensions();
    match pass {
        Pass::Combined => return Ok(image.clone()),
        Pass::Alpha => {
            return process([w, h], stop, |x, y| {
                Vec3::splat(image.get_pixel(x, y)[3]).extend(1.)
            });
        }
        _ => (),
    }
    let mut buffer = image::Rgba32FImage::new(w, h);
    let mut depth = vec![f32::INFINITY; w as usize * h as usize];
    let colors: Vec<_> = scene
        .parts
        .iter()
        .flat_map(|p| {
            std::iter::once(p.material).chain(p.material_ranges.iter().map(|r| r.material))
        })
        .map(|m| Vec3::from(m.color.map(eframe::egui::ecolor::linear_f32_from_gamma_u8)))
        .collect();
    let dims = Vec2::new(w as f32, h as f32);
    for tri in mesh.indices.as_chunks::<3>().0 {
        check(stop)?;
        let vertices = tri.map(|i| &mesh.vertices[i as usize]);
        let Some(part) = scene.parts.get(vertices[0].part as usize) else {
            continue;
        };
        let world = vertices.map(|v| part.model.transform_point3(v.position.into()));
        let clip = world.map(|v| vp * v.extend(1.));
        if clip.iter().any(|c| c.w <= 0.) {
            continue;
        }
        let ndc = clip.map(|v| v.truncate() / v.w);
        let [a, b, c] =
            ndc.map(|v| (v.truncate() * Vec2::new(0.5, -0.5) + Vec2::splat(0.5)) * dims);
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 1e-8 {
            continue;
        }
        let [x0, y0] = a.min(b).min(c).max(Vec2::ZERO).as_uvec2().to_array();
        let [x1, y1] = a.max(b).max(c).ceil().min(dims).as_uvec2().to_array();
        let index = vertices[0].material_part;
        let color = match pass {
            Pass::Albedo => colors.get(index as usize).copied().unwrap_or_default(),
            Pass::Normal => {
                (world[1] - world[0])
                    .cross(world[2] - world[0])
                    .normalize_or_zero()
                    * 0.5
                    + Vec3::splat(0.5)
            }
            Pass::ObjectIndex => Vec3::splat(part.owner as f32),
            Pass::MaterialIndex => Vec3::splat((index + 1) as f32),
            _ => Vec3::ZERO,
        };
        for y in y0..y1 {
            if y % 64 == 0 {
                check(stop)?;
            }
            for x in x0..x1 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let u = (p - a).perp_dot(c - a) / area;
                let v = (b - a).perp_dot(p - a) / area;
                if u < 0. || v < 0. || u + v > 1. {
                    continue;
                }
                let bary = Vec3::new(1. - u - v, u, v);
                let z = bary.dot(Vec3::from(ndc.map(|v| v.z)));
                let slot = &mut depth[(y * w + x) as usize];
                if !(0.0..=1.).contains(&z) || z >= *slot {
                    continue;
                }
                *slot = z;
                let value = if pass == Pass::Depth {
                    // Linear camera distance for perspective and normalized
                    // near-to-far depth for orthographic projection.
                    let dist = if vp.w_axis.w == 1. && vp.z_axis.w == 0. {
                        z
                    } else {
                        1. / bary.dot(Vec3::from(clip.map(|c| 1. / c.w)))
                    };
                    Vec3::splat(dist)
                } else {
                    color
                };
                buffer.get_pixel_mut(x, y).0 = Vec4::from((value, 1.)).into();
            }
        }
    }
    Ok(Arc::new(buffer))
}
