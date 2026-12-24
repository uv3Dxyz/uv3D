//! Static glTF 2.0 binary geometry. Bake scene transforms into Z-up positions.
//! Only the embedded BIN chunk is read. No file or network URI resolution.
use super::*;
use glam::{Mat4, Vec3};
use serde_json::json;

pub(super) fn read(path: &Path) -> Result<Model, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let file = gltf::Gltf::from_slice(&bytes).map_err(|e| format!("Invalid GLB · {e}"))?;
    let data = file.blob.as_deref().ok_or("Missing GLB binary buffer.")?;
    if file
        .buffers()
        .any(|b| !matches!(b.source(), gltf::buffer::Source::Bin) || b.length() > data.len())
    {
        return Err("GLB must use an embedded binary buffer.".into());
    }
    let scene = file
        .default_scene()
        .or_else(|| file.scenes().next())
        .ok_or("GLB contains no scene.")?;
    let mut stack: Vec<_> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    let mut visited = ahash::HashSet::default();
    let mut model = Model::default();
    let mut has_colors = false;
    let mut has_uv = false;
    while let Some((node, parent)) = stack.pop() {
        if !visited.insert(node.index()) {
            return Err("Invalid GLB scene hierarchy.".into());
        }
        let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|n| (n, transform)));
        let Some(mesh) = node.mesh() else { continue };
        for prim in mesh.primitives() {
            let reader = prim.reader(|_| Some(data));
            let vertices = reader.read_positions().ok_or("Missing GLB positions.")?;
            let first = model.points.len();
            let n = vertices.len();
            if first + n > max_vertices() {
                return Err("GLB exceeds viewport vertex limit.".into());
            }
            model.points.extend(vertices.map(|p| {
                let p = transform.transform_point3(p.into());
                [p.x, -p.z, p.y]
            }));
            if let Some(colors) = reader.read_colors(0) {
                has_colors = true;
                model.colors.extend(colors.into_rgba_u8());
            } else {
                model.colors.resize(first + n, [255; 4]);
            }
            let uv = reader.read_tex_coords(0);
            let textured = uv.is_some();
            if let Some(uv) = uv {
                has_uv = true;
                model.uv.extend(uv.into_f32().map(|[u, v]| [u, 1. - v]));
            } else {
                model.uv.resize(first + n, [0.; 2]);
            }
            if model.colors.len() != first + n || model.uv.len() != first + n {
                return Err("Invalid GLB vertex attributes.".into());
            }
            use gltf::mesh::Mode;
            if prim.mode() == Mode::Points {
                continue;
            }
            if prim.mode() != Mode::Triangles {
                return Err("GLB supports triangle and point primitives. Triangulate strips or lines first.".into());
            }
            let indices = reader.read_indices();
            let count = prim.indices().map_or(n, |i| i.count());
            if !count.is_multiple_of(3)
                || count + 3 * model.faces.len() > renderer::corner_capacity()
            {
                return Err("Invalid or oversized GLB triangle buffer.".into());
            }
            let mut indices = indices.map(|i| i.into_u32());
            let flip = transform.determinant() < 0.;
            for t in 0..count / 3 {
                let mut tri = [0u32; 3];
                for (j, v) in tri.iter_mut().enumerate() {
                    let i = if let Some(iter) = &mut indices {
                        iter.next().ok_or("Missing GLB index.")?
                    } else {
                        (3 * t + j) as u32
                    };
                    if i as usize >= n {
                        return Err("Invalid GLB index.".into());
                    }
                    *v = first as u32 + i;
                }
                if flip {
                    tri.swap(1, 2);
                }
                if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
                    continue;
                }
                model.faces.push(Polygon::from_slice(&tri));
                model
                    .rings
                    .push(tri.into_iter().map(|i| textured.then_some(i)).collect());
            }
        }
    }
    if !has_uv {
        model.uv.clear();
        model.rings.clear();
    }
    if !has_colors {
        model.colors.clear();
    }
    Ok(model)
}

