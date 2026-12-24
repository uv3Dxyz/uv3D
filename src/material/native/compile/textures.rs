use super::*;

impl Program {
    pub(super) fn texture(&mut self, node: &Shader, key: &str, a: &Inputs) -> Expr {
        let id = node.id.trim_start_matches("ShaderNodeTex");
        let v = |k| a.v(k);
        let f = |k| a.f(k);
        let xyz = v("Vector");
        let w = f("W");
        let scale = f("Scale");
        let noise = match node.mode("noise_dimensions") {
            "1D" => format!("vec3f({w},0.,0.)"),
            "2D" => format!("vec3f({xyz}.xy,0.)"),
            "4D" => format!("({xyz}+vec3f(0.13,0.77,0.49)*{w})"),
            _ => xyz.clone(),
        };
        let p = format!("({xyz}*{scale})");
        let color_or_value = |x: String| {
            if key == "Color" {
                format!("vec4f({x},1.)")
            } else {
                format!("gray({x}.x)")
            }
        };
        Ok(match id {
            "Image" | "Environment" => {
                let Some(path) = &node.image else {
                    self.warn("Choose a PNG for the image texture");
                    return Ok("vec4f(1.,0.,1.,1.)".into());
                };
                let map = (path.clone(), node.tiled);
                let index = self.maps.iter().position(|m| *m == map).unwrap_or_else(|| {
                    self.maps.push(map);
                    self.maps.len() - 1
                });
                if index >= MAX_IMAGES {
                    return Err(format!(
                        "Preview supports up to {MAX_IMAGES} different image sets"
                    ));
                }
                let coords = match node.mode("projection") {
                    "SPHERE" => format!("spherical({xyz}*2.-1.)"),
                    "EQUIRECTANGULAR" => format!("spherical({xyz})"),
                    "TUBE" => format!("vec2f(spherical({xyz}*2.-1.).x,{xyz}.z)"),
                    "BOX" => format!(
                        "select(select({xyz}.xy,{xyz}.xz,abs(n.y)>abs(n.z)),{xyz}.yz,abs(n.x)>max(abs(n.y),abs(n.z)))"
                    ),
                    _ => format!("{xyz}.xy"),
                };
                let extend = match node.mode("extension") {
                    "EXTEND" => 1,
                    "CLIP" => 2,
                    "MIRROR" => 3,
                    _ => 0,
                };
                let sample = format!(
                    "sample_map(map{index},{index}u,{},{coords},{extend}u,{},{})",
                    node.tiled,
                    node.mode("interpolation") == "Closest",
                    node.non_color
                );
                if key == "Alpha" {
                    format!("gray({sample}.a)")
                } else {
                    sample
                }
            }
            "Checker" => {
                let factor = format!("(2.*fract(dot(floor({p}),vec3f(0.5))))");
                if key == "Fac" {
                    format!("gray({factor})")
                } else {
                    format!("mix({},{},{factor})", a.get("Color1"), a.get("Color2"))
                }
            }
            "Noise" => {
                let expr = format!(
                    "fractal({noise}*{scale},{},{},{},{})",
                    f("Detail"),
                    f("Roughness"),
                    f("Lacunarity"),
                    f("Distortion")
                );
                if node.mode("noise_type") != "FBM" {
                    let mode = match node.mode("noise_type") {
                        "MULTIFRACTAL" => 1,
                        "RIDGED_MULTIFRACTAL" => 2,
                        "HYBRID_MULTIFRACTAL" => 3,
                        _ => 4,
                    };
                    return Ok(color_or_value(format!(
                        "multi_noise({noise}*{scale},{},{},{},{},{},{},{mode}u)",
                        f("Detail"),
                        f("Roughness"),
                        f("Lacunarity"),
                        f("Distortion"),
                        f("Offset"),
                        f("Gain")
                    )));
                }
                color_or_value(if node.enabled("normalize") {
                    expr
                } else {
                    format!("({expr}*2.-1.)")
                })
            }
            "WhiteNoise" => color_or_value(format!("hash3({noise})")),
            "Voronoi" => {
                let flat = node.mode("voronoi_dimensions") == "2D";
                let cell = format!("cells({p},{},{flat})", f("Randomness"));
                match key {
                    "Color" => format!("vec4f({cell}.color,1.)"),
                    "Position" => format!("vec4f({cell}.point/max({scale},1e-6),1.)"),
                    "Radius" => format!("gray(0.5*{cell}.second)"),
                    _ => match node.mode("feature") {
                        "F2" => format!("gray({cell}.second)"),
                        "DISTANCE_TO_EDGE" => format!("gray(0.5*({cell}.second-{cell}.d))"),
                        _ => format!("gray({cell}.d)"),
                    },
                }
            }
            "Gradient" => {
                let t = match node.mode("gradient_type") {
                    "QUADRATIC" => format!("pow(max({xyz}.x,0.),2.)"),
                    "EASING" => format!("smoothstep(0.,1.,{xyz}.x)"),
                    "DIAGONAL" => format!("0.5*({xyz}.x+{xyz}.y)"),
                    "RADIAL" => format!("0.5+atan2({xyz}.y,{xyz}.x)/6.2831853"),
                    "SPHERICAL" => format!("1.-length({xyz})"),
                    "QUADRATIC_SPHERE" => format!("pow(max(1.-length({xyz}),0.),2.)"),
                    _ => format!("{xyz}.x"),
                };
                format!("gray(saturate({t}))")
            }
            "Wave" => {
                let phase = if node.mode("wave_type") == "RINGS" {
                    let swizzle = match node.mode("rings_direction") {
                        "X" => "yz",
                        "Y" => "xz",
                        "Z" => "xy",
                        _ => "xyz",
                    };
                    format!("length({p}.{swizzle})")
                } else {
                    match node.mode("bands_direction") {
                        "Y" => format!("{p}.y"),
                        "Z" => format!("{p}.z"),
                        "DIAGONAL" => format!("dot({p},vec3f(1.))"),
                        _ => format!("{p}.x"),
                    }
                };
                let t = format!(
                    "({phase}*20.+{}+{}*(fractal({p}*{},{},{},2.,0.).x*2.-1.))",
                    f("Phase Offset"),
                    f("Distortion"),
                    f("Detail Scale"),
                    f("Detail"),
                    f("Detail Roughness")
                );
                match node.mode("wave_profile") {
                    "SAW" => format!("gray(fract({t}/6.2831853))"),
                    "TRI" => format!("gray(abs(fract({t}/6.2831853)*2.-1.))"),
                    _ => format!("gray(0.5-0.5*cos({t}))"),
                }
            }
            "Magic" => color_or_value(format!(
                "(0.5+0.5*sin({p}+{}*cos({p}.yzx)))",
                f("Distortion")
            )),
            "Brick" => {
                let offset = self.parameter(node.setting("offset"));
                let tile = format!(
                    "brick({p}.xy,vec2f({},{}),{},{},{offset}.x)",
                    f("Brick Width"),
                    f("Row Height"),
                    f("Mortar Size"),
                    f("Mortar Smooth")
                );
                if key == "Fac" {
                    format!("gray({tile}.y)")
                } else {
                    format!(
                        "mix(mix({},{},saturate({tile}.x+{})),{},{tile}.y)",
                        a.get("Color1"),
                        a.get("Color2"),
                        f("Bias"),
                        a.get("Mortar")
                    )
                }
            }
            "Sky" => format!("vec4f(sky(unit({xyz}),0.),1.)"),
            _ => return Err(unsupported(node)),
        })
    }
}
