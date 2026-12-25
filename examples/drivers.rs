//! Run with `cargo run --example drivers`.
use uv3d::{
    drivers::{Clock, Driver},
    parameters::{Descriptor, Registry, Value::Float},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Registry::default();
    let depth = scene.register(
        1,
        Descriptor::new("depth", "Depth", Float(0.78)).linkable(),
        Float(0.78),
    )?;
    let width = scene.register(
        1,
        Descriptor::new("tube_radius", "Tube radius", Float(0.44))
            .linkable()
            .bounded(0., 10.),
        Float(0.44),
    )?;
    let roughness = scene.register(
        3,
        Descriptor::new("roughness", "Roughness", Float(0.5))
            .linkable()
            .bounded(0., 1.),
        Float(0.5),
    )?;

    scene.set_driver(
        &width,
        Some(Driver::new("depth * 0.4 + 0.14 * sin(pi * time)").with_variable("depth", depth)),
    )?;
    scene.set_driver(
        &roughness,
        Some(Driver::new("clamp(2 * width, 0, 1)").with_variable("width", width.clone())),
    )?;

    for frame in [1, 13, 25, 37, 49] {
        scene.set_clock(Clock { frame, fps: 24 });
        scene.evaluate();
        println!(
            "Frame {frame:>2}   radius {:?}   roughness {:?}",
            scene.get(&width).unwrap().evaluated,
            scene.get(&roughness).unwrap().evaluated
        );
    }
    Ok(())
}
