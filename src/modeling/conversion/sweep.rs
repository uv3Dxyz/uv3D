use super::*;

struct Path {
    points: Vec<Vec3>,
    cyclic: bool,
}

impl Path {
    fn sample(part: &Part) -> ResultOf<Self> {
        let s = part.spline.as_ref().ok_or("Both inputs require curves.")?;
        let mut controls = s.points.iter().map(|p| p.position).collect::<Vec<_>>();
        for d in &part.deformations {
            d.apply(&mut controls, |v| v);
        }
        let mut points = s.sample(&controls.into_iter().map(Vec3::from).collect::<Vec<_>>());
        if s.cyclic {
            points.pop();
        }
        for p in &mut points {
            *p = part.model.transform_point3(*p);
        }
        if points.len() < 2 {
            return Err("A path needs at least two samples.");
        }
        let cyclic = s.cyclic && points.len() > 2;
        Ok(Self { points, cyclic })
    }

    fn segments(&self) -> usize {
        self.points.len() - usize::from(!self.cyclic)
    }

    fn profile(part: &Part) -> ResultOf<Self> {
        let mut profile = Self::sample(part)?;
        // XY is the cross section, with Z along the path. Also accept
        // planar XZ (the editor's default) and YZ profiles without a helper
        // rotation. Keep the profile origin, scale and any axial offset.
        let min = profile.points.iter().copied().reduce(Vec3::min).unwrap();
        let max = profile.points.iter().copied().reduce(Vec3::max).unwrap();
        let extent = max - min;
        let epsilon = extent.max_element() * 1e-6;
        if extent.z > epsilon && (extent.y <= epsilon || extent.x <= epsilon) {
            for p in &mut profile.points {
                *p = if extent.y <= epsilon {
                    Vec3::new(p.x, p.z, -p.y)
                } else {
                    Vec3::new(p.y, p.z, p.x)
                };
            }
        }
        Ok(profile)
    }

    // A tangent bisects the incoming and outgoing directions. Transport
    // the cross section with minimal rotation, even through inflections.
    fn frames(&self) -> Vec<glam::Mat3> {
        let n = self.points.len();
        let segment = |i: usize| (self.points[(i + 1) % n] - self.points[i]).normalize_or_zero();
        let mut previous = if self.cyclic {
            segment(n - 1)
        } else {
            Vec3::ZERO
        };
        let mut frames = Vec::with_capacity(n);
        let mut tangent = Vec3::Z;
        let mut x = Vec3::X;
        for i in 0..n {
            let next = if i < self.segments() {
                segment(i)
            } else {
                Vec3::ZERO
            };
            let t = (previous + next)
                .try_normalize()
                .or_else(|| next.try_normalize())
                .unwrap_or(tangent);
            x = if i == 0 {
                Vec3::Z.cross(t).try_normalize().unwrap_or(Vec3::X)
            } else {
                transport(x, tangent, t)
            };
            frames.push(glam::Mat3::from_cols(x, t.cross(x), t));
            previous = next;
            tangent = t;
        }
        if self.cyclic {
            // Distribute residual roll over the loop instead of twisting
            // the entire profile across the closing segment.
            let first = frames[0];
            let end = transport(x, tangent, first.z_axis);
            let angle = (-end.dot(first.y_axis)).atan2(end.dot(first.x_axis));
            for (i, frame) in frames.iter_mut().enumerate().skip(1) {
                *frame *= glam::Mat3::from_rotation_z(angle * i as f32 / n as f32);
            }
        }
        frames
    }

    fn wire(&self) -> ResultOf<ObjMesh> {
        let positions = self.points.iter().map(|p| p.to_array()).collect();
        let edges = (0..self.segments())
            .map(|i| [i as u32, ((i + 1) % self.points.len()) as u32])
            .collect();
        ObjMesh::generated(positions, vec![], edges, vec![], vec![])
    }

