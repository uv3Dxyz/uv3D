mod alignment;
mod attributes;
pub use attributes::{
    AttributeSettings, AttributeType, Interpolation, Payload, Preset, Value, Visualization,
};
mod blend_shape;
mod bone;
mod bone_deform;
mod constraints;
pub(crate) use constraints::{BakePlan, Constraint, ConstraintKind, SnapMode, TrackAxis};
mod branches;
pub use branches::{BranchPosition, SplineBranch, SplineRef};
mod embedded;
mod names;
mod sculpt;
pub use sculpt::{PaintField, Sculpt, SurfacePaint};
mod weights;
pub use blend_shape::BlendShape;
pub use bone::BoneSpace;
pub use bone_deform::BoneDeform;
use constraints::{OrientationSource, PoseContext};
pub use weights::{TargetMix, WeightField};
mod cache;
mod editor;
pub(crate) use editor::Container;
mod transforms;
pub use embedded::{EmbeddedAttribute, MaterialRange, MeshData};
mod splines;
mod subset;
mod transfer;

use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::geometry::{
    Primitive, Tube,
    splines::{Curve, CurveDomain, CurvePrimitive, Spline, SplineType},
};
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
    pub(crate) fn valid(self) -> bool {
        self.translation
            .iter()
            .chain(&self.rotation)
            .chain(&self.scale)
            .chain(&self.pivot)
            .chain(&self.pivot_rotation)
            .all(|v| v.is_finite())
            && !matches!(self.orientation, Orientation::Active(q) if !q.is_normalized())
    }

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

    pub(crate) fn matrix(self, basis: Quat, pivot: Vec3) -> Mat4 {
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

/// Camera local -Z looks forward, with +Y up. Scale sizes the viewport guide.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub transform: Transform,
    pub ortho: bool,
    pub fov: f32,
    pub height: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            transform: Transform {
                translation: [0., -9.4, 0.],
                rotation: [90., 0., 0.],
                ..Default::default()
            },
            ortho: false,
            fov: 0.63_f32.to_degrees(),
            height: 6.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub color: [u8; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub smooth: bool,
}

impl Material {
    pub fn valid(self) -> bool {
        (0.0..=1.).contains(&self.roughness) && (0.0..=1.).contains(&self.metallic)
    }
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

// The sparse, typed entries are independent of their derived transform mask.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    into = "crate::attribute_file::AttributeFile",
    try_from = "crate::attribute_file::AttributeFile"
)]
pub struct Attribute {
    pub domain: Element,
    pub data_type: AttributeType,
    pub settings: AttributeSettings,
    pub individual_pivot: Option<Vec3>,
    pub parts: BTreeMap<MeshKey, SelectionPart>,
}

impl Attribute {
    pub fn count(&self) -> usize {
        self.parts.values().map(|p| p.elements.len()).sum()
    }
}

#[derive(Clone, Debug, Default)]
pub struct SelectionPart {
    pub elements: Arc<[u32]>,
    pub payload: attributes::Payload,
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
            && self.payload == other.payload
            && same_buffer(&self.vertices, &other.vertices)
            && same_buffer(&self.values, &other.values)
            && same_buffer(&self.weights, &other.weights)
            && same_buffer(&self.islands, &other.islands)
    }
}

impl SelectionPart {
    #[cfg(test)]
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
    // Apply Subset and the deform nodes write part-local coordinates. Keeping these
    // in the edit stack preserves the original primitive and element IDs.
    pub positions: Arc<[[f32; 3]]>,
    additive: bool,
}

impl Deformation {
    // Replay the same local edits for viewport vertices and geometry modifiers.
    pub(crate) fn apply<T>(&self, vertices: &mut [T], position: impl Fn(&mut T) -> &mut [f32; 3]) {
        if !self.positions.is_empty() {
            for (&id, &p) in self.vertices.iter().zip(self.positions.iter()) {
                let target = position(&mut vertices[id as usize]);
                *target = if self.additive {
                    (Vec3::from(*target) + Vec3::from(p)).into()
                } else {
                    p
                };
            }
            return;
        }
        // Repeated indices require applying the transform in sequence.
        if self.vertices.len() >= crate::modifiers::MIN_WORK
            && self.vertices.is_sorted_by(|a, b| a < b)
            && let Some(output) =
                crate::modifiers::transform(self.matrix, self.vertices.len(), || {
                    self.vertices
                        .iter()
                        .enumerate()
                        .map(|(i, &id)| {
                            let [x, y, z] = *position(&mut vertices[id as usize]);
                            [x, y, z, self.weights.get(i).copied().unwrap_or(1.)]
                        })
                        .collect()
                })
        {
            for (&id, p) in self.vertices.iter().zip(output) {
                *position(&mut vertices[id as usize]) = p;
            }
            return;
        }
        for (i, &id) in self.vertices.iter().enumerate() {
            let p = position(&mut vertices[id as usize]);
            let start = Vec3::from(*p);
            let end = self.matrix.transform_point3(start);
            *p = match self.weights.get(i) {
                Some(&w) => start.lerp(end, w),
                None => end,
            }
            .into();
        }
    }

    pub(crate) fn replace(vertices: impl Into<Arc<[u32]>>, positions: Vec<[f32; 3]>) -> Self {
        Self {
            vertices: vertices.into(),
            weights: Arc::default(),
            matrix: Mat4::IDENTITY,
            positions: positions.into(),
            additive: false,
        }
    }
}

impl PartialEq for Deformation {
    fn eq(&self, other: &Self) -> bool {
        self.matrix == other.matrix
            && self.additive == other.additive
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
    pub paint: PaintField<[u8; 4]>,
    pub shape: Primitive,
    pub spline: Option<Arc<Spline>>,
    pub(crate) branch: Option<branches::BranchLink>,
    pub model: Mat4,
    // Accumulated object rotation stays orthonormal even after a zero scale.
    pub orientation: Quat,
    pub material: Material,
    pub(crate) shader: Option<Arc<crate::material::Tree>>,
    // Live counterparts of material_ranges, rebuilt from upstream nodes
    // when an operation combines parts into one mesh.
    pub(crate) range_shaders: Arc<[Option<Arc<crate::material::Tree>>]>,
    pub material_ranges: Arc<[MaterialRange]>,
}

#[derive(Default)]
pub struct Scene {
    pub parts: Vec<Part>,
}

#[derive(Clone)]
enum Layer<'a> {
    Addon(NodeId, &'a crate::addons::Instance),
    Transform(Transform, Option<Cow<'a, Attribute>>),
    Model(&'a Node, usize, ModelInputs<'a>),
}

#[derive(Clone)]
pub(crate) enum ModelInputs<'a> {
    Selection(Option<Cow<'a, Attribute>>),
    Creases(Arc<[Option<Cow<'a, Attribute>>; 2]>),
}

#[derive(Clone, Copy)]
enum Evaluation<'a> {
    Topology,
    Full(&'a PoseContext<'a>),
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
            paint: Default::default(),
            shape,
            spline: None,
            branch: None,
            model: Mat4::IDENTITY,
            orientation: Quat::IDENTITY,
            material,
            shader: None,
            range_shaders: Arc::default(),
            material_ranges: Arc::default(),
        }
    }

    // Convert each masked transform into primitive space at its position in
    // the stack. Unmasked transforms can stay on the GPU as a single matrix.
    pub fn transform(&mut self, t: Transform, mask: Option<&Attribute>, depth: usize) {
        let start = self.deformations.len();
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
            let mut deform = |vertices: &Arc<[u32]>, center| {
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
                    additive: false,
                });
            };
            if selection.islands.is_empty() {
                deform(&selection.vertices, pivot);
            } else {
                for group in selection.islands.iter() {
                    deform(&group.vertices, pivot + group.offset);
                }
            }
        } else {
            let model = t.matrix(basis, pivot) * self.model;
            self.orientation = (t.world_rotation(basis) * self.orientation).normalize();
            self.set_model(model, t.scale.contains(&0.));
        }
        // An applied transform also moves the Bézier handles in the anchor's basis.
        if let Some(spline) = &mut self.spline
            && spline.kind == SplineType::Bezier
        {
            for d in &self.deformations[start..] {
                let points = &mut Arc::make_mut(spline).points;
                for (i, &v) in d.vertices.iter().enumerate() {
                    let p = &mut points[v as usize];
                    let w = d.weights.get(i).copied().unwrap_or(1.);
                    for offset in [&mut p.left, &mut p.right] {
                        let dir = Vec3::from(*offset);
                        *offset = dir.lerp(d.matrix.transform_vector3(dir), w).into();
                    }
                }
            }
        }
    }
    // Keep the model invertible for normal transforms and masked edits.
    // Apply a flattened axis to the vertices while preserving the origin.
    fn set_model(&mut self, model: Mat4, flattened: bool) {
        if flattened || model.determinant().abs() < 1e-12 {
            self.model = Mat4::from_translation(model.w_axis.truncate());
            self.deformations.push(Deformation {
                vertices: (0..self.shape.counts().0).collect(),
                weights: Arc::default(),
                matrix: self.model.inverse() * model,
                positions: Arc::default(),
                additive: false,
            });
        } else {
            self.model = model;
        }
    }
}

impl Scene {
    pub fn counts(&self) -> (u32, u32) {
        self.parts.iter().fold((0, 0), |(v, t), part| {
            let (vertices, triangles) = part.shape.counts();
            (v + vertices, t + triangles)
        })
    }

    // Frame the evaluated geometry. A sculpt, masked transform or deformation
    // can move the entire surface away from its original pivot.
    pub fn bounds(&self, mesh: &crate::geometry::Mesh) -> Option<(Vec3, f32)> {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for (i, vertex) in mesh.vertices.iter().enumerate() {
            if mesh.hidden.get(Element::Vertex, i) {
                continue;
            }
            let point = self.parts[vertex.part as usize]
                .model
                .transform_point3(vertex.position.into());
            if point.is_finite() {
                min = min.min(point);
                max = max.max(point);
            }
        }
        if !min.is_finite() {
            return None;
        }
        let center = min.midpoint(max);
        Some((center, center.distance(max)))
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
        self.unbounded(a.into(), b.into()).clamp(0., 1.) as f32
    }

    pub fn unbounded(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Add => a + b,
            Self::Subtract => a - b,
            Self::Multiply => a * b,
            Self::Divide if b == 0. => 0.,
            Self::Divide => a / b,
            Self::Minimum => a.min(b),
            Self::Maximum => a.max(b),
        }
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
    Reroute,
    Viewer,
    Addon(Box<crate::addons::Instance>),
    Timeline,
    MergeTimeline(Vec<crate::timeline::Layer>),
    Source(Primitive),
    Mesh(Option<MeshData>),
    Spline(Arc<Spline>),
    CurvePrimitive(CurvePrimitive),
    Curve(Curve),
    CurveAttribute(CurveDomain, Attribute),
    Transform(Transform),
    Bone(Transform),
    Camera(Camera),
    Render(Box<crate::render::Settings>),
    Compositor(Box<crate::render::Compositor>),
    Constraint(Constraint),
    BoneDeform(BoneDeform),
    BlendShape(BlendShape),
    AutomaticWeights,
    Material(Material),
    JoinMesh,
    JoinCurve,
    CurveToMesh {
        fill_caps: bool,
    },
    ExtrudeCurve {
        distance: f32,
        direction: crate::modeling::Direction,
        fill_caps: bool,
    },
    MeshToCurve,
    Subset,
    ApplySubset(crate::modeling::SharedVertices),
    SurfaceDeform(crate::modeling::SurfaceDeform),
    TransferMorphs(crate::modeling::TransferMorphs),
    TransferAttributes(crate::modeling::TransferAttributes),
    MeshDeform(crate::modeling::MeshDeform),
    Shrinkwrap(crate::modeling::Shrinkwrap),
    SelectPointPairs(crate::modeling::PointPairs),
    SplinesToPointPairs(crate::modeling::SplinePairs),
    RigidAlignment(crate::modeling::RigidAlignment),
    SoftAlignment(crate::modeling::SoftAlignment),
    FixSymmetry(crate::modeling::FixSymmetry),
    Uv(crate::modeling::uv::Uv),
    Process(crate::modeling::Process),
    Sculpt(Sculpt),
    SmoothMesh(crate::modeling::SmoothMesh),
    LaplacianSmooth(crate::modeling::LaplacianSmooth),
    CorrectiveSmooth(crate::modeling::CorrectiveSmooth),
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
    pub fn point_pairs(&self) -> bool {
        matches!(
            self,
            Self::SelectPointPairs(_) | Self::SplinesToPointPairs(_)
        )
    }

