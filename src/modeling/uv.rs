//! Texture vertices have their own indices. Never split the position mesh
//! at a UV seam or bake object transforms into the exported geometry.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Projection {
    #[default]
    Auto,
    Box,
    XY,
    XZ,
    YZ,
    Faces,
}

impl Projection {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Box,
        Self::XY,
        Self::XZ,
        Self::YZ,
        Self::Faces,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Box => "Box",
            Self::XY => "XY",
            Self::XZ => "XZ",
            Self::YZ => "YZ",
            Self::Faces => "Faces",
        }
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Uv {
    pub projection: Projection,
    pub edits: Option<Arc<Atlas>>,
}

impl PartialEq for Uv {
    fn eq(&self, other: &Self) -> bool {
        self.projection == other.projection
            && match (&self.edits, &other.edits) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (None, None) => true,
                _ => false,
            }
    }
}

impl Uv {
    pub fn valid(&self) -> bool {
        self.edits.as_ref().is_none_or(|a| {
            a.points.iter().flatten().all(|v| v.is_finite())
                && a.faces
                    .iter()
                    .all(|f| f.len() >= 3 && f.iter().all(|&i| (i as usize) < a.points.len()))
        })
    }
}

// One flat index space for the canvas, with independent per-part ranges
// for OBJ output. The signature guards edits against upstream reindexing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Atlas {
    pub points: Vec<[f32; 2]>,
    pub faces: Vec<Polygon<u32>>,
    ends: Vec<(usize, usize)>,
    signature: u64,
}

impl Atlas {
    fn record(&mut self, value: u32) {
        self.signature = (self.signature ^ u64::from(value)).wrapping_mul(1099511628211);
    }

    fn compatible(&self, base: &Self) -> bool {
        if self.signature != base.signature
            || self.ends.len() != base.ends.len()
            || self.faces.len() != base.faces.len()
            || self.ends.last() != Some(&(self.points.len(), self.faces.len()))
        {
            return false;
        }
        let (mut vertex, mut face) = (0, 0);
        for (&(end, last), &(_, n)) in self.ends.iter().zip(&base.ends) {
            if n != last || end < vertex || end > self.points.len() {
                return false;
            }
            for k in face..last {
                if self.faces[k].len() != base.faces[k].len()
                    || self.faces[k]
                        .iter()
                        .any(|&v| !(vertex..end).contains(&(v as usize)))
                {
                    return false;
                }
            }
            (vertex, face) = (end, last);
        }
        true
    }

    pub fn islands(&self) -> Vec<usize> {
        let mut group = Groups((0..self.points.len()).collect());
        for ring in &self.faces {
            for &v in &ring[1..] {
                group.join(ring[0] as usize, v as usize);
            }
        }
        (0..self.points.len()).map(|i| group.root(i)).collect()
    }

    // Duplicate only UVs on the boundary of the chosen faces.
    pub fn detach(&mut self, chosen: &[bool]) {
        let mut used = vec![false; self.points.len()];
        for (f, &selected) in self.faces.iter().zip(chosen) {
            if !selected {
                for &v in f {
                    used[v as usize] = true;
                }
            }
        }
        let mut copies = vec![None; self.points.len()];
        let mut points = Vec::new();
        let (mut start, mut first) = (0, 0);
        for (end, last) in &mut self.ends {
            let shift = (points.len() - start) as u32;
            points.extend_from_slice(&self.points[start..*end]);
            for (f, &selected) in self.faces[first..*last]
                .iter_mut()
                .zip(&chosen[first..*last])
            {
                for v in f {
                    let i = *v as usize;
                    if selected && used[i] {
                        *v = *copies[i].get_or_insert_with(|| {
                            points.push(self.points[i]);
                            points.len() as u32 - 1
                        });
                    } else {
                        *v += shift;
                    }
                }
            }
            (start, first) = (*end, *last);
            *end = points.len();
        }
        self.points = points;
    }

