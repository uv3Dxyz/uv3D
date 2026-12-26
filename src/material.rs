//! Shader trees belong to Material nodes. Their links are independent of
//! geometry wires and use Blender's socket identifiers, including duplicates.
pub(crate) mod cycles;
mod editor;
mod expression;
mod interfaces;
mod library;
pub(crate) mod native;
#[cfg(test)]
pub(crate) mod tests;
mod uniform;
use crate::{graph::Material, *};
pub(crate) use editor::{Editor, Entry, catalog};
pub(crate) use library::{Job, ResultFile};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{Arc, LazyLock},
};
pub(crate) use uniform::text_operation;

static CATALOG: LazyLock<Vec<Spec>> = LazyLock::new(interfaces::catalog);
const PRINCIPLED: &str = "ShaderNodeBsdfPrincipled";
const OUTPUT: &str = "ShaderNodeOutputMaterial";

#[derive(Deserialize)]
struct Spec {
    id: String,
    category: String,
    name: String,
    inputs: Vec<Socket>,
    outputs: Vec<Socket>,
    settings: Vec<Setting>,
}

#[derive(Deserialize)]
struct Socket {
    name: String,
    key: String,
    kind: String,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    hidden: bool,
}

#[derive(Deserialize)]
struct Setting {
    name: String,
    key: String,
    value: Value,
    #[serde(default)]
    choices: BTreeMap<String, String>,
    #[serde(default)]
    modes: BTreeMap<String, Vec<usize>>,
}

fn spec(id: &str) -> Option<&'static Spec> {
    CATALOG
        .binary_search_by_key(&id, |s| s.id.as_str())
        .ok()
        .map(|i| &CATALOG[i])
}

type Values = BTreeMap<String, Value>;

