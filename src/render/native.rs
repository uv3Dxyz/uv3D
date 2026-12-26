//! Typed compositor sockets, defaults and stable project identifiers.
use super::{Compositor, Graph, Kind, NodeId, Op};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

mod editor;
mod execute;
pub(super) use editor::properties;
pub(super) use execute::Frame;
#[cfg(test)]
mod tests;

static CATALOG: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("native/catalog.json")).expect("built-in compositor schema")
});

#[derive(Debug, Deserialize)]
pub(super) struct Spec {
    id: String,
    pub name: String,
    pub category: String,
    pub inputs: Vec<Field>,
    pub outputs: Vec<Field>,
    settings: Vec<Field>,
    #[serde(default)]
    preset: BTreeMap<String, String>,
    #[cfg(test)]
    asset: Option<String>,
    #[serde(default)]
    constant: bool,
    #[serde(default)]
    curves: Vec<Vec<[f32; 2]>>,
}
#[derive(Debug, Deserialize)]
pub(super) struct Field {
    key: String,
    pub name: String,
    kind: String,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    hidden: bool,
}
impl Field {
    fn accepts(&self, value: &Value) -> bool {
        let finite = |v: &Value| v.as_f64().is_some_and(|x| (x as f32).is_finite());
        match (&self.value, value) {
            (Value::Bool(_), Value::Bool(_)) => true,
            (Value::String(_), Value::String(s)) => {
                self.options.is_empty() || self.options.contains(s)
            }
            (Value::Number(_), Value::Number(_)) => finite(value),
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && b.iter().all(finite),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry(usize);
impl Entry {
    // Factor and mask often precede the image sockets in the socket order.
    // Match compatible inputs first while preserving selection order.
    pub(super) fn auto_connect<'a>(
        self,
        sources: impl Iterator<Item = &'a crate::graph::Node>,
    ) -> Vec<Option<NodeId>> {
        let fields = &self.spec().inputs;
        let mut result = vec![None; fields.len()];
        for source in sources {
            let ty = if let Kind::Compositor(c) = &source.kind
                && let Some(id) = c.op.backend()
                && let Some(p) = &c.catalog
            {
                id.spec()
                    .outputs
                    .get(p.output)
                    .map_or("RGBA", |s| s.kind.as_str())
            } else {
                "RGBA"
            };
            let best = fields
                .iter()
                .enumerate()
                .filter(|(i, f)| result[*i].is_none() && !f.hidden)
                .min_by_key(|(_, f)| {
                    if f.kind == ty {
                        0
                    } else if matches!(
                        f.kind.as_str(),
                        "RGBA" | "VALUE" | "VECTOR" | "INT" | "INT_VECTOR" | "CUSTOM"
                    ) {
                        1
                    } else {
                        2
                    }
                });
            let Some((i, _)) = best else {
                break;
            };
            result[i] = Some(source.id);
        }
        result
    }
    pub(super) fn spec(self) -> &'static Spec {
        &CATALOG[self.0]
    }
    pub fn identifier(self) -> &'static str {
        &self.spec().id
    }
    pub fn summary(self) -> String {
        let s = self.spec();
        let sockets = |list: &[Field]| {
            list.iter()
                .filter(|v| !v.hidden)
                .map(|v| v.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!("{}  →  {}", sockets(&s.inputs), sockets(&s.outputs))
    }
    fn lookup(id: &str) -> Option<Self> {
        CATALOG.iter().position(|v| v.id == id).map(Self)
    }
}
impl Serialize for Entry {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.identifier())
    }
}
impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let id = String::deserialize(d)?;
        Self::lookup(&id)
            .ok_or_else(|| serde::de::Error::custom(format!("Unknown compositor node {id}")))
    }
}
pub(super) fn catalog() -> impl Iterator<Item = Op> {
    (0..CATALOG.len()).map(|i| Op::Catalog(Entry(i)))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Parameters {
    output: usize,
    // Optional source socket overrides, keyed by destination input slot.
    links: BTreeMap<usize, usize>,
    settings: BTreeMap<String, Value>,
    inputs: BTreeMap<String, Value>,
    outputs: BTreeMap<String, Value>,
    #[serde(alias = "datablock", skip_serializing_if = "String::is_empty")]
    object: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracking: Option<std::path::PathBuf>,
    curves: Vec<Vec<[f32; 2]>>,
    ramp: Vec<(f32, [f32; 4])>,
}
impl Parameters {
    pub(super) fn new(entry: Entry) -> Self {
        let mut p = Self {
            curves: entry.spec().curves.clone(),
            ..Self::default()
        };
        if entry.identifier() == "ShaderNodeValToRGB" {
            p.ramp = vec![(0., [0., 0., 0., 1.]), (1., [1.; 4])];
        }
        p
    }
    fn valid(&self, s: &Spec) -> bool {
        let valid = |map: &BTreeMap<String, Value>, fields: &[Field]| {
            map.iter()
                .all(|(k, v)| fields.iter().any(|f| f.key == *k && f.accepts(v)))
        };
        self.output < s.outputs.len().max(1)
            && self
                .links
                .iter()
                .all(|(&i, &output)| i < s.inputs.len() && output < 256)
            && valid(&self.settings, &s.settings)
            && valid(&self.inputs, &s.inputs)
            && (self.outputs.is_empty() || s.constant && valid(&self.outputs, &s.outputs))
            && self.curves.len() == s.curves.len()
            && self
                .curves
                .iter()
                .all(|c| (2..=128).contains(&c.len()) && c.iter().flatten().all(|v| v.is_finite()))
            && if s.id == "ShaderNodeValToRGB" {
                (2..=32).contains(&self.ramp.len())
                    && self
                        .ramp
                        .iter()
                        .all(|(p, c)| (0.0..=1.).contains(p) && c.iter().all(|v| v.is_finite()))
            } else {
                self.ramp.is_empty()
            }
    }
}
impl Op {
    // Keep channel names aligned with the labels used by the timeline and
    // the inspector, including duplicate socket names in Color Correction.
    pub(crate) fn catalog_channels(self) -> impl Iterator<Item = (usize, &'static str, f32)> {
        let fields = self.backend().map_or(&[][..], |id| {
            let s = id.spec();
            if s.constant {
                s.outputs.as_slice()
            } else {
                s.inputs.as_slice()
            }
        });
        fields.iter().enumerate().filter_map(|(slot, f)| {
            if f.kind != "VALUE" {
                return None;
            }
            let name = if fields
                .iter()
                .any(|other| other.name == f.name && other.key != f.key)
            {
                &f.key
            } else {
                &f.name
            };
            Some((slot, name.as_str(), f.value.as_f64()? as f32))
        })
    }
    pub(super) fn backend(self) -> Option<Entry> {
        if let Op::Catalog(key) = self {
            Some(key)
        } else {
            None
        }
    }
    pub(super) fn is_pass(self) -> bool {
        self == Self::Pass
            || self
                .backend()
                .is_some_and(|k| k.identifier() == "CompositorNodeRLayers")
    }
    pub(super) fn is_file(self) -> bool {
        self == Self::File
            || self
                .backend()
                .is_some_and(|k| k.identifier() == "CompositorNodeOutputFile")
    }
    pub(super) fn priority(self) -> u8 {
        if self == Self::Composite
            || self
                .backend()
                .is_some_and(|k| k.identifier() == "NodeGroupOutput")
        {
            4
        } else if self == Self::Viewer
            || self
                .backend()
                .is_some_and(|k| k.identifier() == "CompositorNodeViewer")
        {
            3
        } else if self.is_file() {
            2
        } else if self.is_pass() {
            0
        } else {
            1
        }
    }
    fn has_controls(self) -> bool {
        self.backend().is_some_and(|k| {
            !matches!(
                k.identifier(),
                "CompositorNodeRLayers"
                    | "NodeGroupInput"
                    | "NodeGroupOutput"
                    | "CompositorNodeViewer"
                    | "CompositorNodeOutputFile"
            )
        })
    }
}
impl Compositor {
    pub(crate) fn clear_source_socket(&mut self, slot: usize) {
        if let Some(p) = &mut self.catalog {
            p.links.remove(&slot);
        }
    }
    pub(super) fn valid_backend(&self) -> bool {
        match (self.op.backend(), self.catalog.as_deref()) {
            (Some(id), Some(params)) => params.valid(id.spec()),
            (None, None) => true,
            _ => false,
        }
    }
    pub(super) fn output_label(&self) -> &'static str {
        self.op
            .backend()
            .and_then(|id| id.spec().outputs.get(self.catalog.as_ref()?.output))
            .map_or("Image", |f| &f.name)
    }
}
