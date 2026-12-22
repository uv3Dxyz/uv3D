//! Hiding is local to an edit session and keyed like a selection. The picker
//! keeps original indices. Only the final display copy is compacted.
use super::elements::{Edit, Range, ranges};
use crate::{
    geometry::{Hidden, Mesh},
    graph::{Element, NodeId, Scene},
};

impl Hidden {
    pub fn empty_for(r: Range<'_>) -> Self {
        Self {
            vertices: vec![false; r.len(Element::Vertex)],
            edges: vec![false; r.len(Element::Edge)],
            faces: vec![false; r.len(Element::Face)],
        }
    }

    pub fn mask(&self, domain: Element) -> &[bool] {
        match domain {
            Element::Vertex => &self.vertices,
            Element::Edge => &self.edges,
            Element::Face => &self.faces,
        }
    }

    pub fn get(&self, domain: Element, i: usize) -> bool {
        self.mask(domain).get(i).copied().unwrap_or(false)
    }

    pub fn for_scene(scene: &Scene, id: NodeId, edit: &Edit) -> Self {
        let mut hidden = Self::default();
        if edit.hidden.is_empty() {
            return hidden;
        }
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            if let Some(part) = edit.hidden.get(&r.part.key) {
                // Gaps belong to fully visible parts. Trailing visible parts
                // need no storage because out-of-range flags default to false.
                hidden.vertices.resize(r.first, false);
                hidden.vertices.extend_from_slice(&part.vertices);
                hidden.edges.resize(r.edge, false);
                hidden.edges.extend_from_slice(&part.edges);
                hidden.faces.resize(r.face, false);
                hidden.faces.extend_from_slice(&part.faces);
            }
        }
        hidden
    }
}

impl Edit {
    pub fn reveal(&mut self, scene: &Scene, id: NodeId) {
        let masks = std::mem::take(&mut self.hidden);
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            if let Some(hidden) = masks.get(&r.part.key) {
                self.selected.entry(r.part.key.clone()).or_default().extend(
                    hidden
                        .mask(self.domain)
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &was_hidden)| was_hidden.then_some(i as u32)),
                );
            }
        }
    }
}

impl Mesh {
    // The preview may have extra face corners for per-face attribute colors.
    // They use the same face numbers as the underlying mesh.
    pub fn visible_copy(&self) -> Self {
        let mut result = Self::default();
        let mut remap = vec![None; self.vertices.len()];
        for (i, &vertex) in self.vertices.iter().enumerate() {
            if !self.hidden.get(Element::Vertex, i) {
                remap[i] = Some(result.vertices.len() as u32);
                result.vertices.push(vertex);
            }
        }
        for range in &self.point_clouds {
            let mut visible = remap[range.start as usize..range.end as usize]
                .iter()
                .flatten();
            if let Some(&first) = visible.next() {
                let last = visible.next_back().copied().unwrap_or(first);
                result.point_clouds.push(first..last + 1);
            }
        }
        let indices = std::sync::Arc::make_mut(&mut result.indices);
        let edges = std::sync::Arc::make_mut(&mut result.edges);
        let faces = std::sync::Arc::make_mut(&mut result.faces);
        for (i, polygon) in self.faces.iter().enumerate() {
            if !self.hidden.get(Element::Face, i)
                && polygon.iter().all(|&v| remap[v as usize].is_some())
            {
                let corners: crate::obj::Polygon<_> = polygon
                    .iter()
                    .map(|&v| remap[v as usize].unwrap())
                    .collect();
                faces.push(&corners);
                indices.extend(
                    self.indices[self.faces.indices(i)]
                        .iter()
                        .map(|&v| remap[v as usize].unwrap()),
                );
            }
        }
        for (i, &[a, b]) in self.edges.as_chunks::<2>().0.iter().enumerate() {
            if !self.hidden.get(Element::Edge, i)
                && let (Some(a), Some(b)) = (remap[a as usize], remap[b as usize])
            {
                if self.loose.binary_search(&i).is_ok() {
                    std::sync::Arc::make_mut(&mut result.loose).push(edges.len() / 2);
                }
                edges.extend([a, b]);
            }
        }
        result.highlights = self
            .highlights
            .iter()
            .map(|&v| remap[v as usize].unwrap())
            .collect();
        result.edge_weights.clone_from(&self.edge_weights);
        result.edge_colors.clone_from(&self.edge_colors);
        result
    }
}
