use crate::{
    geometry::{Hidden, Mesh, Primitive},
    graph::{
        Attribute, AttributeType, Deformation, Element, Island, MeshKey, NodeId, Part, Scene,
        SelectionPart, Value, Visualization,
    },
};
use glam::{Mat4, Vec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub type Selection = BTreeMap<MeshKey, BTreeSet<u32>>;
pub type Values = BTreeMap<MeshKey, BTreeMap<u32, f32>>;
pub type FieldChanges = BTreeMap<MeshKey, BTreeMap<u32, Value>>;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Edit {
    pub domain: Element,
    pub painting: bool,
    #[serde(default)]
    pub sculpting: bool,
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
        element_count(&self.part.shape, domain) as usize
    }

    pub fn hidden(&self, mesh: &Mesh, domain: Element, index: usize) -> bool {
        let offset = match domain {
            Element::Vertex => self.first,
            Element::Edge => self.edge,
            Element::Face => self.face,
        };
        mesh.hidden.get(domain, offset + index)
    }

    pub fn edge_vertices(&self, mesh: &Mesh, i: usize) -> [usize; 2] {
        mesh.edges.as_chunks::<2>().0[self.edge + i].map(|v| v as usize)
    }

    pub fn vertices(
        &self,
        mesh: &Mesh,
        domain: Element,
        index: usize,
    ) -> crate::obj::Polygon<usize> {
        match domain {
            Element::Vertex => smallvec::smallvec![self.first + index],
            Element::Edge => smallvec::SmallVec::from_slice(&self.edge_vertices(mesh, index)),
            Element::Face => mesh
                .faces
                .get(self.face + index)
                .iter()
                .map(|&v| v as usize)
                .collect(),
        }
    }
}

fn element_count(shape: &Primitive, domain: Element) -> u32 {
    let (vertices, triangles) = shape.counts();
    match (domain, shape) {
        (Element::Vertex, _) => vertices,
        (Element::Face, Primitive::Obj(Some(data))) => data.topology.faces.len() as u32,
        (Element::Face, _) => triangles / 2,
        (Element::Edge, Primitive::Obj(Some(data))) => data.topology.edges.len() as u32,
        (Element::Edge, Primitive::Cube { .. }) => 12,
        (Element::Edge, _) => vertices * 2,
    }
}

