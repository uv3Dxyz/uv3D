//! Adapter operations for light queries and EEVEE-only shader sockets.
//! They lower to Cycles math, real triangle raycasts, BSDFs and emission.
use super::*;

impl ShaderGraph {
    fn sun(&mut self) -> Endpoint {
        self.color(self.wb.sun_direction())
    }

    fn light_transform(&mut self, n: &Shader, src: Endpoint) -> Endpoint {
        // Match the basis built by make_transform_frame in bridge.cpp.
        use glam::Vec3;
        let z = Vec3::from(self.wb.sun_direction());
        let x = if z.x.abs() < z.y.abs() {
            Vec3::X
        } else {
            Vec3::Y
        }
        .cross(z)
        .normalize();
        let y = z.cross(x).normalize();
        let axes = [x, y, z].map(|v| self.color(v.to_array()));
        let from = value(n.setting("convert_from"));
        let to = value(n.setting("convert_to"));
        let kind = value(n.setting("vector_type"));
        let convert = |g: &mut Self, v: &Endpoint, f: &str, t: &str| {
            g.op(
                "vector_transform",
                &[
                    ("transform_type", &kind),
                    ("convert_from", f),
                    ("convert_to", t),
                ],
                &[("vector", v)],
                "vector",
            )
        };
        if from == to {
            return src;
        }
        let world = if from == "light" {
            let parts = [0, 1, 2].map(|i| {
                let channel = self.component(&src, ["x", "y", "z"][i]);
                self.vec_math("multiply", &channel, &axes[i])
            });
            let xy = self.vec_math("add", &parts[0], &parts[1]);
            self.vec_math("add", &xy, &parts[2])
        } else {
            convert(self, &src, &from, "world")
        };
        if to == "light" {
            let channels = axes.map(|a| self.vec_math("dot_product", &world, &a));
            self.xyz(&channels)
        } else {
            convert(self, &world, "world", &to)
        }
    }

    fn visibility(&mut self, pos: &Endpoint, normal: &Endpoint, dir: &Endpoint) -> Endpoint {
        let delta = self.op(
            "vector_math",
            &[("math_type", "scale"), ("scale", "0.0001")],
            &[("vector1", normal)],
            "vector",
        );
        let p = self.vec_math("add", pos, &delta);
        let hit = self.op(
            "raycast",
            &[("length", "1000000")],
            &[("position", &p), ("direction", dir)],
            "is_hit",
        );
        self.invert(&hit)
    }

    fn incoming(&mut self, node: usize, key: &str, default: &str) -> Endpoint {
        if let Some(src) = self.nodes[node].inputs.get(key) {
            return src.clone();
        }
        if key == "normal" {
            return self.field("geometry", "normal");
        }
        let s = self.nodes[node]
            .attrs
            .get(key)
            .map_or(default, String::as_str);
        if s.contains(' ') {
            let mut numbers = s.split_whitespace();
            let rgb = std::array::from_fn(|_| {
                numbers
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or_default()
            });
            self.color(rgb)
        } else {
            self.scalar(s.parse().unwrap_or_default())
        }
    }

