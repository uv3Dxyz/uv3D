//! Native material exchange. A library file contains the same editable tree
//! as a project. Texture files remain linked, including numbered UDIM sets.
use super::*;
use crate::{
    graph::{Graph, Scene},
    renderer::Workbench,
};
use std::path::Path;

pub(crate) enum Job {
    Export(PathBuf),
    ExportMesh(PathBuf),
    Bake {
        folder: PathBuf,
        size: usize,
        library: Option<PathBuf>,
    },
}

pub(crate) enum ResultFile {
    Material(PathBuf),
    Tiles {
        first: PathBuf,
        count: usize,
        size: usize,
        tile: u32,
    },
}

#[derive(Serialize, Deserialize)]
struct MaterialFile<T> {
    format: String,
    version: u32,
    tree: T,
}

const FORMAT: &str = "uv3d.material";

pub(super) fn pick() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("uv3D material or single-material project", &["uvmat", "uv"])
        .pick_file()
}

fn images(tree: &mut Tree, map: &impl Fn(&Path) -> PathBuf) {
    for n in &mut tree.nodes {
        if let Some(path) = n.image.as_mut() {
            *path = map(path);
        }
        if let Some(group) = n.group.as_mut() {
            images(group, map);
        }
    }
}

fn export_mesh(path: &Path, tree: &Tree, scene: &Scene, settings: Workbench) -> Result<(), String> {
    use crate::{
        graph::{Kind, MeshData, PaintField, Sculpt},
        modeling::surface_map,
    };
    let (mesh, world) = surface_map::evaluated(&scene.parts)?;
    let base = scene.parts[0].material;
    let geometry = Arc::new(surface_map::obj(&scene.parts, &mesh, &world)?);
    let mut graph = Graph::empty();
    let mut id = graph.add(
        Kind::Mesh(Some(MeshData {
            geometry,
            material: base,
            ranges: Default::default(),
        })),
        None,
    );
    graph.rename(id, "Baked geometry");
    if mesh.vertices.iter().any(|v| v.preview[3] != 0) {
        let key = graph.evaluate_node(id).parts[0].key.clone();
        let colors: Vec<_> = mesh.vertices.iter().map(|v| v.preview).collect();
        let mut sculpt = Sculpt::default();
        sculpt.surface_mut(&key).colors = PaintField::from_values(&colors);
        id = graph.add(Kind::Sculpt(sculpt), Some(id));
        graph.rename(id, "Vertex colors");
    }
    id = graph.add(Kind::Material(base), Some(id));
    graph.get_mut(id).unwrap().shader = Some(Arc::new(tree.clone()));
    let mut project = Studio {
        graph,
        selected: vec![id],
        ..Default::default()
    };
    project.camera.frame_material(scene, &mesh, settings);
    project.write_project_copy(path)
}

pub(super) fn load(path: &Path) -> Result<Tree, String> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("uv"))
    {
        let project = Studio::read_project(path)?;
        let mut materials = project
            .graph
            .nodes
            .iter()
            .filter_map(|n| n.shader.as_deref());
        let tree = materials.next().ok_or("Project has no material graph")?;
        if materials.next().is_some() {
            return Err(
                "Choose a project with one material graph or save the desired graph as .uvmat"
                    .into(),
            );
        }
        return Ok(tree.clone());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut mat: MaterialFile<Tree> = serde_json::from_reader(std::io::BufReader::new(file))
        .map_err(|e| format!("Invalid uv3D material. {e}"))?;
    if mat.format != FORMAT || mat.version != 1 {
        return Err("Unsupported uv3D material version".into());
    }
    mat.tree.validate()?;
    let folder = path.parent().unwrap_or(Path::new("."));
    images(&mut mat.tree, &|p| folder.join(p));
    Ok(mat.tree)
}

pub(super) fn save(path: &Path, tree: &Tree) -> Result<(), String> {
    tree.validate()?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut copy = tree.clone();
    images(&mut copy, &|p| {
        p.strip_prefix(folder).unwrap_or(p).to_owned()
    });
    let mat = MaterialFile {
        format: FORMAT.into(),
        version: 1,
        tree: copy,
    };
    files::write_file(path, |w| serde_json::to_writer(w, &mat))
}

impl Job {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Export(_) => "Saving material",
            Self::ExportMesh(_) => "Exporting mesh and material",
            Self::Bake { .. } => "Baking surface with Cycles",
        }
    }

    pub(crate) fn run(
        self,
        tree: &Tree,
        mut scene: Scene,
        graph: &Graph,
        settings: Workbench,
    ) -> Result<ResultFile, String> {
        match self {
            Self::ExportMesh(path) => {
                export_mesh(&path, tree, &scene, settings)?;
                Ok(ResultFile::Material(path))
            }
            Self::Export(path) => {
                save(&path, tree)?;
                Ok(ResultFile::Material(path))
            }
            Self::Bake {
                folder,
                size,
                library,
            } => {
                let tree = Arc::new(match library {
                    Some(path) => load(&path)?,
                    None => {
                        tree.validate()?;
                        tree.clone()
                    }
                });
                for part in &mut scene.parts {
                    part.shader = Some(tree.clone());
                    part.range_shaders =
                        vec![Some(tree.clone()); part.material_ranges.len()].into();
                }
                // Drop the temporary directory on any error so an incomplete
                // bake cannot replace a previous image set.
                let dest = tempfile::Builder::new()
                    .prefix("uv3D-material-")
                    .tempdir_in(folder)
                    .map_err(|e| e.to_string())?;
                let tiles =
                    renderer::cycles::bake::surface(&scene, graph, settings, size, dest.path())?;
                let tile = *tiles
                    .first()
                    .ok_or("No UV coverage in tiles 1001 through 9999")?;
                let first = dest.keep().join(format!("surface.{tile}.png"));
                Ok(ResultFile::Tiles {
                    first,
                    count: tiles.len(),
                    size,
                    tile,
                })
            }
        }
    }
}
