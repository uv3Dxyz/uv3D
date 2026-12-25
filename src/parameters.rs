//! Typed property definitions, animation inputs and dependency evaluation.
//! Identifiers are scoped to a persistent node ID. Labels are presentation only.
use crate::dependency::DependencyGraph;
use crate::drivers::{Clock, Driver, Program};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ParameterRef {
    pub node: u64,
    pub key: String,
}

impl ParameterRef {
    pub fn new(node: u64, key: impl Into<String>) -> Self {
        Self {
            node,
            key: key.into(),
        }
    }
}

impl std::fmt::Display for ParameterRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.node, self.key)
    }
}

pub use uv3d_addon::{Descriptor, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub descriptor: Descriptor,
    pub base: Value,
    pub animated: Value,
    pub evaluated: Value,
    sample: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Driver(ParameterRef, String),
    Duplicate(ParameterRef),
    Unknown(ParameterRef),
    Invalid(ParameterRef),
    Incompatible(ParameterRef),
    Cycle(Vec<ParameterRef>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(id) => write!(f, "Unknown parameter {id}"),
            Self::Driver(id, message) => write!(f, "{id} · {message}"),
            Self::Duplicate(id) => write!(f, "Duplicate parameter or link destination {id}"),
            Self::Incompatible(id) => write!(f, "Incompatible operation on {id}"),
            Self::Invalid(id) => write!(f, "Invalid descriptor or value for {id}"),
            Self::Cycle(ids) => write!(
                f,
                "Circular dependency affecting {}",
                ids.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

impl std::error::Error for Error {}

/// A destination has one input. Links and expression variables participate
/// in the same dependency order and cycle check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Input {
    Source(ParameterRef),
    Driver(Driver),
}
impl Input {
    pub fn source(&self) -> Option<&ParameterRef> {
        if let Self::Source(id) = self {
            Some(id)
        } else {
            None
        }
    }
    pub fn driver(&self) -> Option<&Driver> {
        if let Self::Driver(d) = self {
            Some(d)
        } else {
            None
        }
    }
    pub fn sources(&self) -> impl Iterator<Item = &ParameterRef> {
        self.source().into_iter().chain(
            self.driver()
                .into_iter()
                .flat_map(|d| d.variables.iter().map(|v| &v.source)),
        )
    }
}

/// A registry owns authored values, optional animation samples and a compiled
/// graph of direct links and drivers. Call evaluate after batches of changes.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    parameters: BTreeMap<ParameterRef, Parameter>,
    inputs: BTreeMap<ParameterRef, Input>,
    programs: BTreeMap<ParameterRef, Program>,
    clock: Clock,
    errors: BTreeMap<ParameterRef, String>,
    graph: DependencyGraph<ParameterRef>,
    order: Vec<ParameterRef>,
    levels: Vec<Vec<ParameterRef>>,
    dirty: BTreeSet<ParameterRef>,
}

impl Registry {
    pub fn register(
        &mut self,
        node: u64,
        descriptor: Descriptor,
        base: Value,
    ) -> Result<ParameterRef, Error> {
        let id = ParameterRef::new(node, &descriptor.key);
        if self.parameters.contains_key(&id) {
            return Err(Error::Duplicate(id));
        }
        if node == 0
            || id.key.is_empty()
            || id.key.chars().any(|c| c.is_control() || c.is_whitespace())
            || descriptor
                .limits
                .is_some_and(|[lo, hi]| !lo.is_finite() || !hi.is_finite() || lo > hi)
            || !descriptor.accepts(&descriptor.default)
            || !descriptor.accepts(&base)
        {
            return Err(Error::Invalid(id));
        }
        self.parameters.insert(
            id.clone(),
            Parameter {
                descriptor,
                animated: base.clone(),
                evaluated: base.clone(),
                base,
                sample: None,
            },
        );
        self.graph.add(id.clone());
        self.order.push(id.clone());
        if self.levels.is_empty() {
            self.levels.push(Vec::new());
        }
        self.levels[0].push(id.clone());
        self.dirty.insert(id.clone());
        Ok(id)
    }
    pub fn get(&self, id: &ParameterRef) -> Option<&Parameter> {
        self.parameters.get(id)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&ParameterRef, &Parameter)> {
        self.parameters.iter()
    }
    pub fn source(&self, id: &ParameterRef) -> Option<&ParameterRef> {
        self.inputs.get(id)?.source()
    }
    pub fn inputs(&self) -> &BTreeMap<ParameterRef, Input> {
        &self.inputs
    }
    pub fn driver_error(&self, id: &ParameterRef) -> Option<&str> {
        self.errors.get(id).map(String::as_str)
    }
    pub fn set_clock(&mut self, clock: Clock) {
        if clock != self.clock {
            self.clock = clock;
            self.dirty.extend(
                self.programs
                    .iter()
                    .filter(|(_, p)| p.uses_clock())
                    .map(|(id, _)| id.clone()),
            );
        }
    }
    pub fn set_base(&mut self, id: &ParameterRef, value: Value) -> Result<(), Error> {
        let p = self
            .parameters
            .get_mut(id)
            .ok_or_else(|| Error::Unknown(id.clone()))?;
        if !p.descriptor.accepts(&value) {
            return Err(Error::Invalid(id.clone()));
        }
        if p.base != value {
            p.base = value;
            self.dirty.insert(id.clone());
        }
        Ok(())
    }
    pub fn set_sample(&mut self, id: &ParameterRef, sample: Option<Value>) -> Result<(), Error> {
        let p = self
            .parameters
            .get_mut(id)
            .ok_or_else(|| Error::Unknown(id.clone()))?;
        if !p.descriptor.animatable {
            return Err(Error::Incompatible(id.clone()));
        }
        let sample = match sample {
            Some(v) => Some(
                p.descriptor
                    .constrained(v)
                    .ok_or_else(|| Error::Invalid(id.clone()))?,
            ),
            None => None,
        };
        if p.sample != sample {
            p.sample = sample;
            self.dirty.insert(id.clone());
        }
        Ok(())
    }
    /// Replace the direct links, preserving any expression drivers.
    pub fn set_links(
        &mut self,
        links: impl IntoIterator<Item = (ParameterRef, ParameterRef)>,
    ) -> Result<(), Error> {
        let mut inputs = self.inputs.clone();
        inputs.retain(|_, input| matches!(input, Input::Driver(_)));
        for (src, dst) in links {
            if inputs.insert(dst.clone(), Input::Source(src)).is_some() {
                return Err(Error::Duplicate(dst));
            }
        }
        self.set_inputs(inputs)
    }

    /// Install or remove a single driver, preserving other destinations.
    pub fn set_driver(&mut self, id: &ParameterRef, driver: Option<Driver>) -> Result<(), Error> {
        if self.get(id).is_none() {
            return Err(Error::Unknown(id.clone()));
        }
        let mut inputs = self.inputs.clone();
        if let Some(d) = driver {
            inputs.insert(id.clone(), Input::Driver(d));
        } else if matches!(inputs.get(id), Some(Input::Driver(_))) {
            inputs.remove(id);
        }
        self.set_inputs(inputs)
    }

    /// Compile and validate the entire edit before committing any changes.
    pub fn set_inputs(&mut self, inputs: BTreeMap<ParameterRef, Input>) -> Result<(), Error> {
        if inputs == self.inputs {
            return Ok(());
        }
        let mut graph = DependencyGraph::default();
        for id in self.parameters.keys() {
            graph.add(id.clone());
        }
        let mut programs = BTreeMap::new();
        for (dst, input) in &inputs {
            let to = self.get(dst).ok_or_else(|| Error::Unknown(dst.clone()))?;
            if !to.descriptor.linkable {
                return Err(Error::Incompatible(dst.clone()));
            }
            if let Input::Driver(d) = input {
                if to.base.channels() == 0 {
                    return Err(Error::Incompatible(dst.clone()));
                }
                let program = d.compile().map_err(|e| Error::Driver(dst.clone(), e))?;
                for v in &d.variables {
                    let from = self
                        .get(&v.source)
                        .ok_or_else(|| Error::Unknown(v.source.clone()))?;
                    if v.component.unwrap_or(0) >= from.base.channels() {
                        return Err(Error::Incompatible(v.source.clone()));
                    }
                }
                if !d.muted {
                    programs.insert(dst.clone(), program);
                }
            }
            for src in input.sources() {
                let from = self.get(src).ok_or_else(|| Error::Unknown(src.clone()))?;
                if !from.descriptor.linkable
                    || (matches!(input, Input::Source(_))
                        && (!from.base.same_type(&to.base)
                            || from.descriptor.choices != to.descriptor.choices))
                {
                    return Err(Error::Incompatible(dst.clone()));
                }
                graph.edge(src.clone(), dst.clone());
            }
        }
        let order = graph.schedule().map_err(Error::Cycle)?;
        // Keep the public ordering stable. Only run independent vertices
        // together, with a commit barrier between dependency levels.
        let mut depth = BTreeMap::new();
        let mut levels: Vec<Vec<ParameterRef>> = vec![];
        for id in &order {
            let level = inputs
                .get(id)
                .into_iter()
                .flat_map(Input::sources)
                .map(|src| depth[src] + 1usize)
                .max()
                .unwrap_or(0);
            if level == levels.len() {
                levels.push(vec![]);
            }
            levels[level].push(id.clone());
            depth.insert(id, level);
        }
        self.levels = levels;
        self.dirty.extend(
            self.inputs
                .keys()
                .chain(inputs.keys())
                .filter(|id| self.inputs.get(*id) != inputs.get(*id))
                .cloned(),
        );
        self.inputs = inputs;
        self.programs = programs;
        self.graph = graph;
        self.order = order;
        Ok(())
    }
    /// Return the affected parameters in evaluation order. A direct reference
    /// reads the source's final value and overrides the target's animation.
    pub fn evaluate(&mut self) -> Vec<ParameterRef> {
        if self.dirty.is_empty() {
            return vec![];
        }
        let dirty = self.graph.affected(std::mem::take(&mut self.dirty));
        use rayon::prelude::*;
        // Reuse storage across levels, particularly for long driver chains.
        let mut jobs = Vec::new();
        let mut results = Vec::new();
        for level in &self.levels {
            let compute = |id: &ParameterRef| {
                let p = &self.parameters[id];
                let animated = p.sample.as_ref().unwrap_or(&p.base).clone();
                let mut error = None;
                let result = if let Some(program) = self.programs.get(id) {
                    match program.evaluate(self.clock, &p.base, &animated, |src| {
                        Some(&self.parameters[src].evaluated)
                    }) {
                        Ok(v) => p.descriptor.constrained(v),
                        Err(message) => {
                            error = Some(message);
                            None
                        }
                    }
                } else {
                    self.source(id).and_then(|src| {
                        p.descriptor
                            .constrained(self.parameters[src].evaluated.clone())
                    })
                };
                (animated, result, error)
            };
            jobs.extend(level.iter().filter(|id| dirty.contains(*id)));
            if jobs.len() >= 64 {
                jobs.par_iter()
                    .map(|id| compute(id))
                    .collect_into_vec(&mut results);
            } else {
                results.extend(jobs.iter().map(|id| compute(id)));
            }
            for (id, (animated, result, error)) in jobs.drain(..).zip(results.drain(..)) {
                if let Some(message) = error {
                    self.errors.insert(id.clone(), message);
                } else {
                    self.errors.remove(id);
                }
                let p = self.parameters.get_mut(id).unwrap();
                p.evaluated = result.unwrap_or_else(|| animated.clone());
                p.animated = animated;
            }
        }
        self.order
            .iter()
            .filter(|id| dirty.contains(*id))
            .cloned()
            .collect()
    }
}