fn curve_channels(id: &str) -> &'static [&'static str] {
    match id {
        "ShaderNodeFloatCurve" => &["Value"],
        "ShaderNodeRGBCurve" => &["Red", "Green", "Blue", "Combined"],
        "ShaderNodeVectorCurve" => &["X", "Y", "Z"],
        _ => &[],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Interpolation {
    #[default]
    Linear,
    Constant,
    Ease,
    Cardinal,
    BSpline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Shader {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<Box<Tree>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    text: String,
    #[serde(default)]
    active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame: Option<usize>,
    id: String,
    position: [f32; 2],
    settings: Values,
    inputs: Values,
    outputs: Values,
    image: Option<PathBuf>,
    tiled: bool,
    non_color: bool,
    ramp: Vec<(f32, [f32; 4])>,
    #[serde(default)]
    interpolation: Interpolation,
    #[serde(default)]
    curves: Vec<Vec<[f32; 2]>>,
}

impl Shader {
    fn new(id: &str, position: [f32; 2]) -> Self {
        let min = if id == "ShaderNodeVectorCurve" {
            -1.
        } else {
            0.
        };
        Self {
            group: (id == "ShaderNodeGroup").then(|| Box::new(Tree::group())),
            text: match id {
                "ShaderNodeScript" => "mix(Input, color(u, v, 0.5), 0.5)",
                "NodeFrame" => "Frame",
                _ => "",
            }
            .into(),
            active: false,
            frame: None,
            id: id.into(),
            position,
            settings: Values::new(),
            inputs: Values::new(),
            outputs: Values::new(),
            image: None,
            tiled: false,
            non_color: false,
            interpolation: Interpolation::default(),
            curves: vec![vec![[min, min], [1., 1.]]; curve_channels(id).len()],
            ramp: if id == "ShaderNodeValToRGB" {
                vec![(0., [0., 0., 0., 1.]), (1., [1.; 4])]
            } else {
                vec![]
            },
        }
    }
    fn spec(&self) -> &'static Spec {
        spec(&self.id).unwrap()
    }
    fn visible(&self, index: usize, output: bool) -> bool {
        let s = self.spec();
        let hidden = if output {
            s.outputs[index].hidden
        } else {
            s.inputs[index].hidden
        };
        let slot = if output {
            index + s.inputs.len()
        } else {
            index
        };
        for prop in &s.settings {
            if let Some(value) = self.settings.get(&prop.key).and_then(Value::as_str)
                && let Some(unavailable) = prop.modes.get(value)
                && unavailable.contains(&slot) != hidden
            {
                return hidden;
            }
        }
        !hidden
    }

    fn validate(&self) -> bool {
        let Some(s) = spec(&self.id) else {
            return false;
        };
        let matches = |a: &Value, b: &Value| match (a, b) {
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && b.iter().all(Value::is_number)
            }
            (Value::Number(a), Value::Number(b)) => a.is_f64() || b.is_i64(),
            (Value::String(_), Value::String(_)) | (Value::Bool(_), Value::Bool(_)) => true,
            _ => false,
        };
        let valid = |values: &Values, sockets: &[Socket]| {
            values.iter().all(|(key, value)| {
                sockets
                    .iter()
                    .any(|sock| sock.key == *key && matches(&sock.value, value))
            })
        };
        self.text.len() <= 65536
            && self.group.as_ref().is_none_or(|t| {
                self.id == "ShaderNodeGroup"
                    && t.nodes.len() >= 2
                    && t.nodes[..2].iter().all(|s| s.id == "NodeReroute")
                    && t.validate().is_ok()
            })
            && self.position.iter().all(|p| p.is_finite() && p.abs() < 1e7)
            && valid(&self.inputs, &s.inputs)
            && valid(&self.outputs, &s.outputs)
            && self.curves.len() == curve_channels(&self.id).len()
            && self.curves.iter().all(|points| {
                (2..=64).contains(&points.len())
                    && points.iter().flatten().all(|x| x.is_finite())
                    && points.windows(2).all(|p| p[0][0] < p[1][0])
            })
            && self.settings.iter().all(|(k, v)| {
                s.settings.iter().any(|p| {
                    p.key == *k
                        && matches(&p.value, v)
                        && (p.choices.is_empty()
                            || v.as_str().is_some_and(|x| p.choices.contains_key(x)))
                })
            })
            && (self.image.is_none()
                || matches!(
                    self.id.as_str(),
                    "ShaderNodeTexImage" | "ShaderNodeTexEnvironment" | "ShaderNodeTexIES"
                ))
            && (if self.id == "ShaderNodeValToRGB" {
                (2..=32).contains(&self.ramp.len())
            } else {
                self.ramp.is_empty()
            })
            && self
                .ramp
                .iter()
                .all(|(p, c)| (0.0..=1.).contains(p) && c.iter().all(|v| v.is_finite()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Link {
    from: usize,
    output: String,
    to: usize,
    input: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tree {
    nodes: Vec<Shader>,
    links: Vec<Link>,
}

// Older projects stored the top-left corners of horizontal cards. Convert
// each tree once on load, including the trees inside group nodes.
impl Serialize for Tree {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut tree = serializer.serialize_struct("Tree", 3)?;
        tree.serialize_field("vertical", &true)?;
        tree.serialize_field("nodes", &self.nodes)?;
        tree.serialize_field("links", &self.links)?;
        tree.end()
    }
}

impl<'de> Deserialize<'de> for Tree {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Saved {
            #[serde(default)]
            vertical: bool,
            nodes: Vec<Shader>,
            links: Vec<Link>,
        }
        let Saved {
            vertical,
            nodes,
            links,
        } = Saved::deserialize(d)?;
        let mut tree = Self { nodes, links };
        if !vertical {
            tree.validate().map_err(serde::de::Error::custom)?;
            tree.arrange(1);
        }
        Ok(tree)
    }
}

impl Tree {
    pub(crate) fn asset_paths(&self, out: &mut Vec<PathBuf>) {
        for n in &self.nodes {
            if let Some(path) = &n.image {
                out.push(path.clone());
            }
            if let Some(child) = &n.group {
                child.asset_paths(out);
            }
        }
    }

    pub(crate) fn relink_assets(&mut self, links: &std::collections::BTreeMap<PathBuf, PathBuf>) {
        for n in &mut self.nodes {
            if let Some(path) = &mut n.image
                && let Some(new) = links.get(path)
            {
                path.clone_from(new);
            }
            if let Some(child) = &mut n.group {
                child.relink_assets(links);
            }
        }
    }

    pub(crate) fn uses_time(&self) -> bool {
        self.nodes.iter().any(|n| {
            matches!(
                n.id.as_str(),
                "GeometryNodeInputSceneTime" | "ShaderNodeParticleInfo" | "ShaderNodePointInfo"
            ) || (n.id == "ShaderNodeScript" && n.text.contains("time"))
                || n.group.as_ref().is_some_and(|g| g.uses_time())
        })
    }
    fn new(m: Material) -> Self {
        let mut t = Self {
            nodes: vec![
                Shader::new(PRINCIPLED, [0., 0.]),
                Shader::new(OUTPUT, [0., 80.]),
            ],
            links: vec![Link {
                from: 0,
                output: "BSDF".into(),
                to: 1,
                input: "Surface".into(),
            }],
        };
        t.sync_surface(m);
        t
    }
    pub(crate) fn sync_surface(&mut self, m: Material) {
        let Some(shader) = self.nodes.iter_mut().find(|s| s.id == PRINCIPLED) else {
            return;
        };
        let [r, g, b] = m.color.map(egui::ecolor::linear_f32_from_gamma_u8);
        shader
            .inputs
            .insert("Base Color".into(), json!([r, g, b, 1.0]));
        shader.inputs.insert("Roughness".into(), json!(m.roughness));
        shader.inputs.insert("Metallic".into(), json!(m.metallic));
    }
    fn surface(&self, m: &mut Material) {
        let Some(n) = self.nodes.iter().find(|s| s.id == PRINCIPLED) else {
            return;
        };
        let value = |key: &str| {
            n.inputs
                .get(key)
                .unwrap_or_else(|| &n.spec().inputs.iter().find(|s| s.key == key).unwrap().value)
        };
        let c = value("Base Color");
        m.color = std::array::from_fn(|i| {
            egui::ecolor::gamma_u8_from_linear_f32(c[i].as_f64().unwrap() as f32)
        });
        m.roughness = (value("Roughness").as_f64().unwrap() as f32).clamp(0., 1.);
        m.metallic = (value("Metallic").as_f64().unwrap() as f32).clamp(0., 1.);
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if self.nodes.iter().any(|s| !s.validate()) {
            return Err("Invalid material node or setting.");
        }
        if self.nodes.iter().any(|s| {
            s.frame.is_some_and(|parent| {
                s.id == "NodeFrame" || self.nodes.get(parent).is_none_or(|n| n.id != "NodeFrame")
            })
        }) {
            return Err("Invalid material frame.");
        }
        let mut dependencies = uv3d::dependency::DependencyGraph::default();
        let mut wired = HashSet::new();
        for link in &self.links {
            let from = self
                .nodes
                .get(link.from)
                .and_then(|n| n.spec().outputs.iter().find(|s| s.key == link.output));
            let to = self
                .nodes
                .get(link.to)
                .and_then(|n| n.spec().inputs.iter().find(|s| s.key == link.input));
            let (Some(a), Some(b)) = (from, to) else {
                return Err("Invalid material socket.");
            };
            if !wired.insert((link.to, &link.input)) {
                return Err("Input already connected.");
            }
            if a.kind == "SHADER"
                && b.kind != "SHADER"
                && !matches!(
                    self.nodes[link.to].id.as_str(),
                    "NodeReroute"
                        | "ShaderNodeGroup"
                        | "NodeClosureOutput"
                        | "GeometryNodeRepeatInput"
                        | "GeometryNodeRepeatOutput"
                        | "NodeCombineBundle"
                        | "NodeEvaluateClosure"
                        | "GeometryNodeMenuSwitch"
                )
            {
                return Err("Connect a shader output to a shader input.");
            }
            dependencies.edge(link.from, link.to);
        }
        if dependencies.schedule().is_err() {
            return Err("Material nodes cannot form a cycle.");
        }
        Ok(())
    }

    fn wire(&mut self, link: Link) -> Result<(), &'static str> {
        let old = self.links.clone();
        self.links
            .retain(|l| (l.to, &l.input) != (link.to, &link.input));
        self.links.push(link);
        if let Err(e) = self.validate() {
            self.links = old;
            return Err(e);
        }
        Ok(())
    }

    fn remove(&mut self, id: usize) {
        self.nodes.remove(id);
        for node in &mut self.nodes {
            node.frame = node
                .frame
                .filter(|&i| i != id)
                .map(|i| i - usize::from(i > id));
        }
        self.links.retain_mut(|l| {
            if l.to == id || l.from == id {
                return false;
            }
            l.to -= usize::from(l.to > id);
            l.from -= usize::from(l.from > id);
            true
        });
    }
}

pub(crate) fn controls(
    ui: &mut Ui,
    current: NodeId,
    shader: &mut Option<Arc<Tree>>,
    m: Material,
    before: Material,
) {
    if m != before
        && let Some(tree) = shader
    {
        Arc::make_mut(tree).sync_surface(m);
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Edit material nodes…")
            .on_hover_text("Open the shader graph for this material")
            .clicked()
        {
            request(ui.ctx(), current);
        }
        if let Some(tree) = shader {
            ui.weak(format!("{} nodes", tree.nodes.len()));
        }
    });
}
pub(crate) fn request(ctx: &Context, target: NodeId) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("material graph request"), target));
}
pub(crate) fn take_request(ctx: &Context) -> Option<NodeId> {
    ctx.data_mut(|d| d.remove_temp(Id::unique("material graph request")))
}

