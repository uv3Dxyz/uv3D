//! Topology modifiers work in part-local coordinates. Outputs use the same
//! indexed polygons and per-corner UVs as imported meshes.
mod alignment;
pub(crate) use alignment::*;
mod automatic_weights;
mod background;
mod budget;
pub(crate) mod disk;
pub(crate) mod process;
pub(crate) mod surface_map;
use background::Outcome;
pub use process::Process;
mod bevel;
mod blend_shape;
pub(crate) use blend_shape::ShapeInput;
mod bone_deform;
pub(crate) use bone_deform::{BoneInfluence, BonePose};
mod bridge;
mod cage;
mod conversion;
mod cut;
mod deform;
mod dissolve;
mod fill;
mod grid_fill;
mod joined;
mod laplacian;
mod merge;
mod paths;
mod poke;
mod remove;
mod sculpt_reference;
mod sculpt_tree;
pub(crate) use sculpt_reference::SculptReference;
pub(crate) use sculpt_tree::SculptTree;
mod resample;
pub use resample::{Sampling, TransferAttributes, TransferMorphs};
mod shrinkwrap;
mod smooth_mesh;
mod solidify;
mod spatial;
pub(crate) fn surface_offset(points: [Vec3; 3], point: Vec3) -> Vec3 {
    spatial::closest(points, point).offset
}
pub(crate) use spatial::Tree as PointTree;
mod subset;
mod surface;
mod triangles;
pub(crate) mod uv;
pub use bridge::BridgeEdgeLoops;
pub use cage::MeshDeform;
pub use dissolve::{Dissolve, DissolveMode};
pub use fill::Fill;
pub use grid_fill::GridFill;
pub use laplacian::LaplacianSmooth;
pub use merge::{Merge, MergeMode};
pub use poke::{PokeCenter, PokeFaces};
pub use remove::Delete;
pub use shrinkwrap::{ProjectAxis, ProjectDirection, Shrinkwrap, WrapMethod, WrapSnap};
pub use smooth_mesh::{CorrectiveSmooth, SmoothMesh, SmoothType};
pub use solidify::Solidify;
pub use subset::SharedVertices;
pub use surface::SurfaceDeform;
pub use triangles::{NgonMethod, QuadMethod, TriangulateFaces, TrisToQuads};
mod region;
mod subdivision;
mod transfer;
use transfer::Transfer;

use crate::{
    geometry::{Mesh, Primitive},
    graph::{
        Attribute, Deformation, Element, Kind, ModelInputs, Node, NodeId, Part, Scene,
        SelectionPart,
    },
    obj::{ObjMesh, Polygon},
    viewport::MeshCache,
};
pub(crate) use cut::{Connectivity, Ring};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    #[default]
    CatmullClark,
    Simple,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Self::CatmullClark => "Catmull-Clark",
            Self::Simple => "Simple",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subdivision {
    pub method: Method,
    pub levels: u32,
}

