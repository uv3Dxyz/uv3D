//! Compile only the connected Cycles shading branch. The native host reads
//! fixed Cycles node tags, typed properties and links from this in-memory data.
use super::*;
use std::fmt::Write;
mod flow;
mod graph;
mod lighting;
mod script;
pub(crate) use graph::Node;
use graph::{Endpoint, ShaderGraph, closure};

#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) enum Proxy {
    #[default]
    Mesh,
    Strand(f32),
    Point(f32),
}

pub(crate) struct Compiled {
    pub nodes: Vec<Node>,
    pub animated: bool,
    pub warning: Option<String>,
}

pub(crate) fn lighting(wb: renderer::Workbench) -> Result<[Compiled; 2], String> {
    let mut world = ShaderGraph::new(wb, Default::default(), Proxy::Mesh);
    let background = world.op(
        "background_shader",
        &[
            ("color", "0.72 0.79 0.92"),
            ("strength", &wb.environment.to_string()),
        ],
        &[],
        "background",
    );
    world.link(&background, 0, "surface");
    let mut sun = ShaderGraph::new(wb, Default::default(), Proxy::Mesh);
    let emission = sun.op(
        "emission",
        &[("color", "1 1 1"), ("strength", "1")],
        &[],
        "emission",
    );
    sun.link(&emission, 0, "surface");
    Ok([world.finish()?, sun.finish()?])
}

pub(crate) fn surface(
    tree: Option<&Tree>,
    base: Material,
    wb: renderer::Workbench,
    time: crate::timeline::ShaderTime,
    proxy: Proxy,
    fields: &[String],
) -> Result<Compiled, String> {
    let mut g = ShaderGraph::new(wb, time, proxy);
    if let Some(tree) = tree {
        Branch::new(tree, fields).surface(&mut g, base)?;
    } else {
        let [r, gc, b] = base.color.map(egui::ecolor::linear_f32_from_gamma_u8);
        let bsdf = g.op(
            "principled_bsdf",
            &[
                ("base_color", &format!("{r} {gc} {b}")),
                ("roughness", &base.roughness.to_string()),
                ("metallic", &base.metallic.to_string()),
            ],
            &[],
            "BSDF",
        );
        g.link(&bsdf, 0, "surface");
    }
    g.finish()
}

