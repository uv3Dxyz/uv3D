use super::*;
use crate::render::{Format, composite::Image, job};
use serde_json::json;
use std::sync::Arc;

fn add(g: &mut Graph, name: &str, source: Option<NodeId>) -> NodeId {
    let key = Entry::lookup(name).unwrap();
    g.add(
        Kind::Compositor(Box::new(Compositor::new(Op::Blender(key)))),
        source,
    )
}
fn params(g: &mut Graph, id: NodeId) -> &mut Parameters {
    let Kind::Compositor(c) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    c.blender.as_mut().unwrap()
}

#[test]
fn catalog_roundtrips_with_stable_names_and_real_sockets() {
    assert_eq!(CATALOG.len(), 205);
    assert_eq!(CATALOG.iter().filter(|s| s.asset.is_some()).count(), 18);
    let mut g = Graph::default();
    g.clear();
    for op in catalog() {
        let key = op.backend().unwrap();
        assert_eq!(Entry::lookup(key.identifier()), Some(key));
        let c = Compositor::new(op);
        assert!(c.valid(), "{}", op.name());
        let id = g.add(Kind::Compositor(Box::new(c)), None);
        let n = g.get(id).unwrap();
        assert_eq!(n.input_socket_count(), key.spec().inputs.len());
        assert_eq!(
            n.has_output_port(),
            !key.spec().outputs.is_empty(),
            "{}",
            op.name()
        );
        for i in 0..op.inputs() {
            assert!(!op.socket(i).is_empty(), "{}", op.name());
        }
    }
    g.validate().unwrap();
    let data = serde_json::to_string(&g).unwrap();
    let copy: Graph = serde_json::from_str(&data).unwrap();
    copy.validate().unwrap();
    assert_eq!(copy, g);
    assert!(
        serde_json::from_str::<Graph>(&data.replace("CompositorNodeGlare", "UnknownNode")).is_err()
    );
}
#[test]
fn blender_scalar_socket_animation_and_color_auto_link() {
    let mut g = Graph::default();
    g.clear();
    let a = add(&mut g, "CompositorNodeRGB", None);
    let b = add(&mut g, "ShaderNodeMix:RGBA", Some(a));
    let spec = Entry::lookup("ShaderNodeMix:RGBA").unwrap().spec();
    let slot = spec.inputs.iter().position(|f| f.key == "A_Color").unwrap();
    assert_eq!(g.get(b).unwrap().inputs[slot], Some(a));
    let id = add(&mut g, "CompositorNodeExposure", Some(b));
    assert!(g.key_node(id, Some("socket_1"), false));
    g.seek(11);
    let Kind::Compositor(c) = &mut g.get_mut(id).unwrap().kind else {
        unreachable!()
    };
    c.scalar_inputs[0] = 2.;
    assert!(g.key_node(id, Some("socket_1"), false));
    let mut copy: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    copy.validate().unwrap();
    for (frame, value) in [(1, 0.), (11, 2.)] {
        copy.seek(frame);
        let Kind::Compositor(c) = &copy.get(id).unwrap().kind else {
            unreachable!()
        };
        assert_eq!(c.scalar_inputs[0], value);
    }
}
#[test]
fn invalid_properties_and_socket_overrides_are_rejected() {
    let mut g = Graph::default();
    let a = add(&mut g, "CompositorNodeSceneTime", None);
    let b = add(&mut g, "CompositorNodeExposure", Some(a));
    params(&mut g, b)
        .settings
        .insert("name".into(), json!("invalid"));
    assert!(g.validate().is_err());
    params(&mut g, b).settings.clear();
    params(&mut g, b).links.insert(0, 1);
    let other = add(&mut g, "CompositorNodeRGB", None);
    assert!(g.connect(other, b, 0));
    assert!(params(&mut g, b).links.is_empty());
    params(&mut g, b).output = 99;
    assert!(g.validate().is_err());
}

#[test]
#[ignore = "requires Blender 5.3"]
fn mixed_native_and_blender_hdr_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input with spaces.exr");
    let source: Image = Arc::new(image::Rgba32FImage::from_pixel(
        41,
        23,
        image::Rgba([1.5, 0.25, 0.125, 0.5]),
    ));
    job::save(&path, Format::Exr, &source, None, &false.into()).unwrap();
    let mut g = Graph::default();
    g.clear();
    let mut file = Compositor::new(Op::Image);
    file.path = path;
    let start = g.add(Kind::Compositor(Box::new(file)), None);
    let exp = add(&mut g, "CompositorNodeExposure", Some(start));
    let Kind::Compositor(c) = &mut g.get_mut(exp).unwrap().kind else {
        unreachable!()
    };
    c.scalar_inputs[0] = 1.;
    let reroute = add(&mut g, "NodeReroute", Some(exp));
    let blur = add(&mut g, "CompositorNodeBlur", Some(reroute));
    params(&mut g, blur)
        .inputs
        .insert("Size".into(), json!([2.0, 2.0]));
    let end = g.add(
        Kind::Compositor(Box::new(Compositor::new(Op::Composite))),
        Some(blur),
    );
    g.validate().unwrap();
    let result = job::run(g, end, false, None, &job::Control::default())
        .unwrap()
        .unwrap();
    let img = &result.layers[0].1;
    assert_eq!(img.dimensions(), (41, 23));
    let pixel = img.get_pixel(20, 11);
    for (v, want) in pixel.0.into_iter().zip([3., 0.5, 0.25, 0.5]) {
        assert!((v - want).abs() < 0.005, "{pixel:?}");
    }
}
#[test]
#[ignore = "requires Blender 5.3"]
fn typed_subgraph_time_and_essentials() {
    let mut g = Graph::default();
    g.clear();
    g.seek(7);
    let time = add(&mut g, "CompositorNodeSceneTime", None);
    let math = add(&mut g, "ShaderNodeMath", Some(time));
    params(&mut g, math).links.insert(0, 1);
    params(&mut g, math)
        .settings
        .insert("operation".into(), json!("MULTIPLY"));
    let Kind::Compositor(c) = &mut g.get_mut(math).unwrap().kind else {
        unreachable!()
    };
    c.scalar_inputs[1] = 0.1;
    let blank = add(&mut g, "CompositorNodeBlankImage", Some(math));
    params(&mut g, blank)
        .inputs
        .insert("Size".into(), json!([40, 24]));
    let asset = add(&mut g, "CompositorNodeGroup:Sepia", Some(blank));
    g.validate().unwrap();
    let out = add(&mut g, "NodeGroupOutput", Some(asset));
    let frame = job::run(g, out, false, None, &Default::default())
        .unwrap()
        .unwrap();
    let image = &frame.layers[0].1;
    assert_eq!(image.dimensions(), (40, 24));
    let p = image.get_pixel(10, 10);
    assert!(p[0] > p[2] && p[0] > 0.5, "{p:?}");
}

#[test]
#[ignore = "requires Blender 5.3"]
fn cancel_blender_worker() {
    use std::{
        sync::atomic::{AtomicBool, Ordering},
        time::Duration,
    };
    let mut g = Graph::default();
    let n = add(&mut g, "CompositorNodeBlankImage", None);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(150));
            stop.store(true, Ordering::Relaxed);
        });
        let error = evaluate(&g, n, n, &[n], &Default::default(), [640, 360], &stop).unwrap_err();
        assert_eq!(error, "Render cancelled");
    });
}
