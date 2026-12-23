//! OBJ geometry is embedded in the node so projects remain portable.
//! Keep UVs on corners: seams must not split the editable position indices.
use crate::{
    files,
    geometry::Primitive,
    graph::{Element, Graph, Kind, NodeId, Scene},
    viewport::{MeshCache, ranges},
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

// Triangles and quads stay inline. Only larger polygons need a heap allocation.
pub type Polygon<T> = smallvec::SmallVec<[T; 4]>;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Faces")]
pub struct ObjTopology {
    pub vertices: u32,
    pub faces: Vec<Polygon<u32>>,
    // Polygon boundaries are implicit. Only edges with no face need storage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose: Vec<[u32; 2]>,
    #[serde(skip)]
    pub edges: Vec<[u32; 2]>,
    #[serde(skip)]
    pub triangles: u32,
}

// Edit selections and paint strokes use ordered maps keyed by topology.
// Clones share a topology, so a lookup needn't walk the entire face list.
impl Ord for ObjTopology {
    fn cmp(&self, other: &Self) -> Ordering {
        if std::ptr::eq(self, other) {
            return Ordering::Equal;
        }
        // The other fields are derived from the ordered faces and loose edges.
        self.vertices
            .cmp(&other.vertices)
            .then_with(|| self.faces.cmp(&other.faces))
            .then_with(|| self.loose.cmp(&other.loose))
    }
}

impl PartialOrd for ObjTopology {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Deserialize)]
struct Faces {
    vertices: u32,
    faces: Vec<Polygon<u32>>,
    #[serde(default)]
    loose: Vec<[u32; 2]>,
}

// Most vertices in a grid have only two higher-numbered neighbors. Keep
// those lookups local and use a hash set only for high-valence vertices.
// The first encounter still defines edge order and orientation for masks.
struct SeenEdges {
    neighbors: Vec<[u32; 4]>,
    overflow: ahash::HashSet<[u32; 2]>,
}

impl SeenEdges {
    fn insert(&mut self, a: u32, b: u32) -> bool {
        let (lo, hi) = (a.min(b), a.max(b));
        if let Some(row) = self.neighbors.get_mut(lo as usize) {
            for entry in row {
                if *entry == hi {
                    return false;
                }
                // Zero cannot be the higher endpoint of a valid edge.
                if *entry == 0 {
                    *entry = hi;
                    return true;
                }
            }
        }
        self.overflow.insert([lo, hi])
    }
}

impl TryFrom<Faces> for ObjTopology {
    type Error = &'static str;
    fn try_from(data: Faces) -> Result<Self, Self::Error> {
        let Faces {
            vertices,
            mut faces,
            loose: lines,
        } = data;
        // Generated meshes and saved selections can contain just loose
        // edges, isolated vertices or the empty result of a deletion.
        // Project attribute keys can contain topology without positions.
        // Check the count before allocating a mesh from an external file.
        let max_buffer = wgpu::Limits::default().max_buffer_size;
        if vertices as u64 * size_of::<crate::geometry::Vertex>() as u64 > max_buffer
            || faces.len() as u64 * size_of::<[u32; 6]>() as u64 > max_buffer
        {
            return Err("OBJ exceeds the viewport buffer size.");
        }
        let estimate = faces.len() * 2 + lines.len();
        let mut edges = Vec::with_capacity(estimate);
        let mut seen = SeenEdges {
            neighbors: vec![[0; 4]; (vertices as usize).min(estimate)],
            overflow: Default::default(),
        };
        let mut triangles = 0usize;
        let mut unique = ahash::HashSet::default();
        for face in &mut faces {
            // Older .uv and attribute files padded triangles to four corners.
            if face.len() == 4 && face[2] == face[3] {
                face.pop();
            }
            if face.len() < 3 || face.iter().any(|&v| v >= vertices) {
                return Err("Invalid OBJ face indices.");
            }
            unique.clear();
            for (i, &u) in face.iter().enumerate() {
                let repeated = if face.len() <= 4 {
                    face[..i].contains(&u)
                } else {
                    !unique.insert(u)
                };
                if repeated {
                    return Err("Repeated OBJ face vertex.");
                }
                let v = face[(i + 1) % face.len()];
                if seen.insert(u, v) {
                    edges.push([u, v]);
                }
            }
            triangles += face.len() - 2;
        }
        let corners = triangles + 2 * faces.len();
        if triangles as u64 * 12 > max_buffer
            || (vertices as u64 + corners as u64) * size_of::<crate::geometry::Vertex>() as u64
                > max_buffer
        {
            return Err("Mesh exceeds the viewport buffer size.");
        }
        let mut loose = Vec::new();
        for [a, b] in lines {
            if a >= vertices || b >= vertices || a == b {
                return Err("Invalid loose edge indices.");
            }
            if seen.insert(a, b) {
                edges.push([a, b]);
                loose.push([a, b]);
            }
        }
        if edges.len() as u64 * size_of::<[u32; 2]>() as u64 > max_buffer {
            return Err("OBJ edges exceed the viewport buffer size.");
        }
        Ok(Self {
            vertices,
            faces,
            loose,
            edges,
            triangles: triangles as u32,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ObjMesh {
    pub path: PathBuf,
    pub positions: Vec<[f32; 3]>,
    pub topology: Arc<ObjTopology>,
    #[serde(skip)]
    open_edges: OnceLock<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) uv: Vec<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) uv_faces: Vec<Polygon<Option<u32>>>,
}

impl PartialEq for ObjMesh {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
            || (self.path == other.path
                && self.positions == other.positions
                && self.topology == other.topology
                && self.uv == other.uv
                && self.uv_faces == other.uv_faces)
    }
}

impl ObjMesh {
    // Unmasked bridges need to skip closed parts. Keep the incidence
    // check off the import, refinement and ordinary display paths.
    pub fn has_open_edges(&self) -> bool {
        *self.open_edges.get_or_init(|| {
            let t = &self.topology;
            let corners = t.triangles as usize + 2 * t.faces.len();
            if !t.loose.is_empty() || corners < 2 * t.edges.len() {
                return true;
            }
            // Non-manifold edges can offset open borders in the count.
            let mut once = ahash::HashMap::default();
            once.reserve(t.edges.len());
            for f in &t.faces {
                for (i, &a) in f.iter().enumerate() {
                    let b = f[(i + 1) % f.len()];
                    once.entry([a.min(b), a.max(b)])
                        .and_modify(|v| *v = false)
                        .or_insert(true);
                }
            }
            once.values().any(|&v| v)
        })
    }