impl Edit {
    pub fn validate(&self) -> Result<(), &'static str> {
        for (key, hidden) in &self.hidden {
            let shape = key.shape()?;
            for domain in [Element::Vertex, Element::Edge, Element::Face] {
                if hidden.mask(domain).len() != element_count(&shape, domain) as usize {
                    return Err("Invalid hidden element mask.");
                }
            }
            if !hidden.valid_connections(shape) {
                return Err("Visible geometry depends on hidden elements.");
            }
        }
        for (key, selected) in &self.selected {
            let count = element_count(&key.shape()?, self.domain);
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

impl SelectionPart {
    // All producers know the element order already. Pack sorted weights once,
    // keeping the Boolean representation when every stored weight is one.
    pub(crate) fn from_sorted(
        range: Range<'_>,
        mesh: &Mesh,
        domain: Element,
        entries: impl Iterator<Item = (u32, f32)>,
    ) -> Option<Self> {
        Self::pack(range, mesh, domain, entries.filter(|p| p.1 > 0.))
    }

    pub(crate) fn from_field(
        range: Range<'_>,
        mesh: &Mesh,
        field: &Attribute,
        entries: impl Iterator<Item = (u32, Value)>,
    ) -> Option<Self> {
        let mut payload = Vec::new();
        let entries = entries.filter_map(|(i, value)| {
            let v = field.sanitize(value);
            if v == field.settings.default_value {
                return None;
            }
            let weight = if field.data_type.scalar() {
                v.scalar()
            } else {
                1.
            };
            if !matches!(
                field.data_type,
                AttributeType::Boolean | AttributeType::Float
            ) {
                payload.push(v);
            }
            Some((i, weight))
        });
        let mut result = Self::pack(range, mesh, field.domain, entries)?;
        result.payload = crate::graph::Payload::pack(field.data_type, payload);
        Some(result)
    }

    fn pack(
        range: Range<'_>,
        mesh: &Mesh,
        domain: Element,
        entries: impl Iterator<Item = (u32, f32)>,
    ) -> Option<Self> {
        let mut elements = Vec::new();
        let mut values = Vec::new();
        for (index, weight) in entries {
            if weight != 1. || !values.is_empty() {
                if values.is_empty() {
                    values.resize(elements.len(), 1.);
                }
                values.push(weight);
            }
            elements.push(index);
        }
        if elements.is_empty() {
            return None;
        }
        let elements: Arc<[u32]> = elements.into();
        let values: Arc<[f32]> = values.into();
        let (vertices, weights) = if domain == Element::Vertex {
            (elements.clone(), values.clone())
        } else {
            // A shared vertex gets the strongest incident weight, once.
            let mut dense = vec![0.0f32; range.len(Element::Vertex)];
            for (i, &element) in elements.iter().enumerate() {
                let weight = values.get(i).copied().unwrap_or(1.);
                for vertex in range.vertices(mesh, domain, element as usize) {
                    let v = &mut dense[vertex - range.first];
                    *v = v.max(weight);
                }
            }
            let mut indices = Vec::new();
            let mut weights = Vec::new();
            for (i, v) in dense.into_iter().enumerate() {
                if v > 0. {
                    indices.push(i as u32);
                    if !values.is_empty() {
                        weights.push(v);
                    }
                }
            }
            (indices.into(), weights.into())
        };
        Some(Self {
            elements,
            vertices,
            values,
            weights,
            ..Default::default()
        })
    }
}

impl Attribute {
    // Two opposite edges cover a quad's vertices but don't select its entire
    // boundary. Check the original selection domain before capturing faces.
    pub(super) fn complete_faces(&self, scene: &Scene, mesh: &Mesh, id: NodeId) -> Self {
        let mut result = Self {
            domain: Element::Face,
            ..Default::default()
        };
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let Some(part) = self.parts.get(&r.part.key) else {
                continue;
            };
            let edges =
                (self.domain == Element::Edge).then(|| super::topology::face_edges(r, mesh));
            let selected = |i| part.elements.binary_search(&i).is_ok();
            let faces = (0..r.len(Element::Face))
                .filter(|&i| !r.hidden(mesh, Element::Face, i))
                .filter(|&i| match &edges {
                    Some(edges) => edges[i].iter().all(|&e| selected(e as u32)),
                    None => mesh
                        .faces
                        .get(r.face + i)
                        .iter()
                        .all(|&v| selected(v - r.first as u32)),
                })
                .map(|i| (i as u32, 1.));
            if let Some(data) = SelectionPart::from_sorted(r, mesh, Element::Face, faces) {
                result.parts.insert(r.part.key.clone(), data);
            }
        }
        result
    }

    pub fn write(&mut self, scene: &Scene, mesh: &Mesh, id: NodeId, changes: Values) {
        self.write_values(
            scene,
            mesh,
            id,
            changes
                .into_iter()
                .map(|(key, values)| {
                    (
                        key,
                        values.into_iter().map(|(i, w)| (i, w.into())).collect(),
                    )
                })
                .collect(),
        );
    }

    pub fn write_values(
        &mut self,
        scene: &Scene,
        mesh: &Mesh,
        id: NodeId,
        mut changes: FieldChanges,
    ) {
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let key = &r.part.key;
            let Some(values) = changes.remove(key) else {
                continue;
            };
            // Merge a brush dab with the prior sorted mask in one pass. A
            // default in the new stream explicitly erases the old value.
            let old = self.parts.get(key);
            let mut before = old
                .into_iter()
                .flat_map(SelectionPart::typed_entries)
                .peekable();
            let mut after = values.into_iter().peekable();
            let merged = std::iter::from_fn(move || match (before.peek(), after.peek()) {
                (Some((a, _)), Some((b, _))) if a == b => {
                    before.next();
                    after.next()
                }
                (Some((a, _)), Some((b, _))) if a < b => before.next(),
                (_, Some(_)) => after.next(),
                _ => before.next(),
            });
            match SelectionPart::from_field(r, mesh, self, merged) {
                Some(part) => {
                    self.parts.insert(key.clone(), part);
                }
                None => {
                    self.parts.remove(key);
                }
            }
        }
        if let Some(pivot) = self.individual_pivot {
            self.group_islands(scene, mesh, id, pivot);
        }
    }

