# Performance measurements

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

On Windows, run these opt-in tests with a Vulkan adapter that supports timestamps inside render passes. Each test opens a temporary window and closes it after reading the results.

```sh
cargo test --locked --release live_vulkan_viewport -- --ignored --nocapture --test-threads=1
cargo test --locked --release live_uv_checker -- --ignored --nocapture --test-threads=1
```

The first test orbits three torus knots totaling 98,304 quads in an 1180 × 806 viewport with 4× MSAA and VSync off. The hardware was an NVIDIA GeForce RTX 4090 on driver 621.24. Timestamps bracket the viewport callback inside the running egui render pass. They exclude CPU work, buffer uploads, the rest of the interface and presentation.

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

After timing, the first test reads pixels from the rendered window to verify that an orthographic close-up shows the front cube and a selected vertex-only object, and that a second viewport renders its own scene. The second test checks pixels from the checker texture and UV overlay. The regular test suite also validates the shader and its buffer layouts without a GPU.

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
