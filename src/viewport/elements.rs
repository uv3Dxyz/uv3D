use crate::{
    geometry::{Hidden, Mesh, Primitive},
    graph::{Attribute, Deformation, Element, Island, MeshKey, NodeId, Part, Scene, SelectionPart},
};
use glam::Vec3;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub type Selection = BTreeMap<MeshKey, BTreeSet<u32>>;
pub type Values = BTreeMap<MeshKey, BTreeMap<u32, f32>>;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Edit {
    pub domain: Element,
    pub painting: bool,
    #[serde(with = "selection_pairs")]
    pub selected: Selection,
    #[serde(
        default,
        with = "selection_pairs",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub hidden: BTreeMap<MeshKey, Hidden>,
    pub history: Vec<(MeshKey, u32)>,
}

// JSON object keys must be strings. Keep the complete mesh identity in a
// sequence of (key, element data) pairs instead.
mod selection_pairs {
    use super::{BTreeMap, MeshKey};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize>(
        items: &BTreeMap<MeshKey, T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(items)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<BTreeMap<MeshKey, T>, D::Error> {
        let pairs = Vec::<(MeshKey, T)>::deserialize(d)?;
        Ok(pairs.into_iter().collect())
    }
}

#[derive(Clone, Copy)]
pub struct Range<'a> {
    pub part: &'a Part,
    pub first: usize,
    pub edge: usize,
    pub face: usize,
}

pub fn ranges(scene: &Scene) -> impl Iterator<Item = Range<'_>> {
    let (mut first, mut edge, mut face) = (0, 0, 0);
    scene.parts.iter().map(move |part| {
        let range = Range {
            part,
            first,
            edge,
            face,
        };
        first += range.len(Element::Vertex);
        edge += range.len(Element::Edge);
        face += range.len(Element::Face);
        range
    })
}

impl Range<'_> {
    pub fn len(&self, domain: Element) -> usize {
        element_count(self.part.shape, domain) as usize
    }

    pub fn hidden(&self, mesh: &Mesh, domain: Element, index: usize) -> bool {
        let offset = match domain {
            Element::Vertex => self.first,
            Element::Edge => self.edge,
            Element::Face => self.face,
        };
        mesh.hidden.get(domain, offset + index)
    }

    // Both mesh generators emit a quad as two consecutive triangles. The edge
    // buffer contains only boundary edges, with no triangulation diagonals.
    pub fn vertices(&self, mesh: &Mesh, domain: Element, index: usize) -> [usize; 4] {
        match domain {
            Element::Vertex => [self.first + index; 4],
            Element::Edge => {
                let i = 2 * (self.edge + index);
                let a = mesh.edges[i] as usize;
                let b = mesh.edges[i + 1] as usize;
                [a, b, a, b]
            }
            Element::Face => {
                let i = 6 * (self.face + index);
                [0, 1, 2, 5].map(|j| mesh.indices[i + j] as usize)
            }
        }
    }
}

fn element_count(shape: Primitive, domain: Element) -> u32 {
    let (vertices, triangles) = shape.counts();
    match domain {
        Element::Vertex => vertices,
        Element::Edge => match shape {
            Primitive::Cube { .. } => 12,
            Primitive::Tube(_) => vertices * 2,
        },
        Element::Face => triangles / 2,
    }
}

