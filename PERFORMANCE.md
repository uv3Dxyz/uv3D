# Performance measurements

## Using the profiler

Open [Performance.uv](examples/Performance.uv) and play the animation. The example runs Smooth Mesh before a Geometry Cache. Compare playback with live input and after **Bake timeline…**. Watch the hit count and the modifier call counts to see which work a cache hit skips. A cold read includes file access and decoding. The most recent frame stays in memory if it fits the budget.

**CPU frame** measures application UI work from the start of an update through cache trimming. **Panels** measures panel preparation. Neither includes presentation or asynchronous GPU drawing. A modifier's time includes synchronous waits, such as GPU readback, and cache lookups. Worker progress is reported separately. Use the same camera, resolution and frame range when comparing runs and clear the history after warming up.

The RAM estimate covers modeled geometry outputs, attribute filters, the last disk frame, navigation geometry and node previews. The VRAM estimate covers retained view buffers, textures and render targets. Shared storage may be counted more than once. The limits govern reusable data between frames. The visible scene, temporary allocations, undo, render jobs and the graphics driver can consume additional memory.

Run the focused checks from the repository root. The final command requires a Vulkan device and creates the example and profiler screenshot in `target`.

```sh
cargo test --locked --workspace performance_
cargo test --locked --test parameters parallel_levels
cargo test --locked --bin uv3d history_recovers
cargo test --locked --bin uv3d performance_ -- --ignored --test-threads=1
```

## Transform lookup and typed attribute math

These are median CPU times from two Windows release builds on the same PC. The baseline includes the camera and mode changes. The second build indexes Transform connections once per search and merges attribute overrides by element index. Both runs warmed up once and ran the tests serially.

| Operation | Before (ms) | After (ms) | Samples |
|---|---:|---:|---:|
| Resolve the output of 800 consecutive Transforms | 0.760 | 0.017 | 101 |
| Find the last reusable Transform from the middle of that chain | 1.148 | 0.013 | 101 |
| Evaluate scalar Math on every 100th vertex | 0.056 | 0.043 | 21 |
| Evaluate scalar Math on all 90,601 vertices | 5.650 | 4.247 | 21 |

The Transform tests measure lookup in an existing graph. The Math tests change a constant operand on a 300 × 300 quad grid. These timings exclude drawing, scene construction and user input. Run the same checks from the repository root.

```sh
cargo test --locked --release --bin uv3d -- benchmark_transform_stack benchmark_graph_and_branches benchmark_grid benchmark_curve_preview --ignored --nocapture --test-threads=1
```

## Scan processing in v0.3.0

The Windows release build processed a synthetic rippled grid of 2,102,500 vertices and 4,199,202 triangles. Each first evaluation below is one CPU wall-clock measurement on this machine. The cached column averages 100 consecutive graph evaluations with unchanged inputs. It measures lookup and shared output reuse, excluding viewport preparation and drawing.

| Operation | First evaluation | Cached evaluation | Settings and result |
|---|---:|---:|---|
| Mesh Analysis | 153 ms | 0.70 µs | Polygon boundary, manifold, winding, isolation and area checks |
| Geometry Cache | 8.7 µs | 0.54 µs | Identity transform and existing immutable polygon buffers, no disk write |
| Decimate | 1.60 s | 0.59 µs | 10% target, 1% relative error, locked border, no source UVs, 419,920 output triangles |
| Voxel Remesh | 294 ms | 0.60 µs | 192 cells on the longest axis, open shell, three smoothing passes, 87,430 output vertices |
| Mesh Repair | 692 ms | 0.58 µs | Exact weld, no winding correction or hole caps |
| Register Scans | 341 ms | 0.97 µs | Identical reference, centroid alignment, 85% inliers, early convergence |
| UV Unwrap | 7.49 s | 0.48 µs | 2048 px, 4 px padding, 65° chart angle, no previous seams |
| Project surface detail | 944 ms | — | 2,102,500 closest-point hits on the same surface |

The matching surface cases measure index construction and lookup. A displaced reference can require more search and registration iterations. Detailed closed surfaces, dense UV seams, many layers, large brushes and high-resolution occlusion bakes can cost substantially more time and memory. The benchmark requires several GB of available RAM.

The live Vulkan test exercised all 74 brushes with a 42 px radius on the same grid at 1920 × 1080 on an NVIDIA GeForce RTX 4090. Per-brush median frame intervals ranged from 0.58 ms to 5.03 ms. CloneProject, with a reference overlay and deviation active, measured 5.03 ms median and 5.68 ms at the 95th percentile. These numbers cover stroke motion with VSync off and exclude startup and initial index preparation.

