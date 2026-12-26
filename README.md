# uv3D

uv3D is a native Rust prototype for procedural modeling. Arrange 3D viewports, node editors and properties panels in one resizable window.

## Run

On Windows, the single-file build includes Workbench, EEVEE, Cycles and the supported GPU programs. Launch `uv3d.exe` directly. You need a compatible graphics driver. No separate SDK or renderer folder is required. See [building the single Windows executable](#building-the-single-windows-executable) for source builds.

Use Rust 1.95 or newer, Cargo and a graphics driver with Vulkan support. The app uses egui through eframe and selects only the Vulkan backend of wgpu.

```sh
cargo run --release
```

**View → VSync** synchronizes redraws with the monitor by default. Turn it off to test uncapped rendering where supported. This setting lasts for the current session. Disabling it can cause screen tearing and higher GPU use. Enable **Performance** in the viewport overlay menu to display frame timing.

The starter graph is **Torus Knot → Transform → Material**. The eye on Material is on, so the viewport shows the shaded result. Drag **Tube radius** in Node Properties to reshape it. Select **Material** to change the color or roughness.

## Final renders and compositing

| Shortcut | Action |
| --- | --- |
| **F12** | Render the current frame. The first use creates a Render node from the primary viewport if needed. |
| **Ctrl+F12** | Render an image sequence. Choose an output folder on first use. |
| **F11** | Show or hide the dockable Render Viewer. A hidden render keeps running. |
| **Esc** | Cancel the active render when no other tool or text field has keyboard focus. |

Use **Add → Render** in the Node Editor or search with **F3**. The first Render is active by default. Choose **Set Active Render** to change which one the shortcuts use. The three top sockets accept a Camera, a Timeline or Merge Timeline, and multiple geometry outputs. Leaving them empty uses the captured view, the current timeline and all visible geometry. Use **Capture Current View** to update an unconnected camera.

Set the engine, resolution, scale and film transparency in Node Properties. Workbench and EEVEE use the Vulkan renderer without the viewport grid, selections or gizmos. Cycles uses the native runtime and shows progressive samples. **Denoise** applies a bilateral filter. A job takes a snapshot of the scene so edits and timeline scrubbing can continue. Changes apply to the next job. Cancelling leaves completed frames intact. A GPU pass or image encoder already running may finish before the worker stops.

In the **Render Viewer**, scroll to zoom, drag to pan, or use **Fit** and **1:1**. Choose a recent result to inspect it. **Compare** wipes between two results. History lasts for the session and holds up to six results within a 512 MiB image budget, always keeping the latest one. Save as PNG, JPEG or floating-point OpenEXR. Cycles preserves scene highlights in EXR. The raster engines supply display-range colors. JPEG drops alpha.

### Compositor

Open **Add → Compositor** or search by name with **Tab** or **F3**. The 50 quick-access nodes use gold image sockets in the main graph. For a first example, connect **Render → Exposure → Glare → Composite**. Select **Exposure** and raise **Stops** to bring more pixels above the glow threshold. Numeric compositor controls support keyframes.

- **Composite** selects the final branch. F12 prefers the last connected Composite, then Image Viewer, File Output or the last image operation. **Preview Output** evaluates just the chosen branch. An Image node can start a branch from a PNG, JPEG or EXR on disk.
- Connect **Render → Render Pass** for Combined, Alpha, Depth, Normal, Albedo, Object Index or Material Index. Used passes and the original Combined image appear in the viewer's layer menu. Auxiliary geometry passes rasterize the evaluated triangles with the render camera. Normals are flat world-space colors and albedo uses base material colors. Depth uses camera-space distance for perspective cameras and normalized depth for orthographic cameras. Use **Normalize** to visualize depth or **ID Mask** to isolate an index.
- For an overlay, connect the background and foreground to the first two sockets of **Alpha Over**. Its third socket accepts a factor mask. Most nodes work in linear RGBA with straight alpha. The first image sets the resolution, and other inputs are sampled across the same frame.
- **Animation output** on Render controls the frame range, step, folder, prefix and file format. Existing frames are skipped by default. Enable **Write with animation** on a connected File Output to export an additional branch as `node_<id>_0001.ext` in the same folder. **Render and Save As…** exports a single branch immediately.

### Full compositor catalog

Choose **Add → Full Catalog** for 205 native entries, including 18 preset effects and utilities for text, bundles, matrices, vectors and rotations. Some operations also have a simpler version under **Compositor**. Type `catalog exposure` in **F3** to select the version with a second socket for varying exposure across an image.

Connect **Render → Kuwahara → Sepia → Composite** and press **F12**. The render job evaluates the graph in memory. **Esc** cancels the job. The Render Viewer shows the result. **Render Layers** reads the connected render pass. **Viewer**, **Group Output** and **File Output** use the same preview and export controls as the quick-access nodes.

- Edit unconnected defaults in Node Properties. Scalar sockets accept keyframes. Choose **Output** on a source or **Source output** on a connected input to change just that wire. Convert strings, rotations, matrices and bundles to numbers, vectors or colors before previewing them.
- **Alpha Over** expects straight alpha by default. Disable **Straight Alpha** for a premultiplied foreground. A float **Convolve** kernel applies the same weights to color and alpha. Use a color kernel for independent channel weights.
- **Blur** accepts a varying size image. Disable **Separable** for an elliptical footprint. **Extend Bounds** on Blur and Bokeh Blur adds room at the edges for the largest supplied radius.
- **Mask** motion blur interpolates numbered images or GIF frames across the shutter interval. **Samples** controls how many times the mask is sampled in that interval. Missing neighboring files use the current frame.
- Use **Image**, **Movie Clip** or **Mask** for local images, numbered image sequences or animated GIFs. Select the first numbered file. Set the duration on **Image** for a sequence. **Mask** uses alpha when present and luminance otherwise. On Windows, **Movie Clip** also reads MP4, MOV, AVI, MKV, WebM and WMV files using installed system codecs. Use numbered frames on other platforms or for unsupported codecs. **String to Image** renders a grayscale mask using the bundled font or a linked font.
- **Object** refers to a uv3D node by name. Leave it empty for the render camera. **Bone Info** reads the current bone pose. **Scene Time** follows the active timeline. **Cryptomatte** accepts a directly connected Render with object names or numeric indices, or a multilayer EXR with named ID and coverage pairs.
- For a reusable **Group**, save up to eight **Group Input** and **Group Output** nodes in a separate `.uv` project and link it from the parent graph. Socket order follows node creation order. Feed renders through Group Input and place File Output in the parent. Groups can nest eight levels deep.
- **Movie Clip**, **Stabilize**, **Track Position**, **Plane Track Deform**, **Movie Distortion**, **Keying Screen** and **Sequencer Strip Info** read local JSON tracking data. Offsets are in pixels, angles in radians and corners in normalized coordinates from the lower left. Missing frame values interpolate between keys. Named tracks are frame maps under `tracks`.

```json
{
  "start": 1,
  "end": 24,
  "frames": {
    "1": { "offset": [0, 0], "scale": 1, "angle": 0 },
    "24": {
      "offset": [12, 4], "scale": 1.05, "angle": 0.1,
      "corners": [[0, 1], [1, 1], [0, 0], [1, 0]],
      "distortion": [0.02, 0], "color": [0.1, 0.8, 0.15]
    }
  }
}
```

Older projects retain their node identifiers, links and edited values. Replace any external library links with native assets. The CPU filters, textures, color management and preset effects use uv3D algorithms and can produce different pixels from earlier releases. The catalog and its socket definitions ship with the application.

Run `cargo test --locked --bin uv3d -- render::native:: --nocapture` to check native evaluation. The catalog test checks a reference value or output relationship for each node, evaluates every declared output and varies supported menu options and toggles one at a time. See [compositor measurements](PERFORMANCE.md#native-compositor) for the release benchmark.

## Viewport rendering

Click the **Viewport shading** sphere beside the wire cube in a 3D viewport. In a narrow panel, open **Viewport display** instead. Each viewport keeps its own shading in the project. Split a view to compare different lighting on the same model. **Reset** restores the shading defaults in that view.

Choose **Workbench** for studio, MatCap, flat and wireframe modes. Choose **EEVEE** for uv3D's real-time physically based preview. Adjust **Sun** and **Environment** to balance direct and ambient light, then **Exposure** to change the brightness in stops. **Azimuth** and **Elevation** aim the sun. **Shadows** and **Occlusion** add directional shadows and screen-space ambient occlusion.

Both modes run on Vulkan without launching Blender. They are uv3D implementations of these viewport styles. EEVEE uses a GGX surface shader, an analytic sky, a directional light and a filmic display transform. Ray queries use uv3D mesh triangles. Blender's light probes, recursive light transport and exact color management are outside the preview.

### Native Cycles

Choose **Viewport shading → Cycles** for progressive path tracing. The same renderer is available in the material preview and the UV editor’s 3D panel. It runs [standalone Cycles](https://github.com/blender/cycles/tree/7c48cb71e997a022595910549ab6c5a8bb6c0e8d) inside uv3D. Neither Blender nor Python is required for rendering.

- **Auto** is the default Cycles device in new projects and projects without a saved device. The viewport, material preview and surface baker try **OptiX → HIP RT → CUDA → HIP → CPU**. On a machine with both an RTX card and a compatible Radeon, OptiX goes first. Within each backend, Cycles tries compatible devices in enumeration order.
- Auto checks drivers, hardware capabilities and packaged kernels on the render worker. If a render fails on a device, Auto discards its partial samples and retries the next candidate. The viewport shows the active backend and GPU name. If a render had to restart, hover over the fallback notice in Viewport shading for details.
- You can select a specific backend to disable automatic switching. Explicit choices are preserved, including CPU or CUDA in older projects. To opt in on an existing project, select **Viewport shading → Cycles → Auto** and save the project. **View on mesh** transfers the selection from the material preview to the main viewport.
- **OptiX** uses NVIDIA RTX hardware to trace rays. Cycles checks RT core support before rendering. **CUDA** uses NVIDIA GPU compute. First-time shader compilation can take a minute or more. The viewport shows elapsed time while preparing the scene.
- **HIP RT** uses AMD hardware ray tracing on supported RDNA 2 or newer GPUs and requires both Radeon kernels. **HIP** performs software traversal on the GPU.
- Start with **16 samples**, **6 max bounces** and **75% resolution**. Set resolution to 100% and raise the sample count for a cleaner image. Each viewport is limited to 4,194,304 pixels and 8,192 pixels per side. The shading panel shows the actual dimensions.
- **Sun**, **Azimuth**, **Elevation** and **Environment** control lighting. **Custom background** changes the backdrop independently. **Save PNG…** writes the displayed samples without the UI, selection handles or overlays. The display and PNG use exposure in stops and an sRGB transfer curve.
- Orbit or edit the graph to restart. The interactive mesh appears while the camera moves and until the first samples arrive. Render sessions run one at a time. Edit mode, sculpting, X-ray and attribute previews temporarily use the interactive renderer. **Restart** rebuilds the scene and reloads image files.
- Connect **Material Output** with its target set to **Cycles** or **All**. An explicit Cycles target wins a tie. Use **Preview output** to override the selection. The viewport shows the combined pass. AOV, World, Light and Line Style outputs preview their contribution on the mesh. They do not create extra render passes or replace scene lighting.
- All 140 editor entries have native roles. Rust resolves uniform text, groups, bundles, closures and repeat zones. All five devices use the same material compiler and native Cycles shaders. **Frame** arranges nodes. **Scene Time** follows the project timeline, including its frame rate and paused frame. **Script** compiles the expression language described below. Full OSL programs are unsupported.
- Cycles uses triangulated geometry, transforms, material slots, custom mesh attributes, vertex colors, the active UV map and numbered PNG UDIMs. Without UVs, image sampling uses generated XY coordinates. Splines and points use tube and splat geometry for preview. **Raycast** evaluates its Value field at a triangle hit.
- **EEVEE Specular** uses a Principled approximation. **Shader to RGB** and light queries approximate direct lighting using the viewport sun, environment and shadow rays. Results can differ from Blender. Invalid expressions, missing images or incomplete zones can show a warning and fall back to the affected material’s base shading.

Open the example **Cycles-Auto.uv** to try automatic device selection. Enter **Material** in the node editor and toggle **Boolean** to compare the Color Ramp with the Script result.

#### Building the single Windows executable

The Rust host handles device selection, material graphs, object and material indexing, UV baking, display and runtime installation. The small SDK binding in `native/cycles` connects Rust to the real standalone Cycles C++ library. Mesh simplification uses the meshoptimizer library. Vulkan shaders use WGSL. Rendering and compositing run inside uv3D.

Use Rust 1.95 or newer on Windows x64 with Visual Studio 2022 C++ tools, Git LFS, CMake 3.31 and Ninja. From the repository root, run the following in PowerShell. Omit the SDK variables for CPU-only Cycles, or set just the one for your GPU vendor.

```powershell
$env:UV3D_CUDA_ROOT = $env:CUDA_PATH
$env:UV3D_HIP_ROOT = $env:HIP_PATH
cargo build --locked --release --features cycles
```

Cargo fetches the pinned standalone Cycles revision, Windows dependencies and NVIDIA OptiX 9.0.0 headers as needed. The Rust build script compiles the SDK binding and device kernels and embeds them along with their license files. Distribute **`target/release/uv3d.exe`** on its own. The first Cycles render installs the bundled runtime in `%LOCALAPPDATA%\uv3D\runtime`. Windows needs real DLL files and Cycles loads device programs by path. The app verifies the cache against the embedded bytes before reuse. An upgrade uses a new directory when the bundled files change.

- `UV3D_CUDA_ROOT` must contain `bin/nvcc.exe`. The tested build uses CUDA 12.9. To use an existing OptiX SDK, set `UV3D_OPTIX_ROOT` to the directory containing `include/optix.h`. Set `UV3D_OPTIX=0` to build CUDA alone. The default `UV3D_CUDA_ARCHS` is `sm_75;sm_80;sm_86;sm_89;sm_120;compute_75`.
- `UV3D_HIP_ROOT` must contain `bin/hipcc.exe` and `include/hip`. Standard HIP and HIP RT build together. For a smaller build, set `UV3D_HIP_ARCHS` to a list such as `gfx1036;gfx1100;gfx1201`. The pinned Cycles version disables HIP RT on RDNA 1.
- For a local, precompiled SDK, set `UV3D_CYCLES_RUNTIME` to a trusted directory containing the matching v6 DLL, dependencies, licenses and `lib` kernels. This skips fetching and compiling the SDK. Clear the variable to return to a source build.
- A plain `cargo run --release` builds the lighter editor with Workbench and EEVEE. This development build can load a matching v6 Cycles runtime from a sibling `cycles` directory. The single-file build always uses its embedded runtime.

Run `cargo test --locked --features cycles` for standard tests. For native renderer tests, choose a device with `UV3D_CYCLES_DEVICE` set to `AUTO`, `CPU`, `OPTIX`, `CUDA`, `HIP` or `HIP_RT`. The catalog test renders 757 graphs across 140 entries. Other tests check connected node pixel values, UDIM sampling and surface bakes of both current and saved materials.

```powershell
$env:UV3D_CYCLES_DEVICE = 'AUTO'
cargo test --locked --features cycles -- --ignored --test-threads=1 --nocapture auto_scene render_cycles_catalog connected_cycles_nodes ortho_udim_and_sun native_surface_bake
```

### Workbench lighting

| Shading | Controls |
|---|---|
| **Studio** | The default four-light setup follows the camera. Choose **Soft**, **Contrast** or **Rim**, rotate the lights, lock them in world space or disable specular highlights. Material roughness and metallic affect the highlights. |
| **MatCap** | Choose one of six material captures and optionally flip its lighting horizontally. The capture supplies the surface color in Material mode. Single and Random tint the capture. |
| **Flat** | Inspect colors without lighting. Disable shadows, cavity and outlines for an unmodified color preview. |
| **Wireframe** | Show mesh edges without filled surfaces. **Alt+Z** reveals hidden edges. In solid modes **W** toggles a wire overlay on top of the surface. |

**Material** shows the node's material and vertex paint. **Single** uses one chosen color. **Random** assigns a stable color to each graph object. **Vertex** shows paint over a white base. The background can use a custom color. These are display settings and do not change exported geometry, paint or baked textures.

Enable **Cavity** to brighten ridges and darken recesses using screen-space normals and depth. **Shadows** casts a directional shadow between surfaces. Its azimuth and elevation are independent of Studio lighting. **Object outlines** draws a configurable border between objects. The orange selection outline remains separate. **Backface culling** hides the reverse side of filled faces. **X-ray** temporarily disables these surface effects and exposes an opacity slider.

The [Workbench-style viewport controls](https://docs.blender.org/manual/en/5.2/editors/3dview/display/shading.html) use uv3D's own light rigs, MatCaps and a filtered shadow map.

### Preview a baked texture

1. Select the destination mesh with UVs. If it has none, add **UV Unwrap** or **UV** first.
2. After **Scene → Bake texture**, click **Preview on mesh** in the completion window. The primary viewport selects and temporarily isolates the destination, loads the saved PNG and sets the tile and map type. Choose **Show full scene** or select another node to end isolation. The graph's visibility settings stay intact.
3. For an existing PNG, open **Viewport shading → Workbench → Color → Texture → Open PNG…**. In the UV editor, click the **3D checker** or **3D texture** label to open the same controls. The 3D preview follows UV edits as you drag.
4. To see the whole set, choose **Open UDIM…** and select any member, such as `color.1002.png`. Workbench finds the matching PNGs in that directory. The last standalone four-digit number in the filename identifies the tile. The surrounding text must match. The tile count shows how many files loaded. Hover over it for a list.

The native baker suggests a numbered filename for each map type. Bake individual tiles to the same folder and keep the suggested numbering. **Preview on mesh** loads the matching set automatically when the number matches the chosen bake tile. In single-image mode **Tile** defaults to **1001** and can be changed manually.

Each viewport can show a different map or set. **1001** begins at UV (0, 0), **1002** at (1, 0) and **1011** at (0, 1). Missing tiles keep their material color or UV checker. **Flat** displays the map directly. With **Studio**, **Color** shades the PNG, **Normal** applies the baker's tangent normals, and **AO** multiplies the surface color by ambient occlusion. **Height** previews displacement as grayscale without moving vertices.

Workbench supports up to 256 occupied tiles numbered 1001–9999, with a maximum source size of 8192 × 8192 per PNG. Tiles share a display resolution. Mixed sizes are resampled, and large sets are reduced to fit 64 megapixels across their base images. The panel marks resized previews. Display uses 8 bits per channel and leaves the original files intact.

The project stores a link, tile mode and map type. **Reload** rescans a set after adding or removing files. Use **Open UDIM…** to relink a moved set, **Clear** to remove it or **Material** to hide it. Sculpt and attribute displays temporarily take priority. Linked previews do not affect baking or mesh export.

### Native material nodes

Double-click a **Material** node or select it and click **Edit material nodes…** in Node Properties. Its shader graph opens inside the same Node Editor. A new graph starts with **Principled BSDF** above **Material Output**. The searchable catalog includes 140 Blender 5.3 shader nodes and shared utilities. Graphs, values, links and node positions are saved in the project. Images stay linked to disk.

In **Layout**, the 3D viewport stays visible and updates as you edit. Opening a material enables node shading in the primary viewport and keeps its current Workbench, EEVEE or Cycles engine. Use the viewport shading menu to switch engines or toggle **Material nodes** for comparison with the base material. For a separate preview of the material's input mesh, click the eye in Node Properties. The **Nodes** workspace shows that preview automatically. Choose **View on mesh** there to use its shading in the main viewport.

Inputs run along the top of each node and outputs along the bottom. Hover over a socket for its name and type. Click two sockets or drag between them to connect. Right-click a socket to unlink it or use **Ctrl + right drag** to cut wires. **Tools → Arrange vertically** stacks the connected branches again. Projects saved with the older horizontal editor are arranged vertically when loaded.

Use the usual Node Editor controls for box selection, **Shift + click**, **Shift+D**, grid snapping, pan, zoom and **F** to frame the graph. **Ctrl+Space** maximizes the panel. When Node Properties is hidden, click **Inputs** to edit the selected shader. **Back** or **Esc** returns to the parent graph.

All 140 catalog entries work in Workbench, EEVEE and Cycles within the preview limits for each engine. Select an output node and click **Preview output** to choose a different one. A bad expression, missing profile or incomplete zone reports a message in the preview. Other materials can continue rendering.

The table below describes the **Workbench and EEVEE** raster previews. Both prefer a connected EEVEE Material Output over All. For path tracing, see [Native Cycles](#native-cycles).

| Live preview | Scope |
|---|---|
| Surface | Principled, diffuse, metallic, glossy, hair, glass, emission, EEVEE Specular, Shader to RGB, Mix Shader and Add Shader. Glass samples the sky. Transparency uses alpha blending. Subsurface uses diffuse shading. |
| Textures | PNG image and environment maps, sparse UDIMs, noise, Gabor, checker, brick, gradient, wave, Voronoi and normalized LM-63 Type C IES profiles with TILT=NONE. Up to eight distinct image sets per viewport. **Reload** refreshes a linked PNG set. |
| Coordinates and color | UV and generated coordinates, Mapping, Normal Map, Bump, color ramps, curves, scalar and vector math, color mixing and conversions. Curves use linear segments. |
| Volume | Connect Absorption, Scatter, Principled Volume or Volume Coefficients to **Volume**. The preview integrates a homogeneous medium over the distance to the next surface of the same object. A linked **Thickness** overrides that distance. **Displacement** perturbs shading normals. |
| Outputs | Material combines surface and volume. AOV displays its color or value. Light and World preview their contribution on the mesh. Line Style displays an edge overlay. These output previews leave the scene lighting and exported images unchanged. |

#### Using the native utilities

- **Group** opens a nested graph with one input and one result. Connect nodes between Group Input and Group Output. **Parent graph** returns to the outer tree. For a visual group, add **Frame**, name it and use the frame selector on each child. Drag the frame to move its members.
- **Repeat Input** creates a matching output. Connect **Value** through the loop body back to **Repeat Output → Value**. Each pass receives the previous result, starting with **Initial**. Zero passes return Initial. The preview accepts up to 64 iterations.
- **Closure Input** creates a matching Closure Output. Connect Argument through the graph to Result. Connect Closure to **Evaluate Closure** and supply an argument there. **Combine Bundle**, **Join Bundle** and **Separate Bundle** carry four channels A–D. A connected field from the second bundle takes precedence.
- **Text** tools evaluate uniform values and show their results in the inspector. Use **String Length**, **Match String** or **String to Value** to drive a shader. **Format String** accepts four positional fields such as `{0}` and `{1:.2f}`. Menu Switch selects between two inputs. Scene Time uses the project playhead and frame rate.
- **Script** accepts a bounded expression, for example `mix(Input, color(u, v, 0.5), 0.5)`. Variables include `Input`, `P`, `N`, `I`, `u`, `v` and `time`. Arithmetic, vector constructors, trigonometry, noise and common math functions are available. Import copies text into the project. Arbitrary code, external libraries and full OSL programs are unsupported.
- **Attribute** reads a graph attribute by name or a built-in value such as `position`, `normal`, `color`, `index`, `generated` or `UVMap`. Face values are constant per face. Edge samples are averaged at their endpoints. Volume Info can read density, temperature and flame from mesh attributes. Missing UVs use generated coordinates.
- **Raycast** intersects the visible mesh set, including faces hidden behind other geometry. Its **Value** input evaluates a field at the hit. In Workbench and EEVEE, **Ray Portal** samples the hit material's base color or the sky. For raster scenes beyond the 128 MiB material buffer budget, ray queries can fall back to screen depth and volume thickness to bounds. Raster Bevel uses neighboring screen normals. Wireframe follows triangles.

The previews approximate Blender's shading and procedural patterns. Hair Info and UV Along Stroke use sampled splines with a generated cross section. Point Info and Particle Info use mesh points with a display radius. Static points have zero velocity, an effectively unlimited lifetime and an age based on elapsed time. uv3D has no Blender particle simulation, fluid grids, multiple volume scattering or Freestyle renderer. The native group, script, bundle and zone interfaces are fixed.

#### Material workflow

1. Use **Add** to insert a node. To place one under the pointer, press **Tab** or right-click in the canvas, search, then click to place. Select the node to edit it in **Node Properties**. **Show all sockets** exposes additional inputs and outputs.
2. Try **Noise Texture → Factor** into **Color Ramp → Factor**, then **Color Ramp → Color** into **Principled BSDF → Base Color**. Adjust the ramp stops in Node Properties. Click the plot in an RGB, Vector or Float Curve node to insert control points. For baked maps, use **Image Texture → Open image…** and enable **UDIM set** for numbered files. Use **Non-Color** for data maps.
3. Connect **UV** or **UV Unwrap** upstream of **Material** if the mesh has no UVs. In the material graph's **Tools** menu, choose a tile resolution and **Bake surface…**, then pick a parent folder. Standalone Cycles writes a new folder of numbered surface PNGs. Click **Preview on mesh** to view the result. Bake again after editing the graph.
4. **Tools → Save material…** saves the editable graph in a `.uvmat` file. **Load material…** opens a material or a `.uv` project with a single material graph. Image and UDIM files stay linked. Keep texture files next to the saved material or in its subdirectories to move them together.
5. **Export mesh and material…** writes a separate `.uv` project with the evaluated mesh and editable graph. **Bake saved material…** applies a saved graph to the current mesh for baking and leaves the open graph intact.

These native files replace the previous Blender exchange tools. uv3D does not open or write `.blend` files.

The surface baker uses the Cycles combined pass with the selected Cycles device, samples and preview lighting. Scene Time uses the frame selected when the bake begins. PNGs contain sRGB color, transparency and four pixels of edge padding. View-dependent effects and volumes may look different from a camera render. The limit is 4096 pixels per side, 256 UDIM tiles and 128 megapixels per set. **Scene → Bake texture** remains the separate tool for geometric, paint and projection maps.

## Command Search

Press **F3** over a panel or choose **Edit → Command Search…**. Type an action, node name or shortcut. Use **↑** and **↓** to select a result, **Enter** or a click to run it, and **Esc** to cancel. Results show the current shortcut and category. Commands without a shortcut are searchable too.

The panel under the pointer when you press F3 determines which tools appear. For example, search for **Select All** over the Node Editor to select nodes or over a mesh in Edit Mode to select elements. Searching for **Add Cube** places a Cube immediately. In the material editor the search offers shader nodes. **Tab** over a node canvas still opens node-only search with interactive placement.

If an older keymap already assigns F3, uv3D keeps that binding. Use the Edit menu or assign **Command Search** a key under **Application** in the keymap.

## Custom keymaps

Open **Edit → Keymap…** to change keyboard shortcuts. Search by action or key combination, filter by editor, or check **Modified only**. You can also right-click a configurable command in the File, Edit or View menu to jump to its entry.

1. Click the current binding or **Assign shortcut**, then press a key with any combination of Ctrl, Shift and Alt. Esc cancels recording.
2. Use **+** for an alternate binding, **−** to remove one, or the checkbox to disable it temporarily. **Reset** restores one action. **Restore Defaults** resets the whole draft.
3. If two actions use the same shortcut in overlapping contexts, choose **Reassign here** to disable the other binding or pick a different key. Separate contexts can reuse a shortcut. For example, changing **3D Viewport → Move** leaves **Keyframes → Move Keyframes** unchanged.
4. Choose **Save Keymap** to apply the draft across projects and future sessions. **Cancel** discards it.

**Export…** writes a JSON file with your changes from the defaults. **Import…** loads a file into the draft for review. On Windows the saved preferences live in `%APPDATA%\uv3D\keymap-v1.json`. Project files keep their own animation data and never change shortcuts. The controls guide below lists the defaults. Mouse gestures, text editing, and modal controls such as Esc to cancel and axis locks remain fixed.

Try the [Node Shortcuts example](examples/Node-Shortcuts.json) for **Shift+A** or **F3** to search nodes, **Home** to frame the graph and **X** to delete the selection. It keeps Tab, F and Delete as alternatives. Import replaces the draft, so export your own keymap first if you want to switch back later.

## Node Editor tools

Open [Node Tools](examples/Node-Tools.uv) and switch to **Nodes**. Press **F4** over the main graph or click the sliders beside the magnet. Select the purple **Knot generator**, then change its exposed **Radius** in Node Properties. The orange preview updates independently of the blue branch.

| Action | Default control | What happens |
|---|---|---|
| Group | **Ctrl+G** | Collapse selected nodes into one card. Free inputs, terminal outputs and wires crossing the boundary use the original sockets. Double-click the header to expand or collapse. **Ctrl+Alt+G** ungroups. |
| Frame | **Shift+P** | Put a colored frame around the selection. Drag the header to move it. Select a member to edit the name and color in Node Properties. **Remove frame** keeps the nodes. |
| Reroute | Double-click a geometry wire | Insert a routing point. Drag its output to branch. Delete the point to reconnect the wire. You can also search for **Reroute** with **Tab**. |
| Copy and paste | **Ctrl+C** and **Ctrl+V** | Copy selected nodes and internal links between projects. Click to place, or press **Esc** to cancel. **A** selects all nodes. The same shortcuts work inside material graphs. |
| Bypass | **M** | Toggle selected geometry modifiers. A bypassed modifier forwards its primary input and keeps its settings. |
| Presets | **Save parameter preset…** and **Load parameter preset…** | Store registered parameter values in a `.uvpreset` file and apply them to a compatible node. |
| Previews | **P** | Toggle live Eevee thumbnails of selected mesh or curve outputs, including their assigned materials. |
| Auto layout | **Shift+L** | Arrange two or more selected nodes vertically by dependency. With fewer selected, arrange the whole graph. In a material graph the shortcut arranges the whole tree. |
| Statistics | **Evaluation statistics** | Show elapsed evaluation time including upstream work and an estimate of mesh or attribute buffer sizes. Shared buffers can appear on multiple cards. These figures exclude GPU rendering time and total application memory. |
| Geometry Viewer | **Tab** → **Geometry Viewer** | Inspect an intermediate mesh or curve without breaking its output chain. Select the viewer to inspect counts, bounds, world-space vertex positions and linked attribute values in Node Properties. |

Use **Expose parameter…** in a group's properties to choose controls. Editing a control changes its original node. Edit animation and drivers on that node. Groups can nest, and grouping preserves node IDs. Use **Save selection…** and **Load nodes…** to reuse a group or a branch as a `.uvnodes` file. Each insertion is an independent copy. Include referenced nodes in the selection to keep their wires and driver variables.

The **Paste nodes** menu item and custom paste bindings use the last local copy. The default **Ctrl+V** also accepts the system clipboard from another uv3D window. Geometry and shader graphs each accept their own node types. Configure shortcuts under **Edit → Keymap… → Node Editor**.

## Performance and stability

Open **View → Performance Profiler** or choose it from any panel's editor menu. [Performance.uv](examples/Performance.uv) opens with the profiler and a live Geometry Cache on a torus knot animated over 24 frames.

- **Record** tracks the last 120 UI frames. Check the last and peak modifier times, call counts and estimated buffer sizes. Click a modifier's name to locate it in the Node Editor. **Pause history** freezes the chart while you inspect it.
- **Background previews** shows running jobs, with a percentage for operations that report progress and an elapsed time otherwise. **Cancel** displays the input until you choose **Resume** or change the request. Cancellation is cooperative. An operation inside a library call may finish that call before stopping. Exports still request the complete result.
- **Cache limits and acceleration** controls retained CPU and viewport GPU data. Defaults are 2,048 MiB RAM and 1,024 MiB VRAM. The scene being drawn, active worker results, undo, rendering and driver allocations can use additional memory. **Clear caches** releases reusable buffers. **Save preferences** keeps the settings across restarts in `%APPDATA%\uv3D\performance.json` on Windows.
- **Vulkan modifiers** accelerates eligible dense Smooth Mesh operations and weighted vertex transforms on the viewport device. Small operations, unsupported configurations and jobs outside the GPU buffer budget use the CPU. Independent parameter links and drivers can run in parallel. Separate visible branches can run up to two background previews at a time.
- **Adaptive navigation geometry** targets 250,000 triangles by default. Orbit, pan or zoom over an eligible single solid mesh in Workbench or Eevee to draw a lighter mesh once ready. The full mesh returns at rest. Picking, edits, sculpting, Cycles and exports keep full resolution.

### Bake geometry and animation to disk

1. Select a connected **Geometry Cache** node with live input. In the profiler, open **Geometry and animation on disk**.
2. Choose **Bake frame…** or **Bake timeline…** and select a parent folder. A background worker creates a separate `uv3D-cache-*` directory. **Cancel bake** discards unfinished work.
3. Scrub the timeline. The completed cache attaches automatically if the graph still matches. Check its frame count, hits and status in the profiler. Missing, damaged or out-of-range frames and graph changes fall back to live evaluation.
4. Choose **Resume live evaluation** to detach. To reuse a cache after reopening the project, choose **Attach disk cache…** and select the directory containing `index.json`. One cache can be attached per session at a time. The project keeps its original graph. The disk files remain separate and can be removed after detaching.

See [Performance measurements](PERFORMANCE.md) for profiling scope and test commands.

## Arrange panels

Each workspace tab (**Layout**, **Viewport** and **Nodes**) keeps its own arrangement in the project. Click the icon at the left of a panel header or right-click its title to open the panel menu.

- **Change editors** by choosing **3D Viewport**, **Node Editor**, **Node Properties**, **Timeline**, **Graph Editor** or **Driver Editor**.
- **Split** by dragging a corner inward. Drag sideways for columns or up and down for rows. The menu also offers **Split Vertical** and **Split Horizontal** for equal halves. Enlarge the panel if a direction is unavailable.
- **Resize** by dragging a divider. Double-click it to balance the two sides.
- **Maximize** the panel under the pointer with **Ctrl+Space**. Press it again or click the layout icon in the top left to restore the previous arrangement. Maximizing is temporary and leaves the saved layout intact.
- **Move** by dragging the header or its icon onto another panel. Drop near an edge to dock there or in the center to swap. The purple preview shows the drop location. Press **Esc** to cancel.
- **Join** by dragging a corner across a shared divider until **Join panels** appears. The panel you dragged from closes. You can also choose **Close Panel** from its menu.

All panels share the graph and selection. Split a 3D viewport to compare two camera angles, or split the Node Editor to work at two zoom levels. A split copies your manual pan and zoom. Each copy then navigates independently and keeps its view through resizing and reopening a project. Press **F** over a Node Editor to frame the graph and resume automatic fitting on resize.

Scrolling stops at panel boundaries. In very narrow 3D views, open **Viewport display** to switch projection, and use the sliders icon beside the sculpt brush to adjust radius and strength. When a UV or point-pair node is active, the primary viewport hosts its specialized editor and extra viewports keep showing the scene.

**View → Reset panel layout** restores the starting arrangement of all three tabs.

## Timeline and keyframes

Open **View → Timeline** or click the clock in the top toolbar. You can start keyframing right away. Add **Timeline** nodes in the Node Editor to try different animations of the same scene.

- The first Timeline node takes over your existing keys. Additional nodes start empty. Duplicate a Timeline to start with an independent copy of its keys and curves. A new or duplicated timeline initially opens for both editing and preview.
- Click the **eye** on a Timeline or Merge Timeline node to choose the animation that drives the 3D viewport. The Timeline header shows its name beside **Viewport**.
- Choose a timeline from **Edit** in the Timeline header or double-click its node to show its keys and curves in the Timeline and Graph Editor. This is also the destination for **I**, property diamonds and **Auto Key**. Both choices are saved in the project.
- To edit **Sway** while watching **Orbit**, turn on the eye for **Orbit** and pick **Sway** under **Edit**. Scrubbing and playback use the same frame, range and FPS for both. Moving a Sway key changes its timing while the viewport continues to sample Orbit.
- Click the active eye again to show **Base pose** and suspend recording. You can still view and retime existing keys. The initial base value comes from the first recorded pose, the previous value for Auto Key, or the earliest key in older projects. Edit the base pose with the timelines hidden to update the shared pose.
- Hiding a panel keeps the animation running. Deleting a Timeline removes its keys while other timelines exist. Deleting the last Timeline keeps its keys in the project so you can continue in the panel.

To try a simple rotation, follow these steps.

1. Select the starter **Transform** node. Hover over the **Rotation Z** field in Node Properties and press **I** to set a key at frame 1.
2. Click the ruler at frame 61, set **Rotation Z** to **180°**, then press **I** over the field again. You can also click its diamond.
3. Set **End** to 61. Press **Shift+Left**, then **Space** to preview. Press **Space** again to pause.

The clock defaults to frames 1–250 at 24 fps. **Scene Time** outputs the current frame and seconds measured from frame 1. Workbench and Eevee preview the evaluated scene. Cycles uses the interactive preview while the scene changes and refines the image when you pause. Surface baking uses the current pose and shader time. Save a **.uv** file to keep the playhead, tracks and timeline settings. Existing geometry exports capture a single pose.

| Control | Action |
| --- | --- |
| **I** / **Alt+I** | Insert or replace / remove keys. Hover a property for one channel. In the Node Editor or Timeline, key selected nodes. Over an object in the viewport, key its transform, creating a Transform node when needed. In mesh Edit Mode, **I** still insets. |
| **Auto Key** (record circle) | Record changes to supported properties at the current frame. Key the starting pose before moving to another frame. |
| **Space / Shift+Space** | Play forward or backward. Press again to pause. |
| **Left / Right** | Step one frame. Hold **Shift** to jump to the playback limits. |
| **Down / Up** | Jump to the previous or next key. |
| Click / **Shift-click** | Click a diamond to select it. Shift-click to add or remove keys. A node-row diamond includes every keyed property of that node at the frame. |
| Drag | Drag on the ruler to scrub. Drag from empty track space to box-select, or hold **Shift** to add to the selection. Drag a selected diamond to move the group. **Shift-drag** a selected diamond to duplicate the group. |
| **A** / **Alt+A** | Select all keys in the Timeline or clear the selection. **Ctrl+A** and **Esc** also work. |
| **G** / **S** | Move selected keys in time or scale their spacing around the playhead. |
| **Ctrl+C** / **Ctrl+V** | Copy the selection and paste at the playhead. The **Copy** and **Paste** buttons show the number of keys. |
| **Delete** or **X** over the timeline | Delete the selected keys. **Ctrl+Z** and **Ctrl+Y** undo and redo edits. |
| **Bézier / Smooth / Linear / Constant** | Set interpolation after the selected keys and the default for new keys. Bézier uses editable handles. Smooth eases in and out. Constant holds the value until the next key. |
| **Wheel / middle drag / Home** | Zoom around the pointer, pan, or fit the playback range. Scroll over the channel names to browse rows. Click a disclosure arrow to collapse a node. |

### Move and scale selected keys

Select one or more keys, then press **G** or **S** with the pointer over the Timeline or Graph Editor. Move the pointer for a live preview, hold **Shift** for smaller adjustments, or type an amount. **Enter** or a left click confirms the edit. **Esc** or a right click restores the original keys. The status bar shows the active axis and amount.

- In the **Timeline**, **G** moves the selection by whole frames. For example, **G**, **10**, **Enter** moves every selected key ten frames later. **S** scales time around the playhead. With the playhead at frame 10, **S**, **2**, **Enter** moves keys at 20 and 40 to 30 and 70.
- In the **Graph Editor**, **G** moves keys in time and value. **S** scales around the center of the selected frame and value bounds. Press **X** for time only or **Y** for values only. Press the same axis again to unlock it. A typed move defaults to frames. **S**, **X**, **0.5**, **Enter** halves the time span, and **G**, **Y**, **3**, **Enter** adds three to each selected value.
- The playhead stays fixed. Selected keys on a track stay on distinct whole frames. Landing on an unselected key on that track replaces it when you confirm. Manual Bézier handles move and scale with the keys. **Ctrl+Z** undoes the entire transform.

### Copy keys between timelines

1. Pick the source in **Edit**, then Shift-click keys or draw a selection box. Selected keys turn gold.
2. With the pointer over the Timeline or Graph Editor, press **Ctrl+C**. Switch **Edit** to the destination timeline. The viewport eye can stay on the source.
3. Click the ruler to set the starting frame and press **Ctrl+V**. For example, keys copied at frames 10 and 35 land at 60 and 85 when pasted at frame 60.

The clipboard stays available within the open project. Pasting preserves node and property assignments, timing, values, interpolation and Bézier handles. Missing tracks are created on the destination. A key on the same property and frame is replaced, and other keys stay in place. The pasted keys remain selected. One undo reverses the paste.

Property diamonds follow the **Edit** timeline. They indicate an unkeyed channel (outline), an animated channel between keys (mint), or a key at this frame (gold). When previewing the same timeline, orange indicates a changed value awaiting an update. Clicking a gold diamond removes the key. Press **I** to record the current property value on the **Edit** timeline. Unrecorded edits to an animated field are replaced when you scrub.

Supported channels include transforms and bones (translation, Euler rotation, scale and individual pivot fields), blend shape and bone deformation weights, cube size, tube and knot dimensions, material base color, roughness and metallic, and continuous settings on several modeling nodes. Whole-transform keying covers translation, rotation and scale. Use the individual diamonds to key pivots. For time-driven material graphs, connect **Scene Time** to a shader input.

### Merge Timeline

Select two or more **Timeline** nodes, then choose **Add → Merge Timeline** in the Node Editor. The new node connects the selected timelines and previews their combined motion. With no timelines selected it uses all available timelines. You can also start with an empty merge and click **+ New timeline** in Node Properties.

- Connect a blue Timeline output to a free blue input on the merge, or choose a source from the numbered list. Each distinct Timeline can appear once per merge. Another input appears when you fill the last socket.
- **Weight** scales that timeline's change from the shared base pose. A weight of **1** adds the full change, **0.5** adds half and **−1** reverses it. If two timelines move X from 0 to 4 and 0 to 2, the result at full weight is 6. Two scale curves at 1 keep the object at its original size.
- **Mute** disables a layer. **Solo** previews the unmuted solo layers together. Use the merge's **eye** to switch between the combined animation and the base pose. Click an individual Timeline's eye to preview that take by itself.
- Click **Edit** beside a layer to edit its original keys in the Timeline or Graph Editor. The viewport can keep showing the merge. When keying a property on a contributing layer, uv3D accounts for the other layers and that layer's weight. The Graph Editor shows each source's own values.

Try [Merge-Timeline.uv](examples/Merge-Timeline.uv). At frame 31, **Orbit** contributes 90° of Z rotation and **Sway** adds 12°. Mute Sway to see the difference, then adjust its weight while playing.

#### Retime a layer

Select **Merge Timeline** and open **Node Properties → Additive layers**. Each connected layer has its own timing controls.

- **Offset** shifts the layer by whole project frames. Set it to **15** to delay the motion by 15 frames or **−15** to start it earlier.
- **Time Scale** stretches the duration from frame 1 before the offset is applied. Use **2** for half speed or **0.5** for double speed. Changing the playback range leaves the timing in place.
- **Source** shows the frame being sampled, including fractional frames. Each curve holds its first and last values outside its keys. **Reset Timing** restores only that layer's offset and scale.

Try [Timeline-Retime.uv](examples/Timeline-Retime.uv). At project frame 31, **Orbit** plays at double speed and samples frame 61. **Sway** is delayed by 15 frames and samples frame 16. Both weight curves still read 50% at project frame 31.

Timing changes leave the original keys and handles intact, even with Auto Key enabled. The Timeline and Graph Editor show source keys at their original frames. Recording a property on a retimed layer uses the nearest whole source frame. To edit a take at its original speed, click that Timeline's eye.

#### Animate a crossfade

Open [Timeline-Crossfade.uv](examples/Timeline-Crossfade.uv) to see **Orbit** fade into **Sway** and back again. To set up your own blend, select the Merge Timeline node and enable its eye.

1. At frame 1, set the first layer's **Weight** to **1** and the second to **0**. Click the diamond beside each slider or hover over it and press **I**.
2. At frame 61, set the first weight to **0** and the second to **1**. Key both values again. With matching interpolation the two layers contribute equally at frame 31.
3. Play or scrub the animation. In the Timeline or Graph Editor, expand **Merge Timeline** to edit the **Weight · Orbit** and **Weight · Sway** curves. Use **Linear** for a constant fade rate or adjust Bézier handles to shape the transition.

The merge owns these curves, so they stay visible alongside the source take you choose under **Edit**. Auto Key records changes to the slider. Clicking a filled gold diamond removes the key at that frame. Muting or soloing a layer leaves its keys intact. Choosing a replacement source in the same slot keeps its weight curve. Disconnecting the layer removes its curve and can be undone.

## Graph Editor

Open **View → Graph Editor** with **Shift+F6**, or use the curve button at the right of a Timeline header. The clock button switches that panel back to the Timeline. You can also choose Graph Editor from any panel picker and dock both views together.

1. Key a Transform property at two or more frames. Select the property in the channel list. The horizontal axis measures frames and the vertical axis shows the property value. The blue playhead follows the project clock.
2. Select a key diamond. Press **T** and choose **Bézier** to shape the segment that follows it. A handle at the next key controls how the segment ends. Drag either circular endpoint to adjust timing and slope. Dragging a Smooth handle converts that segment to Bézier.
3. Use **V** or the handle menu to set the tangent type. **Auto Clamped** flattens peaks and valleys, **Automatic** follows neighboring values, and **Vector** points at the neighboring keys. **Aligned** keeps both handles on one line. **Free** lets each side move independently. **Alt-drag** breaks alignment. Changing the handle type converts adjoining segments to Bézier.
4. For precise edits, choose **Key**, **Left handle** or **Right handle** in the header. Enter a key's frame and value or the handle's X (fractional frame) and Y (value). Scrub between keys to check the pose, then press **Space** to play.

| Control | Action |
| --- | --- |
| Click a channel / eye | Focus related curves / show or hide a curve. Alt-click an eye to isolate it. |
| **Shift-click** / **A** | Toggle individual keys or select all keys on visible curves. **Ctrl+C** and **Ctrl+V** share the Timeline clipboard. A color key includes all three components. |
| **G** / **S** | Move or scale the selection. Press **X** to constrain time or **Y** to constrain values. |
| Drag a key / Shift-drag | Move or copy the key in time and value. Dropping on an existing frame replaces its key. Esc cancels a drag. |
| **Ctrl+click** or double-click empty graph space | Insert at the pointer's frame and value on the active curve. |
| **I** / **Alt+I** | Insert or remove a key on the active track at the playhead. |
| **Delete** or **X** | Delete the selected keys. Undo and redo are shared with the Timeline. |
| Wheel / middle drag / **Home** | Zoom around the pointer, pan or fit visible curves. Shift-wheel zooms time and Alt-wheel zooms values. |

RGB curves share key times and interpolation, with separate handles for red, green and blue. Retiming or deleting a color key affects all three components. Playback respects property limits such as 0–1 for roughness. The .uv file stores keys, interpolation, handles and the panel layout. Zoom and channel visibility are local to each open graph view.

## Edit parameters

Hover over a parameter or its label and press **Ctrl+C**. Move to a compatible parameter and press **Ctrl+V** to paste. The system clipboard also accepts plain numbers, expressions, Boolean values, option names and colors such as `#2A7FFF`. **Backspace** restores just the hovered parameter to its default. While typing, these shortcuts edit the text.

Click a numeric field and type a calculation such as `(2 + 3) / 4`, `2^6`, `sqrt(2)` or `sin(pi / 2)`. Press **Enter** to store the result. Expressions work in grouped edits too. The app ignores invalid expressions and applies the limits of each field.

- Use `+`, `-`, `*`, `/`, `%`, `^` or `**` and parentheses. Constants include `pi`, `tau` and `e`.
- `sin`, `cos` and `tan` use radians. Use `radians(45)` to convert degrees. Other functions include `degrees`, `sqrt`, `abs`, `floor`, `ceil` and `round`.

Hold the left mouse button and drag up or down across numeric fields. The selected fields turn purple.

- Keep holding and drag sideways to adjust the values together from their starting values. Hold **Shift** for smaller steps. Release to confirm.
- Release after the vertical drag to type a shared value. Press **Enter** to apply it. Each field keeps its own limits.
- Press **Esc** to cancel. **Ctrl+Z** undoes a grouped node edit in one step.

The same gestures work on grid dimensions, snapping increments and 3D cursor coordinates.

### Link node parameters

Open [Parameter-Links.uv](examples/Parameter-Links.uv) and press **Space** over the Timeline. The **Pulse** controller's Translation X changes the knot's Tube radius, which in turn controls the material's Roughness.

1. Select the destination node and expand **Parameters** in Properties. For a linked animation channel, click the purple link icon beside its value to jump to the link.
2. Select a field, then open **Link from**. Choose a compatible field on the same node or another node. For example, link **Roughness** on a Material to **Translation X** on a Transform.
3. Animate the source or change its value. Roughness follows Translation X within its own 0–1 range. Select **Use own value** to remove the link and resume the destination's own animation.

The inspector lets you edit the authored **Base** and shows the **Animated** value from the viewport timeline and the final **Evaluated** value used by geometry and rendering. The timeline open for editing can be different. A link takes precedence over the destination's keys. Auto Key skips linked destinations. **Reset base** restores the property's default without removing its animation or link.

**Copy ID** copies a reference such as `2.translation_x`. Renaming a node keeps its references valid. Duplicating both ends copies their connection. Duplicating only the destination keeps its existing source. Removing the source restores the destination's own value. A circular link is rejected and the previous connection stays in place. Save the project as a `.uv` file to preserve links.

Built-in parameters include transform axes and pivots, geometry and modeling settings, scan operations, deformers, per-target blend and bone weights, and material surface properties. Float and RGB channels support keyframes. Integers, toggles and compatible choices also support direct links. Individual shader-tree sockets, file paths and mesh data are outside this first set of adapters.

## Driver Editor

Open [Driver-Editor.uv](examples/Driver-Editor.uv) and press **Space** with the pointer over the Driver Editor. The knot's Tube radius pulses with time. A second driver reads that radius and adjusts material Roughness.

1. Right-click a keyframe diamond or select a field in **Node Properties → Parameters** and click **Add Driver**. You can also use **View → Driver Editor**, **Shift+F7**, or the editor picker in a panel header.
2. Select the destination node and parameter in the header. Click **+ Variable**, name the variable, and select the source node and property. Each variable reads its source's final evaluated value. Use `base` or `animated` to read the destination's own values.
3. Type an expression or start with **Presets**. The plot previews your draft. Select a variable in the **X** menu to inspect the response to that input, or choose **Frame** and drag the plot to scrub time. The plot samples the range, so very brief changes may fall between samples.
4. Click **Apply Driver** or press **Enter** in the expression field. Applying replaces any direct link on that parameter. **Revert** discards the draft. Apply before switching targets or saving. Click the purple **ƒ** beside a driven channel to reopen it.
5. **Mute** temporarily restores the destination's animation or base value. **Remove** deletes the driver and keeps existing keys. **Ctrl+Z** and **Ctrl+Y** undo and redo changes. Save a `.uv` project to keep applied drivers and the editor layout.

| Expression | Result |
|---|---|
| `animated + 0.1 * sin(tau * time)` | Add a one-second oscillation to the current viewport animation. |
| `base + 90 * time` | Rotate 90 degrees per second from the base rotation. |
| `clamp(2 * width, 0, 1)` | Drive a bounded scalar from a variable named `width`. |
| `1 if frame >= 24 else 0` | Switch on at frame 24. |
| `255 if channel == 0 else animated` | Set red to full and keep the animated green and blue components. |

`frame` is the project playhead and `time` is `(frame - 1) / fps` in seconds. Drivers use the timeline selected for the viewport. The timeline open for editing can be different. Variable names are case-sensitive identifiers. The **Help** menu lists operators, constants and functions. Trigonometry uses radians.

Drivers support registered floats, integers, toggles and RGB colors. Integers round to the nearest whole number. Nonzero values turn toggles on. RGB uses 0–255 and runs once per component with `channel` set to 0, 1 or 2. **Auto** reads a matching RGB channel for a color destination and red for a scalar destination. You can also choose R, G or B explicitly. Results respect the destination's limits.

The native evaluator supports up to 32 variables and 1,024 bytes per expression, with bounded nesting and operation counts. Expressions cannot execute arbitrary Rust, Python or system commands. Unknown variables, syntax errors and circular references block Apply. If a valid expression encounters a math error during playback, that frame uses the animated value. Red points indicate failed samples. Removing a referenced node removes affected drivers and restores their destinations' own values.

### Rust parameter API

Run `cargo run --example parameters` for sampling and linking two parameters or `cargo run --example drivers` for [two chained drivers](examples/drivers.rs). The library exposes [typed descriptors, values and a registry](src/parameters.rs), a [dependency graph](src/dependency.rs) and [drivers, variables and a frame clock](src/drivers.rs). Both examples run without opening a window.

Use `Driver::new(expression).with_variable(name, source)`, then `Registry::set_driver(&target, Some(driver))`. Set the clock with `set_clock`, call `evaluate` and read `get` and `driver_error`. Pass `None` to remove a driver. The registry compiles drivers when connections change and shares one evaluation order across drivers and direct links.

Register each property with a persistent node ID, a stable key and a typed default. Set its bounds and animation and link permissions on the descriptor. Batch changes with `set_base` and `set_sample`, pass source–destination pairs to `set_links`, then call `evaluate`. Read the three value layers with `get`. Passing `None` to `set_sample` removes the animation sample. The registry validates changes to the complete set of links before replacing its previous evaluation order. Subsequent evaluations visit changed parameters and their dependents.

## Rust add-ons

The [Rust SDK and authoring guide](sdk/README.md) show how to register mesh generators and topology-preserving position modifiers in the vertical Node Editor. Custom nodes use the existing parameter controls, links, drivers and keyframes.

1. Build [Wave Tools](examples/wave-addon/src/lib.rs) with `cargo build --release -p uv3d-wave`.
2. Choose **File → Add-ons… → Load library…** and select `target/release/uv3d_wave.dll` on Windows.
3. Open [Wave-Tools.uv](examples/Wave-Tools.uv) and press **Space** over the viewport to play. To build it yourself, press **Tab** over the Node Editor, place **Wave Grid**, then add **Wave Ripple** with the grid selected.

Only load trusted libraries. They run in the uv3D process. Loading applies to this session unless you enable **Load this library at startup**. Projects preserve missing nodes and their settings, and never load executable code from project paths.

## Project files

You can open a project directly with `uv3d "path to model.uv"`. To register the running copy of uv3D as an option for opening `.uv` files in Windows Explorer, run `.\uv3d.exe --register-project-files` from its folder. Registration applies to the current user, includes the cube icon and respects existing default apps. Repeat after moving the executable.

| File menu | Shortcut | Action |
|---|---|---|
| New Project | **Ctrl+N** | Start with an empty graph, default workspace and fresh undo history. |
| Open Project… | **Ctrl+O** | Open a `.uv` project or an older `.uv3d` file. |
| Open Recent | | Choose from the last ten successfully opened or saved projects. Hover for the full path. **Clear Recent** keeps the files on disk. |
| Recover Autosave | | Open a recovery snapshot as an unsaved copy. Save it under a new name to keep the original file. |
| Version History | | Start an incremental project or open an earlier revision as an unsaved copy. |
| Missing Assets… | | Search for and relink moved textures, meshes and attribute sources. |
| Save | **Ctrl+S** | Choose a `.uv` file the first time, then update the current file. Saving a legacy project asks for a new `.uv` destination. |
| Save As… | **Ctrl+Shift+S** | Choose a new file. Subsequent saves go to that file. |

An asterisk in the title bar marks unsaved edits to the graph, camera, layout or tool settings. Finish or cancel active transforms, brush strokes and node placement before saving. Creating a project, opening another one or closing the app with unsaved edits brings up **Save**, **Don't Save** and **Cancel**. A failed or cancelled save leaves your work open.

Ordinary project files use versioned JSON. They store the graph, node positions, connections, names, visibility, parameters and all attribute values, including inactive resolutions and edits to loaded masks. You can reopen a project without the original attribute files. **Reload** still uses the path recorded on the corresponding Load node.

**File → Version History → Save incremental project as…** starts a new, self-contained `.uv` file. **Ctrl+S** appends the changed nodes, their order and the workspace state. Each revision has a checksum. The file grows as you save. Use **Save As…** with a different filename to write a compact snapshot compatible with the ordinary format. Earlier releases cannot read the incremental format. If the last write was interrupted, uv3D opens the last complete revision and asks you to save to a new file.

**File → Missing Assets…** checks linked material images including nested groups, viewport textures, OBJ sources and loaded attributes. For UDIM sets it checks the linked tile. Choose **Search folder…** to search subfolders by filename. Review the unique matches, use **Locate…** for duplicates or unmatched paths and **Skip** to remove a proposal. **Relink** updates the paths in one batch while keeping embedded mesh and attribute data. Save the project to keep your changes.

The project also restores the panel layout, camera, editor pan and zoom, grid, snapping, overlays, modes, selections and paint settings. Opening a project starts a fresh undo history. An invalid file leaves the current project in place.

Click the active node's name at the top of **Node Properties** to rename it. **Enter** confirms and **Esc** cancels. Adding, duplicating or renaming a node automatically resolves conflicts with a numbered suffix such as **Cube.001** or **Cube.002**. Connections follow node IDs, so renaming keeps all wires intact.

While a project has unsaved changes, uv3D schedules a background recovery snapshot every two minutes. It waits for active edits and writes each snapshot to a temporary file before replacing one of two rotating copies. Windows stores these in `%APPDATA%\uv3D\Recovery`. Untitled projects share one pair of slots. Use **File → Recover Autosave** after an interruption. Only completed snapshots appear here. Finish a retopology session with **Create mesh** to include the new mesh in the graph and recovery files.

## Scan and sculpt workflow in v0.3.0

Start with **File → Import PLY or GLB…** or the existing **Load OBJ** node. Select a mesh, then open **Scene → Mesh processing** or press **Tab** over the Node Editor. Editing a node leaves its input available for comparison. Large previews run in the background. The status bar indicates when the viewport is still displaying the input.

| Node | When to use it |
|---|---|
| **Mesh Analysis** | Inspect open boundaries in orange, non-manifold edges and degenerate faces in red, inconsistent winding in violet and isolated vertices in blue. The inspector reports counts. |
| **Mesh Repair** | Merge exact duplicates at zero weld distance or weld nearby points in world units. Remove collapsed and duplicate faces and unreferenced vertices. Optionally correct winding and cap simple loops up to the specified edge count. Check open borders before enabling caps. |
| **Register Scans** | Select the moving mesh first and the fixed reference second. This rigid closest-point fit samples up to 16,384 vertices per iteration. Limit correspondence distance and lower the inlier fraction for partial overlap. Start with **Rigid Alignment** and landmarks for large rotations. Follow registration with **Soft Alignment** for local wrapping. |
| **Voxel Remesh** | Rebuild a quad surface at 16–384 cells along the longest axis. Enable volume filling for closed objects. Open sheets can produce two sides. Additional smoothing softens the grid pattern. |
| **Decimate** | Set the fraction of triangles to keep, maximum relative error and optional boundary lock. UVs influence simplification and the output carries surviving colors. Constraints may prevent reaching the exact target. |
| **Geometry Cache** | Reuse an evaluated mesh. **Freeze geometry** stores positions, connectivity, UVs, colors and materials inside the project and skips upstream nodes. **Resume live input** reconnects updates. **Clear evaluated meshes** on the Mesh processing menu releases temporary caches. |
| **UV Unwrap** | Generate and pack charts with an angle limit, distortion threshold, tile size, padding and optional existing seam constraints. Extra pages use UDIM coordinates. Add a **UV** node set to **Auto** to inspect and edit the result. |

Repair and voxel remeshing generate fresh topology and discard UVs and paint. Keep the original branch for projection. To compare a scan with its simplified mesh, select the two nodes in the order required by each command.

### Multiresolution and reprojection

**Scene → Multiresolution sculpt → Subdivide and sculpt** creates a base Sculpt node if necessary, then adds a Catmull–Clark subdivision and a new Sculpt node. Use **Lower level** and **Higher level** to switch. Each level keeps its own layers. Editing the coarse shape updates finer levels while their local offsets stay attached to matching vertex indices. Changing upstream connectivity may make those offsets inactive.

Select the source first, then the destination. **Scene → Reproject sculpt** creates a Sculpt node on the destination with the original source connected as a reference. **Project surface detail** offsets destination vertices to their nearest source triangles. **Transfer layers, masks and paint** uses the source Sculpt node's undeformed input for correspondence and transfers each layer individually, including visibility, strength, locks, colors, masks and face sets. Set a maximum world distance to avoid reaching across gaps. Zero allows any distance.

### Manual retopology

Select the reference and choose **Scene → Manual retopology…**. Click four corners in order to draw a quad, or enable **Triangles**. Nearby corners snap together. **Continue strip** carries the last edge into the next face. **Shift** and left drag move a point along the reference. **Relax** evens the spacing of interior points and projects them back to the surface. Orbit with middle drag, pan with **Shift** and middle drag, and zoom with the wheel. Right-click, **Backspace** or **Ctrl+Z** undo a drawing action. **Create mesh** commits the faces to a separate editable mesh and hides the reference. **Cancel** discards the session.

### Texture baking and exchange

Select the high-resolution source first and the UV destination last. For a self-bake, select only the UV mesh. Open **Scene → Bake texture** and choose a tile, resolution and pixel padding. Tangent normals use positive Y. Displacement is a 16-bit grayscale PNG with zero at mid-gray and the selected positive and negative range in world units. Color includes vertex paint and material color. Ambient occlusion uses hemisphere rays with adjustable length and sample count. Projection uses the nearest triangle, so separate tightly overlapping parts for predictable results. Baking supports cancellation before writing the PNG.

**File → Export selected PLY…** writes binary little-endian polygon geometry with normals, RGB and face-corner texture coordinates. Import accepts ASCII and both binary byte orders. **Export selected GLB…** writes static triangles or point geometry with normals, colors and the first UV set. GLB import flattens the active scene's node transforms, converts Y-up coordinates to Z-up and reads embedded geometry. Existing vertex colors become a paint layer on import. Mesh exchange excludes animation, skinning, texture images, loose lines and the procedural graph. Save a **.uv** file to retain editable nodes.

See [dense-mesh measurements](PERFORMANCE.md#scan-processing-in-v030) for benchmark inputs and limitations.

## Curves and spline attributes

Press **Tab** in the node editor and search for a curve primitive.

- **Curve Circle** creates a closed circle in the XY plane centered at the origin. **Radius** defaults to 1 m. **Resolution** sets the number of points around the circle, from 3 to 4096, with a default of 32. Use 3 for a triangle or 6 for a hexagonal profile.
- **Curve Line** connects two XYZ positions. **Start** defaults to (0, 0, 0) and **End** to (0, 0, 1) in meters.
- **Bézier**, **Polyline**, **NURBS** and **B-Spline** each start with five editable control points at different heights. The searches `bezier` and `bspline` work too.

With no curve outputs selected, add **Curve** and use **+ Add spline** in its properties to start drawing. To connect existing splines, select several primitives and add **Curve**. Its group input accepts any number of curve outputs, including other Curve nodes. Edit local splines in its properties and connected splines on their source nodes.

- Use **Point** to choose a control point, or click it in the source node’s Edit Mode. Edit its position, insert a point after it, or remove it. **Cyclic** closes the path. **Resolution** sets the samples per span on smooth splines.
- Bézier handles are offsets from the point. B-Spline and NURBS have a degree from 1 to 6, limited by the control count. NURBS also has a positive weight per point. Smooth B-splines use clamped uniform knots on open paths and periodic knots on closed paths.
- **Point Attribute** stores a typed value per control point. **Spline Attribute** assigns one value to a whole spline. In Edit Mode click a control point or a path, Shift-click to extend, then press **Enter** to assign or **Delete** to clear. In Paint Mode brush over points or paths. The **Visualization** setting controls the preview.
- Add **Transform** with either attribute selected to use it as a mask. Moving, rotating or scaling selected controls in curve Edit Mode creates a Point Attribute and a Transform. Changing the display resolution preserves the mask. Inserted points start with the point attribute’s default and inherit the spline value.

Curve data and attributes are saved in the project. Use a curve’s output directly for Transform, Material, Curve, Join Curve or either curve attribute node. Use **Extrude Curve** or **Curve to Mesh** to create geometry for mesh modifiers and OBJ export.

### Shape a Bézier curve with handles

1. In Edit Mode select an anchor to show its handle tips. An interior anchor has two tips. Each open endpoint has one.
2. With Move or Tweak active, drag a tip to bend that side of the curve. You can also click a tip and use **G** to move it, **R** to rotate it around the anchor, or **S** to change its length. Axis constraints and numeric input work with all three shortcuts.
3. Click the anchor to return to moving the control point and both handles together. Handle edits change the source spline and leave its point attributes intact.

### Expose a NURBS knot as a corner

1. Select a NURBS spline and click **Expose knots** in Node Properties. In Edit Mode you can also press **K** or choose the diamond tool on the left. This also works on NURBS splines inside **Curve** and **Join Curve**.
2. Hover anywhere on the path to preview a corner. Click between diamonds to insert a knot exactly along that span, or click a hollow diamond to expose an existing knot. A diamond with a dot selects an existing corner or open endpoint. **Esc** cancels the tool.
3. Drag the gizmo or press **G** to move the corner. The path passes through it and can turn sharply there. Move the neighboring controls to shape the two sides. Press **K** again to expose another knot.

The tool inserts weighted controls to preserve the source shape and selects the corner with the Move gizmo. It updates point weights from earlier viewport moves to preserve their effect. Other point attributes keep their assignments, so masked rotations or scaling can change the displayed shape. **Smooth corner** releases the selected corner while keeping the added controls. **Ctrl+Z** undoes the insertion itself.

### Branch one spline from another

1. Select the spline nodes and add **Curve**, or select an existing **Curve** or **Join Curve** node. Open **Branches** in Node Properties.
2. Click a control point in Edit Mode to set the parent and junction. You can also choose **Parent spline** and enter a **Point** number or use **Path %** to place the junction between points. On NURBS and B-Splines, the junction follows the smooth path at the parameter associated with that control point.
3. Use **Connect spline** and choose **Start** or **End** on an open spline. On **Curve**, you can also click **+ Add branch** to grow a new two-point polyline and then move its free tip.

The attached endpoint follows the parent as you edit it. Several branches can share a junction, and a branch can have branches of its own. Each child has one parent. Use **Edit attachment** to change the endpoint or slide the junction, or **Disconnect** to restore the endpoint’s own position. Removing a parent point releases branches attached to that point.

### Join curves and their attributes

1. Press **Tab** and search for **Join Curve** or **JC**. The node connects visible curve outputs from left to right and hides their individual previews. Meshes stay visible. Each spline keeps its type, control points, settings, transform and material. Editing a source updates the joined result.
2. Drag additional curves to the **wide green input**. The green output carries all the splines as one curve object. Right-click the input to disconnect a branch.
3. Connect **Point Attribute** and **Spline Attribute** outputs to the **wide orange input**. You can also connect an entire attribute group from another Join Curve. Fields merge by attribute name and domain. A Point field named `Influence` stays separate from a Spline field with the same name. Missing values are zero.
4. Right-click the **wide orange output** to expose an attribute. Click its round socket to preview the weights or drag it to the mask input of a Transform on the joined curve.

### Convert between curves and meshes

For a straight extrusion, select a curve and add **Extrude Curve**. Set **Distance** to control the depth. Negative values reverse the extrusion. **Auto** chooses a direction perpendicular to the path plane, or choose world **X**, **Y** or **Z**. Open paths form strips of quads. On closed paths, enable **Fill Caps** to close both ends. Branches share a vertical edge at each junction. A distance of zero outputs just the path edges.

For a quick cylinder, add **Curve Line** and **Curve Circle**. Select the line, Shift-click the circle, then add **Curve to Mesh**. Enable **Fill Caps** to close both ends. Change the line’s endpoints to aim the cylinder and the circle’s radius and resolution to adjust its cross section.

- **Curve to Mesh** samples each input spline at its current resolution. With only **Curve** connected, branches share a vertex at each junction, splitting an edge if necessary. Cyclic splines close the chain without duplicating the first point. With a profile connected, each spline sweeps a separate surface.
- To sweep a surface, select the path first and the profile second, then add **Curve to Mesh**. You can also connect them manually to the left **Curve** and right **Profile Curve** inputs. Each profile spline follows each path. The path supplies the material. Center the profile around the origin and use a Transform to adjust its size. XY, XZ and YZ planar profiles are supported.
- **Fill Caps** is off by default. Turn it on to add a polygon to each end of an open path with a cyclic profile. Open profiles form ribbons. Cyclic paths join their last ring to the first.
- **Mesh to Curve** turns connected edge chains into polyline splines. It splits chains at junctions, preserves closed loops and skips isolated vertices. The optional orange **Selection** input accepts an Edge Attribute from the mesh. Unconnected means all edges. A connected field includes only edges with nonzero weights.
- To convert a selection directly, select mesh edges in Edit Mode and add **Mesh to Curve** in the node editor. It captures the selected edges in an Edge Attribute. You can also select an existing Edge Attribute before adding the node to connect its mesh and selection together.

These nodes update when their inputs change.

## Load and save OBJ meshes

1. Press **Tab** in the node editor, choose **Load OBJ**, then click **Load OBJ…** in Node Properties. The viewport frames the mesh. Use the green output for editing, attributes, transforms and joins.
2. Select the mesh you want to export, add **Save OBJ**, then click **Save OBJ…** and choose a destination. The node exports its green input, including transforms, masked edits and joined parts. It only writes when you click the button. An input with no vertices leaves the destination file untouched.
3. Save your **.uv** project to embed the imported mesh. **Reload** reads the original OBJ again. If loading fails, the existing mesh stays in place. Undo restores changes in the graph and leaves exported files on disk intact.

Import combines object and group records into one mesh, preserving vertex order, triangles, quads, n-gons and UV seams. Each polygon remains a single editable face on import and export. The viewport triangulates faces for display and picking. Internal diagonals stay out of wireframes and edge selection. Export writes one object per joined part in world coordinates. The viewport recalculates normals. Meshes with only vertices or loose edges round-trip as OBJ vertex and line records. OBJ material libraries, custom normals and explicit point primitives are outside the current import and export support.

## UV editor

Select a mesh and use **Tab → UV** in the Node Editor. Selecting the UV node opens a 3D checker on the left and the UV layout on the right. Drag the divider to resize them or choose **UV only** for a larger canvas. Select another node to return to the ordinary viewport.

**Auto** keeps imported OBJ coordinates, seams and tile positions. It generates a box projection for missing UVs. **Box** projects along the dominant face normal and packs the resulting charts. **XY**, **XZ** and **YZ** flatten along a single plane, so front and back faces can overlap. **Faces** gives every polygon its own island. Changing projection clears manual UV edits. Use **Ctrl+Z** to undo.

- Pick **Island**, **Face** or **Vertex**, then click in either pane. Shift-click toggles the selection. Drag empty canvas space to box select. **A** selects all and **Alt+A** clears the selection.
- Choose **Move**, **Rotate** or **Scale** with **G**, **R** or **S**, then drag in the UV pane. Hold **Ctrl** to snap translation to 0.01 units or rotation to 15° steps. **Esc** cancels the drag. Node Properties also provides numeric U and V positions, flips and a 90° rotation.
- **Detach faces** separates the selected faces along their UV boundary. **Weld** averages selected UVs that belong to the same mesh vertex. **Relax** redistributes selected interior UVs using the 3D surface and keeps the island border fixed.
- **Pack islands** moves all islands into the first unit tile with a common scale. This replaces a multi-tile layout. Use the numbered **Frame tile** buttons to inspect individual UDIM tiles while keeping their locations.
- Middle-drag pans the canvas. Drag in 3D to orbit and Shift-drag to pan. Scroll zooms the hovered pane. **F** frames the selection or mesh and **Home** shows all UVs.

Edits are stored on the node. **Reset UV edits** returns to the chosen projection. Connect **Save OBJ** downstream to write the texture coordinates and per-corner indices. The checker is a viewport preview. It does not change the mesh material.

## Boolean

1. Select two closed meshes in order. The first is **Mesh A** and the second is **Mesh B**.
2. Press **F3**, type **Boolean** and press **Enter**. You can also use **Tab** in the Node Editor or **Scene → Mesh processing → Boolean**. When building the graph by hand, connect A on the left and B on the right.
3. Choose the operation in Node Properties. **Difference** cuts B out of A. **Union** combines both volumes. **Intersection** keeps only their overlap. You can search for the specific operation in F3.

For example, move a second default cube one unit along X. Difference leaves half of the first cube. Move the second cube upstream to adjust the cut, or press **M** over the Node Editor with Boolean selected to bypass it.

The node evaluates transformed and deformed meshes in world space. The result uses the first material of A and generates new triangles without UVs or paint. Unwrap or transfer detail after the cut. Disjoint solids have an empty intersection, and removing all of A also gives an empty mesh. If a mesh is open or has inconsistent winding, the node reports an error and shows A. Use **Mesh Analysis** and **Mesh Repair** to check the inputs.

Boolean operations use [boolmesh](https://github.com/komietty/boolmesh) under the Mozilla Public License 2.0. The dependency version is recorded in `Cargo.lock`.

## Join a cube to the starter mesh

1. Choose **Add → Cube**. Set its edge length with **Size**.
2. With Cube selected, choose **Add → Transform** and set **Translation X** to **4 m**. Press **F** over the viewport to frame both meshes.
3. Choose **Add → Join Mesh**. It connects the visible nodes and switches their individual previews off. Each input keeps its transform and material.
4. Drag each additional mesh’s bottom output to the same wide green **group socket** on top of Join Mesh. Turn off the new source’s eye to display it only through the join.
5. Hover over the group socket to see the connection count. Right-click it to disconnect one mesh by name. If only one mesh is connected, right-click removes that link immediately.

Join Mesh combines geometry into one indexed mesh. Overlapping surfaces and separate vertices are preserved. Subdivision refines each part separately. Loop Cut follows a ring on one part.

Connect each branch’s attributes or entire attribute group to the **wide orange input** on Join Mesh. Set **Attribute name** in Node Properties to share a name across branches. Leaving it blank uses the unique node name.

Join Mesh combines attributes when both name and domain match. For example, two vertex attributes named `Weight` become one vertex field, while a face attribute named `Weight` stays separate. Missing branches get the neutral value for the type, such as zero for weights. Matching defaults stay implicit. Standard Boolean masks and Float weights combine as Float. Use the same data type for other fields with matching names and domains. If several definitions apply to one branch, the closest one along its mesh wire wins. For a tie, the first connected definition wins.

## Carry attributes through topology changes

1. Connect the mesh to the modifier’s green input. Create attributes on that same input mesh and give them descriptive names.
2. Drag any number of vertex, edge or face attributes to the **wide orange input**. The round orange input still controls which elements the modifier edits. You can connect the same attribute to both. Adding **Subdivision** with an attribute selected connects the mesh and attribute for you.
3. To chain modifiers, connect both the green mesh wire and the wide orange **Attributes** wire to the next modifier. Hover over the orange socket to see the names. Right-click the group input to remove a wire.
4. Right-click the **wide orange output** on Join Mesh or a modifier. Choose an attribute by name and domain to add a round orange output to that node. Click that socket to preview weights and press **Esc** to exit. Drag it to a mask, filter or Save Attribute input. Dragging the wide output straight to a single input exposes and connects the first compatible attribute.
5. To disconnect a wire, right-click an output and choose its destination, or click **×** beside the wire in **Node Properties → Connections**. Right-click a round attribute socket and choose **Remove output socket** to remove it and all its outgoing wires. Existing projects with Get Attribute nodes still open.

The original attributes stay editable upstream. Subdivision follows the chosen smoothing method. Loop Cut follows the slide position. Duplicated corners keep their weights, split edges and faces inherit their parent values, and welded vertices and combined faces average their inputs. New elements without a source start at the field default. Automatic Boolean interpolation uses a 50% threshold. Unaffected parts pass through unchanged.

## Subdivision and Loop Cut

Select a mesh and use **Tab** in the Node Editor to add either modifier. You can stack them, edit their settings later, undo with **Ctrl+Z** and save the graph in a **.uv** project. Both modifiers preserve OBJ UV seams.

**Subdivision** defaults to **Catmull-Clark** with one level of smoothing. Choose **Simple** to add geometry while keeping the original shape. Each level creates one quad per face corner, so a triangle becomes three quads and a six-sided face becomes six. Set **Levels** from 1 to 6, or use 0 to bypass the node. Press **W** in the viewport to see the edges.

To keep a rim sharp or pin a corner, create a **Vertex Attribute** or **Edge Attribute** on the mesh going into Subdivision. Select or paint the elements there, then connect the attribute output to the matching round orange socket. The inputs from left to right are **Mesh**, **Vertex Crease**, **Edge Crease** and the wide **Attributes** input for transferring fields.

- **Vertex Crease** holds a vertex at its original position at weight 1.
- **Edge Crease** keeps the two halves of an edge sharp at weight 1. Two sharp edges form a crease through a vertex. Three or more hold a corner. To pin the end of a single sharp edge, also use Vertex Crease.
- Use a Boolean attribute for full creases or a Float attribute for softer edges. Values are clamped to 0–1 and applied at every Catmull-Clark level. Empty inputs or zero weights give ordinary smoothing. Simple ignores crease weights.

**Loop Cut** uses the active edge in Edit Mode when added from the menu. You can also create it directly in the viewport.

1. Select the mesh and press **Ctrl+R** over the viewport. Hover near an edge of a quad to preview the cut in yellow.
2. Scroll to choose the number of cuts and left-click to confirm. **Esc** or right-click cancels. In Edit Mode the new loop edges are selected for the next transform.
3. Use **Pick Edge** in Node Properties to change the ring. **Edge** and **Mesh part** count from 1. **Cuts** ranges from 1 to 64. **Slide** moves all cuts together along the crossed edges, with 0 for even spacing and a range of −0.99 to 0.99.

The cut follows opposite edges across quads. It stops at a boundary or an n-gon. The cut adds vertices to the n-gon’s outline or divides a neighboring triangle into a fan to keep the surface connected. If a ring crosses itself, twists or encounters a non-manifold edge, Node Properties shows a warning and the affected part keeps its input geometry. The same applies if a refinement would exceed the viewport buffer limit.

**Edge masks** can drive Loop Cut through the orange input. Select an Edge Attribute and add Loop Cut to connect both inputs automatically. Each positive edge selects its ring. Multiple edges on the same ring count once, and crossing rings form a grid on quads. Disconnect the mask to use **Pick Edge** again.

## Extrude, Inset and Bevel

Select a mesh, press **Tab** over the viewport for Edit Mode and select elements. Press a shortcut and move the pointer to preview the result. For **E**, move right or up to extend and left or down to retract. For **I** and **Ctrl+B**, move farther from the starting point to increase thickness or width. Scroll during **Ctrl+B** to change the segment count.

Type a number or expression such as `1/4` to override the mouse. **Backspace** edits the value and **Delete** returns to mouse control. Left-click or press **Enter** to confirm. Right-click or press **Esc** to cancel and keep the original selection.

Confirming creates an Attribute node containing the selection and connects it to the modifier’s orange mask input. The green input carries the original mesh. **Ctrl+Z** undoes both nodes together.

| Shortcut | Node | Controls |
| --- | --- | --- |
| **E** | Extrude | Set a signed **Distance** along **Normals** or a local X, Y or Z axis. Faces form caps with side walls. Edges form strips. Isolated vertices extend into loose edges, visible in Edit Mode or with **W**. |
| **I** | Inset | Adjust **Thickness** to create a rim and **Depth** to move the inset faces along their normals. Select faces or all the vertices or edges around a face. |
| **Ctrl+B** | Bevel | Set **Width** and use 1 to 32 **Segments** for the edge profile. An edge mask selects edges, a face mask selects their borders and a vertex mask trims corners. Open borders trim their end corners. |

Try selecting the top of a cube in Face Mode, then press **I 0.36 Enter** and **E 0.72 Enter**. The new cap stays selected. Press **Ctrl+B**, type `0.2`, scroll up four notches and click to confirm a five-segment bevel.

Adjust the settings in Node Properties. To change the original selection, edit its Attribute node. Positive mask values include an element and zero excludes it. The mask and modifier must use the same mesh topology.

For Extrude and Inset, **Region** keeps neighboring faces together and **Individual** gives each face a separate rim. **Auto** uses a region when there is a border and separates faces on a fully selected closed surface. Each modifier also works from the node menu. With the orange socket empty it applies to the whole mesh. An empty or incompatible connected mask leaves the input unchanged.

## Fill an edge or face

Press **Tab** over the viewport for Edit Mode. Select elements and press **F** to create a **Fill** node.

| Selection | Result |
| --- | --- |
| Two vertices | Connect them with a new edge. |
| Three or more vertices | Create a triangle, quad or n-gon. Fill follows existing edges and orders loose vertices by position. |
| Open edge chain or two separate edges | Add the missing sides and make a face. |
| Closed edge loops | Cap each loop with one editable face. |

The new geometry stays selected. The original selection is saved as a **Vertex Attribute** or **Edge Attribute** on the orange mask socket. Edit that attribute to change the fill. **Ctrl+Z** undoes both nodes together. If the boundary crosses itself, branches or already has a face, **F** leaves the selection and graph unchanged.

Fill follows the winding of neighboring faces. Set **Face normals** to **Flipped** to reverse the new faces. A selection spanning joined parts uses their transformed positions and the first participating part’s material.

You can also search for **Fill** with **Tab** in the Node Editor. Without a mask it caps open boundaries on each surface, or uses all vertices of a mesh without faces.

## Grid Fill

1. In Edit Mode, press **2** and select the rim of a hole with an even number of edges, at least four. A closed loop of loose edges works too. You can also select just two opposite sides if each pair of opposite sides has equal edge counts.
2. Press **Ctrl+F** over the viewport and choose **Grid Fill** from the Face menu. **Enter** or **1** picks it directly. **Esc** and right-click cancel.
3. Use **Span** to set the number of columns. **0** fits the grid to the boundary automatically. On a regular 12-edge loop, automatic sizing creates a 3 × 3 grid. A span of **2** creates a 2 × 4 grid.
4. Change **Offset** to shift the starting corner around the rim, one vertex per step. Positive and negative values move in opposite directions and wrap around the loop.

The new quads stay selected. An **Edge Attribute** stores the original edge selection and feeds the Grid Fill mask. **Ctrl+Z** removes both nodes together. Invalid selections leave the graph unchanged. For an odd number of edges, press **F** to fill the loop with one polygon.

You can also find **Grid Fill** with **Tab** in the Node Editor. Without a mask it uses all open boundaries on each mesh part.

## Triangulate Faces and Tris to Quads

In Edit Mode press **3**, select faces, then open the **Ctrl+F** Face menu or use a shortcut directly.

| Shortcut | Node | Effect |
|---|---|---|
| **Ctrl+T** | **Triangulate Faces** | Split selected quads and n-gons into editable triangles. |
| **Alt+J** | **Tris to Quads** | Remove the shared diagonal between compatible pairs of selected triangles. |

Both shortcuts store the original selection in a **Face Attribute** and select the resulting faces. In vertex or edge selection, only complete face boundaries count. **Ctrl+Z** undoes the modifier and mask together. Adding either node with **Tab** in the Node Editor applies it to the whole mesh unless you connect a face mask.

For **Triangulate Faces**, **Beauty** favors well-shaped triangles. On quads you can also fix either diagonal or choose the shortest or longest one. Concave quads use the interior diagonal. On n-gons, **Clip** keeps the viewport triangulation.

For **Tris to Quads**, **Face Angle** limits the bend between triangles and **Shape Angle** limits how far each corner can deviate from 90°. Both default to 40°. **Compare UVs** protects UV seams by default. Unpaired triangles stay intact.

## Poke Faces

In Edit Mode, press **3**, select faces and choose **Ctrl+F → Poke Faces** (or press **5** in the menu). Each selected polygon gets one center vertex and a triangle for each of its edges. The new triangles stay selected. The original selection feeds the node through a **Face Attribute** mask. **Ctrl+Z** removes both nodes together.

| Parameter | Effect |
|---|---|
| **Offset** | Move the center along the face normal. Use positive values for peaks and negative values for dents. Zero keeps the center at its calculated position. |
| **Relative Offset** | Scale the offset by the average distance from the center to the corners of each face. Larger faces get proportionally taller peaks. |
| **Center Mode** | **Weighted Median** gives longer edges more influence. **Median** averages the corner positions. **Bounds** uses the midpoint of the face’s bounding box. |

You can also search for **Poke Faces** with **Tab** in the Node Editor. Without a mask it processes every face. For concave polygons, check that the chosen center can connect to every corner without crossing the boundary.

## Subset and Apply Subset

1. In Edit Mode, press **3**, select faces and choose **Ctrl+F → Subset**. This creates a Face Attribute and extracts the selected polygons into a separate mesh. You can also add **Subset** from node search with a Face Attribute selected. The wide orange input carries additional attributes onto the extracted geometry.
2. Move vertices on the subset or add a Transform. Keep the vertex order and polygon connectivity intact.
3. With the edited branch selected, add **Apply Subset**. The three top sockets take the original mesh, edited subset and original face mask, from left to right. When the edited branch leads back to Subset, the node fills these inputs for you. You can also connect them manually, including after saving and reloading the subset as OBJ.
4. Choose **Shared vertices** in Node Properties. **Subset** (default) moves the boundary with the edit. **Original** pins vertices that also belong to unselected faces or loose edges. Vertices belonging only to the subset always take its edited coordinates.

The full mesh keeps its topology, vertex order, UVs and material. A missing or incompatible input leaves the full mesh unchanged. Check the Result section for details. On a closed mesh, selecting just one face can leave every vertex shared, so **Original** can hold the entire face in place.

## Blend Shape

Select the mesh to deform first, then Shift-click the target meshes. Press **Tab** in the Node Editor and choose **Blend Shape**. You can also wire a single base mesh to **Deform** on the left, any number of targets to **Blend Shapes** in the middle, and optional masks to the wide orange **Vertex Attributes** socket on the right.

In **Node Properties → Blend Shapes**, each target has one row with its weight, vertex attribute, **Mute** and **Solo** buttons. Drag or type a weight from 0 to 1. Each weight starts at zero. With all other weights at zero, a weight of 1 matches that target and 0.5 moves halfway toward it. Contributions add independently. For example, a smile and a blink can both be at full strength. **Backspace** over a weight resets it. Right-click the wide socket to disconnect a target.

**Mute** skips a target without changing its weight or mask. **Solo** isolates one target at its current weight and mask, even if muted. Click another target’s **Solo** to switch, or click the active **Solo** again to restore the mix with its mutes. Narrow panels show **M** and **S**. Both settings are saved with the project.

To limit a shape to part of the mesh, connect one or more vertex attributes from the base mesh or a group of attributes. Choose a vertex attribute in the shape’s row. **Pair by Name** matches the target node name to the attribute name exactly. Missing or ambiguous matches leave existing assignments unchanged. You can reuse the same attribute on several shapes.

Each vertex receives the slider weight multiplied by its mask value, clamped to 0 through 1. For example, a weight of 0.8 and a mask of 0.5 apply 40% of the shape offset at that vertex. **Unpaired** uses the full slider weight everywhere. An empty paired mask with a zero default gives zero influence. If a paired field becomes invalid, only that shape is skipped. Choose **Unpaired**, press **Backspace** over its pairing, or disconnect the field to restore whole-mesh influence.

Use meshes with matching vertex order and connectivity. Each offset is measured from the base in world space, so align the meshes before blending. The output keeps the base mesh's materials, topology and attributes. An incompatible active target shows a warning and the other shapes continue to work.

## Transfer Morphs

1. Select **Base**, **Morph**, then **Destination** and choose **Tab → Transfer Morphs**. Base is the source before editing. Morph is the edited version and must keep Base’s vertex order and polygon connectivity. Destination can have different topology.
2. Line up Base and Destination in world space. **Closest surface** interpolates the motion of the nearest source triangle. **Rotate offsets** turns the gap between the meshes with the surface, useful for clothing around a bending arm.
3. Use **Strength** to scale the motion or enter a negative value to reverse it. Connect a destination **Vertex Attribute** to **Influence** to restrict the effect.

## Transfer Attributes

Connect the receiving mesh to **Destination** and drag source fields or an attribute group to the wide orange input. The fields supply their own source geometry. Expose a field from the orange output to use it downstream. The green output keeps the destination’s geometry.

**Closest surface** samples vertex attributes using their interpolation settings. It maps face centers to the nearest surface polygon and edge midpoints to the nearest edge. Fields retain their type, domain and default value.

Both transfer nodes offer two more mappings. **Nearest element** uses the nearest vertex, edge midpoint or face center. **By index** copies in element order and needs equal counts. **Max distance** uses world units. Zero removes the limit. Outside the limit, vertices keep their positions and fields use their default values.

## Surface Deform

Use a simple surface to drive a different mesh. In the Node Editor, select three meshes in order, press **Tab** and search for **Surface Deform**. The green inputs run from left to right.

| Input | What to connect |
| --- | --- |
| Source | The surface in its rest shape. |
| Target | The edited surface. Keep the Source vertex indices and polygon connectivity. A masked Transform on a branch of Source works well. |
| Deform | The mesh to move. It can have different topology and more detail. |
| Influence (orange, optional) | A Vertex Attribute on the Deform mesh. Its weights multiply Strength per vertex. |

With one mesh selected, the node connects it to **Deform**. With two, it connects **Source** and **Target**. You can also wire the three inputs manually. Only the Deform mesh goes to the output, keeping its vertex order, UVs and materials.

The node binds automatically in world space. Place Deform near Source where you want it to follow the surface. Editing Source or Deform rebuilds the binding. Editing Target reuses it. **Strength** blends from the original mesh at 0 to the full deformation at 1. Lower **Interpolation falloff** gives adjacent faces more influence on vertices away from the surface.

To control which vertices move, add a **Vertex Attribute** to the mesh feeding **Deform**. Choose **Float** for smooth weights or **Boolean** for an on/off selection. Assign values in Edit Mode or brush them in Paint Mode, then connect the attribute to **Influence**. You can also select Source, Target and the Vertex Attribute before adding Surface Deform to connect all four inputs automatically.

An unconnected Influence gives every vertex full strength. With an attribute connected, unassigned vertices stay fixed. A weight of 0.5 applies half the current Strength and 1 applies all of it. Painting new weights reuses the binding. Check **Weighted vertices** under **Result** to see how many vertices have nonzero weights.

If Source and Target are incompatible, the node leaves Deform unchanged and explains the issue under **Result**. Equal vertex counts alone do not guarantee matching topology.

## Mesh Deform

Use a simple closed cage to shape the mesh inside it. For example, enclose a detailed model in a cube, select the four top corners of the cube in Edit Mode and rotate them. The original cube is **Source** and the resulting Transform is **Target**.

1. Select the rest cage, the edited cage and the mesh to deform in that order. Press **Tab** in the Node Editor and choose **Mesh Deform**.
2. The three green inputs are **Source**, **Target** and **Deform**. Source and Target must share vertex indices and polygon connectivity. Deform can have its own topology. Only Deform goes to the output, preserving its materials, UVs and vertex order.
3. Optionally connect a **Vertex Attribute** from Deform to the orange **Influence** socket. A weight of 0 pins a vertex and 1 applies the full **Strength**. Use Float to paint a gradient. Leaving the socket empty applies Strength to all bound vertices.
4. Check **Result** for the bound count. Vertices on or inside the cage follow its edits. Vertices outside stay fixed, including those in the open space of a concave cage.

Binding uses [3D mean value coordinates](https://www.cs.rice.edu/~jwarren/papers/meanvalue.pdf). Changing Source or Deform rebuilds the binding. Changes to Target, Strength and Influence reuse it. Keep the cage simple because each bound vertex stores a weight for every vertex of its cage component. Use closed, consistently wound faces without loose edges or self-intersections. Separate cage components work independently. If they overlap, the first enclosing component in face order controls the vertex.

## Point pairs and alignment

Select the mesh you want to move (**Floating**) first, then Shift-click the target (**Fixed**). Press **Tab** in the Node Editor and choose **Select Point Pairs**. The two meshes can have different topology.

Enable **Sync Cameras** in the split viewport header or Node Properties to link both views. This works in **Select Point Pairs** and **Splines To Point Pairs**. The last pane you navigated sets the initial view. Orbit, pan, zoom or press **F** in either pane to move both cameras together. Each view uses its own mesh center and size, so inputs at different positions or scales stay in frame. Switch sync off to navigate independently. The setting is saved per node and defaults to off.

1. Click matching features in the two panes. The numbers determine which points go together. You can pick one side first or alternate sides. Hover over a marker to highlight its partner, drag to move it, or Ctrl-click to remove the pair.
2. Orbit each pane with the middle mouse button, pan with Shift and the middle button, and zoom with the wheel. Press **F** over a pane to frame its mesh. Picks follow their triangles as the input mesh deforms. Re-pick after changing topology or vertex order.
3. Place at least three pairs spread across the surface, away from a single straight line. Choose **+ Rigid Alignment** in Node Properties. The node fits rotation and translation to the pairs. Enable **Uniform scale** if the meshes differ in size.
4. Choose **+ Soft Alignment** on the rigid node to fit local differences. This reuses the fixed mesh and pairs. Soft Alignment keeps the floating mesh’s topology, UVs and materials. Click the fixed mesh’s eye icon to compare the two surfaces.

### Tune Soft Alignment

Start with the defaults. For a face, spread pairs over the forehead, cheeks, chin and nose, then add points or matching curves at the eyelids and along each lip. For nearby meshes, **Soft Alignment** can also fit directly without pairs. **Initial pose** estimates translation, rotation and uniform scale when at least three widely spaced pairs on a connected piece agree. Turn it off to keep your own starting pose.

The fit moves broad regions first, then refines individual vertices. Regions follow mesh connections so nearby layers can move independently. **Fit levels** sets the maximum number of passes. Small meshes automatically use fewer levels. **Iterations** controls the number of updates per level.

- **Adaptive stiffness** gives extra protection to unusually short edges in each neighborhood. Turn it off for uniform edge weights.
- **Detail passes** refines the final surface fit using updated normals. Lower it for noisy scans. Zero skips refinement. Landmark-only and direct projection modes skip these passes automatically.
- If matches jump between lips or fingers, lower **Normal angle** or set **Max distance** just above the expected gap. Zero distance removes the limit. Set the angle to **180°** to allow reversed normals.
- If features slide, add pairs there or increase **Point pairs**. Set **Surface** to zero for a landmark-only deformation.
- Raise **Start smooth** for broad motion and **End smooth** to resist scan noise. Lower **End smooth** for a closer fit. Setting both to zero uses direct nearest-surface projection and bypasses the normal and fold checks.
- **Prevent folds** limits local triangle inversions and collapse. Check for intersections between separate surfaces after large changes in pose.
- **Strength** and an optional floating **Vertex Attribute** on **Influence** blend the result without repeating the solve.

### Background previews

Soft Alignment and Fix Symmetry run large preview solves in the background. Transfer Morphs, Surface Deform and Mesh Deform also build large initial bindings there. The threshold is 1,024 vertices across the inputs. The status bar shows when the viewport is displaying the input temporarily. You can keep editing. Export evaluates the current graph to completion.

Changes to Strength or Influence reuse the solved fit. Soft Alignment reuses the fixed surface index across landmark and solver edits. Fix Symmetry reuses the part and vertex matches when you change side dominance. Transfer bindings are reused while their source and destination geometry and mapping stay the same.

### Mirror landmarks

In **Select Point Pairs**, turn on **X**, **Y** or **Z** in the split viewport header or under **Landmarks**. Combine axes for up to eight markers per click. Each pane reflects the pick across its mesh’s local origin and projects the copies onto the surface. Picks on a mirror plane count once. Click the corresponding feature on the same side of the other mesh to complete the set.

Enable **Topology** to follow matching polygon connections on a deformed or asymmetric mesh. It uses the selected axes and starts with **X** if none are selected. Each mesh needs matching connectivity across its own seam. You can turn Topology off before picking on a scan that lacks that symmetry.

Drag any marker to move its linked copies in that pane. **Ctrl-click** or **Remove last** deletes the whole linked set in both panes. Changing axes affects new sets. **Unlink mirrors** keeps all current landmarks and lets you edit them individually.

### Draw matching surface splines

Select **Floating** first, then Shift-click **Fixed** and add **Splines To Point Pairs**. Both inputs need mesh faces. Select the node to open the two drawing panes. Each pane has its own orbit, pan, zoom and **F** framing controls.

1. Click along a feature, such as a lip contour, to place controls. Right-click or press **Enter** to finish. For a closed loop, click the first point after placing at least three controls. You can also drag a freehand stroke and release to finish. **Esc** cancels the current drawing.
2. Draw the same feature in the other pane, starting at the corresponding end. Matching numbers and colors identify each pair. The two splines may have different numbers of controls. Both must be open or both closed. If you draw several splines on one side first, the other side fills them in order. Select a specific pair in **Surface splines** to override that order.
3. Drag a control to move it, drag a finished span to insert a control, or Ctrl-click a control to remove it. Shift-click an endpoint to continue the line. Alt-click starts a new spline over an existing one. Controls follow the underlying mesh triangles through deformations. Redraw affected pairs if the topology changes.
4. Press **D** over a pane to switch between editing and the sampled point pairs. **Per spline** sets the number of equally spaced samples. **Reverse fixed spline** flips just the selected pair. **Reverse fixed** flips all pairs, and **Closed offset** shifts the starting sample on closed fixed curves.
5. Click **+ Rigid Alignment** or **+ Soft Alignment** to connect both meshes and the purple pairs output automatically.

You can still connect two existing curve outputs to **Splines To Point Pairs**. Place each guide on its mesh in world space. The node matches corresponding splines in input order. Select the two meshes and the pair node when adding an alignment, or wire its three inputs by hand.

## Shrinkwrap

Select **Source** first and **Target** second, press **Tab** in the Node Editor and choose **Shrinkwrap**. Source moves onto Target and keeps its topology, UVs and materials. The meshes can have different topology. The third, orange **Influence** socket accepts a Vertex Attribute from Source. Use a Float attribute for a smooth blend. A weight of 0 pins a vertex and 1 applies the full wrap, including the offset. Leave Influence empty to wrap the whole Source.

| Wrap Method | How it finds a target |
| --- | --- |
| Nearest Surface Point | Finds the closest point on a face or its boundary. |
| Project | Casts along Source vertex normals or local axes. Choose Positive, Negative or Both. Both uses the closest hit. Limit 0 allows any distance. Misses stay in place. |
| Nearest Vertex | Finds the closest Target vertex. Offset follows the line back toward Source. Snap Mode is unavailable. |
| Target Normal Project | Searches for a point whose interpolated Target normal passes through the Source vertex. This can produce smoother results and costs more to compute. |

**Offset** is a signed distance in meters. **Snap Mode** controls its direction and whether the vertex moves.

| Snap Mode | Behavior |
| --- | --- |
| On Surface | Offset along the line toward the original vertex. |
| Outside Surface | Orient the offset along that line toward the exterior. |
| Above Surface | Offset along the smooth Target normal. |
| Inside | Move vertices that lie outside the allowed interior. Positive offsets shrink that interior. |
| Outside | Move vertices that lie inside the exclusion zone. Positive offsets expand that zone. |

Inside and outside follow the hit face normal, so check Target winding and sharp corners. Changes to weights, Offset and Snap Mode reuse the projection. For more about the controls, see [Blender’s Shrinkwrap manual](https://docs.blender.org/manual/en/5.0/modeling/modifiers/deform/shrinkwrap.html).

## Fix Symmetry

Select a mesh and choose **Tab → Fix Symmetry** in the Node Editor. Eyes, teeth, lashes and other disconnected parts can stay in the same mesh. For separate inputs, use **Join Mesh** first. The node moves existing vertices and preserves vertex order, faces, UVs, materials and attributes.

All parts share one mirror plane. The node matches opposite sides within a central piece, such as a head or jaw. It pairs separate left and right pieces by location and polygon connectivity, even when their vertex order differs. Each piece needs consistently wound manifold faces with matching topology on the other side. Open boundaries are supported.

**Result** shows the number of part pairs and flags unmatched pieces. Nearby pieces follow the motion of the main surface. Unmatched pieces keep their shape, and the node never creates a missing counterpart. If nothing matches, it leaves the input unchanged.

- **Auto** fits the plane from the main surface or a pair of detached parts. **Align to axis** rotates it onto the nearest world coordinate plane and centers it along that axis. Turn this off to keep the model in place.
- Choose **X**, **Y** or **Z** as the plane normal when there are several possible matches. **Plane offset** places the plane along that world axis. For example, X with an offset of zero mirrors across the YZ plane.
- **Side dominance** ranges from −1 to +1. **Average** blends both halves. **Negative** or **Positive** takes the shape from that side. Seam vertices move onto the plane.
- **Balance pose** is on by default with **Auto** and **Preserve volume**. When the two sides are posed very differently, the solver blends local joint rotations and refines edge lengths around shoulders, wrists and fingers. Side dominance has more influence on local shape than on the final pose. Turn Balance pose off to copy the chosen side’s pose at −1 or +1.
- With **Balance pose** enabled and nonzero dominance, raise **Joint bias** to follow the dominant side’s joint rotations more closely. Lower it to favor the average rotation while keeping the selected side’s shape.
- **Preserve volume** reduces changes in local widths and edge lengths. It also corrects enclosed volume on closed central pieces when blending the two sides. Increase **Iterations** for more refinement.
- Leave **Strength** at 1 and **Influence** empty for full symmetry. Lower Strength or connect a **Vertex Attribute** to blend the correction locally. For a local edit, turn off **Align to axis** to avoid partially moving the model to the origin.

## Sculpt

Select a mesh and use **Tab → Sculpt** in the Node Editor. The new node opens in **Sculpt Mode** and previews its own output. Press **Tab** over the viewport to switch between Sculpt and Object modes. You can also choose a mode from the viewport header.

Press **B** over the viewport to browse all 74 brushes. Use a family tab or search by name, then click a thumbnail or press **Enter** for the first match. Search recognizes Wrap names such as **Relax**, **Move** and **Sculpt** for **Smooth**, **Grab** and **Draw**. Hover for a tool description. Click the star or right-click a thumbnail to add it to **Favorites**. The project saves favorites and custom presets. The viewport brush button and **More brushes…** in Node Properties open the same library.

The thumbnails illustrate the stroke shape on a sample surface. A preset's strength, falloff, tip image and paint color affect its preview. Results on your mesh also depend on local topology, masks, the view angle and any connected reference.

| Brush | Drag | Ctrl + drag |
|---|---|---|
| **Draw** | Raise the surface along the average normal under the brush | Push inward |
| **Subtract** | Push inward | Raise the surface |
| **Smooth** | Average neighboring vertices | Same |
| **Grab** | Move the vertices under the initial circle, even when the pointer leaves the mesh | Same |
| **Inflate** | Push each vertex outward along its own normal | Deflate |
| **Flatten** | Bring peaks and valleys toward a local plane | Increase contrast |
| **Crease** | Pinch the sides of the stroke together and cut a groove | Pinch and raise a ridge |
| **Clay Strips** | Build a flat ribbon of clay along the stroke | Cut a strip into the surface |
| **Pinch** | Pull vertices inward along the surface | Spread them apart |
| **Scrape** | Shave peaks down to the local plane | Fill valleys up to the plane |
| **Snake Hook** | Pull a tapered tip along the path of the pointer | Same |
| **Clone** | Transfer local shape from a matching mesh | Same |
| **Project** | Move vertices onto the reference surface | Same |
| **CloneProject** | Clone a patch and project it onto the reference in one stroke | Same |

- Hold **Shift** before dragging with a geometry brush to temporarily smooth. With **Mask**, Shift softens the mask.
- Use **F** for radius, **Shift+F** for strength, or **[** and **]** to resize the brush. The viewport and Node Properties both offer **X**, **Y** and **Z** symmetry and a **Falloff** curve.
- Release to commit one stroke. **Esc** or right-click cancels a stroke. **Ctrl+Z** undoes a stroke. **Clear sculpt** resets displacement layers when all are unlocked. It keeps masks, face sets and colors.
- Paint and Sculpt wait for a background mesh calculation to finish before accepting new strokes. If the view or input geometry changes during a stroke, the stroke is canceled.

Sculpt moves existing vertices. Add **Subdivision** before Sculpt for finer detail, especially on a cube. The project saves vertex offsets on the Sculpt node. If the input source, join path or topology changes, incompatible edits stay inactive until the matching input returns.

On large meshes, **Preparing brush geometry** appears while uv3D builds the picking and reference indexes in the background. You can navigate during setup. Starting a stroke immediately can briefly wait for the index. Subsequent strokes reuse it across camera changes and mirrored views.

The viewport updates the affected patch at full resolution. A wide brush, zooming far out or enabling several symmetry axes can cover many more vertices per stroke. Zoom in or reduce the radius with **[** for finer, faster adjustments. See the [large-mesh measurements](PERFORMANCE.md#sculpting-millions-of-vertices) for results across all 74 brushes.

### MatCaps and reference overlays

Click the Sculpt MatCap thumbnail in the viewport toolbar or open **Viewport shading** in Node Properties. Choose **Material** to follow the viewport's Workbench lighting, or choose **Porcelain**, **Clay**, **Graphite**, **Copper**, **Pearl** or **Chrome** to override it while sculpting. **Flip lighting** moves highlights to the opposite side. These controls affect the Sculpt viewport only.

Connect a mesh to the second Sculpt input, **Reference**. Enable **Show reference** to draw it over your sculpt. Set the tint and opacity, then enable **X-ray** to see it through the working mesh. The overlay leaves the working surface available for picking and sculpting.

**Surface deviation** colors each sculpt vertex by its distance to the nearest reference triangle. Green indicates a match. Orange is in front of that triangle and blue is behind it, according to its winding. Set **Full color at ±** in world units. Inconsistent reference normals can reverse the colors locally. The first measurement runs in the background on large meshes. During a wide stroke, the colors may follow the geometry by a few frames. Release finishes any outstanding measurements.

### Masks, face sets and layers

- Press **M** to paint protection. Darker vertices move less. **Ctrl** erases, **Shift** softens, **Alt+M** clears and **Ctrl+I** inverts.
- In the Mask brush settings, select **Box** or **Lasso** and drag to outline a region. **Feather** softens the inside edge in screen pixels. **Linear** and **Radial** fade from full protection at the start to zero at the end of the drag. Choose **Add**, **Subtract**, **Replace** or **Intersect** and adjust **Strength**. The shape applies on release to projected vertices in the viewport. It reaches through the mesh. **Front faces only** filters by normal direction, so a hidden surface facing the camera may still receive the mask.
- Use **Masking** to fill, grow, shrink, soften or sharpen a mask. **Filter passes** controls the number of iterations. **Mask by geometry** replaces the mask using cavities, ridges, unsigned curvature or open boundaries. For curvature masks, raise **Threshold** to ignore gentle bends and adjust **Contrast** to strengthen the result. **From attribute…** copies a matching scalar vertex field, clamped to 0–1.
- **Face Set Paint** assigns a numbered group to polygons. Ctrl removes assignments. The group overlay appears while this brush is active. **Mask this set** protects the vertices of the chosen group. Invert that mask to work inside the group.
- **New layer** adds a displacement layer above the active one. Select a row to rename it or adjust its strength. Visibility, locking, duplication, reordering and clearing are independent. Negative strength reverses displacement. **Merge down** combines two visible, unlocked layers at their current strengths. Masks and paint belong to the Sculpt node and are shared across its layers.
- **Erase** removes the active layer's contribution. **Erase Displacement** removes its normal component. **Smear Displacement** pulls detail from a neighboring vertex. These operate on the active layer at the current resolution. The **Layer** brush builds toward a specified height on that layer.

### Custom brushes

Start with a brush and adjust radius, strength, falloff and symmetry. Under **Custom brush**, choose a stroke method for a stamping tool. **Freehand** follows the pointer, **Line** previews a straight stroke, **Drag Dot** moves one stamp and **Anchored** keeps its center fixed while you drag to resize and rotate. Grab and cloth tools have their own drag behavior.

**Spacing** is a percentage of tip diameter. Zero gives continuous strokes. **Stabilize** sets the trailing distance in pixels. **Pen radius** and **Pen strength** respond to pressure when the input device supplies it. **Load PNG tip** uses brightness multiplied by opacity, with white giving full influence. Use angle, scale, tiling and stroke direction to adjust the tip.

**Hardness** widens the full-strength center of tips that use the falloff curve. **Grazing fade** softens strokes on surfaces viewed nearly edge-on. **Protect open edges** pins boundary vertices. Leave this off when using the boundary brushes. Cloth brushes expose **Stiffness** to control how strongly they preserve edge lengths. **Height** controls buildup or groove depth on brushes such as Draw, Clay Strips and Crease.

Give the brush a name and choose **Save as new**. Project brushes appear at the top of the **B** palette. Use **Update** to overwrite a preset or **Save as new** to make a variation. **Export** and **Import** share settings and the embedded tip between projects in uv3D's `.uvbrush` format. A Blender `.blend` brush library requires recreating its settings and exporting its brush tip as a PNG.

### Additional brush families

| Family | What to try |
|---|---|
| Shape | Draw Sharp, Clay, Clay Thumb, Blob, Crease Sharp, Fill, Scrape Multiplane, Plateau and Trim build volumes or refine edges. Density redistributes existing vertices and preserves vertex count. |
| Deform | Try Grab 2D, Grab Silhouette, Elastic Grab, Elastic Snake Hook, Pull, Thumb, Nudge, Pose or Twist. Relax Slide and Relax Pinch redistribute vertices along the surface. Boundary tools need an open edge within reach. |
| Wrap | Move Surface and Relax Surface slide over connected triangles. Mirror Clone finds corresponding vertices across a local axis using the input topology. Relax Project and Move Project combine smoothing or dragging with projection onto Reference. Scene Project uses other visible meshes. |
| Cloth | Grab, planar and random grab, drag, push, inflate, expand, pinch, folds, stretch, bend and boundary variants solve local edge-length constraints with the surrounding mesh pinned. They work on the existing mesh without a scene-wide cloth simulation or collisions. |
| Color | Use hard, soft, pressure or square tips, Paint Blend, Airbrush, the Blend variants, Blur, Sharpen and Smear. Ctrl removes color. The project stores vertex colors and displays them in Object Mode. Standard OBJ export omits this paint. |

These are native uv3D tools for fixed-topology meshes. Dynamic topology, multiresolution subdivision grids and Blender's brush file format are outside this workflow.

### Using a reference mesh

Select the mesh to edit, Shift-select the **Reference** surface, then optionally Shift-select a separate **Clone Source** before adding **Sculpt**. On an existing node, connect the green inputs in that same order. Leave **Clone Source** empty to clone from **Reference**. Changing either input leaves earlier strokes intact.

- **Clone** requires matching topology and vertex order. It aligns the source patch to the current surface before transferring detail. Enable **Copy positions** in Node Properties to use the source vertices' exact world positions as targets.
- **Project** works across different topologies. It traces both directions along each vertex normal and takes the nearest triangle hit. **Max distance** defaults to zero, which uses the brush radius in world space. Enter a positive distance to set a fixed reach. Misses leave vertices untouched.
- **CloneProject** uses both settings. It projects from each cloned position along the editable vertex's normal. Strength and falloff apply once to the combined movement. If no surface is within reach, the vertex stays in its original position.

To repair a stretched patch while keeping it on a scan, connect the scan to **Reference** and an undeformed copy of your editable mesh to **Clone Source**. Paint with **CloneProject**. One **Ctrl+Z** undoes both changes.

## Smooth Mesh

Select a mesh and use **Tab → Smooth Mesh** in the Node Editor. You can also select a **Vertex Attribute** to connect both its mesh and its weights automatically. Leave the orange **Influence** socket empty to smooth the entire mesh. With an attribute connected, a weight of 0 pins a vertex and 1 applies the full Factor on each pass. Pinned vertices still guide their neighbors.

Each pass moves vertices toward the average midpoint of their connected edges, following [Blender’s Smooth modifier](https://raw.githubusercontent.com/blender/blender/main/source/blender/modifiers/intern/MOD_smooth.cc). All vertices use the positions from the start of the pass. Loose edges count, isolated vertices stay fixed and disconnected parts stay separate. Smoothing preserves topology, UVs and materials.

- **Factor** defaults to **0.5**. At **1** a fully weighted vertex moves halfway toward the average position of its neighbors. Negative values move away from that average.
- **Iterations** runs **1–1000** passes and defaults to **1**. More passes soften details and can shrink the mesh.
- **X**, **Y** and **Z** control the local axes independently. All start enabled. For example, enable only **Z** to soften a height field while keeping the footprint fixed.

## Laplacian Smooth

Select a mesh and use **Tab → Laplacian Smooth** to relax surface detail while keeping the original topology. Select a **Vertex Attribute** instead to connect both its mesh and its weights. An empty **Influence** socket applies the full effect everywhere. With a connected attribute, each weight scales the local strength on every pass and zero pins the vertex.

- **Factor** controls the interior using cotangent weights. **Border** independently smooths open edges and loose curves using inverse edge lengths. Both default to **0.01**. Set Border to **0** to keep an outline fixed. Negative values exaggerate detail.
- **Iterations** defaults to **1**. Use **0** to bypass the node or up to **1000** passes to repeat the effect. Each pass solves for the enabled local **X**, **Y** and **Z** coordinates.
- **Preserve Volume** starts enabled. It compensates for shrinkage separately on each closed shell, respecting pinned vertices and disabled axes. Open surfaces have no enclosed volume. On a regular cube, turn this off to see uniform shrinkage.
- **Normalized** starts enabled for consistent smoothing across mesh scales. Turn it off to increase the relative influence on smaller faces.

The node uses an implicit solve based on [Blender’s Laplacian Smooth modifier](https://github.com/blender/blender/blob/main/source/blender/modifiers/intern/MOD_laplaciansmooth.cc). If extreme settings prevent convergence, the input passes through unchanged and Node Properties shows a warning.

## Corrective Smooth

Select the output of a deformation such as a masked Transform, Mesh Deform or Surface Deform. Press **Tab → Corrective Smooth** in the Node Editor. Connect a **Vertex Attribute** from the same mesh to **Influence** to limit the correction. A weight of zero pins a vertex and an empty socket gives every vertex full influence.

The node smooths both the current pose and its rest shape, then restores surface detail in the orientation of the bent mesh. The rest shape comes from the original mesh or the latest operation that rebuilt its topology. Place the deformation after that operation so the node can compare the two shapes. At the default **Scale** of **1**, an undeformed input stays unchanged.

- **Factor** controls the strength of each pass and starts at **0.5**. **Iterations** defaults to **5** and accepts **0–1000**. Zero bypasses smoothing.
- **Smooth Type** offers **Simple** for equal neighbor weights and **Length Weight** for weights based on the current edge lengths.
- **Only Smooth** previews the relaxed surface. With it turned off, **Scale** sets how much detail returns. **0** leaves the surface smooth and values above **1** exaggerate the detail.
- **Pin Boundaries** holds vertices on open polygon edges in their incoming positions. Both toggles start off.

For background on the technique, see [Blender’s Corrective Smooth manual](https://docs.blender.org/manual/en/4.5/modeling/modifiers/deform/corrective_smooth.html).

## Solidify

In Edit Mode press **3**, select faces and choose **Ctrl+F → Solidify** (or press **6** in the menu). The original selection becomes a **Face Attribute** mask. The two surfaces and the rim faces stay selected. **Ctrl+Z** removes both nodes together. Use **Tab** in the Node Editor to add Solidify directly. Without a mask it processes every face.

**Thickness** sets the distance between the surfaces in local mesh units. It defaults to **0.01 m**. Zero passes the original mesh through. Negative values reverse the direction.

| Offset | Placement with positive thickness |
|---|---|
| **−1** (default) | Keep the outer surface in place and build inward. |
| **0** | Split the thickness equally across the original surface. |
| **+1** | Keep the inner surface in place and build outward. |

Adjacent selected faces form a shared shell. Side walls close its borders, including holes. Vertices along the mask boundary split from unselected faces so the surrounding geometry stays in place. Closed surfaces get a second surface with reversed winding. Use consistent face normals and reduce Thickness if the shell intersects itself at tight folds.

## Bridge Edge Loops

1. In Edit Mode press **2** for edge selection. Select two separate boundary loops or two open edge chains. You can also use loose edges or select across parts of a **Join Mesh**.
2. Press **Ctrl+E** over the viewport and choose **Bridge Edge Loops**. Press **Enter** or **1** to choose it directly. **Esc** and right-click cancel.
3. In Node Properties, set **Number of Cuts** from 0 to 64. Zero connects the sides directly. Each cut adds one intermediate row of vertices.
4. On closed loops, **Twist** shifts the destination by a signed number of vertices. Try **1** and **−1** to turn the bridge in opposite directions. Open chains keep their endpoints aligned.

The new faces stay selected. An **Edge Attribute** stores the original edge selection and feeds the orange mask socket. Edit that attribute to change the boundaries. **Ctrl+Z** removes both nodes together. You can also use **Tab** to add the node after an Edge Attribute. Without a mask it uses all open borders and loose edges.

Matching counts produce quads. Different counts add triangles where needed. For a stack of three or more loops, Bridge orders their centers along the widest axis. Intermediate loops need both sides free. The selection must form separate, unbranched paths of the same kind. Edges with two faces are already occupied. Bridging joined parts uses their transformed positions and the first participating part’s material.

## Delete, Dissolve and Merge

Select elements in Edit Mode and press **X** or **M** over the viewport. Click an option, press its number, or use the arrow keys and **Enter**. **Esc**, right-click or a click outside the menu cancels. Each choice creates a modifier and an Attribute node with the original vertex, edge or face selection. **Ctrl+Z** removes both together.

| Menu | Options | Result |
| --- | --- | --- |
| **X** | Vertices, Edges, Faces | Delete the chosen elements. Deleting vertices also removes their incident edges and faces. Deleting edges removes incident faces. Deleting faces removes the edges and vertices they leave unused. |
| **X** | Only Edges & Faces, Only Faces | Keep the vertices, or keep both the vertices and edges. Switch to vertex or edge selection to work on the remaining geometry. |
| **X** | Dissolve Vertices, Dissolve Edges, Dissolve Faces | Remove internal edges and rebuild each connected region as one face. Use **Edge Loops** to remove a selected loop and its intermediate vertices, including on curved sides. |
| **X** | Limited Dissolve | Join neighboring faces within the **Max angle** in Node Properties. The default is 5°. |
| **M** | At Center, At Cursor | Merge to the average vertex position or the captured 3D cursor position. **Use 3D Cursor** updates that stored position. |
| **M** | At First, At Last | In vertex selection, use the first or last clicked vertex. Selections without click history use the lowest or highest selected vertex index. |
| **M** | Collapse, By Distance | Collapse each connected group of selected edges to its center, or weld nearby selected vertices using the **Distance** in Node Properties. |

You can add all three nodes from the Node Editor with **Tab**. When added after an Attribute, **Mask Domain** chooses the matching vertex, edge or face operation. An unconnected mask applies to the whole input. A connected empty mask leaves the mesh unchanged.

**Weld a seam across parts.** Select **Join Mesh**, enter Edit Mode and press **1** for vertices. Select the vertices on both sides of the seam, or press **A** to select all. Choose **M → By Distance**. Then press **3**, select the adjacent faces and choose **X → Dissolve Faces**. You can also select the shared edge and choose **X → Dissolve Edges**. The resulting n-gon selects, paints and extrudes as one face.

Merge uses the transformed positions of all participating parts. Across parts, **Distance** uses world units and the combined mesh takes the first participating part’s material. Unselected parts keep their transforms and materials. Within one part, **Distance** uses local mesh units. **Collapse** operates on each connected group separately.

Dissolve needs one continuous boundary per region. For a closed shell or a region with a hole, Node Properties reports the problem and keeps the affected part unchanged. Dissolve those regions in smaller sections.

## Edit a mesh

1. In **Object Mode**, click a mesh in the viewport. The Node Editor selects the visible node that produced it. For example, clicking the starter mesh selects Material. Clicking either part of a joined mesh selects Join Mesh.
2. Press **Tab** over the viewport to enter Edit Mode. **Ctrl+Tab** opens a pie menu with the selected node’s available modes. Meshes offer Object and Edit, and connected Attribute nodes also offer Paint. Click a mode, or hold **Ctrl+Tab**, move toward a mode and release **Tab**. Right-click or press **Esc** to dismiss the menu. In Edit Mode, choose **1** for vertices, **2** for edges or **3** for faces.
3. Click an element, **Shift+click** to toggle individual elements, or drag a box from empty space. **Shift+drag** adds to the selection. The box selects visible vertices, edge midpoints or face centers. **A** selects all elements in the current mode except those hidden with **H** or **Shift+H**.
4. Press **G** to move the selection, **R** to rotate or **S** to scale. The Transform becomes active immediately and keeps the mode and element selection. Move the pointer to preview the result. Left-click or press **Enter** to confirm. Right-click or press **Esc** to cancel and restore the previous node. Repeat the shortcut to adjust the same Transform.
5. In Object Mode, use the same transform shortcuts on selected visible objects. With a gizmo active, **Ctrl+drag** moves an object.

### Viewport selection tools

Choose a tool on the left of the viewport, or press its key over the viewport. Only one tool is active at a time. Choosing a selection tool hides the transform gizmo. These tools work in Object Mode, Edit Mode and Attribute Edit Mode. Paint Mode keeps its own brushes.

| Tool | Key | Use |
|---|---|---|
| Tweak | **T** | Click to select. Drag an object or mesh element to move it through a Transform node. Attribute Edit Mode only changes the selection. |
| Select Box | **B** | Drag a rectangle, even when starting over an already selected point or a former gizmo handle. |
| Select Circle | **C** | Click or sweep across visible geometry. Set the radius beside the tool or press **[** and **]**. |
| Select Lasso | **Shift+L** in Edit Mode, **L** in Object Mode | Trace a freehand outline. The last point connects back to the first on release. |

Hold **Shift** while dragging to add to the selection or **Ctrl** while dragging to subtract. **Esc** or right-click cancels a selection drag. Box and Lasso test vertices, edge midpoints and face centers. Circle also picks edges and faces crossed by the stroke.

Press **Alt+Z** over the viewport or click the overlapping squares beside the grid button to toggle **X-Ray**. The mesh becomes translucent and hidden elements appear fainter. In Edit Mode, click a vertex, edge or face center dot to pick it through the mesh. Box, Circle and Lasso reach all layers, including overlapping objects in Object Mode. Projects remember X-Ray. Paint Mode keeps its usual surface picking.

**Ctrl+I** inverts the selection and **Alt+A** clears it. These shortcuts act on the panel under the pointer. In Edit Mode, inversion includes every element in the current domain of the edited mesh, even those behind other faces. In Object Mode it acts on visible objects. In the Node Editor it acts on all nodes.

### Connected selections

These shortcuts work in mesh and Attribute Edit Mode. Try them on the starter torus knot with **2** for edges.

| Shortcut | Action |
|---|---|
| **L** | Add the connected geometry under the pointer to the selection. Hover an element or the surface of a face. |
| **Ctrl+L** | Extend the selection to every connected component that contains a selected element. |
| **Alt+click** an edge | Follow an edge loop through successive vertices. Loops stop at ambiguous corners. |
| **Ctrl+Alt+click** an edge | Select an edge ring by crossing each quad to its opposite edge. |
| **Ctrl+click** an element | Extend the selection along the shortest path from the active element. Click again with Ctrl held to continue from the new endpoint. |
| **Ctrl+Numpad +** | Grow the selection by one layer of neighbors. |
| **Ctrl+Numpad −** | Remove one layer from the selection boundary. A fully selected closed mesh has no boundary to remove. |

Hold **Shift** with either loop or ring selection to add it or remove it if already selected. Vertex mode selects the endpoints of the traversed edges. Face mode selects the strip of quads across the clicked edge.

Click a starting element before using **Ctrl+click**, or use the first **Ctrl+click** to start a path. Paths use distances along the transformed mesh and stay within the same connected part of a Join. If the entire path is already selected, **Ctrl+click** removes the clicked element. Vertices connect along edges, edges meet at vertices, and faces connect across shared edges. Growing and shrinking use those same connections.

### Hide and reveal in Edit Mode

Press **H** to hide selected elements or **Shift+H** to isolate the selection by hiding everything else. **Alt+H** reveals everything and adds the newly revealed elements to the selection. For example, hover over one part of a Join, press **L**, then **Shift+H** to work on that part alone.

Hiding a vertex also hides its incident edges and faces. Hiding an edge hides the faces that use it. Shared boundaries remain when you hide a face. Hidden geometry stays out of picking, snapping and connected selections, even with X-Ray enabled. These commands work in mesh and Attribute Edit Mode and leave node outputs and stored attribute values intact. Projects remember hidden geometry while editing. Returning to Object Mode clears the node's temporary hiding.

### Transform orientation and numeric input

Choose **Global** for world axes or **Local** for the active object's rotated axes in the viewport. The gizmo and keyboard transforms use this orientation in both Object and Edit modes.

After **G**, **R** or **S**, press **X**, **Y** or **Z** to lock to an axis. **Shift** with the axis key excludes that axis. Repeat the shortcut to switch orientation for this operation. A third press removes the constraint. With the default Global orientation, the first press is global and the second is local. With Local selected, the order reverses. The viewport shows the current orientation, constraint and value.

| Key sequence | Result |
| --- | --- |
| `G X -2.5 Enter` | Move 2.5 m along negative X. |
| `G X X 2 Enter` | With Global selected, move 2 m along the object's local X axis. |
| `R Z 90 Enter` | Rotate 90° around Z. |
| `S Shift+Z 2 Enter` | Double X and Y while keeping Z unchanged. |
| `G Shift+Z 2 Tab -1 Enter` | Move 2 m along X and −1 m along Y. |
| `S Z 0 Enter` | Flatten the selection along Z at the chosen pivot. |

Type a signed number or a calculation to override the pointer and snapping. For example, press **R**, **Z**, type `360/8` and press **Enter** to rotate 45 degrees. **Tab** cycles through the allowed axes in X, Y, Z order. One scale factor applies to all allowed axes until you enter separate factors. **Backspace** edits the current value and **Delete** clears numeric input.

Free movement follows the view plane and free rotation uses the view axis. When you exclude a rotation axis, its Euler angle stays at zero. Vertical and horizontal pointer movement control the two remaining angles, or you can type them separately.

### Pivot point

Use the menu beside **Global / Local** to choose the center for rotation and scaling. A Transform node uses its translated pivot as its object origin. When editing that pivot, **G** and **R** always act on the node's own pivot.

| Pivot | Object Mode | Mesh selection |
| --- | --- | --- |
| **Median Point** (default) | Average of the selected object origins | Average of the selected vertices, counting shared vertices once |
| **Individual Origins** | Each object turns or scales around its own origin | Each connected group of selected elements uses its own center |
| **Active Element** | Origin of the last selected object | Center of the last selected vertex, edge or face |
| **3D Cursor** | Cursor position | Cursor position |

**Shift+right-click** to place the 3D cursor on a visible surface. In empty space the cursor keeps its current depth. Open the pivot menu to enter exact X, Y and Z coordinates or reset the cursor to the world origin. Moving the cursor leaves previously confirmed transforms unchanged.

For a shared pivot, Local uses the active object's axes. Individual Origins uses each object's own local axes for constrained transforms. Join Mesh counts as one object with a new local frame and an origin at the average of its part origins.

### Transform gizmo

Select a visible object or mesh elements, then choose **Move**, **Rotate** or **Scale** on the left of the viewport. Drag an arrow, ring or square along the red X, green Y or blue Z axis. For Move and Scale, drag a colored plate to use the other two axes or the center circle to transform freely. The white outer rotation ring turns the selection around the view axis.

Release to confirm or press **Esc** to cancel. Click the active gizmo tool again or press **B** to switch to Select Box. Dragging a selection rectangle from empty space also switches to Select Box. The keyboard shortcuts work with the gizmo hidden.

### Proportional editing

Hover over the viewport and press **O** or click the concentric circles beside the magnet. Object Mode and Edit Mode remember separate toggles. Select what to move, rotate or scale, then use **G**, **R**, **S** or the gizmo.

- During the transform, scroll **down** to grow the influence circle or **up** to shrink it. **Page Up** and **Page Down** also work. The arrow beside the circles lets you set the radius in meters. **Shift+O** cycles the eight falloff curves.
- In Edit Mode, influence starts at every selected vertex, including the vertices of selected edges and faces. You can also select curve control points. Hidden vertices stay put. **Connected Only** (**Alt+O**) measures distance along visible edges, keeping disconnected pieces separate. **Projected from View** measures distance in the view plane, ignoring depth. With both off, distance is measured in 3D.
- Confirming an edit stores the falloff in a Float **Vertex Attribute** or **Point Attribute** connected to the Transform. You can edit or paint that mask later. The source selection stays intact. **Esc** or right-click cancels the preview.
- In Object Mode, nearby visible geometry follows according to the distance between object origins. The affected objects keep their own Transform nodes. Bone poses and pivot edits stay independent of proportional editing.

### Viewport snapping

Click the viewport magnet or press **Shift+Tab** over the viewport to toggle snapping. Hold **Ctrl** during a keyboard transform or gizmo drag to temporarily reverse the setting. Release **Ctrl** to restore it. Viewport snapping starts off and works independently of the Node Editor grid.

Open the arrow beside the magnet to choose one target.

| Target | Behavior |
| --- | --- |
| **Increment** | Round movement, rotation and scaling to adjustable steps. Defaults are 0.5 m, 5° and 0.1×. Steps are relative to the starting transform. |
| **Vertex** | Snap to a nearby visible vertex. |
| **Edge** | Use the closest point on a visible mesh edge. |
| **Edge Midpoint** | Snap halfway along the edge in 3D space. |
| **Face** | Use the nearest visible surface under the pointer. |

A mint ring marks the geometry target. **G** moves the pivot to the target along the allowed axes. For **R** and **S**, start with the pointer near a selected vertex. That vertex sets the reference direction or distance from the pivot. Moving geometry is excluded from targets. In Edit Mode you can snap to stationary elements of the same mesh.

### Viewport overlays

Click **Show Overlays** (the overlapping circles) to hide or restore the grid, wire overlay, selection markings, 3D cursor and readouts together. The arrow beside it controls three readouts independently.

- **General Info** shows the active node and the Edit Mode selection.
- **Statistics** shows visible vertex, edge, face and triangle counts.
- **Performance** shows measured frames per second and average milliseconds per frame. It requests continuous redraws while visible.

The transform gizmo and active snap feedback stay available with overlays hidden.

### Cameras

Frame a shot in the primary 3D viewport. In the Node Editor, press **Tab** and search for **Camera**. The new node captures that view. Use **Align to View** in Node Properties to capture a different angle.

- Click **Camera View** in Node Properties to look through the camera in the primary viewport. You can also choose any named camera from the **Perspective / Orthographic** menu in each viewport. Split the viewport to edit a camera in one pane and watch its view in the other.
- Click **Camera View** again to return to the previous free view. Orbiting, panning, zooming or framing also leaves camera view without moving the node.
- Select the node or click its wire guide. **G** moves the camera, **R** rotates it and **S** resizes the guide. Adjust **Field of view** for perspective or **Ortho height** for orthographic framing. Press **I** to key the camera's transform and lens settings.
- The eye controls the wire guide. It stays out of mesh outputs and renders.

### Bones

Press **Tab** in the node editor and search for **Bone**. With nothing selected, the node displays a one-meter octahedral bone pointing along local +Y. Select a bone and add another to place a child at the parent’s tip.

- Connect a blue bone output to **Bone Parent** on the left. The child inherits translation, rotation and scale, even when the parent is hidden. Transforming a selected chain moves it once.
- Connect a mesh to the green **Mesh Display** input on the right to replace the default shape. You can also select a mesh before adding Bone. Its materials and geometry remain live. The source preview turns off so clicking the shape selects the bone. Disconnect the mesh to restore the default shape.
- Bones stay in **Object Mode**. Use **G**, **R** and **S** to pose a bone. Enable **Edit Rest Pose** in Node Properties or click the crosshair on the viewport toolbar to change its rest position with **G** and its axes with **R** in the parent’s space. **S** is disabled while editing the rest pose. Turn the toggle off to resume posing. Use **Bone Deform** to skin a mesh.

### Constraint nodes

Open [Constraints.uv](examples/Constraints.uv) and press **Space**. **Limit Location** bounds the moving knot's Z channel while **Damped Track** aims the pointer bone at its evaluated position. Select either purple node and press **M** to see the motion without that constraint.

1. Select the target **Bone** or **Transform** first. Shift-select the node you want to constrain last. For a channel limit, select just the node to constrain.
2. Press **Tab** in the Node Editor, search for **constraint** and choose a type. You can also use **Node Properties → Constraints → + Add constraint** on a Bone or Transform.
3. Use the constraint's **Target** picker to change the reference. For manual wiring, connect a Bone or Transform output to the blue target input, then connect the constraint's purple output to the rightmost purple input on the owner. Connections that would create a cycle are rejected.
4. Adjust **Influence** from 0 to 1. Hover the field and press **I** to key it, or right-click its diamond to add a driver. The original pose channels and bone rest pose stay editable.

| Constraint | Behavior |
|---|---|
| Inverse Kinematics (IK) | Rotate a bone chain so the last bone's tip reaches a Bone or Transform target. An optional pole guides the bend. |
| Copy Location, Copy Rotation, Copy Scale, Copy Transforms | Copy selected axes. **World** uses the bone head or Transform pivot, including the bone parent frame. **Local** copies pose channels directly. **Offset** adds translation, combines rotation and multiplies scale with the incoming pose. |
| Limit Location, Limit Rotation, Limit Scale | Clamp enabled local channels between the animated minimum and maximum. Rotation limits use degrees. |
| Limit Distance | Keep the owner's pivot within the specified world-space distance of the target. |
| Damped Track | Aim a signed local axis toward the target with the shortest swing. Choose **+Y** for a standard bone. |
| Child Of | Apply the target's position, rotation and scale as a parent. **Set Inverse** preserves the incoming pose at the current frame and follows subsequent target motion. **Clear Inverse** applies the full parent transform. Changing targets clears the inverse. |

Adding another constraint to the owner appends it to the stack. To change the order, wire one purple output to the next constraint's purple input and connect the last output to the owner. Click a name in **Constraints** to edit it or **Mute** to bypass one step. Deleting a constraint reconnects its predecessor. A missing target leaves the incoming pose unchanged.

#### Inverse Kinematics

Open [IK.uv](examples/IK.uv) and press **Space**. The forearm follows the moving gold ring for 97 frames. Move **Elbow pole** to change the bend, or mute **Inverse Kinematics** to see the original arm pose.

1. Select the target first, optionally Shift-select a pole, then Shift-select the **last Bone** in the chain. Press **Tab**, search for **IK** and choose **Inverse Kinematics**. You can also add IK on the last Bone and choose **Target** and **Pole target** in Node Properties. Each control uses a Transform pivot or a Bone head outside the chain.
2. Set **Chain length** to **2** for an arm or leg, **1** to aim only the last bone, or **0** to include all parents. Adjust **Pole angle** in degrees to rotate the bend around the line to the target. For chains longer than two bones, increase **Iterations** if the tip falls short.
3. Animate the target to move the limb. Keyframe or drive **Influence** to blend from the original pose at **0** to the solved pose at **1**. **Pole angle** can also be keyed or driven.

IK runs after the ordinary pose constraints and respects **Limit Rotation** on the joints. It changes rotations for display and skinning while preserving the original keys and rest pose. A target beyond the chain's reach makes the limb point toward it without stretching. Joint limits can also prevent the tip from reaching the target.

#### Switching between IK and FK

Select **Inverse Kinematics** or the last Bone in the chain. In **Node Properties**, use the snap buttons to keep the current pose, even midway through a blend.

- **Snap to FK** writes the displayed joint rotations to the bones and sets Influence to **0**. Rotate individual bones to pose the limb.
- **Snap to IK** moves the target to the last bone's tip, matches the pole to the current bend and sets Influence to **1**. Move the target to pose the limb. With no pole, the current bend becomes the reference and the pole angle resets to zero on a bent chain.

Click for an unkeyed switch. **Shift-click** or enable **Auto Key** to record the switch and its matched channels. uv3D adds a hold key on the preceding source frame when needed. Recording follows the timeline chosen under **Edit**. If another timeline drives the viewport, activate the edited timeline to see the recorded switch. **Ctrl+Z** undoes the switch in one step.

Use one IK constraint per chain. If a link, driver, joint constraint or animation layer prevents the pose from matching, uv3D explains the conflict and leaves the pose and keys unchanged.

Open [IK-FK.uv](examples/IK-FK.uv) to see the arm switch to FK at frame **25**, bend at the elbow and return to IK at frame **49**.

#### Baking constraints to FK

Open [Baked-FK.uv](examples/Baked-FK.uv) and scrub through frames **25–73**. The arm uses editable rotation keys in that interval and follows the IK target outside it. Switch the viewport eye to **Original** to compare the live rig.

1. Select one or more constraints, constrained Bones or Transforms, or joints in an IK chain. Click **Bake to FK…** in Node Properties or the Timeline header.
2. Choose **Selected nodes** or **All constraints**. Check the names in the dialog. Baking includes the entire stack and every joint in the IK chain. Shared constraints include their other owners too.
3. Enter **Start** and **End**, or click **Playback range** or **Selected keys**. The latter uses the earliest and latest selected keys in the Timeline or Graph Editor. **Step** defaults to one frame. Larger steps produce fewer keys with linear interpolation between samples. Both endpoints are included.
4. By default, uv3D samples and replaces the affected channels on the timeline chosen under **Edit**. If the viewport is showing a different timeline, it stays on that timeline. Choose **New FK timeline** to copy the viewport animation and activate the baked copy. A merged preview always bakes the selected range to a new timeline in project time, preserving the original layers, weights and retiming.
5. Click **Bake FK keyframes**. uv3D compares every sampled pose with the original before applying the bake. You can cancel while it runs or press **Ctrl+Z** afterward to undo the whole bake.

The baked channels appear in the Timeline and Graph Editor. Constraint **Influence** is keyed to zero in the range so the constraints do not apply twice. Boundary keys immediately before and after the range restore the surrounding animation. The nodes, targets and bone rest poses stay connected. A driver controlling Influence or preventing an FK channel from matching will stop the bake and leave the project unchanged.

### Automatic Weights

1. Enable **Edit Rest Pose** on each bone to position it inside the mesh. Each bone runs one unit along its local Y axis from its pivot. Custom display meshes only affect how the bones look.
2. Select the mesh and the bones to bind. Press **Tab** and add **Automatic Weights**. The left input takes the mesh and the wide blue input takes any number of bones.
3. Use **Preview** beside a bone in Node Properties to see its weights. Press **Esc** to exit. You can also right-click the wide orange output to expose individual Float vertex attributes. Each field follows its bone’s name.
4. With **Automatic Weights** selected, add **Bone Deform** and click **Pair by Name**. This connects the mesh, bones and weight group. To use an existing Bone Deform, connect the same mesh and bones to it and drag the orange group output to its Vertex Attributes input.

Automatic Weights spreads influence from visible rest segments along connected mesh edges and normalizes the result per vertex. A fully occluded island falls back to proximity. Changing the input geometry or rest pose updates the weights. Posing bones in **Object Mode** reuses them.

### Bone Deform

1. Make a **Vertex Attribute** on the mesh for each bone. Choose **Float** to paint smooth transitions or **Boolean** for rigid regions. For automatic pairing, set **Attribute name** to the bone’s exact name.
2. Select the mesh, bones and attributes together and add **Bone Deform** with **Tab**. Alternatively, connect the mesh on the left, bone outputs to the wide blue middle socket and vertex attributes to the wide orange socket on the right. The orange socket also accepts whole attribute groups and uses their vertex fields.
3. In **Node Properties → Bone Pairings**, choose a vertex attribute beside each bone. **Pair by Name** fills in exact, case-sensitive matches. Ambiguous or unmatched names keep their current assignments. Choose **Unpaired** or hover over the field and press **Backspace** to clear it. Existing pairs follow renames.
4. Turn off **Edit Rest Pose** and pose a bone. Its children follow, even when the parent has no weights of its own. The mesh updates from the rest pose defined by the bones’ pivot locations and rotations.

Each **Bone Pairings** row includes a **Weight** from 0 to 1. It starts at 1. Bone Deform first normalizes each vertex’s positive attribute values across paired bones, then scales each contribution by its row weight. For example, a weight of 0.5 applies half the bone’s translation, even when it’s the only bone. The unused influence stays in the rest pose. Hover over the weight and press **Backspace** to reset it to 1.

**Mute** turns off a bone’s direct contribution without changing its weight or pairing. **Solo** isolates one bone at a time, temporarily overriding its mute. Click the active **Solo** again to restore the mix. These controls affect skinning on this node only. Child bones still inherit their parent’s pose. Narrow panels show **M** and **S**.

Bone Deform defaults to linear blend skinning. Enable **Preserve Volume** to use dual-quaternion blending and reduce pinching at bends and twists. Bone scale still applies. Vertices with zero total weight stay in place. The mesh keeps its topology, materials and UVs.

### Transform nodes and masks

**Transform** inherits the modes of its geometry input. A disconnected Transform has only Object Mode. With a mesh or curve connected, **Tab** switches between Object and Edit. With a Sculpt input, **Tab** switches between Object and Sculpt, and **Ctrl+Tab** also offers Edit. Sculpt strokes update the upstream Sculpt node. When a mask or flattened axis would distort the stroke, the viewport shows the sculpt surface before that deformation.

| Transform controls | G | R | S |
| --- | --- | --- | --- |
| Object Mode | Move the node's output | Rotate about the pivot | Scale about the pivot |
| Edit Mode | Move selected elements | Rotate selected elements | Scale selected elements |
| Edit Pivot enabled | Move the pivot | Rotate the pivot axes | No action |

Enable **Edit Pivot** in Node Properties or click the crosshair on the viewport toolbar. The shortcuts and gizmo now change the pivot of the active Transform. **Pivot Location** and **Pivot Rotation** appear first in Node Properties. You can snap the pivot to the mesh without selecting any elements. The small colored axes show its orientation even with Global constraints.

Pivot Location is the center before the node's translation. Pivot Rotation sets the axes for rotation and scale, in XYZ degrees. Changing either pivot field keeps the transform values and re-evaluates the mesh with the new pivot. For example, on a fresh cube Transform, enable **Edit Pivot**, press **G X 1 Enter**, turn **Edit Pivot** off and press **R Z 90 Enter** to turn the cube around the center of its right face.

Using **G**, **R**, **S** or the gizmo activates the new or existing **Transform**. In Object Mode these tools reuse the unmasked Transform on that branch when starting from a source, Join Mesh or Material. In Edit Mode the first operation creates an **Attribute** with the selection and connects it to the orange mask input of a Transform. Selecting different elements creates a separate pair.

Reselect the same elements, in any order, to adjust their existing Transform. Matching checks the element domain, mesh part, topology, indices and full weights along the connected stack of Transform nodes. Fractional paint weights and unrelated branches stay untouched.

### Attribute types and presets

Choose **Vertex Attribute**, **Edge Attribute** or **Face Attribute** for a mesh, or **Point Attribute** or **Spline Attribute** for a curve. Each node keeps its domain when you change **Preset** or **Data type** in Node Properties.

| Preset | Data type | Suggested use |
| --- | --- | --- |
| Selection mask | Boolean | On/off selections |
| Weight | Float | Deformation influence from 0 to 1 |
| Unbounded float | Float | Signed quantities or values above 1 |
| ID | Integer | Discrete identifiers with nearest sampling |
| Crease | Float | Sharp transitions with a grayscale preview |
| Stiffness | Float | Full influence by default and painted exceptions |
| UV | Vector 2 | Coordinate pairs |
| Normal | Vector 3 | Directions with normalized interpolation |
| Velocity | Vector 3 | Motion vectors with a magnitude preview |
| RGBA color | Color | Four channels with a color picker |
| Rotation | Quaternion | Unit rotations in X, Y, Z, W order |
| Transform matrix | Matrix | A 4 × 4 matrix, initially the identity |
| Text label | String | Named regions with distinct preview colors |

Choose **Vector 4** directly for four independent channels. A preset applies all settings together. Changing the type converts assigned values, which can discard components or precision. **Ctrl+Z** undoes a change. The preset menu shows **Custom** when the current settings differ from every preset.

- **Default** supplies the value of unassigned elements. **Remove**, **Delete** and erasing restore it. Changing the default retains different assigned values, including explicit zeros.
- **Minimum** and **Maximum** set the display range for numeric fields. Enable **Clamp** to limit both existing and new values to that range. Turn it off before entering signed or larger values. The limits apply per channel. Booleans, text and rotations use their own type rules.
- **Interpolation** controls how a node combines source elements. Automatic uses Linear for continuous data, Threshold for Boolean, Nearest for Integer and String, and Spherical for Quaternion. Choose Majority for labels, Any or All for masks, or Normalized for direction vectors. Only compatible options appear.
- **Visualization** changes the preview in Edit and Paint Mode. Choose Weight, Grayscale, Signed, Categories, Color, Direction, Magnitude or Off where available. Categories gives the same value a consistent color. The range and preview never rescale the stored data.

### Using attributes as masks

Transform and other influence inputs accept Boolean, Integer and Float attributes. They limit the influence to 0 through 1 while retaining the original field. A weight of 0.25 moves a vertex one quarter of the way to its transformed position. A vertex shared by several edges or faces uses their highest weight once. Converting a Float mask to Boolean makes every nonzero value true.

To save a selection separately, select elements in mesh Edit Mode and add the matching attribute node in the Node Editor. For example, a face selection goes into **Face Attribute**. **Show selection** restores it on the input mesh. Change the selection, click the Attribute node again and choose **Capture selection** to replace the saved values. With Attribute selected, adding **Transform** connects both its mesh and mask automatically.

Select Attribute to inspect the selection type, vertex count and any individual origins. Select Transform to change orientation, translation, rotation, scale or the pivot. Local axes follow upstream rotations. When editing an existing Transform, viewport gestures are converted into its current orientation. **Ctrl+Z** undoes each confirmed operation and any mask created with it in one step.

Masks identify elements by source, join input path and mesh resolution. Changing a tube’s resolution sets the mask aside until that resolution returns. Disconnecting the **green mesh input on Attribute** leaves its saved selection intact and temporarily disables the masked transform. Reconnecting a matching mesh restores it. Disconnecting the **orange mask input on Transform** applies the transform to the entire mesh. Edits on Join Mesh leave its input nodes intact.

### Convert Attribute

Select an attribute or filter, add **Convert Attribute**, then choose **Target domain**. Each output element combines its directly connected sources according to the interpolation setting. Unassigned elements use the field default. Standard weights use the average. For example, a face with one fully weighted corner and three unassigned corners gets a weight of 0.25.

| Target | From vertices | From edges | From faces |
| --- | --- | --- | --- |
| Vertex | Same value | Edges meeting at the vertex | Faces touching the vertex |
| Edge | Both endpoints | Same value | Faces sharing the edge |
| Face | All corners | Boundary edges | Same value |

### Attribute Math

Select an attribute and add **Attribute Math**. The orange input on the left is **A**, the one on the right is **B**. Each empty input shows a numeric field in Node Properties. Type a value or expression such as `1/2`. Both values default to 0. Connecting a wire hides the number and disconnecting restores it. **Swap A and B** swaps both wires and numbers.

To combine two attributes, select the first, Shift-click the second, then add **Attribute Math**. They need the same mesh and domain. Use **Convert Attribute** to match the domains. With two numbers and no mesh input, the result is a constant. Connect it to another Math node or to the mask of a Transform with a mesh input.

**Add**, **Subtract** (A − B), **Multiply**, **Divide** (A ÷ B), **Minimum** and **Maximum** operate on each element independently. Unassigned elements use the field default. Division by zero returns zero. Standard weights stay between 0 and 1. For unclamped results, choose **Unbounded float** on the source. Vector, matrix and color operations work per channel, and a scalar operand applies to every channel.

### Invert and remap attributes

**Invert Attribute** computes `1 − value`. An unassigned element with the default weight of 0 gets a weight of 1.

**Remap Attribute** maps input weights on the horizontal axis to output weights on the vertical axis. The diagonal passes weights through unchanged. Click the graph to add or select a point, then drag it or edit **X · Input** and **Y · Output**. The two endpoints move vertically. Use **Delete** over the graph to remove the selected interior point, or **Reset** to restore the diagonal.

- **Clamped** smooths the curve while keeping peaks and valleys at their control points.
- **Auto** uses a smooth tangent through each interior point.
- **Vector** gives straight segments between adjacent Vector points.
- **Factor** blends the original weights at 0 with the full curve result at 1.

Select a filter to preview its output without changing the source. Math, Invert and Remap accept numeric fields and colors. Boolean inputs contribute 0 or 1. Connect the result to another filter, the matching Save Attribute node or a compatible mask input.

### Smooth Attribute

Select an attribute or a loaded mask and add **Smooth Attribute**. Its orange output keeps the same domain. Standard Boolean masks produce Float weights. Typed fields use their own interpolation rules. Select the filter to preview the weights. Edit the source node to change the original mask. Connect the filter to a **Transform**, another **Smooth Attribute** or the matching Save node.

Each iteration averages an element with its immediate neighbors, then mixes the old value toward that mean by **Strength**. Set **Iterations** from 1 to 1,000. The defaults are one iteration and 0.5 strength. At strength 1, an isolated vertex of weight 1 on a cube gives itself and its three neighbors a weight of 0.25 after one iteration. More iterations spread the weights farther along connected geometry.

### Save and load attributes

1. Select the source attribute or filter. Add **Save Vertex Attribute**, **Save Edge Attribute** or **Save Face Attribute** to match its domain. The orange input connects automatically. Click **Save JSON…** in Node Properties.
2. Select the destination mesh and add **Load Vertex Attribute**, **Load Edge Attribute** or **Load Face Attribute**. Click **Load JSON…** and choose a file of that domain. The mesh can come from another graph. Use the same primitive layout, tube segment and side counts, OBJ vertex and face order, and Join Mesh input order. Values follow element indices, so swapping two identical inputs also swaps which part receives each mask.
3. Edit or paint the loaded values, or add **Transform** with the Load node selected to connect both the geometry and the mask.

Older projects keep each saved attribute's domain. Older Load nodes use their embedded data and Save nodes use their connected attribute. File nodes without domain information default to Vertex.

The JSON file stores one attribute at the current mesh resolution. Version 2 stores the domain, type, default, limits, clamp state, interpolation, visualization, values that differ from the default, and any individual origins. Version 1 Boolean and Float files still load with their original mask settings. **Reload** replaces edits with the file contents. A failed load keeps the previous values. To write edits to disk, connect the Load output to the matching Save input and click **Save JSON…**. Undo affects the graph and leaves files on disk unchanged.

### Editing and painting attributes

Select a mesh node and add a vertex, edge or face attribute. With that node selected, choose **Edit Mode** or **Paint Mode** in Node Properties or the viewport mode menu. Both modes show the input mesh without changing visibility in the graph. Use **Done** or **Tab** over the viewport to return to the result.

- Set **Preset** or **Data type** and adjust **Attribute settings**. **Clear all** restores defaults across all saved mesh resolutions. The **1**, **2** and **3** shortcuts change selection domains on mesh nodes only.
- In **Edit Mode**, click, Shift-click, drag a selection box or press **A**. Set **Value** and click **Assign** or press **Enter**. **Remove** or **Delete** resets only the selected elements. Selection is independent of the stored values.
- In **Paint Mode**, choose a brush in the viewport header or Node Properties and left-drag on the surface. Hold **Shift** to smooth or **Ctrl** to erase. Releasing the modifier restores the chosen brush, even during a stroke. **Esc** or right-click cancels the stroke. **Ctrl+Z** undoes the entire stroke.
- Each brush sample starts on the frontmost face under the cursor. The radius in pixels converts to a surface distance at that depth. The brush follows connected faces around corners and stops at gaps. A large brush can reach the far side if the path around the mesh is short enough.
- Weights run from blue (0) through cyan (0.25), green (0.5) and yellow (0.75) to red (1). Vertex values blend across the surface. On a coarse mesh such as a cube, paint near its vertices or choose the face domain to paint whole faces. **W** reveals the wire overlay and vertex targets.

| Brush | Weight preset | Boolean |
| --- | --- | --- |
| Draw | Blend toward **Value**. | Set the chosen true or false value. |
| Add | Increase by **Amount**, up to 1. | Set to true. |
| Subtract | Decrease by **Amount**, down to 0. | Set to false. |
| Smooth | Blend toward the average of each element and its neighbors. | Use the majority of neighboring values. Ties keep the current value. |

Draw and Smooth also work with typed values. For text and integer smoothing, choose **Majority** to let neighboring categories win. Add and Subtract are available for numeric fields, colors and masks. Smooth follows mesh connectivity. Vertices share an edge, edges meet at a vertex and faces share a boundary edge. Separate parts of a Join Mesh stay independent.

Press **F** to adjust radius or **Shift+F** to adjust strength. Move the pointer closer to or farther from the center of the ring. Left-click or **Enter** accepts the preview. Right-click or **Esc** restores the original setting. **[** and **]** also resize the brush.

#### Symmetry and falloff

The viewport and Node Properties share the same paint settings for each Attribute node. Toggle **X**, **Y** and **Z** independently to reflect the brush across the mesh's local origin. Two axes give four brush positions and all three give eight. A joined mesh uses one origin at the average of its input origins. Purple rings preview the reflections. Mirrored strokes can reach the far side of the mesh. Where the rings overlap, each element receives the strongest influence once.

Open the **Falloff** curve beside the symmetry buttons to set how strength changes from the center to the rim. Choose **Smooth**, **Linear**, **Sharp**, **Sphere**, **Root** or **Constant**. Choose **Custom** to drag three points vertically at 25%, 50% and 75% of the radius. The curve stays level or decreases toward the rim. **Reset** restores the original curve settings.

Float attributes default to **Smooth** with a full-strength inner quarter. Boolean masks default to **Constant**. On a Boolean mask, strength and falloff control the fraction of elements painted using a repeatable pattern. Use **Constant** at full strength to affect every element under the brush.

Each mesh node remembers its mode when you switch nodes. Editing a hidden node temporarily previews that output alone. Switching back to Object Mode restores the normal previews. Changing visibility explicitly takes priority over this local preview.

## Controls

| Area | Action |
| --- | --- |
| [Panels](#arrange-panels) | Click a header icon to change editors. Drag a corner to split, a divider to resize or a header to dock or swap. |
| 3D Viewport | Middle-drag to orbit, **Shift+middle-drag** to pan and scroll to zoom in either mode. Click an axis to align the camera. |
| Viewport display | Use the projection menu to switch between perspective and orthographic. Press **Shift+G** for the grid or **W** for mesh edges. |
| Node Editor | Nodes flow from top to bottom. Middle-drag or right-drag the background to pan. Scroll to zoom. |
| Select | Left-drag on empty canvas to select every node the box touches. **Shift+drag** adds to the selection. **Shift+click** toggles a node. Click empty canvas to clear the selection. |
| Move | Drag any selected node to move the group. The node you grab snaps to the grid and the others keep their spacing. Node Properties shows the selection count and edits the active node. |
| Duplicate and delete | **Shift+D** starts placing copies of the selection. Connections within the group are copied and outside inputs stay linked. **Delete** removes the selection and bypasses chains of single-input modifiers. Each action can be undone in one step. |
| Find and add | Right-click the canvas or a node, press **Tab** over the canvas, or click **Add**. Type part of a name or initials such as **JM** for Join Mesh. Use **↑** and **↓** to highlight a result, then **Enter** to add it. You can also click a result. **Esc** cancels. |
| Placement | After **Shift+D** or choosing a result from the right-click or **Tab** menu, move the pointer over the canvas and left-click to place. Right-click or **Esc** restores the previous graph and selection. The **Add** button retains automatic placement. New modifiers connect after the active node. |
| Visibility | Click a node’s eye to show or hide its preview. **Ctrl+click** the eye to show only that node. Hidden nodes still feed downstream nodes. |
| Grid snapping | The magnet toggles snapping. Use the arrow beside it to change **Grid width** and **Grid height** independently. New and dragged nodes snap by their centers. The default spacing is 20 × 20 graph units. |
| Connections | Drag between a bottom output and a top input. Wide group inputs accept multiple outputs. Right-click an input or output to disconnect a wire, or click **×** in **Node Properties → Connections**. |
| Cut connections | Hold **Ctrl** and drag the **right mouse button** across wires. Crossed wires turn red. Release to cut them together, press **Esc** to cancel, or use **Ctrl+Z** to restore the entire cut. |
| Node Properties | Drag values, click the arrows to step, or type a value and press Enter. Click a node under **Connections** to inspect it. |
| Shortcuts | **F** frames the graph or the viewport in Object Mode. In Edit Mode it fills the selection. In Paint Mode it adjusts brush radius. The viewport’s frame button works in every mode. **Ctrl+Z** undoes a graph edit and **Ctrl+Y** redoes it. **F1** toggles the controls guide. |

## Development

- `src/graph.rs` defines the graph, checks connections for cycles and evaluates visible branches and their inputs.
- `src/project.rs` handles project files and keyboard shortcuts. `src/files.rs` replaces a saved file only after the new data has been written successfully.
- `src/attribute_file.rs` reads, validates and writes versioned JSON attribute files.
- `src/geometry.rs` builds and joins indexed cubes and tubes. Tube winding ratios reduce to a single closed path. Extreme dimensions can cause self-intersections.
- `src/modeling.rs` caches generated meshes. `src/modeling/` implements subdivision, loop cuts, extrusion, insets and bevels, and `src/viewport/cut.rs` previews rings on the input mesh.
- `src/viewport/` handles object and element picking, mesh selection and interactive transforms. The renderer and picker share the evaluated mesh.
- `src/renderer.rs` and `src/viewport.wgsl` draw the grid, mesh, selection outlines, wire overlay and vertex handles. Geometry buffers are reused when only the camera, transform or material changes.
- `src/panels.rs` and `src/panels/` manage the workspace trees, panel controls and editor views.
- `src/main.rs`, `src/ui.rs`, `src/viewport.rs`, `src/nodes.rs`, `src/nodes/menu.rs` and `src/properties.rs` handle the window, layout and interaction.

The [performance measurements](PERFORMANCE.md) cover OBJ files, attribute evaluation and interactive viewport redraws. Run the CPU and file benchmark with `cargo test --release benchmark_grid -- --ignored --nocapture`.

Viewport settings live in `src/renderer/workbench.rs`. The optional geometry and shadow passes in `src/renderer/passes.rs` share the live mesh buffers. The material compiler in `src/material/native` generates WGSL and a separate parameter buffer. `src/renderer/nodes.rs` caches pipelines and image bindings. Run the offscreen Vulkan pixel tests with `cargo test --locked workbench_gpu -- --ignored --nocapture`. Set `UV3D_WORKBENCH_CAPTURE` to a PNG path to save the shading comparison image. Tests cover engine switching, live graph edits, editor rendering, seam handling, sparse UDIM sets, tangent normals and replacing a PNG.

The 140-entry socket catalog is built into uv3D from `src/material/catalog.json`. Run `cargo test --locked native_material_library_roundtrip` to check graph exchange and mesh export. Run `cargo test --locked native_surface_bake -- --ignored --nocapture` with the Cycles runtime to verify two-tile bakes and PNG colors.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

For timing measurements and the four optional live GPU checks on Windows, see [Performance measurements](PERFORMANCE.md#live-vulkan-gpu-measurements).

The standard tests compare Fix Symmetry with a generated panel of known widths. To compare your own reference meshes, set `UV3D_SYMMETRY_OBJ` to the base OBJ and run `cargo test --locked --release compare_fix_symmetry_references -- --ignored --nocapture`. For a base named `mesh.obj`, place `mesh_wrap_0.obj`, `mesh_wrap_1.obj` and `mesh_wrap_-1.obj` beside it. These files represent average, positive and negative dominance, respectively. All four files must use the same vertex order and polygon boundaries.
