use super::*;
use std::fmt::Write;
use wgpu::naga::{
    self,
    valid::{Capabilities, ValidationFlags, Validator},
};

mod extra;
mod flow;
mod ies;
mod math;
mod script;
mod surface;
#[cfg(test)]
mod tests;

mod textures;

const HOOK: &str = r#"
    let result=graph_surface(input,n,v,front);
    if result.a>=0. {
        if result.a<0.001 {discard;}
        return vec4f(surface_detail(input,n,display_surface(result.rgb)),scene.eye.w*saturate(result.a));
    }
"#;
const HEADER: &str = r#"
fn graph_surface(original:Surface,initial_n:vec3f,v:vec3f,front:bool)->vec4f{
    var input=original;
    var n=initial_n;
    var medium_depth=1.;
    var info=values[input.slot*2u];
    var span=values[input.slot*2u+1u];
    var generated=(input.local_pos-info.xyz)/max(span.xyz,vec3f(1e-8));
    let uv=select(generated,vec3f(input.ao,input.weight,0.),scene.image.z<0. && (input.ao!=-1. || input.weight!=-1.));
    let vis=ambient_visibility(input,n);
    let light=scene.workbench.sun.xyz;
    let random=hash3(vec3f(abs(input.object),2.,11.)).x;
    switch u32(info.w){
"#;

fn validate(source: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&module)
        .map_err(|e| e.emit_to_string(source))?;
    Ok(())
}

pub(super) fn build(
    values: Vec<[f32; 4]>,
    trees: &[&Tree],
    previous: Option<&Arc<str>>,
) -> Result<Program, String> {
    let mut program = Program {
        values,
        ..Default::default()
    };
    let mut body = String::from(HEADER);
    for (i, tree) in trees.iter().enumerate() {
        let mark = (
            program.values.len(),
            program.maps.len(),
            program.uv,
            program.attributes.len(),
            program.screen,
            program.wire,
            program.animated,
            program.rays,
        );
        let mut branch = Branch::new(&mut program, tree);
        match branch.surface() {
            Ok(result) => {
                writeln!(
                    body,
                    "case {}u: {{\n{}return {result};\n}}",
                    i + 1,
                    branch.code
                )
                .unwrap();
            }
            Err(message) => {
                program.values.truncate(mark.0);
                program.maps.truncate(mark.1);
                program.uv = mark.2;
                program.attributes.truncate(mark.3);
                program.screen = mark.4;
                program.wire = mark.5;
                program.animated = mark.6;
                program.rays = mark.7;
                program.warning = Some(message);
            }
        }
        if body.len() > 1_000_000 {
            return Err("Material too complex for live preview".into());
        }
    }
    if body == HEADER {
        return Err(program
            .warning
            .unwrap_or_else(|| "Connect Material Output".into()));
    }
    let mut source = String::from("diagnostic(off, derivative_uniformity);\n");
    source += &include_str!("../../viewport.wgsl").replace("// NODE_SURFACE", HOOK);
    source += include_str!("../native.wgsl");
    source += include_str!("extra.wgsl");
    if program.rays {
        writeln!(
            source,
            "fn ray_bounds()->vec2u{{return vec2u(values[{}u].xy);}}",
            program.values.len()
        )
        .unwrap();
        program.values.push([0.; 4]);
    } else {
        source += "fn ray_bounds()->vec2u{return vec2u(0u);}\n";
    }
    if !program.attributes.is_empty() {
        writeln!(source,"fn mesh_field(input:Surface,i:u32)->vec4f{{
            let stride={}u;
            let start={}u+i+(input.vertex_id-input.vertex_id%3u)*stride;
            return values[start]*input.bary.x+values[start+stride]*input.bary.y+values[start+2u*stride]*input.bary.z;
        }}",program.attributes.len(),program.values.len()).unwrap();
    }
    for i in 0..program.maps.len() {
        writeln!(
            source,
            "@group(3) @binding({}) var map{i}:texture_2d_array<f32>;",
            i + 2
        )
        .unwrap();
    }
    source += &body;
    source += "default:{return vec4f(-1.);}\n}}\n";
    if let Some(old) = previous
        && **old == source
    {
        program.source = old.clone();
    } else {
        validate(&source).map_err(|err| {
            eprintln!("{err}");
            "Material shader failed validation · Showing base material".to_string()
        })?;
        program.source = source.into();
    }
    Ok(program)
}

struct Branch<'a> {
    serial: usize,
    uniforms: uniform::Uniforms<'a>,
    tree: &'a Tree,
    program: &'a mut Program,
    links: BTreeMap<(usize, &'a str), &'a Link>,
    computed: BTreeMap<(usize, String), String>,
    code: String,
}

impl Shader {
    pub(in crate::material) fn setting(&self, key: &str) -> &Value {
        self.settings
            .get(key)
            .or_else(|| {
                self.spec()
                    .settings
                    .iter()
                    .find(|s| s.key == key)
                    .map(|s| &s.value)
            })
            .unwrap_or(&Value::Null)
    }
    pub(in crate::material) fn mode(&self, key: &str) -> &str {
        self.setting(key).as_str().unwrap_or_default()
    }
    fn enabled(&self, key: &str) -> bool {
        self.setting(key).as_bool() == Some(true)
    }
}

