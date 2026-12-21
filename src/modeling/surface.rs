//! Bind a mesh to the source in world space, then transfer each attachment
//! to the same triangle on the target. Only Deform contributes output parts.
mod nearest;
use super::*;
use glam::Mat3;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceDeform {
    pub strength: f32,
    pub falloff: f32,
}

impl Default for SurfaceDeform {
    fn default() -> Self {
        Self {
            strength: 1.,
            falloff: 4.,
        }
    }
}

impl SurfaceDeform {
    pub fn valid(self) -> bool {
        (-10.0..=10.).contains(&self.strength) && (1.0..=16.).contains(&self.falloff)
    }
}

const TOPOLOGY: &str = "Source and Target need matching vertex indices and face connectivity.";
type ResultOf<T> = Result<T, &'static str>;

struct Triangle {
    ids: [u32; 3],
    points: [Vec3; 3],
    frame: Mat3,
    neighbors: [Option<usize>; 3],
}

fn frame([a, b, c]: [Vec3; 3]) -> Option<Mat3> {
    let x = (b - a).try_normalize()?;
    let normal = x.cross(c - a);
    if normal.length_squared() <= (c - a).length_squared() * 1e-12 {
        return None;
    }
    let z = normal.try_normalize()?;
    Some(Mat3::from_cols(x, z.cross(x), z))
}

struct Hit {
    bary: Vec2,
    offset: Vec3,
    distance_sq: f32,
}

fn anchor([a, b, c]: [Vec3; 3], uv: Vec2) -> Vec3 {
    a + (b - a) * uv.x + (c - a) * uv.y
}

impl Triangle {
    fn closest(&self, p: Vec3) -> Hit {
        let [a, b, c] = self.points;
        let (ab, ac, ap) = (b - a, c - a, p - a);
        let normal = ab.cross(ac);
        let uv =
            Vec2::new(ap.cross(ac).dot(normal), ab.cross(ap).dot(normal)) / normal.length_squared();
        let bary = if uv.min_element() >= 0. && uv.x + uv.y <= 1. {
            uv
        } else {
            // Outside the triangle the closest feature is an edge or vertex.
            let mut best = f32::INFINITY;
            let mut nearest = Vec2::ZERO;
            for (v, w, x, y) in [
                (a, b, Vec2::ZERO, Vec2::X),
                (b, c, Vec2::X, Vec2::Y),
                (c, a, Vec2::Y, Vec2::ZERO),
            ] {
                let edge = w - v;
                let t = ((p - v).dot(edge) / edge.length_squared()).clamp(0., 1.);
                let distance = p.distance_squared(v + edge * t);
                if distance < best {
                    best = distance;
                    nearest = x.lerp(y, t);
                }
            }
            nearest
        };
        let offset = p - anchor(self.points, bary);
        Hit {
            bary,
            offset,
            distance_sq: offset.length_squared(),
        }
    }

    fn attachment(&self, offset: Vec3, ratio: f32) -> Attachment {
        Attachment {
            ids: self.ids,
            offset: self.frame.transpose() * offset,
            ratio,
        }
    }
}

struct Attachment {
    ids: [u32; 3],
    // Preserve the full offset, including points beyond an open edge.
    offset: Vec3,
    ratio: f32,
}

struct BoundVertex {
    position: Vec3,
    bary: Vec2,
    end: usize,
}

struct Binding {
    vertices: Vec<BoundVertex>,
    attachments: Vec<Attachment>,
}

