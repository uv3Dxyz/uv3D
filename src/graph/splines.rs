use super::*;
use crate::geometry::splines::{ControlEdit, KnotInsertion};

impl SelectionPart {
    // A masked translation is a vector times a scalar control field. Apply
    // the same rational knot insertion to that field as to the positions.
    fn refine_move(&mut self, insertion: &KnotInsertion, count: usize) {
        let mut values = vec![0.; count];
        for (i, weight) in self.entries() {
            values[i as usize] = weight;
        }
        let (indices, weights): (Vec<_>, Vec<_>) = insertion
            .refine_weights(values)
            .into_iter()
            .enumerate()
            .filter_map(|(i, w)| (w > 0.).then_some((i as u32, w)))
            .unzip();
        self.elements = indices.into();
        self.vertices = self.elements.clone();
        self.values = if weights.iter().all(|&w| w == 1.) {
            Arc::default()
        } else {
            weights.into()
        };
        self.weights = self.values.clone();
    }

    // Broadcast one spline value to its controls for the transform and display
    // paths. Both arrays share storage, just like a vertex-domain mask.
    fn uniform_spline(&mut self, count: u32) {
        let value = self.entries().next().map_or(1., |(_, w)| w);
        self.payload = self.payload.remap(std::iter::repeat_n(0, count as usize));
        self.elements = (0..count).collect();
        self.vertices = self.elements.clone();
        self.values = if value == 1. {
            Arc::default()
        } else {
            vec![value; count as usize].into()
        };
        self.weights = self.values.clone();
        self.islands = Arc::default();
    }

    fn remap_points(&mut self, edit: ControlEdit) {
        self.payload = self.payload.remap(
            self.elements
                .iter()
                .enumerate()
                .filter_map(|(i, &old)| edit.remap(old).map(|_| i)),
        );
        let mut elements = Vec::new();
        let mut values = Vec::new();
        for (old, value) in self.entries() {
            if let Some(new) = edit.remap(old) {
                elements.push(new);
                if !self.values.is_empty() {
                    values.push(value);
                }
            }
        }
        self.elements = elements.into();
        self.vertices = self.elements.clone();
        self.values = values.into();
        self.weights = self.values.clone();
        self.islands = self
            .islands
            .iter()
            .filter_map(|island| {
                let vertices: Arc<[_]> = island
                    .vertices
                    .iter()
                    .filter_map(|&v| edit.remap(v))
                    .collect();
                (!vertices.is_empty()).then_some(Island {
                    vertices,
                    offset: island.offset,
                })
            })
            .collect();
    }
}

impl Attribute {
    pub fn select_splines(&mut self, scene: &Scene) {
        for p in &scene.parts {
            if let Some(part) = self.parts.get_mut(&p.key) {
                part.uniform_spline(p.shape.counts().0);
            }
        }
    }
}

impl Graph {
    // The edit owner can be a group or material. Locate the originating
    // spline using its persistent local slot, even through nested joins.
    pub fn source_spline_mut(
        &mut self,
        key: &MeshKey,
    ) -> Option<(&mut Arc<Spline>, Option<usize>)> {
        match &mut self.get_mut(key.source)?.kind {
            Kind::Spline(s) => Some((s, None)),
            Kind::Curve(c) => {
                let slot = *key.slots.last()?;
                let (_, s) = c.splines.iter_mut().find(|(i, _)| *i == slot)?;
                Some((s, Some(slot)))
            }
            _ => None,
        }
    }