    fn sweep(&self, frames: &[glam::Mat3], profile: &Path, fill: bool) -> ResultOf<ObjMesh> {
        let n = self.points.len();
        let width = profile.points.len();
        let caps = fill && profile.cyclic && !self.cyclic;
        let mut positions = Vec::with_capacity(n * width);
        for (&center, &frame) in self.points.iter().zip(frames) {
            positions.extend(
                profile
                    .points
                    .iter()
                    .map(|&p| (center + frame * p).to_array()),
            );
        }
        let mut faces =
            Vec::<Polygon<u32>>::with_capacity(self.segments() * profile.segments() + 2);
        let v = |i: usize, j: usize| (i * width + j) as u32;
        for i in 0..self.segments() {
            let next = (i + 1) % n;
            for j in 0..profile.segments() {
                let k = (j + 1) % width;
                faces.push(smallvec::smallvec![
                    v(i, j),
                    v(i, k),
                    v(next, k),
                    v(next, j)
                ]);
            }
        }
        if caps {
            faces.push((0..width).rev().map(|j| v(0, j)).collect());
            faces.push((0..width).map(|j| v(n - 1, j)).collect());
        }
        if profile.cyclic {
            let area: f32 = (0..width)
                .map(|i| profile.points[i].cross(profile.points[(i + 1) % width]).z)
                .sum();
            if area < 0. {
                for f in &mut faces {
                    f.reverse();
                }
            }
        }
        ObjMesh::generated(positions, faces, vec![], vec![], vec![])
    }
}

fn transport(x: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    let rotated = if from.dot(to) < -0.99999 {
        x
    } else {
        Quat::from_rotation_arc(from, to) * x
    };
    (rotated - to * rotated.dot(to))
        .try_normalize()
        .unwrap_or_else(|| to.any_orthonormal_vector())
}

pub(super) fn build(
    id: NodeId,
    inputs: &[Part],
    profile_start: Option<usize>,
    fill: bool,
) -> ResultOf<Vec<OutputPart>> {
    let (paths, profiles) = inputs.split_at(profile_start.unwrap_or(inputs.len()));
    if paths.is_empty() {
        return Err("Connect a curve to the first input.");
    }
    if profile_start.is_some() && profiles.is_empty() {
        return Err("The connected Profile Curve contains no splines.");
    }
    // Budget all path/profile combinations before allocating their product.
    let samples = |parts: &[Part]| -> ResultOf<usize> {
        parts.iter().try_fold(0usize, |n, part| {
            let spline = part.spline.as_ref().ok_or("Both inputs require curves.")?;
            Ok(n.saturating_add(spline.mesh_vertex_count()))
        })
    };
    let path_size = samples(paths)?;
    let width = samples(profiles)?;
    let vertices = path_size.saturating_mul(width.max(1));
    let limit =
        wgpu::Limits::default().max_buffer_size as usize / size_of::<crate::geometry::Vertex>();
    if vertices > limit || (width != 0 && vertices > limit / 5) {
        return Err(
            "The sweep exceeds the viewport buffer limit. Reduce curve or profile resolution.",
        );
    }
    let profiles = profiles
        .iter()
        .map(Path::profile)
        .collect::<ResultOf<Vec<_>>>()?;
    let mut output = Vec::new();
    for (i, part) in paths.iter().enumerate() {
        let path = Path::sample(part)?;
        let mut emit = |mesh: ObjMesh, profile: Option<usize>, width| {
            let mut slots = vec![i];
            slots.extend(profile);
            let shape = Primitive::Obj(Some(Arc::new(mesh)));
            output.push(OutputPart {
                part: Part::new(id, id, slots, shape, part.material),
                source: i,
                mapping: Mapping::Sweep { profile, width },
            });
        };
        if profiles.is_empty() {
            emit(path.wire()?, None, 1);
        } else {
            let frames = path.frames();
            for (j, profile) in profiles.iter().enumerate() {
                emit(
                    path.sweep(&frames, profile, fill)?,
                    Some(j),
                    profile.points.len(),
                );
            }
        }
    }
    Ok(output)
}
