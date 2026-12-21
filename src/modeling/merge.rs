use super::*;
use remove::Selection;
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeMode {
    #[default]
    Center,
    Cursor,
    Collapse,
    Distance,
    First,
    Last,
}

impl MergeMode {
    pub const OPTIONS: [Self; 6] = [
        Self::Center,
        Self::Cursor,
        Self::Collapse,
        Self::Distance,
        Self::First,
        Self::Last,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Center => "At Center",
            Self::Cursor => "At Cursor",
            Self::Collapse => "Collapse",
            Self::Distance => "By Distance",
            Self::First => "At First",
            Self::Last => "At Last",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Merge {
    pub mode: MergeMode,
    pub distance: f32,
    pub cursor: [f32; 3],
    // A boolean mask has no selection order. Keep the two clicked
    // endpoints per part so editing the mode, saving and redo agree.
    pub endpoints: Vec<Option<[u32; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_parts: Option<[usize; 2]>,
}

impl Default for Merge {
    fn default() -> Self {
        Self {
            mode: MergeMode::Center,
            distance: 0.0001,
            cursor: [0.; 3],
            endpoints: vec![],
            endpoint_parts: None,
        }
    }
}

// Store one representative per cluster. The 27 neighboring cells cover
// every point within the radius, including points across a cell boundary.
fn weld(mesh: &Mesh, selected: &[bool], radius: f32, groups: &mut Groups) {
    let mut cells = ahash::HashMap::<[i64; 3], SmallVec<[usize; 2]>>::default();
    let radius = f64::from(radius);
    for (i, &marked) in selected.iter().enumerate() {
        if !marked {
            continue;
        }
        let p = position(mesh, i as u32).as_dvec3();
        if radius == 0. {
            let key = p
                .to_array()
                .map(|x| if x == 0. { 0 } else { x.to_bits() as i64 });
            let cell = cells.entry(key).or_default();
            if let Some(&j) = cell.first() {
                groups.join(i, j);
            } else {
                cell.push(i);
            }
            continue;
        }
        let cell = (p / radius).floor().to_array().map(|v| v as i64);
        let mut closest = None;
        let mut limit = radius * radius;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let neighbor = [
                        cell[0].saturating_add(x),
                        cell[1].saturating_add(y),
                        cell[2].saturating_add(z),
                    ];
                    if let Some(indices) = cells.get(&neighbor) {
                        for &j in indices {
                            let d = position(mesh, j as u32).as_dvec3().distance_squared(p);
                            if d <= limit {
                                closest = Some(j);
                                limit = d;
                            }
                        }
                    }
                }
            }
        }
        if let Some(j) = closest {
            groups.join(i, j);
        } else {
            cells.entry(cell).or_default().push(i);
        }
    }
}