impl Binding {
    fn new(source: &Mesh, rest: &[Vec3], points: Vec<Vec3>) -> ResultOf<Self> {
        let mut triangles: Vec<Triangle> = Vec::new();
        let mut edges = ahash::HashMap::<[u32; 2], (usize, usize)>::default();
        for &ids in source.indices.as_chunks::<3>().0 {
            let vertices = ids.map(|i| rest[i as usize]);
            let Some(frame) = frame(vertices) else {
                continue;
            };
            let index = triangles.len();
            let mut neighbors = [None; 3];
            for i in 0..3 {
                let key = pair(ids[i], ids[(i + 1) % 3]);
                if let Some((j, slot)) = edges.remove(&key) {
                    neighbors[i] = Some(j);
                    triangles[j].neighbors[slot] = Some(index);
                } else {
                    edges.insert(key, (index, i));
                }
            }
            triangles.push(Triangle {
                ids,
                points: vertices,
                frame,
                neighbors,
            });
        }
        if triangles.is_empty() {
            return Err("Source needs at least one non-degenerate face.");
        }
        drop(edges);
        let tree = nearest::Tree::new(&triangles);
        let mut attachments = Vec::with_capacity(points.len());
        let mut vertices = Vec::with_capacity(points.len());
        for p in points {
            let (index, hit) = tree.nearest(&triangles, p);
            let d = hit.distance_sq;
            let tri = &triangles[index];
            attachments.push(tri.attachment(hit.offset, 1.));
            // The nearest triangle alone locates the anchor. Blend rotations
            // of the same offset across shared edges, so a stretch cannot
            // pull the anchor toward the triangulation diagonal.
            if d > 0. {
                for &neighbor in tri.neighbors.iter().flatten() {
                    let adjacent = &triangles[neighbor];
                    let other = adjacent.closest(p);
                    let ratio = (d / other.distance_sq).min(1.);
                    attachments.push(adjacent.attachment(hit.offset, ratio));
                }
            }
            vertices.push(BoundVertex {
                position: p,
                bary: hit.bary,
                end: attachments.len(),
            });
        }
        Ok(Self {
            vertices,
            attachments,
        })
    }

    fn evaluate(
        &self,
        target: &[Vec3],
        deform: &[Part],
        settings: SurfaceDeform,
    ) -> ResultOf<Vec<Deformation>> {
        let mut output = Vec::with_capacity(deform.len());
        let mut start = 0;
        let mut vertices = self.vertices.iter();
        for part in deform {
            let inverse = part.model.inverse();
            let count = part.shape.counts().0;
            let mut positions = Vec::with_capacity(count as usize);
            for vertex in vertices.by_ref().take(count as usize) {
                let links = &self.attachments[start..vertex.end];
                start = vertex.end;
                let primary = &links[0];
                let points = primary.ids.map(|v| target[v as usize]);
                let mut q = anchor(points, vertex.bary);
                if primary.offset != Vec3::ZERO {
                    let basis = frame(points)
                        .ok_or("A bound Target triangle collapsed. Restore its area.")?;
                    let mut sum = basis * primary.offset;
                    let mut total = 1.;
                    for link in &links[1..] {
                        let weight = link.ratio.powf(0.5 * settings.falloff);
                        if let Some(basis) = frame(link.ids.map(|v| target[v as usize])) {
                            sum += weight * (basis * link.offset);
                            total += weight;
                        }
                    }
                    q += sum / total;
                }
                let world = vertex.position.lerp(q, settings.strength);
                let local = inverse.transform_point3(world);
                if !local.is_finite() {
                    return Err("Surface Deform produced invalid coordinates.");
                }
                positions.push(local.to_array());
            }
            output.push(Deformation::replace((0..count).collect(), positions));
        }
        Ok(output)
    }
}

// Use polygon boundaries, not rendering diagonals, to compare connectivity.
// Rotating a face's first corner, reversing winding or reordering faces does
// not change which vertices the source triangle addresses.
fn canonical_faces(mesh: &Mesh) -> Vec<Polygon<u32>> {
    let mut result: Vec<_> = faces(mesh)
        .map(|face| {
            let mut f = Polygon::from_slice(face);
            let first = f.iter().enumerate().min_by_key(|(_, v)| *v).unwrap().0;
            f.rotate_left(first);
            if f[1] > f[f.len() - 1] {
                f[1..].reverse();
            }
            f
        })
        .collect();
    result.sort_unstable();
    result
}

fn loose(parts: &[Part]) -> Vec<[u32; 2]> {
    let mut edges = Vec::new();
    let mut offset = 0;
    for part in parts {
        if let Primitive::Obj(Some(data)) = &part.shape {
            edges.extend(
                data.topology
                    .loose
                    .iter()
                    .map(|&[a, b]| pair(a + offset, b + offset)),
            );
        }
        offset += part.shape.counts().0;
    }
    edges.sort_unstable();
    edges
}

