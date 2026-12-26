//! Bidirectional adapters for built-in node settings. Stable keys never
//! depend on the node name or on how a label is rendered.
mod evaluation;
mod inspector;
#[cfg(test)]
mod tests;
pub(crate) use evaluation::Binding;
pub(crate) use evaluation::serialize_nodes;
pub(crate) use inspector::{edit_base, inspect_link, show};

use crate::{
    geometry::{Primitive, splines::CurvePrimitive},
    graph::{Kind, Material, Node},
    modeling,
};
use std::sync::Arc;
use uv3d::parameters::{Descriptor, Value};

pub(crate) struct Field {
    pub spec: Descriptor,
    pub value: Value,
}

impl Field {
    fn new(key: impl Into<String>, label: impl Into<String>, value: Value, default: Value) -> Self {
        Self {
            spec: Descriptor::new(key, label, default).linkable(),
            value,
        }
    }
    fn scalar(&mut self, min: f32, max: f32) {
        self.spec.limits = Some([min.into(), max.into()]);
        self.spec.animatable = true;
    }
}

fn choice<T: serde::Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

// The same declarations emit immutable descriptors and mutable accessors.
// Defaults are only constructed when reading, never on a frame write.
macro_rules! settings {
    ($kind:expr, $field:ident) => {
        match $kind {
            Kind::Render(s) => {
                $field!(
                    Float,
                    "exposure",
                    "Exposure",
                    s.shading.exposure,
                    0.,
                    -6.,
                    6.
                );
                $field!(Float, "sun", "Sun", s.shading.sunlight, 3.2, 0., 16.);
                $field!(
                    Float,
                    "environment",
                    "Environment",
                    s.shading.environment,
                    0.8,
                    0.,
                    4.
                );
                $field!(
                    Integer,
                    "samples",
                    "Samples",
                    s.shading.cycles_samples,
                    128,
                    1,
                    4096
                );
                $field!(
                    Integer,
                    "bounces",
                    "Bounces",
                    s.shading.cycles_bounces,
                    6,
                    0,
                    32
                );
            }
            Kind::Compositor(c) => {
                for (i, (slot, _name, _default)) in
                    c.op.blender_channels()
                        .enumerate()
                        .take(c.scalar_inputs.len())
                {
                    $field!(
                        Float,
                        format!("socket_{slot}"),
                        _name,
                        c.scalar_inputs[i],
                        _default,
                        f32::MIN,
                        f32::MAX
                    );
                }
                for (i, &(_name, _default, _lo, _hi)) in c.op.controls().iter().enumerate() {
                    $field!(
                        Float,
                        format!("control_{i}"),
                        _name,
                        c.values[i],
                        _default,
                        _lo,
                        _hi
                    );
                }
            }
            Kind::Constraint(c) => {
                $field!(Float, "influence", "Influence", c.influence, 1., 0., 1.);
                if c.kind == crate::graph::ConstraintKind::Ik {
                    $field!(
                        Integer,
                        "chain_length",
                        "Chain length",
                        c.ik.chain_length,
                        2,
                        0,
                        256
                    );
                    $field!(
                        Integer,
                        "iterations",
                        "Iterations",
                        c.ik.iterations,
                        32,
                        1,
                        128
                    );
                    $field!(
                        Float,
                        "pole_angle",
                        "Pole angle",
                        c.ik.pole_angle,
                        0.,
                        -360000.,
                        360000.
                    );
                }
                if c.kind.copy_channels() {
                    $field!(Bool, "local", "Local space", c.local, false);
                    $field!(Bool, "offset", "Offset", c.offset, false);
                }
                if c.kind.limit() || c.kind.copy_channels() {
                    let _default = crate::graph::Constraint::new(c.kind);
                    for (i, (axis, _label)) in
                        [("x", "X"), ("y", "Y"), ("z", "Z")].iter().enumerate()
                    {
                        $field!(
                            Bool,
                            format!("use_{axis}"),
                            format!("Use {_label}"),
                            c.axes[i],
                            true
                        );
                        if c.kind.limit() {
                            $field!(
                                Float,
                                format!("minimum_{axis}"),
                                format!("Minimum {_label}"),
                                c.min[i],
                                _default.min[i]
                            );
                            $field!(
                                Float,
                                format!("maximum_{axis}"),
                                format!("Maximum {_label}"),
                                c.max[i],
                                _default.max[i]
                            );
                        }
                    }
                }
                if c.kind == crate::graph::ConstraintKind::LimitDistance {
                    $field!(Float, "distance", "Distance", c.distance, 1., 0., f32::MAX);
                }
                if c.kind == crate::graph::ConstraintKind::DampedTrack {
                    $field!(
                        Choice,
                        "track_axis",
                        "Track axis",
                        c.track,
                        crate::graph::TrackAxis::Y,
                        ["X", "Y", "Z", "NegativeX", "NegativeY", "NegativeZ"]
                    );
                }
            }
            Kind::Camera(c) => {
                let _defaults = crate::graph::Camera::default();
                $field!(Bool, "orthographic", "Orthographic", c.ortho, false);
                $field!(
                    Float,
                    "field_of_view",
                    "Field of view",
                    c.fov,
                    _defaults.fov,
                    1.,
                    175.
                );
                $field!(
                    Float,
                    "ortho_height",
                    "Ortho height",
                    c.height,
                    _defaults.height,
                    0.001,
                    1e7
                );
                for (i, (axis, _label)) in [("x", "X"), ("y", "Y"), ("z", "Z")].iter().enumerate() {
                    $field!(
                        Float,
                        format!("translation_{axis}"),
                        format!("Translation {_label}"),
                        c.transform.translation[i],
                        _defaults.transform.translation[i]
                    );
                    $field!(
                        Float,
                        format!("rotation_{axis}"),
                        format!("Rotation {_label}"),
                        c.transform.rotation[i],
                        _defaults.transform.rotation[i]
                    );
                    $field!(
                        Float,
                        format!("scale_{axis}"),
                        format!("Scale {_label}"),
                        c.transform.scale[i],
                        1.
                    );
                }
            }
            Kind::Transform(t) | Kind::Bone(t) => {
                for (i, (axis, _label)) in [("x", "X"), ("y", "Y"), ("z", "Z")].iter().enumerate() {
                    $field!(
                        Float,
                        format!("translation_{axis}"),
                        format!("Translation {_label}"),
                        t.translation[i],
                        0.
                    );
                    $field!(
                        Float,
                        format!("rotation_{axis}"),
                        format!("Rotation {_label}"),
                        t.rotation[i],
                        0.
                    );
                    $field!(
                        Float,
                        format!("scale_{axis}"),
                        format!("Scale {_label}"),
                        t.scale[i],
                        1.
                    );
                    $field!(
                        Float,
                        format!("pivot_location_{axis}"),
                        format!("Pivot Location {_label}"),
                        t.pivot[i],
                        0.
                    );
                    $field!(
                        Float,
                        format!("pivot_rotation_{axis}"),
                        format!("Pivot Rotation {_label}"),
                        t.pivot_rotation[i],
                        0.
                    );
                }
            }
            Kind::Source(Primitive::Cube { size }) => {
                $field!(
                    Float,
                    "size",
                    "Size",
                    *size,
                    Primitive::CUBE_SIZE,
                    f32::from_bits(1),
                    f32::MAX
                );
            }
            Kind::Source(Primitive::Tube(t)) => {
                $field!(
                    Float,
                    "radius",
                    "Radius",
                    t.radius,
                    t.defaults().radius,
                    f32::from_bits(1),
                    f32::MAX
                );
                $field!(
                    Float,
                    "tube_radius",
                    "Tube radius",
                    t.thickness,
                    t.defaults().thickness,
                    f32::from_bits(1),
                    f32::MAX
                );
                if t.q > 0 {
                    $field!(Float, "depth", "Depth", t.height, t.defaults().height);
                    $field!(Integer, "turns", "Turns (P)", t.p, t.defaults().p, 1, 12);
                    $field!(Integer, "twists", "Twists (Q)", t.q, t.defaults().q, 1, 16);
                }
                $field!(
                    Integer,
                    "path_segments",
                    "Path segments",
                    t.segments,
                    t.defaults().segments,
                    3,
                    512
                );
                $field!(
                    Integer,
                    "radial_segments",
                    "Radial segments",
                    t.sides,
                    t.defaults().sides,
                    3,
                    64
                );
            }
            Kind::CurvePrimitive(CurvePrimitive::Circle { radius, resolution }) => {
                $field!(
                    Float,
                    "radius",
                    "Radius",
                    *radius,
                    CurvePrimitive::RADIUS,
                    0.,
                    10000.
                );
                $field!(
                    Integer,
                    "resolution",
                    "Resolution",
                    *resolution,
                    CurvePrimitive::RESOLUTION,
                    3,
                    4096
                );
            }
            Kind::CurvePrimitive(CurvePrimitive::Line { start, end }) => {
                for (i, (axis, _label)) in [("x", "X"), ("y", "Y"), ("z", "Z")].iter().enumerate() {
                    $field!(
                        Float,
                        format!("start_{axis}"),
                        format!("Start {_label}"),
                        start[i],
                        CurvePrimitive::START[i],
                        -1e18,
                        1e18
                    );
                    $field!(
                        Float,
                        format!("end_{axis}"),
                        format!("End {_label}"),
                        end[i],
                        CurvePrimitive::END[i],
                        -1e18,
                        1e18
                    );
                }
            }
            Kind::Material(m) => {
                $field!(
                    Color,
                    "base_color",
                    "Base color",
                    m.color,
                    Material::default().color
                );
                $field!(
                    Float,
                    "metallic",
                    "Metallic",
                    m.metallic,
                    Material::default().metallic,
                    0.,
                    1.
                );
                $field!(
                    Float,
                    "roughness",
                    "Roughness",
                    m.roughness,
                    Material::default().roughness,
                    0.,
                    1.
                );
                $field!(
                    Bool,
                    "smooth",
                    "Smooth shading",
                    m.smooth,
                    Material::default().smooth
                );
            }
            Kind::CurveToMesh { fill_caps } => {
                $field!(Bool, "fill_caps", "Fill caps", *fill_caps, false);
            }
            Kind::ExtrudeCurve {
                distance,
                direction,
                fill_caps,
            } => {
                $field!(Float, "distance", "Distance", *distance, 0.5);
                $field!(
                    Choice,
                    "direction",
                    "Direction",
                    *direction,
                    modeling::Direction::Normal,
                    ["Normal", "X", "Y", "Z"]
                );
                $field!(Bool, "fill_caps", "Fill caps", *fill_caps, false);
            }
            Kind::Delete(mode) => {
                $field!(
                    Choice,
                    "mode",
                    "Delete",
                    *mode,
                    modeling::Delete::default(),
                    [
                        "Auto",
                        "Vertices",
                        "Edges",
                        "Faces",
                        "OnlyEdgesAndFaces",
                        "OnlyFaces"
                    ]
                );
            }
            Kind::Fill(s) => {
                $field!(Bool, "flip", "Flip normals", s.flip, false);
            }
            Kind::ApplySubset(mode) => {
                $field!(
                    Choice,
                    "shared_vertices",
                    "Shared vertices",
                    *mode,
                    modeling::SharedVertices::Subset,
                    ["Original", "Subset"]
                );
            }
            Kind::Uv(s) => {
                $field!(
                    Choice,
                    "projection",
                    "Projection",
                    s.projection,
                    modeling::uv::Projection::Auto,
                    ["Auto", "Box", "XY", "XZ", "YZ", "Faces"]
                );
            }
            Kind::Process(modeling::Process::Boolean(operation)) => {
                $field!(
                    Choice,
                    "operation",
                    "Operation",
                    *operation,
                    modeling::process::BooleanOp::Difference,
                    ["Difference", "Union", "Intersection"]
                );
            }
            Kind::Process(modeling::Process::Repair {
                weld,
                fill,
                winding,
            }) => {
                $field!(Float, "weld", "Weld distance", *weld, 0., 0., f32::MAX);
                $field!(Integer, "fill", "Max hole edges", *fill, 0, 0, 64);
                $field!(
                    Bool,
                    "winding",
                    "Make face winding consistent",
                    *winding,
                    false
                );
            }
            Kind::Process(modeling::Process::Decimate {
                ratio,
                error,
                border,
            }) => {
                $field!(
                    Float,
                    "ratio",
                    "Keep ratio",
                    *ratio,
                    0.5,
                    f32::from_bits(1),
                    1.
                );
                $field!(Float, "error", "Max relative error", *error, 0.05, 0., 1.);
                $field!(Bool, "border", "Lock open boundaries", *border, true);
            }
            Kind::Process(modeling::Process::Voxel {
                resolution,
                smooth,
                solid,
            }) => {
                $field!(
                    Integer,
                    "resolution",
                    "Longest axis",
                    *resolution,
                    128,
                    16,
                    384
                );
                $field!(Integer, "smooth", "Smooth passes", *smooth, 3, 0, 16);
                $field!(Bool, "solid", "Fill enclosed volume", *solid, true);
            }
            Kind::Process(modeling::Process::Unwrap {
                angle,
                size,
                padding,
                distortion,
                retain,
            }) => {
                $field!(
                    Float,
                    "angle",
                    "Chart angle",
                    *angle,
                    65.,
                    f32::from_bits(1),
                    90_f32.next_down()
                );
                $field!(
                    Float,
                    "distortion",
                    "Area distortion",
                    *distortion,
                    4.,
                    1.,
                    100.
                );
                $field!(Integer, "size", "Tile pixels", *size, 2048, 128, 8192);
                $field!(Integer, "padding", "Padding px", *padding, 4, 0, 32);
                $field!(Bool, "retain", "Respect existing UV seams", *retain, false);
            }
            Kind::Process(modeling::Process::Register {
                iterations,
                trim,
                distance,
                center,
            }) => {
                $field!(Integer, "iterations", "Iterations", *iterations, 25, 1, 100);
                $field!(
                    Float,
                    "trim",
                    "Inlier fraction",
                    *trim,
                    0.85,
                    f32::from_bits(1),
                    1.
                );
                $field!(
                    Float,
                    "distance",
                    "Max distance",
                    *distance,
                    0.,
                    0.,
                    f32::MAX
                );
                $field!(Bool, "center", "Align centroids first", *center, true);
            }
            Kind::AttributeMath(m) => {
                $field!(Float, "value_a", "Value A", m.values[0], 0.);
                $field!(Float, "value_b", "Value B", m.values[1], 0.);
                $field!(
                    Choice,
                    "operation",
                    "Operation",
                    m.operation,
                    crate::graph::MathOperation::Add,
                    [
                        "Add", "Subtract", "Multiply", "Divide", "Minimum", "Maximum"
                    ]
                );
            }
            Kind::SmoothAttribute(s) => {
                $field!(
                    Float,
                    "strength",
                    "Strength",
                    s.strength,
                    crate::graph::Smooth::default().strength,
                    0.,
                    1.
                );
                $field!(
                    Integer,
                    "iterations",
                    "Iterations",
                    s.iterations,
                    crate::graph::Smooth::default().iterations,
                    1,
                    1000
                );
            }
            Kind::Subdivision(s) => {
                $field!(
                    Integer,
                    "levels",
                    "Levels",
                    s.levels,
                    modeling::Subdivision::default().levels,
                    0,
                    6
                );
                $field!(
                    Choice,
                    "method",
                    "Method",
                    s.method,
                    modeling::Subdivision::default().method,
                    ["CatmullClark", "Simple"]
                );
            }
            Kind::LoopCut(s) => {
                $field!(
                    Float,
                    "slide",
                    "Slide",
                    s.slide,
                    modeling::LoopCut::default().slide,
                    -0.99,
                    0.99
                );
                $field!(
                    Integer,
                    "cuts",
                    "Cuts",
                    s.cuts,
                    modeling::LoopCut::default().cuts,
                    1,
                    64
                );
                $field!(
                    Integer,
                    "edge",
                    "Edge",
                    s.edge,
                    modeling::LoopCut::default().edge,
                    1,
                    u32::MAX
                );
                $field!(
                    Integer,
                    "part",
                    "Part",
                    s.part,
                    modeling::LoopCut::default().part,
                    1,
                    u32::MAX
                );
            }
            Kind::Extrude(s) => {
                $field!(
                    Float,
                    "distance",
                    "Distance",
                    s.distance,
                    modeling::Extrude::default().distance
                );
                $field!(
                    Choice,
                    "direction",
                    "Direction",
                    s.direction,
                    modeling::Extrude::default().direction,
                    ["Normal", "X", "Y", "Z"]
                );
                $field!(
                    Choice,
                    "mode",
                    "Mode",
                    s.mode,
                    modeling::Extrude::default().mode,
                    ["Auto", "Region", "Individual"]
                );
            }
            Kind::Inset(s) => {
                $field!(
                    Float,
                    "thickness",
                    "Thickness",
                    s.thickness,
                    modeling::Inset::default().thickness,
                    0.,
                    f32::MAX
                );
                $field!(
                    Float,
                    "depth",
                    "Depth",
                    s.depth,
                    modeling::Inset::default().depth
                );
                $field!(
                    Choice,
                    "mode",
                    "Mode",
                    s.mode,
                    modeling::Inset::default().mode,
                    ["Auto", "Region", "Individual"]
                );
            }
            Kind::Bevel(s) => {
                $field!(
                    Float,
                    "width",
                    "Width",
                    s.width,
                    modeling::Bevel::default().width,
                    0.,
                    f32::MAX
                );
                $field!(
                    Integer,
                    "segments",
                    "Segments",
                    s.segments,
                    modeling::Bevel::default().segments,
                    1,
                    32
                );
            }
            Kind::Solidify(s) => {
                $field!(
                    Float,
                    "thickness",
                    "Thickness",
                    s.thickness,
                    modeling::Solidify::default().thickness
                );
                $field!(
                    Float,
                    "offset",
                    "Offset",
                    s.offset,
                    modeling::Solidify::default().offset,
                    -1.,
                    1.
                );
            }
            Kind::PokeFaces(s) => {
                $field!(
                    Float,
                    "offset",
                    "Offset",
                    s.offset,
                    modeling::PokeFaces::default().offset,
                    -1000.,
                    1000.
                );
                $field!(
                    Bool,
                    "relative_offset",
                    "Relative offset",
                    s.relative_offset,
                    modeling::PokeFaces::default().relative_offset
                );
                $field!(
                    Choice,
                    "center_mode",
                    "Center mode",
                    s.center_mode,
                    modeling::PokeFaces::default().center_mode,
                    ["WeightedMedian", "Median", "Bounds"]
                );
            }
            Kind::Merge(s) => {
                $field!(
                    Float,
                    "distance",
                    "Distance",
                    s.distance,
                    modeling::Merge::default().distance,
                    0.,
                    f32::MAX
                );
                $field!(
                    Choice,
                    "mode",
                    "Mode",
                    s.mode,
                    modeling::Merge::default().mode,
                    ["Center", "Cursor", "Collapse", "Distance", "First", "Last"]
                );
            }
            Kind::Dissolve(s) => {
                $field!(
                    Float,
                    "max_angle",
                    "Max angle",
                    s.angle,
                    modeling::Dissolve::default().angle,
                    0.,
                    180.
                );
                $field!(
                    Choice,
                    "mode",
                    "Mode",
                    s.mode,
                    modeling::Dissolve::default().mode,
                    ["Auto", "Vertices", "Edges", "Faces", "Limited", "Loops"]
                );
            }
            Kind::TrisToQuads(s) => {
                $field!(
                    Float,
                    "face_angle",
                    "Face Angle",
                    s.face_angle,
                    modeling::TrisToQuads::default().face_angle,
                    0.,
                    180.
                );
                $field!(
                    Float,
                    "shape_angle",
                    "Shape Angle",
                    s.shape_angle,
                    modeling::TrisToQuads::default().shape_angle,
                    0.,
                    90.
                );
                $field!(
                    Bool,
                    "compare_uvs",
                    "Compare uvs",
                    s.compare_uvs,
                    modeling::TrisToQuads::default().compare_uvs
                );
            }
            Kind::TriangulateFaces(s) => {
                $field!(
                    Choice,
                    "quad_method",
                    "Quad method",
                    s.quad_method,
                    modeling::TriangulateFaces::default().quad_method,
                    ["Beauty", "Fixed", "FixedAlternate", "Shortest", "Longest"]
                );
                $field!(
                    Choice,
                    "ngon_method",
                    "Ngon method",
                    s.ngon_method,
                    modeling::TriangulateFaces::default().ngon_method,
                    ["Beauty", "Clip"]
                );
            }
            Kind::BridgeEdgeLoops(s) => {
                $field!(
                    Integer,
                    "cuts",
                    "Cuts",
                    s.cuts,
                    modeling::BridgeEdgeLoops::default().cuts,
                    0,
                    64
                );
                $field!(
                    Integer,
                    "twist",
                    "Twist",
                    s.twist,
                    modeling::BridgeEdgeLoops::default().twist,
                    i32::MIN,
                    i32::MAX
                );
            }
            Kind::GridFill(s) => {
                $field!(
                    Integer,
                    "span",
                    "Span",
                    s.span,
                    modeling::GridFill::default().span,
                    0,
                    u32::MAX
                );
                $field!(
                    Integer,
                    "offset",
                    "Offset",
                    s.offset,
                    modeling::GridFill::default().offset,
                    i32::MIN,
                    i32::MAX
                );
            }
            Kind::SmoothMesh(s) => {
                $field!(
                    Float,
                    "factor",
                    "Factor",
                    s.factor,
                    modeling::SmoothMesh::default().factor
                );
                $field!(
                    Integer,
                    "iterations",
                    "Iterations",
                    s.iterations,
                    modeling::SmoothMesh::default().iterations,
                    1,
                    1000
                );
                for (i, (axis, _label)) in [("x", "X"), ("y", "Y"), ("z", "Z")].iter().enumerate() {
                    $field!(
                        Bool,
                        format!("axis_{axis}"),
                        format!("Axis {_label}"),
                        s.axes[i],
                        modeling::SmoothMesh::default().axes[i]
                    );
                }
            }
            Kind::LaplacianSmooth(s) => {
                $field!(
                    Float,
                    "factor",
                    "Factor",
                    s.factor,
                    modeling::LaplacianSmooth::default().factor
                );
                $field!(
                    Float,
                    "border",
                    "Border",
                    s.border,
                    modeling::LaplacianSmooth::default().border
                );
                $field!(
                    Integer,
                    "iterations",
                    "Iterations",
                    s.iterations,
                    modeling::LaplacianSmooth::default().iterations,
                    0,
                    1000
                );
                $field!(
                    Bool,
                    "preserve_volume",
                    "Preserve volume",
                    s.preserve_volume,
                    modeling::LaplacianSmooth::default().preserve_volume
                );
                $field!(
                    Bool,
                    "normalized",
                    "Normalized",
                    s.normalized,
                    modeling::LaplacianSmooth::default().normalized
                );
                for (i, (axis, _label)) in [("x", "X"), ("y", "Y"), ("z", "Z")].iter().enumerate() {
                    $field!(
                        Bool,
                        format!("axis_{axis}"),
                        format!("Axis {_label}"),
                        s.axes[i],
                        modeling::LaplacianSmooth::default().axes[i]
                    );
                }
            }
            Kind::CorrectiveSmooth(s) => {
                $field!(
                    Float,
                    "factor",
                    "Factor",
                    s.factor,
                    modeling::CorrectiveSmooth::default().factor
                );
                $field!(
                    Float,
                    "scale",
                    "Scale",
                    s.scale,
                    modeling::CorrectiveSmooth::default().scale
                );
                $field!(
                    Integer,
                    "iterations",
                    "Iterations",
                    s.iterations,
                    modeling::CorrectiveSmooth::default().iterations,
                    0,
                    1000
                );
                $field!(
                    Bool,
                    "only_smooth",
                    "Only smooth",
                    s.only_smooth,
                    modeling::CorrectiveSmooth::default().only_smooth
                );
                $field!(
                    Bool,
                    "pin_boundaries",
                    "Pin boundaries",
                    s.pin_boundaries,
                    modeling::CorrectiveSmooth::default().pin_boundaries
                );
            }
            Kind::MeshDeform(s) => {
                $field!(
                    Float,
                    "strength",
                    "Strength",
                    s.strength,
                    modeling::MeshDeform::default().strength,
                    -10.,
                    10.
                );
            }
            Kind::SurfaceDeform(s) => {
                $field!(
                    Float,
                    "strength",
                    "Strength",
                    s.strength,
                    modeling::SurfaceDeform::default().strength,
                    -10.,
                    10.
                );
                $field!(
                    Float,
                    "falloff",
                    "Falloff",
                    s.falloff,
                    modeling::SurfaceDeform::default().falloff,
                    1.,
                    16.
                );
            }
            Kind::Shrinkwrap(s) => {
                $field!(
                    Float,
                    "offset",
                    "Offset",
                    s.offset,
                    modeling::Shrinkwrap::default().offset
                );
                $field!(
                    Float,
                    "limit",
                    "Limit",
                    s.limit,
                    modeling::Shrinkwrap::default().limit,
                    0.,
                    f32::MAX
                );
                $field!(
                    Choice,
                    "method",
                    "Method",
                    s.method,
                    modeling::Shrinkwrap::default().method,
                    [
                        "NearestSurfacePoint",
                        "Project",
                        "NearestVertex",
                        "TargetNormalProject"
                    ]
                );
                $field!(
                    Choice,
                    "snap",
                    "Snap",
                    s.snap,
                    modeling::Shrinkwrap::default().snap,
                    [
                        "OnSurface",
                        "Inside",
                        "Outside",
                        "OutsideSurface",
                        "AboveSurface"
                    ]
                );
                $field!(
                    Choice,
                    "direction",
                    "Direction",
                    s.direction,
                    modeling::Shrinkwrap::default().direction,
                    ["Both", "Positive", "Negative"]
                );
            }
            Kind::TransferMorphs(s) => {
                $field!(
                    Float,
                    "strength",
                    "Strength",
                    s.strength,
                    modeling::TransferMorphs::default().strength,
                    -10.,
                    10.
                );
                $field!(
                    Float,
                    "distance",
                    "Distance",
                    s.distance,
                    modeling::TransferMorphs::default().distance,
                    0.,
                    1e9
                );
                $field!(
                    Bool,
                    "rotate_offset",
                    "Rotate offset",
                    s.rotate_offset,
                    modeling::TransferMorphs::default().rotate_offset
                );
            }
            Kind::TransferAttributes(s) => {
                $field!(
                    Float,
                    "distance",
                    "Distance",
                    s.distance,
                    modeling::TransferAttributes::default().distance,
                    0.,
                    1e9
                );
            }
            Kind::RigidAlignment(s) => {
                $field!(
                    Bool,
                    "translation",
                    "Translation",
                    s.translation,
                    modeling::RigidAlignment::default().translation
                );
                $field!(
                    Bool,
                    "rotation",
                    "Rotation",
                    s.rotation,
                    modeling::RigidAlignment::default().rotation
                );
                $field!(
                    Bool,
                    "scale",
                    "Scale",
                    s.scale,
                    modeling::RigidAlignment::default().scale
                );
            }
            Kind::SoftAlignment(s) => {
                $field!(
                    Integer,
                    "levels",
                    "Levels",
                    s.levels,
                    modeling::SoftAlignment::default().levels,
                    1,
                    6
                );
                $field!(
                    Integer,
                    "iterations",
                    "Iterations",
                    s.iterations,
                    modeling::SoftAlignment::default().iterations,
                    1,
                    64
                );
                $field!(
                    Bool,
                    "initial_pose",
                    "Initial pose",
                    s.initial_pose,
                    modeling::SoftAlignment::default().initial_pose
                );
                $field!(
                    Float,
                    "normal_angle",
                    "Normal angle",
                    s.normal_angle,
                    modeling::SoftAlignment::default().normal_angle,
                    0.,
                    180.
                );
                $field!(
                    Bool,
                    "prevent_folds",
                    "Prevent folds",
                    s.prevent_folds,
                    modeling::SoftAlignment::default().prevent_folds
                );
                $field!(
                    Bool,
                    "adaptive_stiffness",
                    "Adaptive stiffness",
                    s.adaptive_stiffness,
                    modeling::SoftAlignment::default().adaptive_stiffness
                );
                $field!(
                    Integer,
                    "detail_passes",
                    "Detail passes",
                    s.detail_passes,
                    modeling::SoftAlignment::default().detail_passes,
                    0,
                    8
                );
                $field!(
                    Float,
                    "smooth_start",
                    "Smooth start",
                    s.smooth_start,
                    modeling::SoftAlignment::default().smooth_start,
                    0.,
                    10000.
                );
                $field!(
                    Float,
                    "smooth_end",
                    "Smooth end",
                    s.smooth_end,
                    modeling::SoftAlignment::default().smooth_end,
                    0.,
                    10000.
                );
                $field!(
                    Float,
                    "surface",
                    "Surface",
                    s.surface,
                    modeling::SoftAlignment::default().surface,
                    0.,
                    10000.
                );
                $field!(
                    Float,
                    "landmarks",
                    "Landmarks",
                    s.landmarks,
                    modeling::SoftAlignment::default().landmarks,
                    0.,
                    10000.
                );
                $field!(
                    Float,
                    "distance",
                    "Distance",
                    s.distance,
                    modeling::SoftAlignment::default().distance,
                    0.,
                    1e9
                );
                $field!(
                    Float,
                    "strength",
                    "Strength",
                    s.strength,
                    modeling::SoftAlignment::default().strength,
                    0.,
                    1.
                );
            }
            Kind::FixSymmetry(s) => {
                $field!(
                    Bool,
                    "align",
                    "Align",
                    s.align,
                    modeling::FixSymmetry::default().align
                );
                $field!(
                    Float,
                    "offset",
                    "Offset",
                    s.offset,
                    modeling::FixSymmetry::default().offset
                );
                $field!(
                    Float,
                    "dominance",
                    "Dominance",
                    s.dominance,
                    modeling::FixSymmetry::default().dominance,
                    -1.,
                    1.
                );
                $field!(
                    Bool,
                    "preserve_volume",
                    "Preserve volume",
                    s.preserve_volume,
                    modeling::FixSymmetry::default().preserve_volume
                );
                $field!(
                    Bool,
                    "balance_pose",
                    "Balance pose",
                    s.balance_pose,
                    modeling::FixSymmetry::default().balance_pose
                );
                $field!(
                    Float,
                    "joint_bias",
                    "Joint bias",
                    s.joint_bias,
                    modeling::FixSymmetry::default().joint_bias,
                    0.,
                    1.
                );
                $field!(
                    Integer,
                    "iterations",
                    "Iterations",
                    s.iterations,
                    modeling::FixSymmetry::default().iterations,
                    1,
                    64
                );
                $field!(
                    Float,
                    "strength",
                    "Strength",
                    s.strength,
                    modeling::FixSymmetry::default().strength,
                    0.,
                    1.
                );
            }
            _ => {}
        }
    };
}