    pub(crate) fn generated(
        positions: Vec<[f32; 3]>,
        faces: Vec<Polygon<u32>>,
        loose: Vec<[u32; 2]>,
        uv: Vec<[f32; 2]>,
        uv_faces: Vec<Polygon<Option<u32>>>,
    ) -> Result<Self, &'static str> {
        let vertices = u32::try_from(positions.len()).map_err(|_| "Too many vertices.")?;
        let topology = ObjTopology::try_from(Faces {
            vertices,
            faces,
            loose,
        })?
        .into();
        let data = Self {
            path: PathBuf::new(),
            open_edges: OnceLock::new(),
            positions,
            topology,
            uv,
            uv_faces,
        };
        data.validate()?;
        Ok(data)
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.positions.len() != self.topology.vertices as usize
            || self
                .positions
                .iter()
                .any(|&p| !Vec3::from(p).length().is_finite())
            || self.uv.iter().flatten().any(|v| !v.is_finite())
            || (!self.uv_faces.is_empty() && self.uv_faces.len() != self.topology.faces.len())
            || self
                .uv_faces
                .iter()
                .zip(&self.topology.faces)
                .any(|(uv, f)| {
                    uv.len() != f.len() && !(f.len() == 3 && uv.len() == 4 && uv[2] == uv[3])
                })
            || self
                .uv_faces
                .iter()
                .flatten()
                .flatten()
                .any(|&v| v as usize >= self.uv.len())
        {
            return Err("Invalid OBJ positions or texture coordinates.");
        }
        Ok(())
    }

    // Reconstruct connectivity for an inactive attribute or edit selection.
    pub fn topology_only(topology: Arc<ObjTopology>) -> Self {
        Self {
            path: PathBuf::new(),
            open_edges: OnceLock::new(),
            positions: Vec::new(),
            topology,
            uv: vec![],
            uv_faces: vec![],
        }
    }
}

#[derive(Clone, Copy)]
struct Corner {
    vertex: u32,
    uv: Option<u32>,
}

fn index(text: &str, count: usize) -> Result<u32, &'static str> {
    let n = text.parse::<i64>().map_err(|_| "Invalid OBJ index.")?;
    let i = if n < 0 { count as i64 + n } else { n - 1 };
    if i < 0 || i >= count as i64 {
        return Err("OBJ index out of range.");
    }
    u32::try_from(i).map_err(|_| "Too many OBJ elements.")
}

fn number(text: Option<&str>) -> Result<f32, &'static str> {
    text.and_then(|s| s.parse::<f32>().ok())
        .filter(|n| n.is_finite())
        .ok_or("Expected a finite coordinate.")
}

