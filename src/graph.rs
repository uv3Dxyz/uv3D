mod cache;
mod subset;
mod transfer;

use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::geometry::{Primitive, Tube};
use crate::modeling::{
    Bevel, BridgeEdgeLoops, Delete, Dissolve, Extrude, Fill, GridFill, Inset, LoopCut, MAX_CUTS,
    MAX_LEVELS, MAX_SEGMENTS, Merge, ModelCache, PokeFaces, Solidify, Subdivision,
    TriangulateFaces, TrisToQuads,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) obj: Option<Arc<crate::obj::ObjTopology>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Element {
    #[default]
    Vertex,
    Edge,
    Face,
}

impl Element {
    pub const ALL: [Self; 3] = [Self::Vertex, Self::Edge, Self::Face];

    pub fn attribute_name(self) -> &'static str {
        match self {
            Self::Vertex => "Vertex Attribute",
            Self::Edge => "Edge Attribute",
            Self::Face => "Face Attribute",
        }
    }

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

#[derive(Clone, Debug, Default)]
pub struct SelectionPart {
    pub elements: Arc<[u32]>,
    pub vertices: Arc<[u32]>,
    // Parallel to elements and vertices respectively. Empty means all ones,
    // so Boolean masks need no additional per-element storage.
    pub values: Arc<[f32]>,
    pub weights: Arc<[f32]>,
    pub islands: Arc<[Island]>,
}