pub(crate) fn settings_fields(kind: &Kind) -> Vec<Field> {
    let mut fields = Vec::new();
    macro_rules! read {
        (Float,$key:expr,$name:expr,$v:expr,$default:expr) => {
            read!(Float, $key, $name, $v, $default, f32::MIN, f32::MAX)
        };
        (Float,$key:expr,$name:expr,$v:expr,$default:expr,$lo:expr,$hi:expr) => {{
            let mut field = Field::new($key, $name, Value::Float($v), Value::Float($default));
            field.scalar($lo, $hi);
            fields.push(field);
        }};
        (Integer,$key:expr,$name:expr,$v:expr,$default:expr,$lo:expr,$hi:expr) => {{
            let mut field = Field::new(
                $key,
                $name,
                Value::Integer(i64::from($v)),
                Value::Integer(i64::from($default)),
            );
            field.spec = field.spec.bounded($lo, $hi);
            fields.push(field);
        }};
        (Color,$key:expr,$name:expr,$v:expr,$default:expr) => {{
            let mut field = Field::new($key, $name, Value::Color($v), Value::Color($default));
            field.scalar(0., 255.);
            fields.push(field);
        }};
        (Bool,$key:expr,$name:expr,$v:expr,$default:expr) => {
            fields.push(Field::new(
                $key,
                $name,
                Value::Bool($v),
                Value::Bool($default),
            ))
        };
        (Choice,$key:expr,$name:expr,$v:expr,$default:expr,$choices:expr) => {{
            let mut field = Field::new(
                $key,
                $name,
                Value::Choice(choice($v)),
                Value::Choice(choice($default)),
            );
            field.spec.choices = $choices.into_iter().map(String::from).collect();
            fields.push(field);
        }};
    }
    settings!(kind, read);
    fields
}

