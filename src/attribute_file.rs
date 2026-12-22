//! Standalone attributes use join slots and topology. Embedded project
//! attributes also retain their source IDs and inactive mesh resolutions.
use crate::{
    geometry::Primitive,
    graph::{
        Attribute, AttributeSettings, AttributeType, Element, Graph, Island, Kind, LoadedAttribute,
        NodeId, Part, Scene, Value,
    },
    viewport::{FieldChanges, MeshCache, ranges},
};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::BufReader, path::Path, sync::Arc};

const FORMAT: &str = "uv3d.attribute";
const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
pub(crate) struct AttributeFile {
    format: String,
    version: u32,
    domain: Element,
    data_type: AttributeType,
    #[serde(default)]
    settings: AttributeSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    individual_pivot: Option<[f32; 3]>,
    parts: Vec<FilePart>,
}

#[derive(Serialize, Deserialize)]
struct FilePart {
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<NodeId>,
    slots: Vec<usize>,
    topology: Topology,
    values: Vec<(u32, Value)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    island_offsets: Vec<[f32; 3]>,
    // Proportional regions can touch or span disconnected components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    island_vertices: Vec<Arc<[u32]>>,
}

#[derive(PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Topology {
    Obj { mesh: Arc<crate::obj::ObjTopology> },
    Cube,
    Tube { segments: u32, sides: u32 },
}

impl From<&Primitive> for Topology {
    fn from(shape: &Primitive) -> Self {
        match shape {
            Primitive::Obj(Some(data)) => Self::Obj {
                mesh: data.topology.clone(),
            },
            Primitive::Obj(None) => unreachable!("Empty loaders have no mesh parts"),
            Primitive::Cube { .. } => Self::Cube,
            Primitive::Tube(t) => Self::Tube {
                segments: t.segments,
                sides: t.sides,
            },
        }
    }
}

impl From<Attribute> for AttributeFile {
    fn from(data: Attribute) -> Self {
        let parts = data
            .parts
            .into_iter()
            .map(|(key, part)| FilePart {
                source: Some(key.source),
                slots: key.slots,
                topology: if let Some(mesh) = key.obj {
                    Topology::Obj { mesh }
                } else {
                    match key.resolution {
                        (0, 0) => Topology::Cube,
                        (segments, sides) => Topology::Tube { segments, sides },
                    }
                },
                values: part.typed_entries().collect(),
                island_offsets: part.islands.iter().map(|g| g.offset.to_array()).collect(),
                island_vertices: part.islands.iter().map(|g| g.vertices.clone()).collect(),
            })
            .collect();
        Self {
            format: FORMAT.into(),
            version: VERSION,
            domain: data.domain,
            data_type: data.data_type,
            settings: data.settings.clone(),
            individual_pivot: data.individual_pivot.map(|p| p.to_array()),
            parts,
        }
    }
}

impl TryFrom<AttributeFile> for Attribute {
    type Error = String;

    fn try_from(file: AttributeFile) -> Result<Self, String> {
        // Only connectivity matters here. Old resolutions and disconnected
        // masks may have no corresponding mesh in the live graph.
        let mut scene = Scene::default();
        for saved in &file.parts {
            let source = saved.source.ok_or("Missing project attribute source.")?;
            let shape = match &saved.topology {
                Topology::Obj { mesh } => Primitive::Obj(Some(
                    crate::obj::ObjMesh::topology_only(mesh.clone()).into(),
                )),
                Topology::Cube => Primitive::CUBE,
                Topology::Tube { segments, sides } => {
                    Primitive::from_resolution((*segments, *sides))?
                }
            };
            scene.parts.push(Part::new(
                0,
                source,
                saved.slots.clone(),
                shape,
                Default::default(),
            ));
        }
        file.rebuild(&scene, 0)
    }
}

impl AttributeFile {
    fn capture(data: &Attribute, scene: &Scene) -> Result<Self, String> {
        if scene.parts.is_empty() {
            return Err("Connect a mesh to the source attribute.".into());
        }
        let mut parts = Vec::new();
        for part in &scene.parts {
            let mut file_part = FilePart {
                source: None,
                slots: part.key.slots.clone(),
                topology: (&part.shape).into(),
                values: Vec::new(),
                island_offsets: Vec::new(),
                island_vertices: Vec::new(),
            };
            if let Some(values) = data.parts.get(&part.key) {
                file_part.values.extend(values.typed_entries());
                file_part
                    .island_offsets
                    .extend(values.islands.iter().map(|g| g.offset.to_array()));
                file_part
                    .island_vertices
                    .extend(values.islands.iter().map(|g| g.vertices.clone()));
            }
            parts.push(file_part);
        }
        if !data.parts.is_empty() && parts.iter().all(|p| p.values.is_empty()) {
            return Err(
                "The attribute has no values on this mesh. Check its input and resolution.".into(),
            );
        }
        Ok(Self {
            format: FORMAT.into(),
            version: VERSION,
            domain: data.domain,
            data_type: data.data_type,
            settings: data.settings.clone(),
            individual_pivot: data.individual_pivot.map(|p| p.to_array()),
            parts,
        })
    }

