use super::{Manifest, validate_manifest};
use libloading::Library;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};
use uv3d::addons::abi::{ENTRY, Entry};

static ACTIVE: LazyLock<RwLock<BTreeMap<String, Arc<Loaded>>>> = LazyLock::new(Default::default);
static GENERATION: AtomicU64 = AtomicU64::new(1);

pub(super) struct Loaded {
    pub path: PathBuf,
    pub manifest: Manifest,
    pub generation: u64,
    entry: Entry,
    // Keep the module resident until the last in-flight invocation returns.
    _library: Library,
}

pub(super) fn enabled() -> Vec<Arc<Loaded>> {
    ACTIVE.read().unwrap().values().cloned().collect()
}

pub(super) fn get(id: &str) -> Option<Arc<Loaded>> {
    ACTIVE.read().unwrap().get(id).cloned()
}

pub(super) fn disable(id: &str) {
    let old = ACTIVE.write().unwrap().remove(id);
    drop(old);
}

// The only callers are the trusted-library picker, explicitly remembered
// startup entries and tests. No project data is ever used as a library path.
pub(super) fn load(path: &Path) -> Result<Arc<Loaded>, String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if !path.is_file() {
        return Err("Select an add-on library.".into());
    }
    if enabled().iter().any(|lib| lib.path == path) {
        return Err("That add-on is already loaded.".into());
    }
    // SAFETY: this is explicitly trusted native code. The versioned symbol
    // must implement the v1 contract defined by the SDK.
    let library = unsafe { Library::new(&path) }
        .map_err(|e| format!("Cannot load {}. {e}", path.display()))?;
    let entry = unsafe { library.get::<Entry>(ENTRY).map(|s| *s) }
        .map_err(|_| "Missing uv3d_addon_v1. Build the add-on with the uv3D v1 SDK.".to_string())?;
    let reply = call(entry, &[], &mut [])?;
    let manifest: Manifest =
        serde_json::from_slice(&reply).map_err(|e| format!("Invalid add-on manifest. {e}"))?;
    validate_manifest(&manifest)?;
    let loaded = Arc::new(Loaded {
        path,
        manifest,
        entry,
        _library: library,
        generation: GENERATION.fetch_add(1, Ordering::Relaxed),
    });
    let mut active = ACTIVE.write().unwrap();
    let id = &loaded.manifest.id;
    if active.contains_key(id) {
        return Err(format!("Add-on ID '{id}' is already registered."));
    }
    active.insert(id.clone(), loaded.clone());
    Ok(loaded)
}

impl Loaded {
    pub fn invoke(&self, request: &[u8], vertices: &mut [[f32; 3]]) -> Result<Vec<u8>, String> {
        call(self.entry, request, vertices)
    }
}

struct Response {
    limit: usize,
    data: Option<Vec<u8>>,
    invalid: bool,
}

unsafe extern "C" fn receive(user: *mut c_void, bytes: *const u8, len: usize) {
    // SAFETY: user points to the exclusive Response in call() and the SDK
    // holds the reply buffer live during this synchronous callback.
    let response = unsafe { &mut *user.cast::<Response>() };
    if response.data.is_some() || len > response.limit || bytes.is_null() {
        response.invalid = true;
        return;
    }
    response.data = Some(unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec());
}

fn call(entry: Entry, request: &[u8], vertices: &mut [[f32; 3]]) -> Result<Vec<u8>, String> {
    let mut reply = Response {
        limit: if request.is_empty() {
            1024 * 1024
        } else {
            128 * 1024 * 1024
        },
        data: None,
        invalid: false,
    };
    // SAFETY: all buffers and the library remain live during this call.
    // The SDK accepts only the borrowed slices and does not retain pointers.
    let status = unsafe {
        entry(
            request.as_ptr(),
            request.len(),
            vertices.as_mut_ptr(),
            vertices.len(),
            receive,
            (&raw mut reply).cast(),
        )
    };
    let Some(bytes) = reply.data.filter(|_| !reply.invalid) else {
        return Err("Invalid or oversized add-on reply.".into());
    };
    if status == 0 {
        Ok(bytes)
    } else {
        Err(String::from_utf8_lossy(&bytes).chars().take(1024).collect())
    }
}
