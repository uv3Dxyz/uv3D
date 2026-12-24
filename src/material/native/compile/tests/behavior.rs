use super::*;

fn output(t: &Tree, index: usize, name: &str) -> Value {
    uniform::Uniforms::new(t).constant(index, name, 0).unwrap()
}

#[test]
fn text_to_number_chains_are_unicode_aware() {
    let mut t = graph(
        &[
            "FunctionNodeInputString",
            "FunctionNodeTrimString",
            "FunctionNodeReverseString",
            "FunctionNodeSliceString",
            "FunctionNodeStringToValue",
            OUTPUT,
        ],
        vec![
            link(0, "String", 1, "String"),
            link(1, "String", 2, "String"),
            link(2, "String", 3, "String"),
            link(3, "String", 4, "String"),
            link(4, "Value", 5, "Surface"),
        ],
    );
    t.nodes[0]
        .settings
        .insert("string".into(), json!("  524.0λ  "));
    t.nodes[3].inputs.insert("Position".into(), json!(1));
    assert_eq!(output(&t, 2, "String"), json!("λ0.425"));
    assert_eq!(output(&t, 4, "Value"), json!(0.425));
    assert_eq!(output(&t, 4, "Length"), json!(5));
    assert!(checked(&t).values.contains(&[0.425, 0.425, 0.425, 1.]));
    let mut t = graph(
        &[
            "FunctionNodeValueToString",
            "FunctionNodeFormatString",
            "FunctionNodeReplaceString",
            "FunctionNodeSetStringCase",
            "FunctionNodeMatchString",
            "FunctionNodeFindInString",
        ],
        vec![
            link(0, "String", 1, "0"),
            link(1, "String", 2, "String"),
            link(2, "String", 3, "String"),
            link(3, "String", 4, "String"),
            link(3, "String", 5, "String"),
        ],
    );
    t.nodes[0].inputs.insert("Value".into(), json!(12.345));
    t.nodes[0].inputs.insert("Decimals".into(), json!(2));
    t.nodes[1]
        .inputs
        .insert("Format".into(), json!("colour {0}"));
    t.nodes[2].inputs.insert("Find".into(), json!("ou"));
    t.nodes[2].inputs.insert("Replace".into(), json!("o"));
    t.nodes[4].inputs.insert("Key".into(), json!("COLOR 12.35"));
    t.nodes[5].inputs.insert("Search".into(), json!("O"));
    t.validate().unwrap();
    assert_eq!(output(&t, 4, "Result"), json!(true));
    assert_eq!(output(&t, 5, "Count"), json!(2));
    assert_eq!(output(&t, 5, "First Found"), json!(1));
}

#[test]
fn paired_body_is_evaluated_once_per_iteration_and_bound_per_call() {
    let mut t = graph(
        &[
            "GeometryNodeRepeatInput",
            "GeometryNodeRepeatOutput",
            "ShaderNodeMath",
            "NodeClosureInput",
            "NodeClosureOutput",
            "NodeEvaluateClosure",
            "ShaderNodeInvert",
            OUTPUT,
        ],
        vec![
            link(0, "Value", 2, "Value"),
            link(0, "Iteration", 2, "Value_001"),
            link(2, "Value", 1, "Value"),
            link(3, "Argument", 6, "Color"),
            link(6, "Color", 4, "Result"),
            link(4, "Closure", 5, "Closure"),
            link(1, "Value", 5, "Argument"),
            link(5, "Result", 7, "Surface"),
        ],
    );
    t.nodes[0].inputs.insert("Iterations".into(), json!(3));
    let three = checked(&t);
    assert!(three.values.contains(&[2., 2., 2., 1.]));
    t.nodes[0].inputs.insert("Iterations".into(), json!(0));
    let zero = checked(&t);
    assert_ne!(three.source, zero.source);
    assert!(!zero.values.contains(&[2., 2., 2., 1.]));
    t.nodes[0].inputs.insert("Iterations".into(), json!(65));
    assert!(build(vec![[0.; 4]; 2], &[&t], None).is_err());
}

#[test]
fn scene_time_reads_playhead_and_project_seconds() {
    for (socket, field) in [("Frame", "scene.tint.z"), ("Seconds", "scene.tint.w")] {
        let t = graph(
            &["GeometryNodeInputSceneTime", OUTPUT],
            vec![link(0, socket, 1, "Surface")],
        );
        let program = checked(&t);
        assert!(program.animated && program.source.contains(field));
    }
}

#[test]
fn script_is_bounded_and_never_accepts_arbitrary_shader_source() {
    let mut t = graph(
        &["ShaderNodeScript", OUTPUT],
        vec![link(0, "Result", 1, "Surface")],
    );
    t.nodes[0].text = "color(sin(time), u, noise(P * 3).x) * Input".into();
    let program = checked(&t);
    assert!(program.animated && program.uv);
    for code in [
        "Input; discard;",
        "unsafe_function(P)",
        "color(0,0)",
        "sin(".repeat(80).as_str(),
    ] {
        t.nodes[0].text = code.into();
        assert!(build(vec![[0.; 4]; 2], &[&t], None).is_err());
    }
}

#[test]
fn ies_distribution_and_missing_files_are_validated() {
    let mut t = graph(
        &["ShaderNodeTexIES", OUTPUT],
        vec![link(0, "Fac", 1, "Surface")],
    );
    t.nodes[0].text = PROFILE.into();
    let program = checked(&t);
    assert_eq!(program.values.last(), Some(&[0.5; 4]));
    t.nodes[0].text = PROFILE.replace("TILT=NONE", "TILT=INCLUDE");
    assert!(build(vec![[0.; 4]; 2], &[&t], None).is_err());
}

#[test]
fn output_selection_and_group_roundtrip() {
    let mut t = graph(
        &[
            "ShaderNodeGroup",
            "ShaderNodeOutputAOV",
            "ShaderNodeVolumeScatter",
            OUTPUT,
        ],
        vec![
            link(0, "Result", 1, "Color"),
            link(2, "Volume", 3, "Volume"),
        ],
    );
    assert!(checked(&t).source.contains("return composite_volume("));
    t.nodes[1].active = true;
    let group = t.nodes[0].group.as_mut().unwrap();
    group
        .nodes
        .push(Shader::new("ShaderNodeInvert", [250., 0.]));
    group.links = vec![link(0, "Output", 2, "Color"), link(2, "Color", 1, "Input")];
    let saved: Tree = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
    assert_eq!(t, saved);
    let p = checked(&saved);
    assert!(p.source.contains("let r"));
    assert!(!p.source.contains("return composite_volume("));
}
