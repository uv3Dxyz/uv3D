use super::*;

impl Program {
    pub(super) fn surface(&mut self, node: &Shader, key: &str, a: &Inputs) -> Expr {
        let id = node.id.trim_start_matches("ShaderNode");
        let g = |k| a.get(k);
        let f = |k| a.f(k);
        let v = |k| a.v(k);
        let c = v("Color");
        let base = v("Base Color");
        let rough = f("Roughness");
        let normal = v("Normal");
        let ior = f("IOR");
        let shade = |color: &str, n: &str, r: &str, m: &str, eta: &str| {
            format!("node_bsdf(input,{color},{n},v,{r},{m},vec3f(fresnel(1.,{eta})),vis)")
        };
        let opaque = |expr: String| format!("vec4f({expr},1.)");
        Ok(match id {
            "BsdfPrincipled" | "EeveeSpecular" => {
                let specular = id == "EeveeSpecular";
                let metal = if specular { "0.".into() } else { f("Metallic") };
                let f0 = if specular {
                    v("Specular")
                } else {
                    format!(
                        "{}*fresnel(1.,max(1.,{ior}))*2.*{}",
                        v("Specular Tint"),
                        f("Specular IOR Level")
                    )
                };
                let mut color =
                    format!("node_bsdf(input,{base},{normal},v,{rough},{metal},{f0},vis)");
                if !specular {
                    color = format!(
                        "(mix({color},glass({base},{normal},v,{rough},{ior}),saturate({})*(1.-saturate({metal})))+{}*{}*pow(1.-saturate(dot(v,{normal})),max(0.1,3.-2.*{})))",
                        f("Transmission Weight"),
                        f("Sheen Weight"),
                        v("Sheen Tint"),
                        f("Sheen Roughness")
                    );
                }
                let (coat, r, n, tint, emission, alpha) = if specular {
                    (
                        f("Clear Coat"),
                        f("Clear Coat Roughness"),
                        v("Clear Coat Normal"),
                        "vec3f(1.)".to_string(),
                        v("Emissive Color"),
                        format!("1.-{}", f("Transparency")),
                    )
                } else {
                    (
                        f("Coat Weight"),
                        f("Coat Roughness"),
                        v("Coat Normal"),
                        v("Coat Tint"),
                        format!("{}*{}", v("Emission Color"), f("Emission Strength")),
                        f("Alpha"),
                    )
                };
                let coat_ior = if specular {
                    "1.5".into()
                } else {
                    f("Coat IOR")
                };
                format!(
                    "vec4f(coat_layer(input,{color},{tint},{n},v,{r},{coat_ior},{coat},vis)+{emission},saturate({alpha}))"
                )
            }
            "BsdfDiffuse" => opaque(shade(&c, &normal, &rough, "0.", "1.")),
            "BsdfMetallic" => opaque(shade(&base, &normal, &rough, "1.", "1.5")),
            "BsdfAnisotropic" => opaque(shade(&c, &normal, &rough, "1.", "1.5")),
            "BsdfGlass" | "BsdfRefraction" => {
                opaque(format!("glass({c},{normal},v,{rough},{ior})"))
            }
            "BsdfTranslucent" => opaque(shade(&c, &format!("-{normal}"), "1.", "0.", "1.")),
            "BsdfSheen" => opaque(format!(
                "{c}*pow(1.-saturate(dot(v,{normal})),max(0.1,3.-2.*{rough}))"
            )),
            "BsdfToon" => opaque(format!(
                "{c}*smoothstep(1.-{},1.-{}+max({},0.001),dot({normal},light))",
                f("Size"),
                f("Size"),
                f("Smooth")
            )),
            "BsdfTransparent" | "Holdout" => "vec4f(0.)".into(),
            "SubsurfaceScattering" => opaque(shade(&c, &normal, &rough, "0.", &ior)),
            "Emission" | "Background" => opaque(format!("{c}*{}", f("Strength"))),
            "MixShader" => format!(
                "mix_shaders({},{},saturate({}))",
                g("Shader"),
                g("Shader_001"),
                f("Fac")
            ),
            "Blackbody" => opaque(format!("blackbody({})", f("Temperature"))),
            "Wavelength" => opaque(format!("wavelength({})", f("Wavelength"))),
            "AddShader" => format!("({}+{})", g("Shader"), g("Shader_001")),
            "ShaderToRGB" => {
                if key == "Alpha" {
                    format!("gray({}.a)", g("Shader"))
                } else {
                    g("Shader").into()
                }
            }
            "Fresnel" => format!("gray(fresnel(dot({normal},v),{ior}))"),
            "LayerWeight" if key == "Fresnel" => format!(
                "gray(fresnel(dot({normal},v),1./max(1.-{},0.001)))",
                f("Blend")
            ),
            "LayerWeight" => format!(
                "gray(1.-pow(saturate(abs(dot({normal},v))),exp2(4.*{}-2.)))",
                f("Blend")
            ),
            "AmbientOcclusion" => {
                if key == "AO" {
                    "gray(vis)".into()
                } else {
                    opaque(format!("{c}*vis"))
                }
            }
            "LightInfo" => match key {
                "Color" => "vec4f(1.,0.952,0.887,1.)",
                "Position" => "vec4f(light*1e4,1.)",
                _ => "gray(scene.workbench.engine.y)",
            }
            .into(),
            "LightEvaluation" => match key {
                "Direction" => "vec4f(light,1.)".into(),
                "Distance" => "gray(1e4)".into(),
                "Mask" => format!("gray(shadow_factor({},{}))", v("Position"), normal),
                _ => format!("gray(saturate(dot({normal},light)))"),
            },
            "ShadowRaycast" => format!("gray(shadow_factor({},n))", v("Position")),
            "LightAccumulation" => opaque(format!(
                "{}*{}+{}*{}+{}*{}",
                v("Diffuse Light"),
                v("Diffuse Color"),
                v("Glossy Light"),
                v("Glossy Color"),
                v("Transmission Light"),
                v("Transmission Color")
            )),
            "LightFalloff" => format!("gray({})", f("Strength")),
            "LightPath" => match key {
                "Is Camera Ray" => "gray(1.)",
                "Ray Length" => "gray(distance(input.position,scene.eye.xyz))",
                _ => "gray(0.)",
            }
            .into(),
            _ => return Err(unsupported(node)),
        })
    }

