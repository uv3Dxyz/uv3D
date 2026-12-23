use super::*;
use BrushKind::*;

pub(super) struct Stamp<'a> {
    pub mesh: &'a Mesh,
    pub brush: Brush,
    pub mods: Modifiers,
    pub direction: Vec3,
    pub inputs: &'a SculptInputs,
    pub view: &'a View,
    pub elapsed: f32,
}

pub(super) fn group_color(group: u16) -> [u8; 4] {
    let v = (group as u32).wrapping_mul(2654435761).to_le_bytes();
    [v[0].max(64), v[1].max(64), v[2].max(64), 255]
}

impl Stamp<'_> {
    fn coords(&self, dab: &Dab<'_>, i: u32) -> Vec2 {
        let v = &self.mesh.vertices[dab.range.first + i as usize];
        let offset = dab.reflection.transform_vector3(
            dab.range.part.model.transform_point3(v.position.into()) - dab.center,
        );
        vec2(offset.dot(self.view.right), -offset.dot(self.view.up)) / dab.radius
    }
    // Projection and texture orientation are constant over the entire dab.
    pub fn modulator<'a>(&'a self, dab: &'a Dab<'_>) -> impl Fn(u32) -> f32 + 'a {
        let tip = self.brush.tip;
        let normal_matrix = (tip.front_only || tip.normal_fade > 0.).then(|| {
            (dab.reflection * dab.range.part.model)
                .inverse()
                .transpose()
        });
        let eye = self.view.right.cross(self.view.up);
        let direction = vec2(
            self.direction.dot(self.view.right),
            -self.direction.dot(self.view.up),
        );
        let sample = self
            .inputs
            .alpha
            .as_ref()
            .map(|a| a.sampler(tip, direction));
        move |i| {
            let index = dab.range.first + i as usize;
            let v = &self.mesh.vertices[index];
            let mut weight = if self.brush.kind == Mask {
                1.
            } else {
                (v.weight + 2.).clamp(0., 1.)
            };
            if weight == 0.
                || (tip.protect_rim
                    && dab.links.ring(self.mesh, index).count()
                        > dab.links.faces(index as u32).count())
            {
                return 0.;
            }
            if let Some(matrix) = normal_matrix {
                let n = matrix
                    .transform_vector3(v.normal.into())
                    .normalize_or_zero();
                let facing = n.dot(eye);
                if tip.front_only && facing <= 0. {
                    return 0.;
                }
                if tip.normal_fade > 0. {
                    let t = (facing.abs() / tip.normal_fade).min(1.);
                    weight *= t * t * (3. - 2. * t);
                }
            }
            if let Some(sample) = &sample {
                weight *= sample(self.coords(dab, i));
            }
            weight
        }
    }
}

// Blend the most upstream neighbors. Normalizing edge lengths keeps uneven
// triangulation from pulling the stroke sideways.
pub(super) fn advect(
    ring: impl Iterator<Item = u32>,
    edge: impl Fn(u32) -> Vec3,
    value: impl Fn(u32) -> Vec3,
    direction: Vec3,
) -> Option<Vec3> {
    let mut total = 0.;
    let mut sum = Vec3::ZERO;
    for j in ring {
        let w = (-edge(j).normalize_or_zero().dot(direction))
            .max(0.)
            .powi(4);
        if w > 0. {
            sum += value(j) * w;
            total += w;
        }
    }
    (total > 1e-8).then(|| sum / total)
}

