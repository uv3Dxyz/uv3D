//! Strands and points normally have no filled triangles. Supply a thin
//! circular sweep and octahedral splats to the material pass only.
use super::*;
use crate::geometry::{Primitive, Vertex};
use glam::Vec3;
type Sample = Option<(Element, Vec<[f32; 4]>)>;

pub(super) fn append(
    scene: &Scene,
    source: &Mesh,
    mesh: &mut Mesh,
    program: &mut Program,
    samples: &[Sample],
) -> Result<(), String> {
    let capacity = crate::renderer::corner_capacity();
    let indices = Arc::make_mut(&mut mesh.indices);
    let mut emit = |mut vertices: [(Vertex, usize); 3],
                    data: &mut Vec<[f32; 4]>|
     -> Result<(), String> {
        if mesh.vertices.len() + 3 > capacity || data.len() + samples.len() * 3 > 8 * 1024 * 1024 {
            return Err("Point or strand preview exceeds the material buffer budget".into());
        }
        for (vertex, i) in &mut vertices {
            vertex.selected = 0;
            indices.push(mesh.vertices.len() as u32);
            mesh.vertices.push(*vertex);
            for sample in samples {
                data.push(match sample {
                    Some((Element::Vertex, values)) => values[*i],
                    _ => [0.; 4],
                });
            }
        }
        Ok(())
    };
    for (part, range) in ranges(scene).enumerate() {
        if range.part.shader.is_none() {
            continue;
        }
        let n = range.len(Element::Vertex);
        if n == 0 {
            continue;
        }
        let first = range.first;
        let base = source.vertices[first];
        if let Some(s) = &range.part.spline {
            if n < 2
                || n != s.points.len()
                || (0..n).any(|i| range.hidden(source, Element::Vertex, i))
            {
                continue;
            }
            let controls = source.vertices[first..first + n]
                .iter()
                .map(|v| Vec3::from(v.position))
                .collect::<Vec<_>>();
            let path = s.sample(&controls);
            let length = path.windows(2).map(|p| p[0].distance(p[1])).sum::<f32>();
            if length < 1e-8 {
                continue;
            }
            program.proxies = true;
            program.values[2 * part + 1][3] = length;
            let radius = (length * 0.006).max(0.0001);
            let mut side = Vec3::ZERO;
            let mut distance = 0.;
            let mut previous: Option<[(Vertex, usize); SIDES + 1]> = None;
            const SIDES: usize = 8;
            for (i, p) in path.iter().enumerate() {
                if i > 0 {
                    distance += p.distance(path[i - 1]);
                }
                let axis = (path[(i + 1).min(path.len() - 1)] - path[i.saturating_sub(1)])
                    .normalize_or_zero();
                if axis == Vec3::ZERO {
                    continue;
                }
                side = (side - axis * side.dot(axis))
                    .try_normalize()
                    .unwrap_or_else(|| axis.any_orthonormal_vector());
                let up = axis.cross(side);
                let mut ring = [(base, first); SIDES + 1];
                for (j, pair) in ring.iter_mut().enumerate() {
                    let angle = j as f32 / SIDES as f32;
                    let (sin, cos) = (std::f32::consts::TAU * angle).sin_cos();
                    let normal = side * cos + up * sin;
                    let original = first + i * (n - 1) / (path.len() - 1);
                    let mut vertex = source.vertices[original];
                    vertex.normal = normal.into();
                    vertex.position = (*p + normal * radius).into();
                    vertex.set_uv([distance / length, angle]);
                    *pair = (vertex, original);
                }
                if let Some(last) = previous.as_ref() {
                    for j in 0..SIDES {
                        emit([last[j], last[j + 1], ring[j]], &mut program.values)?;
                        emit([ring[j], last[j + 1], ring[j + 1]], &mut program.values)?;
                    }
                }
                previous = Some(ring);
            }
        } else if matches!(&range.part.shape,Primitive::Obj(Some(data)) if data.topology.edges.is_empty())
        {
            program.proxies = true;
            let d = Vec3::from_slice(&program.values[2 * part + 1]).length();
            let radius = if d > 1e-6 {
                d * (0.1 / (n as f32).sqrt()).clamp(0.001, 0.02)
            } else {
                0.03
            };
            program.values[2 * part + 1][3] = radius;
            for i in 0..n {
                if range.hidden(source, Element::Vertex, i) {
                    continue;
                }
                let point = source.vertices[first + i];
                let corner = |axis: Vec3| {
                    let mut v = point;
                    v.position = (Vec3::from(point.position) + axis * radius).into();
                    v.normal = axis.into();
                    v.set_uv([radius, i as f32]);
                    (v, first + i)
                };
                for pair in [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y, Vec3::X].windows(2) {
                    let (a, b) = (corner(pair[0]), corner(pair[1]));
                    emit([a, b, corner(Vec3::Z)], &mut program.values)?;
                    emit([b, a, corner(Vec3::NEG_Z)], &mut program.values)?;
                }
            }
        }
    }
    mesh.point_clouds.retain(|r| {
        mesh.vertices
            .get(r.start as usize)
            .is_some_and(|v| scene.parts[v.part as usize].shader.is_none())
    });
    Ok(())
}