    // Merge selected texture vertices only when they refer to the same
    // position. Coincident shells and unrelated stacked islands stay apart.
    pub fn weld(&mut self, mesh: &Mesh, selected: &[bool]) {
        let mut group = Groups((0..self.points.len()).collect());
        let mut first = vec![None; mesh.vertices.len()];
        for (ring, uv) in mesh.faces.iter().zip(&self.faces) {
            for (&vertex, &index) in ring.iter().zip(uv) {
                let i = index as usize;
                if selected[i] {
                    group.join(i, *first[vertex as usize].get_or_insert(i));
                }
            }
        }
        let mut remap = Vec::with_capacity(self.points.len());
        let mut sums = Vec::<(glam::DVec2, u32)>::new();
        let mut start = 0;
        for (end, _) in &mut self.ends {
            for (i, &point) in self.points.iter().enumerate().take(*end).skip(start) {
                let root = group.root(i);
                let new = if root == i {
                    sums.push((glam::DVec2::ZERO, 0));
                    sums.len() - 1
                } else {
                    remap[root]
                };
                sums[new].0 += Vec2::from(point).as_dvec2();
                sums[new].1 += 1;
                remap.push(new);
            }
            start = *end;
            *end = sums.len();
        }
        self.points = sums
            .into_iter()
            .map(|(sum, n)| (sum / n as f64).as_vec2().to_array())
            .collect();
        for i in self.faces.iter_mut().flatten() {
            *i = remap[*i as usize] as u32;
        }
    }

    // Positive mean-value weights reproduce a planar layout exactly.
    // Pin open chart borders and all unselected UVs so seams don't drift.
    pub fn relax(&mut self, mesh: &Mesh, selected: &[bool]) {
        let n = self.points.len();
        let mut degree = vec![0_f64; n];
        let mut weights = Vec::new();
        let mut edges = ahash::AHashMap::default();
        let mut corner = vec![0; mesh.vertices.len()];
        for (face, uv) in self.faces.iter().enumerate() {
            let mut last = *uv.last().unwrap();
            for (&vertex, &index) in mesh.faces.get(face).iter().zip(uv) {
                corner[vertex as usize] = index as usize;
                *edges
                    .entry((last.min(index), last.max(index)))
                    .or_insert(0_u32) += 1;
                last = index;
            }
            for &tri in mesh.indices[mesh.faces.indices(face)].as_chunks::<3>().0 {
                let v = tri.map(|k| Vec3::from(mesh.vertices[k as usize].position).as_dvec3());
                let ids = tri.map(|k| corner[k as usize]);
                for k in 0..3 {
                    let i = ids[k];
                    if !selected[i] {
                        continue;
                    }
                    let (l, r) = ((k + 1) % 3, (k + 2) % 3);
                    let (a, b) = (v[l] - v[k], v[r] - v[k]);
                    let (x, y) = (a.length(), b.length());
                    let d = x * y + a.dot(b);
                    if d <= x * y * 1e-10 {
                        continue;
                    }
                    let tangent = a.cross(b).length() / d;
                    for (j, w) in [(ids[l], tangent / x), (ids[r], tangent / y)] {
                        weights.push((i, j, w));
                        degree[i] += w;
                    }
                }
            }
        }
        let groups = self.islands();
        let mut pinned = vec![false; n];
        for ((a, b), count) in edges {
            if count != 2 {
                for i in [a as usize, b as usize] {
                    degree[i] = 0.;
                    pinned[groups[i]] = true;
                }
            }
        }
        let mut sum = vec![glam::DVec2::ZERO; n];
        let mut p: Vec<_> = self
            .points
            .iter()
            .map(|&v| Vec2::from(v).as_dvec2())
            .collect();
        for _ in 0..16 {
            sum.fill(glam::DVec2::ZERO);
            for &(i, j, w) in &weights {
                sum[i] += p[j] * w;
            }
            for i in 0..n {
                if degree[i] > 0. && pinned[groups[i]] {
                    p[i] = p[i].lerp(sum[i] / degree[i], 0.7);
                }
            }
        }
        self.points = p.into_iter().map(|v| v.as_vec2().to_array()).collect();
    }