fn ramp_color(sorted: &[(f32, [f32; 4])], interpolation: Interpolation, x: f32) -> [f32; 4] {
    let upper = sorted.partition_point(|s| s.0 <= x);
    let (lo, a) = sorted[upper.saturating_sub(1)];
    let (hi, b) = sorted[upper.min(sorted.len() - 1)];
    let t = ((x - lo) / (hi - lo).max(0.00001)).clamp(0., 1.);
    if matches!(
        interpolation,
        Interpolation::Cardinal | Interpolation::BSpline
    ) {
        let prev = sorted[upper.saturating_sub(2)].1;
        let next = sorted[(upper + 1).min(sorted.len() - 1)].1;
        let t2 = t * t;
        let t3 = t2 * t;
        let weights = if interpolation == Interpolation::BSpline {
            [
                (1. - t).powi(3) / 6.,
                (3. * t3 - 6. * t2 + 4.) / 6.,
                (-3. * t3 + 3. * t2 + 3. * t + 1.) / 6.,
                t3 / 6.,
            ]
        } else {
            let k = 0.71;
            [
                -k * t3 + 2. * k * t2 - k * t,
                (2. - k) * t3 + (k - 3.) * t2 + 1.,
                (k - 2.) * t3 + (3. - 2. * k) * t2 + k * t,
                k * (t3 - t2),
            ]
        };
        return std::array::from_fn(|j| {
            (prev[j] * weights[0] + a[j] * weights[1] + b[j] * weights[2] + next[j] * weights[3])
                .clamp(0., 1.)
        });
    }
    let t = match interpolation {
        Interpolation::Constant => 0.,
        Interpolation::Ease => t * t * (3. - 2. * t),
        _ => t,
    };
    std::array::from_fn(|j| a[j] + (b[j] - a[j]) * t)
}
