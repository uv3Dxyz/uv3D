//! Native Cycles host. One session runs at a time, independent of the UI.
//! Keep the library loaded while its worker threads and global caches exist.
use super::{Mesh, Primitive, Scene, Workbench};
use crate::{graph::Material, material};
use eframe::egui;
use glam::Vec3;
pub(crate) mod bake;
#[cfg(any(feature = "cycles", test))]
mod bundle;
mod device;
mod geometry;
mod shaders;
use std::{
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Camera {
    pub matrix: [f32; 12],
    pub height: f32,
    pub ortho: bool,
}

#[derive(Clone, PartialEq)]
struct Surface {
    base: Material,
    proxy: material::cycles::Proxy,
    tree: Option<Arc<material::Tree>>,
}

pub(crate) struct Frame {
    time: crate::timeline::ShaderTime,
    pub size: [usize; 2],
    pub settings: Workbench,
    camera: Camera,
    revision: u64,
    mesh: Arc<Mesh>,
    fields: Option<Arc<material::native::Program>>,
    has_uv: bool,
    parts: Vec<Instance>,
    surfaces: Vec<Surface>,
}

impl PartialEq for Frame {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.time == other.time
            && self.settings == other.settings
            && self.camera == other.camera
            && self.revision == other.revision
            && self.has_uv == other.has_uv
            && self.fields.as_ref().map(Arc::as_ptr) == other.fields.as_ref().map(Arc::as_ptr)
            && Arc::ptr_eq(&self.mesh, &other.mesh)
            && self.parts == other.parts
            && self.surfaces == other.surfaces
    }
}

impl Frame {
    pub fn new(
        scene: &Scene,
        mesh: Arc<Mesh>,
        has_uv: bool,
        camera: Camera,
        settings: Workbench,
        size: [usize; 2],
        revision: u64,
    ) -> Self {
        // Match material_part numbering in the raster renderer, including
        // per-island material slots preserved by Join Mesh.
        let mut surfaces = Vec::new();
        for p in &scene.parts {
            let mut base = p.material;
            base.smooth &= !matches!(p.shape, Primitive::Cube { .. });
            surfaces.push(Surface {
                base,
                proxy: if p.spline.is_some() {
                    material::cycles::Proxy::Strand(0.)
                } else if matches!(&p.shape, Primitive::Obj(Some(obj)) if obj.topology.edges.is_empty()) {
                    material::cycles::Proxy::Point(0.)
                } else {
                    material::cycles::Proxy::Mesh
                },
                tree: p.shader.clone(),
            });
        }
        for p in &scene.parts {
            for (i, range) in p.material_ranges.iter().enumerate() {
                surfaces.push(Surface {
                    base: range.material,
                    proxy: material::cycles::Proxy::Mesh,
                    tree: p.range_shaders.get(i).cloned().flatten(),
                });
            }
        }
        Self {
            time: Default::default(),
            size,
            settings,
            camera,
            revision,
            mesh,
            fields: None,
            has_uv,
            surfaces,
            parts: scene
                .parts
                .iter()
                .map(|p| {
                    let matrix = p.model.transpose().to_cols_array();
                    let id = p.key.slots.iter().fold(p.key.source as u32, |seed, &i| {
                        seed.wrapping_mul(31).wrapping_add(i as u32)
                    });
                    Instance {
                        matrix: matrix[..12].try_into().unwrap(),
                        color: p.material.color.map(egui::ecolor::linear_f32_from_gamma_u8),
                        random_id: id.wrapping_mul(0x9e3779b9),
                    }
                })
                .collect(),
        }
    }

    pub fn with_time(mut self, time: crate::timeline::ShaderTime) -> Self {
        if self.settings.nodes
            && self
                .surfaces
                .iter()
                .any(|s| s.tree.as_ref().is_some_and(|t| t.uses_time()))
        {
            self.time = time;
        }
        self
    }