    // Shelf pack in decreasing height order. A common scale preserves
    // relative texel density. Leave imported charts alone on Auto.
    pub fn pack(&mut self, margin: f32) {
        self.pack_where(margin, |_| true);
    }

    fn pack_where(&mut self, margin: f32, include: impl Fn(usize) -> bool) {
        let groups = self.islands();
        let mut bounds =
            vec![(Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)); groups.len()];
        let mut charts = Vec::new();
        for (i, (&v, &root)) in self.points.iter().zip(&groups).enumerate() {
            if !include(i) {
                continue;
            }
            if root == i {
                charts.push(root);
            }
            let (lo, hi) = &mut bounds[root];
            *lo = lo.min(v.into());
            *hi = hi.max(v.into());
        }
        if charts.is_empty() {
            return;
        }
        let size = |i: usize| bounds[i].1 - bounds[i].0;
        charts.sort_by(|&a, &b| size(b).y.total_cmp(&size(a).y));
        let pad = margin.min(0.1 / (charts.len() as f32).sqrt());
        let mut origins = vec![Vec2::ZERO; groups.len()];
        let mut place = |scale: f32| {
            let (mut x, mut y, mut h) = (pad, pad, 0_f32);
            for &i in &charts {
                let s = size(i) * scale;
                if x + s.x + pad > 1. {
                    x = pad;
                    y += h + pad;
                    h = 0.;
                }
                if x + s.x + pad > 1. || y + s.y + pad > 1. {
                    return false;
                }
                origins[i] = Vec2::new(x, y);
                h = h.max(s.y);
                x += s.x + pad;
            }
            true
        };
        let mut high = 1.
            / charts
                .iter()
                .map(|&i| size(i).max_element())
                .fold(1e-20_f32, f32::max);
        let mut low = 0.;
        for _ in 0..22 {
            let mid = (low + high) * 0.5;
            if place(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        place(low);
        for (i, (v, &root)) in self.points.iter_mut().zip(&groups).enumerate() {
            if include(i) {
                *v = (origins[root] + (Vec2::from(*v) - bounds[root].0) * low).to_array();
            }
        }
    }

    fn project(sources: &[Arc<ObjMesh>], parts: &[Part], mode: Projection) -> Self {
        let mut a = Self::default();
        let mut generated = Vec::new();
        for (data, part) in sources.iter().zip(parts) {
            let start = a.points.len() as u32;
            let keep = mode == Projection::Auto && !data.uv_faces.is_empty();
            if keep {
                a.points.extend_from_slice(&data.uv);
            }
            generated.resize(a.points.len(), false);
            let mut ids = ahash::AHashMap::default();
            // Project the evaluated local shape, but keep the deformation
            // stack live on the mesh output. Rigid transforms do not alter UVs.
            let mut positions = std::borrow::Cow::Borrowed(data.positions.as_slice());
            for layer in &part.deformations {
                layer.apply(positions.to_mut(), |p| p);
            }
            let pos = |i: u32| Vec3::from(positions[i as usize]);
            a.record(data.topology.vertices);
            for (k, ring) in data.topology.faces.iter().enumerate() {
                let axis = match mode {
                    Projection::XY => 2,
                    Projection::XZ => 1,
                    Projection::YZ => 0,
                    _ => {
                        let p = pos(ring[0]);
                        let n = ring[1..]
                            .windows(2)
                            .map(|w| (pos(w[0]) - p).cross(pos(w[1]) - p))
                            .sum::<Vec3>();
                        let i = n.abs().max_position();
                        i + 3 * usize::from(n[i] < 0.)
                    }
                };
                let chart = if mode == Projection::Faces { k } else { axis };
                a.record(ring.len() as u32);
                let mut uv = Polygon::new();
                for (j, &i) in ring.iter().enumerate() {
                    let src = if keep { data.uv_faces[k][j] } else { None };
                    let v = if let Some(index) = src {
                        start + index
                    } else {
                        *ids.entry((chart, i)).or_insert_with(|| {
                            let p = pos(i);
                            let mut value = match axis % 3 {
                                0 => [p.y, p.z],
                                1 if mode == Projection::XZ => [p.x, p.z],
                                1 => [p.z, p.x],
                                _ => [p.x, p.y],
                            };
                            if axis >= 3 {
                                value[0] = -value[0];
                            }
                            a.points.push(value);
                            generated.push(true);
                            a.points.len() as u32 - 1
                        })
                    };
                    a.record(i);
                    a.record(v);
                    uv.push(v);
                }
                a.faces.push(uv);
            }
            a.ends.push((a.points.len(), a.faces.len()));
        }
        if generated.contains(&true) {
            a.pack_where(0.012, |i| generated[i]);
        }
        a
    }
}

#[derive(Debug)]
pub(super) struct Cache {
    parts: Vec<Part>,
    settings: Uv,
    base: Arc<Atlas>,
    pub atlas: Arc<Atlas>,
    output: Vec<Arc<ObjMesh>>,
    pub warning: Option<&'static str>,
}

fn source(shape: &Primitive) -> Result<Arc<ObjMesh>, &'static str> {
    if let Primitive::Obj(Some(data)) = shape {
        return Ok(data.clone());
    }
    let mesh = Mesh::join(std::slice::from_ref(shape));
    let mut obj = ObjMesh::generated(
        mesh.vertices.iter().map(|v| v.position).collect(),
        mesh.faces.iter().map(Polygon::from_slice).collect(),
        vec![],
        vec![],
        vec![],
    )?;
    // Primitive edge order can differ from OBJ face traversal order.
    Arc::get_mut(&mut obj.topology).unwrap().edges = mesh.edges.as_chunks::<2>().0.to_vec();
    Ok(Arc::new(obj))
}