fn kind(node: &Shader) -> Result<&'static str, String> {
    Ok(match node.id.as_str() {
        "FunctionNodeBooleanMath" => "boolean_math",
        "FunctionNodeGetVectorComponent" => "get_vector_component",
        "FunctionNodeIntegerMath" => "integer_math",
        "ShaderNodeAddShader" => "add_closure",
        "ShaderNodeAmbientOcclusion" => "ambient_occlusion",
        "ShaderNodeAttribute" => "attribute",
        "ShaderNodeBackground" => "background_shader",
        "ShaderNodeBevel" => "bevel",
        "ShaderNodeBlackbody" => "blackbody",
        "ShaderNodeBrightContrast" => "brightness_contrast",
        "ShaderNodeBsdfAnisotropic" => "glossy_bsdf",
        "ShaderNodeBsdfDiffuse" => "diffuse_bsdf",
        "ShaderNodeBsdfGlass" => "glass_bsdf",
        "ShaderNodeBsdfHair" => "hair_bsdf",
        "ShaderNodeBsdfHairPrincipled" => "principled_hair_bsdf",
        "ShaderNodeBsdfMetallic" => "metallic_bsdf",
        "ShaderNodeBsdfPrincipled" => "principled_bsdf",
        "ShaderNodeBsdfRayPortal" => "ray_portal_bsdf",
        "ShaderNodeBsdfRefraction" => "refraction_bsdf",
        "ShaderNodeBsdfSheen" => "sheen_bsdf",
        "ShaderNodeBsdfToon" => "toon_bsdf",
        "ShaderNodeBsdfTranslucent" => "translucent_bsdf",
        "ShaderNodeBsdfTransparent" => "transparent_bsdf",
        "ShaderNodeBump" => "bump",
        "ShaderNodeCameraData" => "camera_info",
        "ShaderNodeClamp" => "clamp",
        "ShaderNodeCombineColor" => "combine_color",
        "ShaderNodeCombineXYZ" => "combine_xyz",
        "ShaderNodeDisplacement" => "displacement",
        "ShaderNodeEmission" => "emission",
        "ShaderNodeFloatCurve" => "float_curve",
        "ShaderNodeFresnel" => "fresnel",
        "ShaderNodeGamma" => "gamma",
        "ShaderNodeHairInfo" => "hair_info",
        "ShaderNodeHoldout" => "holdout",
        "ShaderNodeHueSaturation" => "hsv",
        "ShaderNodeInvert" => "invert",
        "ShaderNodeLayerWeight" => "layer_weight",
        "ShaderNodeLightFalloff" => "light_falloff",
        "ShaderNodeLightPath" => "light_path",
        "ShaderNodeMapping" => "mapping",
        "ShaderNodeMath" => "math",
        "ShaderNodeMixRGB" => "mix",
        "ShaderNodeMixShader" => "mix_closure",
        "ShaderNodeNewGeometry" => "geometry",
        "ShaderNodeNormal" => "normal",
        "ShaderNodeNormalMap" => "normal_map",
        "ShaderNodeObjectInfo" => "object_info",
        "ShaderNodeParticleInfo" => "particle_info",
        "ShaderNodePointInfo" => "point_info",
        "ShaderNodeRGB" => "color",
        "ShaderNodeRGBCurve" => "rgb_curves",
        "ShaderNodeRGBToBW" => "rgb_to_bw",
        "ShaderNodeRadialTiling" => "radial_tiling",
        "ShaderNodeRaycast" => "raycast",
        "ShaderNodeSeparateColor" => "separate_color",
        "ShaderNodeSeparateXYZ" => "separate_xyz",
        "ShaderNodeSubsurfaceScattering" => "subsurface_scattering",
        "ShaderNodeTangent" => "tangent",
        "ShaderNodeTexBrick" => "brick_texture",
        "ShaderNodeTexChecker" => "checker_texture",
        "ShaderNodeTexCoord" => "texture_coordinate",
        "ShaderNodeTexEnvironment" => "environment_texture",
        "ShaderNodeTexGabor" => "gabor_texture",
        "ShaderNodeTexGradient" => "gradient_texture",
        "ShaderNodeTexIES" => "ies_light",
        "ShaderNodeTexImage" => "image_texture",
        "ShaderNodeTexMagic" => "magic_texture",
        "ShaderNodeTexNoise" => "noise_texture",
        "ShaderNodeTexSky" => "sky_texture",
        "ShaderNodeTexVoronoi" => "voronoi_texture",
        "ShaderNodeTexWave" => "wave_texture",
        "ShaderNodeTexWhiteNoise" => "white_noise_texture",
        "ShaderNodeUVMap" => "uvmap",
        "ShaderNodeValToRGB" => "rgb_ramp",
        "ShaderNodeValue" => "value",
        "ShaderNodeVectorCurve" => "vector_curves",
        "ShaderNodeVectorDisplacement" => "vector_displacement",
        "ShaderNodeVectorMath" => "vector_math",
        "ShaderNodeVectorRotate" => "vector_rotate",
        "ShaderNodeVectorTransform" => "vector_transform",
        "ShaderNodeVertexColor" => "vertex_color",
        "ShaderNodeVolumeAbsorption" => "absorption_volume",
        "ShaderNodeVolumeCoefficients" => "volume_coefficients",
        "ShaderNodeVolumeInfo" => "volume_info",
        "ShaderNodeVolumePrincipled" => "principled_volume",
        "ShaderNodeVolumeScatter" => "scatter_volume",
        "ShaderNodeWavelength" => "wavelength",
        "ShaderNodeWireframe" => "wireframe",
        "ShaderNodeMix" => match node.mode("data_type") {
            "VECTOR" if node.mode("factor_mode") == "NON_UNIFORM" => "mix_vector_non_uniform",
            "VECTOR" => "mix_vector",
            "RGBA" => "mix_color",
            "FLOAT" => "mix_float",
            _ => return Err("Cycles cannot mix rotations".into()),
        },
        "ShaderNodeMapRange" if node.mode("data_type") == "FLOAT_VECTOR" => "vector_map_range",
        "ShaderNodeMapRange" => "map_range",
        _ => return Err(format!("{} is unavailable in Cycles", node.spec().name)),
    })
}

