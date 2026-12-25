//! Explicit, immutable frame bakes. A project never authorizes disk cache
//! reads on its own. Attach validates the source and each requested frame.
use super::*;
use crate::{Graph, files, material::Tree};
use process::Frozen;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

const VERSION: u32 = 1;
#[derive(Debug, Serialize, Deserialize)]
struct Index {
    version: u32,
    id: NodeId,
    start: i32,
    signature: (u32, u64),
    frames: Vec<u32>,
}

#[derive(Serialize, Deserialize)]
struct Frame {
    mesh: Arc<Frozen>,
    shader: Option<Arc<Tree>>,
    slots: Arc<[Option<Arc<Tree>>]>,
}

#[derive(Debug)]
pub(crate) struct Attached {
    folder: PathBuf,
    index: Index,
    base: Box<Graph>,
    last: Option<(i32, Part)>,
    pub(crate) hits: usize,
    pub(crate) status: String,
}

// Hash the authored values and timeline data in a canonical frame. Stream the
// serialization so the signature doesn't require a second mesh-sized buffer.
fn signature(graph: &Graph) -> Result<(u32, u64), String> {
    struct Sink(crc32fast::Hasher, u64);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.update(b);
            self.1 += b.len() as u64;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut g = graph.clone();
    g.timeline.frame = 0;
    let mut sink = Sink(crc32fast::Hasher::new(), 0);
    serde_json::to_writer(&mut sink, &g).map_err(|e| e.to_string())?;
    Ok((sink.0.finalize(), sink.1))
}

pub(crate) fn eligible(graph: &Graph, id: NodeId) -> bool {
    graph.get(id).is_some_and(|n| {
        !n.muted
            && matches!(n.kind, Kind::Process(Process::Cache { frozen: None }))
            && n.primary_input().is_some()
    })
}

