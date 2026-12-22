//! Wrap evaluated Source positions onto Target in world space. Keep the
//! target index and the projection hits independent of snap and weight edits.
mod project;
use super::{
    deform::{self, Changes, ResultOf},
    spatial::{self, Tree},
    *,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrapMethod {
    #[default]
    NearestSurfacePoint,
    Project,
    NearestVertex,
    TargetNormalProject,
}

impl WrapMethod {
    pub const ALL: [Self; 4] = [
        Self::NearestSurfacePoint,
        Self::Project,
        Self::NearestVertex,
        Self::TargetNormalProject,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::NearestSurfacePoint => "Nearest Surface Point",
            Self::Project => "Project",
            Self::NearestVertex => "Nearest Vertex",
            Self::TargetNormalProject => "Target Normal Project",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrapSnap {
    #[default]
    OnSurface,
    Inside,
    Outside,
    OutsideSurface,
    AboveSurface,
}

impl WrapSnap {
    pub const ALL: [Self; 5] = [
        Self::OnSurface,
        Self::Inside,
        Self::Outside,
        Self::OutsideSurface,
        Self::AboveSurface,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::OnSurface => "On Surface",
            Self::Inside => "Inside",
            Self::Outside => "Outside",
            Self::OutsideSurface => "Outside Surface",
            Self::AboveSurface => "Above Surface",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectAxis {
    #[default]
    Normal,
    X,
    Y,
    Z,
    Xy,
    Xz,
    Yz,
    Xyz,
}

impl ProjectAxis {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::X,
        Self::Y,
        Self::Z,
        Self::Xy,
        Self::Xz,
        Self::Yz,
        Self::Xyz,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Xy => "X + Y",
            Self::Xz => "X + Z",
            Self::Yz => "Y + Z",
            Self::Xyz => "X + Y + Z",
        }
    }
    fn vector(self) -> Vec3 {
        match self {
            Self::Normal => Vec3::ZERO,
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
            Self::Xy => Vec3::X + Vec3::Y,
            Self::Xz => Vec3::X + Vec3::Z,
            Self::Yz => Vec3::Y + Vec3::Z,
            Self::Xyz => Vec3::ONE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectDirection {
    #[default]
    Both,
    Positive,
    Negative,
}

impl ProjectDirection {
    pub const ALL: [Self; 3] = [Self::Both, Self::Positive, Self::Negative];
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "Both",
            Self::Positive => "Positive",
            Self::Negative => "Negative",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shrinkwrap {
    pub method: WrapMethod,
    pub snap: WrapSnap,
    pub offset: f32,
    pub axis: ProjectAxis,
    pub direction: ProjectDirection,
    pub limit: f32,
}

impl Shrinkwrap {
    pub fn valid(self) -> bool {
        self.offset.is_finite() && self.limit.is_finite() && self.limit >= 0.
    }
}

#[derive(Debug, Clone, Copy)]
struct Contact {
    point: Vec3,
    face: Vec3,
    smooth: Vec3,
}

impl Contact {
    fn snap(self, p: Vec3, settings: Shrinkwrap) -> Option<Vec3> {
        let delta = p - self.point;
        let distance = delta.length();
        let line = delta.try_normalize().unwrap_or(self.face);
        let mode = if settings.method == WrapMethod::NearestVertex {
            WrapSnap::OnSurface
        } else {
            settings.snap
        };
        let outside = delta.dot(self.face) >= 0.;
        let outward = if outside { line } else { -line };
        let signed = if outside { distance } else { -distance };
        let amount = settings.offset;
        let direction = match mode {
            WrapSnap::OnSurface => line,
            WrapSnap::AboveSurface => self.smooth,
            WrapSnap::OutsideSurface => outward,
            WrapSnap::Inside if signed <= -amount => return None,
            WrapSnap::Inside => -outward,
            WrapSnap::Outside if signed >= amount => return None,
            WrapSnap::Outside => outward,
        };
        Some(self.point + direction * amount)
    }
}

// Accumulate polygon area normals once per corner, avoiding a diagonal bias
// on quads. A mirrored part still uses the original outward side.
fn normals(mesh: &Mesh, positions: &[Vec3], parts: &[Part]) -> Vec<Vec3> {
    let mut result = vec![Vec3::ZERO; positions.len()];
    let signs: Vec<_> = parts
        .iter()
        .map(|p| p.model.determinant().signum())
        .collect();
    for face in faces(mesh) {
        let origin = positions[face[0] as usize];
        let normal = face[1..]
            .windows(2)
            .map(|w| (positions[w[0] as usize] - origin).cross(positions[w[1] as usize] - origin))
            .sum::<Vec3>()
            * signs[mesh.vertices[face[0] as usize].part as usize];
        for &i in face {
            result[i as usize] += normal;
        }
    }
    for n in &mut result {
        *n = n.normalize_or_zero();
    }
    result
}

#[derive(Debug)]
struct Triangle {
    ids: [u32; 3],
    normal: Vec3,
    boundary: [bool; 3],
}

#[derive(Debug)]
struct Target {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    triangles: Vec<Triangle>,
    tree: Tree,
    boundaries_ready: bool,
}

impl Target {
    fn new(parts: &[Part], vertices: bool) -> ResultOf<Self> {
        if parts.is_empty() {
            return Err("Connect a mesh to Target.");
        }
        let mesh = deform::evaluated(parts);
        let positions = deform::world(&mesh, parts)?;
        if positions.is_empty() {
            return Err("Target has no vertices.");
        }
        let normals = normals(&mesh, &positions, parts);
        let mut triangles = Vec::new();
        let tree = if vertices {
            Tree::new(positions.len(), |i| [positions[i]])
        } else {
            for &ids in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = ids.map(|i| positions[i as usize]);
                let Some(normal) = (b - a).cross(c - a).try_normalize() else {
                    continue;
                };
                let part = mesh.vertices[ids[0] as usize].part as usize;
                let normal = normal * parts[part].model.determinant().signum();
                triangles.push(Triangle {
                    ids,
                    normal,
                    boundary: [false; 3],
                });
            }
            if triangles.is_empty() {
                return Err("Target needs at least one non-degenerate face.");
            }
            Tree::new(triangles.len(), |i| {
                triangles[i].ids.map(|v| positions[v as usize])
            })
        };
        Ok(Self {
            positions,
            normals,
            triangles,
            tree,
            boundaries_ready: false,
        })
    }

    fn find_boundaries(&mut self) {
        if self.boundaries_ready {
            return;
        }
        let mut edges = ahash::HashMap::<[u32; 2], usize>::default();
        for tri in &self.triangles {
            for i in 0..3 {
                *edges
                    .entry(pair(tri.ids[i], tri.ids[(i + 1) % 3]))
                    .or_default() += 1;
            }
        }
        for tri in &mut self.triangles {
            tri.boundary =
                std::array::from_fn(|i| edges[&pair(tri.ids[i], tri.ids[(i + 1) % 3])] == 1);
        }
        self.boundaries_ready = true;
    }

    fn points(&self, index: usize) -> [Vec3; 3] {
        self.triangles[index]
            .ids
            .map(|i| self.positions[i as usize])
    }

    fn contact(&self, p: Vec3, axis: Vec3, s: Shrinkwrap) -> Option<Contact> {
        let (i, uv) = match s.method {
            WrapMethod::NearestVertex => {
                let (i, ()) = self
                    .tree
                    .nearest(p, |i| Some((p.distance_squared(self.positions[i]), ())))?;
                return Some(Contact {
                    point: self.positions[i],
                    face: self.normals[i],
                    smooth: self.normals[i],
                });
            }
            WrapMethod::NearestSurfacePoint => self.tree.nearest(p, |i| {
                let h = spatial::closest(self.points(i), p);
                Some((h.distance_sq, h.bary))
            }),
            WrapMethod::Project => self.project(p, axis, s.direction),
            WrapMethod::TargetNormalProject => self.tree.nearest(p, |i| self.normal_project(i, p)),
        }?;
        let tri = &self.triangles[i];
        let smooth = spatial::anchor(tri.ids.map(|v| self.normals[v as usize]), uv)
            .try_normalize()
            .unwrap_or(tri.normal);
        Some(Contact {
            point: spatial::anchor(self.points(i), uv),
            face: tri.normal,
            smooth,
        })
    }
}

#[derive(Debug)]
struct Mapping {
    points: Vec<Vec3>,
    contacts: Vec<Option<Contact>>,
}

impl Mapping {
    fn new(source: &[Part], target: &Target, s: Shrinkwrap) -> ResultOf<Self> {
        if source.is_empty() {
            return Err("Connect the mesh to wrap to Source.");
        }
        let mesh = deform::evaluated(source);
        let points = deform::world(&mesh, source)?;
        let normal = if s.method == WrapMethod::Project && s.axis == ProjectAxis::Normal {
            normals(&mesh, &points, source)
        } else {
            Vec::new()
        };
        let axes: Vec<_> = source
            .iter()
            .map(|part| {
                part.model
                    .transform_vector3(s.axis.vector())
                    .normalize_or_zero()
            })
            .collect();
        let contacts = points
            .iter()
            .enumerate()
            .map(|(i, &point)| {
                let axis = normal
                    .get(i)
                    .copied()
                    .unwrap_or_else(|| axes[mesh.vertices[i].part as usize]);
                target.contact(point, axis, s)
            })
            .collect();
        Ok(Self { points, contacts })
    }

    fn evaluate(
        &self,
        source: &[Part],
        s: Shrinkwrap,
        mask: Option<&Attribute>,
    ) -> ResultOf<Changes> {
        if let Some(mask) = mask
            && !mask.parts.is_empty()
            && !source.iter().any(|p| mask.parts.contains_key(&p.key))
        {
            return Err("The Vertex Attribute no longer matches Source.");
        }
        deform::apply(source, mask, |index, weight| {
            let p = self.points[index];
            let Some(hit) = self.contacts[index] else {
                return Ok(None);
            };
            if s.method == WrapMethod::Project
                && s.limit > 0.
                && p.distance_squared(hit.point) > s.limit * s.limit
            {
                return Ok(None);
            }
            Ok(hit.snap(p, s).map(|q| p.lerp(q, weight)))
        })
    }
}

#[derive(Debug)]
pub(super) struct Cache {
    source: Vec<Part>,
    target: Vec<Part>,
    index: ResultOf<Target>,
    mapping: ResultOf<Mapping>,
    settings: Shrinkwrap,
    mask: Option<Attribute>,
    pub(super) output: ResultOf<Changes>,
}

impl ModelCache {
    pub(crate) fn shrinkwrap(
        &self,
        id: NodeId,
        source: &mut [Part],
        target: &[Part],
        settings: Shrinkwrap,
        mask: Option<&Attribute>,
    ) {
        let mut caches = self.wraps.borrow_mut();
        let vertices = settings.method == WrapMethod::NearestVertex;
        let rebuild = caches.get(&id).is_none_or(|c| {
            (c.settings.method == WrapMethod::NearestVertex) != vertices
                || !same_geometry(&c.target, target)
        });
        if rebuild {
            caches.insert(
                id,
                Cache {
                    target: target.to_vec(),
                    source: Vec::new(),
                    index: Target::new(target, vertices),
                    mapping: Err("Connect the mesh to wrap to Source."),
                    settings,
                    mask: None,
                    output: Ok(Vec::new()),
                },
            );
        }
        let cache = caches.get_mut(&id).unwrap();
        let reproject = rebuild
            || !same_geometry(&cache.source, source)
            || cache.settings.method != settings.method
            || cache.settings.axis != settings.axis
            || cache.settings.direction != settings.direction;
        if reproject {
            cache.source = source.to_vec();
            if settings.method == WrapMethod::TargetNormalProject
                && let Ok(index) = &mut cache.index
            {
                index.find_boundaries();
            }
            cache.mapping = cache
                .index
                .as_ref()
                .map_err(|&e| e)
                .and_then(|index| Mapping::new(source, index, settings));
        }
        if reproject || cache.settings != settings || cache.mask.as_ref() != mask {
            cache.settings = settings;
            cache.mask = mask.cloned();
            cache.output = cache
                .mapping
                .as_ref()
                .map_err(|&e| e)
                .and_then(|mapping| mapping.evaluate(source, settings, mask));
        }
        if let Ok(changes) = &cache.output {
            for (i, change) in changes {
                source[*i].deformations.push(change.clone());
            }
        }
    }

    pub(crate) fn shrinkwrap_count(&self, id: NodeId) -> usize {
        self.wraps
            .borrow()
            .get(&id)
            .and_then(|c| c.output.as_ref().ok())
            .map_or(0, |changes| {
                changes.iter().map(|(_, op)| op.vertices.len()).sum()
            })
    }
}