    // Cycles has no closure-to-color conversion. Evaluate the direct-light
    // preview of the same inputs, preserving emission, mixing and opacity.
    fn rgb(&mut self, src: &Endpoint, depth: usize) -> Result<(Endpoint, Endpoint), String> {
        if depth > 96 || self.nodes.len() > 4096 {
            return Err("Shader to RGB graph is too deep".into());
        }
        let id = src.0;
        if let Some(pair) = self.shading.get(&id) {
            return Ok(pair.clone());
        }
        let kind = self.nodes[id].kind;
        let result = match kind {
            "mix_closure" | "add_closure" => {
                let a = self.incoming(id, "closure1", "0");
                let b = self.incoming(id, "closure2", "0");
                let (x, xa) = self.rgb(&a, depth + 1)?;
                let (y, ya) = self.rgb(&b, depth + 1)?;
                if kind == "add_closure" {
                    (self.vec_math("add", &x, &y), self.math("maximum", &xa, &ya))
                } else {
                    let t = self.incoming(id, "fac", "0.5");
                    (self.mix(&x, &y, &t), self.mix(&xa, &ya, &t))
                }
            }
            "emission" | "background_shader" => {
                let c = self.incoming(id, "color", "1 1 1");
                let strength = self.incoming(id, "strength", "1");
                (self.vec_math("multiply", &c, &strength), self.scalar(1.))
            }
            "holdout" | "transparent_bsdf" => (self.scalar(0.), self.scalar(0.)),
            _ if !closure(src) => (src.clone(), self.scalar(1.)),
            _ => {
                let color = self.incoming(
                    id,
                    if kind == "principled_bsdf" {
                        "base_color"
                    } else {
                        "color"
                    },
                    "0.8 0.8 0.8",
                );
                let normal = self.incoming(id, "normal", "0");
                let dir = self.sun();
                let pos = self.field("geometry", "position");
                let vis = self.visibility(&pos, &normal, &dir);
                let dot = self.vec_math("dot_product", &normal, &dir);
                let diffuse = self.clamp(&dot);
                let power = self.scalar(self.wb.sunlight / std::f32::consts::PI);
                let direct = self.math("multiply", &vis, &power);
                let direct = self.math("multiply", &direct, &diffuse);
                let ambient = self.scalar(self.wb.environment);
                let light = self.math("add", &ambient, &direct);
                let shaded = self.vec_math("multiply", &light, &color);
                let emission = self.incoming(id, "emission_color", "0");
                let strength = self.incoming(id, "emission_strength", "0");
                let glow = self.vec_math("multiply", &emission, &strength);
                (
                    self.vec_math("add", &shaded, &glow),
                    self.incoming(id, "alpha", "1"),
                )
            }
        };
        self.shading.insert(id, result.clone());
        Ok(result)
    }
}

