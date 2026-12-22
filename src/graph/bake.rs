use super::*;
use crate::viewport::ranges;
mod fields;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialRange {
    pub start: u32,
    pub material: Material,
}

/// A project-owned mesh is independent of files and the graph that produced it.
/// Each input island occupies a contiguous vertex range. The first run uses
/// the original material field so older projects still open unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshData {
    pub geometry: Arc<crate::obj::ObjMesh>,
    pub material: Material,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub ranges: Arc<[MaterialRange]>,
}

fn is_empty(ranges: &[MaterialRange]) -> bool {
    ranges.is_empty()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BakedAttribute {
    pub id: NodeId,
    pub name: String,
    pub curve_domain: Option<CurveDomain>,
    pub data: Attribute,
}

impl MeshData {
    pub(super) fn valid_materials(&self) -> bool {
        self.material.valid()
            && self.ranges.iter().all(|r| {
                r.start > 0 && r.start < self.geometry.topology.vertices && r.material.valid()
            })
            && self
                .ranges
                .windows(2)
                .all(|pair| pair[0].start < pair[1].start)
    }

    fn from_scene(scene: &Scene) -> Result<Self, &'static str> {
        let geometry = crate::modeling::bake_mesh(scene)?;
        let mut spans = Vec::<MaterialRange>::new();
        let mut offset = 0;
        for part in &scene.parts {
            let count = part.baked_vertex_count();
            if count == 0 {
                continue;
            }
            let mut material = part.material;
            material.smooth &= !matches!(part.shape, Primitive::Cube { .. });
            if spans.last().is_none_or(|s| s.material != material) {
                spans.push(MaterialRange {
                    start: offset,
                    material,
                });
            }
            for span in part.material_ranges.iter().filter(|s| s.start < count) {
                spans.push(MaterialRange {
                    start: offset + span.start,
                    material: span.material,
                });
            }
            offset += count;
        }
        let material = spans.remove(0).material;
        Ok(Self {
            geometry,
            material,
            ranges: spans.into(),
        })
    }
}

impl Part {
    fn baked_vertex_count(&self) -> u32 {
        self.spline
            .as_ref()
            .map_or_else(|| self.shape.counts().0, |s| s.mesh_vertex_count() as u32)
    }

    fn baked_spline(&self) -> Result<Spline, &'static str> {
        let mut spline = self
            .spline
            .as_deref()
            .ok_or("Bake to Curve requires curve outputs.")?
            .clone();
        for d in &self.deformations {
            d.apply(&mut spline.points, |p| &mut p.position);
        }
        for point in &mut spline.points {
            point.position = self.model.transform_point3(point.position.into()).into();
            // The edit stack already applied masked rotations and scales to
            // the relative handles. Only the object basis remains.
            for handle in [&mut point.left, &mut point.right] {
                *handle = self.model.transform_vector3((*handle).into()).into();
            }
        }
        if !spline.valid() {
            return Err("The transformed control points are invalid.");
        }
        Ok(spline)
    }
}

impl Node {
    pub fn empty_curve(&self) -> bool {
        matches!(&self.kind,Kind::Curve(c) if c.splines.is_empty() && self.inputs.iter().all(Option::is_none))
    }
}