Run the two measurements separately. The second opens a self-closing Windows test window.

```sh
cargo test --locked --release benchmark_processing_millions -- --ignored --nocapture --test-threads=1
cargo test --locked --release live_sculpt_millions -- --ignored --nocapture --test-threads=1
```

## Smaller grid baseline

The test mesh is a 300 × 300 grid of quads, with 90,601 vertices and 180,000 triangles. Timings are medians in milliseconds on the same Windows PC. Lower values are faster. The benchmark covers this scene and these operations. Larger assets, materials, non-manifold topology and different hardware can change the results.

## Editing, graph evaluation and curve previews

Run the release benchmarks serially to keep them from competing for CPU time.

```sh
cargo test --locked --release benchmark_ -- --ignored --nocapture --test-threads=1
```

Each row compares the local baseline taken before optimizing that operation with the final release build. The benchmarks warm up once and report median CPU time. They exclude GPU uploads, drawing and presentation. The sections below document earlier runs with separate baselines.

| Operation | Before (ms) | After (ms) | Samples |
| --- | ---: | ---: | ---: |
| Load grid OBJ | 14.761 | 11.284 | 9 |
| Save grid OBJ | 9.539 | 8.298 | 9 |
| Change a Math input and prepare its weight preview | 4.425 | 1.817 | 21 |
| Slide a loop cut | 4.189 | 1.918 | 9 |
| Rebuild Loop Cut and Subdivision | 62.543 | 43.508 | 7 |
| Evaluate unbounded scalar Math, every 100th vertex supplied | 5.605 | 0.052 | 21 |
| Evaluate unbounded scalar Math, all vertices supplied | 7.302 | 5.350 | 21 |
| Evaluate a chain of 800 Material nodes | 0.103 | 0.010 | 51 |
| Evaluate one NURBS branch attachment | 1.009 | 0.001 | 51 |
| Prepare colored NURBS segments for rendering | 5.775 | 2.447 | 21 |

The scalar tests change a constant operand and evaluate the resulting attribute without preparing a frame. The two NURBS tests use 1,024 controls and 64 samples per span. The attachment test places a polyline at 61.2% along the parent curve. The preview test rebuilds every colored segment. Times are rounded to the nearest microsecond.

## Sculpting and duplicating nodes

These are median CPU times from two local release builds on the same PC. Both tests run once to warm up before collecting samples. They exclude GPU rendering and presentation.

| Operation | Before (ms) | After (ms) | Samples |
| --- | ---: | ---: | ---: |
| Apply one Draw brush dab to the 90,601-vertex grid | 44.163 | 8.234 | 9 |
| Duplicate a graph containing a chain of 800 Material nodes | 1098.477 | 0.751 | 5 |

The sculpt test simulates a full click at the center of the viewport in a 1440 × 920 headless editor, using a brush radius of 42 and strength of 0.05. Repeated strokes reuse the mesh connectivity built during warm-up. The first stroke on a new mesh still builds that data.

The duplication test clones the graph for each trial, then duplicates every node together, including the cube and curve nodes. Resolving names in a batch lets the editor skip suffixes it has already checked.

## Sculpting millions of vertices

The large-mesh tests use a rippled grid of 2,102,500 vertices and 4,199,202 triangles. Each tool makes a horizontal stroke at strength 0.12 with symmetry off. The cursor moves four pixels per update and the original grid serves as the reference. Each brush builds on the previous edits. Keep several GB of RAM available.