fn read_obj(path: &Path) -> Result<ObjMesh, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    // OBJ keywords and numbers are ASCII. Some exporters use a local
    // encoding for comments, object names or material references.
    let text = String::from_utf8_lossy(&bytes);
    let mut positions = Vec::new();
    let mut uv = Vec::new();
    let mut normals = 0;
    let mut faces = Vec::<Polygon<u32>>::new();
    let mut uv_faces = Vec::new();
    let mut loose = Vec::new();
    let mut logical = String::new();
    let mut corners = Vec::with_capacity(4);
    for (line_no, line) in text.lines().enumerate() {
        let text = line
            .split_once('#')
            .map_or(line, |(s, _)| s)
            .trim_ascii_end();
        if let Some(prefix) = text.strip_suffix('\\') {
            logical.push_str(prefix);
            logical.push(' ');
            continue;
        }
        let record = if logical.is_empty() {
            text
        } else {
            logical.push_str(text);
            &logical
        };
        let mut fields = record
            .trim_start_matches('\u{feff}')
            .split_ascii_whitespace();
        let parse = || -> Result<(), &'static str> {
            match fields.next() {
                Some("v") => positions.push([
                    number(fields.next())?,
                    number(fields.next())?,
                    number(fields.next())?,
                ]),
                Some("vt") => uv.push([
                    number(fields.next())?,
                    fields
                        .next()
                        .map(|s| number(Some(s)))
                        .transpose()?
                        .unwrap_or(0.),
                ]),
                Some("vn") => {
                    for _ in 0..3 {
                        number(fields.next())?;
                    }
                    normals += 1;
                }
                Some("l") => {
                    let mut line = fields.map(|s| {
                        // Loose edges store position indices only. Check any
                        // supplied texture index before discarding it.
                        let vertex = if let Some((v, t)) = s.split_once('/') {
                            index(t, uv.len())?;
                            v
                        } else {
                            s
                        };
                        index(vertex, positions.len())
                    });
                    let mut prev = line.next().ok_or("A line needs two vertices.")??;
                    let mut line = line.peekable();
                    if line.peek().is_none() {
                        return Err("A line needs two vertices.");
                    }
                    for v in line {
                        let next = v?;
                        loose.push([prev, next]);
                        prev = next;
                    }
                }
                Some("f") => {
                    corners.clear();
                    for entry in fields {
                        let Some((position, rest)) = entry.split_once('/') else {
                            corners.push(Corner {
                                vertex: index(entry, positions.len())?,
                                uv: None,
                            });
                            continue;
                        };
                        let mut parts = rest.split('/');
                        let vertex = index(position, positions.len())?;
                        let tex = parts
                            .next()
                            .filter(|s| !s.is_empty())
                            .map(|s| index(s, uv.len()))
                            .transpose()?;
                        if let Some(s) = parts.next().filter(|s| !s.is_empty()) {
                            index(s, normals)?;
                        }
                        if parts.next().is_some() {
                            return Err("Invalid OBJ face corner.");
                        }
                        corners.push(Corner { vertex, uv: tex });
                    }
                    if corners.len() < 3 {
                        return Err("A face needs at least three corners.");
                    }
                    // Repeated final indices were padding only in legacy
                    // project files. They are invalid in an OBJ polygon.
                    if corners.len() == 4 && corners[2].vertex == corners[3].vertex {
                        return Err("Repeated OBJ face vertex.");
                    }
                    if !uv_faces.is_empty() || corners.iter().any(|c| c.uv.is_some()) {
                        for face in &faces[uv_faces.len()..] {
                            uv_faces.push(smallvec::smallvec![None; face.len()]);
                        }
                        uv_faces.push(corners.iter().map(|c| c.uv).collect());
                    }
                    faces.push(corners.iter().map(|c| c.vertex).collect());
                }
                _ => {}
            }
            Ok(())
        };
        parse().map_err(|e| format!("Line {}. {e}", line_no + 1))?;
        logical.clear();
    }
    if !logical.is_empty() {
        return Err("Incomplete OBJ line continuation.".into());
    }
    if positions.is_empty() {
        return Err("OBJ needs vertex positions.".into());
    }
    let vertices = u32::try_from(positions.len()).map_err(|_| "Too many vertices.")?;
    let topology = ObjTopology::try_from(Faces {
        vertices,
        faces,
        loose,
    })?
    .into();
    let mesh = ObjMesh {
        path: path.to_owned(),
        open_edges: OnceLock::new(),
        positions,
        topology,
        uv,
        uv_faces,
    };
    mesh.validate()?;
    Ok(mesh)
}