impl Attached {
    pub(crate) fn attach(graph: &Graph, folder: &Path) -> Result<Self, String> {
        let index: Index = serde_json::from_slice(
            &fs::read(folder.join("index.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if index.version != VERSION
            || index.frames.is_empty()
            || !eligible(graph, index.id)
            || index.signature != signature(graph)?
        {
            return Err("Cache does not match the live graph. Bake a new cache.".into());
        }
        Ok(Self {
            folder: folder.into(),
            index,
            base: Box::new(graph.clone()),
            last: None,
            hits: 0,
            status: "Ready".into(),
        })
    }
    pub(crate) fn label(&self) -> String {
        format!(
            "Node {} · {} frames · {} hits · {}",
            self.index.id,
            self.index.frames.len(),
            self.hits,
            self.status
        )
    }
    pub(crate) fn release(&mut self) {
        self.last = None;
    }
    pub(crate) fn bytes(&self) -> u64 {
        self.last
            .as_ref()
            .map_or(0, |(_, part)| super::budget::part_bytes(part))
    }
    fn read(&self, frame: i32, expected: u32) -> Result<Part, String> {
        let data =
            fs::read(self.folder.join(format!("{frame}.uvframe"))).map_err(|e| e.to_string())?;
        if crc32fast::hash(&data) != expected {
            return Err("Frame checksum failed".into());
        }
        let cached: Frame = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if !(Process::Cache {
            frozen: Some(cached.mesh.clone()),
        })
        .valid()
            || (!cached.slots.is_empty() && cached.slots.len() != cached.mesh.mesh.ranges.len())
        {
            return Err("Invalid frame geometry".into());
        }
        for tree in cached.shader.iter().chain(cached.slots.iter().flatten()) {
            tree.validate()?;
        }
        let m = &cached.mesh.mesh;
        let mut p = Part::new(
            self.index.id,
            self.index.id,
            vec![],
            Primitive::Obj(Some(m.geometry.clone())),
            m.material,
        );
        p.paint = cached.mesh.colors.clone();
        p.material_ranges = m.ranges.clone();
        p.shader = cached.shader;
        p.range_shaders = cached.slots;
        Ok(p)
    }
}

pub(crate) fn sample(graph: &Graph, id: NodeId, owner: NodeId) -> Option<Part> {
    let mut slot = graph.models.disk.borrow_mut();
    let cache = slot.as_mut().filter(|c| c.index.id == id)?;
    let frame = graph.timeline.frame;
    if !graph.same_animation_state(&cache.base) {
        cache.status = "Graph changed · using live input".into();
        cache.last = None;
        return None;
    }
    let Some(&digest) = frame
        .checked_sub(cache.index.start)
        .and_then(|i| cache.index.frames.get(i as usize))
    else {
        cache.status = "Outside baked range · live input".into();
        return None;
    };
    if cache.last.as_ref().is_none_or(|(f, _)| *f != frame) {
        match cache.read(frame, digest) {
            Ok(p) => cache.last = Some((frame, p)),
            Err(e) => {
                cache.status = format!("{e} · live input");
                return None;
            }
        }
    }
    let mut part = cache.last.as_ref()?.1.clone();
    part.owner = owner;
    cache.hits += 1;
    cache.status = format!("Reading frame {frame}");
    Some(part)
}

pub(crate) struct Bake {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicUsize>,
    pub(crate) total: usize,
    worker: Option<std::thread::JoinHandle<Result<PathBuf, String>>>,
}
impl Drop for Bake {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Bake {
    pub(crate) fn start(
        graph: &Graph,
        id: NodeId,
        first: i32,
        last: i32,
        parent: PathBuf,
    ) -> Result<Self, String> {
        if !eligible(graph, id) {
            return Err("Select a connected live Geometry Cache node.".into());
        }
        if first > last || first < -100000 || last > 1000000 {
            return Err("Invalid frame range.".into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicUsize::new(0));
        let flag = stop.clone();
        let progress = done.clone();
        let mut snapshot = graph.clone();
        let worker = std::thread::Builder::new()
            .name("Bake geometry".into())
            .spawn(move || {
                background::set_cancellation(flag.clone());
                let mut index = Index {
                    version: VERSION,
                    id,
                    start: first,
                    signature: signature(&snapshot)?,
                    frames: vec![],
                };
                let dir = tempfile::Builder::new()
                    .prefix("uv3D-cache-")
                    .tempdir_in(parent)
                    .map_err(|e| e.to_string())?;
                for frame in first..=last {
                    if flag.load(Ordering::Relaxed) {
                        return Err("Bake cancelled.".into());
                    }
                    snapshot.seek(frame);
                    let scene = snapshot.evaluate_node(id);
                    if let Some(e) = snapshot.models.error(id, 0) {
                        return Err(e.into());
                    }
                    let [part] = scene.parts.as_slice() else {
                        return Err(format!("No single geometry result at frame {frame}."));
                    };
                    if part.key.source != id {
                        return Err(format!("Missing cache output at frame {frame}."));
                    }
                    let mesh = Frozen::from_part(part).ok_or("Could not flatten geometry.")?;
                    let data = serde_json::to_vec(&Frame {
                        mesh,
                        shader: part.shader.clone(),
                        slots: part.range_shaders.clone(),
                    })
                    .map_err(|e| e.to_string())?;
                    if flag.load(Ordering::Relaxed) {
                        return Err("Bake cancelled.".into());
                    }
                    files::write_binary(&dir.path().join(format!("{frame}.uvframe")), |w| {
                        w.write_all(&data)
                    })?;
                    index.frames.push(crc32fast::hash(&data));
                    progress.fetch_add(1, Ordering::Relaxed);
                }
                files::write_file(&dir.path().join("index.json"), |w| {
                    serde_json::to_writer(w, &index)
                })?;
                if flag.load(Ordering::Relaxed) {
                    return Err("Bake cancelled.".into());
                }
                Ok(dir.keep())
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            done,
            total: (last - first + 1) as usize,
            worker: Some(worker),
        })
    }
    pub(crate) fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }
    pub(crate) fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub(crate) fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.worker
                .take()?
                .join()
                .unwrap_or_else(|_| Err("Cache worker stopped.".into())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn finish(mut bake: Bake) -> Result<PathBuf, String> {
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bake.poll() {
                return result;
            }
            assert!(start.elapsed().as_secs() < 15);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn performance_disk_bake_preserves_frames_invalidates_on_edit_and_checks_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let mut g = Graph::default();
        let id = g.add(Kind::Process(Process::Cache { frozen: None }), Some(3));
        g.seek(1);
        assert!(g.key_node(1, Some("radius"), false));
        g.seek(3);
        if let Kind::Source(Primitive::Tube(t)) = &mut g.get_mut(1).unwrap().kind {
            t.radius = 2.7;
        }
        assert!(g.key_node(1, Some("radius"), false));
        let folder = finish(Bake::start(&g, id, 1, 3, dir.path().to_owned()).unwrap()).unwrap();
        let mut live = g.clone();
        let cache = Attached::attach(&g, &folder).unwrap();
        *g.models.disk.borrow_mut() = Some(cache);
        for f in [1, 2, 3] {
            live.seek(f);
            g.seek(f);
            assert_eq!(g.evaluate_node(id).parts, live.evaluate_node(id).parts);
        }
        assert_eq!(g.models.disk.borrow().as_ref().unwrap().hits, 3);
        let mut saved: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
        saved.normalize_after_load();
        saved.seek(1);
        let cache = Attached::attach(&saved, &folder).unwrap();
        *saved.models.disk.borrow_mut() = Some(cache);
        saved.evaluate_node(id);
        assert_eq!(saved.models.disk.borrow().as_ref().unwrap().hits, 1);
        saved.seek(4);
        assert_eq!(
            saved.evaluate_node(id).parts,
            saved.clone().evaluate_node(id).parts
        );
        assert_eq!(saved.models.disk.borrow().as_ref().unwrap().hits, 1);
        fs::write(folder.join("2.uvframe"), b"broken").unwrap();
        g.seek(2);
        live.seek(2);
        assert_eq!(g.evaluate_node(id).parts, live.evaluate_node(id).parts);
        assert!(
            g.models
                .disk
                .borrow()
                .as_ref()
                .unwrap()
                .status
                .contains("checksum")
        );
        g.seek(1);
        if let Kind::Transform(t) = &mut g.get_mut(2).unwrap().kind {
            t.translation[0] = 4.;
        }
        assert!(Attached::attach(&g, &folder).is_err());
        assert_eq!(g.evaluate_node(id).parts, g.clone().evaluate_node(id).parts);
        assert_eq!(g.models.disk.borrow().as_ref().unwrap().hits, 3);
        assert!(g.trim_caches(0).1 > 0);
        assert_eq!(g.trim_caches(0).0, 0);
    }

    #[test]
    fn performance_cancelled_bake_never_publishes_partial_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut g = Graph::default();
        let id = g.add(Kind::Process(Process::Cache { frozen: None }), Some(3));
        let bake = Bake::start(&g, id, 1, 1000, dir.path().to_owned()).unwrap();
        bake.cancel();
        assert!(finish(bake).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
