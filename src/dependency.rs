//! Deterministic dependency scheduling. Edges point from producer to consumer.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct DependencyGraph<K> {
    outgoing: BTreeMap<K, BTreeSet<K>>,
    incoming: BTreeMap<K, usize>,
}

impl<K> Default for DependencyGraph<K> {
    fn default() -> Self {
        Self {
            outgoing: BTreeMap::new(),
            incoming: BTreeMap::new(),
        }
    }
}

impl<K: Ord + Clone> DependencyGraph<K> {
    pub fn add(&mut self, vertex: K) {
        self.incoming.entry(vertex).or_default();
    }

    /// Build in batches, then call schedule to validate even disconnected branches.
    pub fn edge(&mut self, source: K, target: K) {
        self.add(source.clone());
        if self
            .outgoing
            .entry(source)
            .or_default()
            .insert(target.clone())
        {
            *self.incoming.entry(target).or_default() += 1;
        }
    }

    /// On a cycle, return the vertices that could not be scheduled.
    pub fn schedule(&self) -> Result<Vec<K>, Vec<K>> {
        let mut pending = self.incoming.clone();
        let mut ready: BTreeSet<_> = pending
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(k, _)| k.clone())
            .collect();
        let mut order = Vec::with_capacity(pending.len());
        while let Some(key) = ready.pop_first() {
            if let Some(outputs) = self.outgoing.get(&key) {
                for dest in outputs {
                    let count = pending.get_mut(dest).unwrap();
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(dest.clone());
                    }
                }
            }
            order.push(key);
        }
        if order.len() == pending.len() {
            Ok(order)
        } else {
            Err(pending
                .into_iter()
                .filter(|(_, n)| *n > 0)
                .map(|(k, _)| k)
                .collect())
        }
    }

    pub fn affected(&self, roots: impl IntoIterator<Item = K>) -> BTreeSet<K> {
        let mut stack: Vec<_> = roots.into_iter().collect();
        let mut result = BTreeSet::new();
        while let Some(key) = stack.pop() {
            if !self.incoming.contains_key(&key) || !result.insert(key.clone()) {
                continue;
            }
            if let Some(outputs) = self.outgoing.get(&key) {
                stack.extend(outputs.iter().cloned());
            }
        }
        result
    }
}