impl Edit {
    pub fn validate(&self) -> Result<(), &'static str> {
        for (key, hidden) in &self.hidden {
            let shape = Primitive::from_resolution(key.resolution)?;
            for domain in [Element::Vertex, Element::Edge, Element::Face] {
                if hidden.mask(domain).len() != element_count(shape, domain) as usize {
                    return Err("Invalid hidden element mask.");
                }
            }
            if !hidden.valid_connections(shape) {
                return Err("Visible geometry depends on hidden elements.");
            }
        }
        for (key, selected) in &self.selected {
            let count = element_count(Primitive::from_resolution(key.resolution)?, self.domain);
            if selected.last().is_some_and(|&index| index >= count) {
                return Err("Selection index outside the mesh.");
            }
            if self
                .hidden
                .get(key)
                .is_some_and(|h| selected.iter().any(|&i| h.get(self.domain, i as usize)))
            {
                return Err("A hidden element cannot be selected.");
            }
        }
        Ok(())
    }

    pub fn click(&mut self, hit: (MeshKey, u32), toggle: bool) {
        if !toggle {
            self.clear();
        }
        let set = self.selected.entry(hit.0.clone()).or_default();
        if toggle && set.remove(&hit.1) {
            self.history.retain(|entry| *entry != hit);
        } else {
            set.insert(hit.1);
            self.history.push(hit);
        }
    }

    pub fn select_all(&mut self, scene: &Scene, id: NodeId) {
        self.select_except(scene, id, Selection::new());
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.history.clear();
    }

    pub fn invert(&mut self, scene: &Scene, id: NodeId) {
        let old = std::mem::take(&mut self.selected);
        self.history.clear();
        self.select_except(scene, id, old);
    }

    fn select_except(&mut self, scene: &Scene, id: NodeId, old: Selection) {
        self.selected.clear();
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let previous = old.get(&r.part.key);
            let hidden = self.hidden.get(&r.part.key);
            let set: BTreeSet<_> = (0..r.len(self.domain) as u32)
                .filter(|i| previous.is_none_or(|s| !s.contains(i)))
                .filter(|&i| hidden.is_none_or(|h| !h.get(self.domain, i as usize)))
                .collect();
            if !set.is_empty() {
                self.selected.insert(r.part.key.clone(), set);
            }
        }
    }

    // Paths and the Active Element pivot must agree on the start element.
    // Region selections have no click history, so use a stable fallback.
    pub fn active(&self, scene: &Scene, id: NodeId) -> Option<(&MeshKey, u32)> {
        self.history
            .iter()
            .rev()
            .find(|(key, index)| {
                self.selected.get(key).is_some_and(|s| s.contains(index))
                    && scene.parts.iter().any(|p| p.owner == id && &p.key == key)
            })
            .map(|(key, index)| (key, *index))
            .or_else(|| {
                scene.parts.iter().filter(|p| p.owner == id).find_map(|p| {
                    let (key, selected) = self.selected.get_key_value(&p.key)?;
                    Some((key, *selected.last()?))
                })
            })
    }

    pub fn values(&self, value: f32) -> Values {
        self.selected
            .iter()
            .filter(|(_, set)| !set.is_empty())
            .map(|(key, set)| (key.clone(), set.iter().map(|&i| (i, value)).collect()))
            .collect()
    }

    pub fn attribute(&self, scene: &Scene, mesh: &Mesh, id: NodeId) -> Attribute {
        let mut attribute = Attribute {
            domain: self.domain,
            ..Default::default()
        };
        attribute.write(scene, mesh, id, self.values(1.));
        attribute
    }
}