pub(super) struct Buffers<'a> {
    pub mesh: &'a geometry::Mesh,
    pub points: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub colors: &'a [[u8; 4]],
    pub uv: &'a [[f32; 2]],
    pub rings: &'a [Polygon<Option<u32>>],
}
impl Buffers<'_> {
    pub(super) fn write(&self, path: &Path) -> Result<(), String> {
        let textured = !self.uv.is_empty() && !self.rings.is_empty();
        let (refs, indices) = if textured {
            let split = surface_map::split_corners(self.mesh, self.rings);
            (split.vertices, split.indices)
        } else {
            (
                (0..self.points.len() as u32).map(|i| (i, None)).collect(),
                self.mesh.indices.to_vec(),
            )
        };
        let count = refs.len();
        if count == 0 {
            return Err("No GLB vertices to export.".into());
        }
        let mut views = vec![];
        let mut accessors = vec![];
        let mut length = 0usize;
        let mut add = |bytes, n, component, kind: &str, target| {
            let index = views.len();
            views.push(json!({"buffer":0,"byteOffset":length,"byteLength":bytes,"target":target}));
            accessors
                .push(json!({"bufferView":index,"componentType":component,"count":n,"type":kind}));
            length += bytes;
            index
        };
        let pos = add(count * 12, count, 5126, "VEC3", 34962);
        let normal = add(count * 12, count, 5126, "VEC3", 34962);
        let color = add(count * 4, count, 5121, "VEC4", 34962);
        let mut attrs = json!({"POSITION":pos,"NORMAL":normal,"COLOR_0":color});
        if textured {
            attrs["TEXCOORD_0"] = json!(add(count * 8, count, 5126, "VEC2", 34962));
        }
        let mut primitive = json!({"attributes":attrs,"mode":if indices.is_empty(){0}else{4}});
        if !indices.is_empty() {
            primitive["indices"] =
                json!(add(indices.len() * 4, indices.len(), 5125, "SCALAR", 34963));
        }
        let y_up = |p: Vec3| Vec3::new(p.x, p.z, -p.y);
        let (lo, hi) = refs.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), &(i, _)| {
                let p = y_up(self.points[i as usize]);
                (lo.min(p), hi.max(p))
            },
        );
        accessors[pos]["min"] = json!(lo.to_array());
        accessors[pos]["max"] = json!(hi.to_array());
        accessors[color]["normalized"] = json!(true);
        let doc = json!({
            "asset":{"version":"2.0","generator":"uv3D"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}],"meshes":[{"primitives":[primitive]}],
            "accessors":accessors,"bufferViews":views,"buffers":[{"byteLength":length}]
        });
        let mut json = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
        json.resize(json.len().next_multiple_of(4), b' ');
        let total =
            u32::try_from(json.len() + length + 28).map_err(|_| "GLB larger than 4 GiB.")?;
        files::write_binary(path, |w| {
            w.write_all(b"glTF")?;
            for v in [2, total, json.len() as u32] {
                w.write_all(&v.to_le_bytes())?;
            }
            w.write_all(b"JSON")?;
            w.write_all(&json)?;
            w.write_all(&(length as u32).to_le_bytes())?;
            w.write_all(b"BIN\0")?;
            for data in [self.points, self.normals] {
                for &(i, _) in &refs {
                    for v in y_up(data[i as usize]).to_array() {
                        w.write_all(&v.to_le_bytes())?;
                    }
                }
            }
            for &(i, _) in &refs {
                w.write_all(&self.colors[i as usize])?;
            }
            if textured {
                for &(_, i) in &refs {
                    let [u, v] = i.map_or([0.; 2], |j| self.uv[j as usize]);
                    w.write_all(&u.to_le_bytes())?;
                    w.write_all(&(1. - v).to_le_bytes())?;
                }
            }
            for i in indices {
                w.write_all(&i.to_le_bytes())?;
            }
            Ok::<_, io::Error>(())
        })
    }
}
