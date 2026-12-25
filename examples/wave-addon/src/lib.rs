//! Build this library with cargo build --release -p uv3d-wave.
use std::f32::consts::TAU;
use uv3d_addon::{Addon, Context, Descriptor, Mesh, Node, Value, export_addon};

fn grid(ctx: &Context) -> Result<Mesh, String> {
    let n = ctx.integer("resolution")? as u32;
    let size = ctx.float("size")?;
    let mut mesh = Mesh::default();
    for y in 0..=n {
        for x in 0..=n {
            let u = x as f32 / n as f32;
            let v = y as f32 / n as f32;
            mesh.positions
                .push([(u - 0.5) * size, (v - 0.5) * size, 0.]);
            mesh.uv.push([u, v]);
            if x < n && y < n {
                let i = y * (n + 1) + x;
                mesh.faces.push(vec![i, i + 1, i + n + 2, i + n + 1]);
            }
        }
    }
    Ok(mesh)
}

fn ripple(ctx: &Context, positions: &mut [[f32; 3]]) -> Result<(), String> {
    let amplitude = ctx.float("amplitude")?;
    let frequency = ctx.float("frequency")?;
    let phase = ctx.float("phase")?.to_radians();
    let time = ctx.clock.ok_or("Missing clock")?.seconds();
    let speed = ctx.float("speed")?;
    let radial = ctx.boolean("radial")?;
    for [x, y, z] in positions {
        let d = if radial { x.hypot(*y) } else { *x };
        *z += amplitude * (TAU * (frequency * d - time * speed) + phase).cos();
    }
    Ok(())
}

fn register() -> Addon {
    let float = |key: &str, label: &str, v: f32, lo: f32, hi: f32| {
        Descriptor::new(key, label, Value::Float(v))
            .bounded(lo, hi)
            .linkable()
            .animatable()
    };
    Addon::new("examples.wave", "Wave Tools", env!("CARGO_PKG_VERSION"))
        .node(
            Node::generator("grid", "Wave Grid", grid)
                .description("A subdivided square grid with UV coordinates.")
                .parameter(float("size", "Size", 4., 0.01, 1000.))
                .parameter(
                    Descriptor::new("resolution", "Resolution", Value::Integer(48))
                        .bounded(2, 256)
                        .linkable(),
                ),
        )
        .node(
            Node::modifier("ripple", "Wave Ripple", ripple)
                .description("Animated waves in the mesh's local Z direction.")
                .time_dependent()
                .parameter(float("amplitude", "Amplitude", 0.24, -10., 10.))
                .parameter(float("frequency", "Frequency", 0.9, 0., 20.))
                .parameter(float("phase", "Phase", 0., -360., 360.))
                .parameter(float("speed", "Speed", 0.45, -10., 10.))
                .parameter(Descriptor::new("radial", "Radial", Value::Bool(true)).linkable()),
        )
}
export_addon!(register);
