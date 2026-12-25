use super::*;
use crate::{files, graph::Part, obj::Polygon};
use std::{
    io::{self, Write},
    path::Path,
};
mod glb;
mod ply;

#[derive(Default)]
struct Model {
    points: Vec<[f32; 3]>,
    faces: Vec<Polygon<u32>>,
    colors: Vec<[u8; 4]>,
    uv: Vec<[f32; 2]>,
    rings: Vec<Polygon<Option<u32>>>,
}

impl Model {
    // Most scans have no UVs. Allocate corner rings only when the file
    // actually provides them, including when texturing starts mid-mesh.
    fn fill_missing_rings(&mut self) {
        for face in &self.faces[self.rings.len()..] {
            self.rings.push(smallvec::smallvec![None; face.len()]);
        }
    }
}

fn max_vertices() -> usize {
    wgpu::Limits::default().max_buffer_size as usize / size_of::<geometry::Vertex>()
}

pub(super) fn load(path: &Path) -> Result<Output, String> {
    let model = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ply"))
    {
        ply::read(path)?
    } else {
        glb::read(path)?
    };
    if model.points.is_empty() {
        return Err("No mesh vertices found.".into());
    }
    let obj = ObjMesh::generated(model.points, model.faces, vec![], model.uv, model.rings)?;
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(64)
        .collect();
    Ok(Output::Mesh(Box::new(obj), model.colors, name))
}

pub(super) fn save(path: &Path, parts: &[Part], ext: &str) -> Result<(), String> {
    let (mesh, points) = surface_map::evaluated(parts)?;
    let normals = surface_map::normals(parts, &mesh);
    let colors = surface_map::colors(parts, &mesh);
    let (uv, rings) = surface_map::coordinates(parts, &mesh);
    // Positions are already in world space. Restore outward winding only on
    // reflected parts and use the same permutation for face-corner UVs.
    let mirrored: Vec<_> = parts.iter().map(|p| p.model.determinant() < 0.).collect();
    if ext == "ply" {
        files::write_binary(path, |w| {
            writeln!(
                w,
                "ply\nformat binary_little_endian 1.0\ncomment uv3D\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face {}\nproperty list uint int vertex_indices",
                points.len(),
                mesh.faces.len()
            )?;
            if !uv.is_empty() {
                writeln!(w, "property list uint float texcoord")?;
            }
            writeln!(w, "end_header")?;
            for ((p, n), color) in points.iter().zip(normals).zip(colors) {
                for x in p.to_array().into_iter().chain(n.to_array()) {
                    w.write_all(&x.to_le_bytes())?;
                }
                w.write_all(&color[..3])?;
            }
            for (i, f) in mesh.faces.iter().enumerate() {
                w.write_all(&(f.len() as u32).to_le_bytes())?;
                let flip = mirrored[mesh.vertices[f[0] as usize].part as usize];
                let order = (0..f.len()).map(|j| if flip && j != 0 { f.len() - j } else { j });
                for j in order.clone() {
                    w.write_all(&f[j].to_le_bytes())?;
                }
                if !uv.is_empty() {
                    let coords = &rings[i];
                    let valid = coords.iter().take(f.len()).all(Option::is_some);
                    let count = if valid { (f.len() * 2) as u32 } else { 0 };
                    w.write_all(&count.to_le_bytes())?;
                    if valid {
                        for v in order.filter_map(|j| coords[j]) {
                            for x in uv[v as usize] {
                                w.write_all(&x.to_le_bytes())?;
                            }
                        }
                    }
                }
            }
            Ok::<_, io::Error>(())
        })
    } else {
        let data = glb::Buffers {
            mesh: &mesh,
            points: &points,
            normals: &normals,
            colors: &colors,
            mirrored: &mirrored,
            uv: &uv,
            rings: &rings,
        };
        data.write(path)
    }
}