impl Graph {
    pub fn bake_mesh(&mut self, selected: &[NodeId]) -> Result<NodeId, &'static str> {
        self.bake_selection(selected, false)
    }

    pub fn bake_curve(&mut self, selected: &[NodeId]) -> Result<NodeId, &'static str> {
        self.bake_selection(selected, true)
    }

    pub fn prefer_curve(&self, selected: &[NodeId]) -> bool {
        let mut geometry = selected
            .iter()
            .filter_map(|&id| self.get(id))
            .filter(|n| n.mesh());
        let Some(first) = geometry.clone().next() else {
            return false;
        };
        let curve = self.is_curve(first.id);
        if geometry
            .clone()
            .skip(1)
            .all(|n| self.is_curve(n.id) == curve)
        {
            return curve;
        }
        // A selection spanning a conversion can contain both types even
        // when all its final outputs are curves.
        let upstream = self.bake_upstream(selected);
        geometry.all(|n| upstream.contains(&n.id) || self.is_curve(n.id))
    }

    fn bake_upstream(&self, sources: &[NodeId]) -> HashSet<NodeId> {
        let mut pending = sources
            .iter()
            .filter_map(|&id| self.get(id))
            .flat_map(Node::geometry_sources)
            .collect::<Vec<_>>();
        let mut upstream = HashSet::new();
        while let Some(id) = pending.pop() {
            if upstream.insert(id)
                && let Some(n) = self.get(id)
            {
                pending.extend(n.geometry_sources());
            }
        }
        upstream
    }

    /// Resolve a selection to its final geometry outputs. Visit intervening
    /// nodes too, so selecting both ends of a chain never duplicates its input.
    fn bake_selection(&mut self, selected: &[NodeId], curve: bool) -> Result<NodeId, &'static str> {
        let mut destination = None;
        let mut sources = Vec::new();
        let mut seen = HashSet::new();
        for &id in selected {
            let Some(node) = self.get(id) else { continue };
            if !node.mesh() || !seen.insert(id) {
                continue;
            }
            if matches!(node.kind, Kind::Mesh(None)) || node.empty_curve() {
                if node.empty_curve() != curve {
                    return Err("Choose an empty destination of the requested type.");
                }
                if destination.replace(id).is_some() {
                    return Err("Select only one empty destination.");
                }
            } else {
                sources.push(id);
            }
        }
        let upstream = self.bake_upstream(&sources);
        if destination.is_some_and(|id| upstream.contains(&id)) {
            return Err("Choose a destination outside the branches being baked.");
        }
        let mut scene = Scene::default();
        let mut roots = Vec::new();
        let mut anchor = None::<[f32; 2]>;
        for &id in sources.iter().filter(|id| !upstream.contains(id)) {
            if curve && !self.is_curve(id) {
                return Err("Bake to Curve requires curve outputs.");
            }
            let result = self.evaluate_node(id);
            if !result.parts.iter().any(|p| p.shape.counts().0 > 0) {
                return Err("A selected output has no geometry. Check its inputs before baking.");
            }
            roots.push(id);
            scene.parts.extend(result.parts);
            let pos = self.get(id).unwrap().position;
            if anchor.is_none_or(|p| pos[1] >= p[1]) {
                anchor = Some(pos);
            }
        }
        let Some([x, y]) = anchor else {
            return Err("Select one or more geometry outputs to bake.");
        };
        let id = destination.unwrap_or(self.next_id);
        let fields = self.branch_fields(&roots)?;
        let (kind, mut baked) = if curve {
            let mut result = Curve::default();
            for part in &scene.parts {
                result.push_baked(part.baked_spline()?, part.material);
            }
            let baked = fields::curve_fields(&scene, &fields, id);
            (Kind::Curve(result), baked)
        } else {
            let result = MeshData::from_scene(&scene)?;
            let baked = fields::mesh_fields(&scene, &fields, &result, id)?;
            (Kind::Mesh(Some(result)), baked)
        };
        // Finish evaluation before changing any node, visibility or link.
        if destination.is_some() {
            let target = self.get_mut(id).unwrap();
            // Removing the last local spline leaves the attribute sockets in
            // place. Reuse those definitions so existing mask links stay valid.
            for old in std::mem::take(&mut target.baked) {
                if let Some(new) = baked.iter_mut().find(|f| fields::same_field(f, &old)) {
                    new.id = old.id;
                } else {
                    baked.push(old);
                }
            }
            target.kind = kind;
            target.visible = true;
        } else {
            let bottom = self
                .nodes
                .iter()
                .filter(|n| (n.position[0] - x).abs() < COLUMN_STEP)
                .map(|n| n.position[1])
                .fold(y, f32::max);
            let new = self.add_node(kind, None, None);
            debug_assert_eq!(id, new);
            self.get_mut(id).unwrap().position = [x, bottom + ROW_STEP];
        }
        for field in baked.iter_mut().filter(|f| f.id == 0) {
            field.id = self.next_id;
            self.next_id += 1;
        }
        self.get_mut(id).unwrap().baked = baked;
        for source in sources {
            self.get_mut(source).unwrap().visible = false;
        }
        Ok(id)
    }
}
