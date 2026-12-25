//! Conservative triangle rasterization, exterior flood fill and surface nets.
//! Storage is one byte per sample plus two rolling planes of vertex IDs.
use super::*;

struct Grid {
    stride: [usize; 3],
    values: Vec<u8>,
}
impl Grid {
    fn raster(&mut self, tri: [Vec3; 3]) {
        let [a, b, c] = tri;
        let lo = (a.min(b).min(c) - 0.87).ceil().as_uvec3();
        let hi = (a.max(b).max(c) + 0.87).floor().as_uvec3();
        // Keep oblique or thin triangles from scanning large empty boxes.
        if (hi - lo).max_element() > 8 {
            let sides = [
                a.distance_squared(b),
                b.distance_squared(c),
                c.distance_squared(a),
            ];
            let j = if sides[0] >= sides[1].max(sides[2]) {
                0
            } else if sides[1] > sides[2] {
                1
            } else {
                2
            };
            let [u, v, w] = [tri[j], tri[(j + 1) % 3], tri[(j + 2) % 3]];
            let mid = (u + v) * 0.5;
            self.raster([u, mid, w]);
            self.raster([mid, v, w]);
            return;
        }
        let [_, row, plane] = self.stride;
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                let start = z as usize * plane + y as usize * row;
                for x in lo.x..=hi.x {
                    let occupied = &mut self.values[start + x as usize];
                    if *occupied == 0
                        && spatial::closest(tri, Vec3::new(x as f32, y as f32, z as f32))
                            .offset
                            .length_squared()
                            <= 0.75001
                    {
                        *occupied = 1;
                    }
                }
            }
        }
    }
    fn fill(&mut self) {
        let [_, row, plane] = self.stride;
        let mut queue = std::collections::VecDeque::from([0u32]);
        self.values[0] = 2;
        while let Some(i) = queue.pop_front() {
            let i = i as usize;
            for d in [1, row, plane] {
                // Linear wrap at the sides only connects guaranteed exterior padding.
                for j in [i.wrapping_sub(d), i + d] {
                    if let Some(v) = self.values.get_mut(j)
                        && *v == 0
                    {
                        *v = 2;
                        queue.push_back(j as u32);
                    }
                }
            }
        }
        self.values
            .par_iter_mut()
            .for_each(|v| *v = u8::from(*v != 2));
    }
    fn extract(&self, dims: [usize; 3]) -> Result<(Vec<Vec3>, Vec<Polygon<u32>>), &'static str> {
        let [nx, ny, nz] = dims;
        let [_, row, plane] = self.stride;
        let mut ids = vec![u32::MAX; plane * 2];
        let mut points = Vec::new();
        let mut faces = Vec::new();
        let offsets = [
            0,
            1,
            row,
            row + 1,
            plane,
            plane + 1,
            plane + row,
            plane + row + 1,
        ];
        for z in 0..nz - 1 {
            background::progress(0.5 + 0.35 * z as f32 / nz as f32);
            if background::cancelled() {
                return Err("Remeshing cancelled.");
            }
            for y in 0..ny - 1 {
                for x in 0..nx - 1 {
                    let i = x + y * row + z * plane;
                    let origin = self.values[i];
                    if offsets[1..].iter().all(|&d| self.values[i + d] == origin) {
                        continue;
                    }
                    if points.len() >= 4_000_000 || faces.len() >= 4_000_000 {
                        return Err("Surface is too complex. Reduce voxel resolution.");
                    }
                    let id = points.len() as u32;
                    ids[i % (plane * 2)] = id;
                    let mut sum = Vec3::ZERO;
                    let mut count = 0.;
                    for axis in 0..3 {
                        let d = self.stride[axis];
                        for (m, &off) in offsets.iter().enumerate() {
                            if m & (1 << axis) != 0
                                || self.values[i + off] == self.values[i + off + d]
                            {
                                continue;
                            }
                            sum +=
                                Vec3::new((m & 1) as f32, ((m >> 1) & 1) as f32, (m >> 2) as f32);
                            sum[axis] += 0.5;
                            count += 1.;
                        }
                        if self.values[i + d] == origin {
                            continue;
                        }
                        let u = self.stride[(axis + 1) % 3];
                        let v = self.stride[(axis + 2) % 3];
                        let mut quad = Polygon::from_slice(&[
                            id,
                            ids[(i - u) % (2 * plane)],
                            ids[(i - u - v) % (2 * plane)],
                            ids[(i - v) % (2 * plane)],
                        ]);
                        if origin == 0 {
                            quad.reverse();
                        }
                        faces.push(quad);
                    }
                    points.push(Vec3::new(x as f32, y as f32, z as f32) + sum / count);
                }
            }
        }
        Ok((points, faces))
    }
}
pub(super) fn remesh(
    mesh: &Mesh,
    points: &[Vec3],
    resolution: u32,
    smooth: u32,
    solid: bool,
) -> Result<(ObjMesh, String), &'static str> {
    let lo = points.iter().copied().reduce(Vec3::min).unwrap();
    let hi = points.iter().copied().reduce(Vec3::max).unwrap();
    let step = (hi - lo).max_element() / resolution as f32;
    if !step.is_finite() || step <= 0. || mesh.indices.is_empty() {
        return Err("Remeshing requires a surface with nonzero extent.");
    }
    let dims = ((hi - lo) / step)
        .ceil()
        .as_uvec3()
        .to_array()
        .map(|n| n as usize + 7);
    let mut grid = Grid {
        stride: [1, dims[0], dims[0] * dims[1]],
        values: vec![0; dims.iter().product()],
    };
    for (i, t) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        if i % 16384 == 0 {
            background::progress(0.1 + 1.2 * i as f32 / mesh.indices.len() as f32);
        }
        if i % 16384 == 0 && background::cancelled() {
            return Err("Remeshing cancelled.");
        }
        grid.raster(t.map(|j| (points[j as usize] - lo) / step + 3.));
    }
    if solid {
        grid.fill();
    }
    let (mut pts, faces) = grid.extract(dims)?;
    if faces.is_empty() {
        return Err("No surface found. Check the input mesh.");
    }
    drop(grid);
    let mut acc = vec![glam::Vec4::ZERO; pts.len()];
    for pass in 0..smooth {
        if background::cancelled() {
            return Err("Remeshing cancelled.");
        }
        background::progress(0.85 + 0.14 * pass as f32 / smooth as f32);
        acc.fill(glam::Vec4::ZERO);
        for f in &faces {
            for j in 0..4 {
                acc[f[j] as usize] += pts[f[(j + 1) % 4] as usize].extend(1.);
            }
        }
        let weight = if pass % 2 == 0 { 0.55 } else { -0.45 };
        pts.par_iter_mut()
            .zip(&acc)
            .for_each(|(p, s)| *p = p.lerp(s.truncate() / s.w.max(1.), weight));
    }
    let positions = pts
        .into_iter()
        .map(|p| ((p - 3.) * step + lo).to_array())
        .collect();
    Ok((
        ObjMesh::generated(positions, faces, vec![], vec![], vec![])?,
        format!("Voxel size {step:.6} · quad surface"),
    ))
}
