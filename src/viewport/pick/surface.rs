use super::{Element, Mesh, Picker, Pos2, Scene, Vec3, ranges};
use crate::viewport::elements::Range;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(in crate::viewport) struct Contact {
    pub(super) face: usize,
    pub world: Vec3,
    pub scale: f32,
}

impl Picker {
    pub(in crate::viewport) fn contact(&self, pos: Pos2) -> Option<Contact> {
        if let Some(probe) = &self.probe {
            return probe.contact(&self.mesh, &self.view, pos);
        }
        let hit = self.front(pos)?;
        Some(Contact {
            face: hit.face,
            world: hit.world,
            scale: self.view.scale_at(hit.world),
        })
    }
}

// Approximate surface distance by crossing polygons at shared vertices and at
// the closest point on each boundary edge. The latter lets a dab wrap over
// a long edge even when neither endpoint is inside the brush.
pub(in crate::viewport) struct SurfaceBrush {
    pub(in crate::viewport) links: Arc<SurfaceLinks>,
    wave: Wave,
}

// Compact adjacency lists keep memory proportional to the number of corners.
// Store each edge in both endpoint lists, including loose edges used by Smooth.
struct Lists {
    offsets: Vec<u32>,
    items: Vec<u32>,
}

impl Lists {
    fn build(n: usize, pairs: impl Iterator<Item = (u32, u32)> + Clone) -> Self {
        let mut offsets = vec![0u32; n + 1];
        for (i, _) in pairs.clone() {
            offsets[i as usize] += 1;
        }
        let mut count = 0;
        for end in &mut offsets {
            count += *end;
            *end = count;
        }
        let mut items = vec![0; count as usize];
        for (i, v) in pairs {
            let at = &mut offsets[i as usize];
            *at -= 1;
            items[*at as usize] = v;
        }
        Self { offsets, items }
    }

    fn get(&self, i: usize) -> &[u32] {
        &self.items[self.offsets[i] as usize..self.offsets[i + 1] as usize]
    }
}

pub(in crate::viewport) struct SurfaceLinks {
    sites: Vec<u32>,
    incident: Lists,
    edges: Lists,
    scratch: std::sync::Mutex<Option<Wave>>,
}

impl Drop for SurfaceBrush {
    fn drop(&mut self) {
        *self.links.scratch.lock().unwrap() = Some(std::mem::take(&mut self.wave));
    }
}
#[derive(Default)]
struct Wave {
    distances: Vec<f32>,
    touched: Vec<usize>,
    queue: BinaryHeap<Reverse<(u32, usize)>>,
}

impl Wave {
    fn visit(&mut self, site: usize, distance: f32) {
        if self.distances[site].is_infinite() {
            self.touched.push(site);
        }
        self.distances[site] = distance;
        // Non-negative finite floats have the same ordering as their bits.
        self.queue.push(Reverse((distance.to_bits(), site)));
    }

    fn pop(&mut self) -> Option<(usize, f32)> {
        while let Some(Reverse((bits, site))) = self.queue.pop() {
            let distance = f32::from_bits(bits);
            if distance <= self.distances[site] {
                return Some((site, distance));
            }
        }
        None
    }
}

impl SurfaceLinks {
    pub(in crate::viewport) fn new(mesh: &Mesh) -> Self {
        let vertices = mesh.vertices.len();
        let endpoints = mesh.edges.as_chunks::<2>().0;
        let edges = Lists::build(
            vertices,
            endpoints
                .iter()
                .enumerate()
                .flat_map(|(i, &[a, b])| [(a, i as u32), (b, i as u32)]),
        );
        let mut sites = Vec::with_capacity(mesh.faces.corners.len() * 2);
        for f in mesh.faces.iter() {
            for (j, &u) in f.iter().enumerate() {
                let v = f[(j + 1) % f.len()];
                let (a, b) = if edges.get(u as usize).len() <= edges.get(v as usize).len() {
                    (u, v)
                } else {
                    (v, u)
                };
                let edge = edges
                    .get(a as usize)
                    .iter()
                    .find(|&&id| endpoints[id as usize].contains(&b))
                    .unwrap();
                sites.extend([u, vertices as u32 + edge]);
            }
        }
        let incident = Lists::build(
            vertices + endpoints.len(),
            (0..mesh.faces.len()).flat_map(|i| {
                let span = mesh.faces.range(i);
                sites[span.start * 2..span.end * 2]
                    .iter()
                    .map(move |&s| (s, i as u32))
            }),
        );
        Self {
            sites,
            incident,
            edges,
            scratch: Default::default(),
        }
    }

    pub(in crate::viewport) fn faces(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        self.incident.get(i as usize).iter().rev().copied()
    }

