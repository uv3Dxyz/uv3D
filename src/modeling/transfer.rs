//! Transfer by construction history, never by spatial proximity. Unchanged
//! vertices keep their indices. Edges are matched by unordered endpoint IDs
//! because rebuilding a polygon mesh can reorder even untouched edges.
use super::*;
use crate::{
    graph::{AttributeType, Material, MaterialRange, SelectionPart},
    viewport::ranges,
};

mod stencil;
use stencil::Stencil;

// Reuse the same construction history for fast scalar masks and for lists
// of weighted source indices (discrete, multidimensional and custom fields).
pub(super) trait Sample:
    Clone
    + Default
    + std::ops::Add<Output = Self>
    + std::ops::AddAssign
    + std::ops::Mul<f32, Output = Self>
    + std::ops::Div<f32, Output = Self>
    + std::iter::Sum
{
}
impl Sample for f32 {}
impl Sample for Vec3 {}
impl Sample for Stencil {}

#[derive(Default, Debug)]
pub(super) struct Transfer {
    // Deletion and welding map input vertices to output vertices.
    pub(super) reindex: Vec<u32>,
    // Consecutive contributions to a new vertex, in input coordinates.
    pub(super) vertices: Vec<(u32, u32, f32)>,
    // Interpolate between two already generated points, e.g. crossing cuts.
    pub(super) blends: Vec<(u32, u32, u32, f32)>,
    // A run of emitted faces inherits the same source polygon.
    faces: Vec<(u32, u32)>,
    pub(super) extra_faces: Vec<(u32, u32)>,
    pub(super) levels: Vec<Arc<ObjMesh>>,
    pub(super) creases: Vec<subdivision::Creases>,
}

impl OutputMesh {
    pub(super) fn source_face(&mut self, source: usize) {
        self.transfer
            .faces
            .push((self.faces.len() as u32, source as u32));
    }

    pub(super) fn copy_vertex(&mut self, p: Vec3, source: u32) -> u32 {
        let v = self.vertex(p);
        self.transfer.vertices.push((v, source, 1.));
        v
    }

    pub(super) fn weighted_vertex(&mut self, p: Vec3, weights: &[(u32, f32)]) -> u32 {
        let v = self.vertex(p);
        self.transfer
            .vertices
            .extend(weights.iter().map(|&(i, w)| (v, i, w)));
        v
    }
}

impl Transfer {
    fn vertex_values<T: Sample>(&self, input: &[T], count: usize) -> Vec<T> {
        if !self.reindex.is_empty() {
            let mut values = vec![T::default(); count];
            let mut counts = vec![0u32; count];
            for (&index, value) in self.reindex.iter().zip(input) {
                if index != u32::MAX {
                    values[index as usize] += value.clone();
                    counts[index as usize] += 1;
                }
            }
            for (value, n) in values.iter_mut().zip(counts) {
                *value = std::mem::take(value) / n.max(1) as f32;
            }
            return values;
        }
        let mut values = input.to_vec();
        values.resize(count, T::default());
        for group in self.vertices.chunk_by(|a, b| a.0 == b.0) {
            values[group[0].0 as usize] = group
                .iter()
                .map(|&(_, i, w)| input[i as usize].clone() * w)
                .sum();
        }
        for &(v, a, b, t) in &self.blends {
            values[v as usize] =
                values[a as usize].clone() * (1. - t) + values[b as usize].clone() * t;
        }
        values
    }

    fn face_values<T: Sample>(&self, input: &[T], count: usize) -> Vec<T> {
        let mut values = input.to_vec();
        values.resize(count, T::default());
        for (i, &(start, src)) in self.faces.iter().enumerate() {
            let end = self.faces.get(i + 1).map_or(count, |p| p.0 as usize);
            values[start as usize..end].fill(input.get(src as usize).cloned().unwrap_or_default());
        }
        for group in self.extra_faces.chunk_by(|a, b| a.0 == b.0) {
            let v = &mut values[group[0].0 as usize];
            *v = (std::mem::take(v)
                + group
                    .iter()
                    .map(|&(_, src)| input[src as usize].clone())
                    .sum::<T>())
                / (1 + group.len()) as f32;
        }
        values
    }

