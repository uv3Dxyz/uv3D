//! Mean value coordinates for closed triangle meshes (Ju, Schaefer & Warren,
//! 2005). A vertex inside a cage follows a weighted sum of cage vertex
//! displacements. Each disconnected shell has its own coordinates.
use super::{deform::ResultOf, *};
use glam::DVec3;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshDeform {
    pub strength: f32,
}

impl Default for MeshDeform {
    fn default() -> Self {
        Self { strength: 1. }
    }
}

impl MeshDeform {
    pub fn valid(self) -> bool {
        (-10.0..=10.).contains(&self.strength)
    }
}

const OPEN: &str =
    "Source must be a closed cage without holes, loose edges or non-manifold vertices.";
const DEGENERATE: &str = "Source cage contains a collapsed face or encloses no volume.";

// Group faces across shared edges. A closed oriented surface must use
// every edge exactly twice in opposite directions, even across UV seams.
fn shells(mesh: &Mesh) -> ResultOf<Vec<Vec<usize>>> {
    let count = mesh.faces.len();
    let mut groups = Groups((0..count).collect());
    let mut edges = ahash::HashMap::<[u32; 2], (usize, bool)>::default();
    for (f, face) in faces(mesh).enumerate() {
        for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
            let entry = edges.entry(pair(a, b)).or_insert((f, a < b));
            if entry.0 == f {
                continue;
            }
            if entry.0 == usize::MAX {
                return Err(OPEN);
            }
            if entry.1 == (a < b) {
                return Err("Source cage faces need consistent winding. Check the face normals.");
            }
            groups.join(f, entry.0);
            entry.0 = usize::MAX;
        }
    }
    if count == 0
        || edges.len() * 2 != mesh.edges.len()
        || edges.values().any(|e| e.0 != usize::MAX)
    {
        return Err(OPEN);
    }
    let mut owners = vec![None; mesh.vertices.len()];
    let mut components = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for (f, face) in faces(mesh).enumerate() {
        let root = groups.root(f);
        for &v in face {
            if owners[v as usize]
                .replace(root)
                .is_some_and(|id| id != root)
            {
                return Err(OPEN);
            }
        }
        components.entry(root).or_default().push(f);
    }
    if owners.contains(&None) {
        return Err(OPEN);
    }
    Ok(components.into_values().collect())
}

struct Shell {
    controls: Vec<usize>,
    vertices: Vec<DVec3>,
    triangles: Vec<[usize; 3]>,
    centers: Vec<[usize; 4]>,
    min: DVec3,
    max: DVec3,
    epsilon: f64,
}

impl Shell {
    fn new(mesh: &Mesh, rest: &[Vec3], faces: &[usize]) -> ResultOf<Self> {
        let mut controls = Vec::new();
        let mut local = ahash::HashMap::default();
        for &f in faces {
            for &id in mesh.faces.get(f) {
                local.entry(id).or_insert_with(|| {
                    controls.push(id as usize);
                    controls.len() - 1
                });
            }
        }
        let mut vertices: Vec<_> = controls.iter().map(|&i| rest[i].as_dvec3()).collect();
        let min = vertices.iter().copied().reduce(DVec3::min).ok_or(OPEN)?;
        let max = vertices.iter().copied().reduce(DVec3::max).ok_or(OPEN)?;
        let scale = (max - min).max_element();
        // The evaluated world positions came from f32 transforms.
        let epsilon = scale * f32::EPSILON as f64;
        let mut triangles = Vec::new();
        let mut centers = Vec::new();
        for &f in faces {
            // Fan a flat convex quad around its average so neither diagonal
            // gets extra influence (especially noticeable on a cube).
            if let &[a, b, c, d] = mesh.faces.get(f) {
                let ids = [a, b, c, d].map(|i| local[&i]);
                let p = ids.map(|i| vertices[i]);
                let normal = (p[1] - p[0]).cross(p[2] - p[0]);
                if (p[3] - p[0]).dot(normal).abs() <= epsilon * normal.length()
                    && (0..4).all(|i| {
                        (p[(i + 1) % 4] - p[i])
                            .cross(p[(i + 2) % 4] - p[i])
                            .dot(normal)
                            > 0.
                    })
                {
                    let center = vertices.len();
                    vertices.push(p.into_iter().sum::<DVec3>() * 0.25);
                    centers.push(ids);
                    for i in 0..4 {
                        triangles.push([ids[i], ids[(i + 1) % 4], center]);
                    }
                    continue;
                }
            }
            for tri in mesh.indices[mesh.faces.indices(f)].as_chunks::<3>().0 {
                triangles.push(tri.map(|i| local[&i]));
            }
        }
        let mut volume = 0.;
        for tri in &triangles {
            let [a, b, c] = tri.map(|i| vertices[i] - min);
            let normal = (b - a).cross(c - a);
            if normal.length_squared()
                <= (b - a).length_squared() * (c - a).length_squared() * 1e-24
            {
                return Err(DEGENERATE);
            }
            volume += a.dot(normal);
        }
        if volume.abs() <= scale.powi(3) * 1e-14 {
            return Err(DEGENERATE);
        }
        Ok(Self {
            controls,
            vertices,
            triangles,
            centers,
            min,
            max,
            epsilon,
        })
    }

