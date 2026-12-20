use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::geometry::{Primitive, Tube};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Orientation {
    #[default]
    Global,
    Local,
    // Other selected objects share the active object's axes at confirmation.
    Active(Quat),
}

impl Orientation {
    pub fn basis(self, local: Quat) -> Quat {
        match self {
            Self::Global => Quat::IDENTITY,
            Self::Local => local,
            Self::Active(q) => q,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Local => "Local",
            Self::Active(_) => "Local (active)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub orientation: Orientation,
    pub translation: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub pivot: [f32; 3],
    #[serde(default)]
    pub pivot_rotation: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            orientation: Orientation::Global,
            translation: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            pivot: [0.; 3],
            pivot_rotation: [0.; 3],
        }
    }
}

impl Transform {
    fn angles(degrees: [f32; 3]) -> Quat {
        let [x, y, z] = degrees.map(f32::to_radians);
        Quat::from_euler(EulerRot::XYZ, x, y, z)
    }

    pub fn rotation(self) -> Quat {
        Self::angles(self.rotation)
    }

    pub fn pivot_rotation(self) -> Quat {
        Self::angles(self.pivot_rotation)
    }

    pub fn world_rotation(self, basis: Quat) -> Quat {
        if self.rotation == [0.; 3] {
            return Quat::IDENTITY;
        }
        let axes = basis * self.pivot_rotation();
        (axes * self.rotation() * axes.conjugate()).normalize()
    }

    fn matrix(self, basis: Quat, pivot: Vec3) -> Mat4 {
        let translation = basis * Vec3::from(self.translation);
        if self.rotation == [0.; 3] && self.scale == [1.; 3] {
            return Mat4::from_translation(translation);
        }
        // Rotate and scale in the pivot's axes. Translation stays in the
        // node's chosen space so turning the pivot never redirects a move.
        let axes = basis * self.pivot_rotation();
        let linear = Mat4::from_quat(axes * self.rotation())
            * Mat4::from_scale(self.scale.into())
            * Mat4::from_quat(axes.conjugate());
        Mat4::from_translation(pivot + translation) * linear * Mat4::from_translation(-pivot)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub color: [u8; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub smooth: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: [182, 170, 239],
            roughness: 0.34,
            metallic: 0.18,
            smooth: true,
        }
    }
}