#[derive(Default)]
struct Inputs(BTreeMap<&'static str, String>);
impl Inputs {
    fn get(&self, k: &str) -> &str {
        self.0.get(k).map_or("vec4f(0.)", String::as_str)
    }
    fn f(&self, k: &str) -> String {
        format!("{}.x", self.get(k))
    }
    fn v(&self, k: &str) -> String {
        format!("{}.xyz", self.get(k))
    }
}

impl Program {
    fn parameter(&mut self, value: &Value) -> String {
        let number = |x: &Value| x.as_f64().unwrap_or_else(|| f64::from(x == true)) as f32;
        let mut data = [0., 0., 0., 1.];
        if let Some(a) = value.as_array() {
            for (dst, src) in data.iter_mut().zip(a) {
                *dst = number(src);
            }
        } else {
            data[..3].fill(number(value));
        }
        let index = self.values.len();
        self.values.push(data);
        format!("values[{index}u]")
    }
    fn curve(&mut self, knots: &[(f32, [f32; 4])], mode: Interpolation, fac: &str) -> String {
        let start = self.values.len();
        for (x, color) in knots {
            self.values.extend([[*x; 4], *color]);
        }
        format!("curve({start}u,{}u,{}u,{fac})", knots.len(), mode as u32)
    }
    fn warn(&mut self, msg: &str) {
        self.warning.get_or_insert_with(|| msg.into());
    }
}

type Expr = Result<String, String>;

impl<'a> Branch<'a> {
    fn new(program: &'a mut Program, tree: &'a Tree) -> Self {
        Self {
            serial: 0,
            uniforms: uniform::Uniforms::new(tree),
            tree,
            program,
            links: tree
                .links
                .iter()
                .map(|l| ((l.to, l.input.as_str()), l))
                .collect(),
            computed: BTreeMap::new(),
            code: String::new(),
        }
    }
    fn output(&mut self, id: usize, key: &str, depth: usize) -> Expr {
        if depth > 96 || self.serial > 1024 {
            return Err("Material too complex for live preview".into());
        }
        let port = (id, key.to_owned());
        if let Some(old) = self.computed.get(&port) {
            return Ok(old.clone());
        }
        self.serial += 1;
        if let Some(expr) = self.structural(id, key, depth)? {
            return Ok(self.store(port, expr));
        }
        let node = &self.tree.nodes[id];
        let mut args = Inputs::default();
        for (i, s) in node.spec().inputs.iter().enumerate() {
            let name = s.key.as_str();
            let expr = if let Some(&link) = self.links.get(&(id, name))
                && node.visible(i, false)
            {
                let expr = self.output(link.from, &link.output, depth + 1)?;
                let from = self.tree.nodes[link.from]
                    .spec()
                    .outputs
                    .iter()
                    .find(|p| p.key == link.output)
                    .unwrap();
                match (from.kind.as_str(), s.kind.as_str()) {
                    ("RGBA", "VALUE" | "INT" | "BOOLEAN") => format!("gray(luma({expr}.xyz))"),
                    ("VECTOR", "VALUE" | "INT" | "BOOLEAN") => {
                        format!("gray(dot({expr}.xyz,vec3f(1./3.)))")
                    }
                    _ => expr,
                }
            } else if let Some(value) = node.inputs.get(name) {
                self.program.parameter(value)
            } else if !s.value.is_null() {
                self.program.parameter(&s.value)
            } else {
                match name {
                    "Normal" | "Coat Normal" | "Clear Coat Normal" => "vec4f(n,1.)".into(),
                    "Position" => "vec4f(input.position,1.)".into(),
                    "Direction" => "vec4f(-v,1.)".into(),
                    "Random" => "gray(random)".into(),
                    "Tangent" => "vec4f(0.)".into(),
                    "Vector" if node.id == "ShaderNodeRadialTiling" => "vec4f(generated,1.)".into(),
                    "Vector" if node.id == "ShaderNodeTexImage" => {
                        self.program.uv = true;
                        "vec4f(uv,1.)".into()
                    }
                    "Vector"
                        if matches!(
                            node.id.as_str(),
                            "ShaderNodeTexEnvironment" | "ShaderNodeTexSky"
                        ) =>
                    {
                        "vec4f(reflect(-v,n),1.)".into()
                    }
                    "Vector" => "vec4f(generated,1.)".into(),
                    _ => "vec4f(0.)".into(),
                }
            };
            args.0.insert(name, expr);
        }
        let expr = self.program.expression(node, key, &args)?;
        Ok(self.store(port, expr))
    }
    fn store(&mut self, port: (usize, String), expr: String) -> String {
        let name = format!("r{}", self.serial);
        self.serial += 1;
        writeln!(self.code, "let {name}:vec4f={expr};").unwrap();
        self.computed.insert(port, name.clone());
        name
    }
}

fn unsupported(node: &Shader) -> String {
    format!("Check the socket or mode on {}", node.spec().name)
}

impl Program {
    fn expression(&mut self, node: &Shader, key: &str, a: &Inputs) -> Expr {
        let id = node.id.trim_start_matches("ShaderNode");
        let g = |k| a.get(k);
        let f = |k| a.f(k);
        let v = |k| a.v(k);
        let result = match id {
            "RGB" | "Value" | "Normal" => {
                let socket = &node.spec().outputs[0];
                let param = self.parameter(node.outputs.get(&socket.key).unwrap_or(&socket.value));
                if key == "Dot" {
                    format!("gray(dot({param}.xyz,{}))", v("Normal"))
                } else {
                    param
                }
            }
            "NodeReroute" => g("Input").into(),
            "NodeImplicitConversion" => g("Value").into(),
            "NodeEnableOutput" => format!("select(vec4f(0.),{},{}!=0.)", g("Value"), f("Enable")),
            "GeometryNodeSwitch" => {
                format!("select({},{},{}!=0.)", g("False"), g("True"), f("Switch"))
            }
            "GeometryNodeIndexSwitch" => {
                format!("select({},{},{}>=1.)", g("Item_0"), g("Item_1"), f("Index"))
            }
            "GeometryNodeMenuSwitch" => {
                format!("select({},{},{}>=1.)", g("Item_0"), g("Item_1"), f("Menu"))
            }
            "GeometryNodeInputSceneTime" => {
                self.animated = true;
                if key == "Seconds" {
                    "gray(scene.tint.w)".into()
                } else {
                    "gray(scene.tint.z)".into()
                }
            }
            "Attribute" | "Bevel" | "BsdfHair" | "BsdfHairPrincipled" | "BsdfRayPortal"
            | "HairInfo" | "ParticleInfo" | "PointInfo" | "RadialTiling" | "Raycast"
            | "TexGabor" | "UVAlongStroke" | "VolumeAbsorption" | "VolumeCoefficients"
            | "VolumeInfo" | "VolumePrincipled" | "VolumeScatter" | "Wireframe" => {
                return self.extra(node, key, a);
            }
            "FunctionNodeInputBool" => self.parameter(node.setting("boolean")),
            "FunctionNodeInputInt" => self.parameter(node.setting("integer")),
            "FunctionNodeInputVector" => self.parameter(node.setting("vector")),
            "FunctionNodeGetVectorComponent" => {
                format!("gray({}[u32(clamp({},0.,2.))])", g("Vector"), f("Index"))
            }
            "ValToRGB" => {
                let mut knots = node.ramp.clone();
                knots.sort_by(|a, b| a.0.total_cmp(&b.0));
                let ramp = self.curve(&knots, node.interpolation, &f("Fac"));
                if key == "Alpha" {
                    format!("gray({ramp}.a)")
                } else {
                    ramp
                }
            }
            "FloatCurve" | "RGBCurve" | "VectorCurve" => {
                let sample = |i: usize, x: &str, p: &mut Program| {
                    let points: Vec<_> = node.curves[i].iter().map(|&[a, b]| (a, [b; 4])).collect();
                    format!("{}.x", p.curve(&points, Interpolation::Linear, x))
                };
                if id == "FloatCurve" {
                    let x = f("Value");
                    format!("gray(mix({x},{},{}))", sample(0, &x, self), f("Factor"))
                } else {
                    let c = g(if id == "VectorCurve" {
                        "Vector"
                    } else {
                        "Color"
                    });
                    let [x, y, z] = std::array::from_fn(|i| {
                        let t = sample(i, &format!("{c}[{i}]"), self);
                        if id == "RGBCurve" {
                            sample(3, &t, self)
                        } else {
                            t
                        }
                    });
                    format!("vec4f(mix({c}.xyz,vec3f({x},{y},{z}),{}),{c}.a)", f("Fac"))
                }
            }
            "Mapping"
            | "VectorRotate"
            | "VectorMath"
            | "Math"
            | "FunctionNodeIntegerMath"
            | "FunctionNodeBooleanMath"
            | "MapRange"
            | "Clamp"
            | "Squeeze"
            | "Mix"
            | "MixRGB"
            | "CombineXYZ"
            | "SeparateXYZ"
            | "CombineColor"
            | "SeparateColor"
            | "HueSaturation"
            | "RGBToBW"
            | "Gamma"
            | "Invert"
            | "BrightContrast" => return math::operation(node, key, a),
            "TexCoord" | "UVMap" | "NewGeometry" | "Tangent" | "NormalMap" | "Bump"
            | "ObjectInfo" | "VertexColor" | "CameraData" | "Displacement"
            | "VectorDisplacement" | "VectorTransform" => return self.coordinates(node, key, a),
            _ if id.starts_with("Tex") => return self.texture(node, key, a),
            _ => return self.surface(node, key, a),
        };
        Ok(result)
    }
}