fn world(mesh: &Mesh, parts: &[Part]) -> ResultOf<Vec<Vec3>> {
    mesh.vertices
        .iter()
        .map(|v| {
            let p = parts[v.part as usize]
                .model
                .transform_point3(v.position.into());
            p.is_finite()
                .then_some(p)
                .ok_or("Surface Deform needs finite coordinates.")
        })
        .collect()
}

fn evaluated(parts: &[Part]) -> Arc<Mesh> {
    MeshCache::default().update(
        &Scene {
            parts: parts.to_vec(),
        },
        None,
    )
}

pub(super) struct Cache {
    source: Vec<Part>,
    deform: Vec<Part>,
    source_mesh: Arc<Mesh>,
    rest: ResultOf<Vec<Vec3>>,
    binding: Option<ResultOf<Binding>>,
    target: Vec<Part>,
    target_mesh: Arc<Mesh>,
    topology: ResultOf<()>,
    settings: SurfaceDeform,
    pub(super) output: ResultOf<Vec<Deformation>>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceDeform")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl Cache {
    fn new(source: &[Part], deform: &[Part]) -> Self {
        let source_mesh = evaluated(source);
        Self {
            source: source.to_vec(),
            deform: deform.to_vec(),
            rest: world(&source_mesh, source),
            source_mesh,
            binding: None,
            target: vec![],
            target_mesh: Arc::default(),
            topology: Ok(()),
            settings: Default::default(),
            output: Ok(vec![]),
        }
    }

    fn set_target(&mut self, target: &[Part]) {
        if target.len() != self.target.len()
            || target
                .iter()
                .zip(&self.target)
                .any(|(a, b)| a.shape != b.shape || a.deformations != b.deformations)
        {
            self.target_mesh = evaluated(target);
            let source = &self.source_mesh;
            let mesh = &self.target_mesh;
            self.topology = if source.vertices.len() != mesh.vertices.len()
                || source.faces.len() != mesh.faces.len()
                || loose(&self.source) != loose(target)
                || (!faces(source).eq(faces(mesh))
                    && canonical_faces(source) != canonical_faces(mesh))
            {
                Err(TOPOLOGY)
            } else {
                Ok(())
            };
        }
        self.target = target.to_vec();
    }

    fn update(&mut self) -> ResultOf<Vec<Deformation>> {
        if self.source.is_empty() {
            return Err("Connect a mesh to Source.");
        }
        if self.target.is_empty() {
            return Err("Connect a mesh to Target.");
        }
        if self.deform.is_empty() {
            return Err("Connect the mesh to move to Deform.");
        }
        self.topology?;
        let rest = self.rest.as_ref().map_err(|&message| message)?;
        let points = world(&self.target_mesh, &self.target)?;
        // Delay building the spatial index until all three inputs are usable.
        let binding = self
            .binding
            .get_or_insert_with(|| {
                Binding::new(
                    &self.source_mesh,
                    rest,
                    world(&evaluated(&self.deform), &self.deform)?,
                )
            })
            .as_ref()
            .map_err(|&message| message)?;
        if self.settings.strength == 0. || *rest == points {
            return Ok(vec![]);
        }
        binding.evaluate(&points, &self.deform, self.settings)
    }
}

impl ModelCache {
    pub(crate) fn surface_deform(
        &self,
        id: NodeId,
        source: &[Part],
        target: &[Part],
        deform: &mut [Part],
        settings: SurfaceDeform,
    ) {
        let mut caches = self.surfaces.borrow_mut();
        let rebind = !caches
            .get(&id)
            .is_some_and(|c| same_geometry(source, &c.source) && same_geometry(deform, &c.deform));
        if rebind {
            caches.insert(id, Cache::new(source, deform));
        }
        let c = caches.get_mut(&id).unwrap();
        let target_changed = !same_geometry(target, &c.target);
        if target_changed {
            c.set_target(target);
        }
        if rebind || target_changed || c.settings != settings {
            c.settings = settings;
            c.output = c.update();
        }
        if let Ok(result) = &c.output {
            for (part, change) in deform.iter_mut().zip(result) {
                part.deformations.push(change.clone());
            }
        }
    }
}