impl Default for Subdivision {
    fn default() -> Self {
        Self {
            method: Method::default(),
            levels: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoopCut {
    // One-based indices match the editable fields in Node Properties.
    pub part: u32,
    pub edge: u32,
    pub cuts: u32,
    pub slide: f32,
}

impl Default for LoopCut {
    fn default() -> Self {
        Self {
            part: 1,
            edge: 1,
            cuts: 1,
            slide: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaceMode {
    #[default]
    Auto,
    Region,
    Individual,
}

impl FaceMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Region => "Region",
            Self::Individual => "Individual",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Normal,
    X,
    Y,
    Z,
}

impl Direction {
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normals",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
    fn axis(self, normal: Vec3) -> Vec3 {
        match self {
            Self::Normal => normal,
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extrude {
    pub distance: f32,
    pub direction: Direction,
    pub mode: FaceMode,
}

impl Default for Extrude {
    fn default() -> Self {
        Self {
            distance: 0.5,
            direction: Direction::Normal,
            mode: FaceMode::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inset {
    pub thickness: f32,
    pub depth: f32,
    pub mode: FaceMode,
}

impl Default for Inset {
    fn default() -> Self {
        Self {
            thickness: 0.2,
            depth: 0.,
            mode: FaceMode::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bevel {
    pub width: f32,
    pub segments: u32,
}

impl Default for Bevel {
    fn default() -> Self {
        Self {
            width: 0.1,
            segments: 1,
        }
    }
}

pub const MAX_SEGMENTS: u32 = 32;
pub const MAX_LEVELS: u32 = 6;
pub const MAX_CUTS: u32 = 64;

impl LoopCut {
    pub fn valid(self) -> bool {
        self.part > 0
            && self.edge > 0
            && (1..=MAX_CUTS).contains(&self.cuts)
            && (-0.99..=0.99).contains(&self.slide)
    }
    pub fn fraction(self, step: u32) -> f32 {
        (step as f32 + self.slide) / (self.cuts + 1) as f32
    }
}

// Connectivity changes require a discrete selection. Each positive entry
// counts once, independent of how strongly it is weighted for transforms.
#[derive(Clone, Debug)]
struct Mask {
    domain: Element,
    elements: Arc<[u32]>,
}

impl PartialEq for Mask {
    fn eq(&self, other: &Self) -> bool {
        self.domain == other.domain
            && (Arc::ptr_eq(&self.elements, &other.elements) || self.elements == other.elements)
    }
}

#[derive(Debug)]
enum ModelDetails {
    None,
    Slide(cut::Slide),
    GridSize(usize, usize),
    Poke(Vec<poke::Center>),
    Shell(Vec<solidify::Point>),
}

#[derive(Debug)]
struct Generated {
    transfer: Transfer,
    selection: (Element, Arc<[u32]>),
    mesh: Arc<ObjMesh>,
    details: ModelDetails,
}

type Output = Result<Generated, &'static str>;

// Only retain construction history when a field needs interpolation.
fn cached_output(mut output: Output, tracking: bool) -> Output {
    if !tracking && let Ok(generated) = &mut output {
        generated.transfer = Transfer::default();
    }
    output
}

#[derive(Debug)]
struct Entry {
    tracking: bool,
    materials: Option<transfer::MaterialMap>,
    input: Primitive,
    model: glam::Mat4,
    layers: Vec<Deformation>,
    kind: Kind,
    mask: Option<Mask>,
    creases: Option<Box<[Option<SelectionPart>; 2]>>,
    output: Output,
}

impl Entry {
    fn reuse(&mut self, part: &Part, kind: &Kind) -> bool {
        if self.input != part.shape || self.layers != part.deformations {
            return false;
        }
        // Cursor targets are recorded in world coordinates. Other
        // topology operations are independent of rigid object transforms.
        if matches!(kind, Kind::Merge(m) if m.mode == MergeMode::Cursor) && self.model != part.model
        {
            return false;
        }
        if self.kind == *kind {
            return true;
        }
        if let (Kind::Solidify(old), Kind::Solidify(new)) = (&mut self.kind, kind)
            && let Ok(Generated {
                mesh,
                details: ModelDetails::Shell(points),
                ..
            }) = &mut self.output
            && solidify::update(&mut Arc::make_mut(mesh).positions, points, *new).is_ok()
        {
            *old = *new;
            return true;
        }
        if let (Kind::PokeFaces(old), Kind::PokeFaces(new)) = (&mut self.kind, kind)
            && old.center_mode == new.center_mode
            && let Ok(Generated {
                mesh,
                details: ModelDetails::Poke(centers),
                ..
            }) = &mut self.output
            && poke::update(Arc::make_mut(mesh), centers, *new).is_ok()
        {
            *old = *new;
            return true;
        }
        if let (Kind::LoopCut(old), Kind::LoopCut(new)) = (&mut self.kind, kind)
            && old.part == new.part
            && old.edge == new.edge
            && old.cuts == new.cuts
            && let Ok(Generated {
                mesh,
                details: ModelDetails::Slide(slide),
                transfer,
                ..
            }) = &mut self.output
        {
            slide.update(Arc::make_mut(mesh), *new);
            for (i, pair) in transfer
                .vertices
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .enumerate()
            {
                let t = new.fraction(i as u32 % new.cuts + 1);
                pair[0].2 = 1. - t;
                pair[1].2 = t;
            }
            *old = *new;
            return true;
        }
        false
    }
}

pub(crate) fn same_geometry(a: &[Part], b: &[Part]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(p, q)| {
            p.key == q.key
                && p.shape == q.shape
                && p.model == q.model
                && p.deformations == q.deformations
        })
}

// The same modifier may feed a viewport, a mask, and several join paths.
// Keep its generated geometry out of undo snapshots and project files.
#[derive(Debug, Default)]
pub struct ModelCache {
    budget: RefCell<budget::Tracker>,
    pub(crate) disk: RefCell<Option<disk::Attached>>,
    processing: RefCell<HashMap<NodeId, process::ResultCache>>,
    background: background::Scheduler,
    conversions: RefCell<HashMap<NodeId, conversion::Cache>>,
    smoothing: RefCell<HashMap<NodeId, smooth_mesh::Cache>>,
    blends: RefCell<HashMap<NodeId, blend_shape::Cache>>,
    skinning: RefCell<HashMap<NodeId, bone_deform::Cache>>,
    weights: RefCell<HashMap<NodeId, automatic_weights::Cache>>,
    wraps: RefCell<HashMap<NodeId, shrinkwrap::Cache>>,
    alignments: RefCell<HashMap<NodeId, alignment::Cache>>,
    symmetry: RefCell<HashMap<NodeId, alignment::SymmetryCache>>,
    uv: RefCell<HashMap<NodeId, uv::Cache>>,
    resampling: RefCell<HashMap<(NodeId, NodeId, Element), resample::FieldMap>>,
    drawings: RefCell<HashMap<NodeId, alignment::DrawingCache>>,
    deformers: RefCell<HashMap<NodeId, deform::Cache>>,
    applied: RefCell<HashMap<NodeId, subset::Applied>>,
    entries: RefCell<HashMap<(NodeId, usize), Entry>>,
    joined: RefCell<HashMap<NodeId, joined::Joined>>,
}

impl ModelCache {
    pub fn clear(&mut self) {
        *self.budget.get_mut() = Default::default();
        if let Some(cache) = self.disk.get_mut() {
            cache.release();
        }
        self.processing.get_mut().clear();
        self.background = Default::default();
        self.blends.get_mut().clear();
        self.skinning.get_mut().clear();
        self.weights.get_mut().clear();
        self.conversions.get_mut().clear();
        self.deformers.get_mut().clear();
        self.wraps.get_mut().clear();
        self.alignments.get_mut().clear();
        self.symmetry.get_mut().clear();
        self.uv.get_mut().clear();
        self.resampling.get_mut().clear();
        self.drawings.get_mut().clear();
        self.smoothing.get_mut().clear();
        self.applied.get_mut().clear();
        self.entries.get_mut().clear();
        self.joined.get_mut().clear();
    }

    pub fn error(&self, id: NodeId, index: usize) -> Option<&'static str> {
        if index == 0
            && let Some(cache) = self.processing.borrow().get(&id)
        {
            return cache.error();
        }
        if index == 0
            && let Some(cache) = self.uv.borrow().get(&id)
        {
            return cache.warning;
        }
        if index == 0
            && let Some(cache) = self.symmetry.borrow().get(&id)
        {
            return cache.output.as_ref().err().copied();
        }
        if index == 0
            && let Some(cache) = self.alignments.borrow().get(&id)
        {
            return cache.output.as_ref().err().copied();
        }
        if index == 0
            && let Some(cache) = self.blends.borrow().get(&id)
        {
            return cache.error();
        }
        if index == 0
            && let Some(cache) = self.skinning.borrow().get(&id)
        {
            return cache.error;
        }
        if index == 0
            && let Some(cache) = self.conversions.borrow().get(&id)
        {
            return cache.error();
        }
        if index == 0
            && let Some(cache) = self.smoothing.borrow().get(&id)
        {
            return cache.output.as_ref().err().copied();
        }
        if index == 0
            && let Some(cache) = self.wraps.borrow().get(&id)
        {
            return cache.output.as_ref().err().copied();
        }
        if index == 0
            && let Some(cache) = self.deformers.borrow().get(&id)
        {
            return cache.output.as_ref().err().copied();
        }
        if index == 0
            && let Some(result) = self.applied.borrow().get(&id)
        {
            return result.output.as_ref().err().copied();
        }
        if let Some(join) = self.joined.borrow().get(&id) {
            return (index == join.first)
                .then(|| join.output.as_ref().err().copied())
                .flatten();
        }
        self.entries
            .borrow()
            .get(&(id, index))?
            .output
            .as_ref()
            .err()
            .copied()
    }

    pub fn grid_size(&self, id: NodeId, index: usize) -> Option<(usize, usize)> {
        let cache = self.entries.borrow();
        match cache.get(&(id, index))?.output.as_ref().ok()?.details {
            ModelDetails::GridSize(w, h) => Some((w, h)),
            _ => None,
        }
    }

    pub fn selection(
        &self,
        id: NodeId,
        index: usize,
        shape: &Primitive,
    ) -> Option<(Element, Arc<[u32]>)> {
        let Primitive::Obj(Some(mesh)) = shape else {
            return None;
        };
        if let Some(join) = self.joined.borrow().get(&id) {
            let generated = join.output.as_ref().ok()?;
            return Arc::ptr_eq(&generated.mesh, mesh).then(|| generated.selection.clone());
        }
        let cache = self.entries.borrow();
        let generated = cache.get(&(id, index))?.output.as_ref().ok()?;
        Arc::ptr_eq(&generated.mesh, mesh).then(|| generated.selection.clone())
    }

    pub fn evaluate(
        &self,
        node: &Node,
        part: &mut Part,
        index: usize,
        fields: &ModelInputs<'_>,
        depth: usize,
    ) -> Result<Option<Arc<ObjMesh>>, &'static str> {
        let key = (node.id, index);
        let attribute = match fields {
            ModelInputs::Selection(mask) => mask.as_deref(),
            ModelInputs::Creases(_) => None,
        };
        let bypass = match node.kind {
            Kind::Subdivision(s) => s.levels == 0,
            Kind::LoopCut(c) => attribute.is_none() && c.part as usize != index + 1,
            Kind::BridgeEdgeLoops(_) | Kind::GridFill(_) => {
                attribute.is_none() && !paths::has_open_edges(&part.shape)
            }
            Kind::Extrude(e) => e.distance == 0.,
            Kind::Solidify(s) => s.thickness == 0. || part.shape.counts().1 == 0,
            Kind::Inset(i) => i.thickness == 0. && i.depth == 0.,
            Kind::Bevel(b) => b.width == 0.,
            _ => false,
        };
        if bypass {
            self.entries.borrow_mut().remove(&key);
            return Ok(None);
        }
        let mask = if let Some(attribute) = attribute {
            // Ignore joins downstream of this modifier when matching paths.
            let mut local = part.key.clone();
            local.slots.drain(..depth);
            let Some(selection) = attribute
                .parts
                .get(&local)
                .filter(|s| !s.elements.is_empty())
            else {
                // Subset omits this part. The next retained part uses the
                // same output index and may already have a cached result.
                if !matches!(node.kind, Kind::Subset) {
                    self.entries.borrow_mut().remove(&key);
                }
                return Ok(None);
            };
            Some(Mask {
                domain: attribute.domain,
                elements: selection.elements.clone(),
            })
        } else {
            None
        };
        // Creases adjust the smoothing stencil. Unweighted parts still subdivide.
        let creases = if let ModelInputs::Creases(inputs) = fields {
            let mut local = part.key.clone();
            local.slots.drain(..depth);
            let weights = inputs.each_ref().map(|a| a.as_ref()?.parts.get(&local));
            weights.iter().any(Option::is_some).then_some(weights)
        } else {
            None
        };
        let tracking = !node.attributes.is_empty();
        let mut cache = self.entries.borrow_mut();
        if !cache.get_mut(&key).is_some_and(|last| {
            last.mask == mask
                && last
                    .creases
                    .as_deref()
                    .map(|c| c.each_ref().map(Option::as_ref))
                    == creases
                && last.tracking == tracking
                && last
                    .materials
                    .as_ref()
                    .map_or_else(|| part.material_ranges.is_empty(), |m| m.matches(part))
                && last.reuse(part, &node.kind)
        }) {
            let multi = !part.material_ranges.is_empty();
            let output = generate(part, node, mask.as_ref(), creases, index, tracking || multi);
            let materials = output
                .as_ref()
                .ok()
                .filter(|_| multi)
                .map(|g| transfer::MaterialMap::new(part, &node.kind, g));
            cache.insert(
                key,
                Entry {
                    tracking,
                    materials,
                    input: part.shape.clone(),
                    model: part.model,
                    layers: part.deformations.clone(),
                    kind: node.kind.clone(),
                    output: cached_output(output, tracking),
                    mask,
                    creases: creases.map(|fields| Box::new(fields.map(|p| p.cloned()))),
                },
            );
        }
        let entry = &cache[&key];
        let result = entry.output.as_ref().map_err(|&message| message)?;
        if let Some(materials) = &entry.materials {
            materials.apply(part);
        }
        Ok(Some(result.mesh.clone()))
    }
}

fn generate(
    part: &Part,
    node: &Node,
    mask: Option<&Mask>,
    creases: Option<[Option<&SelectionPart>; 2]>,
    index: usize,
    tracking: bool,
) -> Output {
    let kind = &node.kind;
    // Check the final output before allocating any intermediate levels.
    if let Kind::Subdivision(s) = kind {
        let (vertices, triangles) = part.shape.counts();
        let mut v = vertices as usize;
        let (mut e, mut f) = match &part.shape {
            Primitive::Obj(Some(input)) => (input.topology.edges.len(), input.topology.faces.len()),
            Primitive::Cube { .. } => (12, 6),
            _ => (2 * v, triangles as usize / 2),
        };
        // One new quad for each corner of each original polygon.
        let mut quads = triangles as usize + 2 * f;
        for _ in 0..s.levels {
            (v, e, f) = (v + e + f, 2 * e + quads, quads);
            check_size(v, f)?;
            quads = 4 * f;
        }
    }
    let scene = Scene {
        parts: vec![part.clone()],
    };
    let mut mesh = MeshCache::default().update(&scene, None);
    let mut data = match &part.shape {
        Primitive::Obj(Some(input)) => Some(input.clone()),
        _ => None,
    };
    match *kind {
        Kind::Subdivision(s) => {
            let mut transfer = Transfer::default();
            let mut weights = creases.map(|c| subdivision::Creases::new(&mesh, c));
            for level in 0..s.levels {
                let output = Arc::new(subdivision::step(
                    &mesh,
                    data.as_deref(),
                    s.method,
                    weights.as_ref(),
                )?);
                if let Some(current) = weights.take() {
                    if level + 1 < s.levels {
                        weights = Some(current.refined(mesh.vertices.len(), &output));
                    }
                    if tracking {
                        transfer.creases.push(current);
                    }
                }
                if level + 1 == s.levels {
                    return Ok(Generated {
                        transfer,
                        mesh: output,
                        selection: Default::default(),
                        details: ModelDetails::None,
                    });
                }
                mesh = Arc::new(Mesh::join(&[Primitive::Obj(Some(output.clone()))]));
                if tracking {
                    transfer.levels.push(output.clone());
                }
                data = Some(output);
            }
            unreachable!()
        }
        Kind::LoopCut(c) => {
            if let Some(mask) = mask {
                return cut::masked(&mesh, data.as_deref(), c, &mask.elements);
            }
            let ring = Ring::new(&mesh, c.edge)?;
            ring.split(&mesh, data.as_deref(), c)
        }
        Kind::Extrude(_) | Kind::Inset(_) => region::build(&mesh, data.as_deref(), kind, mask),
        Kind::Bevel(b) => bevel::build(&mesh, data.as_deref(), b, mask),
        Kind::Delete(d) => remove::build(&mesh, data.as_deref(), d, mask),
        Kind::Subset => subset::build(&mesh, data.as_deref(), mask),
        Kind::Dissolve(d) => dissolve::build(&mesh, data.as_deref(), d, mask),
        Kind::Fill(settings) => fill::build(&mesh, data.as_deref(), settings, mask),
        Kind::GridFill(settings) => grid_fill::build(&mesh, data.as_deref(), settings, mask),
        Kind::TriangulateFaces(settings) => {
            triangles::triangulate(&mesh, data.as_deref(), settings, mask)
        }
        Kind::TrisToQuads(settings) => triangles::join(&mesh, data.as_deref(), settings, mask),
        Kind::PokeFaces(settings) => poke::build(&mesh, data.as_deref(), settings, mask),
        Kind::Solidify(settings) => solidify::build(&mesh, data.as_deref(), settings, mask),
        Kind::BridgeEdgeLoops(settings) => bridge::build(&mesh, data.as_deref(), settings, mask),
        Kind::Merge(ref m) => merge::build(&mesh, data.as_deref(), m, mask, part.model, index),
        _ => unreachable!(),
    }
}

// Reserve space for the base mesh and the extra corners needed for face
// weight previews before committing a potentially exponential refinement.
pub(crate) fn check_size(vertices: usize, faces: usize) -> Result<(), &'static str> {
    let max =
        wgpu::Limits::default().max_buffer_size as usize / size_of::<crate::geometry::Vertex>();
    if vertices > max || vertices + 4 * faces > crate::renderer::corner_capacity() {
        Err("Mesh exceeds the viewport buffer limit. Reduce levels or cuts.")
    } else {
        Ok(())
    }
}

fn faces(mesh: &Mesh) -> impl ExactSizeIterator<Item = &[u32]> {
    mesh.faces.iter()
}

fn normal(mesh: &Mesh, face: &[u32]) -> Vec3 {
    let a = position(mesh, face[0]);
    face[1..]
        .windows(2)
        .map(|p| (position(mesh, p[0]) - a).cross(position(mesh, p[1]) - a))
        .sum::<Vec3>()
        .normalize_or_zero()
}

fn position(mesh: &Mesh, index: u32) -> Vec3 {
    mesh.vertices[index as usize].position.into()
}
fn pair(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

struct Groups(Vec<usize>);

impl Groups {
    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

type TexFace = Polygon<Option<u32>>;

struct OutputMesh {
    transfer: Transfer,
    positions: Vec<[f32; 3]>,
    faces: Vec<Polygon<u32>>,
    loose: Vec<[u32; 2]>,
    uv: Vec<[f32; 2]>,
    tex_faces: Vec<TexFace>,
    // Key by the new vertex and its two UV endpoints in edge order. This
    // preserves seams and avoids comparing rounded interpolation fractions.
    splits: ahash::HashMap<(u32, u32, u32), u32>,
}

impl OutputMesh {
    fn new(vertices: usize, faces: usize, src: Option<&ObjMesh>) -> Result<Self, &'static str> {
        check_size(vertices, faces)?;
        let uv = src
            .filter(|m| !m.uv_faces.is_empty())
            .map(|m| m.uv.clone())
            .unwrap_or_default();
        Ok(Self {
            transfer: Transfer::default(),
            positions: Vec::with_capacity(vertices),
            faces: Vec::with_capacity(faces),
            loose: src.map(|m| m.topology.loose.clone()).unwrap_or_default(),
            uv,
            tex_faces: Vec::new(),
            splits: Default::default(),
        })
    }
    fn tex_face(src: Option<&ObjMesh>, i: usize) -> TexFace {
        if let Some(m) = src {
            let n = m.topology.faces[i].len();
            if let Some(tex) = m.uv_faces.get(i) {
                return Polygon::from_slice(&tex[..n]);
            }
            return smallvec::smallvec![None;n];
        }
        smallvec::smallvec![None;4]
    }
    fn push(&mut self, face: impl AsRef<[u32]>, uv: impl AsRef<[Option<u32>]>) {
        let f = face.as_ref();
        self.faces.push(Polygon::from_slice(f));
        if !self.uv.is_empty() {
            self.tex_faces.push(Polygon::from_slice(uv.as_ref()));
        }
    }

    fn polygon(&mut self, points: &[(u32, Option<u32>)]) {
        self.faces.push(points.iter().map(|p| p.0).collect());
        if !self.uv.is_empty() {
            self.tex_faces.push(points.iter().map(|p| p.1).collect());
        }
    }

    fn uv_split(&mut self, vertex: u32, a: Option<u32>, b: Option<u32>, t: f32) -> Option<u32> {
        let (a, b) = (a?, b?);
        if a == b {
            return Some(a);
        }
        let key = (vertex, a, b);
        Some(*self.splits.entry(key).or_insert_with(|| {
            let value = Vec2::from(self.uv[a as usize]).lerp(self.uv[b as usize].into(), t);
            self.uv.push(value.to_array());
            self.uv.len() as u32 - 1
        }))
    }
    // Each new side is its own UV island. Reuse the same unit square
    // instead of stretching the cap UVs down the new faces.
    fn wall(&mut self, face: [u32; 4]) {
        let uv = if self.uv.is_empty() {
            [None; 4]
        } else {
            let start = self.uv.len() as u32;
            self.uv.extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            [0, 1, 2, 3].map(|i| Some(start + i))
        };
        self.push(face, uv);
    }

    fn vertex(&mut self, p: Vec3) -> u32 {
        let id = self.positions.len() as u32;
        self.positions.push(p.to_array());
        id
    }

    fn result(self, selected: Vec<u32>) -> Output {
        self.result_for(Element::Face, selected)
    }

    fn result_for(mut self, domain: Element, selected: Vec<u32>) -> Output {
        check_size(self.positions.len(), self.faces.len())?;
        Ok(Generated {
            transfer: std::mem::take(&mut self.transfer),
            mesh: Arc::new(self.finish()?),
            selection: (domain, selected.into()),
            details: ModelDetails::None,
        })
    }

    fn finish(self) -> Result<ObjMesh, &'static str> {
        ObjMesh::generated(
            self.positions,
            self.faces,
            self.loose,
            self.uv,
            self.tex_faces,
        )
    }
}
