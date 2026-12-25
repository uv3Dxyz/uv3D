//! Implementation of the v1 wire protocol. Each side owns its allocations.
//! Metadata and generated meshes cross as UTF-8 JSON. Modifiers write directly
//! to a transient host-owned buffer of vertex positions.
use super::{Addon, Callback, Context};
use std::ffi::c_void;

pub const ENTRY: &[u8] = b"uv3d_addon_v1\0";
pub type Reply = unsafe extern "C" fn(*mut c_void, *const u8, usize);
pub type Entry =
    unsafe extern "C" fn(*const u8, usize, *mut [f32; 3], usize, Reply, *mut c_void) -> i32;

fn invoke(addon: &Addon, request: &[u8], vertices: &mut [[f32; 3]]) -> Result<Vec<u8>, String> {
    if request.is_empty() {
        return serde_json::to_vec(&addon.manifest).map_err(|e| e.to_string());
    }
    let ctx: Context = serde_json::from_slice(request).map_err(|e| e.to_string())?;
    let i = addon
        .manifest
        .nodes
        .iter()
        .position(|node| node.key == ctx.key)
        .ok_or("Unknown node type")?;
    match addon.callbacks[i] {
        Callback::Generator(f) => serde_json::to_vec(&f(&ctx)?).map_err(|e| e.to_string()),
        Callback::Modifier(f) => {
            f(&ctx, vertices)?;
            Ok(Vec::new())
        }
    }
}

/// # Safety
/// Both pointers must be aligned, non-null, valid for their indicated lengths
/// and disjoint for this call. The vertex buffer must be exclusively writable.
/// The reply function must accept the supplied user pointer and copy bytes
/// synchronously. No pointer may outlive this call.
pub unsafe fn dispatch(
    init: impl FnOnce() -> &'static Addon,
    request: *const u8,
    len: usize,
    vertices: *mut [f32; 3],
    count: usize,
    send: Reply,
    user: *mut c_void,
) -> i32 {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: the calling host supplies valid slices for the duration of dispatch.
        let request = unsafe { std::slice::from_raw_parts(request, len) };
        let vertices = unsafe { std::slice::from_raw_parts_mut(vertices, count) };
        invoke(init(), request, vertices)
    }));
    let (status, bytes) = match result {
        Ok(Ok(response)) => (0, response),
        Ok(Err(message)) => (1, message.into_bytes()),
        Err(_) => (1, b"Add-on callback panicked".to_vec()),
    };
    // SAFETY: the caller guarantees a synchronous, non-retaining reply.
    unsafe { send(user, bytes.as_ptr(), bytes.len()) };
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, Node};
    use std::sync::OnceLock;

    unsafe extern "C" fn copy(user: *mut c_void, p: *const u8, n: usize) {
        // SAFETY: dispatch sends the reply while both slices and the Vec live.
        unsafe { (*user.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(p, n)) };
    }

    #[test]
    fn failed_callback_is_reported_without_unwinding_across_the_abi() {
        static ADDON: OnceLock<Addon> = OnceLock::new();
        let init = || {
            ADDON.get_or_init(|| {
                Addon::new("test", "Test", "1")
                    .node(Node::modifier("fail", "Fail", |_, _| {
                        Err("Bad input".into())
                    }))
                    .node(Node::modifier("panic", "Panic", |_, _| {
                        panic!("callback failure")
                    }))
            })
        };
        for (key, expected) in [
            ("fail", "Bad input"),
            ("panic", "Add-on callback panicked"),
            ("missing", "Unknown node type"),
        ] {
            let ctx = Context {
                key: key.into(),
                node_id: 1,
                parameters: Default::default(),
                clock: None,
            };
            let request = serde_json::to_vec(&ctx).unwrap();
            let mut output = Vec::new();
            let mut positions = [[0.; 3]; 1];
            // SAFETY: these buffers are valid for the duration of dispatch.
            let status = unsafe {
                dispatch(
                    init,
                    request.as_ptr(),
                    request.len(),
                    positions.as_mut_ptr(),
                    positions.len(),
                    copy,
                    (&raw mut output).cast(),
                )
            };
            assert_ne!(status, 0);
            assert_eq!(String::from_utf8(output).unwrap(), expected);
        }
    }
}
