//! Evaluate only requested sockets, once per frame. Rasterize constants lazily.
use super::*;
use crate::{
    graph::{Camera, Node},
    render::{
        composite::{self, Image, blur, check, div, get, gray, luma, process, ramp, sample},
        job,
    },
};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use std::{
    collections::{BTreeSet, HashMap},
    f32::consts::{PI, TAU},
    sync::{Arc, atomic::AtomicBool},
};

mod color;
mod filter;
mod input;
mod mask;
mod math;
mod space;
#[cfg(test)]
mod tests;
mod texture;
#[cfg(windows)]
mod video;
mod warp;

#[derive(Clone, Debug)]
enum Signal {
    Image(Image),
    Constant(Vec4),
    Integer(i32),
    Text(Arc<str>),
    Matrix(Mat4),
    Rotation(Quat),
    Bundle(Arc<BTreeMap<String, Signal>>),
}
type ResultNode = Result<Signal, String>;
use Signal::{Constant, Matrix, Rotation, Text};

pub(super) fn supports_color_space(name: &str) -> bool {
    color::space(name).is_ok()
}

fn vec(v: Vec3) -> Signal {
    Constant(v.extend(1.))
}
fn num(v: f32) -> Signal {
    Constant(gray(v))
}
fn euler(v: Vec3) -> Quat {
    Quat::from_euler(EulerRot::XYZ, v.x, v.y, v.z)
}
fn dims([w, h]: [u32; 2]) -> Vec2 {
    Vec2::new(w as f32, h as f32)
}
fn checked(v: Vec2) -> Result<[u32; 2], String> {
    if !v.is_finite() || v.min_element() < 1. || v.max_element() > 8192. {
        return Err("Image dimensions must be between 1 and 8192 pixels".into());
    }
    Ok(v.round().as_uvec2().to_array())
}
fn from_json(v: &Value) -> Signal {
    match v {
        Value::Array(a) => Constant(Vec4::from(std::array::from_fn(|i| {
            a.get(i)
                .and_then(Value::as_f64)
                .unwrap_or(f64::from(i == 3)) as f32
        }))),
        Value::String(s) => Text(s.as_str().into()),
        Value::Bool(b) => num(f32::from(*b)),
        _ => num(v.as_f64().unwrap_or_default() as f32),
    }
}
impl Signal {
    fn size(&self) -> Option<[u32; 2]> {
        if let Self::Image(i) = self {
            Some([i.width(), i.height()])
        } else {
            None
        }
    }
    fn image(&self, size: [u32; 2], stop: &AtomicBool) -> Result<Image, String> {
        match self {
            Self::Image(im) => Ok(im.clone()),
            Self::Integer(i) => process(size, stop, |_, _| gray(*i as f32)),
            Constant(v) => process(size, stop, |_, _| *v),
            _ => Err(
                "Convert the selected socket to a color, vector or number for image preview".into(),
            ),
        }
    }
    fn pixel(&self, uv: Vec2) -> Vec4 {
        match self {
            Self::Image(im) => {
                let [x, y] = (uv * Vec2::new(im.width() as f32, im.height() as f32))
                    .as_uvec2()
                    .to_array();
                get(im, x.min(im.width() - 1), y.min(im.height() - 1))
            }
            Self::Integer(i) => gray(*i as f32),
            Constant(v) => *v,
            Rotation(q) => Vec4::from(q.to_array()),
            Matrix(m) => m.w_axis,
            Text(t) => gray(t.parse().unwrap_or_default()),
            Self::Bundle(_) => Vec4::ZERO,
        }
    }
    fn text(&self) -> &str {
        if let Text(s) = self { s } else { "" }
    }
}
fn socket(g: &Graph, source: NodeId, params: Option<&Parameters>, slot: usize) -> usize {
    if let Some(n) = g.get(source)
        && !n.muted
        && let Kind::Compositor(c) = &n.kind
        && let Some(p) = &c.catalog
    {
        return params
            .and_then(|p| p.links.get(&slot))
            .copied()
            .unwrap_or(p.output);
    }
    0
}

