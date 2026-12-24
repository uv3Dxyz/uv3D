use super::*;

impl Program {
    fn attribute(&mut self, name: &str) -> Expr {
        match name {
            "" | "color" | "Color" | "Col" | "paint" => {
                Ok("vec4f(linear_rgb(input.preview.rgb),input.preview.a)".into())
            }
            "position" => Ok("vec4f(input.position,1.)".into()),
            "normal" => Ok("vec4f(n,1.)".into()),
            "uv" | "UVMap" => {
                self.uv = true;
                Ok("vec4f(uv,1.)".into())
            }
            "generated" => Ok("vec4f(generated,1.)".into()),
            "material_index" => Ok("gray(info.w)".into()),
            "index" => Ok("gray(f32(input.vertex_id))".into()),
            _ => {
                let index = if let Some(i) = self.attributes.iter().position(|k| k == name) {
                    i
                } else {
                    self.attributes.push(name.into());
                    self.attributes.len() - 1
                };
                Ok(format!("mesh_field(input,{index}u)"))
            }
        }
    }

    pub(super) fn extra(&mut self, node: &Shader, key: &str, a: &Inputs) -> Expr {
        let id = node.id.trim_start_matches("ShaderNode");
        let v = |k| a.v(k);
        let f = |k| a.f(k);
        let vector = |s: &str| format!("vec4f({s},1.)");
        let scalar = |s: &str| format!("gray({s})");
        let color = v("Color");
        let density = f("Density");
        let phase = match node.mode("phase") {
            "RAYLEIGH" => 1,
            "DRAINE" => 2,
            "MIE" => 3,
            "FOURNIER_FORAND" => 4,
            _ => 0,
        };
        let scatter = format!(
            "phase_function(dot(v,light),{},{phase}u,{},{},{},{})",
            f("Anisotropy"),
            f("Backscatter"),
            f("Alpha"),
            f("IOR"),
            f("Diameter")
        );
        Ok(match id {
            "Attribute" => {
                let name = node.mode("attribute_name");
                let field = match node.mode("attribute_type") {
                    "OBJECT" | "INSTANCER" => match name {
                        "location" | "position" => vector("parts[input.slot].model[3].xyz"),
                        "index" => scalar("abs(input.object)"),
                        "random" => scalar("random"),
                        _ => vector("linear_rgb(input.color.rgb)"),
                    },
                    "LIGHT" => {
                        if name == "direction" {
                            vector("light")
                        } else {
                            vector("vec3f(1.,0.952,0.887)*scene.workbench.engine.y")
                        }
                    }
                    "VIEW_LAYER" => {
                        if name == "exposure" {
                            scalar("scene.workbench.engine.x")
                        } else {
                            vector("scene.workbench.background.rgb")
                        }
                    }
                    _ => self.attribute(name)?,
                };
                match key {
                    "Fac" => scalar(&format!("luma({field}.rgb)")),
                    "Alpha" => scalar(&format!("{field}.a")),
                    _ => field,
                }
            }
            "Wireframe" => {
                self.wire = true;
                scalar(&format!(
                    "wire_mask(input,{},{})",
                    f("Size"),
                    node.enabled("use_pixel_size")
                ))
            }
            "Bevel" => {
                self.screen = true;
                let samples = self.parameter(node.setting("samples"));
                vector(&format!(
                    "bevel(input,{},{},u32(clamp({samples}.x,1.,32.)))",
                    v("Normal"),
                    f("Radius")
                ))
            }
            "Raycast" | "BsdfRayPortal" => {
                self.screen = true;
                self.rays = true;
                let extent = if id == "Raycast" {
                    f("Length")
                } else {
                    "1e6".into()
                };
                let hit = format!(
                    "trace_scene(input,{},{},{extent},{})",
                    v("Position"),
                    v("Direction"),
                    node.enabled("only_local")
                );
                match key {
                    "BSDF" => vector(&format!("{color}*portal({hit},{})", v("Direction"))),
                    "Is Hit" => scalar(&format!("select(0.,1.,{hit}.id!=0u)")),
                    "Self Hit" => {
                        scalar(&format!("select(0.,1.,{hit}.id==u32(abs(input.object)))"))
                    }
                    "Hit Distance" => scalar(&format!("{hit}.travel")),
                    "Hit Position" => vector(&format!("{hit}.point")),
                    "Hit Normal" => vector(&format!("{hit}.normal")),
                    "Value" => format!("select(vec4f(0.),{},{hit}.id!=0u)", a.get("Value")),
                    _ => return Err("Use the Value socket for a raycast field".into()),
                }
            }
            "BsdfHair" | "BsdfHairPrincipled" => {
                let simple = id == "BsdfHair";
                let (base, rough, radial, eta, coat, transmit) = if simple {
                    (
                        color,
                        f("RoughnessU"),
                        f("RoughnessV"),
                        "1.55".to_string(),
                        "0.".to_string(),
                        node.mode("component") == "Transmission",
                    )
                } else {
                    let pigment = match node.mode("parametrization") {
                        "MELANIN" => format!(
                            "({}*exp(-{}*mix(vec3f(0.42,0.7,1.3),vec3f(0.18,0.55,1.8),{} )*5.))",
                            v("Tint"),
                            f("Melanin"),
                            f("Melanin Redness")
                        ),
                        "ABSORPTION" => format!("exp(-{})", v("Absorption Coefficient")),
                        _ => color,
                    };
                    let r = format!("({}-0.5)", f("Random"));
                    (
                        format!("{pigment}*(1.+{r}*{})", f("Random Color")),
                        format!("{}*(1.+{r}*{})", f("Roughness"), f("Random Roughness")),
                        f("Radial Roughness"),
                        f("IOR"),
                        f("Coat"),
                        false,
                    )
                };
                vector(&format!(
                    "hair_surface(input,n,v,{base},{},{rough},{radial},{eta},{coat},{},{transmit},vis)",
                    v("Tangent"),
                    f("Offset")
                ))
            }
            "HairInfo" | "UVAlongStroke" => {
                self.uv = true;
                match key {
                    "UV" => vector(if node.enabled("use_tips") {
                        "vec3f(uv.x,uv.y*min(1.,10.*min(uv.x,1.-uv.x)),0.)"
                    } else {
                        "uv"
                    }),
                    "Is Strand" => scalar("select(0.,1.,input.settings.y==2.)"),
                    "Intercept" => scalar("uv.x"),
                    "Thickness" => scalar(
                        "select(min(span.x,min(span.y,span.z)),max(0.0002,span.w*0.012),input.settings.y==2.)",
                    ),
                    "Length" => {
                        scalar("select(max(span.x,max(span.y,span.z)),span.w,input.settings.y==2.)")
                    }
                    "Tangent Normal" => vector("unit(n-v*dot(v,n))"),
                    _ => scalar("random"),
                }
            }
            "ParticleInfo" | "PointInfo" => match key {
                "Position" | "Location" => vector("input.position"),
                "Radius" | "Size" => scalar(
                    "select(max(length(dpdx(input.position)),length(dpdy(input.position))),span.w,input.settings.y==3.)",
                ),
                "Random" => scalar(
                    "hash3(vec3f(select(f32(input.vertex_id),input.weight,input.settings.y==3.),abs(input.object),7.)).x",
                ),
                "Index" => scalar("select(f32(input.vertex_id),input.weight,input.settings.y==3.)"),
                "Age" => {
                    self.animated = true;
                    scalar("scene.tint.w")
                }
                "Lifetime" => scalar("3.4e38"),
                _ => vector("vec3f(0.)"),
            },
            "RadialTiling" => {
                let radial = format!(
                    "radial({}.xy,{},{},{})",
                    v("Vector"),
                    f("Sides"),
                    f("Roundness"),
                    node.enabled("normalize")
                );
                match key {
                    "Segment ID" => scalar(&format!("{radial}.z")),
                    "Segment Rotation" => scalar(&format!("({radial}.z*{radial}.w)")),
                    "Segment Width" => scalar(&format!("{radial}.w")),
                    _ => vector(&format!("vec3f({radial}.xy,0.)")),
                }
            }
            "TexGabor" => {
                let planar = node.mode("gabor_type") == "2D";
                let angle = f("Orientation 2D");
                let axis = if planar {
                    format!("vec3f(cos({angle}),sin({angle}),0.)")
                } else {
                    v("Orientation 3D")
                };
                let channel = match key {
                    "Phase" => "y",
                    "Intensity" => "z",
                    _ => "x",
                };
                scalar(&format!(
                    "gabor({}*{},{},{},{axis},{planar}).{channel}",
                    v("Vector"),
                    f("Scale"),
                    f("Frequency"),
                    f("Anisotropy")
                ))
            }
            "VolumeInfo" => {
                let field = self.attribute(&key.to_lowercase())?;
                if key == "Color" {
                    field
                } else {
                    scalar(&format!("{field}.x"))
                }
            }
            "VolumeAbsorption" => format!("absorption({color},{density},medium_depth)"),
            "VolumeScatter" => {
                format!("medium(vec3f(0.),{color}*{density},vec3f(0.),{scatter},medium_depth)")
            }
            "VolumeCoefficients" => format!(
                "medium({},{},{},{scatter},medium_depth)",
                v("Absorption Coefficients"),
                v("Scatter Coefficients"),
                v("Emission Coefficients")
            ),
            "VolumePrincipled" => {
                let mut d = density;
                let mut c = color;
                let mut temp = f("Temperature");
                for (port, expr, channel) in [
                    ("Density Attribute", &mut d, "x"),
                    ("Color Attribute", &mut c, "xyz"),
                    ("Temperature Attribute", &mut temp, "x"),
                ] {
                    if let Some(name) = node
                        .inputs
                        .get(port)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        *expr = format!("({}*{}.{channel})", expr, self.attribute(name)?);
                    }
                }
                let emission = format!(
                    "({}*{}+blackbody({temp})*{}*{})",
                    v("Emission Color"),
                    f("Emission Strength"),
                    f("Blackbody Intensity"),
                    v("Blackbody Tint")
                );
                format!(
                    "medium((1.-saturate({c}))*{d}+{}*{d},{c}*{d},{emission},{scatter},medium_depth)",
                    v("Absorption Color")
                )
            }
            _ => return Err(unsupported(node)),
        })
    }
}
