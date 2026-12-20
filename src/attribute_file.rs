//! Standalone attributes use join slots and topology. Embedded project
//! attributes also retain their source IDs and inactive mesh resolutions.
use crate::{
    geometry::Primitive,
    graph::{Attribute, AttributeType, Element, Graph, Kind, LoadedAttribute, NodeId, Part, Scene},
    viewport::{MeshCache, Values, ranges},
};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::BufReader, path::Path, sync::Arc};

const FORMAT: &str = "uv3d.attribute";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
pub(crate) struct AttributeFile {
    format: String,
    version: u32,
    domain: Element,
    data_type: AttributeType,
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
    values: Vec<(u32, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    island_offsets: Vec<[f32; 3]>,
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
                values: part.entries().collect(),
                island_offsets: part.islands.iter().map(|g| g.offset.to_array()).collect(),
            })
            .collect();
        Self {
            format: FORMAT.into(),
            version: VERSION,
            domain: data.domain,
            data_type: data.data_type,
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
            };
            if let Some(values) = data.parts.get(&part.key) {
                file_part.values.extend(values.entries());
                file_part
                    .island_offsets
                    .extend(values.islands.iter().map(|g| g.offset.to_array()));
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
            individual_pivot: data.individual_pivot.map(|p| p.to_array()),
            parts,
        })
    }

    fn rebuild(self, scene: &Scene, id: NodeId) -> Result<Attribute, String> {
        if self.format != FORMAT || self.version != VERSION {
            return Err("Unsupported attribute file format or version.".into());
        }
        if self.parts.len() != scene.parts.len() {
            return Err("Mesh part count differs from the saved attribute.".into());
        }
        let mut changes = Values::new();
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
            for &(index, value) in &saved.values {
                if index as usize >= r.len(self.domain) {
                    return Err(format!(
                        "{} index {index} is outside the input mesh.",
                        self.domain.name()
                    ));
                }
                if !(0.0..=1.).contains(&value)
                    || (self.data_type == AttributeType::Boolean && value != 0. && value != 1.)
                {
                    return Err(format!("Invalid attribute value at index {index}."));
                }
                if values.insert(index, value).is_some() {
                    return Err(format!("Duplicate element index {index}."));
                }
            }
        }
        let mut data = Attribute {
            domain: self.domain,
            data_type: self.data_type,
            individual_pivot: self.individual_pivot.map(Into::into),
            ..Default::default()
        };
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
        data.write(scene, &mesh, id, changes);
        for (part, saved) in scene.parts.iter().zip(self.parts) {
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