impl ModelCache {
    pub(crate) fn uv(&self, id: NodeId, parts: &mut [Part], settings: &Uv) {
        let mut store = self.uv.borrow_mut();
        let last = store.get(&id).filter(|c| {
            c.parts.len() == parts.len()
                && c.parts
                    .iter()
                    .zip(parts.iter())
                    .all(|(s, p)| s.shape == p.shape && s.deformations == p.deformations)
        });
        if last.is_none_or(|c| c.settings != *settings) {
            let sources = parts
                .iter()
                .map(|p| source(&p.shape))
                .collect::<Result<Vec<_>, _>>();
            let Ok(sources) = sources else {
                store.remove(&id);
                return;
            };
            let base = last
                .filter(|c| c.settings.projection == settings.projection)
                .map(|c| c.base.clone())
                .unwrap_or_else(|| Arc::new(Atlas::project(&sources, parts, settings.projection)));
            let mut warning = None;
            let atlas = match &settings.edits {
                Some(a) if a.compatible(&base) => a.clone(),
                Some(_) => {
                    warning = Some(
                        "Input topology or seams changed. Reset UV edits to use the new layout.",
                    );
                    base.clone()
                }
                _ => base.clone(),
            };
            let mut output = Vec::new();
            let (mut start, mut first) = (0, 0);
            for (data, &(end, last)) in sources.iter().zip(&atlas.ends) {
                let mut mesh = (**data).clone();
                mesh.uv = atlas.points[start..end].to_vec();
                mesh.uv_faces = atlas.faces[first..last]
                    .iter()
                    .map(|ring| ring.iter().map(|&i| Some(i - start as u32)).collect())
                    .collect();
                output.push(Arc::new(mesh));
                (start, first) = (end, last);
            }
            store.insert(
                id,
                uv::Cache {
                    parts: parts.to_vec(),
                    settings: settings.clone(),
                    base,
                    atlas,
                    output,
                    warning,
                },
            );
        }
        for (part, obj) in parts.iter_mut().zip(&store[&id].output) {
            part.shape = Primitive::Obj(Some(obj.clone()));
        }
    }

    pub(crate) fn atlas(&self, id: NodeId) -> Option<Arc<Atlas>> {
        Some(self.uv.borrow().get(&id)?.atlas.clone())
    }
}