// A source can reach a join more than once. Identify its vertices by the
// input path and resolution, independent of visibility or draw order.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct MeshKey {
    pub(crate) source: NodeId,
    pub(crate) slots: Vec<usize>,
    pub(crate) resolution: (u32, u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Element {
    #[default]
    Vertex,
    Edge,
    Face,
}

impl Element {
    pub fn name(self) -> &'static str {
        match self {
            Self::Vertex => "Vertex",
            Self::Edge => "Edge",
            Self::Face => "Face",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttributeType {
    #[default]
    Boolean,
    Float,
}

// Missing elements have value zero. Keep the original domain indices even
// though Transform consumes the corresponding vertex weights.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    into = "crate::attribute_file::AttributeFile",
    try_from = "crate::attribute_file::AttributeFile"
)]
pub struct Attribute {
    pub domain: Element,
    pub data_type: AttributeType,
    pub individual_pivot: Option<Vec3>,
    pub parts: BTreeMap<MeshKey, SelectionPart>,
}

impl Attribute {
    pub fn count(&self) -> usize {
        self.parts.values().map(|p| p.elements.len()).sum()
    }

    pub fn set_type(&mut self, data_type: AttributeType) {
        self.data_type = data_type;
        if data_type == AttributeType::Boolean {
            // Every nonzero value becomes true, preserving membership and islands.
            for part in self.parts.values_mut() {
                part.values = Arc::default();
                part.weights = Arc::default();
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectionPart {
    pub elements: Arc<[u32]>,
    pub vertices: Arc<[u32]>,
    // Parallel to elements and vertices respectively. Empty means all ones,
    // so Boolean masks need no additional per-element storage.
    pub values: Arc<[f32]>,
    pub weights: Arc<[f32]>,
    pub islands: Arc<[Island]>,
}

impl SelectionPart {
    pub fn value(&self, element: u32) -> f32 {
        self.elements
            .binary_search(&element)
            .map_or(0., |i| self.values.get(i).copied().unwrap_or(1.))
    }

    pub fn entries(&self) -> impl Iterator<Item = (u32, f32)> + '_ {
        self.elements
            .iter()
            .enumerate()
            .map(|(i, &element)| (element, self.values.get(i).copied().unwrap_or(1.)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    pub vertices: Arc<[u32]>,
    pub offset: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deformation {
    pub vertices: Arc<[u32]>,
    pub weights: Arc<[f32]>,
    pub matrix: Mat4,
    same_layer: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub owner: NodeId,
    pub key: MeshKey,
    pub deformations: Vec<Deformation>,
    pub shape: Primitive,
    pub model: Mat4,
    // Accumulated object rotation stays orthonormal even after a zero scale.
    pub orientation: Quat,
    pub material: Material,
}

#[derive(Default)]
pub struct Scene {
    pub parts: Vec<Part>,
}

impl Part {
    pub fn new(
        owner: NodeId,
        source: NodeId,
        slots: Vec<usize>,
        shape: Primitive,
        material: Material,
    ) -> Self {
        let resolution = match shape {
            Primitive::Cube { .. } => (0, 0),
            Primitive::Tube(tube) => (tube.segments, tube.sides),
        };
        Self {
            owner,
            key: MeshKey {
                source,
                slots,
                resolution,
            },
            deformations: Vec::new(),
            shape,
            model: Mat4::IDENTITY,
            orientation: Quat::IDENTITY,
            material,
        }
    }

    // Convert each masked transform into primitive space at its position in
    // the stack. Unmasked transforms can stay on the GPU as a single matrix.
    pub fn transform(&mut self, t: Transform, mask: Option<&Attribute>, depth: usize) {
        let basis = t.orientation.basis(self.orientation);
        let pivot = Vec3::from(t.pivot);
        if let Some(attribute) = mask {
            let key = MeshKey {
                slots: self.key.slots[depth..].to_vec(),
                ..self.key
            };
            let Some(selection) = attribute.parts.get(&key) else {
                return;
            };
            let inverse = self.model.inverse();
            let mut deform = |vertices: &Arc<[u32]>, center, same_layer| {
                let weights = if selection.weights.is_empty() || selection.islands.is_empty() {
                    selection.weights.clone()
                } else {
                    vertices
                        .iter()
                        .map(|v| selection.weights[selection.vertices.binary_search(v).unwrap()])
                        .collect()
                };
                self.deformations.push(Deformation {
                    vertices: vertices.clone(),
                    weights,
                    matrix: inverse * t.matrix(basis, center) * self.model,
                    same_layer,
                });
            };
            if selection.islands.is_empty() {
                deform(&selection.vertices, pivot, false);
            } else {
                for (i, group) in selection.islands.iter().enumerate() {
                    deform(&group.vertices, pivot + group.offset, i != 0);
                }
            }
        } else {
            let model = t.matrix(basis, pivot) * self.model;
            self.orientation = (t.world_rotation(basis) * self.orientation).normalize();
            // Keep the remaining model invertible for subsequent masked edits.
            // A flattened axis is baked into the vertices, preserving the origin.
            if t.scale.contains(&0.) || model.determinant().abs() < 1e-12 {
                self.model = Mat4::from_translation(model.w_axis.truncate());
                self.deformations.push(Deformation {
                    vertices: (0..self.shape.counts().0).collect(),
                    weights: Arc::default(),
                    matrix: self.model.inverse() * model,
                    same_layer: false,
                });
            } else {
                self.model = model;
            }
        }
    }
}

// Bound the largest stretch by the row sum of AᵀA. This also covers
// shear from successive rotations and nonuniform scales.
fn stretch(matrix: Mat4) -> f32 {
    let a = glam::Mat3::from_mat4(matrix);
    let gram = a.transpose() * a;
    (gram.x_axis.abs() + gram.y_axis.abs() + gram.z_axis.abs())
        .max_element()
        .sqrt()
}

impl Scene {
    pub fn counts(&self) -> (u32, u32) {
        self.parts.iter().fold((0, 0), |(v, t), part| {
            let (vertices, triangles) = part.shape.counts();
            (v + vertices, t + triangles)
        })
    }

    pub fn bounds(&self) -> Option<(Vec3, f32)> {
        let mut spheres = self.parts.iter().map(|part| {
            let center = part.model.transform_point3(Vec3::ZERO);
            let scale = stretch(part.model);
            let mut radius = part.shape.radius();
            let mut input = radius;
            for op in &part.deformations {
                // Disjoint islands in one mask all transform the same input mesh.
                if !op.same_layer {
                    input = radius;
                }
                radius =
                    radius.max(op.matrix.w_axis.truncate().length() + input * stretch(op.matrix));
            }
            (center, radius * scale)
        });
        let (mut center, mut radius) = spheres.next()?;
        for (c, r) in spheres {
            let delta = c - center;
            let dist = delta.length();
            if dist + r <= radius {
                continue;
            }
            if dist + radius <= r {
                center = c;
                radius = r;
            } else {
                let expanded = (radius + dist + r) * 0.5;
                center += delta * ((expanded - radius) / dist);
                radius = expanded;
            }
        }
        Some((center, radius))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoadedAttribute {
    pub path: PathBuf,
    pub data: Attribute,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Source(Primitive),
    Transform(Transform),
    Material(Material),
    JoinMesh,
    Attribute(Attribute),
    SaveAttribute(Option<PathBuf>),
    LoadAttribute(Option<LoadedAttribute>),
}

impl Kind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Attribute(_) => "Attribute",
            Self::SaveAttribute(_) => "Save Attribute",
            Self::LoadAttribute(_) => "Load Attribute",
            Self::Source(Primitive::Tube(tube)) if tube.q == 0 => "Torus",
            Self::Source(Primitive::Tube(_)) => "Torus Knot",
            Self::Source(Primitive::Cube { .. }) => "Cube",
            Self::Transform(_) => "Transform",
            Self::Material(_) => "Material",
            Self::JoinMesh => "Join Mesh",
        }
    }

    pub fn reset(&self) -> Self {
        match self {
            Self::Source(Primitive::Tube(tube)) if tube.q == 0 => {
                Self::Source(Primitive::Tube(Tube::TORUS))
            }
            Self::Source(Primitive::Tube(_)) => Self::Source(Primitive::Tube(Tube::KNOT)),
            Self::Source(Primitive::Cube { .. }) => Self::Source(Primitive::CUBE),
            Self::Transform(_) => Self::Transform(Transform::default()),
            Self::Material(_) => Self::Material(Material::default()),
            Self::JoinMesh
            | Self::Attribute(_)
            | Self::SaveAttribute(_)
            | Self::LoadAttribute(_) => self.clone(),
        }
    }

    pub fn attribute_data(&self) -> Option<&Attribute> {
        match self {
            Self::Attribute(a) | Self::LoadAttribute(Some(LoadedAttribute { data: a, .. })) => {
                Some(a)
            }
            _ => None,
        }
    }

    fn attribute_data_mut(&mut self) -> Option<&mut Attribute> {
        match self {
            Self::Attribute(a) | Self::LoadAttribute(Some(LoadedAttribute { data: a, .. })) => {
                Some(a)
            }
            _ => None,
        }
    }
}

pub type NodeId = u64;
const ROW_STEP: f32 = 80.;
const COLUMN_STEP: f32 = 220.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    pub kind: Kind,
    pub position: [f32; 2],
    pub inputs: Vec<Option<NodeId>>,
    pub visible: bool,
}

impl Node {
    fn new(
        id: NodeId,
        kind: Kind,
        position: [f32; 2],
        inputs: Vec<Option<NodeId>>,
        visible: bool,
    ) -> Self {
        let mut node = Self {
            id,
            name: kind.name().to_owned(),
            kind,
            position,
            inputs,
            visible,
        };
        node.update_sockets();
        node
    }

    // Leave at least two inputs on a join, plus a spare when every slot is in use.
    fn update_sockets(&mut self) {
        if matches!(self.kind, Kind::Transform(_)) {
            self.inputs.resize(2, None);
        }
        if self.kind == Kind::JoinMesh {
            while self.inputs.len() > 2 && self.inputs.ends_with(&[None, None]) {
                self.inputs.pop();
            }
            if self.inputs.len() < 2 {
                self.inputs.resize(2, None);
            }
            if self.inputs.iter().all(Option::is_some) {
                self.inputs.push(None);
            }
        }
    }

    pub fn attribute(&self) -> bool {
        matches!(self.kind, Kind::Attribute(_) | Kind::LoadAttribute(_))
    }

    pub fn mesh(&self) -> bool {
        !self.attribute() && !matches!(self.kind, Kind::SaveAttribute(_))
    }

    pub fn mask_input(&self, slot: usize) -> bool {
        matches!(
            (&self.kind, slot),
            (Kind::Transform(_), 1) | (Kind::SaveAttribute(_), 0)
        )
    }

    // Attribute reads a mesh but does not produce one. It cannot replace a
    // deleted geometry modifier or keep the source's preview hidden.
    fn geometry_sources(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.inputs
            .iter()
            .enumerate()
            .filter(|(slot, _)| self.mesh() && !self.mask_input(*slot))
            .filter_map(|(_, id)| *id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    next_id: NodeId,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            nodes: vec![
                Node::new(
                    1,
                    Kind::Source(Primitive::Tube(Tube::KNOT)),
                    [0., 0.],
                    vec![],
                    false,
                ),
                Node::new(
                    2,
                    Kind::Transform(Transform::default()),
                    [0., ROW_STEP],
                    vec![Some(1)],
                    false,
                ),
                Node::new(
                    3,
                    Kind::Material(Material::default()),
                    [0., ROW_STEP * 2.],
                    vec![Some(2)],
                    true,
                ),
            ],
            next_id: 4,
        }
    }
}

impl Graph {
    pub fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            next_id: 1,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let by_id: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        if by_id.len() != self.nodes.len()
            || self.next_id == NodeId::MAX
            || self.next_id == 0
            || by_id.keys().any(|&id| id == 0 || id >= self.next_id)
        {
            return Err("Duplicate or invalid node ID.");
        }
        let mut consumers = vec![Vec::new(); self.nodes.len()];
        let mut incoming = vec![0usize; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            let slots = node.inputs.len();
            let valid = match node.kind {
                Kind::Source(shape) => {
                    shape.validate()?;
                    slots == 0
                }
                Kind::Transform(t) => {
                    slots == 2
                        && t.translation
                            .iter()
                            .chain(&t.rotation)
                            .chain(&t.scale)
                            .chain(&t.pivot)
                            .chain(&t.pivot_rotation)
                            .all(|v| v.is_finite())
                        && !matches!(t.orientation, Orientation::Active(q) if !q.is_normalized())
                }
                Kind::Material(m) => {
                    slots == 1
                        && (0.0..=1.).contains(&m.roughness)
                        && (0.0..=1.).contains(&m.metallic)
                }
                Kind::JoinMesh => slots >= 2 && node.inputs.contains(&None),
                Kind::Attribute(_) | Kind::LoadAttribute(_) | Kind::SaveAttribute(_) => {
                    slots == 1 && !node.visible
                }
            };
            if !valid
                || !node.position.iter().all(|v| v.is_finite())
                || node.name.trim().is_empty()
                || node.name.contains(['\n', '\r'])
            {
                return Err("Invalid node parameters, name or input count.");
            }
            let mut seen = HashSet::new();
            for (slot, input) in node.inputs.iter().enumerate() {
                let Some(id) = input else { continue };
                let &from = by_id
                    .get(id)
                    .ok_or("Connection points to a missing node.")?;
                let source = &self.nodes[from];
                if !seen.insert(id)
                    || matches!(source.kind, Kind::SaveAttribute(_))
                    || node.mask_input(slot) != source.attribute()
                {
                    return Err("Invalid node connection.");
                }
                consumers[from].push(i);
                incoming[i] += 1;
            }
        }
        // Check the whole graph, including hidden branches, without evaluating it.
        let mut ready: Vec<_> = (0..self.nodes.len())
            .filter(|&i| incoming[i] == 0)
            .collect();
        let mut visited = 0;
        while let Some(i) = ready.pop() {
            visited += 1;
            for &next in &consumers[i] {
                incoming[next] -= 1;
                if incoming[next] == 0 {
                    ready.push(next);
                }
            }
        }
        if visited != self.nodes.len() {
            return Err("The node graph contains a cycle.");
        }
        Ok(())
    }

    pub fn normalize_names(&mut self) {
        for mut node in std::mem::take(&mut self.nodes) {
            node.name = self.unique_name(node.name.trim(), None);
            self.nodes.push(node);
        }
    }

    // Wires and masks use stable IDs. Display names share one namespace even
    // when an entire group is duplicated or a project is opened.
    fn unique_name(&self, requested: &str, except: Option<NodeId>) -> String {
        let used = |s: &str| {
            self.nodes
                .iter()
                .any(|n| Some(n.id) != except && n.name == s)
        };
        if !used(requested) {
            return requested.to_owned();
        }
        let (base, mut suffix) = requested
            .rsplit_once('.')
            .and_then(|(base, digits)| Some((base, digits.parse::<u64>().ok()?)))
            .unwrap_or((requested, 0));
        loop {
            suffix = suffix.wrapping_add(1).max(1);
            let candidate = format!("{base}.{suffix:03}");
            if !used(&candidate) {
                return candidate;
            }
        }
    }

    pub fn rename(&mut self, id: NodeId, requested: &str) {
        let requested = requested.trim();
        if !requested.is_empty() {
            let name = self.unique_name(requested, Some(id));
            if let Some(node) = self.get_mut(id) {
                node.name = name;
            }
        }
    }

    pub fn attribute(&self, id: NodeId) -> Option<&Attribute> {
        self.get(id)?.kind.attribute_data()
    }

    pub fn attribute_mut(&mut self, id: NodeId) -> Option<&mut Attribute> {
        self.get_mut(id)?.kind.attribute_data_mut()
    }

    // Attribute editing borrows the input geometry. Only the pick owner changes,
    // so the mesh keys still match the original input and downstream masks.
    pub fn attribute_preview(&self, id: NodeId) -> Scene {
        let Some(input) = self
            .get(id)
            .and_then(|n| n.inputs.first().copied().flatten())
        else {
            return Scene::default();
        };
        let mut scene = self.evaluate_node(input);
        for part in &mut scene.parts {
            part.owner = id;
        }
        scene
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    #[cfg(test)]
    pub fn evaluate(&self) -> Scene {
        self.viewport_scene(None, &[])
    }

    pub fn evaluate_node(&self, id: NodeId) -> Scene {
        let mut scene = Scene::default();
        self.append(id, &mut scene, &[]);
        scene
    }

    // Editing a hidden upstream node temporarily previews just its output.
    pub fn viewport_scene(&self, edit: Option<NodeId>, preview: &[(NodeId, Transform)]) -> Scene {
        let mut scene = Scene::default();
        match edit.and_then(|id| self.get(id)) {
            Some(node) if node.attribute() => return self.attribute_preview(node.id),
            Some(node) if !node.visible => self.append(node.id, &mut scene, preview),
            _ => {
                for node in self.nodes.iter().filter(|n| n.visible) {
                    self.append(node.id, &mut scene, preview);
                }
            }
        }
        scene
    }

    // The gizmo only needs the rotation up to the nearest join. Avoid
    // evaluating whole mesh branches or building masked deformations for it.
    pub fn input_orientation(&self, node: &Node) -> Quat {
        let mut layers = Vec::new();
        let mut source = node.inputs.first().copied().flatten();
        while let Some(input) = source.and_then(|id| self.get(id)) {
            match input.kind {
                Kind::Transform(t) if input.inputs[1].is_none() => layers.push(t),
                Kind::Transform(_) | Kind::Material(_) => {}
                _ => break,
            }
            source = input.inputs[0];
        }
        layers
            .into_iter()
            .rev()
            .fold(Quat::IDENTITY, |rotation, t| {
                (t.world_rotation(t.orientation.basis(rotation)) * rotation).normalize()
            })
    }

    // Transforms and materials preserve the input mesh's element identities.
    // A join introduces its own paths, even if its inputs share a primitive.
    fn topology(&self, mut id: NodeId) -> Option<NodeId> {
        loop {
            let node = self.get(id)?;
            match node.kind {
                Kind::Source(_) | Kind::JoinMesh => return Some(id),
                Kind::Transform(_) | Kind::Material(_) => id = node.inputs[0]?,
                Kind::Attribute(_) | Kind::LoadAttribute(_) | Kind::SaveAttribute(_) => {
                    return None;
                }
            }
        }
    }

    // An unconnected mask socket means the whole mesh. An invalid connected
    // mask must leave geometry unchanged, even if its mesh wire is missing.
    pub fn transform_mask(&self, node: &Node) -> Result<Option<&Attribute>, &'static str> {
        let [geometry, Some(mask_id)] = node.inputs.as_slice() else {
            return Ok(None);
        };
        let mask = self.get(*mask_id).ok_or("Missing mask node.")?;
        let attribute = mask
            .kind
            .attribute_data()
            .ok_or("Load an attribute file first.")?;
        let source = mask.inputs[0].ok_or("Connect a mesh to the Attribute node.")?;
        let target = geometry.ok_or("Connect a mesh to the Transform node.")?;
        if source != target
            && self
                .topology(source)
                .is_none_or(|id| Some(id) != self.topology(target))
        {
            return Err("Attribute and Transform need the same mesh.");
        }
        if attribute.parts.is_empty() {
            return Err("The connected selection is empty.");
        }
        Ok(Some(attribute))
    }

    // Visibility chooses preview roots only. A hidden input still contributes
    // geometry, once per path, with that path's own transform and material.
    fn append(&self, root: NodeId, scene: &mut Scene, preview: &[(NodeId, Transform)]) {
        let mut stack = vec![(root, None, Vec::new(), Vec::new())];
        while let Some((id, mut material, slots, mut layers)) = stack.pop() {
            let Some(node) = self.get(id) else {
                continue;
            };
            match &node.kind {
                Kind::Source(shape) => {
                    let mut part = Part::new(root, id, slots, *shape, material.unwrap_or_default());
                    // A join starts a new object frame shared by all its inputs.
                    let mut level = part.key.slots.len();
                    for (transform, mask, depth) in layers.into_iter().rev() {
                        if depth != level {
                            part.orientation = Quat::IDENTITY;
                            level = depth;
                        }
                        part.transform(transform, mask, depth);
                    }
                    if level != 0 {
                        part.orientation = Quat::IDENTITY;
                    }
                    scene.parts.push(part);
                    continue;
                }
                Kind::Transform(t) => {
                    if let Ok(mask) = self.transform_mask(node) {
                        let transform = preview
                            .iter()
                            .find(|(target, _)| *target == id)
                            .map_or(*t, |(_, value)| *value);
                        layers.push((transform, mask, slots.len()));
                    }
                }
                Kind::Material(m) => {
                    material.get_or_insert(*m);
                }
                Kind::JoinMesh => {}
                Kind::Attribute(_) | Kind::LoadAttribute(_) | Kind::SaveAttribute(_) => continue,
            }
            for (slot, input) in node.inputs.iter().enumerate().rev() {
                if node.mask_input(slot) {
                    continue;
                }
                if let Some(input) = *input {
                    let mut path = slots.clone();
                    if node.kind == Kind::JoinMesh {
                        path.push(slot);
                    }
                    stack.push((input, material, path, layers.clone()));
                }
            }
        }
    }

    fn downstream(&self, id: NodeId) -> HashSet<NodeId> {
        let mut found = HashSet::from([id]);
        let mut stack = vec![id];
        while let Some(source) = stack.pop() {
            for node in &self.nodes {
                if node.inputs.contains(&Some(source)) && found.insert(node.id) {
                    stack.push(node.id);
                }
            }
        }
        found
    }

    pub fn connect(&mut self, from: NodeId, to: NodeId, slot: usize) -> bool {
        let Some(source) = self.get(from) else {
            return false;
        };
        let attribute = source.attribute();
        if matches!(source.kind, Kind::SaveAttribute(_)) || self.downstream(to).contains(&from) {
            return false;
        }
        let Some(node) = self.get_mut(to) else {
            return false;
        };
        if slot >= node.inputs.len()
            || node.inputs.contains(&Some(from))
            || attribute != node.mask_input(slot)
        {
            return false;
        }
        node.inputs[slot] = Some(from);
        node.update_sockets();
        true
    }

    pub fn disconnect(&mut self, id: NodeId, slot: usize) {
        if let Some(node) = self.get_mut(id)
            && let Some(input) = node.inputs.get_mut(slot)
        {
            *input = None;
            node.update_sockets();
        }
    }

    pub fn duplicate(&mut self, ids: &[NodeId]) -> Vec<NodeId> {
        let mut copies: Vec<_> = ids.iter().filter_map(|&id| self.get(id).cloned()).collect();
        let mut remap = HashMap::new();
        for node in &mut copies {
            remap.insert(node.id, self.next_id);
            node.id = self.next_id;
            self.next_id += 1;
        }
        // Keep external inputs shared. Only wires within the copied subgraph
        // should point to the new nodes, regardless of selection order.
        let mut selection = Vec::with_capacity(copies.len());
        for mut node in copies {
            node.name = self.unique_name(&node.name, None);
            if let Some(attribute) = node.kind.attribute_data_mut() {
                let remap_key = |mut key: MeshKey| {
                    if let Some(&source) = remap.get(&key.source) {
                        key.source = source;
                    }
                    key
                };
                attribute.parts = std::mem::take(&mut attribute.parts)
                    .into_iter()
                    .map(|(k, v)| (remap_key(k), v))
                    .collect();
            }
            for input in node.inputs.iter_mut().flatten() {
                if let Some(&copy) = remap.get(input) {
                    *input = copy;
                }
            }
            selection.push(node.id);
            self.nodes.push(node);
        }
        selection
    }

    pub fn remove(&mut self, ids: &[NodeId]) {
        let ids: HashSet<_> = ids.iter().copied().collect();
        let removed: HashMap<_, _> = self
            .nodes
            .extract_if(.., |n| ids.contains(&n.id))
            .map(|n| (n.id, n))
            .collect();
        // Resolve chains against the original inputs, independent of the order
        // the nodes were selected. A multi-input join has no single bypass.
        for node in &mut self.nodes {
            for i in 0..node.inputs.len() {
                let mut input = node.inputs[i];
                while let Some(old) = input.and_then(|id| removed.get(&id)) {
                    let mut sources = old.geometry_sources();
                    input = sources.next().filter(|_| sources.next().is_none());
                }
                if node.inputs[i] != input {
                    node.inputs[i] = input.filter(|id| !node.inputs.contains(&Some(*id)));
                }
            }
            node.update_sockets();
        }
        // Restore previews at the surviving ends of deleted visible branches.
        // Deleting a duplicate must not unhide an input still used elsewhere.
        let used: HashSet<_> = self.nodes.iter().flat_map(Node::geometry_sources).collect();
        let mut visit: Vec<_> = removed
            .values()
            .filter(|n| n.visible)
            .map(|n| n.id)
            .collect();
        let mut seen = HashSet::new();
        while let Some(id) = visit.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(node) = removed.get(&id) {
                visit.extend(node.geometry_sources());
            } else if !used.contains(&id)
                && let Some(node) = self.get_mut(id)
            {
                node.visible = true;
            }
        }
    }

    pub fn add_transform(
        &mut self,
        source: NodeId,
        transform: Transform,
        attribute: Option<Attribute>,
    ) -> NodeId {
        let input = attribute.map_or(source, |a| self.add(Kind::Attribute(a), Some(source)));
        self.add(Kind::Transform(transform), Some(input))
    }

    pub fn add(&mut self, kind: Kind, selected: Option<NodeId>) -> NodeId {
        // Adding a Transform after an Attribute forks its input mesh to the
        // geometry socket and connects the captured selection to the mask.
        let (selected, mask) = match selected.and_then(|id| self.get(id)) {
            Some(n) if matches!(kind, Kind::SaveAttribute(_)) => {
                (n.attribute().then_some(n.id), None)
            }
            Some(n) if n.mesh() => (Some(n.id), None),
            Some(n) if n.attribute() && matches!(kind, Kind::Transform(_)) => {
                (n.inputs[0], Some(n.id))
            }
            Some(n) if n.attribute() && matches!(kind, Kind::LoadAttribute(_)) => {
                (n.inputs[0], None)
            }
            _ => (None, None),
        };
        let id = self.next_id;
        self.next_id += 1;
        let mut position = [0., 0.];
        let mut visible = true;
        let mut inputs = vec![];
        match &kind {
            Kind::Attribute(_) | Kind::LoadAttribute(_) | Kind::SaveAttribute(_) => {
                visible = false;
                inputs.push(selected);
                if let Some(parent) = selected.and_then(|id| self.get(id)) {
                    position = [
                        parent.position[0]
                            + if matches!(kind, Kind::SaveAttribute(_)) {
                                0.
                            } else {
                                COLUMN_STEP
                            },
                        parent.position[1] + ROW_STEP,
                    ];
                }
                while self.nodes.iter().any(|n| {
                    (n.position[0] - position[0]).abs() < 190.
                        && (n.position[1] - position[1]).abs() < 60.
                }) {
                    position[0] += COLUMN_STEP;
                }
            }
            Kind::Source(_) => {
                if !self.nodes.is_empty() {
                    let right = self
                        .nodes
                        .iter()
                        .map(|n| n.position[0])
                        .fold(f32::NEG_INFINITY, f32::max);
                    let top = self
                        .nodes
                        .iter()
                        .map(|n| n.position[1])
                        .fold(f32::INFINITY, f32::min);
                    position = [right + COLUMN_STEP, top];
                }
            }
            Kind::JoinMesh => {
                if let Some(bottom) = self
                    .nodes
                    .iter()
                    .max_by(|a, b| a.position[1].total_cmp(&b.position[1]))
                {
                    position = [bottom.position[0], bottom.position[1] + ROW_STEP];
                }
                let mut roots: Vec<_> = self.nodes.iter_mut().filter(|n| n.visible).collect();
                roots.sort_by(|a, b| a.position[0].total_cmp(&b.position[0]));
                if let (Some(left), Some(right)) = (roots.first(), roots.last()) {
                    position[0] = (left.position[0] + right.position[0]) * 0.5;
                }
                for root in roots {
                    root.visible = false;
                    inputs.push(Some(root.id));
                }
            }
            Kind::Transform(_) | Kind::Material(_) => {
                inputs.push(selected);
                if mask.is_some() {
                    inputs.push(mask);
                }
                if let Some(parent) = selected.and_then(|id| self.get(id)) {
                    let y = mask
                        .and_then(|id| self.get(id))
                        .map_or(parent.position[1], |m| {
                            m.position[1].max(parent.position[1])
                        })
                        + ROW_STEP;
                    position = [parent.position[0], y];
                    let shift = y - parent.position[1];
                    let downstream = self.downstream(parent.id);
                    visible = parent.visible
                        || !self
                            .nodes
                            .iter()
                            .any(|n| n.mesh() && n.inputs.contains(&selected));
                    for node in &mut self.nodes {
                        if Some(node.id) == selected {
                            node.visible = false;
                        } else if node.attribute() && node.inputs[0] == selected {
                            // Side branches stay bound to the mesh they captured.
                            continue;
                        } else if downstream.contains(&node.id) {
                            node.position[1] += shift;
                            for input in &mut node.inputs {
                                if *input == selected {
                                    *input = Some(id);
                                }
                            }
                        }
                    }
                } else if let Some(bottom) = self
                    .nodes
                    .iter()
                    .max_by(|a, b| a.position[1].total_cmp(&b.position[1]))
                {
                    position = [bottom.position[0], bottom.position[1] + ROW_STEP];
                }
            }
        }
        let mut node = Node::new(id, kind, position, inputs, visible);
        node.name = self.unique_name(&node.name, None);
        self.nodes.push(node);
        id
    }
}
