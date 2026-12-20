//! Selection walks use the polygon edges of one evaluated part. Indices stay
//! local to that part, even when a Join uses the same source several times.
use super::elements::{Edit, Range, ranges};
use crate::{
    geometry::{Hidden, Mesh, Primitive},
    graph::{Element, MeshKey, NodeId, Part, Scene},
};
use eframe::egui::emath::OrderedFloat;
#[cfg(test)]
use glam::Vec3;
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap, HashMap},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Strip {
    Loop,
    Ring,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Grow,
    Shrink,
}

struct Topology {
    edges: Vec<[usize; 2]>,
    incident: Vec<Vec<usize>>,
    // For each edge, the incident faces and the opposite edge in each.
    across: Vec<Vec<(usize, usize)>>,
    quads: Vec<Vec<usize>>,
}

impl Hidden {
    // Validate saved masks before any display indices are remapped.
    pub fn valid_connections(&self, shape: Primitive) -> bool {
        if !self.vertices.contains(&true) && !self.edges.contains(&true) {
            return true;
        }
        let part = Part::new(0, 0, Vec::new(), shape.clone(), Default::default());
        let range = Range {
            part: &part,
            first: 0,
            edge: 0,
            face: 0,
        };
        let topology = Topology::new(range, &Mesh::join(&[shape]));
        topology.edges.iter().enumerate().all(|(i, &[a, b])| {
            if self.edges[i] {
                topology.across[i].iter().all(|&(f, _)| self.faces[f])
            } else {
                !self.vertices[a] && !self.vertices[b]
            }
        })
    }
}

// Attribute conversion uses all boundary edges, including hidden ones.
pub(super) fn face_edges(part: Range<'_>, mesh: &Mesh) -> Vec<Vec<usize>> {
    let key = |a: usize, b: usize| [a.min(b), a.max(b)];
    let mut by_pair = HashMap::with_capacity(part.len(Element::Edge));
    for edge in 0..part.len(Element::Edge) {
        let [a, b, _, _] = part.vertices(mesh, Element::Edge, edge);
        by_pair.insert(key(a, b), edge);
    }
    (0..part.len(Element::Face))
        .map(|face| {
            let [a, b, c, d] = part.vertices(mesh, Element::Face, face);
            [[a, b], [b, c], [c, d], [d, a]]
                .into_iter()
                .filter(|[u, v]| u != v)
                .map(|[u, v]| by_pair[&key(u, v)])
                .collect()
        })
        .collect()
}

impl Topology {
    // Hide propagation needs the original incidence lists. Selection walks
    // use only the connections left after hiding, even when X-Ray is on.
    fn visible(part: Range<'_>, mesh: &Mesh) -> Self {
        let mut topology = Self::new(part, mesh);
        if !mesh.hidden.edges.is_empty() {
            for edges in &mut topology.incident {
                edges.retain(|&i| !part.hidden(mesh, Element::Edge, i));
            }
            for faces in &mut topology.across {
                faces.retain(|&(i, _)| !part.hidden(mesh, Element::Face, i));
            }
        }
        topology
    }

    fn new(part: Range<'_>, mesh: &Mesh) -> Self {
        let mut incident = vec![Vec::new(); part.len(Element::Vertex)];
        let edges = (0..part.len(Element::Edge))
            .map(|edge| {
                let [a, b, _, _] = part.vertices(mesh, Element::Edge, edge);
                let pair = [a - part.first, b - part.first];
                for v in pair {
                    incident[v].push(edge);
                }
                pair
            })
            .collect::<Vec<_>>();
        let mut across = vec![Vec::new(); edges.len()];
        let quads = face_edges(part, mesh);
        for (face, quad) in quads.iter().enumerate() {
            for (i, &edge) in quad.iter().enumerate() {
                let opposite = if quad.len() == 4 {
                    quad[(i + 2) % 4]
                } else {
                    edge
                };
                across[edge].push((face, opposite));
            }
        }
        Self {
            edges,
            incident,
            across,
            quads,
        }
    }

