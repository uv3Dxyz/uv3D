use super::*;
use crate::geometry::splines::ControlEdit;

// Unlike MeshKey, a branch survives a change to the control polygon. The
// slot path distinguishes multiple instances of the same upstream spline.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SplineRef {
    pub source: NodeId,
    pub slots: Vec<usize>,
}

impl From<&MeshKey> for SplineRef {
    fn from(key: &MeshKey) -> Self {
        Self {
            source: key.source,
            slots: key.slots.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum BranchPosition {
    Point(u32),
    Percent(f32),
}

impl BranchPosition {
    // Interpolate on the drawn segments, including the closing edge. Anchor
    // points on approximating splines use their Greville parameters.
    pub fn sample_index(self, s: &Spline) -> f64 {
        let n = s.points.len();
        let segments = s.mesh_vertex_count() - usize::from(!s.cyclic);
        match self {
            Self::Percent(percent) if !s.breaks.is_empty() => {
                let t = f64::from(percent) * f64::from(s.period()) / 100.;
                s.sample_span(t) * f64::from(s.resolution)
            }
            Self::Percent(percent) => f64::from(percent) * segments as f64 / 100.,
            Self::Point(i) => {
                let i = (i as usize).min(n - 1);
                let span = match s.kind {
                    SplineType::Polyline => return i as f64,
                    SplineType::Bezier => i as f64,
                    _ => s.sample_span(s.control_parameter(i)),
                };
                span * f64::from(s.resolution)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplineBranch {
    pub parent: SplineRef,
    pub child: SplineRef,
    pub end: bool,
    pub position: BranchPosition,
}

impl SplineBranch {
    pub(super) fn edit_controls(
        &mut self,
        source: NodeId,
        slot: Option<usize>,
        edit: ControlEdit,
    ) -> bool {
        let matches =
            |s: &SplineRef| s.source == source && slot.is_none_or(|i| s.slots.last() == Some(&i));
        if matches!(edit, ControlEdit::RemoveSpline) {
            return !matches(&self.parent) && !matches(&self.child);
        }
        if matches(&self.parent)
            && let BranchPosition::Point(point) = &mut self.position
        {
            let Some(new) = edit.remap(*point) else {
                return false;
            };
            *point = new;
        }
        true
    }
}

impl Graph {
    // Trace only group slots, skipping transforms and materials. A partial
    // duplicate can still reach the original source through an uncopied node.
    fn reaches_spline(&self, mut id: NodeId, spline: &SplineRef) -> bool {
        let mut slots = spline.slots.iter();
        while let Some(node) = self.get(id) {
            if id == spline.source {
                return match &node.kind {
                    Kind::Curve(c) => {
                        matches!(slots.as_slice(), [slot] if c.splines.iter().any(|(i, _)| i == slot))
                    }
                    Kind::MeshToCurve => slots.len() == 2,
                    Kind::Spline(_) | Kind::CurvePrimitive(_) => slots.len() == 0,
                    _ => false,
                };
            }
            let next = match node.kind {
                Kind::Curve(_) | Kind::JoinCurve => slots
                    .next()
                    .and_then(|&i| node.inputs.get(i))
                    .copied()
                    .flatten(),
                Kind::Material(_) | Kind::Transform(_) => node.primary_input(),
                _ => None,
            };
            let Some(next) = next else { break };
            id = next;
        }
        false
    }

    pub(super) fn prune_branches(&mut self) {
        for i in 0..self.nodes.len() {
            if self.nodes[i].branches.is_empty() {
                continue;
            }
            let id = self.nodes[i].id;
            let mut branches = std::mem::take(&mut self.nodes[i].branches);
            branches.retain(|b| {
                self.reaches_spline(id, &b.child) && self.reaches_spline(id, &b.parent)
            });
            self.nodes[i].branches = branches;
        }
    }

    pub(super) fn remap_branches(&mut self, id: NodeId, remap: &HashMap<NodeId, NodeId>) {
        let mut branches = std::mem::take(&mut self.get_mut(id).unwrap().branches);
        for branch in &mut branches {
            for spline in [&mut branch.parent, &mut branch.child] {
                if let Some(&copy) = remap.get(&spline.source)
                    && !self.reaches_spline(id, spline)
                {
                    spline.source = copy;
                }
            }
        }
        self.get_mut(id).unwrap().branches = branches;
    }
}

// Relative indices stay valid when a group is prefixed by a join, moved
// into a conversion input or appended to a scene with other visible roots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BranchLink {
    offset: isize,
    pub end: bool,
    pub sample: f64,
}

impl BranchLink {
    pub fn parent(self, child: usize) -> usize {
        child.checked_add_signed(self.offset).unwrap()
    }
}

impl Node {
    // The menu must also respect temporarily inactive links, e.g. when a
    // child has been closed. Reopening it must never introduce a cycle.
    pub fn branch_candidates(&self, scene: &Scene, parent: usize) -> Vec<usize> {
        let parents: HashMap<_, _> = self
            .branches
            .iter()
            .map(|b| (&b.child, &b.parent))
            .collect();
        let key = SplineRef::from(&scene.parts[parent].key);
        let mut ancestors = HashSet::new();
        let mut current = &key;
        while ancestors.insert(current) {
            let Some(next) = parents.get(current) else {
                break;
            };
            current = next;
        }
        scene
            .parts
            .iter()
            .enumerate()
            .filter_map(|(i, part)| {
                let child = SplineRef::from(&part.key);
                (!parents.contains_key(&child)
                    && !ancestors.contains(&child)
                    && Scene::can_branch(&scene.parts, parent, i))
                .then_some(i)
            })
            .collect()
    }

    pub(super) fn valid_branches(&self, graph: &Graph) -> bool {
        if self.branches.is_empty() {
            return true;
        }
        if !matches!(self.kind, Kind::Curve(_) | Kind::JoinCurve) {
            return false;
        }
        let mut parents = HashMap::new();
        for b in &self.branches {
            if !graph.reaches_spline(self.id, &b.parent)
                || !graph.reaches_spline(self.id, &b.child)
                || matches!(b.position, BranchPosition::Percent(t) if !(0.0..=100.).contains(&t))
                || matches!(b.position, BranchPosition::Point(u32::MAX))
                || parents.insert(&b.child, &b.parent).is_some()
            {
                return false;
            }
        }
        // Consume each path once, even for long chains of branches.
        let mut visited = HashMap::new();
        for (i, b) in self.branches.iter().enumerate() {
            let mut current = &b.child;
            while let Some(&parent) = parents.get(current) {
                if let Some(&previous) = visited.get(current) {
                    if previous == i {
                        return false;
                    }
                    break;
                }
                visited.insert(current, i);
                current = parent;
            }
        }
        true
    }

    pub(super) fn attach_branches(&self, parts: &mut [Part], depth: usize) {
        let indices: HashMap<_, _> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| ((p.key.source, &p.key.slots[depth..]), i))
            .collect();
        let find = |s: &SplineRef| indices.get(&(s.source, s.slots.as_slice())).copied();
        let links: Vec<_> = self
            .branches
            .iter()
            .filter_map(|b| Some((find(&b.parent)?, find(&b.child)?, b)))
            .collect();
        for (parent, child, b) in links {
            if !Scene::can_branch(parts, parent, child) {
                continue;
            }
            let spline = parts[parent].spline.as_ref().unwrap();
            parts[child].branch = Some(BranchLink {
                offset: parent as isize - child as isize,
                end: b.end,
                sample: b.position.sample_index(spline),
            });
        }
    }
}

impl Part {
    pub fn spline_controls(&self) -> Option<Vec<Vec3>> {
        let spline = self.spline.as_ref()?;
        let mut controls: Vec<_> = spline.points.iter().map(|p| p.position).collect();
        for d in &self.deformations {
            d.apply(&mut controls, |v| v);
        }
        Some(controls.into_iter().map(Vec3::from).collect())
    }

    pub fn spline_path(&self) -> Option<Vec<Vec3>> {
        let mut points = self.spline.as_ref()?.sample(&self.spline_controls()?);
        for point in &mut points {
            *point = self.model.transform_point3(*point);
        }
        Some(points)
    }
}

impl Scene {
    pub fn can_branch(parts: &[Part], mut parent: usize, child: usize) -> bool {
        if parts[child].branch.is_some() || !parts[child].spline.as_ref().is_some_and(|s| !s.cyclic)
        {
            return false;
        }
        // Upstream groups may already have attached one of these splines.
        while parent != child {
            let Some(link) = parts[parent].branch else {
                return parts[parent].spline.is_some();
            };
            parent = link.parent(parent);
        }
        false
    }

    pub(crate) fn branch_children(parts: &[Part]) -> Vec<Vec<usize>> {
        let mut children = vec![vec![]; parts.len()];
        for (i, part) in parts.iter().enumerate() {
            if let Some(link) = part.branch {
                children[link.parent(i)].push(i);
            }
        }
        children
    }

    pub(crate) fn resolve_branches(parts: &mut [Part]) {
        if !parts.iter().any(|p| p.branch.is_some()) {
            return;
        }
        let children = Self::branch_children(parts);
        let mut pending: Vec<_> = (0..parts.len())
            .filter(|&i| parts[i].branch.is_none() && !children[i].is_empty())
            .collect();
        while let Some(parent) = pending.pop() {
            let spline = parts[parent].spline.as_ref().unwrap().clone();
            let controls = (!parts[parent].deformations.is_empty())
                .then(|| parts[parent].spline_controls().unwrap());
            let model = parts[parent].model;
            let sample = spline.path_sampler(controls.as_deref());
            let world = |i| model.transform_point3(sample(i));
            for &i in &children[parent] {
                let part = &mut parts[i];
                let branch = part.branch.unwrap();
                let at = branch.sample;
                let first = at.floor() as usize;
                let mut target = world(first);
                if at.fract() != 0. {
                    target = target.lerp(world(first + 1), at.fract() as f32);
                }
                let local = part.model.inverse().transform_point3(target);
                let endpoint = if branch.end {
                    part.shape.counts().0 - 1
                } else {
                    0
                };
                part.deformations
                    .push(Deformation::replace([endpoint], vec![local.into()]));
                if !children[i].is_empty() {
                    pending.push(i);
                }
            }
        }
    }
}