    fn edge_values<T: Sample>(
        &self,
        mesh: &Mesh,
        input: &[T],
        out: &ObjMesh,
        kind: &Kind,
    ) -> Vec<T> {
        let mut edges = ahash::HashMap::<_, (T, u32)>::default();
        for (&edge, value) in mesh.edges.as_chunks::<2>().0.iter().zip(input) {
            let [a, b] = edge.map(|v| self.reindex.get(v as usize).copied().unwrap_or(v));
            if a != b && a != u32::MAX && b != u32::MAX {
                let (total, count) = edges.entry(pair(a, b)).or_default();
                *total += value.clone();
                *count += 1;
            }
        }
        let mut origin: Vec<u32> = (0..out.positions.len() as u32).collect();
        if matches!(
            kind,
            Kind::Extrude(_) | Kind::Inset(_) | Kind::Solidify(_) | Kind::Bevel(_)
        ) {
            for group in self.vertices.chunk_by(|a, b| a.0 == b.0) {
                origin[group[0].0 as usize] = group[0].1;
            }
            for &(v, a, _, _) in &self.blends {
                origin[v as usize] = origin[a as usize];
            }
        }
        // Every segment of a split edge retains the original edge weight.
        if let Kind::LoopCut(cut) = kind {
            for group in self.vertices.chunks_exact(2 * cut.cuts as usize) {
                let (start, a, _) = group[0];
                let b = group[1].1;
                let weight = edges.get(&pair(a, b)).cloned().unwrap_or_default();
                let mut last = a;
                for v in start..start + cut.cuts {
                    edges.insert(pair(last, v), weight.clone());
                    last = v;
                }
                edges.insert(pair(last, b), weight);
            }
        }
        out.topology
            .edges
            .iter()
            .map(|&[a, b]| {
                let key = pair(origin[a as usize], origin[b as usize]);
                edges
                    .get(&key)
                    .map_or_else(T::default, |(sum, n)| sum.clone() / (*n).max(1) as f32)
            })
            .collect()
    }
}

impl Generated {
    fn interpolate<T: Sample>(
        &self,
        kind: &Kind,
        mut mesh: Arc<Mesh>,
        domain: Element,
        mut input: Vec<T>,
    ) -> Vec<T> {
        if let Kind::Subdivision(settings) = kind {
            for (level, step) in self.transfer.levels.iter().chain([&self.mesh]).enumerate() {
                input = subdivision::interpolate(
                    &mesh,
                    step,
                    settings.method,
                    domain,
                    &input,
                    self.transfer.creases.get(level),
                );
                if !Arc::ptr_eq(step, &self.mesh) {
                    mesh = Arc::new(Mesh::join(&[Primitive::Obj(Some(step.clone()))]));
                }
            }
            return input;
        }
        match domain {
            Element::Vertex => self
                .transfer
                .vertex_values(&input, self.mesh.positions.len()),
            Element::Face => self
                .transfer
                .face_values(&input, self.mesh.topology.faces.len()),
            Element::Edge => self.transfer.edge_values(&mesh, &input, &self.mesh, kind),
        }
    }
}

// A material belongs to an island. Follow the source of each generated
// vertex, never average material IDs as if they were numeric attributes.
#[derive(Debug)]
pub(super) struct MaterialMap {
    original: Material,
    ranges: Arc<[MaterialRange]>,
    first: Material,
    mapped: Arc<[MaterialRange]>,
}

impl MaterialMap {
    pub(super) fn matches(&self, part: &Part) -> bool {
        self.original == part.material && self.ranges == part.material_ranges
    }

    pub(super) fn apply(&self, part: &mut Part) {
        part.material = self.first;
        part.material_ranges = self.mapped.clone();
    }

    pub(super) fn new(part: &Part, kind: &Kind, generated: &Generated) -> Self {
        let history = &generated.transfer;
        let mut source = (0..part.shape.counts().0).collect::<Vec<_>>();
        let count = generated.mesh.positions.len();
        if let Kind::Subdivision(_) = kind {
            // Each step appends one point per edge, then one per face.
            if let Primitive::Obj(Some(input)) = &part.shape {
                for step in std::iter::once(input).chain(&history.levels) {
                    for &[a, _] in &step.topology.edges {
                        source.push(source[a as usize]);
                    }
                    for face in &step.topology.faces {
                        source.push(source[face[0] as usize]);
                    }
                }
            }
        } else if !history.reindex.is_empty() {
            source = vec![0; count];
            for (i, &v) in history.reindex.iter().enumerate().rev() {
                if v != u32::MAX {
                    source[v as usize] = i as u32;
                }
            }
        } else {
            source.resize(count, 0);
            for &(v, from, _) in history.vertices.iter().rev() {
                source[v as usize] = from;
            }
            for &(v, a, _, _) in &history.blends {
                source[v as usize] = source[a as usize];
            }
        }
        let ranges = &part.material_ranges;
        let material = |v| match ranges.partition_point(|r| r.start <= v) {
            0 => part.material,
            i => ranges[i - 1].material,
        };
        let first = source.first().copied().map_or(part.material, material);
        let mut previous = first;
        let mut mapped = Vec::new();
        for (i, v) in source.into_iter().enumerate().skip(1) {
            let m = material(v);
            if m != previous {
                mapped.push(MaterialRange {
                    start: i as u32,
                    material: m,
                });
                previous = m;
            }
        }
        Self {
            original: part.material,
            ranges: ranges.clone(),
            first,
            mapped: mapped.into(),
        }
    }
}