fn socket(kind: &str, key: &str, out: bool) -> String {
    let key = key.trim_end_matches("_FLOAT3");
    match (kind, key, out) {
        (_, "BSDF" | "BSSRDF" | "UV", true) => key.to_owned(),
        ("mix_closure" | "add_closure", "Shader", true) => "closure".into(),
        ("mix_closure" | "add_closure", "Shader", false) => "closure1".into(),
        ("mix_closure" | "add_closure", "Shader_001", false) => "closure2".into(),
        ("map_range", "Vector", true) => "result".into(),
        ("vector_map_range", "Result", true) => "vector".into(),
        ("float_curve", "Factor", false) => "fac".into(),
        ("raycast", "Self Hit", true) => "is_self_hit".into(),
        ("wave_texture", "Phase Offset", false) => "phase".into(),
        ("radial_tiling", "Sides", false) => "r_gon_sides".into(),
        ("radial_tiling", "Roundness", false) => "r_gon_roundness".into(),
        ("radial_tiling", "Segment Width", true) => "max_unit_parameter".into(),
        ("radial_tiling", "Segment Rotation", true) => "x_axis_A_angle_bisector".into(),
        ("subsurface_scattering", "IOR" | "Roughness" | "Anisotropy", false) => {
            format!("subsurface_{}", key.to_ascii_lowercase())
        }
        ("hair_bsdf", "RoughnessU", false) => "roughness_u".into(),
        ("hair_bsdf", "RoughnessV", false) => "roughness_v".into(),
        ("principled_hair_bsdf", "R lobe" | "TT lobe" | "TRT lobe", false) => {
            key.trim_end_matches(" lobe").into()
        }
        ("volume_coefficients", k, false) if k.ends_with(" Coefficients") => {
            k.to_ascii_lowercase().replace(" coefficients", "_coeffs")
        }
        ("bevel", "Normal", true) => "bevel".into(),
        ("rgb_curves" | "vector_curves", "Color" | "Vector", _) => "value".into(),
        ("metallic_bsdf", "Base Color", _) => "color".into(),
        ("metallic_bsdf", "Extinction", _) => "k".into(),
        (
            "glass_bsdf" | "refraction_bsdf" | "fresnel" | "scatter_volume" | "volume_coefficients",
            "IOR",
            _,
        ) => "IOR".into(),
        ("math" | "integer_math" | "boolean_math" | "vector_math", k, false) if k != "Scale" => {
            let (name, index) = k.split_once('_').unwrap_or((k, "0"));
            format!(
                "{}{}",
                name.to_ascii_lowercase(),
                index.parse::<usize>().unwrap_or(0) + 1
            )
        }
        ("mix_color" | "mix_vector" | "mix_vector_non_uniform" | "mix_float", k, _) => {
            let name = k.split('_').next().unwrap();
            if name == "Factor" {
                "fac".into()
            } else {
                name.to_ascii_lowercase()
            }
        }
        ("separate_color" | "combine_color", "Red" | "Green" | "Blue", _) => {
            key[..1].to_ascii_lowercase()
        }
        _ => key.to_ascii_lowercase().replace(' ', "_"),
    }
}

fn setting<'a>(kind: &str, key: &'a str) -> &'a str {
    match (kind, key) {
        (_, "operation") => "math_type",
        (_, "noise_dimensions" | "voronoi_dimensions" | "noise_dimensions_4d") => "dimensions",
        (_, "noise_type" | "gabor_type") => "type",
        (_, "normalize") => "use_normalize",
        (_, "distance") => "metric",
        (_, "from_instancer") => "from_dupli",
        ("mix", "blend_type") => "mix_type",
        (_, "clamp_factor") => "use_clamp",
        (_, "clamp_result") => "use_clamp_result",
        ("vector_map_range", "clamp") => "use_clamp",
        (_, "interpolation_type") => "range_type",
        ("vector_transform", "vector_type") => "transform_type",
        (_, "vector_type") => "mapping_type",
        ("magic_texture", "turbulence_depth") => "depth",
        ("subsurface_scattering", "falloff") => "method",
        (_, "wave_profile") => "profile",
        (_, "rotation_type") => "rotate_type",
        (_, "mode") => "color_type",
        (_, "attribute_name") => "attribute",
        _ => key,
    }
}

fn value(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().take(3).map(value).collect::<Vec<_>>().join(" "),
        Value::String(s) => match s.as_str() {
            "1D" | "2D" | "3D" | "4D" => s.clone(),
            "FRACT" => "fraction".into(),
            "INVERSE_SQRT" => "inversesqrt".into(),
            "SMOOTH_MIN" => "smoothmin".into(),
            "SMOOTH_MAX" => "smoothmax".into(),
            "SIN" => "sine".into(),
            "AXIS_ANGLE" => "axis".into(),
            "HENYEY_GREENSTEIN" => "Henyey-Greenstein".into(),
            "FOURNIER_FORAND" => "Fournier-Forand".into(),
            "DRAINE" => "Draine".into(),
            "RAYLEIGH" => "Rayleigh".into(),
            "MIE" => "Mie".into(),
            "CHIANG" => "Chiang".into(),
            "HUANG" => "Huang".into(),
            "FBM" => "fBM".into(),
            "MULTI_GGX" => "ggx".into(),
            "GGX" => "single_ggx".into(),
            "REPEAT" => "periodic".into(),
            "EXTEND" => "clamp".into(),
            "CLIP" => "black".into(),
            _ => s.to_ascii_lowercase(),
        },
        Value::Bool(v) => u8::from(*v).to_string(),
        _ => v.to_string(),
    }
}

