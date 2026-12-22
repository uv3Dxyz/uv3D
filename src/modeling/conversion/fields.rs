use super::*;
use crate::{
    geometry::splines::CurveDomain,
    graph::{BakedAttribute, SelectionPart, Value},
    viewport::ranges,
};

impl ModelCache {
    // The conversion has already been evaluated. Follow the emitted topology
    // directly so coincident paths and branch vertices retain their own values.
    pub(crate) fn conversion_field(
        &self,
        id: NodeId,
        scene: &Scene,
        field: &BakedAttribute,
        on_profile: bool,
    ) -> ResultOf<BakedAttribute> {
        let caches = self.conversions.borrow();
        let cache = caches.get(&id).ok_or("Missing conversion geometry.")?;
        let output = cache.result.as_ref().map_err(|&e| e)?;
        let (domain, curve_domain) = match cache.kind {
            Kind::MeshToCurve => (Element::Vertex, Some(CurveDomain::Point)),
            _ if field.curve_domain == Some(CurveDomain::Spline) => (
                if cache.profile_start.is_some() {
                    Element::Face
                } else {
                    Element::Edge
                },
                None,
            ),
            _ => (Element::Vertex, None),
        };
        let mut data = field.data.empty_like(domain);
        let mesh = if domain == Element::Vertex {
            Arc::default()
        } else {
            MeshCache::default().update(scene, None)
        };
        for (r, part) in ranges(scene).zip(output) {
            let input_index = match part.mapping {
                Mapping::Sweep {
                    profile: Some(j), ..
                } if on_profile => cache.profile_start.unwrap() + j,
                _ => part.source,
            };
            let input = &cache.inputs[input_index];
            let Some(values) = field.data.parts.get(&input.key) else {
                continue;
            };
            let count = r.len(domain);
            let weights = match &part.mapping {
                Mapping::Chain(vertices) if field.data.domain == Element::Vertex => vertices
                    .iter()
                    .map(|&v| field.data.field(&input.key, v))
                    .collect::<Vec<_>>(),
                Mapping::Chain(vertices) if !field.data.legacy_weights() => {
                    let src = Scene {
                        parts: vec![input.clone()],
                    };
                    let mesh = MeshCache::default().update(&src, None);
                    let range = ranges(&src).next().unwrap();
                    let mut sources = vec![Vec::new(); mesh.vertices.len()];
                    for i in 0..range.len(field.data.domain) {
                        let value = field.data.field(&input.key, i as u32);
                        for v in range.vertices(&mesh, field.data.domain, i) {
                            sources[v].push((value.clone(), 1.));
                        }
                    }
                    vertices
                        .iter()
                        .map(|&v| field.data.interpolate(&sources[v as usize]))
                        .collect::<Vec<_>>()
                }
                Mapping::Chain(vertices) => {
                    // Mesh masks already store the strongest incident edge
                    // or face weight on each vertex for transformations.
                    vertices
                        .iter()
                        .map(|v| {
                            values
                                .vertices
                                .binary_search(v)
                                .map_or(0., |i| values.weights.get(i).copied().unwrap_or(1.))
                        })
                        .map(Value::from)
                        .collect::<Vec<_>>()
                }
                Mapping::Sweep { .. } if domain != Element::Vertex => {
                    vec![field.data.field(&input.key, 0); count]
                }
                Mapping::Sweep { width, .. } => {
                    let s = input.spline.as_ref().unwrap();
                    let sampled = field.data.sample_spline(&input.key, s);
                    (0..count)
                        .map(|i| sampled[if on_profile { i % width } else { i / width }].clone())
                        .collect()
                }
            };
            let entries = weights.into_iter().enumerate().map(|(i, w)| (i as u32, w));
            if let Some(part) = SelectionPart::from_field(r, &mesh, &data, entries) {
                data.parts.insert(r.part.key.clone(), part);
            }
        }
        Ok(BakedAttribute {
            id: field.id,
            name: field.name.clone(),
            curve_domain,
            data,
        })
    }
}