    pub fn alignment(&self) -> bool {
        matches!(self, Self::RigidAlignment(_) | Self::SoftAlignment(_))
    }

    pub fn deform(&self) -> bool {
        matches!(
            self,
            Self::SurfaceDeform(_) | Self::MeshDeform(_) | Self::TransferMorphs(_)
        )
    }

    pub fn single_mesh_deform(&self) -> bool {
        matches!(
            self,
            Self::SmoothMesh(_)
                | Self::LaplacianSmooth(_)
                | Self::CorrectiveSmooth(_)
                | Self::FixSymmetry(_)
        )
    }

    pub fn weighted_deform(&self) -> bool {
        self.deform() || matches!(self, Self::Shrinkwrap(_)) || self.single_mesh_deform()
    }

    fn allows_repeated_inputs(&self) -> bool {
        matches!(
            self,
            Self::AttributeMath(_)
                | Self::CurveToMesh { .. }
                | Self::Sculpt(_)
                | Self::Compositor(_)
        ) || self.weighted_deform()
            || self.alignment()
            || self.point_pairs()
    }

    pub fn converts_geometry(&self) -> bool {
        matches!(
            self,
            Self::CurveToMesh { .. } | Self::ExtrudeCurve { .. } | Self::MeshToCurve
        )
    }

    fn input_curve_type(&self) -> Option<bool> {
        match self {
            Self::SplinesToPointPairs(_) => None,
            Self::CurveToMesh { .. } | Self::ExtrudeCurve { .. } => Some(true),
            Self::MeshToCurve => Some(false),
            _ => self.fixed_curve_type(),
        }
    }

    pub fn transfers_attributes(&self) -> bool {
        matches!(
            self,
            Self::Subdivision(_) | Self::JoinMesh | Self::JoinCurve | Self::TransferAttributes(_)
        ) || (self.masked_modifier()
            && !matches!(self, Self::Transform(_) | Self::MeshToCurve)
            && !self.single_mesh_deform())
    }