    pub(super) fn coordinates(&mut self, node: &Shader, key: &str, a: &Inputs) -> Expr {
        let id = node.id.trim_start_matches("ShaderNode");
        let f = |k| a.f(k);
        let v = |k| a.v(k);
        let vector = |s: &str| format!("vec4f({s},1.)");
        let camera = "vec3f(dot(input.position-scene.eye.xyz,unit(transpose(scene.view_proj)[0].xyz)),dot(input.position-scene.eye.xyz,unit(transpose(scene.view_proj)[1].xyz)),input.projected.w)";
        Ok(match (id, key) {
            ("TexCoord", "UV") | ("UVMap", _) => {
                self.uv = true;
                vector("uv")
            }
            ("TexCoord", "Generated") => vector("generated"),
            ("TexCoord", "Object") => vector("input.local_pos"),
            ("TexCoord", "Camera") => vector(camera),
            ("TexCoord", "Window") => {
                vector("vec3f(input.projected.xy/input.projected.w*0.5+0.5,0.)")
            }
            ("TexCoord", "Reflection") => vector("reflect(-v,n)"),
            ("NewGeometry", "Position") => vector("input.position"),
            ("NewGeometry","Parametric")=>{self.wire=true;vector("input.bary")}
            ("NewGeometry","Pointiness")=>"gray(saturate(0.5+0.25*(dot(dpdx(n),unit(dpdx(input.position)))+dot(dpdy(n),unit(dpdy(input.position))))))".into(),
            ("NewGeometry", "Incoming") => vector("v"),
            ("NewGeometry", "Backfacing") => "gray(select(1.,0.,front==(input.object>0.)))".into(),
            ("NewGeometry", "True Normal") => {
                vector("unit(cross(dpdy(input.position),dpdx(input.position)))")
            }
            ("NewGeometry", "Random Per Island") | ("ObjectInfo", "Random") => {
                "gray(random)".into()
            }
            ("NewGeometry", "Normal") | ("TexCoord", "Normal") => vector("n"),
            ("ObjectInfo", "Location") => vector("parts[input.slot].model[3].xyz"),
            ("VectorTransform", _) => {
                let point = node.mode("vector_type") == "POINT";
                let normal = node.mode("vector_type") == "NORMAL";
                let mut value = v("Vector");
                value = match node.mode("convert_from") {
                    "OBJECT" if normal => {
                        format!("(parts[input.slot].normal*vec4f({value},0.)).xyz")
                    }
                    "OBJECT" => format!(
                        "(parts[input.slot].model*vec4f({value},{}.0)).xyz",
                        u8::from(point)
                    ),
                    "CAMERA" if point => format!("(camera_axes()*{value}+scene.eye.xyz)"),
                    "CAMERA" => format!("(camera_axes()*{value})"),
                    _ => value,
                };
                value = match node.mode("convert_to") {
                    "OBJECT" if normal => {
                        format!("(transpose(parts[input.slot].model)*vec4f({value},0.)).xyz")
                    }
                    "OBJECT" => format!(
                        "(transpose(parts[input.slot].normal)*vec4f({value},{}.0)).xyz",
                        u8::from(point)
                    ),
                    "CAMERA" if point => {
                        format!("transpose(camera_axes())*({value}-scene.eye.xyz)")
                    }
                    "CAMERA" => format!("transpose(camera_axes())*{value}"),
                    _ => value,
                };
                if normal {
                    value = format!("unit({value})");
                }
                vector(&value)
            }
            ("ObjectInfo", "Color") => vector("linear_rgb(input.color.rgb)"),
            ("ObjectInfo", "Alpha") => "gray(1.)".into(),
            ("ObjectInfo", "Object Index") => "gray(abs(input.object))".into(),
            ("ObjectInfo", "Material Index") => "gray(info.w)".into(),
            ("CameraData", "View Vector") => vector("v"),
            ("CameraData", "View Z Depth") => "gray(input.projected.w)".into(),
            ("CameraData", _) => "gray(distance(input.position,scene.eye.xyz))".into(),
            ("VertexColor", "Alpha") => "gray(input.preview.a)".into(),
            ("VertexColor", _) => "vec4f(linear_rgb(input.preview.rgb),input.preview.a)".into(),
            ("Tangent", _) | ("NewGeometry", "Tangent") => {
                self.uv = true;
                vector("tangent_basis(n,input.position,uv.xy)[0]")
            }
            ("NormalMap", _) => {
                let mut sample = format!("({}*2.-1.)", v("Color"));
                if node.mode("convention") == "DIRECTX" {
                    sample += "*vec3f(1.,-1.,1.)";
                }
                if node.mode("space") == "TANGENT" {
                    self.uv = true;
                    sample = format!("tangent_basis(n,input.position,uv.xy)*{sample}");
                } else if node.mode("space") == "OBJECT" {
                    sample = format!("unit((parts[input.slot].normal*vec4f({sample},0.)).xyz)");
                }
                vector(&format!("unit(mix(n,{sample},{}))", f("Strength")))
            }
            ("Bump", _) => vector(&format!(
                "bump({},input.position,{}{}*{},{})",
                v("Normal"),
                if node.enabled("invert") { "-" } else { "" },
                f("Height"),
                f("Distance"),
                f("Strength")
            )),
            ("Displacement", _) => vector(&format!(
                "{}*({}-{})*{}",
                v("Normal"),
                f("Height"),
                f("Midlevel"),
                f("Scale")
            )),
            ("VectorDisplacement", _) => vector(&format!(
                "({}-{})*{}",
                v("Vector"),
                f("Midlevel"),
                f("Scale")
            )),
            _ => return Err(unsupported(node)),
        })
    }
}