    fn strip(&self, seed: usize, domain: Element, kind: Strip) -> Option<(BTreeSet<u32>, u32)> {
        let active = match domain {
            Element::Edge => seed,
            Element::Vertex => self.edges[seed][0],
            Element::Face => self.across[seed].first()?.0,
        };
        let mut result = BTreeSet::new();
        let mut visited = vec![false; self.edges.len()];
        let mut pending = vec![seed];
        while let Some(edge) = pending.pop() {
            if std::mem::replace(&mut visited[edge], true) {
                continue;
            }
            match domain {
                Element::Edge => {
                    result.insert(edge as u32);
                }
                Element::Vertex => result.extend(self.edges[edge].map(|v| v as u32)),
                Element::Face => result.extend(self.across[edge].iter().map(|&(f, _)| f as u32)),
            }
            if kind == Strip::Ring || domain == Element::Face {
                // Both edge rings and face strips cross opposite quad edges.
                pending.extend(self.across[edge].iter().map(|&(_, opposite)| opposite));
                continue;
            }
            for v in self.edges[edge] {
                // Loops continue through regular vertices along the only
                // edge sharing no face with the incoming edge. Stop at poles.
                if self.incident[v].len() == 4 && self.across[edge].len() == 2 {
                    let mut next = self.incident[v].iter().copied().filter(|&other| {
                        self.across[other].len() == 2
                            && !self.across[other]
                                .iter()
                                .any(|(face, _)| self.across[edge].iter().any(|(f, _)| f == face))
                    });
                    if let (Some(other), None) = (next.next(), next.next()) {
                        pending.push(other);
                    }
                }
            }
        }
        Some((result, active as u32))
    }

    // Visit each neighbor and the connecting edge (or shared vertex for
    // edge selection). Paths and grow/shrink use identical connectivity.
    fn neighbors(&self, domain: Element, i: usize, mut visit: impl FnMut(usize, usize)) {
        match domain {
            Element::Vertex => {
                for &edge in &self.incident[i] {
                    let [a, b] = self.edges[edge];
                    visit(if a == i { b } else { a }, edge);
                }
            }
            Element::Edge => {
                for v in self.edges[i] {
                    for &other in &self.incident[v] {
                        if other != i {
                            visit(other, v);
                        }
                    }
                }
            }
            Element::Face => {
                for &edge in &self.quads[i] {
                    for &(other, _) in &self.across[edge] {
                        if other != i {
                            visit(other, edge);
                        }
                    }
                }
            }
        }
    }

    fn linked(&self, domain: Element, seeds: Vec<usize>, selected: &mut BTreeSet<u32>) {
        let len = match domain {
            Element::Vertex => self.incident.len(),
            Element::Edge => self.edges.len(),
            Element::Face => self.quads.len(),
        };
        let mut visited = vec![false; len];
        let mut pending = seeds;
        while let Some(i) = pending.pop() {
            if std::mem::replace(&mut visited[i], true) {
                continue;
            }
            selected.insert(i as u32);
            self.neighbors(domain, i, |other, _| {
                if !visited[other] {
                    pending.push(other);
                }
            });
        }
    }

    fn hide(
        &self,
        hidden: &mut Hidden,
        domain: Element,
        selected: Option<&BTreeSet<u32>>,
        unselected: bool,
    ) {
        let was_hidden = hidden.clone();
        let mask = match domain {
            Element::Vertex => &mut hidden.vertices,
            Element::Edge => &mut hidden.edges,
            Element::Face => &mut hidden.faces,
        };
        for (i, flag) in mask.iter_mut().enumerate() {
            *flag |= selected.is_some_and(|s| s.contains(&(i as u32))) != unselected;
        }
        // A face needs its entire boundary, but a shared edge or vertex
        // stays visible as long as a visible element still uses it.
        if domain == Element::Vertex {
            for (i, &[a, b]) in self.edges.iter().enumerate() {
                hidden.edges[i] |= hidden.vertices[a] || hidden.vertices[b];
            }
        }
        if domain == Element::Face {
            for (i, faces) in self.across.iter().enumerate() {
                hidden.edges[i] |= faces.iter().any(|&(f, _)| !was_hidden.faces[f])
                    && faces.iter().all(|&(f, _)| hidden.faces[f]);
            }
        } else {
            for (i, quad) in self.quads.iter().enumerate() {
                hidden.faces[i] |= quad.iter().any(|&e| hidden.edges[e]);
            }
        }
        if domain != Element::Vertex {
            for (i, edges) in self.incident.iter().enumerate() {
                hidden.vertices[i] |= edges.iter().any(|&e| !was_hidden.edges[e])
                    && edges.iter().all(|&e| hidden.edges[e]);
            }
        }
    }