// Use stack buffers for the millions of decimal fields in a large mesh.
fn coordinates(out: &mut impl Write, prefix: &[u8], values: &[f32]) -> std::io::Result<()> {
    out.write_all(prefix)?;
    for &value in values {
        out.write_all(b" ")?;
        let mut buffer = zmij::Buffer::new();
        let text = buffer.format_finite(value);
        out.write_all(text.strip_suffix(".0").unwrap_or(text).as_bytes())?;
    }
    out.write_all(b"\n")
}

fn write_obj(scene: &Scene, path: &Path) -> Result<(), String> {
    if scene.parts.is_empty() {
        return Err("Connect a mesh to Save OBJ.".into());
    }
    if scene.parts.iter().all(|part| part.shape.counts().0 == 0) {
        return Err("Cannot save an OBJ without vertices. Check the input mesh.".into());
    }
    // A transformed OBJ still has the original corner indices and positions.
    // Only procedural shapes or vertex deformations need the evaluated buffers.
    let mesh = scene
        .parts
        .iter()
        .any(|part| !matches!(part.shape, Primitive::Obj(Some(_))) || !part.deformations.is_empty())
        .then(|| MeshCache::default().update(scene, None));
    files::write_file(path, |out| -> std::io::Result<()> {
        writeln!(out, "# uv3D mesh")?;
        let mut uv_start = 1;
        for (i, r) in ranges(scene).enumerate() {
            writeln!(out, "o Mesh_{:03}", i + 1)?;
            let obj = match &r.part.shape {
                Primitive::Obj(Some(data)) => Some(data),
                _ => None,
            };
            for index in 0..r.len(Element::Vertex) {
                let position = match &mesh {
                    Some(mesh) => mesh.vertices[r.first + index].position,
                    None => obj.unwrap().positions[index],
                };
                let p = r.part.model.transform_point3(position.into());
                if !p.is_finite() {
                    return Err(std::io::Error::other("Non-finite transformed OBJ vertex."));
                }
                coordinates(out, b"v", &p.to_array())?;
            }
            if let Some(data) = obj {
                for uv in &data.uv {
                    coordinates(out, b"vt", uv)?;
                }
            }
            let reverse = r.part.model.determinant() < 0.;
            for face in 0..r.len(Element::Face) {
                let (corners, base) = match &mesh {
                    Some(mesh) => (mesh.faces.get(r.face + face), 1),
                    None => (obj.unwrap().topology.faces[face].as_slice(), r.first + 1),
                };
                let tex = obj.and_then(|m| m.uv_faces.get(face));
                let count = corners.len();
                out.write_all(b"f")?;
                for j in 0..count {
                    let k = if reverse { (count - j) % count } else { j };
                    out.write_all(b" ")?;
                    out.write_all(
                        itoa::Buffer::new()
                            .format(corners[k] as usize + base)
                            .as_bytes(),
                    )?;
                    if let Some(t) = tex.and_then(|t| t[k]) {
                        out.write_all(b"/")?;
                        out.write_all(
                            itoa::Buffer::new().format(uv_start + t as usize).as_bytes(),
                        )?;
                    }
                }
                out.write_all(b"\n")?;
            }
            if let Some(data) = obj {
                for [a, b] in &data.topology.loose {
                    writeln!(
                        out,
                        "l {} {}",
                        r.first + *a as usize + 1,
                        r.first + *b as usize + 1
                    )?;
                }
                uv_start += data.uv.len();
            }
        }
        Ok(())
    })
}

impl Graph {
    pub fn load_obj(&mut self, id: NodeId, path: &Path) -> Result<(), String> {
        let Some(node) = self
            .get_mut(id)
            .filter(|n| matches!(n.kind, Kind::Source(Primitive::Obj(_))))
        else {
            return Err("Select a Load OBJ node.".into());
        };
        let data = read_obj(path)?;
        node.kind = Kind::Source(Primitive::Obj(Some(data.into())));
        Ok(())
    }

    pub fn save_obj(&mut self, id: NodeId, path: &Path) -> Result<(), String> {
        let input = self
            .get(id)
            .filter(|n| matches!(n.kind, Kind::SaveObj(_)))
            .and_then(|n| n.inputs[0])
            .ok_or("Connect a mesh to Save OBJ.")?;
        write_obj(&self.evaluate_node(input), path)?;
        self.get_mut(id).unwrap().kind = Kind::SaveObj(Some(path.to_owned()));
        Ok(())
    }
}