impl Attribute {
    pub fn write(&mut self, scene: &Scene, mesh: &Mesh, id: NodeId, mut changes: Values) {
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let key = &r.part.key;
            let Some(mut values) = changes.remove(key) else {
                continue;
            };
            if let Some(old) = self.parts.get(key) {
                for (i, value) in old.entries() {
                    values.entry(i).or_insert(value);
                }
            }
            values.retain(|_, v| *v > 0.);
            if values.is_empty() {
                self.parts.remove(key);
                continue;
            }
            let elements: Arc<[u32]> = values.keys().copied().collect();
            let fractional = values.values().any(|&v| v < 1.);
            let weights_of = |entries: &BTreeMap<u32, f32>| -> Arc<[f32]> {
                if fractional {
                    entries.values().copied().collect()
                } else {
                    Arc::default()
                }
            };
            let stored = weights_of(&values);
            let (vertices, weights) = if self.domain == Element::Vertex {
                (elements.clone(), stored.clone())
            } else {
                // A shared vertex takes the strongest incident edge or face once.
                let mut vertices = BTreeMap::<u32, f32>::new();
                for (&index, &value) in &values {
                    for v in r.vertices(mesh, self.domain, index as usize) {
                        let weight = vertices.entry((v - r.first) as u32).or_default();
                        *weight = weight.max(value);
                    }
                }
                (vertices.keys().copied().collect(), weights_of(&vertices))
            };
            self.parts.insert(
                key.clone(),
                SelectionPart {
                    elements,
                    vertices,
                    values: stored,
                    weights,
                    ..Default::default()
                },
            );
        }
        if let Some(pivot) = self.individual_pivot {
            self.group_islands(scene, mesh, id, pivot);
        }
    }

    // Keep offsets relative to the original transform pivot when editing a mask.
    pub fn group_islands(&mut self, scene: &Scene, mesh: &Mesh, id: NodeId, pivot: Vec3) {
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while i != parent[i] {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        self.individual_pivot = Some(pivot);
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let key = &r.part.key;
            let Some(part) = self.parts.get_mut(key) else {
                continue;
            };
            let mut parent: Vec<_> = (0..r.len(Element::Vertex)).collect();
            let selected = &part.elements;
            let mut connect = |indices: [usize; 4]| {
                let a = root(&mut parent, indices[0] - r.first);
                for i in &indices[1..] {
                    let b = root(&mut parent, *i - r.first);
                    parent[b] = a;
                }
            };
            if self.domain == Element::Vertex {
                for i in 0..r.len(Element::Edge) {
                    let edge = r.vertices(mesh, Element::Edge, i);
                    if edge[..2]
                        .iter()
                        .all(|&v| selected.binary_search(&((v - r.first) as u32)).is_ok())
                    {
                        connect(edge);
                    }
                }
            } else {
                for &element in selected.iter() {
                    connect(r.vertices(mesh, self.domain, element as usize));
                }
            }
            let mut groups = BTreeMap::<usize, Vec<u32>>::new();
            for &v in part.vertices.iter() {
                groups
                    .entry(root(&mut parent, v as usize))
                    .or_default()
                    .push(v);
            }
            let islands = groups
                .into_values()
                .map(|vertices| {
                    let sum = vertices
                        .iter()
                        .map(|&v| {
                            let position = mesh.vertices[r.first + v as usize].position;
                            r.part.model.transform_point3(position.into())
                        })
                        .sum::<Vec3>();
                    Island {
                        offset: sum / vertices.len() as f32 - pivot,
                        vertices: vertices.into(),
                    }
                })
                .collect();
            part.islands = islands;
        }
    }
}

impl Edit {
    pub fn switch(&mut self, to: Element, scene: &Scene, mesh: &Mesh, id: NodeId) {
        if self.domain == to {
            return;
        }
        let attribute = self.attribute(scene, mesh, id);
        self.domain = to;
        self.clear();
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            if let Some(part) = attribute.parts.get(&r.part.key) {
                let set = (0..r.len(to))
                    .filter(|&i| !r.hidden(mesh, to, i))
                    .filter(|&i| {
                        r.vertices(mesh, to, i).iter().all(|&index| {
                            part.vertices
                                .binary_search(&((index - r.first) as u32))
                                .is_ok()
                        })
                    })
                    .map(|i| i as u32)
                    .collect();
                self.selected.insert(r.part.key.clone(), set);
            }
        }
    }
}

#[derive(Default)]
pub struct MeshCache {
    shapes: Vec<Primitive>,
    base: Arc<Mesh>,
    layers: Vec<Vec<Deformation>>,
    marked: Vec<u32>,
    selected_vertices: Vec<u32>,
    domain: Element,
    mesh: Arc<Mesh>,
    preview: Option<Preview>,
    visible: Option<(Arc<Mesh>, Arc<Mesh>)>,
    pub count: usize,
    pub hidden_count: usize,
    pub hidden_vertices: usize,
}

