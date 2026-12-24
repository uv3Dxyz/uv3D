//! Native interfaces for Blender nodes whose sockets are created interactively.
//! Keep the generated catalog reproducible and retain existing socket IDs.
use super::*;

fn port(key: &str, kind: &str, value: Value) -> Socket {
    Socket {
        name: key.into(),
        key: key.into(),
        kind: kind.into(),
        hidden: false,
        value,
    }
}
fn color(name: &str) -> Socket {
    port(name, "RGBA", json!([0., 0., 0., 1.]))
}

pub(super) fn catalog() -> Vec<Spec> {
    let mut list: Vec<Spec> =
        serde_json::from_str(include_str!("catalog.json")).expect("built-in material catalog");
    for spec in &mut list {
        for socket in spec.inputs.iter_mut().chain(&mut spec.outputs) {
            if socket.key == "__extend__" {
                socket.hidden = true;
            }
            if socket.kind == "MENU" && socket.value.is_null() {
                socket.value = json!(0);
            }
            if socket.kind == "BOOLEAN" && socket.value.is_null() {
                socket.value = json!(false);
            }
        }
        let (ins, outs) = (&mut spec.inputs, &mut spec.outputs);
        match spec.id.as_str() {
            "FunctionNodeInputMenu" => outs[0].value = json!(0),
            "FunctionNodeFormatString" => {
                ins.extend(["0", "1", "2", "3"].map(|s| port(s, "STRING", json!(""))))
            }
            "GeometryNodeRepeatInput" => {
                ins.push(color("Initial"));
                outs.push(color("Value"));
            }
            "GeometryNodeRepeatOutput" => {
                ins.push(color("Value"));
                outs.push(color("Value"));
            }
            "NodeClosureInput" => outs.push(color("Argument")),
            "NodeClosureOutput" => ins.push(color("Result")),
            "NodeEvaluateClosure" => {
                ins.push(color("Argument"));
                outs.push(color("Result"));
            }
            "NodeCombineBundle" => ins.extend(["A", "B", "C", "D"].map(color)),
            "NodeJoinBundle" => ins.push(port("Other", "BUNDLE", Value::Null)),
            "NodeSeparateBundle" => outs.extend(["A", "B", "C", "D"].map(color)),
            "ShaderNodeGroup" | "ShaderNodeScript" => {
                ins.push(color("Input"));
                outs.push(color("Result"));
            }
            "ShaderNodeRaycast" => {
                ins.push(color("Value"));
                outs.push(color("Value"));
            }
            _ => {}
        }
    }
    list
}

pub(super) fn output(id: &str) -> bool {
    matches!(
        id,
        OUTPUT
            | "ShaderNodeOutputWorld"
            | "ShaderNodeOutputLight"
            | "ShaderNodeOutputLineStyle"
            | "ShaderNodeOutputAOV"
    )
}

impl Tree {
    pub(super) fn group() -> Self {
        Self {
            nodes: vec![
                Shader::new("NodeReroute", [0., 0.]),
                Shader::new("NodeReroute", [0., 160.]),
            ],
            links: vec![Link {
                from: 0,
                to: 1,
                output: "Output".into(),
                input: "Input".into(),
            }],
        }
    }
    pub(super) fn partner(&self, end: usize, prefix: &str) -> Option<usize> {
        let mut count = 0;
        for i in (0..end).rev() {
            if let Some(suffix) = self.nodes[i].id.strip_prefix(prefix) {
                match suffix {
                    "Input" if count == 0 => return Some(i),
                    "Input" => count -= 1,
                    "Output" => count += 1,
                    _ => {}
                }
            }
        }
        None
    }
}