impl PartStroke {
    pub(super) fn paint(&mut self, dab: &Dab<'_>, stamp: &Stamp<'_>, inverse: bool) {
        let Stamp {
            mesh,
            brush,
            mods,
            direction,
            ..
        } = *stamp;
        let r = dab.range;
        let kind = brush.kind;
        let vertex = |i: u32| &mesh.vertices[r.first + i as usize];
        let neighbors = |i: u32| {
            dab.links
                .ring(mesh, r.first + i as usize)
                .map(|v| v - r.first as u32)
        };
        let rgb = |p: [u8; 3]| Vec3::from(p.map(f32::from));
        let color = |i: u32| {
            let [a, b, c, w] = vertex(i).preview;
            rgb(r.part.material.color).lerp(rgb([a, b, c]), w as f32 / 255.)
        };
        let chosen = rgb(brush.tip.color);
        let modulation = stamp.modulator(dab);
        let avg = if matches!(kind, BlendSoft | BlendHard | BlendSquare | PaintBlend) {
            let mut sum = Vec3::ZERO;
            let mut weight = 0.;
            for &(i, p) in dab.hits {
                if kind == BlendSquare
                    && stamp.coords(dab, i).abs().max_elem() > std::f32::consts::FRAC_1_SQRT_2
                {
                    continue;
                }
                let w = modulation(i) * p;
                sum += color(i) * w;
                weight += w;
            }
            if weight <= 0. {
                return;
            }
            sum / weight
        } else {
            Vec3::ZERO
        };
        let direction = r
            .part
            .model
            .inverse()
            .transform_vector3(dab.reflection.transform_vector3(direction))
            .normalize_or_zero();
        for &(i, proximity) in dab.hits {
            let m = modulation(i);
            if m <= 0. {
                continue;
            }
            let weight = match kind {
                PaintHard | PaintHardPressure | BlendHard => (proximity * 12.).min(1.),
                PaintSquare | BlendSquare => {
                    let p = stamp.coords(dab, i).abs();
                    ((std::f32::consts::FRAC_1_SQRT_2 - p.x.max(p.y)) * brush.radius).clamp(0., 1.)
                }
                _ => brush.sculpt_weight(proximity) / brush.strength.max(1e-8),
            };
            let alpha = (weight * m * brush.strength).clamp(0., 1.);
            if alpha <= 0.
                || (kind != Airbrush && alpha <= self.closest.get(&i).copied().unwrap_or_default())
            {
                continue;
            }
            self.closest.insert(i, alpha);
            match kind {
                Mask => {
                    let value = |j| (-1. - vertex(j).weight).clamp(0., 1.);
                    let target = if mods.shift {
                        let (sum, count) =
                            neighbors(i).fold((0., 0), |(sum, n), j| (sum + value(j), n + 1));
                        if count == 0 {
                            continue;
                        }
                        sum / count as f32
                    } else {
                        f32::from(!inverse)
                    };
                    self.mask
                        .insert(i, lerp(value(i)..=target, alpha).clamp(0., 1.));
                }
                FaceSet => {
                    if alpha < 0.1 {
                        continue;
                    }
                    let group = if inverse { 0 } else { brush.tip.group };
                    for f in dab.links.faces(r.first as u32 + i) {
                        let vertices = mesh.faces.get(f as usize);
                        if vertices
                            .iter()
                            .any(|&v| mesh.vertices[v as usize].weight <= -2.)
                        {
                            continue;
                        }
                        self.sets.insert(f - r.face as u32, group);
                        for &v in vertices {
                            let j = v - r.first as u32;
                            self.colors.insert(
                                j,
                                if inverse {
                                    r.part.paint.get(j)
                                } else {
                                    group_color(group)
                                },
                            );
                            self.changed.push(j);
                        }
                    }
                    continue;
                }
                _ => {
                    let target = match kind {
                        BlendSoft | BlendHard | BlendSquare => avg,
                        PaintBlend => avg.lerp(chosen, 0.5),
                        Blur | Sharpen => {
                            let (sum, n) = neighbors(i)
                                .fold((Vec3::ZERO, 0), |(s, n), j| (s + color(j), n + 1));
                            if n == 0 {
                                continue;
                            }
                            let mean = sum / n as f32;
                            if kind == Sharpen {
                                (color(i) * 2. - mean).clamp(Vec3::ZERO, Vec3::splat(255.))
                            } else {
                                mean
                            }
                        }
                        Smear => {
                            let p = Vec3::from(vertex(i).position);
                            let Some(c) = advect(
                                neighbors(i),
                                |j| Vec3::from(vertex(j).position) - p,
                                color,
                                direction,
                            ) else {
                                continue;
                            };
                            c
                        }
                        _ => chosen,
                    };
                    let before = vertex(i).preview;
                    let mut amount = alpha;
                    if kind == Airbrush {
                        let exposure = self.exposure.entry(i).or_default();
                        *exposure += alpha * stamp.elapsed * 4.;
                        amount = 1. - (-*exposure).exp();
                    }
                    let [a, b, c, w] = before;
                    let coverage = w as f32 / 255.;
                    let result = if inverse {
                        [a, b, c, (w as f32 * (1. - amount)).round() as u8]
                    } else {
                        let opacity = coverage + (1. - coverage) * amount;
                        let blended = rgb([a, b, c]).lerp(target, amount / opacity.max(1e-8));
                        let [a, b, c] = blended.round().to_array().map(|x| x as u8);
                        [a, b, c, (opacity * 255.).round() as u8]
                    };
                    if self.colors.get(&i).copied().unwrap_or(before) == result {
                        continue;
                    }
                    self.colors.insert(i, result);
                }
            }
            self.changed.push(i);
        }
    }
}
