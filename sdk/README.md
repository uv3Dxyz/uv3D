# Writing a uv3D add-on in Rust

An add-on is a native Rust `cdylib`. It can register several node types. A **generator** builds a mesh with an output socket. A **modifier** edits the local vertex positions of each mesh part and keeps its topology, attributes, material and UVs. Both appear in the existing vertical Node Editor.

## Try Wave Tools

From the repository root, run `cargo build --release -p uv3d-wave`. In uv3D, choose **File → Add-ons… → Load library…** and select the release library in `target/release`. Its name is `uv3d_wave.dll` on Windows, `libuv3d_wave.dylib` on macOS and `libuv3d_wave.so` on Linux. Build for the same OS and architecture as the app.

Open [Wave-Tools.uv](../examples/Wave-Tools.uv) and press **Space** over the viewport to play. Try changing Frequency and Speed. A driver controls Amplitude in this project. To make your own setup, press **Tab** over the Node Editor, search for **Wave Grid**, and click to place it. With that node selected, add **Wave Ripple**. The [example source](../examples/wave-addon/src/lib.rs) includes both node types.

Use **Disable** to unload a library before rebuilding it, then **Enable** to register the rebuilt version. **Load this library at startup** is optional. It remembers the absolute path in your uv3D user settings. Disabling the library clears that choice. **Forget** removes a disabled entry from the list.

**Only load trusted libraries.** Native code runs in the uv3D process with the current user's permissions. A library can read files, change data or crash the app. A project stores definitions and values. Opening a project never installs a library or requests that the app load a path from the project.

## Create an add-on

Run `cargo new --lib my-bend` outside the uv3D workspace. In its Cargo.toml, set the library type and add a path dependency on this SDK. Adjust the path to your copy of the `sdk` directory.

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
uv3d-addon = { path = "../uv3D/sdk" }
```

Put this in `src/lib.rs` and run `cargo build --release` from the new crate.

```rust
use uv3d_addon::{Addon, Context, Descriptor, Node, Value, export_addon};

fn bend(ctx: &Context, points: &mut [[f32; 3]]) -> Result<(), String> {
    let factor = ctx.float("factor")?;
    for [x, _, z] in points {
        *z += factor * *x * *x;
    }
    Ok(())
}

fn register() -> Addon {
    Addon::new("studio.bend", "Bend Tools", env!("CARGO_PKG_VERSION"))
        .node(Node::modifier("bend", "Parabolic Bend", bend)
            .description("Bend a mesh along its local X axis.")
            .parameter(Descriptor::new("factor", "Factor", Value::Float(0.25))
                .bounded(-4.0, 4.0).linkable().animatable()))
}

export_addon!(register);
```

Load the resulting library and add **Parabolic Bend** after a subdivided grid. Drag **Factor**, click its keyframe diamond, or right-click the diamond to open the Driver Editor.

## API and evaluation

- `Addon::new(id, name, version).node(...)` registers a type. Export a single registration function using `export_addon!`. Use a unique dotted ID such as `studio.bend`. Node and parameter keys start with a lowercase ASCII letter or underscore and contain lowercase letters, digits and underscores. Each segment is at most 96 bytes. The `weight_<number>` parameter pattern belongs to the built-in weight system. Keep keys stable across releases.
- `Node::generator(key, label, callback)` receives `&Context` and returns `Result<Mesh, String>`. Populate `positions` and `faces` with local coordinates and zero-based polygon indices. Optional `edges` hold loose edges. Supply one UV per vertex, or provide an indexed `uv_faces` polygon for each face to represent seams.
- `Node::modifier(key, label, callback)` receives `&Context` and a temporary mutable slice of positions. Edit them in place. Return `Err(message)` for unsupported input. uv3D discards failed output and shows a diagnostic in Node Properties. A failed modifier passes its input through. A failed generator produces no mesh.
- `Context` includes the node type key, persistent node ID, and the evaluated parameter map. Read values with `float`, `integer`, `boolean` or `value`. All animation, links and drivers have already been applied.
- `Descriptor` defines a key, a unique display label and a typed default. Supported values include `Float`, `Integer`, `Bool`, `Color([u8; 3])`, `Vector(Vec<f32>)` with one to four components, `Text` and `Choice`. Set the descriptor's `choices` to a list of unique strings containing the default for a choice field. Use `bounded` for numeric limits. `animatable` supports floats and RGB. `linkable` enables links and drivers for numeric fields, and direct links for compatible text and choice fields.
- Opt in to animation time with `.time_dependent()`. Only then is `ctx.clock` populated. Read `frame`, `fps` or `seconds()`. Frame 1 corresponds to zero seconds. Time-independent nodes can still be animated through parameters.
- Callbacks must be deterministic and thread-safe. The host can cache, repeat or skip evaluations. Never retain borrowed buffers, run background work after returning or rely on a specific evaluation order across unrelated nodes. Keep expensive work out of registration.

## Compatibility

The SDK exports `uv3d_addon_v1` through a versioned C interface. No Rust-owned object crosses the library boundary. Requests and generated mesh replies use UTF-8 JSON. Position modifiers use a borrowed contiguous buffer. The v1 limits are 256 node definitions per library, 128 parameters per type, a 1 MiB manifest and a 128 MiB reply. The SDK translates ordinary unwinding panics into errors. Aborts and invalid native memory access can still terminate uv3D.

Projects preserve the add-on ID, node key, node definition, authored parameters, connections, tracks and drivers. An unavailable or incompatible node stays editable. Its modifier passes the input through or its generator produces no mesh. Re-enable a compatible library to resume evaluation. Existing instances require the original node kind, time flag and parameter descriptors. Use a new node key for breaking changes and keep registering the original definition for old projects.

This version exposes mesh generators and position modifiers. It does not expose custom shader kernels, user-defined socket layouts or arbitrary UI panels.