The first table records the earlier optimization of the original 14 tools. See [live measurements for all 74 brushes](#live-measurements-for-all-74-brushes) for the current results.

The first two columns compare median CPU time per move over 17 moves at a 42 px radius. Both headless builds use the same increased capacity for expanded face data so the grid can load. The baseline uses the original sculpt algorithms. The last four columns show the optimized build running in a 1920 × 1080 editor window on an NVIDIA GeForce RTX 4090, driver 621.24, with Vulkan, 4× MSAA and VSync off. These are intervals between frame starts during the stroke, measured over 32 intervals per brush. All times are in milliseconds.

| Brush | CPU before | CPU after | 42 px median | 42 px p95 | 90 px median | 90 px p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Draw | 44.99 | 1.03 | 1.67 | 1.93 | 6.34 | 6.93 |
| Subtract | 59.24 | 0.95 | 1.58 | 1.73 | 6.34 | 6.78 |
| Smooth | 45.42 | 0.95 | 1.63 | 1.86 | 6.15 | 6.90 |
| Grab | 40.28 | 0.52 | 1.12 | 1.30 | 3.36 | 3.61 |
| Inflate | 44.57 | 0.96 | 1.74 | 2.05 | 6.58 | 7.34 |
| Flatten | 44.86 | 1.07 | 1.71 | 1.90 | 7.03 | 7.81 |
| Crease | 43.76 | 1.08 | 1.72 | 2.05 | 7.01 | 7.36 |
| Clay Strips | 44.53 | 1.56 | 2.23 | 2.50 | 9.78 | 10.23 |
| Pinch | 45.68 | 1.03 | 1.80 | 1.99 | 7.18 | 7.80 |
| Scrape | 45.24 | 0.98 | 1.58 | 1.84 | 6.67 | 6.96 |
| Snake Hook | 42.11 | 0.47 | 1.00 | 1.26 | 3.10 | 4.04 |
| Clone | 44.87 | 1.16 | 1.87 | 2.04 | 7.98 | 8.42 |
| Project | 44.61 | 1.64 | 2.51 | 2.90 | 9.49 | 10.60 |
| CloneProject | 47.26 | 3.02 | 3.92 | 4.69 | 12.67 | 13.69 |

The timings exclude setup, press and release. In the 42 px CPU run, preparing the editable mesh took 370 ms. Preparing the clone source took another 119 ms and building the projection index took 191 ms. The editor builds large indexes in the background. Pressing before setup finishes waits for the remaining work. After setup, press and release each took under 4 ms in this run.

Picking uses a shared triangle hierarchy across cameras and mirrored brushes. During a stroke the editor updates the affected vertices, adjacent normals and any changed polygon triangulations. Each viewport uploads changed buffer regions. Release updates the affected branches of the hierarchy and merges offsets into the node. Very wide brushes, denser visible patches, multiple symmetry axes and fast sweeps increase work per frame. The results describe this scene and hardware.

Run the headless test and the self-closing Windows Vulkan test separately. Set `UV3D_SCULPT_RADIUS` to `90` to repeat either test with the wider brush. The default is `42`.

```sh
cargo test --locked --release benchmark_sculpt_millions -- --ignored --nocapture --test-threads=1
cargo test --locked --release live_sculpt_millions -- --ignored --nocapture --test-threads=1
```

### Live measurements for all 74 brushes

The current Vulkan test runs all 74 tools on the 2,102,500-vertex grid at 42 px and 90 px. The grid is centered on the mirror plane. The camera moves to an untouched open edge for each boundary brush. Scene Project has a second visible mesh. The test cycles through Material and all six MatCaps. Project displays a depth-tested reference. CloneProject and Mask display the X-ray reference and signed deviation together.

On the RTX 4090, the highest per-brush 95th percentile was **4.09 ms at 42 px** (CloneProject) and **14.44 ms at 90 px** (CloneProject). These are intervals between frame starts during motion. They exclude one-time preparation, press, release and whole-mesh mask operations. The stroke path, accumulated edits and local vertex density affect how many vertices each tool touches. These figures describe the tested workload and hardware.

The separate CPU benchmark for the original 14 brushes measured 341 ms to prepare the working grid, 105 ms to prepare the clone source and 174 ms to build its projection index. After setup, the longest press was 3.72 ms and the longest release was 1.86 ms at 42 px, with deviation disabled.

Cloth tools reuse a local constraint graph throughout a stroke. Surface sliding and projection split large patches across up to eight workers. Surface deviation uses the reference triangle index and measures changed vertices. Large drags keep one background measurement in flight and combine subsequent updates. A release finalizes the outstanding distances and a canceled stroke restores the previous colors.

<details>
<summary>Median and 95th percentile by brush in milliseconds</summary>

| Brush | 42 px median | 42 px p95 | 90 px median | 90 px p95 |
|---|---:|---:|---:|---:|
| Draw | 1.42 | 1.64 | 4.38 | 4.59 |
| Subtract | 1.43 | 1.58 | 4.34 | 4.89 |
| Smooth | 1.44 | 1.91 | 4.42 | 4.77 |
| Grab | 1.02 | 1.05 | 2.69 | 3.03 |
| Inflate | 1.44 | 1.56 | 4.67 | 5.28 |
| Flatten | 1.46 | 1.60 | 4.81 | 5.26 |
| Crease | 1.51 | 1.61 | 4.91 | 5.63 |
| Clay Strips | 1.40 | 1.52 | 4.36 | 4.55 |
| Pinch | 1.50 | 1.59 | 4.98 | 5.29 |
| Scrape | 1.41 | 1.50 | 4.47 | 4.60 |
| Snake Hook | 0.83 | 1.11 | 2.69 | 3.30 |
| Clone | 1.62 | 1.85 | 5.46 | 5.89 |
| Project | 2.11 | 2.39 | 6.37 | 7.33 |
| CloneProject | 3.55 | 4.09 | 11.21 | 14.44 |
| Draw Sharp | 1.57 | 1.79 | 5.57 | 7.25 |
| Clay | 1.55 | 1.68 | 5.17 | 5.58 |
| Clay Thumb | 1.58 | 1.77 | 5.34 | 8.20 |
| Layer | 1.58 | 1.74 | 5.45 | 5.88 |
| Blob | 1.54 | 1.71 | 5.09 | 5.35 |
| Crease Sharp | 1.51 | 1.68 | 4.93 | 5.40 |
| Fill | 1.48 | 1.57 | 4.71 | 4.98 |
| Scrape Multiplane | 1.44 | 1.52 | 4.54 | 5.50 |
| Plateau | 1.55 | 1.64 | 5.11 | 5.61 |
| Trim | 1.43 | 1.57 | 4.69 | 4.91 |
| Density (redistribute) | 1.90 | 2.28 | 6.22 | 8.28 |
| Grab 2D | 1.04 | 1.18 | 2.70 | 2.89 |
| Grab Silhouette | 0.89 | 0.93 | 2.43 | 2.63 |
| Elastic Grab | 0.87 | 0.91 | 2.46 | 2.63 |
| Elastic Snake Hook | 0.77 | 0.91 | 2.35 | 2.63 |
| Pull | 0.77 | 0.94 | 2.66 | 3.86 |
| Thumb | 0.84 | 0.88 | 2.47 | 2.86 |
| Nudge | 1.49 | 1.87 | 5.29 | 5.91 |
| Twist | 0.77 | 0.83 | 1.84 | 1.97 |
| Pose | 0.80 | 1.01 | 2.18 | 2.47 |
| Boundary | 0.89 | 0.94 | 2.00 | 2.36 |
| Relax Slide | 1.92 | 2.21 | 6.12 | 6.86 |
| Relax Pinch | 1.95 | 2.21 | 6.24 | 6.83 |
| Scene Project | 1.96 | 2.29 | 6.03 | 6.68 |
| Relax Project | 2.00 | 2.29 | 6.33 | 6.95 |
| Move Project | 1.89 | 2.00 | 4.81 | 5.68 |
| Move Surface | 1.13 | 1.16 | 4.40 | 4.53 |
| Relax Surface | 1.89 | 2.25 | 6.13 | 6.80 |
| Mirror Clone | 1.50 | 1.76 | 5.04 | 5.52 |
| Erase | 1.56 | 1.68 | 5.44 | 5.97 |
| Face Set Paint | 1.33 | 1.51 | 4.38 | 4.67 |
| Erase Displacement | 1.65 | 1.81 | 5.52 | 5.81 |
| Smear Displacement | 1.76 | 1.92 | 6.00 | 6.68 |
| Grab Cloth | 0.93 | 0.96 | 2.46 | 2.52 |
| Grab Planar Cloth | 0.79 | 0.83 | 2.25 | 2.36 |
| Grab Random Cloth | 0.70 | 0.76 | 1.63 | 1.67 |
| Drag Cloth | 0.67 | 0.70 | 1.15 | 1.19 |
| Push Cloth | 0.57 | 0.59 | 0.73 | 0.78 |
| Inflate Cloth | 0.57 | 0.62 | 0.72 | 0.78 |
| Expand / Contract Cloth | 0.57 | 0.59 | 0.69 | 0.77 |
| Pinch Point Cloth | 0.57 | 0.60 | 0.68 | 0.71 |
| Pinch Folds Cloth | 0.57 | 0.61 | 0.69 | 0.73 |
| Stretch / Move Cloth | 0.67 | 0.70 | 0.83 | 0.88 |
| Bend / Twist Cloth | 0.67 | 0.69 | 0.79 | 0.83 |
| Bend Boundary Cloth | 1.06 | 1.11 | 2.62 | 2.79 |
| Twist Boundary Cloth | 1.07 | 1.13 | 2.59 | 2.69 |
| Paint Hard | 1.25 | 1.57 | 3.73 | 3.99 |
| Paint Soft | 1.32 | 1.52 | 4.10 | 4.56 |
| Paint Hard Pressure | 1.26 | 1.47 | 3.84 | 4.02 |
| Paint Soft Pressure | 1.32 | 1.53 | 4.20 | 4.39 |
| Paint Square | 1.30 | 1.50 | 3.86 | 4.12 |
| Paint Blend | 1.34 | 1.60 | 4.15 | 4.42 |
| Airbrush | 1.96 | 2.21 | 7.39 | 8.14 |
| Blend Hard | 1.26 | 1.48 | 3.87 | 4.13 |
| Blend Soft | 1.47 | 1.57 | 4.06 | 4.43 |
| Blend Square | 1.27 | 1.56 | 3.98 | 4.30 |
| Blur | 1.36 | 1.58 | 4.27 | 4.62 |
| Sharpen | 1.36 | 1.56 | 4.27 | 4.56 |
| Smear | 1.39 | 1.62 | 4.43 | 4.83 |
| Mask | 1.36 | 1.69 | 4.10 | 4.66 |

</details>

## Loading and saving a geometry-only OBJ

| Operation | uv3D before | uv3D after | Blender 5.3.1 |
| --- | ---: | ---: | ---: |
| Load OBJ | 29.95 | 12.79 | 19.24 |
| Save OBJ | 26.10 | 9.55 | 13.81 |

Each test used one warm-up and nine timed calls on the same grid definition. uv3D measured the Load OBJ and Save OBJ operations in the release build. Blender ran its OBJ operators in background mode with factory settings and an isolated user profile. Both used the same coordinate axes. The files contained positions and faces without UVs, normals or materials. Timings include each application's file and mesh processing, with no GUI or subsequent viewport draw. The two applications perform different validation and scene bookkeeping.

## CPU work per frame

Run the following command in the project directory to generate a temporary mesh and reproduce the uv3D file and CPU tests.

```sh
cargo test --locked --release benchmark_grid -- --ignored --nocapture
```

| State or action | Before | After |
| --- | ---: | ---: |
| Object view | 0.056 | 0.056 |
| All faces selected | 1.073 | 0.058 |
| Attribute Math preview | 6.191 | 0.056 |
| Change a Math input each frame | 7.688 | 2.540 |
| Smooth Attribute preview | 20.901 | 0.058 |
| Transform using the smoothed mask | 19.634 | 0.108 |

The test exercises the application's panel and viewport preparation at 1440 × 920 without a graphics driver. Each case warms the caches before taking 11 to 31 samples. Only the changing-input case modifies a parameter each frame. These figures exclude GPU rendering and presentation.

## Subdivision and Loop Cut

The same release benchmark adds one Loop Cut after the masked Transform on the 90,000-quad grid, then adds one level of Catmull-Clark subdivision. The table shows median CPU time per frame in milliseconds, excluding GPU work and presentation.

| Action | Median (ms) | Samples |
| --- | ---: | ---: |
| Display the cached Loop Cut | 0.081 | 21 |
| Change Slide by 0.01 each frame | 2.652 | 9 |
| Display the cached subdivision | 0.075 | 21 |
| Clear the modeling cache and rebuild both nodes | 49.886 | 7 |

Changing Slide took 21.767 ms with a full ring and mesh rebuild on each change. Reusing the topology lets the node update the new positions and UVs directly. Changing the ring or cut count still requires a rebuild.

## Live Vulkan GPU measurements

On Windows, run all four live tests together with a Vulkan adapter. Each test opens a temporary window and closes it after reading the results. The viewport benchmark needs timestamps inside render passes and the large sculpt test uses several GB of RAM.

```sh
cargo test --locked --release --bin uv3d -- viewport::live:: --ignored --nocapture --test-threads=1
```

To run one test, replace `viewport::live::` with `live_vulkan_viewport`, `live_uv_checker`, `live_sculpt_gallery` or `live_sculpt_millions`.

The viewport benchmark orbits three torus knots totaling 98,304 quads in an 1180 × 806 viewport with 4× MSAA and VSync off. The hardware was an NVIDIA GeForce RTX 4090 on driver 621.24. Timestamps bracket the viewport callback inside the running egui render pass. They exclude CPU work, buffer uploads, the rest of the interface and presentation.

Each mode runs for 120 frames with the first 24 excluded. Results below are the median of three run medians. GPU clocks and other workloads can affect these numbers.

| Viewport mode | Before (GPU ms) | After (GPU ms) |
| --- | ---: | ---: |
| Solid | 0.0430 | 0.0430 |
| Selected object outline | 0.0666 | 0.0666 |
| Wire overlay | 0.0676 | 0.0676 |
| Selected vertices | 0.1219 | 0.1219 |
| Selected edges | 0.1700 | 0.1577 |
| Selected edges in X-ray | 0.3256 | 0.2970 |
| Selected faces and centers in X-ray | 0.3912 | 0.3707 |

The final phase changes 128 adjacent vertex weights each frame. Skipping unchanged 4 KiB blocks at each end of the buffer reduced the vertex transfer from 4.5 MiB to 8 KiB in this case. Median frame intervals stayed near 1.05 ms. Scattered changes can still span most of the buffer.

After timing, the viewport test reads pixels to check orthographic occlusion, a selected vertex-only object, spline overlays and independent viewport rendering. The UV test checks the checker texture and UV overlay. The sculpt gallery test checks the material preview, reference overlay and brush picker. The large sculpt test measures strokes on 2,102,500 vertices. The regular test suite also validates the shader and its buffer layouts without a GPU.

## Native compositor

Run the CPU benchmark in PowerShell with other builds and renders idle.

```powershell
$env:RAYON_NUM_THREADS = '6'
cargo test --release --locked --bin uv3d -- compositor_timings --ignored --nocapture --test-threads=1
```

The table shows median milliseconds for one output after one warm-up and nine timed evaluations per node. The same probe ran on the original code at `27fa7c3` and on the updated code. Each evaluation starts with a fresh intermediate cache. The test uses a 640 × 360 linear RGBA image with red and green gradients, a deterministic noise channel and opaque alpha. Exposure uses +1.25 stops. The other nodes use catalog defaults. Times exclude file I/O, graph setup, scene rendering and viewer uploads.

| Node | Before (ms) | After (ms) |
| --- | ---: | ---: |
| Exposure | 0.764 | 0.298 |
| Invert Color | 0.735 | 0.305 |
| Sepia | 0.793 | 0.321 |
| Color Balance | 1.961 | &lt;0.001 |
| RGB Curves | 1.979 | &lt;0.001 |
| Glare | 18.096 | 4.816 |
| Vector Blur | 13.624 | &lt;0.001 |
| Denoise | 9.175 | 5.375 |
| Dilate/Erode | 4.967 | 0.505 |
| Mask To SDF | 4.746 | 1.285 |
| Rotate | 1.079 | &lt;0.001 |
| Translate | 1.021 | &lt;0.001 |
| Flip | 0.972 | &lt;0.001 |
| Noise Texture | 13.332 | 3.605 |
| Voronoi Texture | 5.045 | 2.015 |
| Math | 0.747 | 0.604 |
| Mix Color | 1.800 | 0.780 |
| Map Range | 2.880 | 0.826 |
| Levels | 0.315 | 0.061 |
| Normalize | 0.675 | 0.436 |

Color Balance and RGB Curves are neutral here. Vector Blur has zero motion, Rotate and Translate have no displacement and both Flip switches are off. These cases reuse the input buffer. Dilate/Erode has radius zero and still converts the image to a scalar mask. Changing those parameters exercises different code. The comparison includes corrections to the algorithms, so pixel values can change between versions.


## Interactive Vulkan viewport

A separate run used the NVIDIA GeForce RTX 4090, solid shading and 1180 × 806 viewport regions. The camera orbited the same grid by 0.01 radians per frame at a pitch of 0.85 radians. Each phase ran for 72 frames, with the first 12 excluded.

| Redraw interval | Median | 95th percentile |
| --- | ---: | ---: |
| uv3D orbit, VSync off | 0.48 | 0.61 |
| Blender 5.3.1 orbit | 1.44 | 1.55 |
| uv3D orbit with selected edges | 0.45 | 0.54 |
| uv3D orbit with selected faces and X-Ray toggled | 0.44 | 0.86 |
| uv3D changing Remap factor during orbit | 3.17 | 3.32 |
| uv3D moving a masked Transform during orbit | 2.21 | 2.28 |

uv3D measured successive egui frame starts during continuous redraws, with VSync off throughout. Blender used its draw-and-swap timer and timestamps from a 3D viewport post-pixel draw handler. Only orbit was compared in both apps. The redraw methods, overlays and shading pipelines differ. These intervals measure application throughput. They do not measure display refresh rate, GPU execution time or input latency.
