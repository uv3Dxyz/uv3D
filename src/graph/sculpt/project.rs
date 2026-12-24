//! Build the closest-point map once, then stream one displacement layer at a time.
use super::*;
use crate::{
    modeling::surface_map::{Surface, evaluated},
    viewport::ranges,
};
use rayon::prelude::*;

impl Sculpt {
    pub(crate) fn project(
        source: &Scene,
        layers: Option<&Sculpt>,
        target: &Scene,
        distance: f32,
    ) -> Result<(Self, usize), &'static str> {
        let surface = Surface::new(&source.parts)?;
        let (mesh, points) = evaluated(&target.parts)?;
        let map: Vec<_> = points
            .par_iter()
            .map(|&p| {
                surface
                    .closest(p)
                    .filter(|s| distance <= 0. || s.point(&surface).distance(p) <= distance)
            })
            .collect();
        let hits = map.iter().flatten().count();
        if hits == 0 {
            return Err("No projection hits. Increase the search distance or register the meshes.");
        }
        let mut result = Self::default();
        if let Some(s) = layers {
            result.stack = s
                .stack
                .iter()
                .map(|l| SculptLayer {
                    offsets: Offsets::default(),
                    ..l.clone()
                })
                .collect();
            result.active = s.active;
        } else {
            result.stack[0].name = "Projected detail".into();
        }
        let sources: Vec<_> = ranges(source).collect();
        let targets: Vec<_> = ranges(target).collect();
        let inverses: Vec<_> = target.parts.iter().map(|p| p.model.inverse()).collect();
        if inverses.iter().any(|m| !m.is_finite()) {
            return Err("Target has a non-invertible transform.");
        }
        let mut dense = Vec::new();
        for (index, layer) in result.stack.iter_mut().enumerate() {
            if let Some(s) = layers {
                dense.resize(surface.points.len(), Vec3::ZERO);
                dense.fill(Vec3::ZERO);
                for r in &sources {
                    if let Some(src) = s.stack[index]
                        .offsets
                        .layers
                        .iter()
                        .find(|l| l.matches(&r.part.key))
                    {
                        for (&v, &delta) in src.vertices.iter().zip(src.offsets.iter()) {
                            dense[r.first + v as usize] =
                                r.part.model.transform_vector3(delta.into());
                        }
                    }
                }
            }
            for (r, inv) in targets.iter().zip(&inverses) {
                let n = r.len(Element::Vertex);
                let mut deltas: Vec<_> = map[r.first..r.first + n]
                    .par_iter()
                    .enumerate()
                    .filter_map(|(i, s)| {
                        let s = s.as_ref()?;
                        let d = if layers.is_some() {
                            s.blend(|j| dense[j as usize])
                        } else {
                            s.point(&surface) - points[r.first + i]
                        };
                        let local = inv.transform_vector3(d);
                        (local.is_finite() && local != Vec3::ZERO).then_some((i as u32, local))
                    })
                    .collect();
                layer.offsets.accumulate(&r.part.key, &mut deltas);
            }
        }
        if let Some(s) = layers
            && !s.paint.is_empty()
        {
            let fields: Vec<_> = sources.iter().map(|r| s.surface(&r.part.key)).collect();
            let field = |i: u32| {
                let p = surface.mesh.vertices[i as usize].part as usize;
                (fields[p], i - sources[p].first as u32)
            };
            for r in &targets {
                let paint = result.surface_mut(&r.part.key);
                let samples = &map[r.first..r.first + r.len(Element::Vertex)];
                let (mask, colors): (Vec<_>, Vec<_>) = samples
                    .par_iter()
                    .map(|sample| {
                        let mut weight = 0f32;
                        let mut rgba = [0f32; 4];
                        if let Some(s) = sample {
                            for (v, w) in s.tri.into_iter().zip(s.weights) {
                                if let (Some(f), i) = field(v) {
                                    weight += f.mask.get(i) * w;
                                    for (dst, c) in rgba.iter_mut().zip(f.colors.get(i)) {
                                        *dst += c as f32 * w;
                                    }
                                }
                            }
                        }
                        (weight.clamp(0., 1.), rgba.map(|v| v.round() as u8))
                    })
                    .unzip();
                paint.mask = PaintField::from_values(&mask);
                paint.colors = PaintField::from_values(&colors);
                if fields.iter().flatten().any(|f| !f.sets.empty()) {
                    let sets: Vec<_> = (r.face..r.face + r.len(Element::Face))
                        .into_par_iter()
                        .map(|f| {
                            let face = mesh.faces.get(f);
                            let center = face.iter().map(|&v| points[v as usize]).sum::<Vec3>()
                                / face.len() as f32;
                            let Some(hit) = surface.closest(center) else {
                                return 0;
                            };
                            if distance > 0. && center.distance(hit.point(&surface)) > distance {
                                return 0;
                            }
                            let p = surface.mesh.vertices[hit.tri[0] as usize].part as usize;
                            fields[p].map_or(0, |f| f.sets.get(hit.face - sources[p].face as u32))
                        })
                        .collect();
                    paint.sets = PaintField::from_values(&sets);
                }
            }
        }
        if !result.valid() {
            return Err("Could not build valid projected sculpt layers.");
        }
        Ok((result, hits))
    }
}