impl Node {
    pub(crate) fn parameter_fields(&self) -> Vec<Field> {
        let (mix, default) = match &self.kind {
            Kind::MergeTimeline(layers) => {
                return self
                    .inputs
                    .iter()
                    .zip(layers)
                    .filter_map(|(&input, layer)| {
                        let id = input?;
                        let mut field = Field::new(
                            format!("weight_{id}"),
                            format!("Weight {id}"),
                            Value::Float(layer.weight),
                            Value::Float(1.),
                        );
                        // The weights are sampled before the scene's drivers.
                        field.spec.linkable = false;
                        field.scalar(-2., 2.);
                        Some(field)
                    })
                    .collect();
            }
            Kind::Addon(a) => return a.fields(),
            Kind::BoneDeform(s) => (&s.mix, 1.),
            Kind::BlendShape(s) => (&s.mix, 0.),
            _ => return settings_fields(&self.kind),
        };
        self.inputs
            .iter()
            .skip(1)
            .flatten()
            .map(|&id| {
                let mut field = Field::new(
                    format!("weight_{id}"),
                    format!("Weight {id}"),
                    Value::Float(mix.weight(id, default)),
                    Value::Float(default),
                );
                field.scalar(0., 1.);
                field
            })
            .collect()
    }

    /// The caller validates a whole batch before writing any property.
    pub(crate) fn apply_parameters(&mut self, values: &std::collections::BTreeMap<String, Value>) {
        if values.is_empty() {
            return;
        }
        if let Kind::MergeTimeline(layers) = &mut self.kind {
            for (&input, layer) in self.inputs.iter().zip(layers) {
                if let Some(id) = input
                    && let Some(Value::Float(weight)) = values.get(&format!("weight_{id}"))
                {
                    layer.weight = *weight;
                }
            }
            return;
        }
        if let Kind::Addon(a) = &mut self.kind {
            for (key, value) in values {
                if let Some(current) = a.values.get_mut(key) {
                    *current = value.clone();
                }
            }
            return;
        }
        let default = f32::from(self.bone_deform());
        if let Some(mix) = self.kind.target_mix_mut() {
            for (key, value) in values {
                if let Some(id) = key.strip_prefix("weight_").and_then(|s| s.parse().ok())
                    && let Value::Float(v) = value
                {
                    if *v == default {
                        mix.weights.remove(&id);
                    } else {
                        mix.weights.insert(id, *v);
                    }
                }
            }
            return;
        }
        let before = if let Kind::Material(m) = self.kind {
            Some(m)
        } else {
            None
        };
        macro_rules! write {
            (Integer,$key:expr,$name:expr,$v:expr,$($rest:tt)*) => {
                if let Some(Value::Integer(value)) = values.get($key) {
                    $v = *value as _;
                }
            };
            (Choice,$key:expr,$name:expr,$v:expr,$($rest:tt)*) => {
                if let Some(Value::Choice(value)) = values.get($key)
                    && let Ok(choice) =
                        serde_json::from_value(serde_json::Value::String(value.clone()))
                {
                    $v = choice;
                }
            };
            ($tag:ident,$key:expr,$name:expr,$v:expr,$($rest:tt)*) => {
                if let Some(Value::$tag(value)) = values.get::<str>(AsRef::<str>::as_ref(&$key)) {
                    $v = *value;
                }
            };
        }
        settings!(&mut self.kind, write);
        if let Kind::Material(m) = self.kind
            && before != Some(m)
            && let Some(tree) = &mut self.shader
        {
            Arc::make_mut(tree).sync_surface(m);
        }
    }
}
