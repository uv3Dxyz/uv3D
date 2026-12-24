//! Compile only the active Surface branches. The per-part table precedes
//! socket defaults, so instances can share code and have separate bounds.
use super::*;
use crate::{
    geometry::Mesh,
    graph::Scene,
    renderer::{
        Workbench,
        texture::Image,
        workbench::{Colors, Engine, Lighting},
    },
    viewport::MeshCache,
};
use std::sync::{OnceLock, Weak};
mod compile;
mod fields;
mod rays;
pub(super) use super::uniform::inspect as text_result;

pub(super) fn usage(spec: &Spec) -> &'static str {
    if interfaces::output(&spec.id) {
        return "Select Preview output in the inspector";
    }
    if uniform::handles(&spec.id) {
        return "Uniform text or menu value · Inspect the result before rendering";
    }
    match spec.id.as_str() {
        "NodeFrame" => "Organize and move nodes together",
        "ShaderNodeGroup" => "Open the group to edit its inner graph",
        "ShaderNodeScript" => "Native expression editor",
        "ShaderNodeTexIES" => "Requires a Type C IES light profile",
        "ShaderNodeParticleInfo"
        | "ShaderNodePointInfo"
        | "ShaderNodeHairInfo"
        | "ShaderNodeUVAlongStroke" => "Mesh preview uses the available geometry and UVs",
        "ShaderNodeBsdfRayPortal" | "ShaderNodeRaycast" => {
            "Triangle intersections against visible meshes"
        }
        "ShaderNodeBevel" => "Screen-space preview",
        "GeometryNodeRepeatInput"
        | "GeometryNodeRepeatOutput"
        | "NodeClosureInput"
        | "NodeClosureOutput"
        | "NodeEvaluateClosure" => "Use inside a paired zone",
        "NodeCombineBundle" | "NodeJoinBundle" | "NodeSeparateBundle" => {
            "Connect A–D through a bundle"
        }
        _ => "Native material preview",
    }
}

pub(crate) const MAX_IMAGES: usize = 8;
type Map = (PathBuf, bool);
type Loading = OnceLock<Result<Arc<Image>, String>>;

#[derive(Clone, Default)]
pub(crate) struct Program {
    pub proxies: bool,
    rays: bool,
    pub wire: bool,
    pub screen: bool,
    pub animated: bool,
    pub(crate) attributes: Vec<String>,
    pub source: Arc<str>,
    pub values: Vec<[f32; 4]>,
    maps: Vec<Map>,
    uv: bool,
    warning: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Frame {
    pub time: crate::timeline::ShaderTime,
    pub program: Arc<Program>,
    pub images: Vec<Option<Arc<Image>>>,
    pub has_uv: bool,
}

#[derive(Default)]
pub(crate) struct Cache {
    acceleration: Option<rays::Acceleration>,
    channels: Option<fields::Channels>,
    trace: Option<(Weak<Mesh>, Arc<Program>)>,
    mesh: Weak<Mesh>,
    bounds: Vec<[f32; 4]>,
    trees: Vec<Option<Arc<Tree>>>,
    result: Option<Result<Arc<Program>, String>>,
    loading: Vec<Arc<Loading>>,
    revision: u64,
}

fn image_id(map: &Map) -> egui::Id {
    egui::Id::unique(("material PNG", map))
}
const RELOAD: &str = "material image revision";
pub(crate) fn revision(ctx: &egui::Context) -> u64 {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique(RELOAD)))
        .unwrap_or_default()
}
pub(super) fn reload(ctx: &egui::Context, path: &std::path::Path, tiled: bool) {
    ctx.data_mut(|d| {
        d.remove::<Weak<Loading>>(image_id(&(path.to_owned(), tiled)));
        *d.get_temp_mut_or_default::<u64>(egui::Id::unique(RELOAD)) += 1;
    });
}