    pub(in crate::viewport) fn ring<'a>(
        &'a self,
        mesh: &'a Mesh,
        i: usize,
    ) -> impl Iterator<Item = u32> + 'a {
        self.edges.get(i).iter().rev().map(move |&id| {
            let [a, b] = mesh.edges.as_chunks::<2>().0[id as usize];
            if a as usize == i { b } else { a }
        })
    }

    pub(in crate::viewport) fn brush(self: &Arc<Self>) -> SurfaceBrush {
        SurfaceBrush {
            links: self.clone(),
            wave: self.scratch.lock().unwrap().take().unwrap_or_else(|| Wave {
                distances: vec![f32::INFINITY; self.incident.offsets.len() - 1],
                ..Default::default()
            }),
        }
    }
}
impl SurfaceBrush {
    pub(in crate::viewport) fn dab<'a>(
        &mut self,
        picker: &Picker,
        scene: &'a Scene,
        domain: Element,
        contact: Contact,
        radius: f32,
        hits: &mut Vec<(u32, f32)>,
    ) -> Range<'a> {
        let mesh = &picker.mesh;
        let vertices = mesh.vertices.len();
        let part = mesh.vertices[mesh.faces.get(contact.face)[0] as usize].part as usize;
        let range = ranges(scene).nth(part).unwrap();
        let offset = match domain {
            Element::Vertex => range.first,
            Element::Edge => range.edge,
            Element::Face => range.face,
        };
        hits.clear();
        let mut mark = |index: usize, distance: f32| {
            if !mesh.hidden.get(domain, index) {
                hits.push(((index - offset) as u32, 1. - distance / radius));
            }
        };
        let edge_site = |site: usize| {
            let [a, b] =
                mesh.edges.as_chunks::<2>().0[site - vertices].map(|i| picker.world(i as usize));
            let edge = b - a;
            let t = (contact.world - a).dot(edge) / edge.length_squared().max(1e-20);
            (a + edge * t.clamp(0., 1.), t)
        };
        let mut expand = |face: usize, from: Vec3, travelled: f32, wave: &mut Wave| {
            if domain == Element::Face {
                mark(face, travelled);
            }
            let span = mesh.faces.range(face);
            for &id in &self.links.sites[span.start * 2..span.end * 2] {
                let site = id as usize;
                if wave.distances[site] <= travelled {
                    continue;
                }
                let point = if site < vertices {
                    picker.world(site)
                } else {
                    let (p, t) = edge_site(site);
                    // A clamped crossing lies exactly on a vertex. The vertex
                    // already reaches every face of the edge at the same cost.
                    if domain == Element::Vertex && (t <= 0. || t >= 1.) {
                        wave.distances[site] = 0.;
                        wave.touched.push(site);
                        continue;
                    }
                    p
                };
                let distance = travelled + from.distance(point);
                if distance < radius && distance < wave.distances[site] {
                    wave.visit(site, distance);
                }
            }
        };
        expand(contact.face, contact.world, 0., &mut self.wave);
        while let Some((site, distance)) = self.wave.pop() {
            let point = if site < vertices {
                picker.world(site)
            } else {
                edge_site(site).0
            };
            for face in self.links.faces(site as u32) {
                if !mesh.hidden.get(Element::Face, face as usize) {
                    expand(face as usize, point, distance, &mut self.wave);
                }
            }
        }
        // A shorter path can reach the same vertex via a later face. Emit
        // just its final distance so it has one vote in a sculpt brush plane.
        for site in self.wave.touched.drain(..) {
            let distance = std::mem::replace(&mut self.wave.distances[site], f32::INFINITY);
            match domain {
                Element::Vertex if site < vertices => mark(site, distance),
                Element::Edge if site >= vertices => mark(site - vertices, distance),
                _ => {}
            }
        }
        range
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::elements::Values;
    use crate::{geometry::Primitive, graph::Part, viewport::pick::View};
    use eframe::egui::{Rect, pos2, vec2};
    use glam::Mat4;

    // Looking straight down at the top face, the sides are fully edge-on.
    // The second cube is only five pixels away but has no shared edges.
    fn paint(domain: Element, pos: Pos2, radius: f32) -> Values {
        let mut scene = Scene {
            parts: (1..=2)
                .map(|i| Part::new(i, i, vec![], Primitive::CUBE, Default::default()))
                .collect(),
        };
        scene.parts[1].model = Mat4::from_translation(Vec3::X * 2.05);
        let view = View {
            rect: Rect::from_min_size(Pos2::ZERO, vec2(600., 600.)),
            vp: Mat4::orthographic_rh(-3., 3., -3., 3., 0.1, 100.)
                * Mat4::look_at_rh(Vec3::Z * 5., Vec3::ZERO, Vec3::Y),
            right: Vec3::X,
            up: Vec3::Y,
            scale: 0.01,
        };
        let picker = Picker::new(&view, &scene, Mesh::join(&[Primitive::CUBE; 2]).into());
        let mut brush = Arc::new(SurfaceLinks::new(picker.mesh())).brush();
        let mut values = Values::new();
        let contact = picker.contact(pos).unwrap();
        let mut hits = Vec::new();
        let range = brush.dab(
            &picker,
            &scene,
            domain,
            contact,
            radius * contact.scale,
            &mut hits,
        );
        for (i, weight) in hits {
            let best = values
                .entry(range.part.key.clone())
                .or_default()
                .entry(i)
                .or_default();
            *best = best.max(weight);
        }
        assert!(values.keys().all(|key| key.source == 1));
        values
    }

    #[test]
    fn short_dab_wraps_across_a_long_edge_without_crossing_a_gap() {
        let pos = pos2(390., 300.);
        let faces = paint(Element::Face, pos, 40.);
        let weights = faces.values().next().unwrap();
        assert_eq!(weights.len(), 2);
        assert_eq!(weights[&1], 1.);
        assert!((weights[&5] - 0.75).abs() < 1e-5);
        let edges = paint(Element::Edge, pos, 40.);
        let weights = edges.values().next().unwrap();
        assert_eq!(weights.len(), 1);
        assert!((weights[&10] - 0.75).abs() < 1e-5);
    }

    #[test]
    fn hidden_side_requires_enough_radius_to_travel_around_the_corner() {
        let pos = pos2(395., 395.);
        let near = paint(Element::Vertex, pos, 100.);
        let weights = near.values().next().unwrap();
        assert!(weights.contains_key(&5));
        assert!(!weights.contains_key(&1));
        let far = paint(Element::Vertex, pos, 220.);
        let weights = far.values().next().unwrap();
        assert!(weights[&1] > 0. && weights[&1] < weights[&5]);
        // The bottom face is two units behind the contact but three units away along the surface.
        let center = paint(Element::Face, pos2(300., 300.), 250.);
        assert!(!center.values().next().unwrap().contains_key(&0));
    }
}
