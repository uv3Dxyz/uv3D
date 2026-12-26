//! Expensive, non-destructive scan operations. Only immutable inputs cross threads.
use super::*;
use crate::graph::{Graph, MaterialRange, MeshData, PaintField};
use rayon::prelude::*;
use surface_map::{Surface, evaluated};
mod boolean;
pub use boolean::BooleanOp;
mod clean;
mod voxel;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    pub(super) mesh: MeshData,
    pub(super) colors: PaintField<[u8; 4]>,
}

impl Frozen {
    pub(crate) fn from_part(p: &Part) -> Option<Arc<Self>> {
        let Primitive::Obj(Some(geometry)) = &p.shape else {
            return None;
        };
        Some(Arc::new(Self {
            mesh: MeshData {
                geometry: geometry.clone(),
                material: p.material,
                ranges: p.material_ranges.clone(),
            },
            colors: p.paint.clone(),
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Process {
    Analysis,
    Boolean(BooleanOp),
    Repair {
        weld: f32,
        fill: u32,
        winding: bool,
    },
    Decimate {
        ratio: f32,
        error: f32,
        border: bool,
    },
    Voxel {
        resolution: u32,
        smooth: u32,
        solid: bool,
    },
    Unwrap {
        angle: f32,
        size: u32,
        padding: u32,
        distortion: f32,
        retain: bool,
    },
    Cache {
        frozen: Option<Arc<Frozen>>,
    },
    Register {
        iterations: u32,
        trim: f32,
        distance: f32,
        center: bool,
    },
}

impl Process {
    pub const ALL: [Self; 8] = [
        Self::Analysis,
        Self::Boolean(BooleanOp::Difference),
        Self::Repair {
            weld: 0.,
            fill: 0,
            winding: false,
        },
        Self::Decimate {
            ratio: 0.5,
            error: 0.05,
            border: true,
        },
        Self::Voxel {
            resolution: 128,
            smooth: 3,
            solid: true,
        },
        Self::Unwrap {
            angle: 65.,
            size: 2048,
            padding: 4,
            distortion: 4.,
            retain: false,
        },
        Self::Cache { frozen: None },
        Self::Register {
            iterations: 25,
            trim: 0.85,
            distance: 0.,
            center: true,
        },
    ];
    pub fn name(&self) -> &'static str {
        match self {
            Self::Analysis => "Mesh Analysis",
            Self::Boolean(_) => "Boolean",
            Self::Repair { .. } => "Mesh Repair",
            Self::Decimate { .. } => "Decimate",
            Self::Voxel { .. } => "Voxel Remesh",
            Self::Unwrap { .. } => "UV Unwrap",
            Self::Cache { .. } => "Geometry Cache",
            Self::Register { .. } => "Register Scans",
        }
    }
    pub fn defaults(&self) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == self.name())
            .unwrap()
    }
    pub fn inputs(&self) -> usize {
        if matches!(self, Self::Register { .. } | Self::Boolean(_)) {
            2
        } else {
            1
        }
    }
    pub fn pinned(&self) -> bool {
        matches!(self, Self::Cache { frozen: Some(_) })
    }
    pub fn valid(&self) -> bool {
        match *self {
            Self::Analysis | Self::Boolean(_) => true,
            Self::Repair { weld, fill, .. } => weld.is_finite() && weld >= 0. && fill <= 64,
            Self::Decimate { ratio, error, .. } => {
                ratio > 0. && ratio <= 1. && (0.0..=1.).contains(&error)
            }
            Self::Voxel {
                resolution, smooth, ..
            } => (16..=384).contains(&resolution) && smooth <= 16,
            Self::Unwrap {
                angle,
                size,
                padding,
                distortion,
                ..
            } => {
                angle > 0.
                    && angle < 90.
                    && (128..=8192).contains(&size)
                    && padding <= 32
                    && (1.0..=100.).contains(&distortion)
            }
            Self::Cache { ref frozen } => frozen.as_ref().is_none_or(|o| {
                o.mesh.geometry.validate().is_ok()
                    && o.mesh.valid_materials()
                    && o.colors.valid(o.mesh.geometry.topology.vertices, |_| true)
            }),
            Self::Register {
                iterations,
                trim,
                distance,
                ..
            } => {
                (1..=100).contains(&iterations)
                    && trim > 0.
                    && trim <= 1.
                    && distance.is_finite()
                    && distance >= 0.
            }
        }
    }
}

type Output = Result<(Vec<Part>, String), &'static str>;
#[derive(Debug, Clone)]
pub(super) struct ResultCache {
    settings: Process,
    inputs: [Vec<Part>; 2],
    result: Output,
}
pub(super) fn same_input(a: &[Part], b: &[Part]) -> bool {
    same_geometry(a, b)
        && a.iter().zip(b).all(|(p, q)| {
            p.paint == q.paint
                && p.material == q.material
                && p.material_ranges == q.material_ranges
                && p.orientation == q.orientation
        })
}
impl ResultCache {
    pub(super) fn error(&self) -> Option<&'static str> {
        self.result.as_ref().err().copied()
    }
    fn build(id: NodeId, kind: &Kind, a: &[Part], b: &[Part]) -> Self {
        let Kind::Process(s) = kind else {
            unreachable!()
        };
        background::progress(0.02);
        let result = run(id, s, a, b);
        background::progress(1.);
        Self {
            settings: s.clone(),
            inputs: [a.to_vec(), b.to_vec()],
            result,
        }
    }
}
impl ModelCache {
    // Export, baking and reprojection must not solve dense UV charts again.
    // A worker still validates the settings and inputs before using a result.
    pub(crate) fn share_processed_with(&self, other: &mut ModelCache) {
        other
            .processing
            .get_mut()
            .clone_from(&self.processing.borrow());
    }