fn same_buffer<T: PartialEq>(a: &Arc<[T]>, b: &Arc<[T]>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

impl PartialEq for SelectionPart {
    fn eq(&self, other: &Self) -> bool {
        same_buffer(&self.elements, &other.elements)
            && same_buffer(&self.vertices, &other.vertices)
            && same_buffer(&self.values, &other.values)
            && same_buffer(&self.weights, &other.weights)
            && same_buffer(&self.islands, &other.islands)
    }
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

#[derive(Clone, Debug)]
pub struct Deformation {
    pub vertices: Arc<[u32]>,
    pub weights: Arc<[f32]>,
    pub matrix: Mat4,
    // Apply Subset writes absolute part-local coordinates. Keeping these
    // in the edit stack preserves the original primitive and element IDs.
    pub positions: Arc<[[f32; 3]]>,
    radius: f32,
    same_layer: bool,
}

impl Deformation {
    pub(crate) fn replace(vertices: Vec<u32>, positions: Vec<[f32; 3]>) -> Self {
        let radius = positions
            .iter()
            .map(|&p| Vec3::from(p).length_squared())
            .fold(0., f32::max)
            .sqrt();
        Self {
            vertices: vertices.into(),
            weights: Arc::default(),
            matrix: Mat4::IDENTITY,
            positions: positions.into(),
            radius,
            same_layer: false,
        }
    }
}

impl PartialEq for Deformation {
    fn eq(&self, other: &Self) -> bool {
        self.matrix == other.matrix
            && self.same_layer == other.same_layer
            && same_buffer(&self.positions, &other.positions)
            && same_buffer(&self.vertices, &other.vertices)
            && same_buffer(&self.weights, &other.weights)
    }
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

#[derive(Clone)]
enum Layer<'a> {
    Transform(Transform, Option<Cow<'a, Attribute>>),
    Model(&'a Node, usize, Option<Cow<'a, Attribute>>),
}

enum Evaluation<'a> {
    Topology,
    Full(&'a [(NodeId, Transform)]),
}

impl MeshKey {
    pub fn shape(&self) -> Result<Primitive, &'static str> {
        if let Some(topology) = &self.obj {
            return Ok(Primitive::Obj(Some(
                crate::obj::ObjMesh::topology_only(topology.clone()).into(),
            )));
        }
        Primitive::from_resolution(self.resolution)
    }
}

impl Part {
    pub fn new(
        owner: NodeId,
        source: NodeId,
        slots: Vec<usize>,
        shape: Primitive,
        material: Material,
    ) -> Self {
        let obj = match &shape {
            Primitive::Obj(Some(data)) => Some(data.topology.clone()),
            _ => None,
        };
        let resolution = match shape {
            Primitive::Obj(_) | Primitive::Cube { .. } => (0, 0),
            Primitive::Tube(tube) => (tube.segments, tube.sides),
        };
        Self {
            owner,
            key: MeshKey {
                source,
                slots,
                resolution,
                obj,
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
                ..self.key.clone()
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
                    positions: Arc::default(),
                    radius: 0.,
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
                    positions: Arc::default(),
                    radius: 0.,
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
        let nonempty = self.parts.iter().filter(|part| part.shape.counts().0 > 0);
        let mut spheres = nonempty.map(|part| {
            if let Primitive::Obj(Some(data)) = &part.shape
                && part.deformations.is_empty()
            {
                let (center, radius) = data.bounds();
                return (
                    part.model.transform_point3(center),
                    radius * stretch(part.model),
                );
            }
            let center = part.model.transform_point3(Vec3::ZERO);
            let scale = stretch(part.model);
            let mut radius = part.shape.radius();
            let mut input = radius;
            for op in &part.deformations {
                if !op.positions.is_empty() {
                    radius = radius.max(op.radius);
                    continue;
                }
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

// Older projects stored just a path or loaded payload. Resolve their domain
// from the connected attribute or embedded file after the graph is validated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredFile<T>")]
pub struct AttributeFileNode<T> {
    pub domain: Option<Element>,
    pub file: Option<T>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredFile<T> {
    Typed { domain: Element, file: Option<T> },
    Legacy(Option<T>),
}

impl<T> From<StoredFile<T>> for AttributeFileNode<T> {
    fn from(value: StoredFile<T>) -> Self {
        match value {
            StoredFile::Typed { domain, file } => Self {
                domain: Some(domain),
                file,
            },
            StoredFile::Legacy(file) => Self { domain: None, file },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Smooth {
    pub iterations: u32,
    pub strength: f32,
}

impl Smooth {
    pub const MAX_ITERATIONS: u32 = 1000;
}

impl Default for Smooth {
    fn default() -> Self {
        Self {
            iterations: 1,
            strength: 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MathOperation {
    #[default]
    Add,
    Subtract,
    Multiply,
    Divide,
    Minimum,
    Maximum,
}

impl MathOperation {
    pub const ALL: [Self; 6] = [
        Self::Add,
        Self::Subtract,
        Self::Multiply,
        Self::Divide,
        Self::Minimum,
        Self::Maximum,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Multiply => "Multiply",
            Self::Divide => "Divide",
            Self::Minimum => "Minimum",
            Self::Maximum => "Maximum",
        }
    }

    pub fn apply(self, a: f32, b: f32) -> f32 {
        match self {
            Self::Add => a + b,
            Self::Subtract => a - b,
            Self::Multiply => a * b,
            Self::Divide if b == 0. => 0.,
            Self::Divide => a / b,
            Self::Minimum => a.min(b),
            Self::Maximum => a.max(b),
        }
        .clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredMath")]
pub struct MathSettings {
    pub operation: MathOperation,
    pub values: [f32; 2],
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredMath {
    WithValues {
        operation: MathOperation,
        values: [f32; 2],
    },
    Legacy(MathOperation),
}

impl From<StoredMath> for MathSettings {
    fn from(value: StoredMath) -> Self {
        match value {
            StoredMath::WithValues { operation, values } => Self { operation, values },
            StoredMath::Legacy(operation) => operation.into(),
        }
    }
}

impl From<MathOperation> for MathSettings {
    fn from(operation: MathOperation) -> Self {
        Self {
            operation,
            ..Self::default()
        }
    }
}

pub enum FilterOutput<'a> {
    Weights(Cow<'a, Attribute>),
    Constant(f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Source(Primitive),
    Transform(Transform),
    Material(Material),
    JoinMesh,
    Subset,
    ApplySubset(crate::modeling::SharedVertices),
    SurfaceDeform(crate::modeling::SurfaceDeform),
    Subdivision(Subdivision),
    LoopCut(LoopCut),
    Extrude(Extrude),
    Inset(Inset),
    Bevel(Bevel),
    Delete(Delete),
    Dissolve(Dissolve),
    Merge(Merge),
    Fill(Fill),
    GridFill(GridFill),
    TriangulateFaces(TriangulateFaces),
    TrisToQuads(TrisToQuads),
    PokeFaces(PokeFaces),
    Solidify(Solidify),
    BridgeEdgeLoops(BridgeEdgeLoops),
    Attribute(Attribute),
    GetAttribute(Option<NodeId>),
    SaveAttribute(AttributeFileNode<PathBuf>),
    SaveObj(Option<PathBuf>),
    LoadAttribute(AttributeFileNode<LoadedAttribute>),
    SmoothAttribute(Smooth),
    ConvertAttribute(Element),
    AttributeMath(MathSettings),
    InvertAttribute,
    RemapAttribute(crate::curve::Curve),
}

impl Kind {
    fn allows_repeated_inputs(&self) -> bool {
        matches!(self, Self::AttributeMath(_) | Self::SurfaceDeform(_))
    }

    pub fn transfers_attributes(&self) -> bool {
        matches!(self, Self::Subdivision(_) | Self::JoinMesh)
            || (self.masked_modifier() && !matches!(self, Self::Transform(_)))
    }

    pub fn mask_domain(&self) -> Option<Element> {
        match self {
            Self::LoopCut(_) | Self::BridgeEdgeLoops(_) | Self::GridFill(_) => Some(Element::Edge),
            Self::TriangulateFaces(_)
            | Self::TrisToQuads(_)
            | Self::PokeFaces(_)
            | Self::Solidify(_)
            | Self::Subset
            | Self::ApplySubset(_) => Some(Element::Face),
            _ => None,
        }
    }

    // Parameter edits can replace the selected face IDs on these modifiers.
    pub fn tracks_face_selection(&self) -> bool {
        matches!(
            self,
            Self::GridFill(_)
                | Self::BridgeEdgeLoops(_)
                | Self::TriangulateFaces(_)
                | Self::TrisToQuads(_)
        )
    }

    pub fn masked_modifier(&self) -> bool {
        matches!(
            self,
            Self::Transform(_)
                | Self::Subset
                | Self::Extrude(_)
                | Self::Inset(_)
                | Self::Bevel(_)
                | Self::Delete(_)
                | Self::Dissolve(_)
                | Self::Merge(_)
                | Self::Fill(_)
                | Self::GridFill(_)
                | Self::TriangulateFaces(_)
                | Self::TrisToQuads(_)
                | Self::PokeFaces(_)
                | Self::Solidify(_)
                | Self::BridgeEdgeLoops(_)
                | Self::LoopCut(_)
        )
    }

    pub fn sink(&self) -> bool {
        matches!(self, Self::SaveAttribute(_) | Self::SaveObj(_))
    }

    pub fn attribute_filter(&self) -> bool {
        matches!(
            self,
            Self::GetAttribute(_)
                | Self::SmoothAttribute(_)
                | Self::ConvertAttribute(_)
                | Self::AttributeMath(_)
                | Self::InvertAttribute
                | Self::RemapAttribute(_)
        )
    }

    pub fn attribute(domain: Element) -> Self {
        Self::Attribute(Attribute {
            domain,
            ..Default::default()
        })
    }

    pub fn save(domain: Element) -> Self {
        Self::SaveAttribute(AttributeFileNode {
            domain: Some(domain),
            file: None,
        })
    }

    pub fn load(domain: Element) -> Self {
        Self::LoadAttribute(AttributeFileNode {
            domain: Some(domain),
            file: None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Source(Primitive::Obj(_)) => "Load OBJ",
            Self::SaveObj(_) => "Save OBJ",
            Self::Attribute(a) => a.domain.attribute_name(),
            Self::GetAttribute(_) => "Get Attribute",
            Self::SaveAttribute(n) => match n.domain.unwrap_or_default() {
                Element::Vertex => "Save Vertex Attribute",
                Element::Edge => "Save Edge Attribute",
                Element::Face => "Save Face Attribute",
            },
            Self::LoadAttribute(n) => match n.domain.unwrap_or_default() {
                Element::Vertex => "Load Vertex Attribute",
                Element::Edge => "Load Edge Attribute",
                Element::Face => "Load Face Attribute",
            },
            Self::SmoothAttribute(_) => "Smooth Attribute",
            Self::ConvertAttribute(_) => "Convert Attribute",
            Self::AttributeMath(_) => "Attribute Math",
            Self::InvertAttribute => "Invert Attribute",
            Self::RemapAttribute(_) => "Remap Attribute",
            Self::Source(Primitive::Tube(tube)) if tube.q == 0 => "Torus",
            Self::Source(Primitive::Tube(_)) => "Torus Knot",
            Self::Source(Primitive::Cube { .. }) => "Cube",
            Self::Transform(_) => "Transform",
            Self::Material(_) => "Material",
            Self::JoinMesh => "Join Mesh",
            Self::Subset => "Subset",
            Self::ApplySubset(_) => "Apply Subset",
            Self::SurfaceDeform(_) => "Surface Deform",
            Self::Subdivision(_) => "Subdivision",
            Self::LoopCut(_) => "Loop Cut",
            Self::Extrude(_) => "Extrude",
            Self::Inset(_) => "Inset",
            Self::Bevel(_) => "Bevel",
            Self::Delete(_) => "Delete",
            Self::Dissolve(_) => "Dissolve",
            Self::Merge(_) => "Merge",
            Self::Fill(_) => "Fill",
            Self::GridFill(_) => "Grid Fill",
            Self::TriangulateFaces(_) => "Triangulate Faces",
            Self::TrisToQuads(_) => "Tris to Quads",
            Self::PokeFaces(_) => "Poke Faces",
            Self::Solidify(_) => "Solidify",
            Self::BridgeEdgeLoops(_) => "Bridge Edge Loops",
        }
    }

    pub fn reset(&self) -> Self {
        match self {
            Self::Source(Primitive::Tube(tube)) => Self::Source(Primitive::Tube(tube.defaults())),
            Self::Source(Primitive::Cube { .. }) => Self::Source(Primitive::CUBE),
            Self::Transform(_) => Self::Transform(Transform::default()),
            Self::Subdivision(_) => Self::Subdivision(Default::default()),
            Self::LoopCut(_) => Self::LoopCut(Default::default()),
            Self::Extrude(_) => Self::Extrude(Default::default()),
            Self::Inset(_) => Self::Inset(Default::default()),
            Self::Bevel(_) => Self::Bevel(Default::default()),
            Self::Delete(_) => Self::Delete(Default::default()),
            Self::Dissolve(_) => Self::Dissolve(Default::default()),
            Self::Merge(_) => Self::Merge(Default::default()),
            Self::Fill(_) => Self::Fill(Default::default()),
            Self::GridFill(_) => Self::GridFill(Default::default()),
            Self::TriangulateFaces(_) => Self::TriangulateFaces(Default::default()),
            Self::TrisToQuads(_) => Self::TrisToQuads(Default::default()),
            Self::PokeFaces(_) => Self::PokeFaces(Default::default()),
            Self::Solidify(_) => Self::Solidify(Default::default()),
            Self::ApplySubset(_) => Self::ApplySubset(Default::default()),
            Self::SurfaceDeform(_) => Self::SurfaceDeform(Default::default()),
            Self::BridgeEdgeLoops(_) => Self::BridgeEdgeLoops(Default::default()),
            Self::Material(_) => Self::Material(Material::default()),
            Self::SmoothAttribute(_) => Self::SmoothAttribute(Smooth::default()),
            Self::GetAttribute(_) => Self::GetAttribute(None),
            Self::ConvertAttribute(_) => Self::ConvertAttribute(Element::default()),
            Self::AttributeMath(_) => Self::AttributeMath(Default::default()),
            Self::RemapAttribute(_) => Self::RemapAttribute(Default::default()),
            Self::InvertAttribute => Self::InvertAttribute,
            Self::JoinMesh
            | Self::Subset
            | Self::SaveObj(_)
            | Self::Source(Primitive::Obj(_))
            | Self::Attribute(_)
            | Self::SaveAttribute(_)
            | Self::LoadAttribute(_) => self.clone(),
        }
    }

    pub fn attribute_data(&self) -> Option<&Attribute> {
        match self {
            Self::Attribute(a) => Some(a),
            Self::LoadAttribute(n) => n.file.as_ref().map(|loaded| &loaded.data),
            _ => None,
        }
    }

    fn attribute_data_mut(&mut self) -> Option<&mut Attribute> {
        match self {
            Self::Attribute(a) => Some(a),
            Self::LoadAttribute(n) => n.file.as_mut().map(|loaded| &mut loaded.data),
            _ => None,
        }
    }
}

pub type NodeId = u64;
const ROW_STEP: f32 = 80.;
const COLUMN_STEP: f32 = 220.;

// Named outputs have wire IDs in the same namespace as ordinary outputs.
// The saved name/domain can still resolve a joined field if its first
// contributing branch is disconnected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttributeOutput {
    pub id: NodeId,
    pub member: NodeId,
    pub name: String,
    pub domain: Element,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Connection {
    pub from: NodeId,
    pub to: NodeId,
    pub index: usize,
    pub group: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    pub kind: Kind,
    pub position: [f32; 2],
    pub inputs: Vec<Option<NodeId>>,
    // Independent of the selection mask. A wire carries one attribute or
    // the collection from an earlier topology operation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<NodeId>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attribute_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<AttributeOutput>,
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
            attributes: Vec::new(),
            attribute_name: String::new(),
            outputs: Vec::new(),
            visible,
        };
        node.update_sockets();
        node
    }

    // A group exposes one socket for all its links. Keep the underlying slots
    // stable: saved attributes identify joined mesh parts by their slot paths.
    pub fn group_input(&self) -> bool {
        matches!(self.kind, Kind::JoinMesh)
    }

    pub fn input_socket_count(&self) -> usize {
        let base = if self.group_input() {
            1
        } else {
            self.inputs.len()
        };
        base + usize::from(self.kind.transfers_attributes())
    }

    fn input_slot(&self, socket: usize) -> Option<usize> {
        if socket >= self.input_socket_count() || self.attribute_group(socket) {
            None
        } else if self.group_input() {
            self.inputs.iter().position(Option::is_none)
        } else {
            Some(socket)
        }
    }

    pub fn attribute_group(&self, socket: usize) -> bool {
        self.kind.transfers_attributes() && socket == self.input_socket_count() - 1
    }

    pub fn links(&self) -> impl Iterator<Item = Connection> + '_ {
        self.inputs
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                id.map(|from| Connection {
                    from,
                    to: self.id,
                    index,
                    group: false,
                })
            })
            .chain(
                self.attributes
                    .iter()
                    .enumerate()
                    .map(|(index, &from)| Connection {
                        from,
                        to: self.id,
                        index,
                        group: true,
                    }),
            )
    }

    pub fn link_socket(&self, link: Connection) -> usize {
        if link.group {
            self.input_socket_count() - 1
        } else if self.group_input() {
            0
        } else {
            link.index
        }
    }

    pub fn uses(&self, id: NodeId) -> bool {
        self.inputs.contains(&Some(id)) || self.attributes.contains(&id)
    }

    pub fn field_name(&self) -> &str {
        let name = self.attribute_name.trim();
        if name.is_empty() { &self.name } else { name }
    }

    fn update_sockets(&mut self) {
        if self.kind.masked_modifier() || matches!(self.kind, Kind::AttributeMath(_)) {
            self.inputs.resize(2, None);
        }
        if self.group_input() {
            // Preserve the project format and leave a free slot for the next link.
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
        self.kind.attribute_filter()
            || matches!(self.kind, Kind::Attribute(_) | Kind::LoadAttribute(_))
    }

    pub fn mesh(&self) -> bool {
        !self.attribute() && !self.kind.sink()
    }

    // The deformation preserves the third mesh's topology and local axes.
    pub fn primary_input(&self) -> Option<NodeId> {
        let index = if matches!(self.kind, Kind::SurfaceDeform(_)) {
            2
        } else {
            0
        };
        self.inputs.get(index).copied().flatten()
    }

    pub fn mask_input(&self, slot: usize) -> bool {
        self.kind.attribute_filter()
            || (matches!(self.kind, Kind::ApplySubset(_)) && slot == 2)
            || (self.kind.masked_modifier() && slot == 1)
            || (matches!(self.kind, Kind::SaveAttribute(_)) && slot == 0)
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

#[derive(Debug, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    next_id: NodeId,
    #[serde(skip)]
    filters: cache::FilterCache,
    #[serde(skip)]
    pub(crate) models: ModelCache,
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
            filters: Default::default(),
            models: Default::default(),
        }
    }
}

impl Graph {
    pub fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            next_id: 1,
            filters: Default::default(),
            models: Default::default(),
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let mut by_id: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        if by_id.len() != self.nodes.len() {
            return Err("Duplicate node ID.");
        }
        for (index, node) in self.nodes.iter().enumerate() {
            if node.attribute_name.contains(['\n', '\r'])
                || (!node.attribute_name.is_empty() && !node.attribute())
            {
                return Err("Invalid attribute name.");
            }
            for output in &node.outputs {
                if !node.kind.transfers_attributes()
                    || !(1..self.next_id).contains(&output.member)
                    || output.member == output.id
                    || output.name.trim().is_empty()
                    || output.name.contains(['\n', '\r'])
                    || by_id.insert(output.id, index).is_some()
                {
                    return Err("Invalid named output.");
                }
            }
        }
        if self.next_id == NodeId::MAX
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
                Kind::SaveObj(_) => slots == 1 && !node.visible,
                Kind::Source(ref shape) => {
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
                Kind::Subdivision(s) => slots == 1 && s.levels <= MAX_LEVELS,
                // Version 1 projects originally stored only the mesh socket.
                Kind::LoopCut(c) => (1..=2).contains(&slots) && c.valid(),
                Kind::Extrude(e) => slots == 2 && e.distance.is_finite(),
                Kind::Inset(i) => {
                    slots == 2
                        && i.thickness.is_finite()
                        && i.thickness >= 0.
                        && i.depth.is_finite()
                }
                Kind::Bevel(b) => {
                    slots == 2
                        && b.width.is_finite()
                        && b.width >= 0.
                        && (1..=MAX_SEGMENTS).contains(&b.segments)
                }
                Kind::Delete(_) | Kind::Fill(_) | Kind::GridFill(_) | Kind::TriangulateFaces(_) => {
                    slots == 2
                }
                Kind::PokeFaces(p) => slots == 2 && (-1000.0..=1000.).contains(&p.offset),
                Kind::Solidify(s) => {
                    slots == 2 && s.thickness.is_finite() && (-1.0..=1.).contains(&s.offset)
                }
                Kind::TrisToQuads(q) => {
                    slots == 2
                        && (0.0..=180.).contains(&q.face_angle)
                        && (0.0..=90.).contains(&q.shape_angle)
                }
                Kind::BridgeEdgeLoops(b) => slots == 2 && b.cuts <= MAX_CUTS,
                Kind::Dissolve(d) => slots == 2 && (0.0..=180.).contains(&d.angle),
                Kind::Merge(ref m) => {
                    slots == 2
                        && m.distance.is_finite()
                        && m.distance >= 0.
                        && m.cursor.iter().all(|v| v.is_finite())
                }
                Kind::JoinMesh => slots >= 2 && node.inputs.contains(&None),
                Kind::Subset => slots == 2,
                Kind::ApplySubset(_) => slots == 3,
                Kind::SurfaceDeform(s) => slots == 3 && s.valid(),
                Kind::SmoothAttribute(s) => {
                    slots == 1
                        && !node.visible
                        && (1..=Smooth::MAX_ITERATIONS).contains(&s.iterations)
                        && (0.0..=1.0).contains(&s.strength)
                }
                Kind::LoadAttribute(ref n) => {
                    slots == 1
                        && !node.visible
                        && n.file.as_ref().is_none_or(|loaded| {
                            n.domain.is_none_or(|domain| domain == loaded.data.domain)
                        })
                }
                Kind::AttributeMath(settings) => {
                    slots == 2 && !node.visible && settings.values.iter().all(|n| n.is_finite())
                }
                Kind::GetAttribute(_) => slots == 1 && !node.visible,
                Kind::RemapAttribute(ref curve) => slots == 1 && !node.visible && curve.valid(),
                Kind::InvertAttribute => slots == 1 && !node.visible,
                Kind::Attribute(_) | Kind::SaveAttribute(_) | Kind::ConvertAttribute(_) => {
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
                let named = source.id != *id;
                let compatible = if matches!(node.kind, Kind::GetAttribute(_)) {
                    !named && source.kind.transfers_attributes()
                } else {
                    node.mask_input(slot) == (named || source.attribute())
                };
                if (!seen.insert(id) && !node.kind.allows_repeated_inputs())
                    || source.kind.sink()
                    || !compatible
                {
                    return Err("Invalid node connection.");
                }
                consumers[from].push(i);
                incoming[i] += 1;
            }
            seen.clear();
            for id in &node.attributes {
                let &from = by_id.get(id).ok_or("Missing attribute group source.")?;
                let source = &self.nodes[from];
                if !node.kind.transfers_attributes()
                    || !seen.insert(id)
                    || !(source.attribute() || source.kind.transfers_attributes())
                {
                    return Err("Invalid attribute group connection.");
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

    pub fn normalize_after_load(&mut self) {
        // A legacy save node inherits the domain of its old source. An
        // unloaded legacy file node has no domain information and uses Vertex.
        for node in &mut self.nodes {
            if matches!(node.kind, Kind::LoopCut(_)) {
                node.update_sockets();
            }
            if let Kind::LoadAttribute(load) = &mut node.kind
                && load.domain.is_none()
            {
                load.domain = Some(
                    load.file
                        .as_ref()
                        .map_or(Element::Vertex, |f| f.data.domain),
                );
            }
        }
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if let Kind::SaveAttribute(save) = &node.kind
                && save.domain.is_none()
            {
                let domain = node.inputs[0]
                    .and_then(|id| self.attribute_domain(id))
                    .unwrap_or_default();
                if let Kind::SaveAttribute(save) = &mut self.nodes[i].kind {
                    save.domain = Some(domain);
                }
            }
        }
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
                if node.attribute() {
                    self.sync_field_name(id);
                }
            }
        }
    }

    pub fn attribute(&self, id: NodeId) -> Option<&Attribute> {
        self.get(id)?.kind.attribute_data()
    }

    pub fn attribute_mut(&mut self, id: NodeId) -> Option<&mut Attribute> {
        self.get_mut(id)?.kind.attribute_data_mut()
    }

    // Constants have no topology. Follow the first mesh-backed branch,
    // respecting conversions along that branch even if A is a number.
    fn attribute_context(&self, id: NodeId) -> Option<(Option<NodeId>, Element)> {
        let mut pending = vec![(id, None, None)];
        let mut seen = HashSet::new();
        while let Some((id, target, mesh)) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = self.get(id) else {
                let (owner, output) = self.output(id)?;
                return Some((mesh.or(Some(owner.id)), target.unwrap_or(output.domain)));
            };
            let target = match &node.kind {
                Kind::GetAttribute(_) => {
                    if let Ok((modifier, source)) = self.attribute_choice(node) {
                        pending.push((source, target, mesh.or(Some(modifier))));
                    }
                    continue;
                }
                Kind::Attribute(a) => {
                    return Some((mesh.or(node.inputs[0]), target.unwrap_or(a.domain)));
                }
                Kind::LoadAttribute(load) => {
                    return Some((mesh.or(node.inputs[0]), target.or(load.domain)?));
                }
                Kind::ConvertAttribute(domain) => target.or(Some(*domain)),
                kind if kind.attribute_filter() => target,
                _ => continue,
            };
            pending.extend(
                node.inputs
                    .iter()
                    .rev()
                    .flatten()
                    .map(|&id| (id, target, mesh)),
            );
        }
        None
    }

    pub fn attribute_domain(&self, id: NodeId) -> Option<Element> {
        self.attribute_context(id).map(|(_, domain)| domain)
    }

    pub fn attribute_mesh(&self, id: NodeId) -> Option<NodeId> {
        self.attribute_context(id)?.0
    }

    pub fn evaluated_attribute(&self, id: NodeId) -> Result<Cow<'_, Attribute>, &'static str> {
        match self.filter_output(id)? {
            FilterOutput::Weights(data) => Ok(data),
            FilterOutput::Constant(_) => {
                Err("Connect a mesh attribute to give the value a domain.")
            }
        }
    }

    // Visit shared dependencies once. Fold scalar-only branches before
    // building any per-element buffers for the mesh-backed nodes.
    pub fn filter_output(&self, id: NodeId) -> Result<FilterOutput<'_>, &'static str> {
        let Some(root) = self.get(id) else {
            let (owner, output) = self.output(id).ok_or("Missing attribute.")?;
            if let Some(data) = self.filters.get(self, id) {
                return Ok(FilterOutput::Weights(Cow::Owned(data)));
            }
            let data = self.read_output(owner, output)?;
            self.filters.store(self, id, &data);
            return Ok(FilterOutput::Weights(Cow::Owned(data)));
        };
        if !root.kind.attribute_filter() {
            return root
                .kind
                .attribute_data()
                .map(|a| FilterOutput::Weights(Cow::Borrowed(a)))
                .ok_or("Load an attribute file first.");
        }
        if let Some(data) = self.filters.get(self, id) {
            return Ok(FilterOutput::Weights(Cow::Owned(data)));
        }
        if matches!(root.kind, Kind::GetAttribute(_)) {
            let data = self.read_attribute(root)?;
            self.filters.store(self, id, &data);
            return Ok(FilterOutput::Weights(Cow::Owned(data)));
        }
        let mut order = Vec::new();
        let mut transferred = HashMap::new();
        let mut domains = HashMap::new();
        let mut constants = HashMap::new();
        let mut pending = vec![(root.id, false)];
        let mut mesh = None;
        while let Some((wire, visited)) = pending.pop() {
            if domains.contains_key(&wire) || constants.contains_key(&wire) {
                continue;
            }
            let current = self.get(wire);
            if current.is_none_or(|n| matches!(n.kind, Kind::GetAttribute(_))) {
                let data = self.evaluated_attribute(wire)?.into_owned();
                let source = self
                    .attribute_mesh(wire)
                    .ok_or("Connect the attributes output.")?;
                if !self.same_topology(*mesh.get_or_insert(source), source) {
                    return Err("A and B need attributes from the same mesh.");
                }
                domains.insert(wire, data.domain);
                // Feed a computed member to the ordinary filter evaluator
                // as a leaf. The weight arrays stay shared.
                let leaf = Node::new(
                    wire,
                    Kind::Attribute(data),
                    [0., 0.],
                    vec![Some(source)],
                    false,
                );
                transferred.insert(wire, leaf);
                order.push(wire);
                continue;
            }
            let node = current.unwrap();
            if node.kind.attribute_filter() && !visited {
                pending.push((node.id, true));
                for wire in node.inputs.iter().rev() {
                    if wire.is_none() && matches!(node.kind, Kind::AttributeMath(_)) {
                        continue;
                    }
                    let source = wire.ok_or("Connect an attribute to the orange input.")?;
                    pending.push((source, false));
                }
                continue;
            }
            let domain = if node.kind.attribute_filter() {
                let mut inputs = node
                    .inputs
                    .iter()
                    .flatten()
                    .filter_map(|id| domains.get(id).copied());
                let Some(first) = inputs.next() else {
                    let constant = |slot: usize| node.inputs[slot].map(|id| constants[&id]);
                    let value = match &node.kind {
                        Kind::AttributeMath(s) => s.operation.apply(
                            constant(0).unwrap_or(s.values[0]),
                            constant(1).unwrap_or(s.values[1]),
                        ),
                        Kind::InvertAttribute => 1. - constant(0).unwrap(),
                        Kind::RemapAttribute(curve) => curve.apply(constant(0).unwrap()),
                        _ => constant(0).unwrap(),
                    };
                    constants.insert(node.id, value);
                    continue;
                };
                if inputs.any(|d| d != first) {
                    return Err(
                        "A and B need the same domain. Use Convert Attribute on one input.",
                    );
                }
                if let Kind::ConvertAttribute(target) = node.kind {
                    target
                } else {
                    first
                }
            } else {
                let data = node
                    .kind
                    .attribute_data()
                    .ok_or("Load an attribute file first.")?;
                let source = node.inputs[0].ok_or("Connect a mesh to the source attribute.")?;
                let primary = *mesh.get_or_insert(source);
                if !self.same_topology(primary, source) {
                    return Err("A and B need attributes from the same mesh.");
                }
                data.domain
            };
            domains.insert(node.id, domain);
            order.push(node.id);
        }

        if let Some(&value) = constants.get(&id) {
            return Ok(FilterOutput::Constant(value));
        }
        let input = mesh.unwrap();
        let order: Vec<_> = order
            .into_iter()
            .map(|id| transferred.get(&id).or_else(|| self.get(id)).unwrap())
            .collect();
        let primary = order[0].kind.attribute_data().unwrap();
        let mut scene = Scene::default();
        let evaluation = if primary.individual_pivot.is_some() {
            Evaluation::Full(&[])
        } else {
            Evaluation::Topology
        };
        self.append(input, &mut scene, evaluation);
        let data = primary.filtered(&scene, input, &order, &domains, &constants);
        self.filters.store(self, id, &data);
        Ok(FilterOutput::Weights(Cow::Owned(data)))
    }

    // Attribute editing borrows the input geometry. Only the pick owner changes,
    // so the mesh keys still match the original input and downstream masks.
    pub fn attribute_preview(&self, id: NodeId) -> Scene {
        let Some(input) = self.attribute_mesh(id) else {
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
        self.append(id, &mut scene, Evaluation::Full(&[]));
        scene
    }

    // Editing a hidden upstream node temporarily previews just its output.
    pub fn viewport_scene(&self, edit: Option<NodeId>, preview: &[(NodeId, Transform)]) -> Scene {
        let mut scene = Scene::default();
        match edit.and_then(|id| self.get(id)) {
            Some(node) if node.attribute() => return self.attribute_preview(node.id),
            Some(node) if !node.visible => {
                self.append(node.id, &mut scene, Evaluation::Full(preview))
            }
            _ => {
                for node in self.nodes.iter().filter(|n| n.visible) {
                    self.append(node.id, &mut scene, Evaluation::Full(preview));
                }
            }
        }
        scene
    }

    // The gizmo only needs the rotation up to the nearest join. Avoid
    // evaluating whole mesh branches or building masked deformations for it.
    pub fn input_orientation(&self, node: &Node) -> Quat {
        let mut layers = Vec::new();
        let mut source = node.primary_input();
        while let Some(input) = source.and_then(|id| self.get(id)) {
            match input.kind {
                Kind::Transform(t) if input.inputs[1].is_none() => layers.push(t),
                Kind::Transform(_)
                | Kind::Material(_)
                | Kind::Subset
                | Kind::ApplySubset(_)
                | Kind::SurfaceDeform(_)
                | Kind::Subdivision(_)
                | Kind::LoopCut(_)
                | Kind::Extrude(_)
                | Kind::Inset(_)
                | Kind::Bevel(_)
                | Kind::Delete(_)
                | Kind::Dissolve(_)
                | Kind::Fill(_)
                | Kind::GridFill(_)
                | Kind::TriangulateFaces(_)
                | Kind::TrisToQuads(_)
                | Kind::PokeFaces(_)
                | Kind::Solidify(_)
                | Kind::BridgeEdgeLoops(_)
                | Kind::Merge(_) => {}
                _ => break,
            }
            source = input.primary_input();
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
                Kind::Source(_)
                | Kind::JoinMesh
                | Kind::Subset
                | Kind::Subdivision(_)
                | Kind::LoopCut(_)
                | Kind::Extrude(_)
                | Kind::Inset(_)
                | Kind::Bevel(_)
                | Kind::Delete(_)
                | Kind::Dissolve(_)
                | Kind::Fill(_)
                | Kind::GridFill(_)
                | Kind::TriangulateFaces(_)
                | Kind::TrisToQuads(_)
                | Kind::PokeFaces(_)
                | Kind::Solidify(_)
                | Kind::BridgeEdgeLoops(_)
                | Kind::Merge(_) => {
                    return Some(id);
                }
                Kind::Transform(_)
                | Kind::Material(_)
                | Kind::ApplySubset(_)
                | Kind::SurfaceDeform(_) => id = node.primary_input()?,
                Kind::GetAttribute(_)
                | Kind::Attribute(_)
                | Kind::LoadAttribute(_)
                | Kind::SaveAttribute(_)
                | Kind::SaveObj(_)
                | Kind::SmoothAttribute(_)
                | Kind::ConvertAttribute(_)
                | Kind::InvertAttribute
                | Kind::RemapAttribute(_)
                | Kind::AttributeMath(_) => {
                    return None;
                }
            }
        }
    }

    fn same_topology(&self, a: NodeId, b: NodeId) -> bool {
        a == b
            || self
                .topology(a)
                .is_some_and(|id| self.topology(b) == Some(id))
    }

    // An unconnected mask socket means the whole mesh. An invalid connected
    // mask must leave geometry unchanged, even if its mesh wire is missing.
    pub fn transform_mask(&self, node: &Node) -> Result<Option<Cow<'_, Attribute>>, &'static str> {
        self.modifier_mask(node)
    }

    pub fn modifier_mask(&self, node: &Node) -> Result<Option<Cow<'_, Attribute>>, &'static str> {
        let (geometry, mask_id) = match node.inputs.as_slice() {
            [geometry, _, Some(mask)] if matches!(node.kind, Kind::ApplySubset(_)) => {
                (geometry, mask)
            }
            [geometry, Some(mask)] if node.kind.masked_modifier() => (geometry, mask),
            _ if matches!(node.kind, Kind::Subset | Kind::ApplySubset(_)) => {
                return Err("Connect a Face Attribute to select the subset.");
            }
            _ => return Ok(None),
        };
        let target = geometry.ok_or("Connect a mesh to the geometry input.")?;
        let attribute = match self.filter_output(*mask_id)? {
            FilterOutput::Weights(data) => {
                let source = self
                    .attribute_mesh(*mask_id)
                    .ok_or("Connect a mesh to the Attribute node.")?;
                if !self.same_topology(source, target) {
                    return Err("Attribute and modifier need the same mesh.");
                }
                data
            }
            FilterOutput::Constant(value) => {
                if !matches!(node.kind, Kind::Transform(_)) {
                    return Err("Connect a mesh attribute to give the mask a domain.");
                }
                let mut scene = Scene::default();
                self.append(target, &mut scene, Evaluation::Topology);
                Cow::Owned(Attribute::uniform(&scene, target, value))
            }
        };
        if matches!(node.kind, Kind::LoopCut(_)) && attribute.domain != Element::Edge {
            return Err("Loop Cut needs an Edge Attribute.");
        }
        if matches!(node.kind, Kind::BridgeEdgeLoops(_)) && attribute.domain != Element::Edge {
            return Err("Bridge Edge Loops needs an Edge Attribute.");
        }
        if matches!(node.kind, Kind::GridFill(_)) && attribute.domain != Element::Edge {
            return Err("Grid Fill needs an Edge Attribute.");
        }
        if node.kind.mask_domain() == Some(Element::Face) && attribute.domain != Element::Face {
            return Err("Connect a Face Attribute to the mask input.");
        }
        if matches!(node.kind, Kind::Fill(_)) && attribute.domain == Element::Face {
            return Err("Fill needs a Vertex or Edge Attribute.");
        }
        if attribute.parts.is_empty() {
            return Err("The connected selection is empty.");
        }
        if matches!(node.kind, Kind::ApplySubset(_)) {
            self.check_subset_mask(node, &attribute)?;
        }
        Ok(Some(attribute))
    }

    // Visibility chooses preview roots only. A hidden input still contributes
    // geometry, once per path, with that path's own transform and material.
    fn append(&self, root: NodeId, scene: &mut Scene, evaluation: Evaluation<'_>) {
        // Cross-part modifiers need all input paths at once. A return marker
        // pauses downstream layers until those paths have been visited.
        // Keep this iterative even for deeply nested graphs.
        #[derive(Default)]
        struct Collect {
            // Each input may contribute several joined parts or none.
            start: [usize; 3],
            next: usize,
        }
        let mut stack = vec![(
            root,
            None,
            Vec::new(),
            Vec::<(Layer, usize)>::new(),
            None::<Collect>,
        )];
        // A deformation can feed several branches of the next modifier.
        // Reuse it before applying downstream layers or join slot prefixes.
        let mut applied = HashMap::<NodeId, Vec<Part>>::new();
        let mut combining = 0;
        while let Some((id, mut material, slots, mut layers, finish)) = stack.pop() {
            let Some(node) = self.get(id) else {
                continue;
            };
            match &node.kind {
                Kind::Source(Primitive::Obj(None)) => continue,
                Kind::Source(shape) => {
                    let part =
                        Part::new(root, id, slots, shape.clone(), material.unwrap_or_default());
                    self.apply_layers(scene, part, &layers);
                    continue;
                }
                Kind::Subset
                | Kind::ApplySubset(_)
                | Kind::SurfaceDeform(_)
                | Kind::Merge(_)
                | Kind::Fill(_)
                | Kind::BridgeEdgeLoops(_) => {
                    let inputs = match node.kind {
                        Kind::SurfaceDeform(_) => 3,
                        Kind::ApplySubset(_) => 2,
                        _ => 1,
                    };
                    if finish.is_none() {
                        if let Some(parts) = applied.get(&id) {
                            self.append_parts(
                                scene,
                                parts.iter().cloned(),
                                &slots,
                                material,
                                &layers,
                            );
                            continue;
                        }
                        combining += 1;
                    }
                    let mut state = finish.unwrap_or_default();
                    if state.next < inputs {
                        let slot = state.next;
                        state.start[slot] = scene.parts.len();
                        state.next += 1;
                        stack.push((id, material, slots, layers, Some(state)));
                        if let Some(input) = node.inputs[slot] {
                            stack.push((input, None, Vec::new(), Vec::new(), None));
                        }
                        continue;
                    }
                    combining -= 1;
                    let [first, second, third] = state.start;
                    let mut parts = scene.parts.split_off(first);
                    match node.kind {
                        Kind::SurfaceDeform(settings) => {
                            let mut deform = parts.split_off(third - first);
                            let (source, target) = parts.split_at(second - first);
                            self.models
                                .surface_deform(id, source, target, &mut deform, settings);
                            parts = deform;
                        }
                        Kind::ApplySubset(shared) => {
                            let subset = parts.split_off(second - first);
                            if let Ok(Some(mask)) = self.modifier_mask(node) {
                                self.models
                                    .apply_subset(id, &mut parts, &subset, &mask, shared);
                            }
                        }
                        Kind::Subset => {
                            // Finish upstream part-indexed operations before dropping
                            // unselected parts. The subset starts its own numbering.
                            let Ok(Some(mask)) = self.modifier_mask(node) else {
                                continue;
                            };
                            layers.push((Layer::Model(node, first, Some(mask)), slots.len()));
                        }
                        _ => {
                            if let Ok(mask) = self.modifier_mask(node)
                                && !self.models.combine_parts(node, &mut parts, mask.as_deref())
                            {
                                layers.push((Layer::Model(node, first, mask), slots.len()));
                            }
                        }
                    }
                    if inputs > 1 {
                        applied.insert(id, parts.clone());
                    }
                    self.append_parts(scene, parts, &slots, material, &layers);
                    continue;
                }
                Kind::Transform(t) => {
                    // Cross-part topology depends on upstream transforms even if
                    // the caller only requested connectivity for a filter.
                    let preview = match evaluation {
                        Evaluation::Full(p) => Some(p),
                        Evaluation::Topology => (combining > 0).then_some(&[][..]),
                    };
                    if let Some(preview) = preview
                        && let Ok(mask) = self.transform_mask(node)
                    {
                        let transform = preview
                            .iter()
                            .find(|(target, _)| *target == id)
                            .map_or(*t, |(_, value)| *value);
                        layers.push((Layer::Transform(transform, mask), slots.len()));
                    }
                }
                Kind::Material(m) => {
                    material.get_or_insert(*m);
                }
                Kind::JoinMesh => {}
                Kind::Subdivision(_)
                | Kind::LoopCut(_)
                | Kind::Extrude(_)
                | Kind::Inset(_)
                | Kind::Bevel(_)
                | Kind::Delete(_)
                | Kind::GridFill(_)
                | Kind::TriangulateFaces(_)
                | Kind::TrisToQuads(_)
                | Kind::PokeFaces(_)
                | Kind::Solidify(_)
                | Kind::Dissolve(_) => {
                    if let Ok(mask) = self.modifier_mask(node) {
                        layers.push((Layer::Model(node, scene.parts.len(), mask), slots.len()));
                    }
                }
                Kind::GetAttribute(_)
                | Kind::Attribute(_)
                | Kind::LoadAttribute(_)
                | Kind::SaveAttribute(_)
                | Kind::SaveObj(_)
                | Kind::SmoothAttribute(_)
                | Kind::ConvertAttribute(_)
                | Kind::InvertAttribute
                | Kind::RemapAttribute(_)
                | Kind::AttributeMath(_) => continue,
            }
            // Move the transform stack down a linear chain. Only joins
            // branch, so only those need copies for the other inputs.
            if matches!(node.kind, Kind::JoinMesh) {
                for (slot, input) in node.inputs.iter().enumerate().rev() {
                    if let Some(input) = *input {
                        let mut path = slots.clone();
                        path.push(slot);
                        stack.push((input, material, path, layers.clone(), None));
                    }
                }
            } else if let Some(input) = node.inputs[0] {
                stack.push((input, material, slots, layers, None));
            }
        }
    }

    fn append_parts(
        &self,
        scene: &mut Scene,
        parts: impl IntoIterator<Item = Part>,
        slots: &[usize],
        material: Option<Material>,
        layers: &[(Layer<'_>, usize)],
    ) {
        for mut part in parts {
            part.key.slots.splice(..0, slots.iter().copied());
            if let Some(m) = material {
                part.material = m;
            }
            self.apply_layers(scene, part, layers);
        }
    }

    fn apply_layers(&self, scene: &mut Scene, mut part: Part, layers: &[(Layer<'_>, usize)]) {
        let mut flat_cube = matches!(part.shape, Primitive::Cube { .. });
        let mut level = part.key.slots.len();
        for (layer, depth) in layers.iter().rev() {
            if *depth != level {
                part.orientation = Quat::IDENTITY;
                level = *depth;
            }
            match layer {
                Layer::Transform(transform, mask) => {
                    part.transform(*transform, mask.as_deref(), *depth)
                }
                Layer::Model(modifier, first, mask) => {
                    let subset = matches!(modifier.kind, Kind::Subset);
                    if let Ok(Some(data)) = self.models.evaluate(
                        modifier,
                        &part,
                        scene.parts.len() - first,
                        mask.as_deref().map(|m| (m, *depth)),
                    ) {
                        if let Kind::Subdivision(s) = &modifier.kind
                            && s.method == crate::modeling::Method::CatmullClark
                        {
                            flat_cube = false;
                        }
                        part.key.resolution = (0, 0);
                        part.key.obj = Some(data.topology.clone());
                        part.shape = Primitive::Obj(Some(data));
                        part.deformations.clear();
                    } else if subset {
                        // Unselected parts of a join don't belong to the extracted mesh.
                        return;
                    }
                }
            }
        }
        if level != 0 {
            part.orientation = Quat::IDENTITY;
        }
        if flat_cube && matches!(part.shape, Primitive::Obj(_)) {
            part.material.smooth = false;
        }
        scene.parts.push(part);
    }

    fn downstream(&self, id: NodeId) -> HashSet<NodeId> {
        let mut found = HashSet::from([id]);
        let mut stack = vec![id];
        while let Some(source) = stack.pop() {
            if let Some(node) = self.get(source) {
                for output in &node.outputs {
                    if found.insert(output.id) {
                        stack.push(output.id);
                    }
                }
            }
            for node in &self.nodes {
                if node.uses(source) && found.insert(node.id) {
                    stack.push(node.id);
                }
            }
        }
        found
    }

    // A math mask can read a second mesh branch further downstream.
    // Inserting a masked Transform must never feed it back into that branch.
    fn dependencies(&self, root: Option<NodeId>) -> HashSet<NodeId> {
        let mut found = HashSet::new();
        let mut pending = Vec::from_iter(root);
        while let Some(id) = pending.pop() {
            if !found.insert(id) {
                continue;
            }
            if let Some(node) = self.get(id) {
                pending.extend(node.inputs.iter().flatten().copied());
                pending.extend(node.attributes.iter().copied());
            } else if let Some((owner, _)) = self.output(id) {
                pending.push(owner.id);
            }
        }
        found
    }

    pub fn connect(&mut self, from: NodeId, to: NodeId, socket: usize) -> bool {
        let Some(source) = self.source_node(from) else {
            return false;
        };
        let Some(target) = self.get(to) else {
            return false;
        };
        if target.attribute_group(socket) {
            if !(source.attribute() || source.kind.transfers_attributes())
                || target.attributes.contains(&from)
                || self.downstream(to).contains(&from)
            {
                return false;
            }
            self.get_mut(to).unwrap().attributes.push(from);
            self.rebind_outputs();
            return true;
        }
        if matches!(target.kind, Kind::GetAttribute(_)) {
            if socket != 0
                || source.id != from
                || !source.kind.transfers_attributes()
                || target.inputs[0] == Some(from)
                || self.downstream(to).contains(&from)
            {
                return false;
            }
            let first = self.attribute_members(from).first().copied();
            let target = self.get_mut(to).unwrap();
            target.inputs[0] = Some(from);
            target.kind = Kind::GetAttribute(first);
            return true;
        }
        let Some(slot) = target.input_slot(socket) else {
            return false;
        };
        if source.kind.sink()
            || (source.id != from || source.attribute()) != target.mask_input(socket)
            || target.inputs[slot] == Some(from)
            || (target.inputs.contains(&Some(from)) && !target.kind.allows_repeated_inputs())
        {
            return false;
        }
        if let Kind::SaveAttribute(save) = &target.kind
            && let Some(domain) = self.attribute_domain(from)
            && save.domain != Some(domain)
        {
            return false;
        }
        if target.mask_input(socket)
            && let Some(domain) = target.kind.mask_domain()
            && self.attribute_domain(from).is_some_and(|d| d != domain)
        {
            return false;
        }
        if self.downstream(to).contains(&from) {
            return false;
        }
        let Some(node) = self.get_mut(to) else {
            return false;
        };
        node.inputs[slot] = Some(from);
        node.update_sockets();
        if slot == 1 && matches!(node.kind, Kind::ApplySubset(_)) {
            self.complete_subset_inputs(to, from);
        }
        true
    }

    // Disconnect a specific link, including just one member of a group.
    pub fn disconnect(&mut self, id: NodeId, slot: usize) {
        if let Some(node) = self.get_mut(id)
            && let Some(input) = node.inputs.get_mut(slot)
        {
            *input = None;
            node.update_sockets();
        }
    }

    pub fn disconnect_link(&mut self, link: Connection) {
        self.disconnect_links(&mut [link]);
    }

    pub fn disconnect_links(&mut self, links: &mut [Connection]) {
        // Remove higher indices first so each link still addresses its
        // original slot. Rebind named outputs only after the entire stroke.
        links.sort_unstable_by_key(|link| std::cmp::Reverse(link.index));
        let mut rebind = false;
        for link in links {
            let Some(node) = self.get_mut(link.to) else {
                continue;
            };
            if link.group {
                if node.attributes.get(link.index) == Some(&link.from) {
                    node.attributes.remove(link.index);
                    rebind = true;
                }
            } else if node.inputs.get(link.index) == Some(&Some(link.from)) {
                self.disconnect(link.to, link.index);
            }
        }
        if rebind {
            self.rebind_outputs();
        }
    }

    pub fn duplicate(&mut self, ids: &[NodeId]) -> Vec<NodeId> {
        let mut copies: Vec<_> = ids.iter().filter_map(|&id| self.get(id).cloned()).collect();
        let mut remap = HashMap::new();
        for node in &mut copies {
            remap.insert(node.id, self.next_id);
            node.id = self.next_id;
            self.next_id += 1;
            for output in &mut node.outputs {
                remap.insert(output.id, self.next_id);
                output.id = self.next_id;
                self.next_id += 1;
            }
        }
        // Keep external inputs shared. Only wires within the copied subgraph
        // should point to the new nodes, regardless of selection order.
        let mut selection = Vec::with_capacity(copies.len());
        for mut node in copies {
            if node.attribute() && node.attribute_name.is_empty() {
                node.attribute_name = node.name.clone();
            }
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
            for input in node.inputs.iter_mut().flatten().chain(&mut node.attributes) {
                if let Some(&copy) = remap.get(input) {
                    *input = copy;
                }
            }
            selection.push(node.id);
            self.nodes.push(node);
        }
        // A partial copy can still read a collection on the original branch.
        // Only switch names to the copy if the whole wire path was copied.
        for &id in &selection {
            if self.get(id).is_some_and(|node| !node.outputs.is_empty()) {
                let members = self.attribute_members(id);
                for output in &mut self.get_mut(id).unwrap().outputs {
                    if let Some(&copy) = remap.get(&output.member)
                        && members.contains(&copy)
                    {
                        output.member = copy;
                    }
                }
            }
            let Some(reader) = self.get(id) else { continue };
            if let Kind::GetAttribute(Some(source)) = reader.kind
                && let Some(&copy) = remap.get(&source)
                && let Some(op) = reader.inputs[0]
                && self.attribute_members(op).contains(&copy)
            {
                self.get_mut(id).unwrap().kind = Kind::GetAttribute(Some(copy));
            }
        }
        selection
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.filters.clear();
        self.models.clear();
    }

    pub fn remove(&mut self, ids: &[NodeId]) {
        self.filters.clear();
        self.models.clear();
        let mut ids: HashSet<_> = ids.iter().copied().collect();
        for node in &self.nodes {
            if ids.contains(&node.id) {
                ids.extend(node.outputs.iter().map(|o| o.id));
            }
        }
        let removed: HashMap<_, _> = self
            .nodes
            .extract_if(.., |n| ids.contains(&n.id))
            .map(|n| (n.id, n))
            .collect();
        // Resolve chains against the original inputs, independent of the order
        // the nodes were selected. A multi-input join has no single bypass.
        for node in &mut self.nodes {
            node.attributes.retain(|id| !ids.contains(id));
            for i in 0..node.inputs.len() {
                let mut input = node.inputs[i];
                while let Some(old) = input.and_then(|id| removed.get(&id)) {
                    if matches!(node.kind, Kind::GetAttribute(_))
                        || matches!(old.kind, Kind::GetAttribute(_))
                    {
                        input = None;
                        break;
                    }
                    if old.kind.attribute_filter() && old.inputs.len() == 1 {
                        input = old.inputs[0];
                        continue;
                    }
                    if matches!(old.kind, Kind::ApplySubset(_) | Kind::SurfaceDeform(_)) {
                        input = old.primary_input();
                        continue;
                    }
                    let mut sources = old.geometry_sources();
                    input = sources.next().filter(|_| sources.next().is_none());
                }
                input = input.filter(|id| !ids.contains(id));
                if node.inputs[i] != input {
                    node.inputs[i] = input.filter(|id| {
                        node.kind.allows_repeated_inputs() || !node.inputs.contains(&Some(*id))
                    });
                }
            }
            node.update_sockets();
        }
        self.rebind_outputs();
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

    fn add_surface_deform(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let meshes: Vec<_> = selected
            .iter()
            .copied()
            .filter(|&id| self.get(id).is_some_and(Node::mesh))
            .take(3)
            .collect();
        let inputs = match meshes.as_slice() {
            [deform] => vec![None, None, Some(*deform)],
            _ => (0..3).map(|i| meshes.get(i).copied()).collect(),
        };
        let mut position = [0.; 2];
        if let Some(bottom) = self
            .nodes
            .iter()
            .filter(|n| meshes.is_empty() || meshes.contains(&n.id))
            .max_by(|a, b| a.position[1].total_cmp(&b.position[1]))
        {
            let x = match meshes.as_slice() {
                [first, .., last] => {
                    (self.get(*first).unwrap().position[0] + self.get(*last).unwrap().position[0])
                        * 0.5
                }
                _ => bottom.position[0],
            };
            let y = self
                .nodes
                .iter()
                .filter(|n| (n.position[0] - x).abs() < COLUMN_STEP)
                .map(|n| n.position[1])
                .fold(bottom.position[1], f32::max);
            position = [x, y + ROW_STEP];
        }
        if inputs[2].is_some() {
            for id in meshes {
                self.get_mut(id).unwrap().visible = false;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut node = Node::new(id, kind, position, inputs, true);
        node.name = self.unique_name(&node.name, None);
        self.nodes.push(node);
        id
    }

    // Selection order defines A and B, including for subtraction and division.
    pub fn add_from_selection(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        if matches!(kind, Kind::SurfaceDeform(_)) {
            return self.add_surface_deform(kind, selected);
        }
        if matches!(kind, Kind::ApplySubset(_)) {
            return self.add_apply_subset(kind, selected);
        }
        if let &[a, b] = selected
            && matches!(kind, Kind::AttributeMath(_))
            && [a, b]
                .iter()
                .all(|&id| self.get(id).is_some_and(Node::attribute))
        {
            return self.add_node(kind, Some(a), Some(b));
        }
        self.add(kind, selected.last().copied())
    }

    pub fn add(&mut self, kind: Kind, selected: Option<NodeId>) -> NodeId {
        if matches!(kind, Kind::SurfaceDeform(_)) {
            return self.add_surface_deform(kind, selected.as_slice());
        }
        if matches!(kind, Kind::ApplySubset(_)) {
            return self.add_apply_subset(kind, selected.as_slice());
        }
        if matches!(kind, Kind::Subdivision(_))
            && let Some(attribute) = selected
            && let Some(mesh) = self.attribute_mesh(attribute)
        {
            let modifier = self.add_node(kind, Some(mesh), None);
            self.connect(attribute, modifier, 1);
            return modifier;
        }
        self.add_node(kind, selected, None)
    }

    fn add_node(
        &mut self,
        mut kind: Kind,
        selected: Option<NodeId>,
        second: Option<NodeId>,
    ) -> NodeId {
        // Adding a masked modifier after an Attribute forks its input mesh to the
        // geometry socket and connects the captured selection to the mask.
        let (selected, mask) = match selected.and_then(|id| self.get(id)) {
            Some(n) if matches!(kind, Kind::GetAttribute(_)) => {
                if let Kind::GetAttribute(choice) = &mut kind
                    && choice.is_none()
                {
                    *choice = self.attribute_members(n.id).first().copied();
                }
                (n.kind.transfers_attributes().then_some(n.id), None)
            }
            Some(n) if kind.attribute_filter() || matches!(kind, Kind::SaveAttribute(_)) => {
                let compatible = !matches!(&kind, Kind::SaveAttribute(save) if self.attribute_domain(n.id).is_some_and(|d| save.domain != Some(d)));
                ((n.attribute() && compatible).then_some(n.id), None)
            }
            Some(n) if n.mesh() => (Some(n.id), None),
            Some(n) if n.attribute() && kind.masked_modifier() => {
                (self.attribute_mesh(n.id), Some(n.id))
            }
            Some(n)
                if n.attribute() && matches!(kind, Kind::LoadAttribute(_) | Kind::Attribute(_)) =>
            {
                (self.attribute_mesh(n.id), None)
            }
            _ => (None, None),
        };
        let id = self.next_id;
        self.next_id += 1;
        let mut position = [0., 0.];
        let mut visible = true;
        let mut inputs = vec![];
        match &kind {
            Kind::GetAttribute(_)
            | Kind::Attribute(_)
            | Kind::LoadAttribute(_)
            | Kind::SaveObj(_)
            | Kind::SaveAttribute(_)
            | Kind::SmoothAttribute(_)
            | Kind::ConvertAttribute(_)
            | Kind::InvertAttribute
            | Kind::RemapAttribute(_)
            | Kind::AttributeMath(_) => {
                visible = false;
                inputs.push(selected);
                if let Some(parent) = selected.and_then(|id| self.get(id)) {
                    position = [
                        parent.position[0]
                            + if (kind.attribute_filter() && !matches!(kind, Kind::GetAttribute(_)))
                                || kind.sink()
                            {
                                0.
                            } else {
                                COLUMN_STEP
                            },
                        parent.position[1] + ROW_STEP,
                    ];
                }
                if let Some(b) = second.and_then(|id| self.get(id)) {
                    inputs.push(second);
                    position[0] = (position[0] + b.position[0]) * 0.5;
                    position[1] = position[1].max(b.position[1] + ROW_STEP);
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
            Kind::ApplySubset(_) | Kind::SurfaceDeform(_) => unreachable!(
                "Multiple geometry inputs are handled before adding a single-input modifier"
            ),
            Kind::Subset => {
                inputs = vec![
                    selected,
                    mask.filter(|&id| self.attribute_domain(id) == Some(Element::Face)),
                ];
                // Fork a new branch. Existing users of the full mesh must
                // stay connected to the original geometry.
                if let Some(parent) = selected.and_then(|id| self.get(id)) {
                    let anchor = mask.and_then(|id| self.get(id)).unwrap_or(parent);
                    position = [anchor.position[0], anchor.position[1] + ROW_STEP];
                    let source = parent.id;
                    self.get_mut(source).unwrap().visible = false;
                }
            }
            Kind::Transform(_)
            | Kind::Material(_)
            | Kind::Subdivision(_)
            | Kind::LoopCut(_)
            | Kind::Extrude(_)
            | Kind::Inset(_)
            | Kind::Bevel(_)
            | Kind::Delete(_)
            | Kind::Dissolve(_)
            | Kind::Fill(_)
            | Kind::GridFill(_)
            | Kind::TriangulateFaces(_)
            | Kind::TrisToQuads(_)
            | Kind::PokeFaces(_)
            | Kind::Solidify(_)
            | Kind::BridgeEdgeLoops(_)
            | Kind::Merge(_) => {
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
                    let dependencies = self.dependencies(mask);
                    visible = parent.visible
                        || !self.nodes.iter().any(|n| {
                            n.mesh()
                                && !dependencies.contains(&n.id)
                                && n.inputs.contains(&selected)
                        });
                    for node in &mut self.nodes {
                        if Some(node.id) == selected {
                            node.visible = false;
                        } else if !node.mesh() || dependencies.contains(&node.id) {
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
