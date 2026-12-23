//! Resolve a batch of display names in selection order. The index lives only
//! for this operation, so undo, deletion and renaming cannot leave stale names.
use super::{Graph, Node, NodeId};
use ahash::{HashMap, HashSet};

#[derive(Default)]
struct Names<'a> {
    used: HashSet<&'a str>,
    // Consecutive suffixes already tried for each base in this batch.
    runs: HashMap<String, (u64, u64)>,
}

impl Names<'_> {
    fn unused(&mut self, requested: &str) -> String {
        let (base, suffix) = requested
            .rsplit_once('.')
            .and_then(|(base, digits)| Some((base, digits.parse::<u64>().ok()?)))
            .unwrap_or((requested, 0));
        let mut next = suffix.wrapping_add(1).max(1);
        let mut first = next;
        if let Some(&(lo, hi)) = self.runs.get(base)
            && (lo..=hi).contains(&next)
        {
            first = lo;
            next = hi.wrapping_add(1).max(1);
        }
        loop {
            let candidate = format!("{base}.{next:03}");
            if !self.used.contains(candidate.as_str()) {
                // Never skip an untested gap, including after numeric wrap.
                self.runs.insert(base.to_owned(), (first.min(next), next));
                return candidate;
            }
            next = next.wrapping_add(1).max(1);
        }
    }
}

pub(super) fn assign(existing: &[Node], incoming: &mut [Node]) {
    let mut names = Names::default();
    names.used.reserve(existing.len() + incoming.len());
    names.used.extend(existing.iter().map(|n| n.name.as_str()));
    for node in incoming {
        let requested = node.name.trim();
        if names.used.contains(requested) {
            node.name = names.unused(requested);
        } else if requested.len() != node.name.len() {
            node.name = requested.to_owned();
        }
        names.used.insert(&node.name);
    }
}

impl Graph {
    pub(super) fn unique_name(&self, requested: &str, except: Option<NodeId>) -> String {
        let existing = self
            .nodes
            .iter()
            .filter(|n| Some(n.id) != except)
            .map(|n| n.name.as_str());
        if !existing.clone().any(|name| name == requested) {
            return requested.to_owned();
        }
        let mut names = Names::default();
        names.used.extend(existing);
        names.unused(requested)
    }
}
