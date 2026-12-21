# Performance measurements

The test mesh is a 300 × 300 grid of quads, with 90,601 vertices and 180,000 triangles. Timings are medians in milliseconds on the same Windows PC. Lower values are faster. The benchmark covers this scene and these operations. Larger assets, materials, non-manifold topology and different hardware can change the results.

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
