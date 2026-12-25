//! Trusted native libraries are owned by the application, never by a project.
//! Projects keep data-only schemas so unavailable nodes remain editable.
mod manager;
mod properties;
mod runtime;
pub(crate) use properties::properties;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::wave;

use crate::{
    geometry::Primitive,
    graph::{Deformation, Kind, NodeId, Part},
    obj::{ObjMesh, Polygon},
    parameter::Field,
    timeline::Timeline,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};
use uv3d::addons::{Clock, Context, Manifest, Mesh, NodeKind, NodeSpec, Value};

pub(crate) use manager::{open, startup, window};

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.bytes()
            .enumerate()
            .all(|(i, c)| c.is_ascii_lowercase() || c == b'_' || i > 0 && c.is_ascii_digit())
}

fn valid_id(s: &str) -> bool {
    s.len() <= 128 && s.split('.').all(identifier)
}
fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 96 && !s.chars().any(char::is_control)
}

fn valid_node(spec: &NodeSpec) -> bool {
    if !identifier(&spec.key)
        || !label(&spec.label)
        || spec.description.len() > 1024
        || spec.parameters.len() > 128
    {
        return false;
    }
    let mut keys = BTreeSet::new();
    let mut labels = BTreeSet::new();
    spec.parameters.iter().all(|p| {
        identifier(&p.key)
            && !p
                .key
                .strip_prefix("weight_")
                .is_some_and(|s| s.parse::<u64>().is_ok())
            && label(&p.label)
            && keys.insert(&p.key)
            && labels.insert(&p.label)
            && p.accepts(&p.default)
            && p.limits.is_none_or(|[lo, hi]| {
                lo <= hi && (lo as f32).is_finite() && (hi as f32).is_finite()
            })
            && (!p.animatable || matches!(p.default, Value::Float(_) | Value::Color(_)))
            && match &p.default {
                Value::Vector(v) => v.len() <= 4,
                Value::Color(_) => p.limits.is_none_or(|limits| limits == [0., 255.]),
                Value::Choice(_) => {
                    p.limits.is_none()
                        && p.choices.len() <= 128
                        && p.choices.iter().all(|s| label(s))
                        && p.choices.iter().collect::<BTreeSet<_>>().len() == p.choices.len()
                }
                Value::Text(_) | Value::Bool(_) => p.limits.is_none(),
                _ => true,
            }
    })
}

fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if !valid_id(&m.id)
        || !label(&m.name)
        || !label(&m.version)
        || m.nodes.is_empty()
        || m.nodes.len() > 256
    {
        return Err("Invalid add-on identity, version or node count.".into());
    }
    let mut keys = BTreeSet::new();
    for spec in &m.nodes {
        if !valid_node(spec) || !keys.insert(&spec.key) {
            return Err(format!(
                "Invalid or duplicate node definition '{}'.",
                spec.key
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Instance {
    pub addon: String,
    pub spec: Arc<NodeSpec>,
    pub values: BTreeMap<String, Value>,
    #[serde(skip)]
    cache: Arc<Mutex<Option<Cache>>>,
}

impl PartialEq for Instance {
    fn eq(&self, other: &Self) -> bool {
        self.addon == other.addon && self.spec == other.spec && self.values == other.values
    }
}

#[derive(Debug)]
struct Cache {
    generation: u64,
    node: NodeId,
    clock: Option<Clock>,
    values: BTreeMap<String, Value>,
    input: Option<(Primitive, Vec<Deformation>)>,
    output: Result<Output, String>,
}

#[derive(Debug, Clone)]
enum Output {
    Generated(Arc<ObjMesh>),
    Modified(Deformation),
}

pub(crate) fn catalog() -> Vec<Kind> {
    let mut entries = Vec::new();
    for lib in runtime::enabled() {
        for spec in &lib.manifest.nodes {
            entries.push(Kind::Addon(Box::new(Instance {
                addon: lib.manifest.id.clone(),
                spec: Arc::new(spec.clone()),
                values: spec
                    .parameters
                    .iter()
                    .map(|p| (p.key.clone(), p.default.clone()))
                    .collect(),
                cache: Default::default(),
            })));
        }
    }
    entries
}

impl Instance {
    pub fn clear_cache(&mut self) {
        self.cache = Default::default();
    }

    pub fn generator(&self) -> bool {
        self.spec.kind == NodeKind::Generator
    }

    pub fn valid(&self) -> bool {
        valid_id(&self.addon)
            && valid_node(&self.spec)
            && self.values.len() == self.spec.parameters.len()
            && self
                .spec
                .parameters
                .iter()
                .all(|p| self.values.get(&p.key).is_some_and(|v| p.accepts(v)))
    }

    pub fn fields(&self) -> Vec<Field> {
        self.spec
            .parameters
            .iter()
            .filter_map(|p| {
                let mut spec = p.clone();
                if spec.animatable && spec.limits.is_none() {
                    spec.limits = Some(if matches!(spec.default, Value::Color(_)) {
                        [0., 255.]
                    } else {
                        [f32::MIN.into(), f32::MAX.into()]
                    });
                }
                Some(Field {
                    value: self.values.get(&spec.key)?.clone(),
                    spec,
                })
            })
            .collect()
    }

    fn library(&self) -> Result<Arc<runtime::Loaded>, String> {
        let Some(lib) = runtime::get(&self.addon) else {
            return Err(format!(
                "{} is unavailable. Load it in File → Add-ons.",
                self.addon
            ));
        };
        let found = lib.manifest.nodes.iter().find(|n| n.key == self.spec.key);
        if !found.is_some_and(|n| {
            n.kind == self.spec.kind
                && n.parameters == self.spec.parameters
                && n.time_dependent == self.spec.time_dependent
        }) {
            return Err(format!(
                "{} needs a compatible definition of '{}'.",
                self.addon, self.spec.key
            ));
        }
        Ok(lib)
    }

    pub fn problem(&self) -> Option<String> {
        let lib = match self.library() {
            Ok(lib) => lib,
            Err(e) => return Some(e),
        };
        let cache = self.cache.lock().unwrap();
        cache
            .as_ref()
            .filter(|c| c.generation == lib.generation)?
            .output
            .as_ref()
            .err()
            .cloned()
    }

    fn run(&self, node: NodeId, time: Timeline, part: Option<&Part>) -> Option<Output> {
        let lib = self.library().ok()?;
        let clock = self.spec.time_dependent.then_some(Clock {
            frame: time.frame,
            fps: time.fps,
        });
        let mut cache = self.cache.lock().unwrap();
        if let Some(old) = cache.as_ref()
            && old.generation == lib.generation
            && old.node == node
            && old.clock == clock
            && old.values == self.values
            && match (&old.input, part) {
                (None, None) => true,
                (Some((shape, deformations)), Some(p)) => {
                    shape == &p.shape && deformations == &p.deformations
                }
                _ => false,
            }
        {
            return old.output.as_ref().ok().cloned();
        }
        let ctx = Context {
            node_id: node,
            key: self.spec.key.clone(),
            clock,
            parameters: self.values.clone(),
        };
        let output = compute(&lib, &ctx, part);
        let result = output.as_ref().ok().cloned();
        *cache = Some(Cache {
            generation: lib.generation,
            node,
            clock,
            values: ctx.parameters,
            input: part.map(|p| (p.shape.clone(), p.deformations.clone())),
            output,
        });
        result
    }

    pub fn generate(&self, node: NodeId, time: Timeline) -> Option<Primitive> {
        let Output::Generated(mesh) = self.run(node, time, None)? else {
            return None;
        };
        Some(Primitive::Obj(Some(mesh)))
    }

    pub fn modify(&self, node: NodeId, time: Timeline, part: &mut Part) {
        if let Some(Output::Modified(layer)) = self.run(node, time, Some(part)) {
            part.deformations.push(layer);
        }
    }
}

fn compute(lib: &runtime::Loaded, ctx: &Context, part: Option<&Part>) -> Result<Output, String> {
    let request = serde_json::to_vec(ctx).map_err(|e| e.to_string())?;
    if let Some(p) = part {
        let mut positions = match &p.shape {
            Primitive::Obj(Some(o)) => o.positions.clone(),
            shape => crate::geometry::Mesh::join(std::slice::from_ref(shape))
                .vertices
                .into_iter()
                .map(|v| v.position)
                .collect(),
        };
        for layer in &p.deformations {
            layer.apply(&mut positions, |point| point);
        }
        lib.invoke(&request, &mut positions)?;
        if positions
            .iter()
            .any(|&v| !glam::Vec3::from(v).length().is_finite())
        {
            return Err("The modifier returned invalid positions.".into());
        }
        return Ok(Output::Modified(Deformation::replace(
            (0..positions.len() as u32).collect::<Vec<_>>(),
            positions,
        )));
    }
    let reply = lib.invoke(&request, &mut [])?;
    let mesh: Mesh =
        serde_json::from_slice(&reply).map_err(|e| format!("Invalid generated mesh. {e}"))?;
    to_obj(mesh).map(|o| Output::Generated(Arc::new(o)))
}

fn to_obj(mesh: Mesh) -> Result<ObjMesh, String> {
    let uv_faces = if mesh.uv_faces.is_empty() && !mesh.uv.is_empty() {
        if mesh.positions.len() != mesh.uv.len() {
            return Err("Expected one UV per vertex or explicit UV faces.".into());
        }
        mesh.faces
            .iter()
            .map(|f| f.iter().copied().map(Some).collect())
            .collect()
    } else {
        mesh.uv_faces
            .into_iter()
            .map(|f| f.into_iter().map(Some).collect())
            .collect()
    };
    ObjMesh::generated(
        mesh.positions,
        mesh.faces.into_iter().map(Polygon::from_vec).collect(),
        mesh.edges,
        mesh.uv,
        uv_faces,
    )
    .map_err(String::from)
}
