//! Control nodes specialize the connected shader graph. A zone gets a fresh
//! cache for each invocation, with its input ports bound to Cycles outputs.
use super::*;

impl Branch<'_> {
    pub(super) fn surface(&mut self, g: &mut ShaderGraph, base: Material) -> Result<(), String> {
        let (id, output) = active_output(self.tree).ok_or("Connect a Cycles or All output")?;
        for (i, n) in self
            .tree
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.id == "GeometryNodeWarning")
        {
            if self
                .uniforms
                .constant_input(i, "Show", 0)
                .is_ok_and(|v| v == true || v.as_f64().is_some_and(|x| x != 0.))
            {
                let message = self.uniforms.constant_input(i, "Message", 0)?;
                g.warnings.push(format!(
                    "{} · {}",
                    n.mode("warning_type"),
                    message.as_str().unwrap_or_default()
                ));
            }
        }
        let surface = match output.id.as_str() {
            "ShaderNodeOutputAOV" => {
                let scalar = output.text == "Value"
                    || (self.connected(id, "Value") && !self.connected(id, "Color"));
                let field = self.input(g, id, if scalar { "Value" } else { "Color" }, 0)?;
                if scalar {
                    let one = g.scalar(1.);
                    g.math("multiply", &field, &one)
                } else {
                    field
                }
            }
            "ShaderNodeOutputLineStyle" => {
                let color = self.input(g, id, "Color", 0)?;
                let factor = self.input(g, id, "Color Fac", 0)?;
                let alpha = self.input(g, id, "Alpha", 0)?;
                let af = self.input(g, id, "Alpha Fac", 0)?;
                let line = g.op(
                    "wireframe",
                    &[("use_pixel_size", "1"), ("size", "1.25")],
                    &[],
                    "fac",
                );
                let bg = g.color(base.color.map(egui::ecolor::linear_f32_from_gamma_u8));
                let fg = g.op(
                    "mix",
                    &[
                        ("mix_type", &value(output.setting("blend_type"))),
                        ("use_clamp", &value(output.setting("use_clamp"))),
                    ],
                    &[("color1", &bg), ("color2", &color), ("fac", &factor)],
                    "color",
                );
                let opacity = g.op(
                    "mix_float",
                    &[("a", "1")],
                    &[("b", &alpha), ("fac", &af)],
                    "result",
                );
                let t = g.math("multiply", &line, &opacity);
                g.mix(&bg, &fg, &t)
            }
            _ => {
                for socket in ["Surface", "Volume", "Displacement"] {
                    if self.connected(id, socket) {
                        let src = self.input(g, id, socket, 0)?;
                        g.link(&src, 0, &socket.to_ascii_lowercase());
                    }
                }
                if !g.nodes[0].inputs.contains_key("surface")
                    && !g.nodes[0].inputs.contains_key("volume")
                {
                    return Err(format!(
                        "Connect Surface or Volume to {}",
                        output.spec().name
                    ));
                }
                return Ok(());
            }
        };
        g.link(&surface, 0, "surface");
        Ok(())
    }

    fn source(&self, id: usize, name: &str) -> Option<&Link> {
        self.tree
            .links
            .iter()
            .find(|l| l.to == id && l.input == name)
    }
    pub(super) fn connected(&self, id: usize, name: &str) -> bool {
        self.source(id, name).is_some()
    }
    pub(super) fn input(
        &mut self,
        g: &mut ShaderGraph,
        id: usize,
        key: &str,
        depth: usize,
    ) -> Result<Endpoint, String> {
        if let Some(l) = self.source(id, key).cloned() {
            return self.visit(g, l.from, &l.output, depth + 1);
        }
        let n = &self.tree.nodes[id];
        if let Some(v) = n.inputs.get(key) {
            return g.literal(v);
        }
        if let Some(s) = n.spec().inputs.iter().find(|s| s.key == key)
            && !s.value.is_null()
        {
            return g.literal(&s.value);
        }
        Ok(match key {
            "Normal" | "Clear Coat Normal" | "Coat Normal" => self.geometry(g, "normal"),
            "Position" => self.geometry(g, "position"),
            "Direction" => {
                let incoming = g.field("geometry", "incoming");
                let minus = g.scalar(-1.);
                g.vec_math("multiply", &incoming, &minus)
            }
            _ => g.scalar(0.),
        })
    }

    pub(super) fn geometry(&self, g: &mut ShaderGraph, key: &str) -> Endpoint {
        if let Some((p, n)) = &self.context.hit {
            match key {
                "position" => return p.clone(),
                "normal" | "true_normal" => return n.clone(),
                _ => {}
            }
        }
        g.field("geometry", key)
    }

    fn bundle(
        &mut self,
        g: &mut ShaderGraph,
        id: usize,
        key: &str,
        depth: usize,
    ) -> Result<Option<Endpoint>, String> {
        if depth > 64 {
            return Err("Bundle nesting limit reached".into());
        }
        match self.tree.nodes[id].id.as_str() {
            "NodeCombineBundle" => {
                if self.connected(id, key) || self.tree.nodes[id].inputs.contains_key(key) {
                    Ok(Some(self.input(g, id, key, depth)?))
                } else {
                    Ok(None)
                }
            }
            "NodeJoinBundle" | "NodeSeparateBundle" | "NodeReroute" => {
                for name in ["Other", "Bundle", "Input"] {
                    if let Some(src) = self.source(id, name)
                        && let Some(field) = self.bundle(g, src.from, key, depth + 1)?
                    {
                        return Ok(Some(field));
                    }
                }
                Ok(None)
            }
            _ => Err("Connect a bundle to Separate Bundle".into()),
        }
    }

    fn switch(
        &mut self,
        g: &mut ShaderGraph,
        id: usize,
        key: &str,
        depth: usize,
    ) -> Result<Endpoint, String> {
        let n = &self.tree.nodes[id];
        let (control, a, b) = match n.id.as_str() {
            "GeometryNodeMenuSwitch" => ("Menu", "Item_0", "Item_1"),
            "GeometryNodeIndexSwitch" => ("Index", "Item_0", "Item_1"),
            "NodeEnableOutput" => ("Enable", "", "Value"),
            _ => ("Switch", "False", "True"),
        };
        let boolean = matches!(control, "Enable" | "Switch");
        let indicator = control == "Menu" && key != "Output";
        if let Ok(v) = self.uniforms.constant_input(id, control, depth)
            && (v.is_boolean() || v.is_number())
        {
            let x = v.as_f64().unwrap_or_else(|| f64::from(v == true));
            if indicator {
                return Ok(g.scalar(f32::from(x == f64::from(key == b))));
            }
            let second = if boolean { x != 0. } else { x >= 1. };
            return self.input(g, id, if second { b } else { a }, depth);
        }
        let selector = self.input(g, id, control, depth)?;
        let t = if indicator {
            let target = g.scalar(f32::from(key == b));
            return Ok(g.op(
                "math",
                &[("math_type", "compare"), ("value3", "0.00001")],
                &[("value1", &selector), ("value2", &target)],
                "value",
            ));
        } else if boolean {
            let x = g.unary("absolute", &selector);
            let zero = g.scalar(0.);
            g.math("greater_than", &x, &zero)
        } else {
            let one = g.scalar(1.);
            let low = g.math("less_than", &selector, &one);
            g.invert(&low)
        };
        let left = self.input(g, id, a, depth)?;
        let right = self.input(g, id, b, depth)?;
        Ok(g.mix(&left, &right, &t))
    }

    pub(super) fn special(
        &mut self,
        g: &mut ShaderGraph,
        id: usize,
        key: &str,
        depth: usize,
    ) -> Result<Option<Endpoint>, String> {
        let n = &self.tree.nodes[id];
        let result = match n.id.as_str() {
            "NodeReroute" => self.input(g, id, "Input", depth)?,
            "NodeImplicitConversion" => {
                let src = self.input(g, id, "Value", depth)?;
                match n.mode("data_type") {
                    "FLOAT" => {
                        let one = g.scalar(1.);
                        g.math("multiply", &src, &one)
                    }
                    "INT" => g.unary("trunc", &src),
                    "BOOLEAN" => {
                        let a = g.unary("absolute", &src);
                        let zero = g.scalar(0.);
                        g.math("greater_than", &a, &zero)
                    }
                    _ => src,
                }
            }
            "ShaderNodeGroup" => {
                let input = self.input(g, id, "Input", depth)?;
                if let Some(group) = n.group.as_deref() {
                    let mut child = Branch::new(group, self.fields);
                    child.context.hit = self.context.hit.clone();
                    child.context.bindings.insert((0, "Output".into()), input);
                    child.input(g, 1, "Input", depth + 1)?
                } else {
                    input
                }
            }
            "GeometryNodeInputSceneTime" => g.time(key == "Frame"),
            "ShaderNodeVolumeInfo" => {
                // Use the corresponding mesh field when present. Otherwise
                // let Cycles read its standard volume attributes.
                let name = key.to_ascii_lowercase();
                if !self.fields.contains(&name) {
                    return Ok(None);
                }
                let attribute = format!("uv3d_{name}");
                let vector = if let Some((pos, _)) = &self.context.hit {
                    g.hit_attribute(pos.0, &attribute, false)
                } else {
                    g.op("attribute", &[("attribute", &attribute)], &[], "vector")
                };
                if key == "Color" {
                    vector
                } else {
                    g.component(&vector, "x")
                }
            }
            "GeometryNodeWarning" => self.input(g, id, "Show", depth)?,
            "GeometryNodeSwitch"
            | "GeometryNodeIndexSwitch"
            | "GeometryNodeMenuSwitch"
            | "NodeEnableOutput" => self.switch(g, id, key, depth)?,
            "NodeSeparateBundle" => self
                .bundle(g, id, key, depth)?
                .unwrap_or_else(|| g.color([0.; 3])),
            "NodeEvaluateClosure" => {
                let end = self
                    .source(id, "Closure")
                    .ok_or("Connect a closure to Evaluate Closure")?
                    .from;
                if self.tree.nodes[end].id != "NodeClosureOutput" {
                    return Err("Expected Closure Output".into());
                }
                let start = self
                    .tree
                    .partner(end, "NodeClosure")
                    .ok_or("Missing Closure Input")?;
                let arg = self.input(g, id, "Argument", depth)?;
                let saved = std::mem::take(&mut self.context);
                self.context = saved.child();
                self.context
                    .bindings
                    .insert((start, "Argument".into()), arg);
                let result = self.input(g, end, "Result", depth)?;
                self.context = saved;
                result
            }
            "GeometryNodeRepeatOutput" => {
                let start = self
                    .tree
                    .partner(id, "GeometryNodeRepeat")
                    .ok_or("Missing Repeat Input")?;
                let count = self
                    .uniforms
                    .constant_input(start, "Iterations", depth)?
                    .as_f64()
                    .unwrap_or_default() as usize;
                if count > 64 {
                    return Err("Repeat preview supports up to 64 iterations".into());
                }
                let mut state = self.input(g, start, "Initial", depth)?;
                let saved = std::mem::take(&mut self.context);
                for i in 0..count {
                    self.context = saved.child();
                    self.context.bindings.insert((start, "Value".into()), state);
                    self.context
                        .bindings
                        .insert((start, "Iteration".into()), g.scalar(i as f32));
                    state = self.input(g, id, "Value", depth)?;
                }
                self.context = saved;
                state
            }
            "GeometryNodeRepeatInput" if key == "Value" => self.input(g, id, "Initial", depth)?,
            "GeometryNodeRepeatInput" | "NodeClosureInput" => {
                return Err("Use this socket inside its paired zone".into());
            }
            "FunctionNodeInputVector" => g.literal(n.setting("vector"))?,
            "FunctionNodeInputBool" | "FunctionNodeInputInt" => {
                g.literal(&self.uniforms.constant(id, key, 0)?)?
            }
            _ if uniform::handles(&n.id) => g.literal(&self.uniforms.constant(id, key, 0)?)?,
            "ShaderNodeScript" => {
                let arg = self.input(g, id, "Input", depth)?;
                script::compile(g, &n.text, arg, self.context.hit.clone())?
            }
            "ShaderNodeSqueeze" => {
                let x = self.input(g, id, "Value", depth)?;
                let width = self.input(g, id, "Width", depth)?;
                let center = self.input(g, id, "Center", depth)?;
                let delta = g.math("subtract", &center, &x);
                let z = g.math("multiply", &delta, &width);
                let e = g.unary("exponent", &z);
                let one = g.scalar(1.);
                let denom = g.math("add", &one, &e);
                g.math("divide", &one, &denom)
            }
            "ShaderNodeNewGeometry" if self.context.hit.is_some() => {
                self.geometry(g, &socket("geometry", key, true))
            }
            "ShaderNodeTexCoord" | "ShaderNodeUVMap"
                if self.context.hit.is_some() && matches!(key, "Generated" | "UV") =>
            {
                let ray = self.context.hit.as_ref().unwrap().0.0;
                g.hit_attribute(ray, if key == "UV" { "uv" } else { "generated" }, false)
            }
            "ShaderNodeRaycast" => {
                let pos = self.input(g, id, "Position", depth)?;
                let dir = self.input(g, id, "Direction", depth)?;
                let len = self.input(g, id, "Length", depth)?;
                let ray = g.op(
                    "raycast",
                    &[("only_local", &value(n.setting("only_local")))],
                    &[("position", &pos), ("direction", &dir), ("length", &len)],
                    "is_hit",
                );
                if key == "Value" {
                    let saved = std::mem::take(&mut self.context);
                    self.context = saved.child();
                    self.context.hit =
                        Some(((ray.0, "hit_position".into()), (ray.0, "hit_normal".into())));
                    let field = self.input(g, id, "Value", depth)?;
                    self.context = saved;
                    g.vec_math("multiply", &field, &ray)
                } else {
                    (ray.0, socket("raycast", key, true))
                }
            }
            _ => return self.lighting(g, id, key, depth),
        };
        Ok(Some(result))
    }
}