fn image(ctx: &egui::Context, map: &Map) -> Arc<Loading> {
    let id = image_id(map);
    if let Some(task) = ctx
        .data(|d| d.get_temp::<Weak<Loading>>(id))
        .and_then(|w| w.upgrade())
    {
        return task;
    }
    let task = Arc::new(OnceLock::new());
    ctx.data_mut(|d| d.insert_temp(id, Arc::downgrade(&task)));
    let (path, tiled) = map.clone();
    let wake = ctx.clone();
    let target = task.clone();
    std::thread::spawn(move || {
        let result = if tiled {
            Image::udim(&path)
        } else {
            Image::load(&path)
        };
        let _ = target.set(result);
        wake.request_repaint();
    });
    task
}

fn mesh_bounds(scene: &Scene, source: &Mesh) -> Vec<[f32; 4]> {
    let mut boxes = vec![
        (
            glam::Vec3::splat(f32::INFINITY),
            glam::Vec3::splat(f32::NEG_INFINITY)
        );
        scene.parts.len()
    ];
    for v in &source.vertices {
        let (lo, hi) = &mut boxes[v.part as usize];
        let p = glam::Vec3::from(v.position);
        *lo = lo.min(p);
        *hi = hi.max(p);
    }
    let mut bounds = Vec::with_capacity(scene.parts.len() * 2);
    for (lo, hi) in boxes {
        let (lo, hi) = if lo.is_finite() {
            (lo, hi)
        } else {
            (glam::Vec3::ZERO, glam::Vec3::ONE)
        };
        bounds.push(lo.extend(0.).to_array());
        bounds.push((hi - lo).extend(0.).to_array());
    }
    bounds
}

impl Cache {
    fn program(&mut self, scene: &Scene, source: &Arc<Mesh>) -> Result<Arc<Program>, String> {
        let changed =
            self.mesh.as_ptr() != Arc::as_ptr(source) || self.bounds.len() != scene.parts.len() * 2;
        // The renderer uploads every part first, then any additional ranges.
        let slots =
            scene
                .parts
                .iter()
                .map(|p| p.shader.as_ref())
                .chain(scene.parts.iter().flat_map(|p| {
                    (0..p.material_ranges.len())
                        .map(|i| p.range_shaders.get(i).and_then(Option::as_ref))
                }));
        if !changed
            && self
                .trees
                .iter()
                .map(|a| a.as_ref().map(Arc::as_ptr))
                .eq(slots.clone().map(|a| a.map(Arc::as_ptr)))
            && let Some(old) = &self.result
        {
            return old.clone();
        }
        if changed {
            self.mesh = Arc::downgrade(source);
            self.bounds = mesh_bounds(scene, source);
        }
        self.trees = slots.map(|slot| slot.cloned()).collect();
        let mut distinct: Vec<&Tree> = Vec::new();
        let mut values = self.bounds.clone();
        for (i, part) in scene.parts.iter().enumerate() {
            for _ in part.material_ranges.iter() {
                values.extend_from_within(i * 2..i * 2 + 2);
            }
        }
        for (i, t) in self.trees.iter().enumerate() {
            if let Some(tree) = t {
                let id = distinct
                    .iter()
                    .position(|s| std::ptr::eq(*s, tree.as_ref()))
                    .unwrap_or_else(|| {
                        distinct.push(tree);
                        distinct.len() - 1
                    });
                values[i * 2][3] = (id + 1) as f32;
            }
        }
        let previous = self
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|p| &p.source);
        let result = compile::build(values, &distinct, previous).map(Arc::new);
        self.result = Some(result.clone());
        result
    }
}