    fn step(&self, domain: Element, selected: &mut BTreeSet<u32>, step: Step) {
        // Evaluate the old boundary in full before changing membership.
        let mut boundary = Vec::new();
        for &i in selected.iter() {
            self.neighbors(domain, i as usize, |other, _| {
                let other = other as u32;
                if !selected.contains(&other) {
                    boundary.push(if step == Step::Grow { other } else { i });
                }
            });
        }
        match step {
            Step::Grow => selected.extend(boundary),
            Step::Shrink => {
                for i in boundary {
                    selected.remove(&i);
                }
            }
        }
    }

    fn shortest_path(
        &self,
        part: Range<'_>,
        mesh: &Mesh,
        domain: Element,
        start: usize,
        end: usize,
    ) -> Option<Vec<u32>> {
        // Dijkstra on evaluated geometry. Measure between element centers
        // via their shared vertex or edge midpoint so folds cannot offer
        // a straight-line shortcut through empty space.
        let center = |kind, i| {
            let p = mesh.center(part.vertices(mesh, kind, i));
            part.part.model.transform_vector3(p)
        };
        let connector = if domain == Element::Edge {
            Element::Vertex
        } else {
            Element::Edge
        };
        let mut distance = vec![f32::INFINITY; part.len(domain)];
        let mut previous = vec![usize::MAX; distance.len()];
        distance[start] = 0.;
        let mut queue = BinaryHeap::from([Reverse((OrderedFloat(0_f32), start))]);
        while let Some(Reverse((OrderedFloat(cost), i))) = queue.pop() {
            if cost > distance[i] {
                continue;
            }
            if i == end {
                let mut path = vec![end as u32];
                let mut cursor = end;
                while cursor != start {
                    cursor = previous[cursor];
                    path.push(cursor as u32);
                }
                return Some(path);
            }
            let from = center(domain, i);
            self.neighbors(domain, i, |next, via| {
                let joint = center(connector, via);
                let candidate = cost + from.distance(joint) + joint.distance(center(domain, next));
                if candidate < distance[next] {
                    distance[next] = candidate;
                    previous[next] = i;
                    queue.push(Reverse((OrderedFloat(candidate), next)));
                }
            });
        }
        None
    }
}

