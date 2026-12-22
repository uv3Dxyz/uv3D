//! Bind a mesh to the source in world space, then transfer each attachment
//! to the same triangle on the target. Only Deform contributes output parts.
use super::spatial::{Tree, anchor, closest};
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

use super::deform::ResultOf;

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

impl Triangle {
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

pub(super) struct Binding {
    vertices: Vec<BoundVertex>,
    attachments: Vec<Attachment>,
}

impl Binding {
    pub(super) fn new(source: &Mesh, rest: &[Vec3], points: Vec<Vec3>) -> ResultOf<Self> {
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
        let tree = Tree::new(triangles.len(), |i| triangles[i].points);
        let mut attachments = Vec::with_capacity(points.len());
        let mut vertices = Vec::with_capacity(points.len());
        for p in points {
            let (index, hit) = tree
                .nearest(p, |i| {
                    let hit = closest(triangles[i].points, p);
                    Some((hit.distance_sq, hit))
                })
                .ok_or("Source is too far from the Deform mesh.")?;
            let d = hit.distance_sq;
            let tri = &triangles[index];
            attachments.push(tri.attachment(hit.offset, 1.));
            // The nearest triangle alone locates the anchor. Blend rotations
            // of the same offset across shared edges, so a stretch cannot
            // pull the anchor toward the triangulation diagonal.
            if d > 0. {
                for &neighbor in tri.neighbors.iter().flatten() {
                    let adjacent = &triangles[neighbor];
                    let other = closest(adjacent.points, p);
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

    pub(super) fn point(
        &self,
        index: usize,
        target: &[Vec3],
        settings: SurfaceDeform,
        influence: f32,
    ) -> ResultOf<Vec3> {
        let vertex = &self.vertices[index];
        let start = if index == 0 {
            0
        } else {
            self.vertices[index - 1].end
        };
        let links = &self.attachments[start..vertex.end];
        let primary = &links[0];
        let points = primary.ids.map(|v| target[v as usize]);
        let mut q = anchor(points, vertex.bary);
        if primary.offset != Vec3::ZERO {
            let basis =
                frame(points).ok_or("A bound Target triangle collapsed. Restore its area.")?;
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
        Ok(vertex.position.lerp(q, settings.strength * influence))
    }
}
