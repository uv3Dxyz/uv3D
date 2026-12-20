//! OBJ geometry is embedded in the node so projects remain portable.
//! Keep UVs on corners: seams must not split the editable position indices.
use crate::{
    files,
    geometry::Primitive,
    graph::{Element, Graph, Kind, NodeId, Scene},
    viewport::{MeshCache, ranges},
};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Faces")]
pub struct ObjTopology {
    pub vertices: u32,
    // A triangle repeats its final corner. This keeps the renderer's two
    // triangles per face and a stable face index without adding a real edge.
    pub faces: Vec<[u32; 4]>,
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
        // Edges and triangle counts are derived from the ordered faces.
        self.vertices
            .cmp(&other.vertices)
            .then_with(|| self.faces.cmp(&other.faces))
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
    faces: Vec<[u32; 4]>,
}

impl TryFrom<Faces> for ObjTopology {
    type Error = &'static str;
    fn try_from(data: Faces) -> Result<Self, Self::Error> {
        let Faces { vertices, faces } = data;
        if vertices < 3 || faces.is_empty() {
            return Err("OBJ needs vertices and polygon faces.");
        }
        // Project attribute keys can contain topology without positions.
        // Check the count before allocating a mesh from an external file.
        let max_buffer = wgpu::Limits::default().max_buffer_size;
        if vertices as u64 * size_of::<crate::geometry::Vertex>() as u64 > max_buffer
            || faces.len() as u64 * size_of::<[u32; 6]>() as u64 > max_buffer
        {
            return Err("OBJ exceeds the viewport buffer size.");
        }
        let mut edges = Vec::with_capacity(faces.len() * 2);
        let mut seen =
            HashSet::with_capacity_and_hasher(faces.len() * 2, ahash::RandomState::new());
        let mut triangles = 0;
        for &[a, b, c, d] in &faces {
            if [a, b, c, d].iter().any(|&v| v >= vertices)
                || a == b
                || b == c
                || a == c
                || a == d
                || b == d
            {
                return Err("Invalid OBJ face indices.");
            }
            triangles += if c == d { 1 } else { 2 };
            for [u, v] in [[a, b], [b, c], [c, d], [d, a]] {
                if u != v && seen.insert([u.min(v), u.max(v)]) {
                    edges.push([u, v]);
                }
            }
        }
        if edges.len() as u64 * size_of::<[u32; 2]>() as u64 > max_buffer {
            return Err("OBJ edges exceed the viewport buffer size.");
        }
        Ok(Self {
            vertices,
            faces,
            edges,
            triangles,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ObjMesh {
    pub path: PathBuf,
    pub positions: Vec<[f32; 3]>,
    pub topology: Arc<ObjTopology>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    uv: Vec<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    uv_faces: Vec<[Option<u32>; 4]>,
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
            positions: Vec::new(),
            topology,
            uv: vec![],
            uv_faces: vec![],
        }
    }

    pub fn bounds(&self) -> (Vec3, f32) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for &p in &self.positions {
            min = min.min(p.into());
            max = max.max(p.into());
        }
        let center = (max + min) * 0.5;
        (center, center.distance(max))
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

// Clip ears in the dominant plane. Unlike a triangle fan this also works
// for concave n-gons. Triangles and quads keep their original face IDs.
fn polygon(
    corners: &[Corner],
    positions: &[[f32; 3]],
    mut emit: impl FnMut([Corner; 4]),
) -> Result<(), &'static str> {
    match corners {
        [a, b, c] => {
            emit([*a, *b, *c, *c]);
            return Ok(());
        }
        [a, b, c, d] => {
            emit([*a, *b, *c, *d]);
            return Ok(());
        }
        [] | [_] | [_, _] => return Err("A face needs at least three corners."),
        _ => {}
    }
    let points: Vec<Vec3> = corners
        .iter()
        .map(|c| positions[c.vertex as usize].into())
        .collect();
    let normal = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.cross(*b))
        .sum::<Vec3>();
    let axis = normal.abs().max_position();
    let projected: Vec<Vec2> = points
        .iter()
        .map(|p| Vec2::new(p[(axis + 1) % 3], p[(axis + 2) % 3]))
        .collect();
    let side = |a: usize, b: usize, c: usize| {
        (projected[b] - projected[a]).perp_dot(projected[c] - projected[a]) * normal[axis].signum()
    };
    let mut remaining: Vec<_> = (0..points.len()).collect();
    while remaining.len() > 3 {
        let n = remaining.len();
        let mut ear = None;
        for i in 0..n {
            let (a, b, c) = (
                remaining[(i + n - 1) % n],
                remaining[i],
                remaining[(i + 1) % n],
            );
            if side(a, b, c) > 0.
                && !remaining.iter().any(|&k| {
                    k != a
                        && k != b
                        && k != c
                        && side(a, b, k) >= 0.
                        && side(b, c, k) >= 0.
                        && side(c, a, k) >= 0.
                })
            {
                emit([corners[a], corners[b], corners[c], corners[c]]);
                ear = Some(i);
                break;
            }
        }
        remaining.remove(ear.ok_or("Cannot triangulate this OBJ polygon.")?);
    }
    let a = corners[remaining[0]];
    let b = corners[remaining[1]];
    let c = corners[remaining[2]];
    emit([a, b, c, c]);
    Ok(())
}

fn read_obj(path: &Path) -> Result<ObjMesh, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    // OBJ keywords and numbers are ASCII. Some exporters use a local
    // encoding for comments, object names or material references.
    let text = String::from_utf8_lossy(&bytes);
    let mut positions = Vec::new();
    let mut uv = Vec::new();
    let mut normals = 0;
    let mut faces = Vec::new();
    let mut uv_faces = Vec::new();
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
                    polygon(&corners, &positions, |face| {
                        if !uv_faces.is_empty() || face.iter().any(|c| c.uv.is_some()) {
                            uv_faces.resize(faces.len(), [None; 4]);
                            uv_faces.push(face.map(|c| c.uv));
                        }
                        faces.push(face.map(|c| c.vertex));
                    })?;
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
    let vertices = u32::try_from(positions.len()).map_err(|_| "Too many vertices.")?;
    let topology = ObjTopology::try_from(Faces { vertices, faces })?.into();
    let mesh = ObjMesh {
        path: path.to_owned(),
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
                let corners = match &mesh {
                    Some(mesh) => r.vertices(mesh, Element::Face, face),
                    None => obj.unwrap().topology.faces[face].map(|v| r.first + v as usize),
                };
                let tex = obj.and_then(|m| m.uv_faces.get(face));
                let count = if corners[2] == corners[3] { 3 } else { 4 };
                out.write_all(b"f")?;
                for j in 0..count {
                    let k = if reverse { (count - j) % count } else { j };
                    out.write_all(b" ")?;
                    out.write_all(itoa::Buffer::new().format(corners[k] + 1).as_bytes())?;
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