    pub(crate) fn process(
        &self,
        node: &Node,
        root: NodeId,
        s: &Process,
        parts: &mut Vec<Part>,
        target: &[Part],
    ) {
        let id = node.id;
        if let Process::Cache { frozen: Some(o) } = s {
            self.processing.borrow_mut().remove(&id);
            let mut cached = Part::new(
                root,
                id,
                vec![],
                Primitive::Obj(Some(o.mesh.geometry.clone())),
                o.mesh.material,
            );
            cached.material_ranges = o.mesh.ranges.clone();
            cached.paint = o.colors.clone();
            *parts = vec![cached];
            return;
        }
        let current = self.processing.borrow().get(&id).is_some_and(|c| {
            &c.settings == s && same_input(&c.inputs[0], parts) && same_input(&c.inputs[1], target)
        });
        if !current {
            let cache =
                match self
                    .background
                    .run(id, &node.kind, &[parts, target], None, move |w| {
                        Outcome::Process(Box::new(ResultCache::build(
                            id,
                            &w.kind,
                            &w.meshes[0],
                            &w.meshes[1],
                        )))
                    }) {
                    Outcome::Pending => return,
                    Outcome::Process(c) => *c,
                    Outcome::Local => ResultCache::build(id, &node.kind, parts, target),
                    _ => unreachable!(),
                };
            self.processing.borrow_mut().insert(id, cache);
        }
        if let Ok((out, _)) = &self.processing.borrow()[&id].result {
            // These operations preserve part order. Apply only their changes
            // so a cache hit keeps live materials, including per-range shaders.
            if matches!(s, Process::Analysis | Process::Register { .. }) {
                for (part, processed) in parts.iter_mut().zip(out) {
                    part.owner = root;
                    if matches!(s, Process::Analysis) {
                        part.paint.clone_from(&processed.paint);
                    } else {
                        part.model = processed.model;
                        part.orientation = processed.orientation;
                    }
                }
                return;
            }
            // The geometry cache does not depend on surface wiring. Rebind
            // the current graphs in exactly the slot order used by run().
            let mut shaders = Vec::new();
            if matches!(s, Process::Boolean(_)) {
                shaders.push(parts[0].shader.clone());
            }
            if matches!(s, Process::Cache { .. } | Process::Unwrap { .. }) {
                for src in parts.iter().filter(|p| p.shape.counts().0 > 0) {
                    shaders.push(src.shader.clone());
                    for i in 0..src.material_ranges.len() {
                        shaders.push(src.range_shaders.get(i).cloned().unwrap_or_default());
                    }
                }
            }
            parts.clone_from(out);
            if let [part] = parts.as_mut_slice()
                && shaders.len() == part.material_ranges.len() + 1
            {
                part.shader = shaders.remove(0);
                part.range_shaders = shaders.into();
            }
            for p in parts {
                p.owner = root;
            }
        }
    }
}

fn run(id: NodeId, s: &Process, a: &[Part], b: &[Part]) -> Output {
    if !s.valid() {
        return Err("Invalid mesh operation settings.");
    }
    // An evaluated, untransformed mesh is already an immutable cache entry.
    // Share its buffers with the graph and all undo states.
    if matches!(s, Process::Cache { .. })
        && let [part] = a
        && part.model == glam::Mat4::IDENTITY
        && part.deformations.is_empty()
        && let Primitive::Obj(Some(o)) = &part.shape
    {
        let mut out = Part::new(id, id, vec![], part.shape.clone(), part.material);
        out.material_ranges = part.material_ranges.clone();
        out.paint = part.paint.clone();
        return Ok((
            vec![out],
            format!(
                "{} vertices · {} faces\nShared geometry buffers",
                o.positions.len(),
                o.topology.faces.len()
            ),
        ));
    }
    if let Process::Boolean(op) = *s {
        return boolean::run(id, op, a, b);
    }
    let (mesh, points) = evaluated(a)?;
    background::progress(0.1);
    if background::cancelled() {
        return Err("Processing cancelled.");
    }
    let mut paint = PaintField::default();
    let (obj, report) = match *s {
        Process::Analysis => return clean::analysis(a, &mesh, &points),
        Process::Boolean(_) => unreachable!(),
        Process::Repair {
            weld,
            fill,
            winding,
        } => clean::repair(&mesh, &points, weld, fill, winding)?,
        Process::Decimate {
            ratio,
            error,
            border,
        } => decimate(a, &mesh, &points, ratio, error, border, &mut paint)?,
        Process::Voxel {
            resolution,
            smooth,
            solid,
        } => voxel::remesh(&mesh, &points, resolution, smooth, solid)?,
        Process::Register {
            iterations,
            trim,
            distance,
            center,
        } => return register(a, b, &points, iterations, trim, distance, center),
        Process::Unwrap {
            angle,
            size,
            padding,
            distortion,
            retain,
        } => {
            let mut obj = surface_map::obj(a, &mesh, &points)?;
            let report = unwrap(&mesh, &mut obj, angle, size, padding, distortion, retain)?;
            (obj, report)
        }
        Process::Cache { .. } => {
            let obj = surface_map::obj(a, &mesh, &points)?;
            let bytes = points.len() * 12 + mesh.indices.len() * 4 + mesh.edges.len() * 4;
            (
                obj,
                format!(
                    "Positions, triangles and edges · {:.1} MiB",
                    bytes as f64 / 1048576.
                ),
            )
        }
    };
    let report = format!(
        "{} vertices · {} faces\n{report}",
        obj.positions.len(),
        obj.topology.faces.len()
    );
    let mut part = Part::new(
        id,
        id,
        vec![],
        Primitive::Obj(Some(Arc::new(obj))),
        a[0].material,
    );
    part.paint = paint;
    if matches!(s, Process::Cache { .. } | Process::Unwrap { .. }) {
        let mut ranges = vec![];
        let mut start = 0;
        let has_colors = a.iter().any(|p| !p.paint.empty());
        let mut colors = vec![];
        for src in a {
            let n = src.shape.counts().0;
            if n == 0 {
                continue;
            }
            if start == 0 {
                part.material = src.material;
            } else {
                ranges.push(MaterialRange {
                    start,
                    material: src.material,
                });
            }
            ranges.extend(src.material_ranges.iter().map(|r| MaterialRange {
                start: start + r.start,
                material: r.material,
            }));
            if has_colors {
                colors.extend(src.paint.dense(n as usize));
            }
            start += n;
        }
        part.paint = PaintField::from_values(&colors);
        part.material_ranges = ranges.into();
    }
    Ok((vec![part], report))
}

fn decimate(
    parts: &[Part],
    mesh: &Mesh,
    points: &[Vec3],
    ratio: f32,
    error: f32,
    border: bool,
    paint: &mut PaintField<[u8; 4]>,
) -> Result<(ObjMesh, String), &'static str> {
    if mesh.indices.is_empty() {
        return Err("Decimation requires faces.");
    }
    let (uv, rings) = surface_map::coordinates(parts, mesh);
    let split = (!rings.is_empty()).then(|| surface_map::split_corners(mesh, &rings));
    drop(rings);
    let target = ((mesh.indices.len() / 3) as f32 * ratio).round().max(1.) as usize;
    let options = if border {
        meshopt::SimplifyOptions::LockBorder
    } else {
        meshopt::SimplifyOptions::empty()
    };
    let mut achieved = 0.;
    let result = if let Some(corners) = &split {
        let vertices: Vec<_> = corners
            .vertices
            .iter()
            .map(|&(i, _)| points[i as usize].to_array())
            .collect();
        let coords: Vec<_> = corners
            .vertices
            .iter()
            .map(|&(_, i)| i.map_or([0.; 2], |i| uv[i as usize]))
            .collect();
        let adapter = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&vertices), 12, 0)
            .map_err(|_| "Invalid vertex buffer.")?;
        meshopt::simplify_with_attributes_and_locks(
            &corners.indices,
            &adapter,
            coords.as_flattened(),
            &[0.1, 0.1],
            8,
            &vec![false; vertices.len()],
            target * 3,
            error,
            options,
            Some(&mut achieved),
        )
    } else {
        let vertices: Vec<_> = points.iter().map(|p| p.to_array()).collect();
        let adapter = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&vertices), 12, 0)
            .map_err(|_| "Invalid vertex buffer.")?;
        meshopt::simplify(
            &mesh.indices,
            &adapter,
            target * 3,
            error,
            options,
            Some(&mut achieved),
        )
    };
    if result.is_empty() {
        return Err("The requested reduction removed the whole mesh.");
    }
    let mut positions = Vec::new();
    let mut remap = vec![u32::MAX; points.len()];
    let mut uv_map = vec![u32::MAX; uv.len()];
    let mut compact_uv = vec![];
    let mut tex_faces = vec![];
    let mut faces = Vec::with_capacity(result.len() / 3);
    let keep_colors = parts.iter().any(|p| {
        !p.paint.empty() || !p.material_ranges.is_empty() || p.material != parts[0].material
    });
    let source_colors = keep_colors.then(|| surface_map::colors(parts, mesh));
    let mut colors = vec![];
    for t in result.as_chunks::<3>().0 {
        let mut face = Polygon::new();
        let mut tex = Polygon::new();
        for &v in t {
            let (i, coord) = split.as_ref().map_or((v, None), |c| c.vertices[v as usize]);
            let index = &mut remap[i as usize];
            if *index == u32::MAX {
                *index = positions.len() as u32;
                positions.push(points[i as usize].to_array());
                if let Some(src) = &source_colors {
                    colors.push(src[i as usize]);
                }
            }
            face.push(*index);
            if split.is_some() {
                tex.push(coord.map(|j| {
                    let index = &mut uv_map[j as usize];
                    if *index == u32::MAX {
                        *index = compact_uv.len() as u32;
                        compact_uv.push(uv[j as usize]);
                    }
                    *index
                }));
            }
        }
        faces.push(face);
        if !tex.is_empty() {
            tex_faces.push(tex);
        }
    }
    *paint = PaintField::from_values(&colors);
    Ok((
        ObjMesh::generated(positions, faces, vec![], compact_uv, tex_faces)?,
        format!(
            "{} → {} triangles · {:.3}% error",
            mesh.indices.len() / 3,
            result.len() / 3,
            achieved * 100.
        ),
    ))
}

