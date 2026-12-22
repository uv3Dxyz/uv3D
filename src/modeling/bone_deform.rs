//! Linear and dual-quaternion skinning. Every bone samples the same
//! input coordinates, so a partially weighted vertex never moves twice.
use super::*;
use crate::graph::BoneSpace;
use deform::{Changes, ResultOf};
use glam::{Mat4, Quat, Vec4};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BonePose {
    matrix: Mat4,
    rotation: Quat,
    offset: Vec3,
}

impl BonePose {
    pub fn new(rest: BoneSpace, pose: BoneSpace) -> Self {
        if rest.matrix == pose.matrix {
            return Self {
                matrix: Mat4::IDENTITY,
                rotation: Quat::IDENTITY,
                offset: Vec3::ZERO,
            };
        }
        let rotation = (pose.rotation * rest.rotation.conjugate()).normalize();
        Self {
            matrix: pose.matrix * rest.matrix.inverse(),
            rotation,
            offset: pose.matrix.w_axis.truncate() - rotation * rest.matrix.w_axis.truncate(),
        }
    }

    fn dual(self) -> Quat {
        (Quat::from_vec4(self.offset.extend(0.)) * self.rotation) * 0.5
    }
}

#[derive(Default, Clone, Copy)]
struct Blend {
    real: Vec4,
    dual: Vec4,
}

impl Blend {
    fn add(&mut self, real: Quat, dual: Quat, weight: f32) {
        // q and -q represent the same rotation. Flip both halves together
        // to keep neighboring rotations on the same hemisphere.
        let real = Vec4::from(real);
        let sign = if self.real.dot(real) < 0. {
            -weight
        } else {
            weight
        };
        self.real += sign * real;
        self.dual += sign * Vec4::from(dual);
    }

    fn transform(self, p: Vec3) -> Vec3 {
        let inv_norm = self.real.length_recip();
        let rotation = Quat::from_vec4(self.real * inv_norm);
        // The parallel component of the dual part affects only the scalar
        // component of this product, which is discarded.
        let shift = Quat::from_vec4(self.dual * (2. * inv_norm)) * rotation.conjugate();
        rotation * p + Vec4::from(shift).truncate()
    }
}

#[derive(Debug, Default)]
pub(super) struct Cache {
    parts: Vec<Part>,
    points: Vec<Vec3>,
    influences: Vec<(BonePose, Attribute)>,
    changes: Changes,
    preserve_volume: bool,
    pub error: Option<&'static str>,
    warning: Option<&'static str>,
}

impl Cache {
    fn evaluate(&mut self) -> ResultOf<Changes> {
        if self
            .influences
            .iter()
            .all(|(pose, _)| pose.matrix == Mat4::IDENTITY)
        {
            return Ok(Vec::new());
        }
        if self.points.is_empty() {
            self.points = deform::evaluated(&self.parts)
                .vertices
                .iter()
                .map(|v| Vec3::from(v.position))
                .collect();
        }
        let mut output = Vec::new();
        let mut base = 0;
        for (index, part) in self.parts.iter().enumerate() {
            let count = part.shape.counts().0 as usize;
            let points = &self.points[base..base + count];
            base += count;
            let inverse = part.model.inverse();
            let mut deltas = Vec::new();
            let preserve = self.preserve_volume && self.influences.len() > 1;
            let mut blends = Vec::new();
            for (pose, attribute) in &self.influences {
                let Some(selection) = attribute.parts.get(&part.key) else {
                    continue;
                };
                if deltas.is_empty() {
                    deltas.resize(count, (Vec3::ZERO, 0f32));
                    if preserve {
                        blends.resize(count, Blend::default());
                    }
                }
                let identity = pose.matrix == Mat4::IDENTITY;
                let local = inverse * pose.matrix * part.model;
                let dual = pose.dual();
                for (id, weight) in selection.entries() {
                    let i = id as usize;
                    if i >= count {
                        return Err("A vertex attribute no longer matches the input mesh.");
                    }
                    if weight <= 0. {
                        continue;
                    }
                    // Stationary bones still contribute to the total weight.
                    let (delta, total) = &mut deltas[i];
                    if preserve {
                        blends[i].add(pose.rotation, dual, weight);
                        if !identity {
                            // Separate scale and shear in rest space so nonuniform
                            // parent scales and deliberate bone scaling survive.
                            let p = part.model.transform_point3(points[i]);
                            let scaled = pose.rotation.conjugate()
                                * (pose.matrix.transform_point3(p) - pose.offset);
                            *delta += (scaled - p) * weight;
                        }
                    } else if !identity {
                        *delta += (local.transform_point3(points[i]) - points[i]) * weight;
                    }
                    *total += weight;
                }
            }
            let mut ids = Vec::new();
            let mut positions = Vec::new();
            for (i, (delta, total)) in deltas.into_iter().enumerate() {
                if total == 0. {
                    continue;
                }
                let p = if preserve {
                    let rest = part.model.transform_point3(points[i]);
                    let blend = blends[i];
                    if blend.real == Vec4::W * total
                        && blend.dual == Vec4::ZERO
                        && delta == Vec3::ZERO
                    {
                        continue;
                    }
                    inverse.transform_point3(blend.transform(rest + delta / total))
                } else {
                    points[i] + delta / total
                };
                if p == points[i] {
                    continue;
                }
                if !p.length_squared().is_finite() {
                    return Err("Bone deformation exceeded the coordinate range.");
                }
                ids.push(i as u32);
                positions.push(p.to_array());
            }
            if !ids.is_empty() {
                output.push((index, Deformation::replace(ids, positions)));
            }
        }
        Ok(output)
    }
}

impl ModelCache {
    pub(crate) fn skin(
        &self,
        id: NodeId,
        parts: &mut [Part],
        influences: Vec<(BonePose, Attribute)>,
        warning: Option<&'static str>,
        preserve_volume: bool,
    ) {
        let mut caches = self.skinning.borrow_mut();
        let cache = caches.entry(id).or_default();
        let changed = !same_geometry(&cache.parts, parts);
        if changed {
            cache.parts = parts.to_vec();
            cache.points.clear();
        }
        if changed
            || influences != cache.influences
            || cache.warning != warning
            || cache.preserve_volume != preserve_volume
        {
            cache.preserve_volume = preserve_volume;
            cache.influences = influences;
            cache.warning = warning;
            cache.error = warning;
            cache.changes = cache.evaluate().unwrap_or_else(|message| {
                cache.error = Some(message);
                Vec::new()
            });
        }
        for (index, layer) in &cache.changes {
            parts[*index].deformations.push(layer.clone());
        }
    }
}
