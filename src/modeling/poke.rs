use super::*;
use glam::{DVec2, DVec3};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PokeCenter {
    #[default]
    WeightedMedian,
    Median,
    Bounds,
}

impl PokeCenter {
    pub const OPTIONS: [Self; 3] = [Self::WeightedMedian, Self::Median, Self::Bounds];

    pub fn name(self) -> &'static str {
        match self {
            Self::WeightedMedian => "Weighted Median",
            Self::Median => "Median",
            Self::Bounds => "Bounds",
        }
    }

    fn center(self, points: &[DVec3]) -> DVec3 {
        match self {
            Self::WeightedMedian => {
                // Each edge contributes half its length to each endpoint.
                let mut sum = DVec3::ZERO;
                let mut perimeter = 0.;
                let mut a = points[points.len() - 1];
                for &b in points {
                    let length = a.distance(b);
                    sum += (a + b) * length;
                    perimeter += length;
                    a = b;
                }
                sum / (2. * perimeter)
            }
            Self::Median => points.iter().sum::<DVec3>() / points.len() as f64,
            Self::Bounds => {
                let min = points.iter().copied().reduce(DVec3::min).unwrap();
                let max = points.iter().copied().reduce(DVec3::max).unwrap();
                (min + max) * 0.5
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PokeFaces {
    pub offset: f32,
    pub relative_offset: bool,
    pub center_mode: PokeCenter,
}

// Keep the original centers so dragging Offset only moves the appended
// vertices. Repeated adjustments never accumulate changes to positions.
#[derive(Debug)]
pub(super) struct Center {
    origin: Vec3,
    normal: Vec3,
    radius: f32,
}

impl Center {
    fn displaced(&self, settings: PokeFaces) -> Result<Vec3, &'static str> {
        let scale = if settings.relative_offset {
            self.radius
        } else {
            1.
        };
        let p = self.origin + self.normal * (settings.offset * scale);
        p.length()
            .is_finite()
            .then_some(p)
            .ok_or("Poke offset is too large for this mesh.")
    }
}

pub(super) fn update(
    mesh: &mut ObjMesh,
    centers: &[Center],
    settings: PokeFaces,
) -> Result<(), &'static str> {
    let first = mesh.positions.len() - centers.len();
    for (p, center) in mesh.positions[first..].iter_mut().zip(centers) {
        *p = center.displaced(settings)?.to_array();
    }
    Ok(())
}

// Sample both UV and attribute values at the same undisplaced fan center.
fn center_weights(points: &[DVec3], center: DVec3, normal: DVec3) -> Polygon<f64> {
    let mut weights: Polygon<f64> = smallvec::smallvec![0.;points.len()];
    let project = |p: DVec3| {
        let v = p - center;
        v - normal * v.dot(normal)
    };
    let mut total = 0.;
    let mut j = points.len() - 1;
    let mut a = project(points[j]);
    for (i, &p) in points.iter().enumerate() {
        let b = project(p);
        let (la, lb) = (a.length(), b.length());
        let denom = la * lb + a.dot(b);
        if denom <= 1e-14 * la * lb {
            // The center lies on the boundary, e.g. Bounds on a right triangle.
            weights.fill(0.);
            weights[i] = if la == 0. { 0. } else { la / (la + lb) };
            weights[j] = 1. - weights[i];
            return weights;
        }
        let tangent = normal.dot(a.cross(b)) / denom;
        weights[j] += tangent / la;
        weights[i] += tangent / lb;
        total += tangent / la + tangent / lb;
        a = b;
        j = i;
    }
    if total.abs() < f64::EPSILON || !total.is_finite() {
        weights.fill(1. / points.len() as f64);
    } else {
        for w in &mut weights {
            *w /= total;
        }
    }
    weights
}

fn center_uv(weights: &[f64], tex: &TexFace, out: &mut OutputMesh) -> Option<u32> {
    let mut uv = DVec2::ZERO;
    for (&w, &index) in weights.iter().zip(tex) {
        uv += Vec2::from(out.uv[index? as usize]).as_dvec2() * w;
    }
    let value = uv.as_vec2();
    if !value.is_finite() {
        return None;
    }
    let id = out.uv.len() as u32;
    out.uv.push(value.to_array());
    Some(id)
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: PokeFaces,
    mask: Option<&Mask>,
) -> Output {
    let selected = region::face_mask(mesh, mask);
    let mut count = 0;
    let mut triangles = 0;
    for (i, face) in faces(mesh).enumerate() {
        if selected[i] {
            count += 1;
            triangles += face.len();
        }
    }
    let mut out = OutputMesh::new(
        mesh.vertices.len() + count,
        selected.len() - count + triangles,
        src,
    )?;
    out.positions
        .extend(mesh.vertices.iter().map(|v| v.position));
    let mut centers = Vec::with_capacity(count);
    let mut result = Vec::with_capacity(triangles);
    for (i, face) in faces(mesh).enumerate() {
        out.source_face(i);
        let tex = OutputMesh::tex_face(src, i);
        if !selected[i] {
            out.push(face, tex);
            continue;
        }
        let points: Polygon<DVec3> = face.iter().map(|&v| position(mesh, v).as_dvec3()).collect();
        let normal = points[1..]
            .windows(2)
            .map(|w| (w[0] - points[0]).cross(w[1] - points[0]))
            .sum::<DVec3>()
            .try_normalize()
            .ok_or("Poke Faces needs faces with nonzero area.")?;
        let origin = settings.center_mode.center(&points);
        let radius = points.iter().map(|p| p.distance(origin)).sum::<f64>() / points.len() as f64;
        let center = Center {
            origin: origin.as_vec3(),
            normal: normal.as_vec3(),
            radius: radius as f32,
        };
        let vertex = out.vertex(center.displaced(settings)?);
        let weights = center_weights(&points, origin, normal);
        out.transfer.vertices.extend(
            face.iter()
                .zip(&weights)
                .map(|(&v, &w)| (vertex, v, w as f32)),
        );
        let uv = center_uv(&weights, &tex, &mut out);
        centers.push(center);
        for j in 0..face.len() {
            let k = (j + 1) % face.len();
            result.push(out.faces.len() as u32);
            out.push([face[j], face[k], vertex], [tex[j], tex[k], uv]);
        }
    }
    let mut generated = out.result(result)?;
    generated.details = ModelDetails::Poke(centers);
    Ok(generated)
}