fn unwrap(
    mesh: &Mesh,
    obj: &mut ObjMesh,
    angle: f32,
    size: u32,
    padding: u32,
    distortion: f32,
    retain: bool,
) -> Result<String, &'static str> {
    if mesh.indices.is_empty() {
        return Err("Unwrapping requires faces.");
    }
    let mut input = uvunwrap::MeshInput::new(&obj.positions, &mesh.indices);
    input.polygons = Some(&mesh.faces.triangle_faces);
    let mut cuts = Vec::new();
    if retain && !obj.uv_faces.is_empty() {
        let mut edges = ahash::HashMap::default();
        for (ring, uv) in obj.topology.faces.iter().zip(&obj.uv_faces) {
            for j in 0..ring.len() {
                let k = (j + 1) % ring.len();
                edges.insert((ring[j], ring[k]), (uv[j], uv[k]));
            }
        }
        cuts.extend(mesh.indices.as_chunks::<3>().0.iter().map(|t|std::array::from_fn(|j|{
            let (a,b)=(t[j],t[(j+1)%3]);
            matches!((edges.get(&(a,b)),edges.get(&(b,a))),(Some(&(x,y)),Some(&(z,w))) if x!=w||y!=z)
        })));
        input.seams = Some(&cuts);
    }
    // Keep sparse factorizations local on scans. Aim for ~16K triangles
    // per chart on a uniformly sampled surface. Flat polygons stay intact.
    let dense = mesh.indices.len() > 3 * 100_000;
    let chart_area = if dense {
        let area: f64 = mesh
            .indices
            .as_chunks::<3>()
            .0
            .par_iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| Vec3::from(obj.positions[i as usize]));
                (b - a).cross(c - a).length() as f64 * 0.5
            })
            .sum();
        (area * 16384.0 / (mesh.indices.len() / 3) as f64) as f32
    } else {
        0.
    };
    let opts = uvunwrap::Options {
        max_chart_area: chart_area,
        packing: if dense {
            uvunwrap::Packing::Fast
        } else {
            uvunwrap::Packing::Shape
        },
        max_chart_angle: angle,
        max_area_distortion: distortion,
        density: uvunwrap::Density::Auto { page_size: size },
        padding,
        ..Default::default()
    };
    let cancelled = background::cancellation();
    let atlas = uvunwrap::generate_with_progress(&[input], &opts, |_| !cancelled())
        .map_err(|_| "Could not build a UV atlas. Check for degenerate faces or reduce padding.")?;
    let output = &atlas.meshes[0];
    let mut uv_faces: Vec<Polygon<Option<u32>>> = obj
        .topology
        .faces
        .iter()
        .map(|f| std::iter::repeat_n(None, f.len()).collect())
        .collect();
    for (&face, tri) in mesh
        .faces
        .triangle_faces
        .iter()
        .zip(output.indices.as_chunks::<3>().0)
    {
        let ring = &obj.topology.faces[face as usize];
        for &idx in tri {
            let v = &output.vertices[idx as usize];
            if let Some(j) = ring.iter().position(|&i| i == v.xref) {
                uv_faces[face as usize][j] = Some(idx);
            }
        }
    }
    obj.uv = output
        .vertices
        .iter()
        .map(|v| {
            let page = v.page.unwrap_or(0);
            [
                v.uv[0] + (page % 10) as f32,
                v.uv[1] * atlas.height as f32 / atlas.width as f32 + (page / 10) as f32,
            ]
        })
        .collect();
    obj.uv_faces = uv_faces;
    obj.validate()?;
    Ok(format!(
        "{} charts · {} tiles · {:.1}% utilization",
        atlas.chart_count,
        atlas.page_count,
        atlas.utilization * 100.
    ))
}

