use super::Field;
use crate::{Graph, NodeId, graph::Node};
use serde::{Deserialize, Serialize, Serializer, ser::SerializeSeq};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uv3d::drivers::{Clock, Driver};
use uv3d::parameters::{Error, Input, ParameterRef, Registry, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Binding {
    #[serde(flatten)]
    pub input: Input,
    pub base: Value,
}

// Node settings are the materialized values read by geometry and rendering.
// Only authored settings, tracks and references belong in a project.
pub(crate) fn serialize_nodes<S: Serializer>(nodes: &[Node], s: S) -> Result<S::Ok, S::Error> {
    let mut seq = s.serialize_seq(Some(nodes.len()))?;
    for n in nodes {
        if n.tracks.is_empty() && n.mix.is_none() && n.bindings.is_empty() {
            seq.serialize_element(n)?;
        } else {
            let mut authored = n.clone();
            authored.apply_tracks(None);
            authored.restore_bindings();
            seq.serialize_element(&authored)?;
        }
    }
    seq.end()
}

impl Node {
    pub(super) fn base_parameter(&self, field: &Field) -> Value {
        self.bindings
            .get(&field.spec.key)
            .map(|b| b.base.clone())
            .or_else(|| self.track_value(&field.spec, None))
            .unwrap_or_else(|| field.value.clone())
    }

    pub(crate) fn restore_bindings(&mut self) {
        if !self.bindings.is_empty() {
            self.apply_parameters(
                &self
                    .bindings
                    .iter()
                    .map(|(key, b)| (key.clone(), b.base.clone()))
                    .collect(),
            );
        }
    }

    pub(crate) fn remap_bindings(&mut self, remap: &HashMap<NodeId, NodeId>) {
        fn weight(key: &mut String, remap: &HashMap<NodeId, NodeId>) {
            if let Some(id) = key
                .strip_prefix("weight_")
                .and_then(|v| v.parse::<NodeId>().ok())
                && let Some(new) = remap.get(&id)
            {
                *key = format!("weight_{new}");
            }
        }
        self.bindings = std::mem::take(&mut self.bindings)
            .into_iter()
            .map(|(mut key, mut binding)| {
                weight(&mut key, remap);
                let remap_source = |source: &mut ParameterRef| {
                    if let Some(&id) = remap.get(&source.node) {
                        source.node = id;
                        weight(&mut source.key, remap);
                    }
                };
                match &mut binding.input {
                    Input::Source(source) => remap_source(source),
                    Input::Driver(d) => {
                        for v in &mut d.variables {
                            remap_source(&mut v.source);
                        }
                    }
                }
                (key, binding)
            })
            .collect();
    }
}

impl Graph {
    pub(crate) fn parameter_field(&self, id: &ParameterRef) -> Result<Field, Error> {
        self.get(id.node)
            .and_then(|node| {
                node.parameter_fields()
                    .into_iter()
                    .find(|f| f.spec.key == id.key)
            })
            .ok_or_else(|| Error::Unknown(id.clone()))
    }

    pub(crate) fn set_parameter(&mut self, id: &ParameterRef, value: Value) -> Result<(), Error> {
        let field = self.parameter_field(id)?;
        if !field.spec.accepts(&value) {
            return Err(Error::Invalid(id.clone()));
        }
        let node = self.get_mut(id.node).unwrap();
        let keyed = node.set_track_base(&id.key, &value);
        if let Some(binding) = node.bindings.get_mut(&id.key) {
            binding.base = value;
        } else if !keyed {
            node.apply_parameters(&BTreeMap::from([(id.key.clone(), value)]));
        }
        if node.is_merge() {
            self.refresh_merge(id.node);
            return Ok(());
        }
        if keyed && node.mix.is_some() {
            self.seek(self.timeline.frame);
            return Ok(());
        }
        if id.key == "chain_length"
            && let Value::Integer(previous) = field.value
            && node.ik()
            && !self.check_ik_length(id.node, previous as u32)
        {
            return Err(Error::Invalid(id.clone()));
        }
        self.refresh_parameters();
        Ok(())
    }

    pub(crate) fn bind_parameter(
        &mut self,
        target: &ParameterRef,
        source: Option<ParameterRef>,
    ) -> Result<(), Error> {
        self.set_input(target, source.map(Input::Source))
    }

    pub(crate) fn set_driver(
        &mut self,
        target: &ParameterRef,
        driver: Option<Driver>,
    ) -> Result<(), Error> {
        self.set_input(target, driver.map(Input::Driver))
    }

    pub(crate) fn input(&self, id: &ParameterRef) -> Option<&Input> {
        self.get(id.node)?.bindings.get(&id.key).map(|b| &b.input)
    }

    fn set_input(&mut self, target: &ParameterRef, input: Option<Input>) -> Result<(), Error> {
        let field = self.parameter_field(target)?;
        let frame = self.timeline.frame;
        let node = self.get_mut(target.node).unwrap();
        if let Some(input) = input {
            let base = node.base_parameter(&field);
            let previous = node
                .bindings
                .insert(target.key.clone(), Binding { input, base });
            let result = if target.key == "chain_length" && node.ik() && !self.valid_ik_links() {
                Err(Error::Invalid(target.clone()))
            } else {
                self.update_parameters()
            };
            if let Err(e) = result {
                let bindings = &mut self.get_mut(target.node).unwrap().bindings;
                if let Some(old) = previous {
                    bindings.insert(target.key.clone(), old);
                } else {
                    bindings.remove(&target.key);
                }
                // Restore diagnostics and the cached plan for the original
                // scene immediately, including when playback is stopped.
                self.refresh_parameters();
                return Err(e);
            }
        } else if let Some(old) = node.bindings.remove(&target.key) {
            let value = node
                .track_value(&field.spec, Some(frame))
                .unwrap_or(old.base);
            node.apply_parameters(&BTreeMap::from([(target.key.clone(), value)]));
            self.refresh_parameters();
        }
        Ok(())
    }

    // Only linked endpoints need a runtime slot. Reuse the compiled plan across
    // scrubs and live edits, including edits from gizmos and older property widgets.
    fn parameter_plan(
        &self,
        registry: &mut Registry,
    ) -> Result<BTreeMap<ParameterRef, Value>, Error> {
        let mut inputs = BTreeMap::new();
        for n in self.nodes.iter().filter(|n| !n.bindings.is_empty()) {
            for (key, b) in &n.bindings {
                let target = ParameterRef::new(n.id, key);
                inputs.insert(target, b.input.clone());
            }
        }
        self.populate_registry(registry, inputs)
    }

    // A draft is evaluated in isolation. Follow just its upstream references
    // so graph previews never change the scene, its clock or the undo stack.
    pub(crate) fn driver_preview(
        &self,
        target: &ParameterRef,
        draft: &Driver,
    ) -> Result<Registry, Error> {
        let mut registry = Registry::default();
        let mut inputs = BTreeMap::from([(target.clone(), Input::Driver(draft.clone()))]);
        let mut pending: Vec<_> = draft.variables.iter().map(|v| v.source.clone()).collect();
        while let Some(id) = pending.pop() {
            if !inputs.contains_key(&id)
                && let Some(input) = self.input(&id)
            {
                pending.extend(input.sources().cloned());
                inputs.insert(id, input.clone());
            }
        }
        self.populate_registry(&mut registry, inputs)?;
        registry.evaluate();
        Ok(registry)
    }

    fn populate_registry(
        &self,
        registry: &mut Registry,
        inputs: BTreeMap<ParameterRef, Input>,
    ) -> Result<BTreeMap<ParameterRef, Value>, Error> {
        let mut endpoints = BTreeSet::new();
        let mut displayed = BTreeMap::new();
        for (target, input) in &inputs {
            endpoints.insert(target.clone());
            endpoints.extend(input.sources().cloned());
        }
        let reuse = registry.inputs() == &inputs && registry.iter().count() == endpoints.len();
        if !reuse {
            *registry = Registry::default();
        }
        let involved: BTreeSet<_> = endpoints.iter().map(|id| id.node).collect();
        for node in self.nodes.iter().filter(|n| involved.contains(&n.id)) {
            for f in node.parameter_fields() {
                let id = ParameterRef::new(node.id, &f.spec.key);
                if !endpoints.remove(&id) {
                    continue;
                }
                if node.bindings.contains_key(&f.spec.key) {
                    displayed.insert(id.clone(), f.value.clone());
                }
                let base = node.base_parameter(&f);
                if reuse {
                    registry.set_base(&id, base)?;
                } else {
                    registry.register(node.id, f.spec.clone(), base)?;
                }
                if f.spec.animatable {
                    let sample = if node.bindings.contains_key(&f.spec.key) {
                        node.track_value(&f.spec, Some(self.timeline.frame))
                    } else {
                        node.track_value(&f.spec, None).map(|_| f.value)
                    };
                    registry.set_sample(&id, sample)?;
                }
            }
        }
        if let Some(id) = endpoints.pop_first() {
            return Err(Error::Unknown(id));
        }
        if !reuse {
            registry.set_inputs(inputs)?;
        }
        registry.set_clock(Clock {
            frame: self.timeline.frame,
            fps: self.timeline.fps,
        });
        Ok(displayed)
    }

    pub(crate) fn validate_parameter_links(&self) -> Result<(), &'static str> {
        self.parameter_plan(&mut Registry::default())
            .map(|_| ())
            .map_err(|e| match e {
                Error::Cycle(_) => "Parameter links contain a cycle.",
                Error::Unknown(_) => "Unknown parameter reference.",
                _ => "Invalid parameter link.",
            })
    }

    fn update_parameters(&mut self) -> Result<(), Error> {
        let mut registry = std::mem::take(&mut self.parameter_cache);
        let displayed = self.parameter_plan(&mut registry)?;
        registry.evaluate();
        // A scrub may have written a track sample onto a linked destination
        // even when its source did not change. Only write actual differences.
        let mut writes = BTreeMap::<NodeId, BTreeMap<String, Value>>::new();
        for (id, current) in displayed {
            let value = &registry.get(&id).unwrap().evaluated;
            if value != &current {
                writes
                    .entry(id.node)
                    .or_default()
                    .insert(id.key, value.clone());
            }
        }
        for node in &mut self.nodes {
            if let Some(values) = writes.get(&node.id) {
                node.apply_parameters(values);
            }
        }
        self.parameter_cache = registry;
        Ok(())
    }

    pub(crate) fn refresh_parameters(&mut self) {
        if self.nodes.iter().all(|n| n.bindings.is_empty()) {
            if self.parameter_cache.iter().next().is_some() {
                self.parameter_cache = Registry::default();
            }
            return;
        }
        if self.update_parameters().is_err() {
            self.prune_parameter_links();
        }
    }

    pub(crate) fn prune_parameter_links(&mut self) {
        if self.nodes.iter().all(|n| n.bindings.is_empty()) {
            return;
        }
        let mut missing = Vec::new();
        for n in &self.nodes {
            for (key, b) in &n.bindings {
                let target = ParameterRef::new(n.id, key);
                if self.parameter_field(&target).is_err()
                    || b.input
                        .sources()
                        .any(|id| self.parameter_field(id).is_err())
                {
                    missing.push(target);
                }
            }
        }
        if missing.is_empty() {
            return;
        }
        let frame = self.timeline.frame;
        for id in missing {
            let field = self.parameter_field(&id).ok();
            let node = self.get_mut(id.node).unwrap();
            let old = node.bindings.remove(&id.key).unwrap();
            if let Some(f) = field {
                let value = node.track_value(&f.spec, Some(frame)).unwrap_or(old.base);
                node.apply_parameters(&BTreeMap::from([(id.key, value)]));
            }
        }
        let _ = self.update_parameters();
    }
}