pub(in crate::render) struct Frame<'a> {
    values: HashMap<NodeId, BTreeMap<usize, Signal>>,
    requested: HashMap<NodeId, BTreeSet<usize>>,
    remaining: HashMap<NodeId, usize>,
    size: [u32; 2],
    stop: &'a AtomicBool,
    depth: usize,
    camera: Camera,
    pub(in crate::render) index_pass: Option<Image>,
}
impl<'a> Frame<'a> {
    pub(in crate::render) fn new(
        g: &Graph,
        order: &[NodeId],
        size: [u32; 2],
        stop: &'a AtomicBool,
    ) -> Self {
        let mut frame = Self {
            values: HashMap::new(),
            requested: HashMap::new(),
            remaining: HashMap::new(),
            size,
            stop,
            depth: 0,
            camera: space::camera(g, order),
            index_pass: None,
        };
        for &id in order {
            let n = g.get(id).unwrap();
            if let Kind::Compositor(c) = &n.kind {
                for (i, &link) in n.inputs.iter().enumerate() {
                    if let Some(from) = link {
                        *frame.remaining.entry(from).or_default() += 1;
                        frame.requested.entry(from).or_default().insert(socket(
                            g,
                            from,
                            c.catalog.as_deref(),
                            i,
                        ));
                    }
                }
            }
        }
        if let Some(&id) = order.last() {
            frame
                .requested
                .entry(id)
                .or_default()
                .insert(socket(g, id, None, 0));
        }
        frame
    }
    pub(in crate::render) fn insert(&mut self, id: NodeId, image: Image) {
        self.values
            .insert(id, BTreeMap::from([(0, Signal::Image(image))]));
    }
    pub(in crate::render) fn release(&mut self, n: &Node) {
        for source in n.inputs.iter().flatten() {
            if let Some(count) = self.remaining.get_mut(source) {
                *count -= 1;
                if *count == 0 {
                    self.values.remove(source);
                }
            }
        }
    }
    fn result(&self, id: NodeId) -> Result<&Signal, String> {
        self.values
            .get(&id)
            .and_then(|v| v.values().next())
            .ok_or_else(|| "Missing compositor output".into())
    }
    pub(in crate::render) fn image(&self, id: NodeId) -> Result<Image, String> {
        self.result(id)?.image(self.size, self.stop)
    }
    pub(in crate::render) fn evaluate(
        &mut self,
        g: &Graph,
        n: &Node,
        c: &Compositor,
    ) -> Result<(), String> {
        check(self.stop)?;
        let links = n
            .inputs
            .iter()
            .enumerate()
            .map(|(i, source)| {
                source
                    .map(|id| {
                        let index = socket(g, id, c.catalog.as_deref(), i);
                        self.values
                            .get(&id)
                            .and_then(|v| v.get(&index))
                            .cloned()
                            .ok_or_else(|| {
                                format!("Missing source output {} for {}", index + 1, n.name)
                            })
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut outputs = BTreeMap::new();
        if n.muted || c.op.is_pass() || (c.op.backend().is_some() && !c.op.has_controls()) {
            outputs.insert(
                0,
                links
                    .first()
                    .cloned()
                    .flatten()
                    .ok_or_else(|| format!("Connect an image to {}", n.name))?,
            );
        } else if let Some(entry) = c.op.backend() {
            let mut args = Args::new(c, entry.spec(), links, self.size, self.stop);
            args.index_pass = self.index_pass.take();
            args.frame = g.timeline.frame;
            args.camera = self.camera;
            let requested = self
                .requested
                .remove(&n.id)
                .unwrap_or_else(|| BTreeSet::from([0]));
            if requested
                .last()
                .is_some_and(|&i| i >= args.spec.outputs.len())
            {
                return Err(format!("Invalid output on {}", n.name));
            }
            if args.id == "CompositorNodeGroup" {
                outputs = self.group(&args, &requested)?;
            } else {
                for out in requested {
                    args.out = out;
                    outputs.insert(out, args.evaluate(g)?);
                }
            }
        } else {
            let size = links
                .iter()
                .flatten()
                .find_map(Signal::size)
                .unwrap_or(self.size);
            let inputs = links
                .iter()
                .map(|s| s.as_ref().map(|s| s.image(size, self.stop)).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            outputs.insert(
                0,
                Signal::Image(composite::apply(c, &inputs, size, self.stop)?),
            );
        }
        self.values.insert(n.id, outputs);
        Ok(())
    }
    fn group(
        &self,
        a: &Args,
        requested: &BTreeSet<usize>,
    ) -> Result<BTreeMap<usize, Signal>, String> {
        if self.depth >= 8 {
            return Err("Compositor group nesting exceeds eight projects".into());
        }
        let mut graph = crate::Studio::read_project(&a.c.path)?.graph;
        graph.seek(a.frame);
        let endpoints = |kind: &str| {
            graph
                .nodes
                .iter()
                .filter_map(|n| match &n.kind {
                    Kind::Compositor(c)
                        if c.op.backend().is_some_and(|k| k.identifier() == kind) =>
                    {
                        Some(n.id)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let inputs = endpoints("NodeGroupInput");
        let targets = endpoints("NodeGroupOutput");
        if requested.last().is_some_and(|&i| i >= targets.len()) {
            return Err("Missing Group Output in linked uv3D project".into());
        }
        let order = job::order_outputs(&graph, requested.iter().map(|&i| targets[i]))?;
        let mut frame = Self::new(&graph, &order, a.size, self.stop);
        frame.depth = self.depth + 1;
        for id in order {
            let n = graph.get(id).unwrap();
            let Kind::Compositor(c) = &n.kind else {
                return Err("Use Group Input for scene renders inside a compositor group".into());
            };
            if let Some(index) = inputs.iter().position(|&i| i == id) {
                frame.values.insert(
                    id,
                    BTreeMap::from([(
                        0,
                        a.inputs.get(index).ok_or("Too many Group Inputs")?.clone(),
                    )]),
                );
            } else {
                frame.evaluate(&graph, n, c)?;
            }
            frame.release(n);
        }
        requested
            .iter()
            .map(|&i| Ok((i, frame.result(targets[i])?.clone())))
            .collect()
    }
}

// Per invocation, shared across the requested sockets of a single node.
#[derive(Default)]
struct Intermediates {
    clip: std::sync::OnceLock<Result<input::Clip, String>>,
    image: std::sync::OnceLock<Result<Image, String>>,
    glow: std::sync::OnceLock<Result<Image, String>>,
    levels: std::sync::OnceLock<Result<[f32; 4], String>>,
}
struct Args<'a> {
    cache: Intermediates,
    id: &'static str,
    spec: &'static Spec,
    p: &'a Parameters,
    c: &'a Compositor,
    inputs: Vec<Signal>,
    linked: Vec<bool>,
    out: usize,
    size: [u32; 2],
    render_size: [u32; 2],
    stop: &'a AtomicBool,
    frame: i32,
    camera: Camera,
    index_pass: Option<Image>,
}
#[derive(Clone, Copy)]
struct Pixel<'a> {
    inputs: &'a [Signal],
    uv: Vec2,
}
impl Pixel<'_> {
    fn c(self, i: usize) -> Vec4 {
        self.inputs[i].pixel(self.uv)
    }
    fn v(self, i: usize) -> Vec3 {
        self.c(i).truncate()
    }
    fn xy(self, i: usize) -> Vec2 {
        self.v(i).truncate()
    }
    fn f(self, i: usize) -> f32 {
        let v = self.c(i);
        if v.x == v.y && v.x == v.z {
            v.x
        } else {
            luma(v)
        }
    }
    fn int(self, i: usize) -> i32 {
        match self.inputs[i] {
            Signal::Integer(v) => v,
            _ => self.f(i) as i32,
        }
    }
    fn b(self, i: usize) -> bool {
        self.f(i) != 0.
    }
    fn coord(self) -> Vec2 {
        Vec2::new(self.uv.x, 1. - self.uv.y)
    }
}
impl<'a> Args<'a> {
    fn new(
        c: &'a Compositor,
        spec: &'static Spec,
        links: Vec<Option<Signal>>,
        size: [u32; 2],
        stop: &'a AtomicBool,
    ) -> Self {
        let render_size = size;
        let size = links
            .iter()
            .flatten()
            .find_map(Signal::size)
            .unwrap_or(size);
        let p = c.catalog.as_deref().unwrap();
        let linked = links.iter().map(Option::is_some).collect::<Vec<_>>();
        let mut inputs = spec
            .inputs
            .iter()
            .zip(links)
            .map(|(f, l)| {
                l.unwrap_or_else(|| {
                    let v = p.inputs.get(&f.key).unwrap_or(&f.value);
                    if f.kind == "INT"
                        && let Some(i) = v.as_i64()
                    {
                        Signal::Integer(i.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
                    } else {
                        from_json(v)
                    }
                })
            })
            .collect::<Vec<_>>();
        if !spec.constant {
            for ((slot, ..), &value) in c.op.catalog_channels().zip(&c.scalar_inputs) {
                if !linked[slot] {
                    inputs[slot] = num(value)
                }
            }
        }
        Self {
            cache: Default::default(),
            id: &spec.id,
            spec,
            p,
            c,
            inputs,
            linked,
            out: p.output,
            size,
            render_size,
            stop,
            frame: 1,
            camera: Camera::default(),
            index_pass: None,
        }
    }
    fn setting(&self, key: &str) -> &Value {
        self.p
            .settings
            .get(key)
            .or_else(|| {
                self.spec
                    .settings
                    .iter()
                    .find(|f| f.key == key)
                    .map(|f| &f.value)
            })
            .unwrap_or(&Value::Null)
    }
    fn mode(&self, key: &str) -> &str {
        self.spec
            .preset
            .get(key)
            .map(String::as_str)
            .or_else(|| self.setting(key).as_str())
            .unwrap_or_default()
    }
    fn flag(&self, key: &str) -> bool {
        self.setting(key).as_bool().unwrap_or_default()
    }
    fn number(&self, key: &str) -> f32 {
        self.setting(key).as_f64().unwrap_or_default() as f32
    }
    fn text(&self, i: usize) -> &str {
        self.inputs[i].text()
    }
    fn mat(&self, i: usize) -> Mat4 {
        if let Matrix(m) = self.inputs[i] {
            m
        } else {
            Mat4::IDENTITY
        }
    }
    fn rotation(&self, i: usize) -> Quat {
        if let Rotation(q) = self.inputs[i] {
            q
        } else {
            euler(self.first().v(i))
        }
    }
    fn pixel(&self, x: u32, y: u32) -> Pixel<'_> {
        Pixel {
            inputs: &self.inputs,
            uv: (Vec2::new(x as f32, y as f32) + 0.5) / dims(self.size),
        }
    }
    fn first(&self) -> Pixel<'_> {
        self.pixel(0, 0)
    }
    fn image(&self, i: usize) -> Result<Image, String> {
        self.inputs[i].image(self.size, self.stop)
    }
    fn uniform(&self, i: usize) -> bool {
        !matches!(self.inputs[i], Signal::Image(_))
    }
    fn fixed(&self, i: usize, value: f32) -> bool {
        self.uniform(i) && self.first().f(i) == value
    }
    fn integer(&self, f: impl Fn(Pixel) -> i32 + Sync) -> ResultNode {
        if self.inputs.iter().any(|v| matches!(v, Signal::Image(_))) {
            self.raster(|p| gray(f(p) as f32))
        } else {
            Ok(Signal::Integer(f(self.first())))
        }
    }
    fn raster(&self, f: impl Fn(Pixel) -> Vec4 + Sync) -> ResultNode {
        process(self.size, self.stop, |x, y| f(self.pixel(x, y))).map(Signal::Image)
    }
    fn map(&self, f: impl Fn(Pixel) -> Vec4 + Sync) -> ResultNode {
        if self.inputs.iter().any(|v| matches!(v, Signal::Image(_))) {
            self.raster(f)
        } else {
            Ok(Constant(Vec4::from(
                f(self.first())
                    .to_array()
                    .map(|v| if v.is_finite() { v } else { 0. }),
            )))
        }
    }
    fn scalar(&self, f: impl Fn(Pixel) -> f32 + Sync) -> ResultNode {
        self.map(|px| gray(f(px)))
    }
    fn curve(&self, i: usize, x: f32) -> f32 {
        let points = &self.p.curves[i];
        let k = points
            .partition_point(|p| p[0] < x)
            .clamp(1, points.len() - 1);
        let [a, b] = points[k - 1];
        let [c, d] = points[k];
        // RGB and numeric curves extrapolate their end segments for HDR inputs.
        b + (d - b)
            * if a == c {
                ramp(x, a, c)
            } else {
                (x - a) / (c - a)
            }
    }
    fn evaluate(&self, g: &Graph) -> ResultNode {
        check(self.stop)?;
        if self.spec.constant {
            let f = &self.spec.outputs[self.out];
            return Ok(if let Some(&v) = self.c.scalar_inputs.first() {
                num(v)
            } else {
                from_json(self.p.outputs.get(&f.key).unwrap_or(&f.value))
            });
        }
        if self.id.starts_with("ShaderNodeMix:") {
            return self.mix();
        }
        match self.id {
            "CompositorNodeBrightContrast"
            | "CompositorNodeColorBalance"
            | "CompositorNodeColorCorrection"
            | "CompositorNodeExposure"
            | "ShaderNodeGamma"
            | "CompositorNodeHueCorrect"
            | "CompositorNodeHueSat"
            | "CompositorNodeCurveRGB"
            | "CompositorNodeTonemap"
            | "CompositorNodePremulKey"
            | "CompositorNodeAlphaOver"
            | "ShaderNodeBlackbody"
            | "ShaderNodeValToRGB"
            | "CompositorNodeCombineColor"
            | "CompositorNodeConvertColorSpace"
            | "CompositorNodeConvertToDisplay"
            | "CompositorNodeZcombine"
            | "CompositorNodeInvert"
            | "CompositorNodeRGBToBW"
            | "CompositorNodeSeparateColor"
            | "CompositorNodeSetAlpha"
            | "CompositorNodePosterize"
            | "CompositorNodeGroup:Sepia"
            | "CompositorNodeGroup:Split Toning" => self.color(),
            "CompositorNodeBilateralblur"
            | "CompositorNodeBlur"
            | "CompositorNodeBokehBlur"
            | "CompositorNodeDefocus"
            | "CompositorNodeDBlur"
            | "CompositorNodeVecBlur"
            | "CompositorNodeKuwahara"
            | "CompositorNodePixelate"
            | "CompositorNodeGroup:Bloom"
            | "CompositorNodeGroup:Tune Image"
            | "CompositorNodeGroup:Unsharp Mask"
            | "CompositorNodeAntiAliasing"
            | "CompositorNodeConvolve"
            | "CompositorNodeDenoise"
            | "CompositorNodeDespeckle"
            | "CompositorNodeFilter"
            | "CompositorNodeGlare"
            | "CompositorNodeLevels"
            | "CompositorNodeNormalize" => self.filter(),
            "NodeCombineBundle"
            | "NodeGetBundleItem"
            | "NodeSeparateBundle"
            | "NodeStoreBundleItem"
            | "FunctionNodeInputBool"
            | "GeometryNodeInputFont"
            | "FunctionNodeInputInt"
            | "FunctionNodeInputIntVector"
            | "FunctionNodeInputMenu"
            | "GeometryNodeInputObject"
            | "FunctionNodeInputRotation"
            | "FunctionNodeInputString"
            | "FunctionNodeInputVector"
            | "CompositorNodeBlankImage"
            | "CompositorNodeImage"
            | "CompositorNodeImageCoordinates"
            | "CompositorNodeImageInfo"
            | "GeometryNodeImportText"
            | "CompositorNodeMask"
            | "CompositorNodeMovieClip"
            | "CompositorNodeSequencerStripInfo"
            | "CompositorNodeStringToImage"
            | "CompositorNodeKeyingScreen"
            | "NodeReroute"
            | "NodeEnableOutput"
            | "GeometryNodeWarning"
            | "FunctionNodeFindInString"
            | "FunctionNodeFormatString"
            | "FunctionNodeMatchString"
            | "FunctionNodeReplaceString"
            | "FunctionNodeReverseString"
            | "FunctionNodeSetStringCase"
            | "FunctionNodeSliceString"
            | "FunctionNodeInputSpecialCharacters"
            | "FunctionNodeStringLength"
            | "FunctionNodeStringToValue"
            | "FunctionNodeTrimString"
            | "FunctionNodeValueToString"
            | "CompositorNodeTrackPos"
            | "NodeImplicitConversion"
            | "GeometryNodeIndexSwitch"
            | "GeometryNodeMenuSwitch"
            | "GeometryNodeSwitch"
            | "CompositorNodeSwitch"
            | "CompositorNodeSwitchView" => self.input(g),
            "CompositorNodeDilateErode"
            | "CompositorNodeInpaint"
            | "CompositorNodeMaskToSDF"
            | "CompositorNodeChannelMatte"
            | "CompositorNodeChromaMatte"
            | "CompositorNodeColorMatte"
            | "CompositorNodeColorSpill"
            | "CompositorNodeDiffMatte"
            | "CompositorNodeDistanceMatte"
            | "CompositorNodeKeying"
            | "CompositorNodeLumaMatte"
            | "CompositorNodeBoxMask"
            | "CompositorNodeCryptomatteV2"
            | "CompositorNodeCryptomatte"
            | "CompositorNodeDoubleEdgeMask"
            | "CompositorNodeEllipseMask"
            | "CompositorNodeIDMask" => self.mask(g),
            "FunctionNodeBitMath"
            | "FunctionNodeBooleanMath"
            | "ShaderNodeClamp"
            | "FunctionNodeCompare"
            | "ShaderNodeFloatCurve"
            | "FunctionNodeFloatToInt"
            | "FunctionNodeHashValue"
            | "FunctionNodeIntegerMath"
            | "ShaderNodeMapRange"
            | "ShaderNodeMath"
            | "FunctionNodeRandomValue"
            | "CompositorNodeRelativeToPixel"
            | "ShaderNodeCombineXYZ"
            | "FunctionNodeGetVectorComponent"
            | "ShaderNodeMapRange:VECTOR"
            | "ShaderNodeRadialTiling"
            | "ShaderNodeSeparateXYZ"
            | "ShaderNodeVectorCurve"
            | "ShaderNodeVectorMath"
            | "ShaderNodeVectorRotate" => self.math(),
            "CompositorNodeGroup:3D to Screen Space"
            | "CompositorNodeGroup:Combine Cylindrical"
            | "CompositorNodeGroup:Combine Spherical"
            | "CompositorNodeGroup:Project with Depth"
            | "CompositorNodeGroup:Retime"
            | "CompositorNodeGroup:Screen to 3D Space"
            | "CompositorNodeGroup:Separate Cylindrical"
            | "CompositorNodeGroup:Separate Spherical"
            | "CompositorNodeGroup:Transform and Project"
            | "FunctionNodeCombineMatrix"
            | "FunctionNodeCombineTransform"
            | "FunctionNodeInvertMatrix"
            | "FunctionNodeMatrixDeterminant"
            | "FunctionNodeMatrixSVD"
            | "FunctionNodeMatrixMultiply"
            | "FunctionNodeProjectPoint"
            | "FunctionNodeSeparateMatrix"
            | "FunctionNodeSeparateTransform"
            | "FunctionNodeTransformDirection"
            | "FunctionNodeTransformPoint"
            | "FunctionNodeTransposeMatrix"
            | "FunctionNodeAlignRotationToVector"
            | "FunctionNodeAxesToRotation"
            | "FunctionNodeAxisAngleToRotation"
            | "FunctionNodeEulerToRotation"
            | "FunctionNodeInvertRotation"
            | "FunctionNodeQuaternionToRotation"
            | "FunctionNodeRotateRotation"
            | "FunctionNodeRotateVector"
            | "FunctionNodeRotationToAxisAngle"
            | "FunctionNodeRotationToEuler"
            | "FunctionNodeRotationToQuaternion"
            | "GeometryNodeInputActiveCamera"
            | "GeometryNodeBoneInfo"
            | "GeometryNodeCameraInfo"
            | "GeometryNodeIsViewport"
            | "GeometryNodeObjectInfo"
            | "CompositorNodeSceneTime"
            | "CompositorNodeTime" => self.space(g),
            "CompositorNodeGroup:Film Grain"
            | "CompositorNodeGroup:Sensor Noise"
            | "CompositorNodeBokehImage"
            | "ShaderNodeTexBrick"
            | "ShaderNodeTexChecker"
            | "ShaderNodeTexGabor"
            | "ShaderNodeTexGradient"
            | "ShaderNodeTexMagic"
            | "ShaderNodeTexNoise"
            | "ShaderNodeTexVoronoi"
            | "ShaderNodeTexWave"
            | "ShaderNodeTexWhiteNoise" => self.texture(),
            "CompositorNodeGroup:Chromatic Aberration"
            | "CompositorNodeGroup:Vignette"
            | "CompositorNodePlaneTrackDeform"
            | "CompositorNodeStabilize"
            | "CompositorNodeCornerPin"
            | "CompositorNodeCrop"
            | "CompositorNodeDisplace"
            | "CompositorNodeFlip"
            | "CompositorNodeLensdist"
            | "CompositorNodeMapUV"
            | "CompositorNodeMovieDistortion"
            | "CompositorNodeRotate"
            | "CompositorNodeScale"
            | "CompositorNodeTransform"
            | "CompositorNodeTranslate"
            | "CompositorNodeSplit" => self.warp(),
            _ => Err(format!("Unknown compositor operation {}", self.id)),
        }
    }
}