impl Branch<'_> {
    pub(super) fn lighting(
        &mut self,
        g: &mut ShaderGraph,
        id: usize,
        key: &str,
        depth: usize,
    ) -> Result<Option<Endpoint>, String> {
        let n = &self.tree.nodes[id];
        let mut input = |g: &mut ShaderGraph, name: &str| self.input(g, id, name, depth);
        let result = match n.id.as_str() {
            "ShaderNodeVectorTransform"
                if n.mode("convert_from") == "LIGHT" || n.mode("convert_to") == "LIGHT" =>
            {
                let vector = input(g, "Vector")?;
                g.light_transform(n, vector)
            }
            "ShaderNodeShaderToRGB" => {
                let shader = input(g, "Shader")?;
                let (rgb, a) = g.rgb(&shader, 0)?;
                if key == "Alpha" { a } else { rgb }
            }
            "ShaderNodeEeveeSpecular" => {
                let mut links = vec![];
                for (port, socket) in [
                    ("Base Color", "base_color"),
                    ("Normal", "normal"),
                    ("Roughness", "roughness"),
                    ("Emissive Color", "emission_color"),
                    ("Specular", "specular_tint"),
                    ("Clear Coat", "coat_weight"),
                    ("Clear Coat Roughness", "coat_roughness"),
                    ("Clear Coat Normal", "coat_normal"),
                ] {
                    links.push((socket, input(g, port)?));
                }
                let transparency = input(g, "Transparency")?;
                links.push(("alpha", g.invert(&transparency)));
                let node = g.op(
                    "principled_bsdf",
                    &[("emission_strength", "1"), ("specular_ior_level", "12.5")],
                    &[],
                    "BSDF",
                );
                for (port, src) in links {
                    g.link(&src, node.0, port);
                }
                node
            }
            "ShaderNodeLightAccumulation" => {
                let mut sum = g.scalar(0.);
                for group in ["Diffuse", "Glossy", "Transmission"] {
                    let light = input(g, &format!("{group} Light"))?;
                    let albedo = input(g, &format!("{group} Color"))?;
                    let c = g.vec_math("multiply", &light, &albedo);
                    sum = g.vec_math("add", &sum, &c);
                }
                g.op(
                    "emission",
                    &[("strength", "1")],
                    &[("color", &sum)],
                    "emission",
                )
            }
            "ShaderNodeLightInfo" | "ShaderNodeLightEvaluation" | "ShaderNodeShadowRaycast" => {
                let dir = g.sun();
                let x = match key {
                    "Power" => g.scalar(g.wb.sunlight),
                    "Color" if n.id == "ShaderNodeLightInfo" => g.color([1.; 3]),
                    "Position" => g.op(
                        "vector_math",
                        &[("math_type", "scale"), ("scale", "10000")],
                        &[("vector1", &dir)],
                        "vector",
                    ),
                    "Direction" => dir,
                    "Distance" => g.scalar(10000.),
                    "Factor" => {
                        let normal = input(g, "Normal")?;
                        if n.mode("mode") == "GLOSSY" {
                            let incoming = g.field("geometry", "incoming");
                            let halfway = g.vec_math("add", &incoming, &dir);
                            let h = g.vec_math("normalize", &halfway, &halfway);
                            let dp = g.vec_math("dot_product", &normal, &h);
                            let dot = g.clamp(&dp);
                            let rough = input(g, "Roughness")?;
                            let gloss = g.invert(&rough);
                            let scale = g.scalar(128.);
                            let power = g.math("multiply", &scale, &gloss);
                            g.math("power", &dot, &power)
                        } else {
                            let dp = g.vec_math("dot_product", &normal, &dir);
                            g.clamp(&dp)
                        }
                    }
                    _ => {
                        let pos = input(g, "Position")?;
                        let normal = input(g, "Normal")?;
                        let hard = g.visibility(&pos, &normal, &dir);
                        if n.id == "ShaderNodeShadowRaycast" {
                            let softness = input(g, "Softness")?;
                            let width = g.scalar(0.05);
                            let radius = g.math("multiply", &softness, &width);
                            let mut sum = hard;
                            for offset in [[1., 0., 0.], [-1., 0., 0.], [0., 1., 0.], [0., -1., 0.]]
                            {
                                let axis = g.color(offset);
                                let d = g.vec_math("multiply", &axis, &radius);
                                let ray = g.vec_math("add", &dir, &d);
                                let sample = g.visibility(&pos, &normal, &ray);
                                sum = g.math("add", &sum, &sample);
                            }
                            let weight = g.scalar(0.2);
                            g.math("multiply", &sum, &weight)
                        } else {
                            hard
                        }
                    }
                };
                if self.connected(id, "LightIndex") || n.inputs.contains_key("LightIndex") {
                    let index = self.input(g, id, "LightIndex", depth)?;
                    let is_sun = g.op(
                        "math",
                        &[
                            ("math_type", "compare"),
                            ("value2", "0"),
                            ("value3", "0.001"),
                        ],
                        &[("value1", &index)],
                        "value",
                    );
                    g.vec_math("multiply", &x, &is_sun)
                } else {
                    x
                }
            }
            "ShaderNodeUVAlongStroke" => {
                let uv = g.field("texture_coordinate", "UV");
                if n.setting("use_tips") == true {
                    let x = g.component(&uv, "x");
                    let y = g.component(&uv, "y");
                    let end = g.invert(&x);
                    let edge = g.math("minimum", &x, &end);
                    let ten = g.scalar(10.);
                    let t = g.math("multiply", &ten, &edge);
                    let t = g.clamp(&t);
                    let v = g.math("multiply", &y, &t);
                    let zero = g.scalar(0.);
                    g.xyz(&[x, v, zero])
                } else {
                    uv
                }
            }
            "ShaderNodeAttribute" | "ShaderNodeVertexColor" => {
                let name = if n.id == "ShaderNodeAttribute" {
                    n.mode("attribute_name")
                } else {
                    n.mode("layer_name")
                };
                let field = match n.mode("attribute_type") {
                    "OBJECT" | "INSTANCER" => g.field(
                        "object_info",
                        match name {
                            "location" | "position" => "location",
                            "index" => "object_index",
                            "random" => "random",
                            _ => "color",
                        },
                    ),
                    "VIEW_LAYER" if name == "exposure" => g.scalar(g.wb.exposure.exp2()),
                    "VIEW_LAYER" => {
                        g.color(g.wb.background.map(egui::ecolor::linear_f32_from_gamma_u8))
                    }
                    "LIGHT" if name == "direction" => g.sun(),
                    "LIGHT" => g.scalar(g.wb.sunlight),
                    _ if self.context.hit.is_some()
                        && !matches!(name, "position" | "normal" | "material_index") =>
                    {
                        let ray = self.context.hit.as_ref().unwrap().0.0;
                        let name = match name {
                            "" | "color" | "Color" | "Col" | "paint" => "vertex_color".to_owned(),
                            "uv" | "UVMap" => "uv".to_owned(),
                            "generated" => "generated".to_owned(),
                            _ => format!("uv3d_{name}"),
                        };
                        g.hit_attribute(ray, &name, key == "Alpha")
                    }
                    _ => match name {
                        "" | "color" | "Color" | "Col" | "paint" => g.field(
                            "vertex_color",
                            if key == "Alpha" { "alpha" } else { "color" },
                        ),
                        "position" | "normal" => self.geometry(g, name),
                        "uv" | "UVMap" => g.field("texture_coordinate", "UV"),
                        "generated" => g.field("texture_coordinate", "generated"),
                        "material_index" => g.field("object_info", "material_index"),
                        _ => g.op(
                            "attribute",
                            &[("attribute", &format!("uv3d_{name}"))],
                            &[],
                            &key.to_ascii_lowercase(),
                        ),
                    },
                };
                if key == "Fac" && field.1 != "fac" {
                    g.op("rgb_to_bw", &[], &[("color", &field)], "val")
                } else if key == "Alpha"
                    && field.1 != "alpha"
                    && !field.1.starts_with("hit_attr_alpha_")
                {
                    g.scalar(1.)
                } else {
                    field
                }
            }
            "ShaderNodeHairInfo" if matches!(g.proxy, Proxy::Strand(_)) => {
                let Proxy::Strand(length) = g.proxy else {
                    unreachable!()
                };
                match key {
                    "Is Strand" => g.scalar(1.),
                    "Intercept" => {
                        let uv = g.field("texture_coordinate", "UV");
                        g.component(&uv, "x")
                    }
                    "Length" => g.scalar(length),
                    "Thickness" => g.scalar((0.012 * length).max(0.0002)),
                    "Tangent Normal" => g.field("geometry", "normal"),
                    _ => g.field("object_info", "random"),
                }
            }
            "ShaderNodePointInfo" | "ShaderNodeParticleInfo"
                if matches!(g.proxy, Proxy::Point(_)) =>
            {
                let Proxy::Point(radius) = g.proxy else {
                    unreachable!()
                };
                match key {
                    "Index" | "Random" => {
                        let uv = g.field("texture_coordinate", "UV");
                        let index = g.component(&uv, "y");
                        if key == "Index" {
                            index
                        } else {
                            g.op(
                                "white_noise_texture",
                                &[("dimensions", "1D")],
                                &[("w", &index)],
                                "value",
                            )
                        }
                    }
                    "Age" => g.time(false),
                    "Lifetime" => g.scalar(f32::MAX),
                    "Size" | "Radius" => g.scalar(radius),
                    "Location" | "Position" => g.field("geometry", "position"),
                    _ => g.color([0.; 3]),
                }
            }
            "ShaderNodeHairInfo" if key == "Length" => g.field("hair_info", "size"),
            "ShaderNodeHairInfo" if key == "Random" => g.field("object_info", "random"),
            _ => return Ok(None),
        };
        Ok(Some(result))
    }
}