fn register(
    a: &[Part],
    b: &[Part],
    points: &[Vec3],
    iterations: u32,
    trim: f32,
    distance: f32,
    center: bool,
) -> Output {
    let reference = Surface::new(b)?;
    let centroid = |p: &[Vec3]| {
        (p.iter().map(|v| v.as_dvec3()).sum::<glam::DVec3>() / p.len() as f64).as_vec3()
    };
    let mut transform = glam::Mat4::IDENTITY;
    if center {
        transform = glam::Mat4::from_translation(centroid(&reference.points) - centroid(points));
    }
    let samples: Vec<_> = points
        .iter()
        .step_by(points.len().div_ceil(16384))
        .copied()
        .collect();
    let mut report = String::new();
    let mut prev = f32::INFINITY;
    for it in 1..=iterations {
        background::progress(0.1 + 0.9 * it as f32 / iterations as f32);
        if background::cancelled() {
            return Err("Registration cancelled.");
        }
        let mut pairs: Vec<_> = samples
            .par_iter()
            .filter_map(|&p| {
                let p = transform.transform_point3(p);
                let q = reference.closest(p)?.point(&reference);
                (distance == 0. || p.distance(q) <= distance).then_some([p, q])
            })
            .collect();
        if pairs.len() < 3 {
            return Err(
                "Too few correspondences. Increase the search distance or align the scans first.",
            );
        }
        let keep = ((pairs.len() as f32 * trim).round() as usize).max(3);
        if keep < pairs.len() {
            pairs.select_nth_unstable_by(keep, |[a, b], [c, d]| {
                a.distance_squared(*b).total_cmp(&c.distance_squared(*d))
            });
            pairs.truncate(keep);
        }
        let rms = (pairs
            .iter()
            .map(|[a, b]| a.distance_squared(*b))
            .sum::<f32>()
            / pairs.len() as f32)
            .sqrt();
        report = format!("{it} iterations · {} pairs · RMS {rms:.6}", pairs.len());
        if rms <= 1e-8 || (prev - rms).abs() < rms * 1e-5 {
            break;
        }
        prev = rms;
        transform = RigidAlignment::local_transform(&pairs)
            .ok_or("Rigid fit requires non-collinear points.")?
            * transform;
    }
    let mut out = a.to_vec();
    for p in &mut out {
        p.model = transform * p.model;
        p.orientation = glam::Quat::from_mat4(&transform) * p.orientation;
    }
    Ok((out, report))
}