impl Edit {
    pub fn hide(&mut self, scene: &Scene, mesh: &Mesh, id: NodeId, unselected: bool) {
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let key = &r.part.key;
            let selected = self.selected.get(key);
            let count = selected.map_or(0, BTreeSet::len);
            if (!unselected && count == 0) || (unselected && count == r.len(self.domain)) {
                continue;
            }
            let hidden = self
                .hidden
                .entry(key.clone())
                .or_insert_with(|| Hidden::empty_for(r));
            Topology::new(r, mesh).hide(hidden, self.domain, selected, unselected);
            if !unselected {
                self.selected.remove(key);
            }
        }
        self.history
            .retain(|(key, i)| self.selected.get(key).is_some_and(|s| s.contains(i)));
    }

    pub fn select_linked(
        &mut self,
        scene: &Scene,
        mesh: &Mesh,
        id: NodeId,
        hit: Option<(MeshKey, u32)>,
    ) {
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let key = &r.part.key;
            let seeds = match &hit {
                Some((picked, i)) if picked == key => vec![*i as usize],
                Some(_) => continue,
                None => {
                    let Some(set) = self.selected.get(key).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    set.iter().map(|&i| i as usize).collect()
                }
            };
            let selected = self.selected.entry(key.clone()).or_default();
            Topology::visible(r, mesh).linked(self.domain, seeds, selected);
        }
        if let Some(hit) = hit {
            self.history.retain(|entry| *entry != hit);
            self.history.push(hit);
        }
    }

    pub fn select_strip(
        &mut self,
        scene: &Scene,
        mesh: &Mesh,
        id: NodeId,
        (key, seed): (MeshKey, u32),
        kind: Strip,
        toggle: bool,
    ) {
        let Some(range) = ranges(scene).find(|r| r.part.owner == id && r.part.key == key) else {
            return;
        };
        let Some((indices, active)) =
            Topology::visible(range, mesh).strip(seed as usize, self.domain, kind)
        else {
            return;
        };
        if !toggle {
            self.clear();
        }
        let set = self.selected.entry(key.clone()).or_default();
        self.history
            .retain(|(k, i)| *k != key || !indices.contains(i));
        if toggle && indices.is_subset(set) {
            set.retain(|i| !indices.contains(i));
            if set.is_empty() {
                self.selected.remove(&key);
            }
        } else {
            set.extend(indices);
            self.history.push((key, active));
        }
    }

    pub fn select_path(&mut self, scene: &Scene, mesh: &Mesh, id: NodeId, hit: (MeshKey, u32)) {
        let Some((key, start)) = self.active(scene, id) else {
            self.click(hit, false);
            return;
        };
        if *key != hit.0 {
            return;
        }
        let Some(range) = ranges(scene).find(|r| r.part.owner == id && r.part.key == hit.0) else {
            return;
        };
        let topology = Topology::visible(range, mesh);
        let Some(path) =
            topology.shortest_path(range, mesh, self.domain, start as usize, hit.1 as usize)
        else {
            return;
        };
        let selected = self.selected.get_mut(&hit.0).unwrap();
        if path.iter().all(|i| selected.contains(i)) {
            // Preserve single-element subtraction on an already complete path.
            self.click(hit, true);
            return;
        }
        selected.extend(path);
        self.history.retain(|entry| *entry != hit);
        self.history.push(hit);
    }

    pub fn step_selection(&mut self, scene: &Scene, mesh: &Mesh, id: NodeId, step: Step) {
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            if let Some(selected) = self.selected.get_mut(&r.part.key)
                && !selected.is_empty()
                && selected.len() < r.len(self.domain)
            {
                Topology::visible(r, mesh).step(self.domain, selected, step);
            }
        }
        self.selected.retain(|_, set| !set.is_empty());
        self.history
            .retain(|(key, i)| self.selected.get(key).is_some_and(|s| s.contains(i)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::Primitive,
        graph::{Graph, Kind},
    };
    use glam::Mat4;

    #[test]
    fn path_lengths_include_deformation_and_object_scale() {
        let mut graph = Graph::empty();
        graph.add(Kind::Source(Primitive::CUBE), None);
        let mut scene = graph.evaluate();
        let mut mesh = Mesh::join(&[Primitive::CUBE]);
        // Push both two-step routes far below the cube. Going via the
        // top now takes more edges but less distance.
        for i in [1, 2] {
            mesh.vertices[i].position[2] = -10.;
        }
        let range = ranges(&scene).next().unwrap();
        let topology = Topology::new(range, &mesh);
        let path = topology
            .shortest_path(range, &mesh, Element::Vertex, 0, 3)
            .unwrap();
        assert_eq!(path.len(), 5);
        assert!(path.contains(&4) && path.contains(&7));
        scene.parts[0].model = Mat4::from_scale(Vec3::new(1., 1., 0.05));
        let range = ranges(&scene).next().unwrap();
        let path = topology
            .shortest_path(range, &mesh, Element::Vertex, 0, 3)
            .unwrap();
        assert_eq!(path.len(), 3);
        assert!(path.contains(&1) || path.contains(&2));
    }
}