pub(super) fn active_output(tree: &Tree) -> Option<(usize, &Shader)> {
    tree.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| interfaces::output(&n.id) && n.mode("target") != "EEVEE")
        .min_by_key(|(i, n)| {
            (
                !n.active,
                !tree.links.iter().any(|l| l.to == *i),
                n.id != OUTPUT,
                n.mode("target") != "CYCLES",
            )
        })
}

#[derive(Default)]
struct Context {
    bindings: BTreeMap<(usize, String), Endpoint>,
    values: BTreeMap<(usize, String), Endpoint>,
    emitted: BTreeMap<usize, usize>,
    hit: Option<(Endpoint, Endpoint)>,
}

impl Context {
    // Arguments are lexically scoped. Cached shader outputs, on the other
    // hand, must be recomputed at a different hit or on the next iteration.
    fn child(&self) -> Self {
        Self {
            bindings: self.bindings.clone(),
            hit: self.hit.clone(),
            ..Default::default()
        }
    }
}

struct Branch<'a> {
    tree: &'a Tree,
    fields: &'a [String],
    uniforms: uniform::Uniforms<'a>,
    context: Context,
}
impl<'a> Branch<'a> {
    fn new(tree: &'a Tree, fields: &'a [String]) -> Self {
        Self {
            tree,
            fields,
            uniforms: uniform::Uniforms::new(tree),
            context: Context::default(),
        }
    }

    fn visit(
        &mut self,
        g: &mut ShaderGraph,
        i: usize,
        out: &str,
        depth: usize,
    ) -> Result<Endpoint, String> {
        if depth > 96 || g.nodes.len() > 4096 {
            return Err("Cycles graph is too complex".into());
        }
        let port = (i, out.to_owned());
        if let Some(result) = self
            .context
            .bindings
            .get(&port)
            .or_else(|| self.context.values.get(&port))
        {
            return Ok(result.clone());
        }
        let result = if let Some(result) = self.special(g, i, out, depth)? {
            result
        } else {
            self.direct(g, i, out, depth)?
        };
        self.context.values.insert(port, result.clone());
        Ok(result)
    }