pub(crate) fn properties(ui: &mut eframe::egui::Ui, graph: &mut Graph, id: NodeId) {
    use eframe::egui::Slider;
    let (report, capture) = graph.models.preview(|| {
        graph.evaluate_node(id);
        if graph.models.preview_incomplete() {
            return ("Computing…".to_string(), None);
        }
        graph
            .models
            .processing
            .borrow()
            .get(&id)
            .map(|c| match &c.result {
                Ok((out, msg)) => (msg.clone(), out.first().and_then(Frozen::from_part)),
                Err(msg) => (msg.to_string(), None),
            })
            .unwrap_or_default()
    });
    let Kind::Process(s) = &mut graph.get_mut(id).unwrap().kind else {
        return;
    };
    ui.strong(s.name());
    match s {
        Process::Boolean(op) => {
            ui.label("Operation");
            ui.horizontal_wrapped(|ui| {
                for choice in [
                    BooleanOp::Difference,
                    BooleanOp::Union,
                    BooleanOp::Intersection,
                ] {
                    ui.selectable_value(op, choice, choice.name());
                }
            });
            ui.small(match op {
                BooleanOp::Difference => "Cut mesh B out of mesh A.",
                BooleanOp::Union => "Combine the volumes of A and B.",
                BooleanOp::Intersection => "Keep only the volume shared by A and B.",
            });
            ui.small("Use closed meshes. The result uses material A and new triangles without UVs or paint.");
        }
        Process::Analysis => {
            ui.label("Orange · boundary\nRed · non-manifold or degenerate\nViolet · flipped winding\nBlue · isolated");
        }
        Process::Repair {
            weld,
            fill,
            winding,
        } => {
            ui.checkbox(winding, "Make face winding consistent");
            ui.add(
                Slider::new(weld, 0.0..=1.)
                    .logarithmic(true)
                    .text("Weld distance"),
            );
            ui.add(Slider::new(fill, 0..=64).text("Max hole edges"));
            ui.small("Zero weld distance merges exact duplicates. Set hole size to zero to leave boundaries open.");
        }
        Process::Decimate {
            ratio,
            error,
            border,
        } => {
            ui.add(Slider::new(ratio, 0.001..=1.).text("Keep ratio"));
            ui.add(
                Slider::new(error, 0.0..=1.)
                    .logarithmic(true)
                    .text("Max relative error"),
            );
            ui.checkbox(border, "Lock open boundaries");
            ui.small("Preserves surviving vertex colors and UV seams. The error limit and boundaries can prevent reaching the exact ratio.");
        }
        Process::Voxel {
            resolution,
            smooth,
            solid,
        } => {
            ui.add(Slider::new(resolution, 16..=384).text("Longest axis"));
            ui.add(Slider::new(smooth, 0..=16).text("Smooth passes"));
            ui.checkbox(solid, "Fill enclosed volume");
        }
        Process::Unwrap {
            angle,
            size,
            padding,
            distortion,
            retain,
        } => {
            ui.add(Slider::new(angle, 5.0..=89.).text("Chart angle °"));
            ui.add(Slider::new(distortion, 1.0..=12.).text("Area distortion"));
            ui.add(Slider::new(size, 128..=8192).text("Tile pixels"));
            ui.add(Slider::new(padding, 0..=32).text("Padding px"));
            ui.checkbox(retain, "Respect existing UV seams");
            ui.small("Overflow islands use additional UDIM tiles.");
        }
        Process::Cache { frozen } => {
            ui.weak("To bake a frame or timeline to disk, select this node and open Performance Profiler in the View menu.");
            if frozen.is_some() {
                ui.label("Frozen · upstream evaluation bypassed");
                if ui.button("Resume live input").clicked() {
                    *frozen = None;
                }
            } else if ui
                .add_enabled(
                    capture.is_some(),
                    eframe::egui::Button::new("Freeze geometry"),
                )
                .clicked()
            {
                *frozen = capture;
            }
            ui.small(
                "Freezing stores evaluated geometry, UVs, colors and materials in the project.",
            );
        }
        Process::Register {
            iterations,
            trim,
            distance,
            center,
        } => {
            ui.label("Moving mesh → fixed reference");
            ui.checkbox(center, "Align centroids first");
            ui.add(Slider::new(iterations, 1..=100).text("Iterations"));
            ui.add(Slider::new(trim, 0.1..=1.).text("Inlier fraction"));
            ui.add(
                Slider::new(distance, 0.0..=10.)
                    .logarithmic(true)
                    .text("Max distance"),
            );
            ui.small("Zero distance allows any match. Use Soft Alignment afterwards for local adjustments.");
        }
    }
    if matches!(s, Process::Voxel { .. } | Process::Repair { .. }) {
        ui.small("Creates new topology without UVs or paint. Transfer detail from the original after processing.");
    }
    if !report.is_empty() {
        ui.separator();
        ui.label(report);
    }
}
