use super::*;
use crate::render::{
    Camera, Format,
    composite::{Image, check},
    job,
};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

pub(super) fn executable() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("UV3D_BLENDER") {
        let path = PathBuf::from(path);
        return (path.is_absolute() && path.is_file()).then_some(path);
    }
    #[cfg(windows)]
    if let Some(programs) = std::env::var_os("ProgramFiles") {
        let path = PathBuf::from(programs).join("Blender Foundation/Blender 5.3/blender.exe");
        if path.is_file() {
            return Some(path);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let path = PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender");
        if path.is_file() {
            return Some(path);
        }
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|dir| {
            dir.join(if cfg!(windows) {
                "blender.exe"
            } else {
                "blender"
            })
        })
        .find(|p| p.is_file())
}

fn io(e: std::io::Error) -> String {
    format!("Blender compositor · {e}")
}

// Never take a command, script, executable path or arbitrary RNA property
// name from a .uv file. Job data crosses the boundary as JSON and linear EXR.
fn run(dir: &Path, request: &Value, stop: &AtomicBool) -> Result<(), String> {
    let program=executable().ok_or("Blender 5.3 was not found. Install Blender 5.3 or set UV3D_BLENDER to its absolute executable path.")?;
    check(stop)?;
    fs::write(dir.join("worker.py"), include_str!("worker.py")).map_err(io)?;
    fs::write(
        dir.join("request.json"),
        serde_json::to_vec(request).map_err(|e| e.to_string())?,
    )
    .map_err(io)?;
    let log = dir.join("worker.log");
    let file = fs::File::create(&log).map_err(io)?;
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .current_dir(dir)
        .args([
            "--background",
            "--factory-startup",
            "--disable-autoexec",
            "--offline-mode",
            "--python-exit-code",
            "1",
            "--python",
            "worker.py",
        ])
        .stdin(Stdio::null())
        .stdout(file.try_clone().map_err(io)?)
        .stderr(file)
        .spawn()
        .map_err(io)?;
    loop {
        if let Err(message) = check(stop) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(message);
        }
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(status)) => {
                let detail = fs::read_to_string(dir.join("failure.txt"))
                    .ok()
                    .or_else(|| {
                        fs::read_to_string(&log).ok().and_then(|s| {
                            s.lines()
                                .rev()
                                .find(|l| l.contains("Error:"))
                                .map(str::to_owned)
                        })
                    })
                    .unwrap_or_else(|| status.to_string());
                return Err(format!("Blender compositor · {detail}"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(32)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io(e));
            }
        }
    }
}

fn camera(g: &Graph, root: NodeId) -> Camera {
    if let Some(n) = g.get(root)
        && let Kind::Render(s) = &n.kind
    {
        if let Some(c) = n.inputs[0].and_then(|i| g.get(i))
            && let Kind::Camera(camera) = c.kind
        {
            return camera;
        }
        return s.camera;
    }
    Camera::default()
}

pub(in crate::render) fn evaluate(
    g: &Graph,
    root: NodeId,
    target: NodeId,
    order: &[NodeId],
    images: &HashMap<NodeId, Image>,
    mut size: [u32; 2],
    stop: &AtomicBool,
) -> Result<Image, String> {
    check(stop)?;
    let work = tempfile::Builder::new()
        .prefix("uv3d-compositor-")
        .tempdir()
        .map_err(io)?;
    let dir = work.path();
    let mut pending = vec![target];
    let mut connected = HashSet::new();
    let mut inputs = vec![];
    while let Some(id) = pending.pop() {
        if !connected.insert(id) {
            continue;
        }
        if bridged(g, id) {
            pending.extend(g.get(id).unwrap().inputs.iter().rev().flatten().copied());
        } else {
            let image = images.get(&id).ok_or("Missing image at a Blender input")?;
            if inputs.is_empty() {
                size = [image.width(), image.height()];
            }
            job::save(
                &dir.join(format!("{id}.exr")),
                Format::Exr,
                image,
                None,
                stop,
            )?;
            inputs.push(id);
        }
    }
    let mut nodes = vec![];
    for &id in order {
        if !connected.contains(&id) || !bridged(g, id) {
            continue;
        }
        let n = g.get(id).unwrap();
        let Kind::Compositor(c) = &n.kind else {
            unreachable!()
        };
        if !c.valid() {
            return Err(format!("Invalid properties on {}", n.name));
        }
        let entry = c.op.backend().unwrap();
        let spec = entry.spec();
        let mut params = c.blender.as_deref().unwrap().clone();
        for ((slot, _, default), &value) in c.op.blender_channels().zip(&c.scalar_inputs) {
            if value != default {
                if spec.constant {
                    params
                        .outputs
                        .insert(spec.outputs[slot].key.clone(), Value::from(value));
                } else if n.inputs[slot].is_none() {
                    params
                        .inputs
                        .insert(spec.inputs[slot].key.clone(), Value::from(value));
                }
            }
        }
        let mut links = vec![];
        for (i, src) in n.inputs.iter().enumerate() {
            let Some(source) = *src else { continue };
            let mut socket = "Image";
            if bridged(g, source) {
                let Kind::Compositor(up) = &g.get(source).unwrap().kind else {
                    unreachable!()
                };
                let choice = params
                    .links
                    .get(&i)
                    .copied()
                    .unwrap_or(up.blender.as_ref().unwrap().output);
                socket = &up
                    .op
                    .backend()
                    .unwrap()
                    .spec()
                    .outputs
                    .get(choice)
                    .ok_or("Missing upstream Blender socket")?
                    .key;
            }
            links.push(json!([spec.inputs[i].key, source, socket]));
        }
        let path = if c.path.as_os_str().is_empty() {
            None
        } else {
            Some(std::path::absolute(&c.path).map_err(io)?)
        };
        let output = spec
            .outputs
            .get(params.output)
            .ok_or("Missing Blender output")?;
        nodes.push(json!({
            "id":id,"kind":spec.id.split(':').next(),"name":n.name,"preset":spec.preset,
            "asset":spec.asset,"params":params,"path":path,"links":links,"output":output.key
        }));
    }
    let active = std::iter::once(&root)
        .chain(order)
        .copied()
        .find(|&id| g.get(id).is_some_and(|n| matches!(n.kind, Kind::Render(_))))
        .unwrap_or(root);
    let cam = camera(g, active);
    let [x, y, z, w] = cam.transform.rotation().to_array();
    let request = json!({"size":size,"frame":g.timeline.frame,"range":[g.timeline.start,g.timeline.end],"fps":g.timeline.fps,"camera":cam,"rotation":[w,x,y,z],"inputs":inputs,"nodes":nodes});
    run(dir, &request, stop)?;
    check(stop)?;
    let mut image = image::open(dir.join("output.exr"))
        .map_err(|e| format!("Cannot decode Blender result · {e}"))?
        .into_rgba32f();
    // Blender composites associated RGB. Image wires in uv3D use straight alpha.
    for row in image.rows_mut() {
        check(stop)?;
        for p in row {
            let a = p[3];
            if a > 1e-8 && a != 1. {
                for v in &mut p.0[..3] {
                    *v /= a;
                }
            }
        }
    }
    Ok(Arc::new(image))
}