    fn direct(
        &mut self,
        g: &mut ShaderGraph,
        i: usize,
        out: &str,
        depth: usize,
    ) -> Result<Endpoint, String> {
        let n = &self.tree.nodes[i];
        let kind = kind(n)?;
        if let Some(&j) = self.context.emitted.get(&i) {
            return Ok((j, socket(kind, out, true)));
        }
        let mut attrs = BTreeMap::new();
        let mut tiles = Vec::new();
        for s in &n.spec().settings {
            let v = n.setting(&s.key);
            let text = if kind == "principled_hair_bsdf" && s.key == "parametrization" {
                match v.as_str() {
                    Some("ABSORPTION") => "Absorption coefficient",
                    Some("MELANIN") => "Melanin concentration",
                    _ => "Direct coloring",
                }
                .to_owned()
            } else if v.is_string() && s.choices.is_empty() {
                v.as_str().unwrap().to_owned()
            } else {
                value(v)
            };
            attrs.insert(setting(kind, &s.key).into(), text);
        }
        let mut sources = vec![];
        let mut weight = None;
        for (slot, s) in n.spec().inputs.iter().enumerate() {
            if !n.visible(slot, false) || s.key == "__extend__" {
                continue;
            }
            let key = socket(kind, &s.key, false);
            if let Some(l) = self
                .tree
                .links
                .iter()
                .find(|l| l.to == i && l.input == s.key)
            {
                let src = self.visit(g, l.from, &l.output, depth + 1)?;
                if s.key == "Weight" {
                    weight = Some(src);
                } else if s.key != "LightIndex" {
                    sources.push((src, key));
                }
            } else if let Some((pos, _)) = &self.context.hit
                && s.key == "Vector"
                && kind.ends_with("_texture")
                && !n.inputs.contains_key("Vector")
                && !matches!(kind, "environment_texture" | "sky_texture")
            {
                let uv = g.hit_attribute(
                    pos.0,
                    if kind == "image_texture" {
                        "uv"
                    } else {
                        "generated"
                    },
                    false,
                );
                sources.push((uv, key));
            } else if !s.value.is_null()
                && (n.inputs.contains_key(&s.key)
                    || !matches!(
                        s.key.as_str(),
                        "Normal" | "Tangent" | "Coat Normal" | "Vector" | "Position" | "Weight"
                    ))
            {
                attrs.insert(key, value(n.inputs.get(&s.key).unwrap_or(&s.value)));
            }
        }
        if matches!(kind, "color" | "value" | "normal") {
            let s = &n.spec().outputs[0];
            attrs.insert(
                if kind == "normal" {
                    "direction"
                } else {
                    "value"
                }
                .into(),
                value(n.outputs.get(&s.key).unwrap_or(&s.value)),
            );
        }
        if kind == "ies_light" && n.image.is_none() && !n.text.is_empty() {
            attrs.insert("ies".into(), n.text.clone());
        } else if matches!(kind, "image_texture" | "environment_texture" | "ies_light") {
            let path = n.image.as_ref().ok_or("Choose a texture file")?;
            if !path.is_file() {
                return Err(format!("Missing {}", path.display()));
            }
            let mut file = path.clone();
            if n.tiled && kind == "image_texture" {
                let (prefix, _, suffix) =
                    renderer::texture::pattern(path).ok_or("Expected a numbered UDIM file")?;
                file.set_file_name(format!(
                    "{prefix}<UDIM>{suffix}.{}",
                    path.extension().unwrap_or_default().to_string_lossy()
                ));
                tiles = renderer::texture::discover(path)?
                    .into_iter()
                    .map(|(i, _)| i as i32)
                    .collect();
            }
            attrs.insert("filename".into(), file.to_string_lossy().into_owned());
            if kind != "ies_light" {
                // Standalone OpenColorIO may default all images to raw.
                // Declare the transfer function for uv3D's color PNGs so
                // sampling and baking do not apply the sRGB curve twice.
                if n.non_color {
                    attrs.insert("colorspace".into(), "data".into());
                } else if path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("png"))
                {
                    attrs.insert("colorspace".into(), "__builtin_srgb".into());
                }
            }
        }
        if !n.ramp.is_empty() {
            let mut stops = n.ramp.clone();
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut color, mut alpha) = (String::new(), String::new());
            for i in 0..=255 {
                let [r, g, b, a] = super::ramp_color(&stops, n.interpolation, i as f32 / 255.);
                write!(color, "{r} {g} {b} ").unwrap();
                write!(alpha, "{a} ").unwrap();
            }
            attrs.insert("ramp".into(), color);
            attrs.insert("ramp_alpha".into(), alpha);
            attrs.insert(
                "interpolate".into(),
                (n.interpolation != Interpolation::Constant).to_string(),
            );
        }
        if !n.curves.is_empty() {
            curve_table(n, &mut attrs);
        }
        let id = g.node(kind, attrs);
        g.nodes[id].tiles = tiles;
        for (src, input) in sources {
            g.link(&src, id, &input);
        }
        let result = (id, socket(kind, out, true));
        if let Some(weight) = weight
            && closure(&result)
        {
            return Ok(g.op(
                "mix_closure",
                &[],
                &[("closure2", &result), ("fac", &weight)],
                "closure",
            ));
        }
        self.context.emitted.insert(i, id);
        Ok(result)
    }
}

fn curve_table(n: &Shader, attrs: &mut BTreeMap<String, String>) {
    let sample = |channel: usize, x: f32| {
        let knots = &n.curves[channel];
        let k = knots
            .partition_point(|p| p[0] < x)
            .clamp(1, knots.len() - 1);
        let [l, a] = knots[k - 1];
        let [r, b] = knots[k];
        a + (b - a) * ((x - l) / (r - l)).clamp(0., 1.)
    };
    let min = if n.curves.len() == 3 { -1. } else { 0. };
    let mut table = String::new();
    for i in 0..256 {
        let x = min + (1. - min) * i as f32 / 255.;
        let x = if n.curves.len() == 4 { sample(3, x) } else { x };
        for channel in 0..n.curves.len().min(3) {
            write!(table, "{} ", sample(channel, x)).unwrap();
        }
    }
    attrs.insert("min_x".into(), min.to_string());
    attrs.insert("max_x".into(), "1".into());
    attrs.insert(
        if n.curves.len() == 1 {
            "curve"
        } else {
            "curves"
        }
        .into(),
        table,
    );
}