impl MeshCache {
    pub(crate) fn material(
        &mut self,
        ctx: &egui::Context,
        scene: &Scene,
        source: Arc<Mesh>,
        wb: Workbench,
        graph: Option<&crate::graph::Graph>,
    ) -> (Arc<Mesh>, Option<Frame>, Option<String>) {
        if !wb.nodes
            || wb.colors != Colors::Material
            || (wb.lighting == Lighting::Wireframe && wb.engine == Engine::Workbench)
        {
            return (source, None, None);
        }
        if !scene
            .parts
            .iter()
            .any(|p| p.shader.is_some() || p.range_shaders.iter().any(Option::is_some))
        {
            self.nodes = Cache::default();
            return (source, None, None);
        }
        let old = self
            .nodes
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned();
        let program = match self.nodes.program(scene, &source) {
            Ok(p) => p,
            Err(e) => return (source, None, Some(e)),
        };
        let revision = ctx
            .data(|d| d.get_temp::<u64>(egui::Id::unique(RELOAD)))
            .unwrap_or_default();
        if revision != self.nodes.revision || old.is_none_or(|p| p.maps != program.maps) {
            self.nodes.loading = program.maps.iter().map(|m| image(ctx, m)).collect();
            self.nodes.revision = revision;
        }
        let mut warning = program.warning.clone();
        let images = self
            .nodes
            .loading
            .iter()
            .map(|task| match task.get() {
                Some(Ok(img)) => Some(img.clone()),
                Some(Err(e)) => {
                    warning = Some(format!("PNG preview · {e}"));
                    None
                }
                None => {
                    warning.get_or_insert_with(|| "Loading material textures…".into());
                    None
                }
            })
            .collect();
        let proxies=scene.parts.iter().any(|p|p.shader.is_some() && (p.spline.is_some()||
            matches!(&p.shape,crate::geometry::Primitive::Obj(Some(data)) if data.topology.edges.is_empty())));
        let (mesh, has_uv) = if program.uv {
            match self.textured(scene, &source) {
                Ok(mapped) => (mapped, true),
                Err(_) => {
                    if !proxies {
                        warning
                            .get_or_insert_with(|| "No UVs · Using generated coordinates".into());
                    }
                    (source.clone(), false)
                }
            }
        } else {
            (source.clone(), false)
        };
        let header = program.values.len().saturating_sub(1);
        let (mesh, program) = if proxies || program.wire || !program.attributes.is_empty() {
            let visible = self.visible(mesh.clone());
            match self
                .nodes
                .channels(scene, graph, &source, visible, &program)
            {
                Ok(pair) => pair,
                Err(e) => return (mesh, None, Some(e)),
            }
        } else {
            self.nodes.channels = None;
            (mesh, program)
        };
        let program = if program.rays {
            let visible = self.visible(mesh.clone());
            self.nodes.accelerate(scene, &visible, &program, header)
        } else {
            self.nodes.acceleration = None;
            program
        };
        warning = warning.or_else(|| program.warning.clone());
        if program.values.len() > 8 * 1024 * 1024 {
            return (
                mesh,
                None,
                Some("Material exceeds the 128 MiB shader data limit".into()),
            );
        }
        (
            mesh,
            Some(Frame {
                time: graph.map_or_else(Default::default, |g| g.timeline.into()),
                program,
                images,
                has_uv: has_uv || proxies,
            }),
            warning,
        )
    }
}

// Cycles uses the same corner expansion, edge interpolation, strand sweep
// and point splats. No raster shader or texture upload is needed.
#[derive(Default)]
pub(crate) struct CyclesChannels {
    pub time: crate::timeline::ShaderTime,
    pub uv: bool,
    pub fields: Option<Arc<Program>>,
    pub warning: Option<String>,
}

fn named_fields(tree: &Tree, names: &mut Vec<String>, graph: &crate::graph::Graph) {
    if let Some((output, _)) = cycles::active_output(tree) {
        collect_fields(tree, output, names, graph);
    }
}

