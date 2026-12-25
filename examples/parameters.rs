//! Run with `cargo run --example parameters`.
use uv3d::parameters::{Descriptor, Error, Registry, Value::Float};

fn main() -> Result<(), Error> {
    let mut scene = Registry::default();
    let x = scene.register(
        2,
        Descriptor::new("translation_x", "Translation X", Float(0.))
            .animatable()
            .linkable(),
        Float(0.),
    )?;
    let roughness = scene.register(
        3,
        Descriptor::new("roughness", "Roughness", Float(0.5))
            .bounded(0., 1.)
            .animatable()
            .linkable(),
        Float(0.3),
    )?;
    scene.set_links([(x.clone(), roughness.clone())])?;
    scene.set_sample(&roughness, Some(Float(0.6)))?;
    for sample in [0.25, 0.75, 2.] {
        scene.set_sample(&x, Some(Float(sample)))?;
        scene.evaluate();
        let p = scene.get(&roughness).unwrap();
        println!(
            "x = {sample}   base {:?}   animated {:?}   evaluated {:?}",
            p.base, p.animated, p.evaluated
        );
    }
    scene.set_links([])?;
    scene.evaluate();
    assert_eq!(scene.get(&roughness).unwrap().evaluated, Float(0.6));
    Ok(())
}