    pub fn mask_domain(&self) -> Option<Element> {
        match self {
            Self::SurfaceDeform(_)
            | Self::TransferMorphs(_)
            | Self::MeshDeform(_)
            | Self::Shrinkwrap(_)
            | Self::SoftAlignment(_)
            | Self::FixSymmetry(_)
            | Self::SmoothMesh(_)
            | Self::LaplacianSmooth(_)
            | Self::CorrectiveSmooth(_) => Some(Element::Vertex),
            Self::LoopCut(_) | Self::BridgeEdgeLoops(_) | Self::GridFill(_) | Self::MeshToCurve => {
                Some(Element::Edge)
            }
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
                | Self::MeshToCurve
                | Self::FixSymmetry(_)
                | Self::SmoothMesh(_)
                | Self::LaplacianSmooth(_)
                | Self::CorrectiveSmooth(_)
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
        matches!(
            self,
            Self::SaveAttribute(_)
                | Self::SaveObj(_)
                | Self::Timeline
                | Self::MergeTimeline(_)
                | Self::Camera(_)
                | Self::Render(_)
                | Self::Compositor(_)
        )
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

    pub fn spline(kind: SplineType) -> Self {
        Self::Spline(Arc::new(Spline::new(kind)))
    }

    pub fn curve_attribute(domain: CurveDomain) -> Self {
        Self::CurveAttribute(
            domain,
            Attribute {
                domain: Element::Vertex,
                ..Default::default()
            },
        )
    }

    fn fixed_curve_type(&self) -> Option<bool> {
        match self {
            Self::Transform(_) | Self::Material(_) | Self::Viewer | Self::Reroute => None,
            Self::Curve(_)
            | Self::Spline(_)
            | Self::CurvePrimitive(_)
            | Self::JoinCurve
            | Self::MeshToCurve
            | Self::CurveAttribute(..) => Some(true),
            _ => Some(false),
        }
    }

    pub fn curve_domain(&self) -> Option<CurveDomain> {
        if let Self::CurveAttribute(domain, _) = self {
            Some(*domain)
        } else {
            None
        }
    }

    pub fn spline_field(&self) -> bool {
        matches!(self, Self::CurveAttribute(CurveDomain::Spline, _))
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

    pub fn name(&self) -> &str {
        match self {
            Self::Addon(instance) => &instance.spec.label,
            Self::Timeline => "Timeline",
            Self::MergeTimeline(_) => "Merge Timeline",
            Self::Viewer => "Geometry Viewer",
            Self::Reroute => "Reroute",
            Self::Source(Primitive::Obj(_)) => "Load OBJ",
            Self::Mesh(_) => "Mesh",
            Self::SaveObj(_) => "Save OBJ",
            Self::Curve(_) => "Curve",
            Self::Spline(s) => s.kind.name(),
            Self::CurvePrimitive(CurvePrimitive::Circle { .. }) => "Curve Circle",
            Self::CurvePrimitive(CurvePrimitive::Line { .. }) => "Curve Line",
            Self::CurveAttribute(CurveDomain::Point, _) => "Point Attribute",
            Self::CurveAttribute(CurveDomain::Spline, _) => "Spline Attribute",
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
            Self::Bone(_) => "Bone",
            Self::Camera(_) => "Camera",
            Self::Render(_) => "Render",
            Self::Compositor(n) => n.op.name(),
            Self::Constraint(c) => c.kind.name(),
            Self::BoneDeform(_) => "Bone Deform",
            Self::BlendShape(_) => "Blend Shape",
            Self::AutomaticWeights => "Automatic Weights",
            Self::Material(_) => "Material",
            Self::JoinMesh => "Join Mesh",
            Self::JoinCurve => "Join Curve",
            Self::CurveToMesh { .. } => "Curve to Mesh",
            Self::ExtrudeCurve { .. } => "Extrude Curve",
            Self::MeshToCurve => "Mesh to Curve",
            Self::Subset => "Subset",
            Self::ApplySubset(_) => "Apply Subset",
            Self::SurfaceDeform(_) => "Surface Deform",
            Self::TransferMorphs(_) => "Transfer Morphs",
            Self::TransferAttributes(_) => "Transfer Attributes",
            Self::MeshDeform(_) => "Mesh Deform",
            Self::Shrinkwrap(_) => "Shrinkwrap",
            Self::SelectPointPairs(_) => "Select Point Pairs",
            Self::SplinesToPointPairs(_) => "Splines To Point Pairs",
            Self::RigidAlignment(_) => "Rigid Alignment",
            Self::SoftAlignment(_) => "Soft Alignment",
            Self::FixSymmetry(_) => "Fix Symmetry",
            Self::Uv(_) => "UV",
            Self::Process(s) => s.name(),
            Self::Sculpt(_) => "Sculpt",
            Self::SmoothMesh(_) => "Smooth Mesh",
            Self::LaplacianSmooth(_) => "Laplacian Smooth",
            Self::CorrectiveSmooth(_) => "Corrective Smooth",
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
            Self::Addon(a) => {
                let mut reset = a.clone();
                for param in &a.spec.parameters {
                    reset
                        .values
                        .insert(param.key.clone(), param.default.clone());
                }
                Self::Addon(reset)
            }
            Self::Timeline => Self::Timeline,
            Self::MergeTimeline(layers) => {
                Self::MergeTimeline(vec![Default::default(); layers.len()])
            }
            Self::Viewer => Self::Viewer,
            Self::Reroute => Self::Reroute,
            Self::Source(Primitive::Tube(tube)) => Self::Source(Primitive::Tube(tube.defaults())),
            Self::Source(Primitive::Cube { .. }) => Self::Source(Primitive::CUBE),
            Self::Transform(_) => Self::Transform(Transform::default()),
            Self::Bone(_) => Self::Bone(Transform::default()),
            Self::Camera(_) => Self::Camera(Camera::default()),
            Self::Render(_) => Self::Render(Default::default()),
            Self::Compositor(n) => Self::Compositor(Box::new(crate::render::Compositor::new(n.op))),
            Self::Constraint(c) => Self::Constraint(Constraint::new(c.kind)),
            Self::BoneDeform(_) => Self::BoneDeform(Default::default()),
            Self::BlendShape(_) => Self::BlendShape(Default::default()),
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
            Self::TransferMorphs(_) => Self::TransferMorphs(Default::default()),
            Self::TransferAttributes(_) => Self::TransferAttributes(Default::default()),
            Self::MeshDeform(_) => Self::MeshDeform(Default::default()),
            Self::Shrinkwrap(_) => Self::Shrinkwrap(Default::default()),
            Self::SelectPointPairs(_) => Self::SelectPointPairs(Default::default()),
            Self::SplinesToPointPairs(_) => Self::SplinesToPointPairs(Default::default()),
            Self::RigidAlignment(_) => Self::RigidAlignment(Default::default()),
            Self::SoftAlignment(_) => Self::SoftAlignment(Default::default()),
            Self::FixSymmetry(_) => Self::FixSymmetry(Default::default()),
            Self::Uv(_) => Self::Uv(Default::default()),
            Self::Process(s) => Self::Process(s.defaults()),
            Self::Sculpt(_) => Self::Sculpt(Default::default()),
            Self::SmoothMesh(_) => Self::SmoothMesh(Default::default()),
            Self::LaplacianSmooth(_) => Self::LaplacianSmooth(Default::default()),
            Self::CorrectiveSmooth(_) => Self::CorrectiveSmooth(Default::default()),
            Self::BridgeEdgeLoops(_) => Self::BridgeEdgeLoops(Default::default()),
            Self::Material(_) => Self::Material(Material::default()),
            Self::SmoothAttribute(_) => Self::SmoothAttribute(Smooth::default()),
            Self::GetAttribute(_) => Self::GetAttribute(None),
            Self::ConvertAttribute(_) => Self::ConvertAttribute(Element::default()),
            Self::AttributeMath(_) => Self::AttributeMath(Default::default()),
            Self::RemapAttribute(_) => Self::RemapAttribute(Default::default()),
            Self::InvertAttribute => Self::InvertAttribute,
            Self::Spline(s) => Self::spline(s.kind),
            Self::CurvePrimitive(CurvePrimitive::Circle { .. }) => {
                Self::CurvePrimitive(CurvePrimitive::CIRCLE)
            }
            Self::CurvePrimitive(CurvePrimitive::Line { .. }) => {
                Self::CurvePrimitive(CurvePrimitive::LINE)
            }
            Self::Curve(_) | Self::CurveAttribute(..) => self.clone(),
            Self::CurveToMesh { .. } => Self::CurveToMesh { fill_caps: false },
            Self::ExtrudeCurve { .. } => Self::EXTRUDE_CURVE,
            Self::JoinMesh
            | Self::JoinCurve
            | Self::MeshToCurve
            | Self::AutomaticWeights
            | Self::Subset
            | Self::SaveObj(_)
            | Self::Mesh(_)
            | Self::Source(Primitive::Obj(_))
            | Self::Attribute(_)
            | Self::SaveAttribute(_)
            | Self::LoadAttribute(_) => self.clone(),
        }
    }

    pub fn attribute_data(&self) -> Option<&Attribute> {
        match self {
            Self::Attribute(a) | Self::CurveAttribute(_, a) => Some(a),
            Self::LoadAttribute(n) => n.file.as_ref().map(|loaded| &loaded.data),
            _ => None,
        }
    }

    fn attribute_data_mut(&mut self) -> Option<&mut Attribute> {
        match self {
            Self::Attribute(a) | Self::CurveAttribute(_, a) => Some(a),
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
    // Both curve domains use vertex weights internally. Keep the public
    // domain on the pin even while its original contributor is unplugged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve_domain: Option<CurveDomain>,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub thumbnail: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub profile: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) tracks: Vec<crate::timeline::Track>,
    /// Runtime weights and the pose to restore when leaving a merged preview.
    #[serde(skip)]
    pub(crate) mix: Option<Box<crate::timeline::Mix>>,
    /// Ordinary nodes keep inactive takes here. Merge Timeline nodes
    /// always keep their own weight curves in tracks.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) timeline_tracks: BTreeMap<NodeId, Arc<Vec<crate::timeline::Track>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) bindings: BTreeMap<String, crate::parameter::Binding>,
    pub id: NodeId,
    pub name: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) shader: Option<Arc<crate::material::Tree>>,
    pub position: [f32; 2],
    pub inputs: Vec<Option<NodeId>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<SplineBranch>,
    // Independent of the selection mask. A wire carries one attribute or
    // the collection from an earlier topology operation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<NodeId>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attribute_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<AttributeOutput>,
    #[serde(default, rename = "baked", skip_serializing_if = "Vec::is_empty")]
    pub embedded: Vec<EmbeddedAttribute>,
    // Viewport-created layers track the selection and curve edits of their source.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub viewport_transform: bool,
    // Split-view navigation is independent of the correspondence data.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync_cameras: bool,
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
            muted: false,
            thumbnail: false,
            profile: false,
            tracks: Vec::new(),
            mix: None,
            timeline_tracks: BTreeMap::new(),
            bindings: BTreeMap::new(),
            id,
            name: kind.name().to_owned(),
            kind,
            shader: None,
            position,
            inputs,
            branches: Vec::new(),
            attributes: Vec::new(),
            attribute_name: String::new(),
            outputs: Vec::new(),
            embedded: Vec::new(),
            viewport_transform: false,
            sync_cameras: false,
            visible,
        };
        node.update_sockets();
        node
    }

    // A group exposes one socket for all its links. Keep the underlying slots
    // stable: saved attributes identify joined mesh parts by their slot paths.
    pub fn group_input(&self) -> bool {
        matches!(self.kind, Kind::JoinMesh | Kind::JoinCurve)
            || (matches!(self.kind, Kind::Curve(_)) && !self.inputs.is_empty())
    }

    fn accepts_attributes(&self, source: &Node) -> bool {
        (self.kind.transfers_attributes() || self.weight_group())
            && (source.attribute() || source.attribute_output())
            && self.kind.fixed_curve_type() == source.kind.fixed_curve_type()
    }

    pub fn attribute_output(&self) -> bool {
        self.kind.transfers_attributes() || self.automatic_weights() || !self.embedded.is_empty()
    }

    // The first socket accepts one base mesh. Slot 1 and every subsequent
    // slot share a second socket, ending with one free slot.
    pub fn second_group(&self) -> bool {
        self.bone_group() || matches!(self.kind, Kind::BlendShape(_))
    }

    pub fn empty_curve(&self) -> bool {
        matches!(&self.kind,Kind::Curve(c) if c.splines.is_empty() && self.inputs.iter().all(Option::is_none))
    }

    pub fn shape_weight(&self, target: NodeId) -> f32 {
        match &self.kind {
            Kind::BlendShape(settings) => settings.mix.effective_weight(target, 0.),
            _ => 0.,
        }
    }

    fn hides_input(&self, slot: usize) -> bool {
        matches!(self.kind, Kind::Sculpt(_))
            || (self.kind.alignment() && slot < 2)
            || (slot == 1 && self.bone())
            || (slot == 0 && self.bone_deform())
            || matches!(self.kind, Kind::BlendShape(_))
    }

    fn valid_group_inputs(&self) -> bool {
        self.inputs.len() >= 2
            && self.inputs.last() == Some(&None)
            && self.inputs[1..self.inputs.len() - 1]
                .iter()
                .all(Option::is_some)
    }

    pub fn input_socket_count(&self) -> usize {
        if matches!(self.kind, Kind::Render(_)) {
            return 3;
        }
        // Keep the optional stack out of stored two-input nodes until wired.
        if self.pose_node() {
            return 3;
        }
        if self.second_group() {
            return 2 + usize::from(self.weight_group());
        }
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
        } else if self.second_group() && socket == 1
            || matches!(self.kind, Kind::Render(_)) && socket == 2
        {
            Some(self.inputs.len() - 1)
        } else if self.group_input() {
            self.inputs.iter().position(Option::is_none)
        } else {
            Some(socket)
        }
    }

    pub fn attribute_group(&self, socket: usize) -> bool {
        (self.kind.transfers_attributes() || self.weight_group())
            && socket == self.input_socket_count() - 1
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
        } else if matches!(self.kind, Kind::Render(_)) {
            link.index.min(2)
        } else if self.second_group() && link.index > 0 {
            1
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

    // Inserting or bypassing a modifier changes the ID at the end of a
    // target branch. Its contribution still belongs to the same wire.
    fn replace_geometry_input(&mut self, slot: usize, source: Option<NodeId>) {
        let previous = std::mem::replace(&mut self.inputs[slot], source);
        if slot > 0
            && let Kind::BlendShape(settings) = &mut self.kind
            && let Some(previous) = previous
        {
            settings.mix.replace_target(previous, source);
            if let Some(pair) = settings.pairs.remove(&previous)
                && let Some(id) = source
            {
                settings.pairs.insert(id, pair);
            }
            self.remap_weight_keys(|id| if id == previous { source } else { Some(id) });
        }
    }

    fn update_sockets(&mut self) {
        if matches!(self.kind, Kind::Render(_)) {
            let mut slot = 0;
            self.inputs.retain(|v| {
                slot += 1;
                slot <= 2 || v.is_some()
            });
            self.inputs.push(None);
        }
        if let Kind::Constraint(c) = &mut self.kind
            && self.inputs.get(1).is_none_or(Option::is_none)
        {
            c.inverse = None;
        }
        if let Kind::MergeTimeline(layers) = &mut self.kind {
            while self.inputs.len() > 2 && self.inputs.ends_with(&[None, None]) {
                self.inputs.pop();
            }
            if self.inputs.len() < 2 {
                self.inputs.resize(2, None);
            }
            if self.inputs.iter().all(Option::is_some) {
                self.inputs.push(None);
            }
            layers.resize(self.inputs.len(), Default::default());
            if !self.tracks.is_empty() {
                let inputs = self.inputs.clone();
                self.remap_weight_keys(|id| inputs.contains(&Some(id)).then_some(id));
            }
        }
        if self.second_group() {
            let mut first = true;
            self.inputs
                .retain(|v| std::mem::take(&mut first) || v.is_some());
            self.inputs.push(None);
            self.prune_pairs();
            if let Some(mix) = self.kind.target_mix_mut() {
                mix.retain_targets(&self.inputs[1..]);
                if !self.tracks.is_empty() || !self.timeline_tracks.is_empty() {
                    let inputs = self.inputs[1..].to_vec();
                    self.remap_weight_keys(|id| inputs.contains(&Some(id)).then_some(id));
                }
            }
        }
        if self.kind.deform() {
            self.inputs.resize(4, None);
        }
        if self.pose_node() && self.constraint_stack().is_some() {
            self.inputs.resize(3, None);
        } else if self.kind.masked_modifier()
            || matches!(self.kind, Kind::AttributeMath(_))
            || self.bone()
        {
            self.inputs.resize(2, None);
        }
        if matches!(self.kind, Kind::Subdivision(_) | Kind::Sculpt(_)) {
            self.inputs.resize(3, None);
        }
        if matches!(self.kind, Kind::Curve(_)) && self.inputs.iter().all(Option::is_none) {
            self.inputs.clear();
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
            || matches!(
                self.kind,
                Kind::Attribute(_) | Kind::CurveAttribute(..) | Kind::LoadAttribute(_)
            )
    }

    pub fn displayable(&self) -> bool {
        self.camera()
            || !self.constraint()
                && !self.attribute()
                && !self.automatic_weights()
                && !self.kind.sink()
                && !self.kind.point_pairs()
    }

    pub fn mesh(&self) -> bool {
        self.displayable() && !self.bone() && !self.camera()
    }

    pub fn camera(&self) -> bool {
        matches!(self.kind, Kind::Camera(_))
    }

    pub fn bone(&self) -> bool {
        matches!(self.kind, Kind::Bone(_))
    }

    pub fn bone_input(&self, slot: usize) -> bool {
        (self.bone() && slot == 0) || (self.bone_group() && slot > 0)
    }

    // The deformation preserves the third mesh's topology and local axes.
    pub fn primary_input(&self) -> Option<NodeId> {
        if self.muted && self.group_input() {
            return self.inputs.iter().flatten().copied().next();
        }
        let index = if self.kind.deform() { 2 } else { 0 };
        self.inputs.get(index).copied().flatten()
    }

    pub fn pair_input(&self, slot: usize) -> bool {
        slot == 2 && self.kind.alignment()
    }

    pub fn mask_input(&self, slot: usize) -> bool {
        self.kind.attribute_filter()
            || (matches!(self.kind, Kind::Subdivision(_)) && matches!(slot, 1 | 2))
            || (self.kind.deform() && slot == 3)
            || (matches!(self.kind, Kind::SoftAlignment(_)) && slot == 3)
            || (matches!(self.kind, Kind::ApplySubset(_) | Kind::Shrinkwrap(_)) && slot == 2)
            || (self.kind.masked_modifier() && slot == 1)
            || (matches!(self.kind, Kind::SaveAttribute(_)) && slot == 0)
    }

    fn input_domain(&self, socket: usize) -> Option<Element> {
        match (&self.kind, socket) {
            (Kind::Subdivision(_), 1) => Some(Element::Vertex),
            (Kind::Subdivision(_), 2) => Some(Element::Edge),
            (Kind::SaveAttribute(save), _) => save.domain,
            _ => self.kind.mask_domain(),
        }
    }

    // Attribute reads a mesh but does not produce one. It cannot replace a
    // deleted geometry modifier or keep the source's preview hidden.
    fn geometry_sources(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.inputs
            .iter()
            .enumerate()
            .filter(|(slot, _)| {
                self.displayable()
                    && !self.constraint_input(*slot)
                    && !self.mask_input(*slot)
                    && !self.bone_input(*slot)
                    && !self.pair_input(*slot)
            })
            .filter_map(|(_, id)| *id)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Graph {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) containers: Vec<Container>,
    #[serde(default)]
    pub(crate) timeline: crate::timeline::Timeline,
    #[serde(serialize_with = "crate::parameter::serialize_nodes")]
    pub nodes: Vec<Node>,
    next_id: NodeId,
    #[serde(skip)]
    filters: cache::FilterCache,
    #[serde(skip)]
    splines: cache::SplineCache,
    #[serde(skip)]
    pub(crate) models: ModelCache,
    #[serde(skip)]
    pub(crate) parameter_cache: uv3d::parameters::Registry,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            containers: vec![],
            timeline: Default::default(),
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
            splines: Default::default(),
            models: Default::default(),
            parameter_cache: Default::default(),
        }
    }
}

impl Graph {
    pub(crate) fn trim_caches(&mut self, limit: u64) -> (u64, usize) {
        let fields = self.filters.trim(limit);
        let (models, evicted) = self.models.trim(limit - fields);
        (fields + models, evicted)
    }

    pub fn empty() -> Self {
        Self {
            containers: vec![],
            timeline: Default::default(),
            nodes: Vec::new(),
            next_id: 1,
            filters: Default::default(),
            splines: Default::default(),
            models: Default::default(),
            parameter_cache: Default::default(),
        }
    }

    // A disconnected Transform or Material can be wired to either type.
    fn curve_type(&self, mut id: NodeId) -> Option<bool> {
        loop {
            let node = self.source_node(id)?;
            if let Some(curve) = node.kind.fixed_curve_type() {
                return Some(curve);
            }
            id = node
                .primary_input()
                .or_else(|| node.inputs.get(1).copied().flatten())?;
        }
    }

    pub fn is_curve(&self, id: NodeId) -> bool {
        self.curve_type(id) == Some(true)
    }

    // Propagate types through pass-through nodes, including existing consumers
    // when replacing the input of a Transform or Material.
    fn accepts_type(&self, to: NodeId, slot: usize, curve: bool) -> bool {
        let mut pending = vec![(to, slot)];
        let mut seen = HashSet::new();
        while let Some((id, input)) = pending.pop() {
            if !seen.insert((id, input)) {
                continue;
            }
            let Some(n) = self.get(id) else {
                return false;
            };
            match n.kind {
                Kind::Constraint(_) | Kind::Render(_) => continue,
                Kind::Transform(_)
                | Kind::Material(_)
                | Kind::Viewer
                | Kind::Reroute
                | Kind::SplinesToPointPairs(_) => {
                    if n.inputs
                        .get(if input == 0 { 1 } else { 0 })
                        .copied()
                        .flatten()
                        .and_then(|other| self.curve_type(other))
                        .is_some_and(|c| c != curve)
                    {
                        return false;
                    }
                    if !n.kind.point_pairs() && (input == 0 || n.primary_input().is_none()) {
                        for child in &self.nodes {
                            if let Some(i) = child.inputs.iter().position(|v| *v == Some(id)) {
                                pending.push((child.id, i));
                            }
                        }
                    }
                }
                _ if n.kind.input_curve_type() != Some(curve) => {
                    return false;
                }
                _ => {}
            }
        }
        true
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        self.validate_timeline()?;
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
            if let Some(shader) = &node.shader {
                if !matches!(node.kind, Kind::Material(_)) {
                    return Err("Only Material nodes may own shader trees.");
                }
                shader.validate()?;
            }
            if node.attribute_name.contains(['\n', '\r'])
                || (!node.attribute_name.is_empty() && !node.attribute())
            {
                return Err("Invalid attribute name.");
            }
            for output in &node.outputs {
                if !node.attribute_output()
                    || (node.automatic_weights() && output.domain != Element::Vertex)
                    || (output.curve_domain.is_some()
                        && (node.kind.fixed_curve_type() != Some(true)
                            || output.domain != Element::Vertex))
                    || (matches!(node.kind, Kind::JoinCurve) && output.curve_domain.is_none())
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
        let mut stored = HashSet::new();
        for n in self.nodes.iter().filter(|n| !n.embedded.is_empty()) {
            if !matches!(n.kind, Kind::Mesh(Some(_)) | Kind::Curve(_)) {
                return Err("Only Mesh and Curve can store embedded attributes.");
            }
            for f in &n.embedded {
                if !(1..self.next_id).contains(&f.id)
                    || by_id.contains_key(&f.id)
                    || !stored.insert(f.id)
                    || f.name.trim().is_empty()
                    || f.name.contains(['\n', '\r'])
                    || f.curve_domain.is_some() != matches!(n.kind, Kind::Curve(_))
                    || (f.curve_domain.is_some() && f.data.domain != Element::Vertex)
                    || f.data.parts.keys().any(|k| k.source != n.id)
                {
                    return Err("Invalid embedded attribute.");
                }
            }
        }
        if self.next_id == NodeId::MAX
            || self.next_id == 0
            || by_id.keys().any(|&id| id == 0 || id >= self.next_id)
        {
            return Err("Duplicate or invalid node ID.");
        }
        let mut dependencies = uv3d::dependency::DependencyGraph::default();
        for (i, node) in self.nodes.iter().enumerate() {
            dependencies.add(i);
            let slots = node.inputs.len();
            let valid = match node.kind {
                Kind::Render(ref s) => {
                    !node.visible
                        && slots >= 3
                        && node.inputs.last() == Some(&None)
                        && node.inputs[2..slots - 1].iter().all(Option::is_some)
                        && s.valid()
                }
                Kind::Compositor(ref s) => !node.visible && slots == s.op.inputs() && s.valid(),
                Kind::Viewer | Kind::Reroute => slots == 1,
                Kind::Timeline => slots == 0 && !node.visible,
                Kind::Constraint(c) => !node.visible && slots == c.kind.inputs() && c.valid(),
                Kind::MergeTimeline(ref layers) => {
                    !node.visible
                        && slots >= 2
                        && node.inputs.contains(&None)
                        && slots == layers.len()
                        && layers.iter().all(|l| l.valid())
                }
                Kind::Addon(ref a) => slots == usize::from(!a.generator()) && a.valid(),
                Kind::SaveObj(_) => slots == 1 && !node.visible,
                Kind::Spline(ref s) => slots == 0 && s.valid(),
                Kind::CurvePrimitive(p) => slots == 0 && p.valid(),
                Kind::Curve(ref c) => {
                    (slots == 0 || slots >= 2 && node.inputs.contains(&None)) && c.valid()
                }
                Kind::CurveAttribute(_, ref a) => {
                    slots == 1 && !node.visible && a.domain == Element::Vertex
                }
                Kind::Mesh(ref data) => {
                    if let Some(data) = data {
                        data.geometry.validate()?;
                        if !data.valid_materials() {
                            return Err("Invalid mesh material.");
                        }
                    }
                    slots == 0
                }
                Kind::Source(ref shape) => {
                    shape.validate()?;
                    slots == 0
                }
                Kind::Transform(t) | Kind::Bone(t) => {
                    (slots == 2 || (slots == 3 && node.constraint_stack().is_some())) && t.valid()
                }
                Kind::Camera(c) => {
                    slots == 0
                        && c.transform.valid()
                        && (1.0..=175.).contains(&c.fov)
                        && (0.001..=1e7).contains(&c.height)
                }
                Kind::Material(m) => slots == 1 && m.valid(),
                Kind::BlendShape(BlendShape { ref mix, .. })
                | Kind::BoneDeform(BoneDeform { ref mix, .. }) => {
                    node.valid_group_inputs()
                        && node.valid_pairs(self.next_id)
                        && mix.valid(&node.inputs[1..])
                }
                Kind::AutomaticWeights => node.valid_group_inputs() && !node.visible,
                // Projects predating crease sockets have only the mesh input.
                Kind::Subdivision(s) => matches!(slots, 1 | 3) && s.levels <= MAX_LEVELS,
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
                Kind::JoinMesh | Kind::JoinCurve => slots >= 2 && node.inputs.contains(&None),
                Kind::CurveToMesh { .. } | Kind::MeshToCurve => slots == 2,
                Kind::ExtrudeCurve { distance, .. } => slots == 1 && distance.is_finite(),
                Kind::Subset => slots == 2,
                Kind::ApplySubset(_) => slots == 3,
                // Older projects have only the three mesh inputs.
                Kind::SurfaceDeform(s) => (3..=4).contains(&slots) && s.valid(),
                Kind::TransferMorphs(s) => slots == 4 && s.valid(),
                Kind::TransferAttributes(s) => slots == 1 && s.valid(),
                Kind::MeshDeform(s) => slots == 4 && s.valid(),
                Kind::Shrinkwrap(s) => slots == 3 && s.valid(),
                Kind::SelectPointPairs(ref s) => slots == 2 && !node.visible && s.valid(),
                Kind::SplinesToPointPairs(ref s) => slots == 2 && !node.visible && s.valid(),
                Kind::RigidAlignment(_) => slots == 3,
                Kind::SoftAlignment(s) => slots == 4 && s.valid(),
                Kind::FixSymmetry(s) => slots == 2 && s.valid(),
                Kind::Uv(ref s) => slots == 1 && s.valid(),
                Kind::Process(ref s) => slots == s.inputs() && s.valid(),
                // Older projects may omit Clone Source or both optional inputs.
                Kind::Sculpt(ref s) => matches!(slots, 1..=3) && s.valid(),
                Kind::SmoothMesh(s) => slots == 2 && s.valid(),
                Kind::LaplacianSmooth(s) => slots == 2 && s.valid(),
                Kind::CorrectiveSmooth(s) => slots == 2 && s.valid(),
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
                if node.kind.image_node() {
                    if named
                        || !node.kind.accepts_render_input(source, slot)
                        || (!seen.insert(id) && !node.kind.allows_repeated_inputs())
                    {
                        return Err("Invalid render or image connection.");
                    }
                    dependencies.edge(from, i);
                    continue;
                }
                if node.constraint() || source.constraint() || node.constraint_input(slot) {
                    if named || !node.accepts_constraint_link(slot, source) {
                        return Err("Invalid constraint connection.");
                    }
                    dependencies.edge(from, i);
                    continue;
                }
                if matches!(node.kind, Kind::MergeTimeline(_)) {
                    if named || !matches!(source.kind, Kind::Timeline) || !seen.insert(id) {
                        return Err("Merge Timeline requires distinct Timeline inputs.");
                    }
                    dependencies.edge(from, i);
                    continue;
                }
                let compatible = if matches!(node.kind, Kind::GetAttribute(_)) {
                    !named && source.attribute_output()
                } else {
                    (named || !source.automatic_weights())
                        && node.mask_input(slot) == (named || source.attribute())
                };
                if (!seen.insert(id) && !node.kind.allows_repeated_inputs())
                    || source.kind.sink()
                    || node.pair_input(slot) != source.kind.point_pairs()
                    || node.bone_input(slot) != source.bone()
                    || !compatible
                {
                    return Err("Invalid node connection.");
                }
                dependencies.edge(from, i);
            }
            seen.clear();
            for id in &node.attributes {
                let &from = by_id.get(id).ok_or("Missing attribute group source.")?;
                let source = &self.nodes[from];
                if !node.accepts_attributes(source)
                    || (node.weight_group()
                        && (source
                            .kind
                            .attribute_data()
                            .is_some_and(|a| a.domain != Element::Vertex)
                            || source
                                .outputs
                                .iter()
                                .any(|o| o.id == *id && o.domain != Element::Vertex)))
                    || !seen.insert(id)
                {
                    return Err("Invalid attribute group connection.");
                }
                dependencies.edge(from, i);
            }
        }
        // Check the whole graph, including hidden branches, without evaluating it.
        let mut types = vec![None; self.nodes.len()];
        for i in dependencies
            .schedule()
            .map_err(|_| "The node graph contains a cycle.")?
        {
            // Each edge of a Transform or Material carries the same geometry
            // type. Resolve it once in dependency order, including mask inputs.
            let node = &self.nodes[i];
            let mut ty = node.kind.input_curve_type();
            for (slot, id) in node.inputs.iter().enumerate() {
                let Some(id) = id else { continue };
                if node.kind.image_node() || node.constraint() || node.constraint_input(slot) {
                    continue;
                }
                if let Some(input) = types[by_id[id]] {
                    if ty.is_some_and(|expected| expected != input) {
                        return Err("Incompatible curve connection.");
                    }
                    ty = Some(input);
                }
            }
            types[i] = node.kind.fixed_curve_type().or(ty);
        }
        if !self.valid_ik_links() {
            return Err("IK needs a bone owner and targets independent of the solved chain.");
        }
        self.validate_parameter_links()?;
        self.validate_containers()?;
        if self.nodes.iter().any(|node| !node.valid_branches(self)) {
            return Err("Invalid spline branch.");
        }
        Ok(())
    }

    pub fn normalize_after_load(&mut self) {
        self.adopt_legacy_timeline();
        // A legacy save node inherits the domain of its old source. An
        // unloaded legacy file node has no domain information and uses Vertex.
        for node in &mut self.nodes {
            if matches!(node.kind, Kind::Curve(_)) {
                node.update_sockets();
                // Older Curve outputs stored the domain only on the field.
                for pin in &mut node.outputs {
                    if let Some(field) = node.embedded.iter().find(|f| f.id == pin.member) {
                        pin.curve_domain = field.curve_domain;
                    }
                }
            }
            if matches!(
                node.kind,
                Kind::LoopCut(_) | Kind::SurfaceDeform(_) | Kind::Subdivision(_) | Kind::Sculpt(_)
            ) {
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
        names::assign(&[], &mut self.nodes);
        self.seek(self.timeline.frame);
    }

    pub fn rename(&mut self, id: NodeId, requested: &str) {
        let requested = requested.trim();
        if !requested.is_empty() {
            let name = self.unique_name(requested, Some(id));
            if let Some(node) = self.get_mut(id) {
                node.name = name;
                if node.attribute() || node.bone() {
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
                if let Some((owner, field)) = self.embedded_field(id) {
                    return Some((mesh.or(Some(owner.id)), target.unwrap_or(field.data.domain)));
                }
                let (owner, output) = self.output(id)?;
                return Some((
                    mesh.or_else(|| owner.field_mesh()),
                    target.unwrap_or(output.domain),
                ));
            };
            let target = match &node.kind {
                Kind::GetAttribute(_) => {
                    if let Ok((modifier, source)) = self.attribute_choice(node) {
                        pending.push((
                            source,
                            target,
                            mesh.or_else(|| self.get(modifier)?.field_mesh()),
                        ));
                    }
                    continue;
                }
                // Automatic Weights uses each bone's stable ID as its vertex field key.
                Kind::Bone(_) => return Some((mesh, target.unwrap_or(Element::Vertex))),
                Kind::Attribute(a) | Kind::CurveAttribute(_, a) => {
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
        if let Some(node) = self.get(id).filter(|n| n.automatic_weights()) {
            return node.primary_input();
        }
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
            if let Some((_, field)) = self.embedded_field(id) {
                return Ok(FilterOutput::Weights(Cow::Borrowed(&field.data)));
            }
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
        let context = PoseContext::new(&[], Some(input));
        let evaluation = if primary.individual_pivot.is_some() {
            Evaluation::Full(&context)
        } else {
            Evaluation::Topology
        };
        self.append(input, &mut scene, evaluation);
        let data = if order
            .iter()
            .filter_map(|n| n.kind.attribute_data())
            .any(|field| !field.legacy_weights())
        {
            Attribute::filtered_fields(&scene, input, &order, &domains, &constants)?
        } else {
            primary.filtered(&scene, input, &order, &domains, &constants)
        };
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

    fn node_index(&self, id: NodeId) -> Option<usize> {
        // New nodes are appended in ID order. Deletions and named output
        // sockets can create gaps, and older project files can be unordered.
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        if self.nodes.get(index).is_some_and(|n| n.id == id) {
            return Some(index);
        }
        if self.nodes.len() > 32
            && let Ok(index) = self.nodes.binary_search_by_key(&id, |n| n.id)
        {
            return Some(index);
        }
        self.nodes.iter().position(|node| node.id == id)
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        Some(&self.nodes[self.node_index(id)?])
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let index = self.node_index(id)?;
        Some(&mut self.nodes[index])
    }

    #[cfg(test)]
    pub fn evaluate(&self) -> Scene {
        self.viewport_scene(None, &[])
    }

    pub fn evaluate_node(&self, id: NodeId) -> Scene {
        let mut scene = Scene::default();
        self.append(
            id,
            &mut scene,
            Evaluation::Full(&PoseContext::new(&[], Some(id))),
        );
        scene
    }

    // Editing a hidden upstream node temporarily previews just its output.
    pub fn viewport_scene(&self, edit: Option<NodeId>, preview: &[(NodeId, Transform)]) -> Scene {
        let mut scene = Scene::default();
        let context = PoseContext::new(preview, None);
        match edit.and_then(|id| self.get(id)) {
            Some(node) if node.attribute() => return self.attribute_preview(node.id),
            Some(node) if !node.visible => {
                self.append(node.id, &mut scene, Evaluation::Full(&context))
            }
            _ => {
                for node in self.nodes.iter().filter(|n| n.visible) {
                    self.models.preview_root(|| {
                        self.append(node.id, &mut scene, Evaluation::Full(&context))
                    });
                }
            }
        }
        scene
    }

    // The gizmo only needs the rotation up to the nearest join. Avoid
    // evaluating whole mesh branches or building masked deformations for it.
    pub fn input_orientation(&self, node: &Node) -> Quat {
        let mut source = node;
        let mut layers = Vec::new();
        let base = loop {
            match self.orientation_source(source) {
                OrientationSource::Fixed(q) => break q,
                OrientationSource::Pose(input) => {
                    layers.push(self.posed_transform(input, &[]));
                    source = input;
                }
            }
        };
        layers.into_iter().rev().fold(base, |rotation, t| {
            (t.world_rotation(t.orientation.basis(rotation)) * rotation).normalize()
        })
    }

    // Either an absolute basis or a transform whose pose must be solved first.
    fn orientation_source(&self, node: &Node) -> OrientationSource<'_> {
        let mut source = node.primary_input();
        while let Some(input) = source.and_then(|id| self.get(id)) {
            if input.muted {
                source = input.primary_input();
                continue;
            }
            match input.kind {
                Kind::Reroute | Kind::Viewer => {}
                Kind::Addon(ref a) if !a.generator() => {}
                Kind::Transform(_) if input.inputs[1].is_none() => {
                    return OrientationSource::Pose(input);
                }
                Kind::RigidAlignment(_) => {
                    // This rotation is fitted from geometry. Use the evaluated
                    // orientation so a subsequent local gizmo follows the fit.
                    if let Some(part) = self.evaluate_node(input.id).parts.first() {
                        return OrientationSource::Fixed(part.orientation);
                    }
                    break;
                }
                Kind::Transform(_)
                | Kind::BoneDeform(_)
                | Kind::BlendShape(_)
                | Kind::Material(_)
                | Kind::Uv(_)
                | Kind::Process(_)
                | Kind::Sculpt(_)
                | Kind::TransferAttributes(_)
                | Kind::TransferMorphs(_)
                | Kind::Subset
                | Kind::ApplySubset(_)
                | Kind::SurfaceDeform(_)
                | Kind::Shrinkwrap(_)
                | Kind::SoftAlignment(_)
                | Kind::FixSymmetry(_)
                | Kind::SmoothMesh(_)
                | Kind::LaplacianSmooth(_)
                | Kind::CorrectiveSmooth(_)
                | Kind::MeshDeform(_)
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
        OrientationSource::Fixed(Quat::IDENTITY)
    }

    // Transforms and materials preserve the input mesh's element identities.
    // A join introduces its own paths, even if its inputs share a primitive.
    fn topology(&self, mut id: NodeId) -> Option<NodeId> {
        loop {
            let node = self.get(id)?;
            if node.muted {
                id = node.primary_input()?;
                continue;
            }
            match node.kind {
                Kind::Reroute | Kind::Viewer => id = node.primary_input()?,
                Kind::Addon(ref a) => {
                    if a.generator() {
                        return Some(id);
                    } else {
                        id = node.primary_input()?;
                    }
                }
                Kind::Source(_)
                | Kind::Mesh(_)
                | Kind::Camera(_)
                | Kind::Render(_)
                | Kind::Compositor(_)
                | Kind::Bone(_)
                | Kind::Spline(_)
                | Kind::CurvePrimitive(_)
                | Kind::Curve(_)
                | Kind::JoinMesh
                | Kind::JoinCurve
                | Kind::CurveToMesh { .. }
                | Kind::ExtrudeCurve { .. }
                | Kind::MeshToCurve
                | Kind::Subset
                | Kind::Process(_)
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
                | Kind::BoneDeform(_)
                | Kind::BlendShape(_)
                | Kind::Material(_)
                | Kind::Uv(_)
                | Kind::Sculpt(_)
                | Kind::TransferAttributes(_)
                | Kind::TransferMorphs(_)
                | Kind::ApplySubset(_)
                | Kind::SurfaceDeform(_)
                | Kind::Shrinkwrap(_)
                | Kind::RigidAlignment(_)
                | Kind::SoftAlignment(_)
                | Kind::FixSymmetry(_)
                | Kind::SmoothMesh(_)
                | Kind::LaplacianSmooth(_)
                | Kind::CorrectiveSmooth(_)
                | Kind::MeshDeform(_) => id = node.primary_input()?,
                Kind::GetAttribute(_)
                | Kind::AutomaticWeights
                | Kind::SelectPointPairs(_)
                | Kind::SplinesToPointPairs(_)
                | Kind::Attribute(_)
                | Kind::CurveAttribute(..)
                | Kind::LoadAttribute(_)
                | Kind::SaveAttribute(_)
                | Kind::SaveObj(_)
                | Kind::Timeline
                | Kind::Constraint(_)
                | Kind::MergeTimeline(_)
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

    pub fn subdivision_crease(
        &self,
        node: &Node,
        socket: usize,
    ) -> Result<Option<Cow<'_, Attribute>>, &'static str> {
        let Some(&Some(id)) = node.inputs.get(socket) else {
            return Ok(None);
        };
        let mesh = node
            .primary_input()
            .ok_or("Connect a mesh to Subdivision.")?;
        let Some(source) = self
            .attribute_mesh(id)
            .filter(|&src| self.same_topology(src, mesh))
        else {
            return Err("Use a crease attribute from the input mesh.");
        };
        let data = self.evaluated_attribute(id)?;
        if Some(data.domain) != node.input_domain(socket) || !data.data_type.scalar() {
            return Err("Use a Boolean, Integer or Float attribute of the indicated domain.");
        }
        Ok(Some(if data.needs_projection() {
            Cow::Owned(data.projected(&self.evaluate_node(source), source))
        } else {
            data
        }))
    }

    pub fn modifier_mask(&self, node: &Node) -> Result<Option<Cow<'_, Attribute>>, &'static str> {
        let (geometry, mask_id) = match node.inputs.as_slice() {
            [_, _, deform, Some(mask)] if node.kind.deform() => (deform, mask),
            [geometry, _, _, Some(mask)] if matches!(node.kind, Kind::SoftAlignment(_)) => {
                (geometry, mask)
            }
            [geometry, _, Some(mask)]
                if matches!(node.kind, Kind::ApplySubset(_) | Kind::Shrinkwrap(_)) =>
            {
                (geometry, mask)
            }
            [geometry, Some(mask)] if node.kind.masked_modifier() => (geometry, mask),
            _ if matches!(node.kind, Kind::Subset | Kind::ApplySubset(_)) => {
                return Err("Connect a Face Attribute to select the subset.");
            }
            _ => return Ok(None),
        };
        let target = geometry.ok_or(if node.kind.deform() {
            "Connect the mesh to move to Deform."
        } else if matches!(node.kind, Kind::Shrinkwrap(_)) {
            "Connect the mesh to wrap to Source."
        } else {
            "Connect a mesh to the geometry input."
        })?;
        let attribute = match self.filter_output(*mask_id)? {
            FilterOutput::Weights(data) => {
                let source = self
                    .attribute_mesh(*mask_id)
                    .ok_or("Connect a mesh to the Attribute node.")?;
                if !self.same_topology(source, target) {
                    if node.kind.deform() {
                        return Err("Use a Vertex Attribute from the Deform mesh.");
                    }
                    if matches!(node.kind, Kind::Shrinkwrap(_)) {
                        return Err("Use a Vertex Attribute from the Source mesh.");
                    }
                    return Err("Attribute and modifier need the same mesh.");
                }
                if !data.data_type.scalar() {
                    return Err("Masks require a Boolean, Integer or Float attribute.");
                }
                if data.needs_projection() {
                    Cow::Owned(data.projected(&self.evaluate_node(source), source))
                } else {
                    data
                }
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
        if matches!(node.kind, Kind::MeshToCurve) {
            if attribute.domain != Element::Edge {
                return Err("Mesh to Curve needs an Edge Attribute.");
            }
            // A connected, empty selection produces an empty curve.
            return Ok(Some(attribute));
        }
        if node.kind.weighted_deform() {
            // A blank attribute is a valid starting point for painting influence.
            if attribute.domain != Element::Vertex {
                return Err("Connect a Vertex Attribute to Influence.");
            }
            return Ok(Some(attribute));
        }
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
        let topology = PoseContext::new(&[], Some(root));
        let poses = match evaluation {
            Evaluation::Topology => &topology,
            Evaluation::Full(context) => context,
        };
        // Cross-part modifiers need all input paths at once. A return marker
        // pauses downstream layers until those paths have been visited.
        // Keep this iterative even for deeply nested graphs.
        // Each input can produce any number of parts. Most nodes fit inline.
        type Collect = smallvec::SmallVec<[usize; 3]>;
        let start = scene.parts.len();
        let mut stack = vec![(
            root,
            None::<(Material, Option<&Arc<crate::material::Tree>>)>,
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
            if node.muted {
                if let Some(input) = node.primary_input() {
                    stack.push((input, material, slots, layers, None));
                }
                continue;
            }
            // Resolve attachments after all the local and connected splines have
            // received their transforms, including masks above this group.
            if !node.branches.is_empty() && matches!(node.kind, Kind::Curve(_) | Kind::JoinCurve) {
                if let Some(start) = finish {
                    node.attach_branches(&mut scene.parts[start[0]..], slots.len());
                    continue;
                }
                stack.push((
                    id,
                    None,
                    slots.clone(),
                    Vec::new(),
                    Some(smallvec::smallvec![scene.parts.len()]),
                ));
            }
            let mut emit_spline = |path, spline, controls, fallback| {
                let mut part = Part::new(
                    root,
                    id,
                    path,
                    controls,
                    material.map(|m| m.0).or(fallback).unwrap_or_default(),
                );
                part.shader = material.and_then(|m| m.1).cloned();
                part.spline = Some(spline);
                self.apply_layers(scene, part, &layers);
            };
            match &node.kind {
                Kind::Camera(_) | Kind::Render(_) | Kind::Compositor(_) => continue,
                Kind::Bone(_) => {
                    self.append_bone(node, scene, evaluation, poses);
                    continue;
                }
                Kind::Spline(s) => {
                    emit_spline(slots, s.clone(), self.splines.controls(id, None, s), None);
                    continue;
                }
                Kind::CurvePrimitive(p) => {
                    let (spline, controls) = self.splines.generated(id, *p);
                    emit_spline(slots, spline, controls, None);
                    continue;
                }
                Kind::Curve(c) => {
                    for (slot, s) in &c.splines {
                        let mut path = slots.clone();
                        path.push(*slot);
                        emit_spline(
                            path,
                            s.clone(),
                            self.splines.controls(id, Some(*slot), s),
                            c.materials.get(slot).copied(),
                        );
                    }
                    if node.inputs.is_empty() {
                        continue;
                    }
                }
                Kind::Mesh(Some(data)) => {
                    let mut part = Part::new(
                        root,
                        id,
                        slots,
                        Primitive::Obj(Some(data.geometry.clone())),
                        material.map_or(data.material, |m| m.0),
                    );
                    part.shader = material.and_then(|m| m.1).cloned();
                    if material.is_none() {
                        part.material_ranges = data.ranges.clone();
                    }
                    self.apply_layers(scene, part, &layers);
                    continue;
                }
                Kind::Mesh(None) | Kind::Source(Primitive::Obj(None)) => continue,
                Kind::Addon(a) => {
                    if a.generator() {
                        if let Some(shape) = a.generate(id, self.timeline) {
                            let mut part = Part::new(
                                root,
                                id,
                                slots,
                                shape,
                                material.map(|m| m.0).unwrap_or_default(),
                            );
                            part.shader = material.and_then(|m| m.1).cloned();
                            self.apply_layers(scene, part, &layers);
                        }
                        continue;
                    }
                    layers.push((Layer::Addon(id, a), slots.len()));
                }
                Kind::Source(shape) => {
                    let mut part = Part::new(
                        root,
                        id,
                        slots,
                        shape.clone(),
                        material.map(|m| m.0).unwrap_or_default(),
                    );
                    part.shader = material.and_then(|m| m.1).cloned();
                    self.apply_layers(scene, part, &layers);
                    continue;
                }
                Kind::Subset
                | Kind::ApplySubset(_)
                | Kind::CurveToMesh { .. }
                | Kind::ExtrudeCurve { .. }
                | Kind::MeshToCurve
                | Kind::SurfaceDeform(_)
                | Kind::TransferMorphs(_)
                | Kind::Shrinkwrap(_)
                | Kind::RigidAlignment(_)
                | Kind::SoftAlignment(_)
                | Kind::BoneDeform(_)
                | Kind::BlendShape(_)
                | Kind::Uv(_)
                | Kind::Process(_)
                | Kind::Sculpt(_)
                | Kind::FixSymmetry(_)
                | Kind::SmoothMesh(_)
                | Kind::LaplacianSmooth(_)
                | Kind::CorrectiveSmooth(_)
                | Kind::MeshDeform(_)
                | Kind::Merge(_)
                | Kind::Fill(_)
                | Kind::BridgeEdgeLoops(_) => {
                    let inputs = match node.kind {
                        Kind::Process(ref s) => s.inputs(),
                        Kind::BlendShape(_) => node.inputs.len() - 1,
                        Kind::SurfaceDeform(_) | Kind::MeshDeform(_) | Kind::TransferMorphs(_) => 3,
                        Kind::ApplySubset(_)
                        | Kind::Shrinkwrap(_)
                        | Kind::CurveToMesh { .. }
                        | Kind::RigidAlignment(_)
                        | Kind::SoftAlignment(_) => 2,
                        _ => 1,
                    };
                    if finish.is_none() {
                        if matches!(
                            node.kind,
                            Kind::Process(crate::modeling::Process::Cache { frozen: None })
                        ) && matches!(evaluation, Evaluation::Full(context) if context.preview.is_empty())
                            && let Some(part) = crate::modeling::disk::sample(self, id, root)
                        {
                            self.append_parts(scene, [part], &slots, material, &layers);
                            continue;
                        }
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
                    let mut starts = finish.unwrap_or_default();
                    let slot = starts.len();
                    if slot < inputs {
                        starts.push(scene.parts.len());
                        stack.push((id, material, slots, layers, Some(starts)));
                        // Muted targets can be entire modeling branches. Skip their evaluation.
                        if let Some(input) = node.inputs[slot]
                            && !matches!(&node.kind,Kind::Process(s) if s.pinned())
                            && (slot == 0
                                || !matches!(node.kind, Kind::BlendShape(_))
                                || node.shape_weight(input) > 0.)
                        {
                            stack.push((input, None, Vec::new(), Vec::new(), None));
                        }
                        continue;
                    }
                    combining -= 1;
                    let first = starts[0];
                    let mut parts = scene.parts.split_off(first);
                    let upstream_shader = parts.first().and_then(|p| p.shader.clone());
                    let timer = std::time::Instant::now();
                    match node.kind {
                        Kind::BlendShape(_) => {
                            starts.push(first + parts.len());
                            self.apply_shapes(node, &mut parts, &starts);
                        }
                        Kind::CurveToMesh { .. }
                        | Kind::ExtrudeCurve { .. }
                        | Kind::MeshToCurve => {
                            let path_count = if inputs == 2 {
                                starts[1] - first
                            } else {
                                parts.len()
                            };
                            let mask = self.modifier_mask(node);
                            parts = self.models.convert_geometry(
                                node,
                                root,
                                parts,
                                path_count,
                                mask.as_ref().map(|m| m.as_deref()).map_err(|&e| e),
                            );
                        }
                        Kind::SurfaceDeform(_) | Kind::MeshDeform(_) | Kind::TransferMorphs(_) => {
                            let mut deform = parts.split_off(starts[2] - first);
                            let (source, target) = parts.split_at(starts[1] - first);
                            if let Ok(mask) = self.modifier_mask(node) {
                                self.models.deform(
                                    node,
                                    source,
                                    target,
                                    &mut deform,
                                    mask.as_deref(),
                                );
                            }
                            parts = deform;
                        }
                        Kind::BoneDeform(_) => {
                            self.apply_bones(node, &mut parts, poses);
                        }
                        Kind::Uv(ref s) => self.models.uv(id, &mut parts, s),
                        Kind::Process(ref s) => {
                            let target = if inputs == 2 {
                                parts.split_off(starts[1] - first)
                            } else {
                                Vec::new()
                            };
                            self.models.process(node, root, s, &mut parts, &target);
                        }
                        Kind::Sculpt(ref sculpt) => sculpt.apply(&mut parts),
                        Kind::FixSymmetry(settings) => {
                            if let Ok(mask) = self.modifier_mask(node) {
                                self.models
                                    .fix_symmetry(id, &mut parts, settings, mask.as_deref());
                            }
                        }
                        Kind::SmoothMesh(_)
                        | Kind::LaplacianSmooth(_)
                        | Kind::CorrectiveSmooth(_) => {
                            if let Ok(mask) = self.modifier_mask(node) {
                                self.models.smooth_mesh(node, &mut parts, mask.as_deref());
                            }
                        }
                        Kind::RigidAlignment(_) | Kind::SoftAlignment(_) => {
                            let target = parts.split_off(starts[1] - first);
                            let data = self.alignment_pairs(node);
                            let mask = self.modifier_mask(node);
                            self.models.align(
                                node,
                                &mut parts,
                                &target,
                                data,
                                mask.as_ref().map(|m| m.as_deref()).map_err(|&e| e),
                            );
                        }
                        Kind::Shrinkwrap(settings) => {
                            let target = parts.split_off(starts[1] - first);
                            if let Ok(mask) = self.modifier_mask(node) {
                                self.models.shrinkwrap(
                                    id,
                                    &mut parts,
                                    &target,
                                    settings,
                                    mask.as_deref(),
                                );
                            }
                        }
                        Kind::ApplySubset(shared) => {
                            let subset = parts.split_off(starts[1] - first);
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
                            layers.push((
                                Layer::Model(node, first, ModelInputs::Selection(Some(mask))),
                                slots.len(),
                            ));
                        }
                        _ => {
                            if let Ok(mask) = self.modifier_mask(node)
                                && !self.models.combine_parts(node, &mut parts, mask.as_deref())
                            {
                                layers.push((
                                    Layer::Model(node, first, ModelInputs::Selection(mask)),
                                    slots.len(),
                                ));
                            }
                        }
                    }
                    // A topology operation can replace the input Part. Its
                    // surface still belongs to the upstream material.
                    if parts.len() == 1
                        && parts[0].shader.is_none()
                        && !matches!(&node.kind,Kind::Process(s) if s.pinned())
                        && inputs == 1
                    {
                        parts[0].shader = upstream_shader;
                    }
                    if inputs > 1 && !node.kind.converts_geometry() {
                        applied.insert(id, parts.clone());
                    }
                    self.models.measured(id, 0, timer, &parts);
                    self.append_parts(scene, parts, &slots, material, &layers);
                    continue;
                }
                Kind::Transform(_) => {
                    // Cross-part topology depends on upstream transforms even if
                    // the caller only requested connectivity for a filter.
                    if (combining > 0 || matches!(evaluation, Evaluation::Full(_)))
                        && let Ok(mask) = self.transform_mask(node)
                    {
                        let transform = poses.transform(self, node);
                        layers.push((Layer::Transform(transform, mask), slots.len()));
                    }
                }
                Kind::Viewer | Kind::Reroute => {}
                Kind::Material(m) => {
                    material.get_or_insert((*m, node.shader.as_ref()));
                }
                Kind::JoinMesh | Kind::JoinCurve | Kind::TransferAttributes(_) => {}
                Kind::Subdivision(s) => {
                    let fields = if s.levels > 0
                        && s.method == crate::modeling::Method::CatmullClark
                        && node.inputs.iter().skip(1).any(Option::is_some)
                    {
                        let creases =
                            [1, 2].map(|slot| self.subdivision_crease(node, slot).ok().flatten());
                        ModelInputs::Creases(Arc::new(creases))
                    } else {
                        ModelInputs::Selection(None)
                    };
                    layers.push((Layer::Model(node, scene.parts.len(), fields), slots.len()));
                }
                Kind::LoopCut(_)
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
                        layers.push((
                            Layer::Model(node, scene.parts.len(), ModelInputs::Selection(mask)),
                            slots.len(),
                        ));
                    }
                }
                Kind::GetAttribute(_)
                | Kind::AutomaticWeights
                | Kind::SelectPointPairs(_)
                | Kind::SplinesToPointPairs(_)
                | Kind::Attribute(_)
                | Kind::CurveAttribute(..)
                | Kind::LoadAttribute(_)
                | Kind::SaveAttribute(_)
                | Kind::SaveObj(_)
                | Kind::Timeline
                | Kind::Constraint(_)
                | Kind::MergeTimeline(_)
                | Kind::SmoothAttribute(_)
                | Kind::ConvertAttribute(_)
                | Kind::InvertAttribute
                | Kind::RemapAttribute(_)
                | Kind::AttributeMath(_) => continue,
            }
            // Move the transform stack down a linear chain. Only joins
            // branch, so only those need copies for the other inputs.
            if node.group_input() {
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
        Scene::resolve_branches(&mut scene.parts[start..]);
    }

    fn append_parts(
        &self,
        scene: &mut Scene,
        parts: impl IntoIterator<Item = Part>,
        slots: &[usize],
        material: Option<(Material, Option<&Arc<crate::material::Tree>>)>,
        layers: &[(Layer<'_>, usize)],
    ) {
        for mut part in parts {
            part.key.slots.splice(..0, slots.iter().copied());
            if let Some((m, shader)) = material {
                part.material = m;
                part.shader = shader.cloned();
                part.range_shaders = Arc::default();
                part.material_ranges = Arc::default();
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
                Layer::Addon(id, a) => a.modify(*id, self.timeline, &mut part),
                Layer::Transform(transform, mask) => {
                    part.transform(*transform, mask.as_deref(), *depth)
                }
                Layer::Model(modifier, first, fields) => {
                    let timer = std::time::Instant::now();
                    let subset = matches!(modifier.kind, Kind::Subset);
                    if let Ok(Some(data)) = self.models.evaluate(
                        modifier,
                        &mut part,
                        scene.parts.len() - first,
                        fields,
                        *depth,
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
                    self.models.measured(
                        modifier.id,
                        scene.parts.len() - first,
                        timer,
                        std::slice::from_ref(&part),
                    );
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

    pub(crate) fn downstream(&self, id: NodeId) -> HashSet<NodeId> {
        let mut found = HashSet::from([id]);
        // Appending after a leaf is common. Skip the reverse index when
        // there are no consumers and no named outputs to visit.
        if self.get(id).is_none_or(|n| n.outputs.is_empty())
            && !self.nodes.iter().any(|n| n.uses(id))
        {
            return found;
        }
        let mut users = ahash::HashMap::<NodeId, smallvec::SmallVec<[NodeId; 1]>>::default();
        for node in &self.nodes {
            for &input in node.inputs.iter().flatten().chain(&node.attributes) {
                users.entry(input).or_default().push(node.id);
            }
            for pin in &node.outputs {
                users.entry(node.id).or_default().push(pin.id);
            }
        }
        let mut stack = vec![id];
        while let Some(source) = stack.pop() {
            for &user in users.get(&source).into_iter().flatten() {
                if found.insert(user) {
                    stack.push(user);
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
        if target.kind.image_node() {
            let Some(slot) = target.input_slot(socket) else {
                return false;
            };
            if source.id != from
                || !target.kind.accepts_render_input(source, slot)
                || target.inputs[slot] == Some(from)
                || (!target.kind.allows_repeated_inputs() && target.inputs.contains(&Some(from)))
                || self.downstream(to).contains(&from)
            {
                return false;
            }
            let node = self.get_mut(to).unwrap();
            if let Kind::Compositor(c) = &mut node.kind {
                c.clear_source_socket(slot);
            }
            node.inputs[slot] = Some(from);
            node.update_sockets();
            return true;
        }
        if target.constraint() || source.constraint() || target.constraint_input(socket) {
            if source.id != from
                || !target.accepts_constraint_link(socket, source)
                || target.inputs.get(socket) == Some(&Some(from))
                || self.downstream(to).contains(&from)
            {
                return false;
            }
            let target = self.get_mut(to).unwrap();
            let original = target.inputs.clone();
            if socket == target.inputs.len() {
                target.inputs.push(Some(from));
            } else {
                target.inputs[socket] = Some(from);
            }
            if !self.valid_ik_links() {
                self.get_mut(to).unwrap().inputs = original;
                return false;
            }
            if socket == 1
                && let Kind::Constraint(c) = &mut self.get_mut(to).unwrap().kind
            {
                c.inverse = None;
            }
            self.filters.clear();
            return true;
        }
        if matches!(target.kind, Kind::MergeTimeline(_)) {
            if !matches!(source.kind, Kind::Timeline)
                || source.id != from
                || socket >= target.inputs.len()
                || target.inputs.contains(&Some(from))
            {
                return false;
            }
            let target = self.get_mut(to).unwrap();
            // Replacing a layer's source keeps its envelope. Explicitly
            // disconnecting a layer removes its curve in update_sockets.
            if let Some(old) = target.inputs[socket].replace(from) {
                target.remap_weight_keys(|id| Some(if id == old { from } else { id }));
            }
            target.update_sockets();
            self.refresh_merge(to);
            return true;
        }
        if target.attribute_group(socket) {
            if !target.accepts_attributes(source)
                || (target.weight_group() && !self.weight_input(from))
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
                || self.is_curve(from)
                || !source.attribute_output()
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
            || target.pair_input(slot) != source.kind.point_pairs()
            || (source.automatic_weights() && source.id == from)
            || target.bone_input(slot) != source.bone()
            || self
                .curve_type(from)
                .is_some_and(|curve| !self.accepts_type(to, slot, curve))
            || (source.id != from || source.attribute()) != target.mask_input(socket)
            || target.inputs[slot] == Some(from)
            || (target.inputs.contains(&Some(from)) && !target.kind.allows_repeated_inputs())
        {
            return false;
        }
        if target.mask_input(socket)
            && let Some(domain) = self.attribute_domain(from)
            && match target.kind {
                Kind::SaveAttribute(ref save) => save.domain != Some(domain),
                _ => target.input_domain(socket).is_some_and(|d| d != domain),
            }
        {
            return false;
        }
        if self.downstream(to).contains(&from) {
            return false;
        }
        let Some(node) = self.get_mut(to) else {
            return false;
        };
        let previous = node.inputs[slot].replace(from);
        if !self.valid_ik_links() {
            self.get_mut(to).unwrap().inputs[slot] = previous;
            return false;
        }
        let node = self.get_mut(to).unwrap();
        node.update_sockets();
        if slot == 1 && matches!(node.kind, Kind::ApplySubset(_)) {
            self.complete_subset_inputs(to, from);
        } else if node.automatic_weights() && slot > 0 {
            self.rebind_outputs();
        } else if node.hides_input(slot) {
            self.get_mut(from).unwrap().visible = false;
            self.restore_display(previous);
        }
        if slot == 0 && previous.is_some() {
            self.prune_branches();
        }
        self.prune_parameter_links();
        true
    }

    // Disconnect a specific link, including just one member of a group.
    pub fn disconnect(&mut self, id: NodeId, slot: usize) {
        if let Some(node) = self.get_mut(id)
            && let Some(input) = node.inputs.get_mut(slot)
        {
            let previous = input.take();
            node.update_sockets();
            if matches!(node.kind, Kind::MergeTimeline(_)) {
                self.refresh_merge(id);
                return;
            }
            if node.hides_input(slot) {
                self.restore_display(previous);
            }
            self.prune_branches();
            self.prune_parameter_links();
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
                    node.prune_pairs();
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
        let copies = ids.iter().filter_map(|&id| self.get(id).cloned()).collect();
        let containers = self.containers.clone();
        let (selection, remap) = self.insert_copies(copies, &containers);
        self.duplicate_timelines(ids, &remap);
        selection
    }

    fn insert_copies(
        &mut self,
        mut copies: Vec<Node>,
        containers: &[Container],
    ) -> (Vec<NodeId>, HashMap<NodeId, NodeId>) {
        let mut remap = HashMap::new();
        for node in &mut copies {
            if node.attribute() && node.attribute_name.is_empty() {
                node.attribute_name = node.name.clone();
            }
            remap.insert(node.id, self.next_id);
            node.id = self.next_id;
            self.next_id += 1;
            for field in &mut node.embedded {
                remap.insert(field.id, self.next_id);
                field.id = self.next_id;
                self.next_id += 1;
                field.data.parts = std::mem::take(&mut field.data.parts)
                    .into_iter()
                    .map(|(mut key, value)| {
                        key.source = node.id;
                        (key, value)
                    })
                    .collect();
            }
            for output in &mut node.outputs {
                remap.insert(output.id, self.next_id);
                output.id = self.next_id;
                self.next_id += 1;
            }
        }
        names::assign(&self.nodes, &mut copies);
        // Keep external inputs shared. Only wires within the copied subgraph
        // should point to the new nodes, regardless of selection order.
        let mut selection = Vec::with_capacity(copies.len());
        for mut node in copies {
            if let Kind::Addon(a) = &mut node.kind {
                a.clear_cache();
            }
            node.remap_bindings(&remap);
            node.viewport_transform = false;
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
            if let Kind::Sculpt(sculpt) = &mut node.kind {
                sculpt.remap(&remap);
            }
            let remap_weights = if let Some(mix) = node.kind.target_mix_mut() {
                mix.remap_targets(&remap);
                true
            } else {
                node.is_merge()
            };
            if remap_weights {
                node.remap_weight_keys(|id| Some(remap.get(&id).copied().unwrap_or(id)));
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
            if self.get(id).is_some_and(|node| !node.branches.is_empty()) {
                self.remap_branches(id, &remap);
            }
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
            if reader.weight_group() {
                self.remap_pairs(id, &remap);
                continue;
            }
            if let Kind::GetAttribute(Some(source)) = reader.kind
                && let Some(&copy) = remap.get(&source)
                && let Some(op) = reader.inputs[0]
                && self.attribute_members(op).contains(&copy)
            {
                self.get_mut(id).unwrap().kind = Kind::GetAttribute(Some(copy));
            }
        }
        // Generated field names follow the copied bone's unique name. Wait
        // until all named outputs have been remapped, including downstream pins.
        for &id in &selection {
            if self.get(id).is_some_and(Node::bone) {
                self.sync_field_name(id);
            }
        }
        self.copy_containers(containers, &remap);
        (selection, remap)
    }

    pub fn clear(&mut self) {
        self.reset_timeline_source();
        self.containers.clear();
        self.nodes.clear();
        self.splines = Default::default();
        self.filters.clear();
        self.models.clear();
    }

    pub fn remove(&mut self, ids: &[NodeId]) {
        self.trim_containers(ids);
        self.remove_timelines(ids);
        for &id in ids {
            self.splines.remove(id);
        }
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
        let mut reparented = Vec::new();
        for node in &mut self.nodes {
            node.attributes.retain(|id| !ids.contains(id));
            for i in 0..node.inputs.len() {
                let mut input = node.inputs[i];
                while let Some(old) = input.and_then(|id| removed.get(&id)) {
                    if old.constraint() {
                        input = old.inputs[0];
                        continue;
                    }
                    if node.constraint() {
                        // A deleted target must never silently become its parent or mesh.
                        input = None;
                        break;
                    }
                    if old.bone() {
                        input = if node.bone_group() {
                            None
                        } else {
                            old.inputs[0]
                        };
                        continue;
                    }
                    if matches!(node.kind, Kind::GetAttribute(_))
                        || matches!(old.kind, Kind::GetAttribute(_))
                        || old.kind.converts_geometry()
                    {
                        input = None;
                        break;
                    }
                    if old.kind.attribute_filter() && old.inputs.len() == 1 {
                        input = old.inputs[0];
                        continue;
                    }
                    if matches!(
                        old.kind,
                        Kind::ApplySubset(_) | Kind::BlendShape(_) | Kind::Sculpt(_)
                    ) || old.kind.weighted_deform()
                        || old.kind.alignment()
                    {
                        input = old.primary_input();
                        continue;
                    }
                    let mut sources = old.geometry_sources();
                    input = sources.next().filter(|_| sources.next().is_none());
                }
                input = input.filter(|id| !ids.contains(id));
                if node.inputs[i] != input {
                    let replacement = input.filter(|id| {
                        node.kind.allows_repeated_inputs() || !node.inputs.contains(&Some(*id))
                    });
                    if i == 0
                        && node.bone()
                        && let Some(parent) = replacement
                    {
                        reparented.push((node.id, parent));
                    }
                    node.replace_geometry_input(i, replacement);
                }
            }
            node.update_sockets();
        }
        // Removing a middle joint can bring the target into a fixed-length
        // chain. Keep the safe bypasses and leave any conflicting bone detached.
        if !reparented.is_empty() && !self.valid_ik_links() {
            for &(id, _) in &reparented {
                self.get_mut(id).unwrap().inputs[0] = None;
            }
            for (id, parent) in reparented {
                self.get_mut(id).unwrap().inputs[0] = Some(parent);
                if !self.valid_ik_links() {
                    self.get_mut(id).unwrap().inputs[0] = None;
                }
            }
        }
        self.prune_branches();
        self.rebind_outputs();
        self.prune_parameter_links();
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
        if self.active_merge().is_some() {
            self.seek(self.timeline.frame);
        }
    }

    pub fn add_transform(
        &mut self,
        source: NodeId,
        transform: Transform,
        attribute: Option<Attribute>,
    ) -> NodeId {
        let input = attribute.map_or(source, |a| {
            let kind = if self.is_curve(source) {
                Kind::CurveAttribute(CurveDomain::Point, a)
            } else {
                Kind::Attribute(a)
            };
            self.add(kind, Some(source))
        });
        self.add(Kind::Transform(transform), Some(input))
    }

    fn add_deform(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let wrap = matches!(kind, Kind::Shrinkwrap(_));
        let geometry_count = match kind {
            _ if kind.single_mesh_deform() => 1,
            Kind::Shrinkwrap(_) => 2,
            _ => 3,
        };
        let primary = if kind.deform() { 2 } else { 0 };
        let meshes: Vec<_> = selected
            .iter()
            .copied()
            .filter(|&id| self.get(id).is_some_and(Node::mesh))
            .take(geometry_count)
            .collect();
        let mut inputs = vec![None; geometry_count + 1];
        if let [only] = meshes.as_slice() {
            inputs[primary] = Some(*only);
        } else {
            for (slot, &id) in meshes.iter().enumerate() {
                inputs[slot] = Some(id);
            }
        }
        // A selected field can supply the moving mesh and its influence.
        for &id in selected {
            let Some((Some(mesh), Element::Vertex)) = self.attribute_context(id) else {
                continue;
            };
            if wrap && meshes.len() == 1 && !self.same_topology(mesh, meshes[0]) {
                // A source attribute and a separate target are sufficient.
                inputs[1] = inputs[0].take();
            }
            if inputs[primary].is_none_or(|d| self.same_topology(d, mesh)) {
                inputs[primary].get_or_insert(mesh);
                inputs[geometry_count] = Some(id);
                break;
            }
        }
        // Single-mesh deformers insert into the current branch like a Transform.
        if kind.single_mesh_deform() {
            return self.add_node(kind, inputs[0], inputs[1]);
        }
        self.add_branch(kind, inputs, geometry_count, primary)
    }

    fn add_conversion(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let paths = !matches!(kind, Kind::MeshToCurve);
        let mut sources = selected
            .iter()
            .copied()
            .filter(|&id| self.get(id).is_some_and(Node::mesh) && self.is_curve(id) == paths);
        let mut first = sources.next();
        if matches!(kind, Kind::ExtrudeCurve { .. }) {
            let input = first.map(|id| self.transform_output(id));
            return self.add_branch(kind, vec![input], 1, 0);
        }
        let second = if paths {
            sources.find(|&id| Some(id) != first)
        } else {
            selected.iter().copied().find(|&id| {
                if self.is_curve(id) {
                    return false;
                }
                let Some((Some(mesh), Element::Edge)) = self.attribute_context(id) else {
                    return false;
                };
                if first.is_some_and(|src| !self.same_topology(src, mesh)) {
                    return false;
                }
                first.get_or_insert(mesh);
                true
            })
        };
        self.add_branch(kind, vec![first, second], if paths { 2 } else { 1 }, 0)
    }

    // Multi-input and type-changing nodes start a new branch. Existing
    // consumers must keep their original, type-compatible connections.
    pub(crate) fn add_branch(
        &mut self,
        kind: Kind,
        inputs: Vec<Option<NodeId>>,
        geometry_count: usize,
        primary: usize,
    ) -> NodeId {
        let mut position = [0.; 2];
        if let Some(bottom) = self
            .nodes
            .iter()
            .filter(|n| inputs.iter().all(Option::is_none) || inputs.contains(&Some(n.id)))
            .max_by(|a, b| a.position[1].total_cmp(&b.position[1]))
        {
            let meshes = inputs[..geometry_count]
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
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
        if inputs.get(primary).is_some_and(Option::is_some) && !kind.point_pairs() {
            // A parent bone stays visible alongside its child.
            let first = usize::from(matches!(kind, Kind::Bone(_)));
            for &id in inputs[first..geometry_count].iter().flatten() {
                self.get_mut(id).unwrap().visible = false;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let visible =
            !matches!(kind, Kind::AutomaticWeights) && !kind.point_pairs() && !kind.image_node();
        let mut node = Node::new(id, kind, position, inputs, visible);
        node.name = self.unique_name(&node.name, None);
        self.nodes.push(node);
        id
    }

    // Selection order defines A and B, including for subtraction and division.
    pub fn add_from_selection(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        if kind.image_node() {
            let inputs = crate::render::inputs(self, &kind, selected);
            return self.add_branch(kind, inputs, 0, 0);
        }
        if let Kind::Constraint(settings) = kind {
            return self.add_constraint(settings, selected);
        }
        if matches!(kind, Kind::MergeTimeline(_)) {
            let mut sources = Vec::new();
            for &id in selected {
                if self
                    .get(id)
                    .is_some_and(|n| matches!(n.kind, Kind::Timeline))
                    && !sources.contains(&id)
                {
                    sources.push(id);
                }
            }
            if sources.is_empty() {
                sources.extend(self.timelines().map(|n| n.id));
            }
            let id = self.add_node(kind, None, None);
            if !sources.is_empty() {
                let mut position = [0., f32::NEG_INFINITY];
                for &src in &sources {
                    let [x, y] = self.get(src).unwrap().position;
                    position[0] += x / sources.len() as f32;
                    position[1] = position[1].max(y + ROW_STEP);
                }
                let n = self.get_mut(id).unwrap();
                n.position = position;
                n.inputs = sources.into_iter().map(Some).collect();
                n.update_sockets();
                self.activate_timeline(Some(id));
            }
            return id;
        }
        if kind.alignment() || kind.point_pairs() {
            return self.add_alignment(kind, selected);
        }
        if matches!(kind, Kind::BlendShape(_)) {
            return self.add_blend_shape(kind, selected);
        }
        if matches!(kind, Kind::BoneDeform(_) | Kind::AutomaticWeights) {
            return self.add_rig_node(kind, selected);
        }
        if matches!(kind, Kind::Bone(_)) {
            return self.add_bone(kind, selected);
        }
        if kind.converts_geometry() {
            return self.add_conversion(kind, selected);
        }
        if matches!(kind, Kind::Curve(_)) {
            let id = self.add_node(kind, None, None);
            let mut bottom = None::<[f32; 2]>;
            for &input in selected {
                if !self.is_curve(input) || !self.get(input).is_some_and(Node::mesh) {
                    continue;
                }
                let target = self.get_mut(id).unwrap();
                if target.inputs.is_empty() {
                    target.inputs = vec![None, None];
                }
                if self.connect(input, id, 0) {
                    let n = self.get_mut(input).unwrap();
                    n.visible = false;
                    if bottom.is_none_or(|p| p[1] <= n.position[1]) {
                        bottom = Some(n.position);
                    }
                }
            }
            if let Some([x, y]) = bottom {
                self.get_mut(id).unwrap().position = [x, y + ROW_STEP];
            }
            return id;
        }
        let meshes;
        let selected = if matches!(
            kind,
            Kind::Transform(_)
                | Kind::Material(_)
                | Kind::Viewer
                | Kind::Reroute
                | Kind::CurveAttribute(..)
        ) {
            selected
        } else {
            meshes = selected
                .iter()
                .copied()
                .filter(|&id| !self.is_curve(id))
                .collect::<Vec<_>>();
            &meshes
        };
        if kind.weighted_deform() {
            return self.add_deform(kind, selected);
        }
        if matches!(&kind, Kind::Process(s) if s.inputs()==2) {
            let mut meshes = selected
                .iter()
                .copied()
                .filter(|&id| self.get(id).is_some_and(Node::mesh));
            let inputs = vec![meshes.next(), meshes.next()];
            return self.add_branch(kind, inputs, 2, 0);
        }
        if matches!(kind, Kind::Sculpt(_)) {
            let mut meshes = selected
                .iter()
                .copied()
                .filter(|&id| self.get(id).is_some_and(Node::mesh));
            let editable = meshes.next();
            if let Some(reference) = meshes.next() {
                return self.add_branch(kind, vec![editable, Some(reference), meshes.next()], 3, 0);
            }
            return self.add_node(kind, editable, None);
        }
        if matches!(kind, Kind::TransferAttributes(_)) {
            let destination = selected
                .iter()
                .rev()
                .copied()
                .find(|&id| self.get(id).is_some_and(Node::mesh));
            let node = self.add_branch(kind, vec![destination], 1, 0);
            for &id in selected {
                if Some(id) != destination
                    && self
                        .source_node(id)
                        .is_some_and(|n| n.attribute() || n.attribute_output())
                {
                    self.connect(id, node, 1);
                }
            }
            return node;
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
        if kind.image_node() {
            return self.add_from_selection(kind, selected.as_slice());
        }
        if matches!(&kind,Kind::Process(s) if s.inputs()==2) {
            return self.add_from_selection(kind, selected.as_slice());
        }
        if matches!(
            kind,
            Kind::Curve(_)
                | Kind::MergeTimeline(_)
                | Kind::Constraint(_)
                | Kind::Bone(_)
                | Kind::BoneDeform(_)
                | Kind::BlendShape(_)
                | Kind::AutomaticWeights
        ) || kind.converts_geometry()
            || kind.alignment()
            || kind.point_pairs()
        {
            return self.add_from_selection(kind, selected.as_slice());
        }
        let selected = selected.filter(|&id| {
            matches!(
                kind,
                Kind::Transform(_) | Kind::Material(_) | Kind::Viewer | Kind::Reroute
            ) || self.is_curve(id) == matches!(kind, Kind::CurveAttribute(..))
        });
        if kind.weighted_deform() {
            return self.add_deform(kind, selected.as_slice());
        }
        if matches!(kind, Kind::ApplySubset(_)) {
            return self.add_apply_subset(kind, selected.as_slice());
        }
        if matches!(kind, Kind::Subdivision(_))
            && let Some(attribute) = selected
            && let Some(mesh) = self.attribute_mesh(attribute)
        {
            let modifier = self.add_node(kind, Some(mesh), None);
            self.connect(attribute, modifier, 3);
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
                (n.attribute_output().then_some(n.id), None)
            }
            Some(n) if kind.attribute_filter() || matches!(kind, Kind::SaveAttribute(_)) => {
                let compatible = !matches!(&kind, Kind::SaveAttribute(save) if self.attribute_domain(n.id).is_some_and(|d| save.domain != Some(d)));
                ((n.attribute() && compatible).then_some(n.id), None)
            }
            Some(n) if n.mesh() => (Some(n.id), second),
            Some(n) if n.attribute() && kind.masked_modifier() => {
                (self.attribute_mesh(n.id), Some(n.id))
            }
            Some(n)
                if n.attribute()
                    && matches!(
                        kind,
                        Kind::LoadAttribute(_) | Kind::Attribute(_) | Kind::CurveAttribute(..)
                    ) =>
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
            Kind::BlendShape(_) => unreachable!("blend shapes use add_from_selection"),
            Kind::Bone(_) => unreachable!("bones use add_bone"),
            Kind::BoneDeform(_) | Kind::AutomaticWeights => {
                unreachable!("rigging uses add_rig_node")
            }
            Kind::GetAttribute(_)
            | Kind::Attribute(_)
            | Kind::CurveAttribute(..)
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
            Kind::Addon(a) if a.generator() => {
                if let Some(right) = self.nodes.iter().map(|n| n.position[0]).reduce(f32::max) {
                    position = [
                        right + COLUMN_STEP,
                        self.nodes
                            .iter()
                            .map(|n| n.position[1])
                            .fold(f32::INFINITY, f32::min),
                    ];
                }
            }
            Kind::Render(_) | Kind::Compositor(_) => {
                unreachable!("image nodes use add_from_selection")
            }
            Kind::Constraint(c) => {
                visible = false;
                inputs.resize(c.kind.inputs(), None);
            }
            Kind::Timeline
            | Kind::MergeTimeline(_)
            | Kind::Camera(_)
            | Kind::Source(_)
            | Kind::Mesh(_)
            | Kind::Spline(_)
            | Kind::CurvePrimitive(_)
            | Kind::Curve(_) => {
                if kind.timeline_node() {
                    visible = false;
                }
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
            Kind::JoinMesh | Kind::JoinCurve => {
                if let Some(bottom) = self
                    .nodes
                    .iter()
                    .max_by(|a, b| a.position[1].total_cmp(&b.position[1]))
                {
                    position = [bottom.position[0], bottom.position[1] + ROW_STEP];
                }
                let join_curves = matches!(kind, Kind::JoinCurve);
                let mut roots: Vec<_> = self
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.visible && n.mesh() && self.is_curve(n.id) == join_curves)
                    .map(|(i, n)| (i, n.position[0]))
                    .collect();
                roots.sort_by(|a, b| a.1.total_cmp(&b.1));
                if let (Some((_, left)), Some((_, right))) = (roots.first(), roots.last()) {
                    position[0] = (left + right) * 0.5;
                }
                for (i, _) in roots {
                    let root = &mut self.nodes[i];
                    root.visible = false;
                    inputs.push(Some(root.id));
                }
            }
            Kind::ApplySubset(_)
            | Kind::CurveToMesh { .. }
            | Kind::ExtrudeCurve { .. }
            | Kind::MeshToCurve
            | Kind::SurfaceDeform(_)
            | Kind::TransferMorphs(_)
            | Kind::MeshDeform(_)
            | Kind::SelectPointPairs(_)
            | Kind::SplinesToPointPairs(_)
            | Kind::RigidAlignment(_)
            | Kind::SoftAlignment(_)
            | Kind::Shrinkwrap(_) => unreachable!(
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
            Kind::Viewer
            | Kind::Reroute
            | Kind::Addon(_)
            | Kind::Transform(_)
            | Kind::Material(_)
            | Kind::Uv(_)
            | Kind::Process(_)
            | Kind::Sculpt(_)
            | Kind::TransferAttributes(_)
            | Kind::FixSymmetry(_)
            | Kind::SmoothMesh(_)
            | Kind::LaplacianSmooth(_)
            | Kind::CorrectiveSmooth(_)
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
                            n.displayable()
                                && !dependencies.contains(&n.id)
                                && n.inputs.contains(&selected)
                        });
                    for node in &mut self.nodes {
                        if Some(node.id) == selected {
                            node.visible = false;
                        } else if !node.displayable() || dependencies.contains(&node.id) {
                            // Side branches stay bound to the mesh they captured.
                            continue;
                        } else if downstream.contains(&node.id) {
                            node.position[1] += shift;
                            for slot in 0..node.inputs.len() {
                                if node.inputs[slot] == selected {
                                    node.replace_geometry_input(slot, Some(id));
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
        let timeline = matches!(node.kind, Kind::Timeline);
        self.nodes.push(node);
        if timeline {
            self.timeline_added(id);
        }
        id
    }
}
