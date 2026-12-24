use super::*;

impl Branch<'_> {
    fn input(&mut self, id: usize, name: &str, depth: usize) -> Expr {
        if let Some(link) = self.links.get(&(id, name)) {
            return self.output(link.from, &link.output, depth + 1);
        }
        let node = &self.tree.nodes[id];
        let value = node
            .inputs
            .get(name)
            .or_else(|| {
                node.spec()
                    .inputs
                    .iter()
                    .find(|s| s.key == name)
                    .map(|s| &s.value)
            })
            .unwrap_or(&Value::Null);
        Ok(self.program.parameter(value))
    }
    fn connected(&self, id: usize, name: &str) -> bool {
        self.links.contains_key(&(id, name))
    }
    pub(super) fn surface(&mut self) -> Expr {
        let (index, node) = self
            .tree
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| interfaces::output(&n.id))
            .min_by_key(|(i, n)| {
                (
                    !n.active,
                    !self.tree.links.iter().any(|l| l.to == *i),
                    n.id != OUTPUT,
                    match n.mode("target") {
                        "EEVEE" => 0,
                        "ALL" => 1,
                        _ => 2,
                    },
                )
            })
            .ok_or("Add a material, world, light, line style or AOV output")?;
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
                self.program.warn(&format!(
                    "{} · {}",
                    n.mode("warning_type"),
                    message.as_str().unwrap_or_default()
                ));
            }
        }
        match node.id.as_str() {
            "ShaderNodeOutputAOV" => {
                let scalar = self.connected(index, "Value") && !self.connected(index, "Color")
                    || node.text == "Value";
                if scalar {
                    return Ok(format!("gray({}.x)", self.input(index, "Value", 0)?));
                }
                return Ok(format!("vec4f({}.xyz,1.)", self.input(index, "Color", 0)?));
            }
            "ShaderNodeOutputLineStyle" => {
                self.program.wire = true;
                let c = self.input(index, "Color", 0)?;
                let a = self.input(index, "Alpha", 0)?;
                let cf = self.input(index, "Color Fac", 0)?;
                let af = self.input(index, "Alpha Fac", 0)?;
                let mut mix = Shader::new("ShaderNodeMixRGB", [0.; 2]);
                for k in ["blend_type", "use_alpha", "use_clamp"] {
                    mix.settings.insert(k.into(), node.setting(k).clone());
                }
                let args = Inputs(BTreeMap::from([
                    ("Fac", cf),
                    ("Color1", "vec4f(linear_rgb(input.color.rgb),1.)".into()),
                    ("Color2", c),
                ]));
                let line = math::operation(&mix, "Color", &args)?;
                return Ok(format!(
                    "vec4f(mix(linear_rgb(input.color.rgb),{line}.rgb,wire_mask(input,1.25,true)*mix(1.,{a}.x,{af}.x)),1.)"
                ));
            }
            _ => {}
        }
        let has_surface = self.connected(index, "Surface");
        let volume = self.connected(index, "Volume");
        if !has_surface && !volume {
            return Err(format!("Connect Surface or Volume to {}", node.spec().name));
        }
        if self.connected(index, "Displacement") {
            let displacement = self.input(index, "Displacement", 0)?;
            writeln!(
                self.code,
                "n=bump(n,input.position,dot({displacement}.xyz,n),1.);"
            )
            .unwrap();
            self.computed.clear();
        }
        let mut result = if has_surface {
            self.input(index, "Surface", 0)?
        } else {
            "vec4f(0.)".to_owned()
        };
        if node.id == "ShaderNodeOutputLight" {
            result = format!(
                "vec4f({result}.rgb*max(dot(light,n),0.)*shadow_factor(input.position,n),1.)"
            );
        }
        if node.id == "ShaderNodeOutputWorld" {
            self.program.warn("World preview · Environment on the mesh");
        }
        if volume {
            self.program.rays = !self.connected(index, "Thickness") || self.program.rays;
            let t = if self.connected(index, "Thickness") {
                format!("{}.x", self.input(index, "Thickness", 0)?)
            } else {
                "volume_length(input,generated,span.xyz,v)".into()
            };
            writeln!(self.code, "medium_depth=max(0.,{t});").unwrap();
            self.computed.clear();
            let medium = self.input(index, "Volume", 0)?;
            result = format!("composite_volume({result},{medium})");
        }
        Ok(result)
    }

    fn bundle(&mut self, id: usize, key: &str, depth: usize) -> Result<Option<String>, String> {
        if depth > 64 {
            return Err("Bundle nesting limit reached".into());
        }
        let n = &self.tree.nodes[id];
        match n.id.as_str() {
            "NodeCombineBundle" => {
                if self.connected(id, key) || n.inputs.contains_key(key) {
                    Ok(Some(self.input(id, key, depth)?))
                } else {
                    Ok(None)
                }
            }
            "NodeJoinBundle" | "NodeSeparateBundle" | "NodeReroute" => {
                for port in ["Other", "Bundle", "Input"] {
                    if let Some(link) = self.links.get(&(id, port))
                        && let Some(result) = self.bundle(link.from, key, depth + 1)?
                    {
                        return Ok(Some(result));
                    }
                }
                Ok(None)
            }
            _ => Err("Connect a bundle to Separate Bundle".into()),
        }
    }

    pub(super) fn structural(
        &mut self,
        id: usize,
        key: &str,
        depth: usize,
    ) -> Result<Option<String>, String> {
        let node = &self.tree.nodes[id];
        let number = |x: Value| {
            x.as_i64()
                .or_else(|| x.as_f64().map(|v| v as i64))
                .unwrap_or(0)
        };
        let expr = match node.id.as_str() {
            "ShaderNodeRaycast" if key == "Value" && self.connected(id, "Value") => {
                self.program.rays = true;
                self.program.screen = true;
                let serial = self.serial;
                let start = if self.connected(id, "Position") {
                    format!("{}.xyz", self.input(id, "Position", depth)?)
                } else {
                    "input.position".into()
                };
                let direction = if self.connected(id, "Direction") {
                    format!("{}.xyz", self.input(id, "Direction", depth)?)
                } else {
                    "-v".into()
                };
                let extent = self.input(id, "Length", depth)?;
                writeln!(
                    self.code,
                    "let hit{serial}=trace_scene(input,{start},{direction},{extent}.x,{});
                    let origin{serial}=input;
                    let normal{serial}=n;
                    input=hit_surface(input,hit{serial});
                    n=input.normal;
                    info=values[input.slot*2u];span=values[input.slot*2u+1u];
                    generated=(input.local_pos-info.xyz)/max(span.xyz,vec3f(1e-8));",
                    node.enabled("only_local")
                )
                .unwrap();
                let saved = std::mem::take(&mut self.computed);
                let field = self.input(id, "Value", depth)?;
                self.computed = saved;
                writeln!(
                    self.code,
                    "input=origin{serial};n=normal{serial};
                    info=values[input.slot*2u];span=values[input.slot*2u+1u];
                    generated=(input.local_pos-info.xyz)/max(span.xyz,vec3f(1e-8));"
                )
                .unwrap();
                format!("select(vec4f(0.),{field},hit{serial}.id!=0u)")
            }
            "GeometryNodeMenuSwitch" if key != "Output" => {
                let menu = self.input(id, "Menu", depth)?;
                format!(
                    "gray(select(0.,1.,{menu}.x=={}.))",
                    usize::from(key == "Item_1")
                )
            }
            "GeometryNodeWarning" => self.input(id, "Show", depth)?,
            "NodeSeparateBundle" => self
                .bundle(id, key, depth)?
                .unwrap_or_else(|| "vec4f(0.,0.,0.,1.)".into()),
            "NodeEvaluateClosure" => {
                let source = self
                    .links
                    .get(&(id, "Closure"))
                    .ok_or("Connect a closure to Evaluate Closure")?
                    .from;
                if self.tree.nodes[source].id != "NodeClosureOutput" {
                    return Err("Expected Closure Output".into());
                }
                let start = self
                    .tree
                    .partner(source, "NodeClosure")
                    .ok_or("Missing Closure Input")?;
                let argument = self.input(id, "Argument", depth)?;
                let saved = self.computed.clone();
                self.computed.insert((start, "Argument".into()), argument);
                let result = self.input(source, "Result", depth)?;
                self.computed = saved;
                result
            }
            "GeometryNodeRepeatOutput" => {
                let start = self
                    .tree
                    .partner(id, "GeometryNodeRepeat")
                    .ok_or("Missing Repeat Input")?;
                let count =
                    number(self.uniforms.constant_input(start, "Iterations", depth)?).max(0);
                if count > 64 {
                    return Err("Repeat preview supports up to 64 iterations".into());
                }
                let mut state = self.input(start, "Initial", depth)?;
                let saved = self.computed.clone();
                for i in 0..count {
                    self.computed.clone_from(&saved);
                    self.computed.insert((start, "Value".into()), state);
                    let iter = self.program.parameter(&json!(i));
                    self.computed.insert((start, "Iteration".into()), iter);
                    state = self.input(id, "Value", depth)?;
                }
                self.computed = saved;
                state
            }
            "GeometryNodeRepeatInput" if key == "Value" => self.input(id, "Initial", depth)?,
            "GeometryNodeRepeatInput" | "NodeClosureInput" => {
                return Err("Use this socket inside its paired zone".into());
            }
            "ShaderNodeGroup" => {
                let arg = self.input(id, "Input", depth)?;
                if let Some(group) = &node.group {
                    let mut child = Branch::new(self.program, group);
                    child.serial = self.serial;
                    child.computed.insert((0, "Output".into()), arg);
                    let result = child.input(1, "Input", depth + 1)?;
                    self.serial = child.serial;
                    self.code += &child.code;
                    result
                } else {
                    arg
                }
            }
            "ShaderNodeScript" => {
                let arg = self.input(id, "Input", depth)?;
                script::compile(&node.text, &arg, self.program)?
            }
            "ShaderNodeTexIES" => {
                let direction = if self.connected(id, "Vector") {
                    format!("{}.xyz", self.input(id, "Vector", depth)?)
                } else {
                    "-n".to_string()
                };
                let strength = self.input(id, "Strength", depth)?;
                ies::compile(node, &direction, &strength, self.program)?
            }
            _ if uniform::handles(&node.id) => {
                let mut value = self.uniforms.constant(id, key, depth)?;
                if let Some(text) = value.as_str() {
                    value = json!(text.trim().parse::<f64>().map_err(
                        |_| "Connect text via String Length, Match String or String to Value"
                    )?);
                }
                self.program.parameter(&value)
            }
            _ => return Ok(None),
        };
        Ok(Some(expr))
    }
}