pub(super) fn build(
    mesh: &Mesh,
    src: Option<&ObjMesh>,
    settings: &Merge,
    mask: Option<&Mask>,
    model: glam::Mat4,
    index: usize,
) -> Output {
    let Selection { vertices, edges } = Selection::new(mesh, mask);
    let Some(first) = vertices.iter().position(|&b| b) else {
        return Err("Select vertices to merge.");
    };
    let mut groups = Groups((0..vertices.len()).collect());
    let mode = settings.mode;
    match mode {
        MergeMode::Distance => weld(mesh, &vertices, settings.distance, &mut groups),
        MergeMode::Collapse => {
            for (&[a, b], marked) in mesh.edges.as_chunks::<2>().0.iter().zip(edges) {
                if marked {
                    groups.join(a as usize, b as usize);
                }
            }
        }
        _ => {
            for (i, &marked) in vertices.iter().enumerate() {
                if marked {
                    groups.join(first, i);
                }
            }
        }
    }
    let mut out = OutputMesh::new(vertices.len(), faces(mesh).len(), src)?;
    out.loose.clear();
    let mut selected = vec![];
    let mut map = vec![0; vertices.len()];
    for (i, &marked) in vertices.iter().enumerate() {
        let root = groups.root(i);
        if root == i {
            map[i] = out.vertex(position(mesh, i as u32));
            if marked {
                selected.push(map[i]);
            }
        } else {
            map[i] = map[root];
        }
    }
    match mode {
        MergeMode::Center => {
            let mut center = glam::DVec3::ZERO;
            let mut count = 0;
            for (i, &marked) in vertices.iter().enumerate() {
                if marked {
                    center += position(mesh, i as u32).as_dvec3();
                    count += 1;
                }
            }
            out.positions[map[first] as usize] = (center / f64::from(count)).as_vec3().to_array();
        }
        MergeMode::Collapse => {
            let mut sums = vec![(glam::DVec3::ZERO, 0u32); out.positions.len()];
            for (i, &v) in map.iter().enumerate() {
                if vertices[i] {
                    let (sum, n) = &mut sums[v as usize];
                    *sum += position(mesh, i as u32).as_dvec3();
                    *n += 1;
                }
            }
            for &v in &selected {
                let (sum, n) = sums[v as usize];
                out.positions[v as usize] = (sum / f64::from(n)).as_vec3().to_array();
            }
        }
        MergeMode::Cursor => {
            out.positions[map[first] as usize] = model
                .inverse()
                .transform_point3(settings.cursor.into())
                .to_array();
        }
        MergeMode::First | MergeMode::Last => {
            let last = mode == MergeMode::Last;
            let anchor = settings
                .endpoints
                .get(index)
                .copied()
                .flatten()
                .map(|ends| ends[last as usize] as usize)
                .filter(|&v| vertices.get(v) == Some(&true))
                .unwrap_or_else(|| {
                    if last {
                        vertices.iter().rposition(|&s| s).unwrap()
                    } else {
                        first
                    }
                });
            out.positions[map[first] as usize] = mesh.vertices[anchor].position;
        }
        MergeMode::Distance => {}
    }
    // A collapsed quad may turn into a triangle, an edge or a point.
    // Preserve corner UVs and avoid emitting coincident copies of a face.
    let mut seen = ahash::HashSet::default();
    for (i, f) in faces(mesh).enumerate() {
        out.source_face(i);
        let tex = OutputMesh::tex_face(src, i);
        let mut ids = Polygon::<u32>::new();
        let mut uv = TexFace::new();
        for (j, &original) in f.iter().enumerate() {
            let v = map[original as usize];
            if ids.last() != Some(&v) {
                ids.push(v);
                uv.push(tex[j]);
            }
        }
        if ids.len() > 1 && ids.first() == ids.last() {
            ids.pop();
            uv.pop();
        }
        if ids.len() < 2 {
            continue;
        }
        // Split pinched polygons at a repeated corner. Keep both
        // surviving loops, and retain two-corner remnants as loose edges.
        if f.iter().any(|&v| vertices[v as usize]) {
            emit(&mut out, ids, uv, &mut seen);
        } else {
            out.push(ids, uv);
        }
    }
    if let Some(data) = src {
        for &[a, b] in &data.topology.loose {
            let (a, b) = (map[a as usize], map[b as usize]);
            if a != b {
                out.loose.push([a, b]);
            }
        }
    }
    out.transfer.reindex = map;
    out.result_for(Element::Vertex, selected)
}

fn emit(
    out: &mut OutputMesh,
    ids: Polygon<u32>,
    uv: TexFace,
    seen: &mut ahash::HashSet<Polygon<u32>>,
) {
    let mut pending = SmallVec::from_buf([(ids, uv)]);
    while let Some((mut f, mut texture)) = pending.pop() {
        let n = f.len();
        if n == 2 {
            out.loose.push([f[0], f[1]]);
            continue;
        }
        if n < 3 {
            continue;
        }
        let pinch = if n <= 8 {
            (1..n).find_map(|j| f[..j].iter().position(|v| *v == f[j]).map(|i| (i, j)))
        } else {
            let mut corners = ahash::HashMap::default();
            f.iter()
                .enumerate()
                .find_map(|(j, &v)| corners.insert(v, j).map(|i| (i, j)))
        };
        if let Some((a, b)) = pinch {
            let sub = f.drain(a..b).collect();
            let sub_uv = texture.drain(a..b).collect();
            pending.push((f, texture));
            pending.push((sub, sub_uv));
            continue;
        }
        // Ignore the choice of starting corner and winding, but keep
        // distinct boundaries that happen to use the same vertices.
        let mut key = f.clone();
        let start = key.iter().enumerate().min_by_key(|(_, v)| *v).unwrap().0;
        key.rotate_left(start);
        if key[1] > key[n - 1] {
            key[1..].reverse();
        }
        if seen.insert(key) {
            out.push(f, texture);
        }
    }
}