struct Preview {
    source: Arc<Mesh>,
    overlays: bool,
    attribute: Attribute,
    keys: Vec<MeshKey>,
    mesh: Arc<Mesh>,
}

impl MeshCache {
    pub fn visible(&mut self, source: Arc<Mesh>) -> Arc<Mesh> {
        if source.hidden.vertices.is_empty() {
            self.visible = None;
            return source;
        }
        if let Some((original, visible)) = &self.visible
            && Arc::ptr_eq(original, &source)
        {
            return visible.clone();
        }
        let visible = Arc::new(source.visible_copy());
        self.visible = Some((source, visible.clone()));
        visible
    }

    // Keep the original topology for picking and evaluation. Only the rendered
    // mesh needs independent corners for adjacent faces with different values.
    pub fn preview(
        &mut self,
        scene: &Scene,
        source: Arc<Mesh>,
        attribute: &Attribute,
        overlays: bool,
    ) -> Arc<Mesh> {
        if let Some(last) = &self.preview
            && Arc::ptr_eq(&last.source, &source)
            && last.overlays == overlays
            && &last.attribute == attribute
            && scene.parts.iter().map(|p| &p.key).eq(&last.keys)
        {
            return last.mesh.clone();
        }
        let mut mesh = (*source).clone();
        if !overlays {
            mesh.highlights.clear();
        }
        for vertex in &mut mesh.vertices {
            vertex.weight = 0.;
        }
        if attribute.domain == Element::Edge {
            // A wider orange strip under a painted edge keeps selection visible.
            mesh.edge_weights.resize(mesh.highlights.len() / 2, -2.);
        }
        let mut selected_face = 0;
        for r in ranges(scene) {
            let Some(part) = attribute.parts.get(&r.part.key) else {
                continue;
            };
            for (index, weight) in part.entries() {
                let i = index as usize;
                if r.hidden(&source, attribute.domain, i) {
                    continue;
                }
                match attribute.domain {
                    Element::Vertex => mesh.vertices[r.first + i].weight = weight,
                    Element::Edge => {
                        let [a, b, _, _] = r.vertices(&source, Element::Edge, i);
                        mesh.highlights.extend([a as u32, b as u32]);
                        mesh.edge_weights.push(weight);
                    }
                    Element::Face => {
                        let start = 6 * (r.face + i);
                        let first = mesh.vertices.len() as u32;
                        for v in r.vertices(&source, Element::Face, i) {
                            let mut vertex = source.vertices[v];
                            vertex.weight = weight;
                            mesh.vertices.push(vertex);
                        }
                        let indices = [0, 1, 2, 0, 2, 3].map(|v| first + v);
                        mesh.indices[start..start + 6].copy_from_slice(&indices);
                    }
                }
            }
        }
        if attribute.domain == Element::Face && !mesh.highlights.is_empty() {
            // Both index lists follow the same part and face order.
            for (original, colored) in source
                .indices
                .as_chunks::<6>()
                .0
                .iter()
                .zip(mesh.indices.as_chunks::<6>().0)
            {
                if mesh.highlights[selected_face..selected_face + 6] == *original {
                    mesh.highlights[selected_face..selected_face + 6].copy_from_slice(colored);
                    selected_face += 6;
                    if selected_face == mesh.highlights.len() {
                        break;
                    }
                }
            }
        }
        let mesh = Arc::new(mesh);
        self.preview = Some(Preview {
            source,
            overlays,
            attribute: attribute.clone(),
            keys: scene.parts.iter().map(|part| part.key.clone()).collect(),
            mesh: mesh.clone(),
        });
        mesh
    }

    pub fn active_center(&self, scene: &Scene, id: NodeId, edit: &Edit) -> Option<Vec3> {
        let (key, index) = edit.active(scene, id)?;
        let r = ranges(scene).find(|r| r.part.owner == id && r.part.key == *key)?;
        let sum = r
            .vertices(&self.mesh, edit.domain, index as usize)
            .map(|v| Vec3::from(self.mesh.vertices[v].position))
            .into_iter()
            .sum::<Vec3>();
        Some(r.part.model.transform_point3(sum * 0.25))
    }

