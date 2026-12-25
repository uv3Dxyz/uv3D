#![doc = include_str!("../README.md")]

#[doc(hidden)]
pub mod abi;
mod value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub use value::{Descriptor, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub nodes: Vec<NodeSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    Generator,
    Modifier,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeSpec {
    pub key: String,
    pub label: String,
    pub kind: NodeKind,
    pub parameters: Vec<Descriptor>,
    pub description: String,
    pub time_dependent: bool,
}

/// Inputs are a snapshot. All connections, animation and drivers have already
/// been resolved. Frame and fps are present only for time-dependent nodes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Context {
    pub key: String,
    pub node_id: u64,
    pub parameters: BTreeMap<String, Value>,
    pub clock: Option<Clock>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clock {
    pub frame: i32,
    pub fps: u32,
}

impl Clock {
    pub fn seconds(self) -> f32 {
        (self.frame as f32 - 1.) / self.fps as f32
    }
}

impl Context {
    pub fn value(&self, key: &str) -> Result<&Value, String> {
        self.parameters
            .get(key)
            .ok_or_else(|| format!("Missing parameter '{key}'"))
    }
    pub fn float(&self, key: &str) -> Result<f32, String> {
        match self.value(key)? {
            Value::Float(x) => Ok(*x),
            _ => Err(format!("Expected a float for '{key}'")),
        }
    }
    pub fn integer(&self, key: &str) -> Result<i64, String> {
        match self.value(key)? {
            Value::Integer(x) => Ok(*x),
            _ => Err(format!("Expected an integer for '{key}'")),
        }
    }
    pub fn boolean(&self, key: &str) -> Result<bool, String> {
        match self.value(key)? {
            Value::Bool(x) => Ok(*x),
            _ => Err(format!("Expected a toggle for '{key}'")),
        }
    }
}

/// Polygon indices are zero-based. Optional UVs are per vertex or use a
/// separate polygon index list for seams.
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub faces: Vec<Vec<u32>>,
    pub edges: Vec<[u32; 2]>,
    pub uv: Vec<[f32; 2]>,
    pub uv_faces: Vec<Vec<u32>>,
}

pub type Generator = fn(&Context) -> Result<Mesh, String>;
pub type Modifier = fn(&Context, &mut [[f32; 3]]) -> Result<(), String>;
enum Callback {
    Generator(Generator),
    Modifier(Modifier),
}

pub struct Node {
    spec: NodeSpec,
    callback: Callback,
}
impl Node {
    fn new(key: &str, label: &str, callback: Callback) -> Self {
        let kind = match callback {
            Callback::Generator(_) => NodeKind::Generator,
            Callback::Modifier(_) => NodeKind::Modifier,
        };
        Self {
            spec: NodeSpec {
                key: key.into(),
                label: label.into(),
                kind,
                parameters: vec![],
                description: String::new(),
                time_dependent: false,
            },
            callback,
        }
    }
    pub fn generator(key: &str, label: &str, generate: Generator) -> Self {
        Self::new(key, label, Callback::Generator(generate))
    }
    pub fn modifier(key: &str, label: &str, modify: Modifier) -> Self {
        Self::new(key, label, Callback::Modifier(modify))
    }
    pub fn description(mut self, text: &str) -> Self {
        self.spec.description = text.into();
        self
    }
    pub fn parameter(mut self, field: Descriptor) -> Self {
        self.spec.parameters.push(field);
        self
    }
    pub fn time_dependent(mut self) -> Self {
        self.spec.time_dependent = true;
        self
    }
}

pub struct Addon {
    manifest: Manifest,
    callbacks: Vec<Callback>,
}

impl Addon {
    pub fn new(id: &str, name: &str, version: &str) -> Self {
        Self {
            manifest: Manifest {
                id: id.into(),
                name: name.into(),
                version: version.into(),
                nodes: vec![],
            },
            callbacks: vec![],
        }
    }
    pub fn node(mut self, node: Node) -> Self {
        self.manifest.nodes.push(node.spec);
        self.callbacks.push(node.callback);
        self
    }
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
}

/// Export a versioned entry point. The registration function is called once
/// per library load. Callbacks must be deterministic and thread-safe.
#[macro_export]
macro_rules! export_addon {
    ($register:path) => {
        #[doc(hidden)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn uv3d_addon_v1(
            request: *const u8,
            len: usize,
            vertices: *mut [f32; 3],
            count: usize,
            send: $crate::abi::Reply,
            user: *mut ::std::ffi::c_void,
        ) -> i32 {
            static ADDON: ::std::sync::OnceLock<$crate::Addon> = ::std::sync::OnceLock::new();
            // SAFETY: the uv3D host provides borrowed buffers and a synchronous reply.
            unsafe {
                $crate::abi::dispatch(
                    || ADDON.get_or_init($register),
                    request,
                    len,
                    vertices,
                    count,
                    send,
                    user,
                )
            }
        }
    };
}