impl ModelCache {
    pub(crate) fn transfer(
        &self,
        node: &Node,
        before: &Scene,
        after: &Scene,
        data: &Attribute,
    ) -> Attribute {
        let mut result = Attribute {
            domain: data.domain,
            data_type: data.data_type,
            settings: data.settings.clone(),
            individual_pivot: data.individual_pivot,
            ..Default::default()
        };
        let output = if data.domain == Element::Vertex && data.individual_pivot.is_none() {
            Arc::default()
        } else {
            MeshCache::default().update(after, None)
        };
        let entries = self.entries.borrow();
        let joins = self.joined.borrow();
        let mut subset_sources = before.parts.iter();
        for (index, range) in ranges(after).enumerate() {
            let key = &range.part.key;
            let generated = |g: &&Generated| matches!(&range.part.shape, Primitive::Obj(Some(m)) if Arc::ptr_eq(m, &g.mesh));
            let (g, parts) = if let Some(join) = joins.get(&node.id)
                && let Some(g) = join.output.as_ref().ok().filter(generated)
            {
                (g, join.parts.iter().map(|(_, p)| p.clone()).collect())
            } else if let Some(g) = entries
                .get(&(node.id, index))
                .and_then(|e| e.output.as_ref().ok())
                .filter(generated)
                && let Some(original) = if matches!(node.kind, Kind::Subset) {
                    subset_sources.find(|p| p.key.source == key.source && p.key.slots == key.slots)
                } else {
                    before.parts.get(index)
                }
            {
                (g, vec![original.clone()])
            } else {
                // Inactive masks, bypassed operations and unaffected join parts.
                if let Some(part) = data.parts.get(key) {
                    result.parts.insert(key.clone(), part.clone());
                }
                continue;
            };
            if !parts.iter().any(|p| data.parts.contains_key(&p.key)) {
                continue;
            }
            let source = Scene { parts };
            let mesh = if data.domain == Element::Edge || matches!(node.kind, Kind::Subdivision(_))
            {
                MeshCache::default().update(&source, None)
            } else {
                Arc::default()
            };
            if !data.legacy_weights() {
                let input = ranges(&source)
                    .flat_map(|r| {
                        (0..r.len(data.domain)).map(move |i| data.field(&r.part.key, i as u32))
                    })
                    .collect::<Vec<_>>();
                let history = g.interpolate(
                    &node.kind,
                    mesh,
                    data.domain,
                    (0..input.len()).map(Stencil::source).collect(),
                );
                let values = history
                    .into_iter()
                    .enumerate()
                    .map(|(i, s)| (i as u32, s.sample(data, &input)));
                if let Some(part) = SelectionPart::from_field(range, &output, data, values) {
                    result.parts.insert(key.clone(), part);
                }
                continue;
            }
            let mut input = Vec::new();
            for r in ranges(&source) {
                let start = input.len();
                input.resize(start + r.len(data.domain), 0.);
                if let Some(values) = data.parts.get(&r.part.key) {
                    for (i, value) in values.entries() {
                        input[start + i as usize] = value;
                    }
                }
            }
            let weights = g.interpolate(&node.kind, mesh, data.domain, input);
            let values = weights.into_iter().enumerate().map(|(i, w)| {
                let value = match data.data_type {
                    AttributeType::Boolean => {
                        if w >= 0.5 {
                            1.
                        } else {
                            0.
                        }
                    }
                    _ => w.clamp(0., 1.),
                };
                (i as u32, value)
            });
            if let Some(part) = SelectionPart::from_sorted(range, &output, data.domain, values) {
                result.parts.insert(key.clone(), part);
            }
        }
        if let Some(pivot) = data.individual_pivot {
            result.group_islands(after, &output, node.id, pivot);
        }
        result
    }
}