    pub fn with_fields(mut self, fields: Option<Arc<material::native::Program>>) -> Self {
        if let Some(program) = &fields {
            for (i, s) in self.surfaces.iter_mut().take(self.parts.len()).enumerate() {
                use material::cycles::Proxy;
                let extent = program.values[2 * i + 1][3];
                match &mut s.proxy {
                    Proxy::Strand(size) | Proxy::Point(size) => *size = extent,
                    Proxy::Mesh => {}
                }
            }
        }
        self.fields = fields;
        self
    }
}

// ABI v6. Rust owns every allocation until the SDK returns.
#[repr(C)]
struct Slice<T> {
    data: *const T,
    len: usize,
}

impl<T> Slice<T> {
    fn of(slice: &[T]) -> Self {
        Self {
            data: slice.as_ptr(),
            len: slice.len(),
        }
    }
}
#[derive(Clone, PartialEq)]
#[repr(C)]
struct Instance {
    matrix: [f32; 12],
    color: [f32; 3],
    random_id: u32,
}
#[repr(C)]
struct Bake {
    part: i32,
    primitive: *const f32,
    differential: *const f32,
}
#[repr(C)]
struct Request {
    width: i32,
    height: i32,
    samples: u32,
    bounces: u32,
    backend: u32,
    ortho: u32,
    camera: [f32; 12],
    view_height: f32,
    sun: [f32; 3],
    energy: f32,
    ordinal: i32,
    parts: i32,
    fields: Slice<*const c_char>,
    channels: *const f32,
    part: *const Instance,
    vertex: *const geometry::Vertex,
    shapes: *const geometry::Shape,
    shaders: Slice<shaders::Graph>,
    root: *const c_char,
    bake: *const Bake,
    user: *const Output,
    update: unsafe extern "C" fn(*const Output, *const f32, i32) -> i32,
}

type Render = unsafe extern "C" fn(*const Request, *mut c_char, usize) -> i32;
struct Engine {
    _library: libloading::Library,
    render: Render,
    probe: device::Probe,
    directory: PathBuf,
    root: CString,
}

#[cfg(feature = "cycles")]
fn library_dir() -> Result<PathBuf, String> {
    bundle::runtime().map_err(|e| format!("Could not prepare the built-in Cycles runtime. {e}"))
}

#[cfg(not(feature = "cycles"))]
fn library_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().unwrap().join("cycles");
    #[cfg(debug_assertions)]
    if !dir.is_dir() {
        return Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/cycles-runtime"));
    }
    Ok(dir)
}