    fn rebuild(self, scene: &Scene, id: NodeId) -> Result<Attribute, String> {
        if self.format != FORMAT
            || !(1..=VERSION).contains(&self.version)
            || (self.version == 1
                && (!matches!(
                    self.data_type,
                    AttributeType::Boolean | AttributeType::Float
                ) || self.settings != AttributeSettings::default()))
        {
            return Err("Unsupported attribute file format or version.".into());
        }
        if self.parts.len() != scene.parts.len() {
            return Err("Mesh part count differs from the saved attribute.".into());
        }
        let mut data = Attribute {
            domain: self.domain,
            data_type: self.data_type,
            settings: self.settings,
            individual_pivot: self.individual_pivot.map(Into::into),
            ..Default::default()
        };
        if !data.valid_settings() || !data.valid_value(&data.settings.default_value) {
            return Err("Invalid attribute settings or default value.".into());
        }
        let mut changes = FieldChanges::new();
        for (r, saved) in ranges(scene).zip(&self.parts) {
            if saved.slots != r.part.key.slots || saved.topology != (&r.part.shape).into() {
                return Err(
                    "Mesh topology differs. Check the primitive, resolution and Join Mesh inputs."
                        .into(),
                );
            }
            let std::collections::btree_map::Entry::Vacant(slot) =
                changes.entry(r.part.key.clone())
            else {
                return Err("Duplicate mesh part in attribute.".into());
            };
            let values = slot.insert(Default::default());
            for (index, value) in &saved.values {
                let index = *index;
                if index as usize >= r.len(self.domain) {
                    return Err(format!(
                        "{} index {index} is outside the input mesh.",
                        self.domain.name()
                    ));
                }
                if !data.valid_value(value) {
                    return Err(format!("Invalid attribute value at index {index}."));
                }
                if values.insert(index, value.clone()).is_some() {
                    return Err(format!("Duplicate element index {index}."));
                }
            }
        }
        if data.individual_pivot.is_some_and(|p| !p.is_finite()) {
            return Err("Invalid individual pivot.".into());
        }
        // Recreate vertex membership, weights and connected groups using the
        // same code as Edit and Paint. Never trust derived indices from disk.
        let mesh = if self.domain == Element::Vertex && self.individual_pivot.is_none() {
            Arc::default()
        } else {
            MeshCache::default().update(scene, None)
        };
        data.write_values(scene, &mesh, id, changes);
        for (part, saved) in scene.parts.iter().zip(self.parts) {
            if !saved.island_vertices.is_empty() {
                let part = data
                    .parts
                    .get_mut(&part.key)
                    .ok_or("Missing individual origin vertices.")?;
                let mut vertices = Vec::with_capacity(part.vertices.len());
                for group in &saved.island_vertices {
                    if group.is_empty() || group.windows(2).any(|p| p[0] >= p[1]) {
                        return Err("Invalid individual origin group.".into());
                    }
                    vertices.extend_from_slice(group);
                }
                vertices.sort_unstable();
                if data.individual_pivot.is_none() || vertices.as_slice() != part.vertices.as_ref()
                {
                    return Err("Individual origins must partition the affected vertices.".into());
                }
                part.islands = saved
                    .island_vertices
                    .into_iter()
                    .map(|vertices| Island {
                        vertices,
                        offset: Default::default(),
                    })
                    .collect();
            }
            let groups = data
                .parts
                .get_mut(&part.key)
                .map(|p| Arc::make_mut(&mut p.islands))
                .unwrap_or_default();
            if groups.len() != saved.island_offsets.len() {
                return Err("Individual origins do not match the saved elements.".into());
            }
            for (group, offset) in groups.iter_mut().zip(saved.island_offsets) {
                group.offset = offset.into();
                if !group.offset.is_finite() {
                    return Err("Invalid individual origin.".into());
                }
            }
        }
        Ok(data)
    }
}