    pub fn expose_knot(&mut self, key: &MeshKey, parameter: f32) -> Result<u32, &'static str> {
        let (spline, slot) = self
            .source_spline_mut(key)
            .ok_or("Select a knot on an editable NURBS spline.")?;
        let before = spline.clone();
        let (point, refinement) = Arc::make_mut(spline).expose_knot(parameter)?;
        if let Some(insertion) = refinement {
            let edit = insertion.edit;
            let after = spline.clone();
            // Refinement changes the Greville parameters of nearby controls.
            // Keep any junctions on their original locations on the path.
            for b in self.nodes.iter_mut().flat_map(|node| &mut node.branches) {
                if b.parent.source == key.source
                    && slot.is_none_or(|i| b.parent.slots.last() == Some(&i))
                    && let BranchPosition::Point(i) = b.position
                {
                    // Out-of-range attachments follow the final control, just as
                    // they do when evaluating a branch after its parent shrinks.
                    let i = i.min(before.points.len() as u32 - 1);
                    let t = before.control_parameter(i as usize);
                    let new = edit.remap(i).unwrap() as usize;
                    b.position = if t == f64::from(parameter) {
                        BranchPosition::Point(point)
                    } else if new < after.points.len() && t == after.control_parameter(new) {
                        BranchPosition::Point(new as u32)
                    } else {
                        BranchPosition::Percent((100. * t / f64::from(before.period())) as f32)
                    };
                }
            }
            self.remap_attributes(
                key.source,
                slot,
                edit,
                Some((&insertion, before.points.len())),
            );
        }
        Ok(point)
    }

    // An inserted point starts at the field default. Existing control points
    // retain their values and spline-wide fields cover the new point as well.
    pub fn edit_controls(&mut self, source: NodeId, slot: Option<usize>, edit: ControlEdit) {
        for node in &mut self.nodes {
            node.branches
                .retain_mut(|b| b.edit_controls(source, slot, edit));
        }
        self.remap_attributes(source, slot, edit, None);
    }

    fn remap_attributes(
        &mut self,
        source: NodeId,
        slot: Option<usize>,
        edit: ControlEdit,
        refinement: Option<(&KnotInsertion, usize)>,
    ) {
        let data = match &self.get(source).unwrap().kind {
            Kind::Spline(s) => Some(s),
            Kind::Curve(c) => c
                .splines
                .iter()
                .find(|(i, _)| Some(*i) == slot)
                .map(|(_, s)| s),
            _ => return,
        };
        let topology = data.map(|s| {
            let Primitive::Obj(Some(cage)) = self.splines.controls(source, slot, s) else {
                unreachable!()
            };
            cage.topology.clone()
        });
        if topology.is_none() {
            self.splines.remove(source);
        }
        // Only refine masks generated for viewport moves. Authored fields
        // and other transformations keep their normal point-edit semantics.
        let moves: HashSet<_> = self
            .nodes
            .iter()
            .filter_map(|node| {
                if refinement.is_some()
                    && node.viewport_transform
                    && let Kind::Transform(t) = node.kind
                    && t.scale == [1.; 3]
                    && t.rotation == [0.; 3]
                {
                    return node.inputs[1];
                }
                None
            })
            .collect();
        for node in &mut self.nodes {
            let external = if let Kind::CurveAttribute(domain, attribute) = &mut node.kind {
                Some((*domain, attribute))
            } else {
                None
            };
            for (domain, attribute) in external.into_iter().chain(
                node.embedded
                    .iter_mut()
                    .filter_map(|field| field.curve_domain.map(|d| (d, &mut field.data))),
            ) {
                let matches = |key: &MeshKey| {
                    key.source == source && slot.is_none_or(|slot| key.slots.last() == Some(&slot))
                };
                if !attribute.parts.keys().any(matches) {
                    continue;
                }
                for (mut key, mut part) in std::mem::take(&mut attribute.parts) {
                    if matches(&key) {
                        let Some(t) = &topology else { continue };
                        match domain {
                            CurveDomain::Point
                                if moves.contains(&node.id)
                                    && attribute.legacy_weights()
                                    && part.islands.is_empty()
                                    && let Some((insertion, count)) = refinement
                                    && key
                                        .obj
                                        .as_ref()
                                        .is_some_and(|o| o.vertices as usize == count) =>
                            {
                                part.refine_move(insertion, count);
                                if !part.values.is_empty() {
                                    attribute.data_type = AttributeType::Float;
                                }
                            }
                            CurveDomain::Point => part.remap_points(edit),
                            CurveDomain::Spline => part.uniform_spline(t.vertices),
                        }
                        if part.elements.is_empty() {
                            continue;
                        }
                        key.obj = Some(t.clone());
                    }
                    attribute.parts.insert(key, part);
                }
            }
        }
    }
}
