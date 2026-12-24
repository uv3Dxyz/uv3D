//! Per-corner draw data for Wireframe and named mesh attributes. Retain
//! the original vertices for edges and editing overlays, split triangles only.
use super::*;
mod proxies;
use crate::{
    graph::{Attribute, Element, Graph, Value as FieldValue},
    viewport::ranges,
};

pub(super) struct Channels {
    curves: Vec<Option<Arc<crate::geometry::splines::Spline>>>,
    source: Arc<Mesh>,
    program: Arc<Program>,
    fields: Vec<Option<Attribute>>,
    expanded: Arc<Mesh>,
    prepared: Arc<Program>,
}
fn unpack(value: &FieldValue) -> [f32; 4] {
    match value {
        FieldValue::Channels(v) => {
            std::array::from_fn(|i| v.get(i).copied().unwrap_or(f32::from(i == 3)))
        }
        _ => {
            let v = value.scalar();
            [v, v, v, 1.]
        }
    }
}
fn sample(field: &Attribute, scene: &Scene, source: &Mesh) -> Vec<[f32; 4]> {
    let default = unpack(&field.settings.default_value);
    let mut values = vec![
        default;
        if field.domain == Element::Face {
            source.faces.len()
        } else {
            source.vertices.len()
        }
    ];
    for range in ranges(scene) {
        if let Some(part) = field.parts.get(&range.part.key) {
            let mut counts = if field.domain == Element::Edge {
                vec![0; range.len(Element::Vertex)]
            } else {
                vec![]
            };
            for (index, data) in part.typed_entries() {
                let i = index as usize;
                if i >= range.len(field.domain) {
                    continue;
                }
                let v = unpack(&data);
                match field.domain {
                    Element::Vertex => values[range.first + i] = v,
                    Element::Face => values[range.face + i] = v,
                    Element::Edge => {
                        for j in range.edge_vertices(source, i) {
                            let count = &mut counts[j - range.first];
                            *count += 1;
                            for (dst, x) in values[j].iter_mut().zip(v) {
                                *dst += (x - *dst) / (*count as f32);
                            }
                        }
                    }
                }
            }
        }
    }
    values
}
impl Cache {
    pub(super) fn channels(
        &mut self,
        scene: &Scene,
        graph: Option<&Graph>,
        source: &Mesh,
        visible: Arc<Mesh>,
        program: &Arc<Program>,
    ) -> Result<(Arc<Mesh>, Arc<Program>), String> {
        let fields: Vec<_> = program
            .attributes
            .iter()
            .map(|name| {
                let graph = graph?;
                let node = graph
                    .nodes
                    .iter()
                    .find(|node| node.name == *name && node.attribute())?;
                graph
                    .evaluated_attribute(node.id)
                    .ok()
                    .map(|a| a.into_owned())
            })
            .collect();
        if let Some(old) = &self.channels
            && Arc::ptr_eq(&old.source, &visible)
            && Arc::ptr_eq(&old.program, program)
            && old.curves.iter().eq(scene.parts.iter().map(|p| &p.spline))
            && old.fields == fields
        {
            return Ok((old.expanded.clone(), old.prepared.clone()));
        }
        let count = visible.vertices.len().next_multiple_of(3) + visible.indices.len();
        if count > crate::renderer::corner_capacity()
            || program.values.len() + count * fields.len() > 8 * 1024 * 1024
        {
            return Err("Mesh exceeds material corner budget".into());
        }
        let mut prepared = (**program).clone();
        let mut expanded = (*visible).clone();
        let base = expanded.vertices.len().next_multiple_of(3);
        if base > 0 {
            expanded.vertices.resize(base, expanded.vertices[0]);
        }
        let samples: Vec<_> = fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
                if program.attributes[i] == "index" {
                    return Some((
                        Element::Vertex,
                        (0..source.vertices.len())
                            .map(|v| [v as f32, v as f32, v as f32, 1.])
                            .collect(),
                    ));
                }
                if f.is_none() {
                    prepared.warning =
                        Some(format!("No mesh attribute named {}", program.attributes[i]));
                }
                f.as_ref().map(|a| (a.domain, sample(a, scene, source)))
            })
            .collect();
        prepared
            .values
            .resize(prepared.values.len() + base * fields.len(), [0.; 4]);
        let indices = Arc::make_mut(&mut expanded.indices);
        let mut cursor = 0;
        for (face, polygon) in source.faces.iter().enumerate() {
            if source.hidden.get(Element::Face, face)
                || polygon
                    .iter()
                    .any(|&v| source.hidden.get(Element::Vertex, v as usize))
            {
                continue;
            }
            for &original in &source.indices[source.faces.indices(face)] {
                let Some(slot) = indices.get_mut(cursor) else {
                    return Err("Mesh changed during material preview".into());
                };
                let vertex = visible.vertices[*slot as usize];
                *slot = expanded.vertices.len() as u32;
                expanded.vertices.push(vertex);
                for field in &samples {
                    let value = field.as_ref().map_or([0.; 4], |(domain, data)| {
                        data[if *domain == Element::Face {
                            face
                        } else {
                            original as usize
                        }]
                    });
                    prepared.values.push(value);
                }
                cursor += 1;
            }
        }
        if cursor != indices.len() {
            return Err("Mesh changed during material preview".into());
        }
        proxies::append(scene, source, &mut expanded, &mut prepared, &samples)?;
        let expanded = Arc::new(expanded);
        let prepared = Arc::new(prepared);
        self.channels = Some(Channels {
            curves: scene.parts.iter().map(|p| p.spline.clone()).collect(),
            source: visible,
            program: program.clone(),
            fields,
            expanded: expanded.clone(),
            prepared: prepared.clone(),
        });
        Ok((expanded, prepared))
    }
}