impl Attribute {
    fn valid_value(&self, value: &Value) -> bool {
        if !value.finite() || !value.matches(self.data_type) {
            return false;
        }
        let s = &self.settings;
        let in_range = |n: f64| {
            !s.clamp
                || !self.data_type.ranged()
                || ((s.min as f32)..=(s.max as f32)).contains(&(n as f32))
        };
        match value {
            Value::Number(n) => {
                in_range(*n)
                    && match self.data_type {
                        AttributeType::Boolean => *n == 0. || *n == 1.,
                        AttributeType::Integer => {
                            *n == (*n as i32) as f64 && (!s.clamp || (s.min..=s.max).contains(n))
                        }
                        _ => true,
                    }
            }
            Value::Channels(c) if self.data_type == AttributeType::Quaternion => {
                glam::Quat::from_slice(c).is_normalized()
            }
            Value::Channels(c) => c.iter().all(|v| in_range((*v).into())),
            Value::Text(_) => true,
        }
    }

    // Repack on type and range changes, including parts at inactive resolutions.
    // Reconstruct connectivity from the saved mesh key, just as on project load.
    pub fn configure(&mut self, ty: AttributeType, settings: AttributeSettings) {
        let mut next = Self {
            data_type: ty,
            settings,
            domain: self.domain,
            individual_pivot: self.individual_pivot,
            ..Default::default()
        };
        if !next.valid_settings() {
            return;
        }
        next.settings.default_value = next.sanitize(next.settings.default_value.clone());
        if self.data_type == ty
            && self.settings.default_value == next.settings.default_value
            && (!next.settings.clamp
                || (self.settings.clamp
                    && next.settings.min <= self.settings.min
                    && next.settings.max >= self.settings.max))
        {
            self.settings = next.settings;
            return;
        }
        if self.parts.is_empty() {
            *self = next;
            return;
        }
        let mut stored = AttributeFile::from(self.clone());
        stored.settings = next.settings.clone();
        stored.data_type = ty;
        let mut membership_changed = false;
        for part in &mut stored.parts {
            let count = part.values.len();
            part.values.retain_mut(|(_, v)| {
                *v = next.sanitize(v.convert(ty));
                *v != next.settings.default_value
            });
            membership_changed |= part.values.len() != count;
        }
        // Removing the last element of an island can invalidate saved offsets.
        if membership_changed && stored.individual_pivot.is_some() {
            stored.individual_pivot = None;
            for part in &mut stored.parts {
                part.island_offsets.clear();
                part.island_vertices.clear();
            }
        }
        if let Ok(updated) = Self::try_from(stored) {
            *self = updated;
        }
    }
}

impl Graph {
    pub fn save_source(
        &self,
        id: NodeId,
    ) -> Result<(NodeId, std::borrow::Cow<'_, Attribute>), String> {
        let node = self
            .get(id)
            .filter(|n| matches!(n.kind, Kind::SaveAttribute(_)))
            .ok_or("Select a Save Attribute node.")?;
        let source = node.inputs[0].ok_or("Connect a matching attribute to the orange input.")?;
        let data = self.evaluated_attribute(source)?;
        if let Kind::SaveAttribute(save) = &node.kind
            && Some(data.domain) != save.domain
        {
            return Err("The input attribute has a different domain.".into());
        }
        Ok((source, data))
    }

    pub fn save_attribute(&mut self, id: NodeId, path: &Path) -> Result<usize, String> {
        let (source, data) = self.save_source(id)?;
        let snapshot = AttributeFile::capture(&data, &self.attribute_preview(source))?;
        let count = snapshot.parts.iter().map(|p| p.values.len()).sum();
        crate::files::write_file(path, |w| serde_json::to_writer_pretty(w, &snapshot))?;
        if let Kind::SaveAttribute(save) = &mut self.get_mut(id).unwrap().kind {
            save.file = Some(path.to_owned());
        }
        Ok(count)
    }

    pub fn load_attribute(&mut self, id: NodeId, path: &Path) -> Result<usize, String> {
        if !self
            .get(id)
            .is_some_and(|n| matches!(n.kind, Kind::LoadAttribute(_)))
        {
            return Err("Select a Load Attribute node.".into());
        }
        let scene = self.attribute_preview(id);
        if scene.parts.is_empty() {
            return Err("Connect a mesh to the green input.".into());
        }
        let file = File::open(path).map_err(|e| e.to_string())?;
        let snapshot: AttributeFile = serde_json::from_reader(BufReader::new(file))
            .map_err(|e| format!("Invalid attribute JSON. {e}"))?;
        if self.attribute_domain(id) != Some(snapshot.domain) {
            return Err(format!(
                "This file contains a {} Attribute. Choose the matching Load node.",
                snapshot.domain.name()
            ));
        }
        let data = snapshot.rebuild(&scene, id)?;
        let count = data.count();
        if let Kind::LoadAttribute(load) = &mut self.get_mut(id).unwrap().kind {
            load.file = Some(LoadedAttribute {
                path: path.to_owned(),
                data,
            });
        }
        Ok(count)
    }
}