    // Only the mask consumer sees a normalized projection. Keep raw values,
    // including explicit zero overrides of a nonzero default, on the source.
    pub fn needs_projection(&self) -> bool {
        self.settings.default_value != Value::Number(0.)
            || !self.data_type.scalar()
            || self.data_type == AttributeType::Integer
            || !self.settings.clamp
            || self.settings.min < 0.
            || self.settings.max > 1.
    }

    pub(crate) fn projected(&self, scene: &Scene, owner: NodeId) -> Self {
        let mut mask = Self {
            domain: self.domain,
            data_type: AttributeType::Float,
            ..Default::default()
        };
        let mesh = if self.domain != Element::Vertex || self.individual_pivot.is_some() {
            MeshCache::default().update(scene, None)
        } else {
            Arc::default()
        };
        for r in ranges(scene) {
            let mut dense =
                vec![self.settings.default_value.scalar().clamp(0., 1.); r.len(self.domain)];
            if let Some(part) = self.parts.get(&r.part.key) {
                for (i, w) in part.entries() {
                    dense[i as usize] = w.clamp(0., 1.);
                }
            }
            if let Some(values) = SelectionPart::from_sorted(
                r,
                &mesh,
                self.domain,
                dense.into_iter().enumerate().map(|(i, v)| (i as u32, v)),
            ) {
                mask.parts.insert(r.part.key.clone(), values);
            }
        }
        if let Some(pivot) = self.individual_pivot {
            mask.group_islands(scene, &mesh, owner, pivot);
        }
        mask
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
            let mut connect = |indices: &[usize]| {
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
                        connect(&edge);
                    }
                }
            } else {
                for &element in selected.iter() {
                    connect(&r.vertices(mesh, self.domain, element as usize));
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
    pub(crate) nodes: crate::material::native::Cache,
    textured: Option<(std::sync::Weak<Mesh>, Arc<Mesh>)>,
    pub(super) surface: Option<Arc<super::pick::SurfaceLinks>>,
    shapes: Vec<Primitive>,
    material_ranges: Vec<Arc<[crate::graph::MaterialRange]>>,
    base: Arc<Mesh>,
    layers: Vec<Vec<Deformation>>,
    colors: Vec<crate::graph::PaintField<[u8; 4]>>,
    marked: Vec<u32>,
    editing: Option<EditDisplay>,
    selection_center: Option<Vec3>,
    domain: Element,
    mesh: Arc<Mesh>,
    preview: Option<Preview>,
    visible: Option<(Arc<Mesh>, Arc<Mesh>)>,
    pub count: usize,
    pub hidden_count: usize,
    pub hidden_vertices: usize,
}

struct EditDisplay {
    id: NodeId,
    state: std::sync::Weak<Edit>,
    parts: Vec<(NodeId, MeshKey, Mat4)>,
}

struct Preview {
    source: Arc<Mesh>,
    overlays: bool,
    attribute: Attribute,
    keys: Vec<MeshKey>,
    mesh: Arc<Mesh>,
}

impl MeshCache {
    pub(crate) fn retained_bytes(&self) -> u64 {
        let mut meshes = vec![&self.base, &self.mesh];
        if let Some((_, m)) = &self.textured {
            meshes.push(m);
        }
        if let Some((_, m)) = &self.visible {
            meshes.push(m);
        }
        if let Some(preview) = &self.preview {
            meshes.push(&preview.mesh);
        }
        meshes.sort_unstable_by_key(|arc| Arc::as_ptr(arc));
        meshes.dedup_by(|a, b| Arc::ptr_eq(a, b));
        meshes.into_iter().map(|m| m.buffer_bytes()).sum()
    }
    // Keep the original geometric vertex numbers for selection, handles,
    // wires and picking. Only the triangle draw needs duplicates at seams.
    pub(crate) fn textured(
        &mut self,
        scene: &Scene,
        source: &Arc<Mesh>,
    ) -> Result<Arc<Mesh>, &'static str> {
        if let Some((previous, mesh)) = &self.textured
            && previous.as_ptr() == Arc::as_ptr(source)
        {
            return Ok(mesh.clone());
        }
        self.textured = None;
        if !scene
            .parts
            .iter()
            .any(|part| matches!(&part.shape, Primitive::Obj(Some(o)) if !o.uv_faces.is_empty()))
        {
            return Err("Texture needs UVs · Add UV or UV Unwrap");
        }
        let mut mesh = (**source).clone();
        let missing = [-1., -1.];
        for vertex in &mut mesh.vertices {
            vertex.set_uv(missing);
        }
        let indices = Arc::make_mut(&mut mesh.indices);
        let mut first = vec![None; mesh.vertices.len()];
        let mut seams = ahash::HashMap::default();
        let mut mapped = false;
        for part in ranges(scene) {
            let Primitive::Obj(Some(obj)) = &part.part.shape else {
                continue;
            };
            for (i, face) in obj.uv_faces.iter().enumerate() {
                let f = part.face + i;
                let polygon = mesh.faces.get(f);
                if source.hidden.get(Element::Face, f) {
                    continue;
                }
                let complete = face.iter().all(Option::is_some);
                mapped |= complete;
                for v in &mut indices[mesh.faces.indices(f)] {
                    let index = *v as usize;
                    let t = if complete {
                        let j = polygon
                            .iter()
                            .position(|u| u == v)
                            .ok_or("Texture topology changed")?;
                        face[j]
                    } else {
                        None
                    };
                    let coord = t.map_or(missing, |i| obj.uv[i as usize]);
                    match first[index] {
                        None => {
                            first[index] = Some(t);
                            mesh.vertices[index].set_uv(coord);
                        }
                        Some(previous) if previous != t => {
                            let key = (*v, t);
                            if let Some(&duplicate) = seams.get(&key) {
                                *v = duplicate;
                            } else {
                                if mesh.vertices.len() >= crate::renderer::corner_capacity() {
                                    return Err("Texture seams exceed the GPU vertex limit");
                                }
                                let mut vertex = mesh.vertices[index];
                                vertex.set_uv(coord);
                                *v = mesh.vertices.len() as u32;
                                seams.insert(key, *v);
                                mesh.vertices.push(vertex);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if !mapped {
            return Err("Texture needs complete UV faces");
        }
        let textured = Arc::new(mesh);
        self.textured = Some((Arc::downgrade(source), textured.clone()));
        Ok(textured)
    }

    pub(super) fn base(&self) -> &Mesh {
        &self.base
    }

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
        let default = attribute.display_sample(&attribute.settings.default_value);
        let direct_weights = attribute.domain == Element::Vertex
            && attribute.legacy_weights()
            && attribute.visualization() == Visualization::Weight;
        for vertex in &mut mesh.vertices {
            (vertex.weight, vertex.preview) = default;
        }
        if attribute.domain == Element::Edge {
            // A wider orange strip under a painted edge keeps selection visible.
            mesh.edge_weights.resize(mesh.highlights.len() / 2, -2.);
            mesh.edge_colors.resize(mesh.highlights.len() / 2, [0; 4]);
        }
        let mut face_indices = (attribute.domain == Element::Face && !attribute.parts.is_empty())
            .then(|| Arc::make_mut(&mut mesh.indices));
        for r in ranges(scene) {
            let part = attribute.parts.get(&r.part.key);
            if attribute.domain == Element::Edge && default != (0., [0; 4]) {
                for i in 0..r.len(Element::Edge) {
                    if r.hidden(&source, Element::Edge, i)
                        || part.is_some_and(|p| p.elements.binary_search(&(i as u32)).is_ok())
                    {
                        continue;
                    }
                    let [a, b] = r.edge_vertices(&source, i);
                    mesh.highlights.extend([a as u32, b as u32]);
                    mesh.edge_weights.push(default.0);
                    mesh.edge_colors.push(default.1);
                }
            }
            let Some(part) = part else { continue };
            // Normalized scalar fields are already in the shader's format.
            if direct_weights {
                for (i, weight) in part.entries() {
                    let vertex = r.first + i as usize;
                    if !source.hidden.get(Element::Vertex, vertex) {
                        mesh.vertices[vertex].weight = weight;
                    }
                }
                continue;
            }
            for (index, value) in part.typed_entries() {
                let (weight, tint) = attribute.display_sample(&value);
                let i = index as usize;
                if r.hidden(&source, attribute.domain, i) {
                    continue;
                }
                match attribute.domain {
                    Element::Vertex => {
                        let v = &mut mesh.vertices[r.first + i];
                        (v.weight, v.preview) = (weight, tint);
                    }
                    Element::Edge => {
                        let [a, b] = r.edge_vertices(&source, i);
                        mesh.highlights.extend([a as u32, b as u32]);
                        mesh.edge_weights.push(weight);
                        mesh.edge_colors.push(tint);
                    }
                    Element::Face => {
                        let face = r.face + i;
                        let first = mesh.vertices.len() as u32;
                        let corners = source.faces.get(face);
                        for &v in corners {
                            let mut vertex = source.vertices[v as usize];
                            (vertex.weight, vertex.preview) = (weight, tint);
                            mesh.vertices.push(vertex);
                        }
                        let layout = Arc::make_mut(&mut mesh.faces);
                        let range = layout.range(face);
                        for (j, v) in layout.corners[range].iter_mut().enumerate() {
                            *v = first + j as u32;
                        }
                        let dst = &mut face_indices.as_mut().unwrap()[layout.indices(face)];
                        if corners.len() <= 4 {
                            for v in dst.iter_mut() {
                                *v = first
                                    + corners.iter().position(|&old| old == *v).unwrap() as u32;
                            }
                        } else {
                            let mapping: ahash::HashMap<_, _> = corners
                                .iter()
                                .copied()
                                .enumerate()
                                .map(|(i, v)| (v, first + i as u32))
                                .collect();
                            for v in dst {
                                *v = mapping[v];
                            }
                        }
                    }
                }
            }
        }
        if attribute.domain == Element::Face
            && self.domain == Element::Face
            && !mesh.highlights.is_empty()
        {
            mesh.highlights.clear();
            for &i in &self.marked {
                mesh.highlights
                    .extend_from_slice(&mesh.indices[mesh.faces.indices(i as usize)]);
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
        let center = self
            .mesh
            .center(r.vertices(&self.mesh, edit.domain, index as usize));
        Some(r.part.model.transform_point3(center))
    }

    pub fn selection_center(&self) -> Option<Vec3> {
        self.selection_center
    }

    pub(super) fn surface_links(&mut self) -> Arc<super::pick::SurfaceLinks> {
        self.surface
            .get_or_insert_with(|| Arc::new(super::pick::SurfaceLinks::new(&self.base)))
            .clone()
    }

    pub(super) fn surface_brush(&mut self) -> super::pick::SurfaceBrush {
        self.surface_links().brush()
    }

    pub fn update(&mut self, scene: &Scene, editing: Option<(NodeId, &Arc<Edit>)>) -> Arc<Mesh> {
        let rebuild = !scene.parts.iter().map(|p| &p.shape).eq(self.shapes.iter())
            || !scene
                .parts
                .iter()
                .map(|p| &p.material_ranges)
                .eq(&self.material_ranges);
        let deformed = !scene.parts.iter().map(|p| &p.deformations).eq(&self.layers)
            || !scene.parts.iter().map(|p| &p.paint).eq(&self.colors);
        if !rebuild
            && !deformed
            && let Some((id, state)) = editing
            && let Some(last) = &self.editing
            && last.id == id
            && last.state.as_ptr() == Arc::as_ptr(state)
            && last.parts.len() == scene.parts.len()
            && last
                .parts
                .iter()
                .zip(&scene.parts)
                .all(|((owner, key, model), p)| {
                    *owner == p.owner && *key == p.key && *model == p.model
                })
        {
            return self.mesh.clone();
        }
        self.editing = editing.map(|(id, state)| EditDisplay {
            id,
            state: Arc::downgrade(state),
            parts: scene
                .parts
                .iter()
                .map(|p| (p.owner, p.key.clone(), p.model))
                .collect(),
        });
        if rebuild {
            self.surface = None;
            self.textured = None;
            self.preview = None;
            self.visible = None;
            let shapes: Vec<_> = scene.parts.iter().map(|p| p.shape.clone()).collect();
            let mut base = match (&self.shapes[..], &scene.parts[..]) {
                ([Primitive::Obj(Some(previous))], [part])
                    if let Primitive::Obj(Some(next)) = &part.shape
                        && Arc::ptr_eq(&previous.topology, &next.topology)
                        && next.positions.len() == self.base.vertices.len()
                        && self.material_ranges[0] == part.material_ranges =>
                {
                    let mut mesh = (*self.base).clone();
                    mesh.update_positions(&next.positions);
                    mesh
                }
                _ => Mesh::join(&shapes),
            };
            self.shapes = shapes;
            self.material_ranges = scene
                .parts
                .iter()
                .map(|p| p.material_ranges.clone())
                .collect();
            // Extra uniforms follow all base part uniforms in renderer::paint.
            let mut slot = scene.parts.len() as u32;
            for r in ranges(scene) {
                let mut end = r.len(Element::Vertex);
                let spans = &r.part.material_ranges;
                for (i, span) in spans.iter().enumerate().rev() {
                    let start = (span.start as usize).min(end);
                    for v in &mut base.vertices[r.first + start..r.first + end] {
                        v.material_part = slot + i as u32;
                    }
                    end = start;
                }
                slot += spans.len() as u32;
            }
            self.base = Arc::new(base);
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
                        match domain {
                            Element::Vertex => marked.push(r.first as u32 + i),
                            Element::Edge => marked
                                .extend(r.edge_vertices(&self.base, i as usize).map(|v| v as u32)),
                            Element::Face => marked.push(r.face as u32 + i),
                        }
                    }
                }
            }
        }
        let selection_changed = marked != self.marked || domain != self.domain;
        if selection_changed {
            self.marked = marked;
            self.domain = domain;
        }
        if rebuild || selection_changed || hidden != self.mesh.hidden || deformed {
            self.layers = scene.parts.iter().map(|p| p.deformations.clone()).collect();
            self.colors = scene.parts.iter().map(|p| p.paint.clone()).collect();
            self.mesh = self.base.clone();
            for r in ranges(scene).filter(|r| !r.part.paint.empty()) {
                let mesh = Arc::make_mut(&mut self.mesh);
                for i in 0..r.len(Element::Vertex) {
                    mesh.vertices[r.first + i].preview = r.part.paint.get(i as u32);
                }
            }
            self.hidden_count = hidden.mask(domain).iter().filter(|&&b| b).count();
            self.hidden_vertices = hidden.vertices.iter().filter(|&&b| b).count();
            if !hidden.vertices.is_empty() {
                Arc::make_mut(&mut self.mesh).hidden = hidden;
            }
            if self.layers.iter().any(|ops| !ops.is_empty()) {
                let mesh = Arc::make_mut(&mut self.mesh);
                for r in ranges(scene) {
                    for op in &r.part.deformations {
                        op.apply(&mut mesh.vertices[r.first..], |v| &mut v.position);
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
                    if domain == Element::Face {
                        for &i in &self.marked {
                            mesh.highlights
                                .extend_from_slice(&mesh.indices[mesh.faces.indices(i as usize)]);
                        }
                    } else {
                        mesh.highlights.clone_from(&self.marked);
                    }
                }
            }
        }
        self.selection_center = if self.marked.is_empty() {
            None
        } else {
            // Each vertex contributes once, even if multiple selected faces
            // share it. Avoid sorting six indices per face.
            let mut seen = if domain == Element::Vertex {
                Vec::new()
            } else {
                vec![false; self.mesh.vertices.len()]
            };
            let mut count = 0usize;
            let mut sum = glam::DVec3::ZERO;
            let indices = self.marked.iter().flat_map(|index| {
                if domain == Element::Face {
                    self.mesh.faces.get(*index as usize)
                } else {
                    std::slice::from_ref(index)
                }
            });
            for &index in indices {
                let index = index as usize;
                if !seen.is_empty() && std::mem::replace(&mut seen[index], true) {
                    continue;
                }
                let v = &self.mesh.vertices[index];
                sum += scene.parts[v.part as usize]
                    .model
                    .transform_point3(v.position.into())
                    .as_dvec3();
                count += 1;
            }
            Some((sum / count as f64).as_vec3())
        };
        self.mesh.clone()
    }
}