fn collect_fields(
    tree: &Tree,
    output: usize,
    names: &mut Vec<String>,
    graph: &crate::graph::Graph,
) {
    if !tree.nodes.iter().any(|n| {
        n.group.is_some()
            || matches!(
                n.id.as_str(),
                "ShaderNodeAttribute" | "ShaderNodeVertexColor" | "ShaderNodeVolumeInfo"
            )
    }) {
        return;
    }
    let mut pending = vec![output];
    let mut seen = HashSet::new();
    while let Some(index) = pending.pop() {
        if !seen.insert(index) {
            continue;
        }
        let n = &tree.nodes[index];
        pending.extend(tree.links.iter().filter(|l| l.to == index).map(|l| l.from));
        if n.id == "GeometryNodeRepeatOutput" {
            pending.extend(tree.partner(index, "GeometryNodeRepeat"));
        }
    }
    for (index, n) in tree
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| seen.contains(i))
    {
        if let Some(group) = n.group.as_deref() {
            collect_fields(group, 1, names, graph);
        }
        let name = match n.id.as_str() {
            "ShaderNodeAttribute" if n.mode("attribute_type") == "GEOMETRY" => {
                n.mode("attribute_name")
            }
            "ShaderNodeVertexColor" => n.mode("layer_name"),
            "ShaderNodeVolumeInfo" => {
                for port in tree
                    .links
                    .iter()
                    .filter(|l| l.from == index && seen.contains(&l.to))
                {
                    let name = port.output.to_ascii_lowercase();
                    if !names.contains(&name)
                        && graph.nodes.iter().any(|n| n.name == name && n.attribute())
                    {
                        names.push(name);
                    }
                }
                continue;
            }
            _ => continue,
        };
        if !matches!(
            name,
            "" | "color"
                | "Color"
                | "Col"
                | "paint"
                | "position"
                | "normal"
                | "generated"
                | "uv"
                | "UVMap"
                | "material_index"
        ) && !names.iter().any(|k| k == name)
        {
            names.push(name.to_owned());
        }
    }
}
impl MeshCache {
    pub(crate) fn cycles_mesh(
        &mut self,
        scene: &Scene,
        source: Arc<Mesh>,
        graph: &crate::graph::Graph,
    ) -> (Arc<Mesh>, CyclesChannels) {
        let textured = self.textured(scene, &source).ok();
        let mut data = CyclesChannels {
            time: graph.timeline.into(),
            uv: textured.is_some(),
            ..Default::default()
        };
        let mesh = self.visible(textured.unwrap_or_else(|| source.clone()));
        let mut names = vec![];
        let mut proxies = false;
        for p in &scene.parts {
            if let Some(t) = &p.shader {
                proxies |= p.spline.is_some()
                    || matches!(&p.shape,crate::geometry::Primitive::Obj(Some(obj)) if obj.topology.edges.is_empty());
                named_fields(t, &mut names, graph);
            }
            for t in p.range_shaders.iter().flatten() {
                named_fields(t, &mut names, graph);
            }
        }
        if !proxies && names.is_empty() {
            return (mesh, data);
        }
        if names.len() > 64 {
            data.warning = Some("Cycles supports 64 named fields per scene".into());
            return (mesh, data);
        }
        let cache = &mut self.nodes;
        if cache
            .trace
            .as_ref()
            .is_none_or(|(m, p)| m.as_ptr() != Arc::as_ptr(&mesh) || p.attributes != names)
        {
            cache.trace = Some((
                Arc::downgrade(&mesh),
                Arc::new(Program {
                    values: mesh_bounds(scene, &source),
                    attributes: names,
                    ..Default::default()
                }),
            ));
        }
        let input = cache.trace.as_ref().unwrap().1.clone();
        match cache.channels(scene, Some(graph), &source, mesh.clone(), &input) {
            Ok((expanded, prepared)) => {
                data.warning = prepared.warning.clone();
                data.fields = Some(prepared);
                (expanded, data)
            }
            Err(msg) => {
                data.warning = Some(msg);
                (mesh, data)
            }
        }
    }
}