    fn coordinates(&self, p: DVec3, weights: &mut [f64]) -> ResultOf<bool> {
        if p.distance_squared(p.clamp(self.min, self.max)) > self.epsilon * self.epsilon {
            return Ok(false);
        }
        weights.fill(0.);
        let mut angle = 0.;
        let mut boundary = false;
        for &tri in &self.triangles {
            let r = tri.map(|i| self.vertices[i] - p);
            let cross = [r[1].cross(r[2]), r[2].cross(r[0]), r[0].cross(r[1])];
            let det = r[0].dot(cross[0]);
            let normal = cross[0] + cross[1] + cross[2];
            if det.abs() <= self.epsilon * normal.length() {
                // Use the ordinary face coordinates at a face, edge or corner.
                let bary = cross.map(|v| v.dot(normal) / normal.length_squared());
                if bary.iter().all(|&b| b >= -(f32::EPSILON as f64)) {
                    weights.fill(0.);
                    for i in 0..3 {
                        weights[tri[i]] = bary[i].max(0.);
                    }
                    boundary = true;
                    break;
                }
                // A coplanar triangle outside the query contributes no
                // solid angle. Avoid dividing through the tiny determinant.
                continue;
            }
            let length = r.map(DVec3::length);
            let mut denominator = length[0] * length[1] * length[2];
            let mut moment = DVec3::ZERO;
            for i in 0..3 {
                let dot = r[(i + 1) % 3].dot(r[(i + 2) % 3]);
                denominator += length[i] * dot;
                let sine = cross[i].length();
                if sine > 0. {
                    moment += cross[i] * (sine.atan2(dot) / sine);
                }
            }
            // Half the signed solid angle. The sum is ±2π inside and 0 outside.
            angle += det.atan2(denominator);
            // Resolve the spherical triangle's vector area in the basis
            // of the three rays. The common factor cancels on normalization.
            for i in 0..3 {
                weights[tri[i]] += moment.dot(cross[i]) / det;
            }
        }
        if !boundary && angle.abs() < std::f64::consts::PI {
            return Ok(false);
        }
        let n = self.controls.len();
        for (i, face) in self.centers.iter().enumerate() {
            let share = weights[n + i] * 0.25;
            for &v in face {
                weights[v] += share;
            }
        }
        let total: f64 = weights[..n].iter().sum();
        if !total.is_finite() || total == 0. {
            return Err("Cannot bind to this cage. Check for intersecting or collapsed faces.");
        }
        for w in &mut weights[..n] {
            *w /= total;
        }
        Ok(true)
    }
}

pub(super) struct Binding {
    points: Vec<Vec3>,
    // Unbound vertices have no row in the weight buffer.
    rows: Vec<Option<(usize, usize)>>,
    controls: Vec<Vec<usize>>,
    weights: Vec<f32>,
    pub(super) bound_count: usize,
}

impl Binding {
    pub(super) fn new(source: &Mesh, rest: &[Vec3], points: Vec<Vec3>) -> ResultOf<Self> {
        let mut rows = vec![None; points.len()];
        let mut controls = Vec::new();
        let mut weights = Vec::new();
        let mut bound_count = 0;
        // Bound the dense coefficient buffer like other mesh buffers. A
        // high-resolution render mesh can accidentally be wired as a cage.
        let limit = wgpu::Limits::default().max_buffer_size as usize / size_of::<f32>();
        for faces in shells(source)? {
            let shell = Shell::new(source, rest, &faces)?;
            let mut scratch = vec![0.; shell.vertices.len()];
            for (row, &p) in rows.iter_mut().zip(&points) {
                if row.is_some() || !shell.coordinates(p.as_dvec3(), &mut scratch)? {
                    continue;
                }
                let count = shell.controls.len();
                if weights.len() + count > limit {
                    return Err(
                        "The binding exceeds the mesh buffer limit. Use a simpler Source cage.",
                    );
                }
                *row = Some((controls.len(), weights.len()));
                weights.extend(scratch[..count].iter().map(|&w| w as f32));
                bound_count += 1;
            }
            controls.push(shell.controls);
        }
        Ok(Self {
            points,
            rows,
            controls,
            weights,
            bound_count,
        })
    }

    pub(super) fn point(
        &self,
        index: usize,
        rest: &[Vec3],
        target: &[Vec3],
        strength: f32,
    ) -> Option<Vec3> {
        let (shell, start) = self.rows[index]?;
        let ids = &self.controls[shell];
        let mut delta = DVec3::ZERO;
        for (&i, &weight) in ids.iter().zip(&self.weights[start..start + ids.len()]) {
            delta += (target[i].as_dvec3() - rest[i].as_dvec3()) * weight as f64;
        }
        Some((self.points[index].as_dvec3() + delta * strength as f64).as_vec3())
    }
}