impl Engine {
    fn load() -> Result<Self, String> {
        let dir = library_dir()?;
        let path = dir.join(libloading::library_filename("uv3d_cycles"));
        // Only load the bundled, versioned bridge, never a project path or
        // the current working directory. Resolve its private DLLs beside it.
        let library: libloading::Library = unsafe {
            #[cfg(windows)]
            {
                libloading::os::windows::Library::load_with_flags(&path, 0x100 | 0x800)
                    .map(Into::into)
            }
            #[cfg(not(windows))]
            {
                libloading::Library::new(&path)
            }
        }
        .map_err(|e| format!("Could not load Cycles from {}. {e}", dir.display()))?;
        let render = unsafe {
            *library
                .get::<Render>(b"uv3d_cycles_render_v6\0")
                .map_err(|_| {
                    "Incompatible Cycles runtime. This version of uv3D requires the v6 SDK binding."
                        .to_owned()
                })?
        };
        Ok(Self {
            // SAFETY: the matching v6 library owns both symbols and stays loaded.
            probe: unsafe {
                *library
                    .get::<device::Probe>(b"uv3d_cycles_probe_v6\0")
                    .map_err(|e| e.to_string())?
            },
            directory: dir.clone(),
            _library: library,
            render,
            root: CString::new(dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?,
        })
    }
}

#[derive(Default)]
pub(crate) struct Progress {
    pub active: Option<device::Active>,
    pub pixels: Option<Arc<[u8]>>,
    pub linear: Option<image::Rgba32FImage>,
    pub samples: u32,
    pub finished: bool,
    pub animated: bool,
    pub message: Option<String>,
}

pub(crate) struct Output {
    pub cancel: AtomicBool,
    pub progress: Mutex<Progress>,
    size: [usize; 2],
    exposure: f32,
    background: [f32; 3],
    bake: bool,
    final_alpha: Option<bool>,
}

impl Output {
    pub fn new(frame: &Frame) -> Self {
        Self {
            cancel: false.into(),
            progress: Mutex::default(),
            size: frame.size,
            exposure: frame.settings.exposure.exp2(),
            bake: false,
            final_alpha: None,
            background: (if frame.settings.custom_background {
                frame.settings.background
            } else {
                [41, 44, 53]
            })
            .map(egui::ecolor::linear_f32_from_gamma_u8),
        }
    }
    pub fn start(frame: &Arc<Frame>) -> Arc<Self> {
        Self::start_job(frame, None)
    }
    pub fn start_job(frame: &Arc<Frame>, final_alpha: Option<bool>) -> Arc<Self> {
        // Queue weak requests on one worker. A hidden panel or rapid sequence
        // of edits must not pin old meshes while another panel is tracing.
        type Task = (Weak<Frame>, Weak<Output>);
        static WORKER: OnceLock<Result<mpsc::Sender<Task>, String>> = OnceLock::new();
        let worker = WORKER.get_or_init(|| {
            let (send, recv) = mpsc::channel::<Task>();
            std::thread::Builder::new()
                .name("Cycles".into())
                .spawn(move || {
                    for (frame, out) in recv {
                        let (Some(frame), Some(active)) = (frame.upgrade(), out.upgrade()) else {
                            continue;
                        };
                        let result = std::panic::catch_unwind(|| active.render(&frame))
                            .unwrap_or_else(|_| Err("Failed to prepare Cycles scene".into()));
                        let mut state = active.progress.lock().unwrap();
                        state.finished = true;
                        if let Err(e) = result {
                            state.message = Some(e);
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(send)
        });
        let mut out = Self::new(frame);
        out.final_alpha = final_alpha;
        let out = Arc::new(out);
        let queued = worker.as_ref().map_err(Clone::clone).and_then(|tx| {
            tx.send((Arc::downgrade(frame), Arc::downgrade(&out)))
                .map_err(|e| e.to_string())
        });
        if let Err(message) = queued {
            let mut state = out.progress.lock().unwrap();
            state.message = Some(message);
            state.finished = true;
        }
        out
    }

    fn render(&self, frame: &Frame) -> Result<(), String> {
        self.render_pass(frame, None)
    }

    fn render_pass(&self, frame: &Frame, bake: Option<&Bake>) -> Result<(), String> {
        static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();
        static SESSION: Mutex<()> = Mutex::new(());
        let _guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if self.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let engine = ENGINE
            .get_or_init(Engine::load)
            .as_ref()
            .map_err(Clone::clone)?;
        let wb = frame.settings;
        let [w, h] = self.size;
        if w == 0 || h == 0 || w > 8192 || h > 8192 || !wb.valid() {
            return Err("Invalid Cycles render settings".into());
        }
        let geometry = frame.geometry()?;
        if let Some(target) = bake {
            geometry.check_target(target.part)?;
        }
        let shapes = geometry.shapes();
        let names = frame
            .fields
            .as_ref()
            .map_or(&[][..], |p| p.attributes.as_slice());
        let channels = if let Some(program) = &frame.fields {
            let samples = program
                .values
                .get(frame.parts.len() * 2..)
                .ok_or("Missing Cycles attribute data")?;
            if names.len() > 64 || samples.len() != geometry.vertices.len() * names.len() {
                return Err("Invalid Cycles attribute table".into());
            }
            samples.as_ptr().cast::<f32>()
        } else {
            std::ptr::null()
        };
        let mut shaders = shaders::Shaders::new(names)?;
        for graph in material::cycles::lighting(wb)? {
            shaders.add(graph)?;
        }
        for surface in &frame.surfaces {
            let tree = surface.tree.as_deref().filter(|_| wb.nodes);
            match material::cycles::surface(
                tree,
                surface.base,
                wb,
                frame.time,
                surface.proxy,
                names,
            ) {
                Ok(mut shader) => {
                    let mut state = self.progress.lock().unwrap();
                    state.animated |= shader.animated;
                    if let Some(warning) = shader.warning.take() {
                        state.message = Some(warning);
                    }
                    drop(state);
                    shaders.add(shader)?;
                }
                Err(message) if self.bake => return Err(message),
                Err(message) => {
                    self.progress.lock().unwrap().message =
                        Some(format!("{message} · Using base material"));
                    shaders.add(material::cycles::surface(
                        None,
                        surface.base,
                        wb,
                        frame.time,
                        surface.proxy,
                        &[],
                    )?)?;
                }
            }
        }
        engine.render_on(wb.cycles_device, &self.cancel, |active| {
            let req = Request {
                width: w as i32,
                height: h as i32,
                samples: wb.cycles_samples,
                bounces: wb.cycles_bounces,
                backend: active.mode as u32,
                ortho: frame.camera.ortho.into(),
                camera: frame.camera.matrix,
                view_height: frame.camera.height,
                sun: wb.sun_direction(),
                energy: wb.sunlight,
                ordinal: active.ordinal,
                parts: frame.parts.len() as i32,
                fields: Slice::of(&shaders.fields),
                channels,
                part: frame.parts.as_ptr(),
                vertex: geometry.vertices.as_ptr(),
                shapes: shapes.as_ptr(),
                shaders: Slice::of(&shaders.graphs),
                root: engine.root.as_ptr(),
                bake: bake.map_or(std::ptr::null(), std::ptr::from_ref),
                user: self,
                update,
            };
            {
                let mut state = self.progress.lock().unwrap();
                state.active = Some(active);
                state.samples = 0;
                state.pixels = None;
                state.linear = None;
            }
            let mut error = [0 as c_char; 512];
            // SAFETY: all arrays and strings live through the synchronous render,
            // with lengths checked above. Each triangle index is a mesh vertex.
            let code = unsafe { (engine.render)(&req, error.as_mut_ptr(), error.len()) };
            let mut state = self.progress.lock().unwrap();
            if self.cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            if code != 0 {
                // Discard any partial samples before trying the next device.
                state.pixels = None;
                state.samples = 0;
                error[511] = 0;
                return Err(unsafe { CStr::from_ptr(error.as_ptr()) }
                    .to_string_lossy()
                    .into_owned());
            }
            if state.pixels.is_none() {
                return Err("Cycles returned no pixels".into());
            }
            state.samples = wb.cycles_samples;
            Ok(())
        })
    }
}

unsafe extern "C" fn update(ctx: *const Output, pixels: *const f32, samples: i32) -> i32 {
    // SAFETY: the native adapter holds this borrow only until it joins the
    // session. Null pixels are cancellation polls from any render thread.
    let out = unsafe { &*ctx };
    if out.cancel.load(Ordering::Relaxed) {
        return 1;
    }
    if pixels.is_null() {
        return 0;
    }
    let [width, height] = out.size;
    let src = unsafe { std::slice::from_raw_parts(pixels, width * height * 4) };
    let mut dst = Vec::with_capacity(src.len());
    let mut hdr = out.final_alpha.map(|_| Vec::with_capacity(src.len()));
    for row in src.chunks_exact(width * 4).rev() {
        if out.cancel.load(Ordering::Relaxed) {
            return 1;
        }
        for p in row.as_chunks::<4>().0 {
            if out.bake || out.final_alpha == Some(true) {
                let alpha = p[3].clamp(0., 1.);
                for &v in &p[..3] {
                    let value = v * (if out.bake { 1. } else { out.exposure }) / alpha.max(1e-8);
                    if let Some(hdr) = &mut hdr {
                        hdr.push(value);
                    }
                    dst.push(egui::ecolor::gamma_u8_from_linear_f32(value.clamp(0., 1.)));
                }
                if let Some(hdr) = &mut hdr {
                    hdr.push(alpha);
                }
                dst.push((alpha * 255.).round() as u8);
                continue;
            }
            for (&v, bg) in p[..3].iter().zip(out.background) {
                let value = v * out.exposure + bg * (1. - p[3]);
                if let Some(hdr) = &mut hdr {
                    hdr.push(value);
                }
                dst.push(egui::ecolor::gamma_u8_from_linear_f32(value.clamp(0., 1.)));
            }
            if let Some(hdr) = &mut hdr {
                hdr.push(1.);
            }
            dst.push(255);
        }
    }
    if let Ok(mut state) = out.progress.lock() {
        state.linear =
            hdr.and_then(|v| image::Rgba32FImage::from_raw(width as u32, height as u32, v));
        state.pixels = Some(dst.into());
        state.samples = samples.max(1) as u32;
    }
    0
}

#[cfg(test)]
pub(crate) use tests::test_device;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::Part,
        renderer::workbench::{CyclesDevice, Engine},
        viewport::MeshCache,
    };

    pub(crate) fn test_device() -> CyclesDevice {
        match std::env::var("UV3D_CYCLES_DEVICE") {
            Ok(device) => CyclesDevice::ALL
                .into_iter()
                .find(|d| {
                    d.label()
                        .replace(' ', "_")
                        .eq_ignore_ascii_case(&device.replace(' ', "_"))
                })
                .expect("UV3D_CYCLES_DEVICE must be AUTO, CPU, CUDA, OPTIX, HIP or HIP_RT"),
            Err(_) if std::env::var_os("UV3D_CATALOG_CUDA").is_some() => CyclesDevice::Cuda,
            Err(_) => CyclesDevice::Cpu,
        }
    }
    const FRONT: Camera = Camera {
        matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -1., 4.],
        height: 0.8,
        ortho: false,
    };

    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn ortho_udim_and_sun() {
        use crate::obj::ObjMesh;
        use smallvec::smallvec;
        let dir = tempfile::tempdir().unwrap();
        let tile = |n| dir.path().join(format!("test & map.{n}.png"));
        for (n, color) in [(1001, [255, 0, 0, 255]), (1002, [0, 255, 0, 255])] {
            image::RgbaImage::from_pixel(32, 32, image::Rgba(color))
                .save(tile(n))
                .unwrap();
        }
        let obj = ObjMesh::generated(
            vec![[-2., -1., 0.], [2., -1., 0.], [2., 1., 0.], [-2., 1., 0.]],
            vec![smallvec![0, 1, 2, 3]],
            vec![],
            vec![[0., 0.], [2., 0.], [2., 1.], [0., 1.]],
            vec![smallvec![Some(0), Some(1), Some(2), Some(3)]],
        )
        .unwrap();
        let mut part = Part::new(
            1,
            1,
            vec![],
            Primitive::Obj(Some(Arc::new(obj))),
            Default::default(),
        );
        part.shader = Some(material::tests::preview_tree([1.; 4], Some(tile(1001))));
        let scene = Scene { parts: vec![part] };
        let mut cache = MeshCache::default();
        let source = cache.update(&scene, None);
        let mesh = cache.textured(&scene, &source).unwrap();
        let camera = Camera {
            ortho: true,
            height: 3.,
            ..FRONT
        };
        for sunlight in [0., 3.] {
            let wb = Workbench {
                engine: Engine::Cycles,
                cycles_samples: 8,
                cycles_device: test_device(),
                environment: 0.,
                sunlight,
                ..Default::default()
            };
            let frame = Frame::new(&scene, mesh.clone(), true, camera, wb, [160, 96], 0);
            let out = Output::new(&frame);
            out.render(&frame).unwrap();
            let state = out.progress.lock().unwrap();
            assert_eq!(state.message, None);
            let pixels = state.pixels.as_ref().unwrap();
            let pixel = |x: usize| &pixels[4 * (160 * 48 + x)..4 * (160 * 48 + x) + 3];
            assert_eq!(pixel(5), [41, 44, 53]);
            for (x, c) in [(48, 0), (112, 1)] {
                let p = pixel(x);
                if sunlight > 0. {
                    assert!(
                        p[c] > 120 && p[c] > p[1 - c].saturating_add(50),
                        "x {x}, got {p:?}"
                    );
                } else {
                    assert_eq!(p, [0; 3]);
                }
            }
        }
    }

    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn progressive_render_can_be_cancelled() {
        use std::time::{Duration, Instant};
        let scene = Scene {
            parts: vec![Part::new(1, 1, vec![], Primitive::CUBE, Default::default())],
        };
        let mesh = MeshCache::default().update(&scene, None);
        let wb = Workbench {
            engine: Engine::Cycles,
            cycles_samples: 4096,
            cycles_device: test_device(),
            ..Default::default()
        };
        let frame = Frame::new(&scene, mesh, false, FRONT, wb, [320, 240], 0);
        let frame = Arc::new(frame);
        let out = Output::start(&frame);
        let start = Instant::now();
        loop {
            let state = out.progress.lock().unwrap();
            assert!(state.message.is_none(), "{:?}", state.message);
            if state.finished {
                assert!(out.cancel.load(Ordering::Relaxed) && state.samples < 4096);
                break;
            }
            if state.pixels.is_some() {
                out.cancel.store(true, Ordering::Relaxed);
            }
            drop(state);
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "render did not update or cancel"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn separate_objects_and_material_slots() {
        let mut left = Part::new(
            1,
            1,
            vec![],
            Primitive::CUBE,
            Material {
                color: [255, 0, 0],
                ..Default::default()
            },
        );
        left.model = glam::Mat4::from_translation(Vec3::new(-1.25, 0., 0.));
        let mut right = Part::new(2, 2, vec![], Primitive::CUBE, Default::default());
        right.model = glam::Mat4::from_translation(Vec3::new(1.25, 0., 0.));
        right.shader = Some(material::tests::preview_tree([0., 1., 0., 1.], None));
        let scene = Scene {
            parts: vec![left, right],
        };
        let mesh = MeshCache::default().update(&scene, None);
        let wb = Workbench {
            engine: Engine::Cycles,
            cycles_samples: 4,
            ..Default::default()
        };
        let frame = Frame::new(
            &scene,
            mesh,
            false,
            Camera {
                ortho: true,
                height: 4.,
                ..FRONT
            },
            wb,
            [192, 128],
            0,
        );
        let out = Output::new(&frame);
        out.render(&frame).unwrap();
        let state = out.progress.lock().unwrap();
        assert_eq!(state.message, None);
        let pixels = state.pixels.as_ref().unwrap();
        for (x, c) in [(56, 0), (136, 1)] {
            let i = (64 * 192 + x) * 4;
            assert!(
                pixels[i + c] > pixels[i + 1 - c].saturating_add(40),
                "x {x}, got {:?}",
                &pixels[i..i + 4]
            );
        }
    }

    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn render_cycles_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([220, 32, 8, 255]))
            .save(&path)
            .unwrap();
        let mut scene = Scene {
            parts: vec![Part::new(1, 1, vec![], Primitive::CUBE, Default::default())],
        };
        let mesh = MeshCache::default().update(&scene, None);
        let wb = Workbench {
            engine: Engine::Cycles,
            cycles_samples: 1,
            cycles_device: test_device(),
            cycles_bounces: 2,
            ..Default::default()
        };
        let mut errors = vec![];
        let cases = material::tests::cycles_catalog(&path);
        for (i, (name, t)) in cases.iter().enumerate() {
            if std::env::var_os("UV3D_TRACE_CATALOG").is_some() {
                println!("Rendering {name}");
            }
            scene.parts[0].shader = Some(t.clone());
            let frame = Frame::new(&scene, mesh.clone(), false, FRONT, wb, [24, 24], 0);
            let out = Output::new(&frame);
            if let Err(e) = out.render(&frame) {
                if i == 0 {
                    panic!("{} failed on {name}: {e}", wb.cycles_device.label());
                }
                errors.push(format!("{name}: {e}"));
                continue;
            }
            let state = out.progress.lock().unwrap();
            if let Some(msg) = &state.message {
                errors.push(format!("{name}: {msg}"));
            }
            assert_eq!(state.pixels.as_ref().unwrap().len(), 24 * 24 * 4);
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        println!(
            "{} · 140 Cycles catalog entries · {} rendered graphs",
            wb.cycles_device.label(),
            cases.len()
        );
    }

    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn connected_cycles_nodes() {
        let mut scene = Scene {
            parts: vec![Part::new(1, 1, vec![], Primitive::CUBE, Default::default())],
        };
        let mesh = MeshCache::default().update(&scene, None);
        let wb = Workbench {
            engine: Engine::Cycles,
            cycles_samples: 3,
            cycles_device: test_device(),
            ..Default::default()
        };
        let mut issues = vec![];
        for (name, t, expected) in material::tests::cycles_pixels() {
            scene.parts[0].shader = Some(t);
            let mut frame = Frame::new(&scene, mesh.clone(), false, FRONT, wb, [48, 48], 0);
            if name.starts_with("attribute") {
                let mut fields = material::native::Program::default();
                fields.attributes.push(
                    if name == "attribute density" {
                        "density"
                    } else {
                        "Tint"
                    }
                    .into(),
                );
                fields.values = vec![[0.25, 1., 0., 1.]; mesh.vertices.len() + 2];
                frame = frame.with_fields(Some(Arc::new(fields)));
            }
            let out = Output::new(&frame);
            out.render(&frame).unwrap_or_else(|e| panic!("{name}: {e}"));
            let progress = out.progress.lock().unwrap();
            assert_eq!(progress.message, None, "{name}");
            let i = (24 * 48 + 24) * 4;
            let actual = &progress.pixels.as_ref().unwrap()[i..i + 3];
            if actual.iter().zip(expected).any(|(a, b)| a.abs_diff(b) > 4) {
                issues.push(format!("{name}: {actual:?} expected {expected:?}"));
            }
        }
        assert!(issues.is_empty(), "{}", issues.join("\n"));
    }

    fn render_colors(cycles_device: CyclesDevice) {
        let part = Part::new(1, 1, vec![], Primitive::CUBE, Default::default());
        let mut scene = Scene { parts: vec![part] };
        let mesh = MeshCache::default().update(&scene, None);
        for channel in [0, 1] {
            let mut color = [0.01, 0.01, 0.01, 1.];
            color[channel] = 1.;
            scene.parts[0].shader = Some(material::tests::preview_tree(color, None));
            let camera = FRONT;
            let wb = Workbench {
                engine: Engine::Cycles,
                cycles_samples: 4,
                cycles_device,
                nodes: true,
                ..Default::default()
            };
            let frame = Frame::new(&scene, mesh.clone(), false, camera, wb, [128, 96], 0);
            let out = Output::new(&frame);
            out.render(&frame).unwrap();
            let state = out.progress.lock().unwrap();
            assert_eq!(state.message, None);
            let active = state.active.as_ref().unwrap();
            if cycles_device == CyclesDevice::Auto {
                assert_ne!(active.mode, CyclesDevice::Auto);
                println!("Auto selected {} · {}", active.mode.label(), active.name);
                if let Ok(expected) = std::env::var("UV3D_EXPECT_CYCLES_DEVICE") {
                    assert_eq!(active.mode.label(), expected, "{active:?}");
                }
            } else {
                assert_eq!(active.mode, cycles_device);
            }
            let pixels = state.pixels.as_ref().unwrap();
            let i = (48 * 128 + 64) * 4;
            assert!(
                pixels[i + channel] > pixels[i + 1 - channel] + 30,
                "center {:?} background {:?}",
                &pixels[i..i + 4],
                &pixels[..4]
            );
            assert_eq!(state.samples, 4);
        }
    }

    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn auto_scene() {
        render_colors(CyclesDevice::Auto);
    }
    #[test]
    #[ignore = "requires the bundled native Cycles runtime"]
    fn cpu_scene() {
        render_colors(CyclesDevice::Cpu);
    }
    #[test]
    #[ignore = "requires a CUDA device and matching Cycles kernel"]
    fn cuda_scene() {
        render_colors(CyclesDevice::Cuda);
    }
    #[test]
    #[ignore = "requires an NVIDIA RTX GPU and the native OptiX runtime"]
    fn optix_scene() {
        render_colors(CyclesDevice::Optix);
    }
    #[test]
    #[ignore = "requires a HIP-capable Radeon and matching HIP kernel"]
    fn hip_scene() {
        render_colors(CyclesDevice::Hip);
    }
    #[test]
    #[ignore = "requires a HIP RT-capable Radeon and both matching kernels"]
    fn hip_rt_scene() {
        render_colors(CyclesDevice::HipRt);
    }

    #[test]
    #[ignore = "requires Vulkan and the native Cycles runtime"]
    fn native_cycles_viewport() {
        use crate::renderer::workbench_gpu::{HEIGHT, WIDTH, readback, setup};
        use eframe::App;
        use std::time::{Duration, Instant};
        let state = setup();
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut app = crate::Studio {
            gpu: state.adapter.get_info().name,
            ..Default::default()
        };
        let example = std::env::var("UV3D_NATIVE_EXAMPLE").ok();
        if let Some(path) = &example {
            app.load_project(std::path::Path::new(path)).unwrap();
        } else {
            app.graph.get_mut(3).unwrap().shader = Some(crate::material::tests::preview_tree(
                [1., 0.01, 0.01, 1.],
                None,
            ));
        }
        app.camera.select_engine(Engine::Cycles);
        let device = app.camera.material_settings().cycles_device;
        // The driver can spend over a minute compiling ray tracing programs
        // on first use with an empty OptiX cache.
        let limit = if matches!(device, CyclesDevice::Auto | CyclesDevice::Optix) {
            180
        } else {
            30
        };
        for mode in ["viewport", "editor", "preview"] {
            if mode == "preview" {
                app.workspace = crate::Workspace::Nodes;
            }
            if mode == "editor" {
                let id = app
                    .graph
                    .nodes
                    .iter()
                    .find(|n| n.shader.is_some())
                    .unwrap()
                    .id;
                app.open_material(id);
            }
            let start = Instant::now();
            loop {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(WIDTH as f32, HEIGHT as f32),
                        )),
                        ..Default::default()
                    },
                    |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
                );
                let status = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text().starts_with("Cycles ·") => {
                            Some(t.galley.text().to_owned())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let image = readback(&state, &ctx, output);
                let timeout = start.elapsed() > Duration::from_secs(limit);
                if timeout
                    || (!status.is_empty() && status.iter().all(|s| s.contains("16 / 16 samples")))
                {
                    if example.is_some() {
                        image
                            .save(format!("target/Native-Cycles-{mode}.png"))
                            .unwrap();
                    }
                    assert!(!timeout, "{mode}: {status:?}");
                    if device == CyclesDevice::Auto {
                        assert!(
                            status.iter().all(|s| {
                                CyclesDevice::ALL.into_iter().any(|d| {
                                    d != CyclesDevice::Auto
                                        && s.starts_with(&format!(
                                            "Cycles · Auto ({}) · ",
                                            d.label()
                                        ))
                                }) && s.ends_with("16 / 16 samples")
                            }),
                            "{status:?}"
                        );
                    } else {
                        let expected = format!("Cycles · {} · 16 / 16 samples", device.label());
                        assert!(status.iter().all(|s| s == &expected), "{status:?}");
                    }
                    if example.is_none() {
                        assert!(
                            image
                                .pixels()
                                .filter(|p| p[0] > p[1].saturating_add(60))
                                .count()
                                > 1000
                        );
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(32));
            }
        }
    }
}