    // Edges and faces can share vertices. Count each vertex once in the pivot.
    pub fn selection_center(&self, scene: &Scene) -> Option<Vec3> {
        let count = self.selected_vertices.len();
        if count == 0 {
            return None;
        }
        let sum = self
            .selected_vertices
            .iter()
            .map(|&index| {
                let v = &self.mesh.vertices[index as usize];
                scene.parts[v.part as usize]
                    .model
                    .transform_point3(v.position.into())
            })
            .sum::<Vec3>();
        Some(sum / count as f32)
    }

    pub fn update(&mut self, scene: &Scene, editing: Option<(NodeId, &Edit)>) -> Arc<Mesh> {
        let rebuild = !scene
            .parts
            .iter()
            .map(|p| p.shape)
            .eq(self.shapes.iter().copied());
        if rebuild {
            self.shapes = scene.parts.iter().map(|p| p.shape).collect();
            self.base = Arc::new(Mesh::join(&self.shapes));
        }
        let mut marked = Vec::new();
        let mut domain = Element::Vertex;
        let mut hidden = Hidden::default();
        self.count = 0;
        if let Some((id, state)) = editing {
            domain = state.domain;
            hidden = Hidden::for_scene(scene, id, state);
            for r in ranges(scene).filter(|r| r.part.owner == id) {
                if let Some(set) = state.selected.get(&r.part.key) {
                    self.count += set.len();
                    for &i in set {
                        let [a, b, c, d] =
                            r.vertices(&self.base, domain, i as usize).map(|i| i as u32);
                        match domain {
                            Element::Vertex => marked.push(a),
                            Element::Edge => marked.extend([a, b]),
                            Element::Face => marked.extend([a, b, c, a, c, d]),
                        }
                    }
                }
            }
        }
        let selection_changed = marked != self.marked || domain != self.domain;
        if selection_changed {
            self.selected_vertices.clone_from(&marked);
            if domain != Element::Vertex {
                self.selected_vertices.sort_unstable();
                self.selected_vertices.dedup();
            }
            self.marked = marked;
            self.domain = domain;
        }
        if rebuild
            || selection_changed
            || hidden != self.mesh.hidden
            || !scene.parts.iter().map(|p| &p.deformations).eq(&self.layers)
        {
            self.layers = scene.parts.iter().map(|p| p.deformations.clone()).collect();
            self.mesh = self.base.clone();
            self.hidden_count = hidden.mask(domain).iter().filter(|&&b| b).count();
            self.hidden_vertices = hidden.vertices.iter().filter(|&&b| b).count();
            if !hidden.vertices.is_empty() {
                Arc::make_mut(&mut self.mesh).hidden = hidden;
            }
            if self.layers.iter().any(|ops| !ops.is_empty()) {
                let mesh = Arc::make_mut(&mut self.mesh);
                for r in ranges(scene) {
                    for op in &r.part.deformations {
                        for (i, &v) in op.vertices.iter().enumerate() {
                            let vertex = &mut mesh.vertices[r.first + v as usize];
                            let start = Vec3::from(vertex.position);
                            let end = op.matrix.transform_point3(start);
                            vertex.position = match op.weights.get(i) {
                                Some(&w) => start.lerp(end, w),
                                None => end,
                            }
                            .into();
                        }
                    }
                }
                mesh.recompute_normals(|part| !self.layers[part].is_empty());
            }
            if !self.marked.is_empty() {
                let mesh = Arc::make_mut(&mut self.mesh);
                if domain == Element::Vertex {
                    for &i in &self.marked {
                        mesh.vertices[i as usize].selected = 1;
                    }
                } else {
                    mesh.highlights.clone_from(&self.marked);
                }
            }
        }
        self.mesh.clone()
    }
}
