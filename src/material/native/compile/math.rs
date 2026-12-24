use super::*;

pub(super) fn operation(node: &Shader, key: &str, a: &Inputs) -> Expr {
    let id = node.id.trim_start_matches("ShaderNode");
    let g = |k| a.get(k);
    let f = |k| a.f(k);
    let v = |k| a.v(k);
    let c = v("Color");
    let xyz = v("Vector");
    let fac = f("Fac");
    let op = node.mode("operation");
    let bad = || format!("Unknown {} operation · {op}", node.spec().name);
    let vec = |s: String| format!("vec4f({s},1.)");
    let scalar = |s: String| format!("gray({s})");
    let clamp = |s: String| {
        if node.enabled("use_clamp") || node.enabled("clamp_result") {
            format!("saturate({s})")
        } else {
            s
        }
    };
    Ok(match id {
        "Math" | "FunctionNodeIntegerMath" => {
            let (x, y, z) = (f("Value"), f("Value_001"), f("Value_002"));
            let t = match op {
                "ADD" => format!("{x}+{y}"),
                "SUBTRACT" => format!("{x}-{y}"),
                "MULTIPLY" => format!("{x}*{y}"),
                "DIVIDE" => format!("select(0.,{x}/{y},{y}!=0.)"),
                "DIVIDE_FLOOR" => format!("select(0.,floor({x}/{y}),{y}!=0.)"),
                "DIVIDE_CEIL" => format!("select(0.,ceil({x}/{y}),{y}!=0.)"),
                "DIVIDE_ROUND" => format!("select(0.,round({x}/{y}),{y}!=0.)"),
                "NEGATE" => format!("-{x}"),
                "GCD" => format!("integer_gcd({x},{y})"),
                "LCM" => format!("abs({x}*{y})/max(1.,integer_gcd({x},{y}))"),
                "MULTIPLY_ADD" => format!("{x}*{y}+{z}"),
                "POWER" => format!("pow(max({x},0.),{y})"),
                "LOGARITHM" => format!("log(max({x},1e-8))/log(max({y},1e-8))"),
                "SQRT" => format!("sqrt(max(0.,{x}))"),
                "INVERSE_SQRT" => format!("inverseSqrt(max(1e-8,{x}))"),
                "ABSOLUTE" => format!("abs({x})"),
                "EXPONENT" => format!("exp({x})"),
                "MINIMUM" => format!("min({x},{y})"),
                "MAXIMUM" => format!("max({x},{y})"),
                "LESS_THAN" => format!("select(0.,1.,{x}<{y})"),
                "GREATER_THAN" => format!("select(0.,1.,{x}>{y})"),
                "SIGN" => format!("sign({x})"),
                "COMPARE" => format!("select(0.,1.,abs({x}-{y})<=max({z},1e-6))"),
                "SMOOTH_MIN" | "SMOOTH_MAX" => {
                    let h = format!("max({z}-abs({x}-{y}),0.)/max({z},1e-8)");
                    if op == "SMOOTH_MIN" {
                        format!("min({x},{y})-pow({h},3.)*{z}/6.")
                    } else {
                        format!("max({x},{y})+pow({h},3.)*{z}/6.")
                    }
                }
                "ROUND" => format!("floor({x}+0.5)"),
                "FLOOR" => format!("floor({x})"),
                "CEIL" => format!("ceil({x})"),
                "TRUNC" => format!("trunc({x})"),
                "FRACT" => format!("fract({x})"),
                "MODULO" => format!("select(0.,{x}%{y},{y}!=0.)"),
                "FLOORED_MODULO" => format!("select(0.,fract({x}/{y})*{y},{y}!=0.)"),
                "WRAP" => format!("{z}+fract(({x}-{z})/max({y}-{z},1e-8))*({y}-{z})"),
                "SNAP" => format!("select(0.,floor({x}/{y})*{y},{y}!=0.)"),
                "PINGPONG" => format!("{y}*(1.-abs(2.*fract({x}/max(2.*{y},1e-8))-1.))"),
                "SINE" => format!("sin({x})"),
                "COSINE" => format!("cos({x})"),
                "TANGENT" => format!("tan({x})"),
                "ARCSINE" => format!("asin(clamp({x},-1.,1.))"),
                "ARCCOSINE" => format!("acos(clamp({x},-1.,1.))"),
                "ARCTANGENT" => format!("atan({x})"),
                "ARCTAN2" => format!("atan2({x},{y})"),
                "SINH" => format!("sinh({x})"),
                "COSH" => format!("cosh({x})"),
                "TANH" => format!("tanh({x})"),
                "RADIANS" => format!("radians({x})"),
                "DEGREES" => format!("degrees({x})"),
                _ => return Err(bad()),
            };
            scalar(clamp(if id == "Math" {
                t
            } else {
                format!("trunc({t})")
            }))
        }
        "FunctionNodeBooleanMath" => {
            let (x, y) = (
                format!("({}!=0.)", f("Boolean")),
                format!("({}!=0.)", f("Boolean_001")),
            );
            let test = match op {
                "AND" => format!("{x}&&{y}"),
                "OR" => format!("{x}||{y}"),
                "NOT" => format!("!{x}"),
                "NAND" => format!("!({x}&&{y})"),
                "NOR" => format!("!({x}||{y})"),
                "XNOR" => format!("{x}=={y}"),
                "XOR" => format!("{x}!={y}"),
                "IMPLY" => format!("!{x}||{y}"),
                "NIMPLY" => format!("{x}&&!{y}"),
                _ => return Err(bad()),
            };
            scalar(format!("select(0.,1.,{test})"))
        }
        "VectorMath" => {
            let (x, y, z) = (xyz, v("Vector_001"), v("Vector_002"));
            vec(match op {
                "ADD" => format!("{x}+{y}"),
                "SUBTRACT" => format!("{x}-{y}"),
                "MULTIPLY" => format!("{x}*{y}"),
                "DIVIDE" => format!("select(vec3f(0.),{x}/{y},{y}!=vec3f(0.))"),
                "MULTIPLY_ADD" => format!("{x}*{y}+{z}"),
                "CROSS_PRODUCT" => format!("cross({x},{y})"),
                "PROJECT" => format!("unit({y})*dot({x},unit({y}))"),
                "REFLECT" => format!("reflect({x},unit({y}))"),
                "REFRACT" => format!("refract({x},unit({y}),{})", f("Scale")),
                "FACEFORWARD" => format!("faceForward({x},{y},{z})"),
                "DOT_PRODUCT" => format!("vec3f(dot({x},{y}))"),
                "DISTANCE" => format!("vec3f(distance({x},{y}))"),
                "LENGTH" => format!("vec3f(length({x}))"),
                "SCALE" => format!("{x}*{}", f("Scale")),
                "NORMALIZE" => format!("unit({x})"),
                "SIGN" => format!("sign({x})"),
                "POWER" => format!("pow(max({x},vec3f(0.)),{y})"),
                "ROUND" => format!("round({x})"),
                "ABSOLUTE" => format!("abs({x})"),
                "MINIMUM" => format!("min({x},{y})"),
                "MAXIMUM" => format!("max({x},{y})"),
                "FLOOR" => format!("floor({x})"),
                "CEIL" => format!("ceil({x})"),
                "FRACTION" => format!("fract({x})"),
                "MODULO" => format!("{x}%{y}"),
                "SNAP" => format!("floor({x}/{y})*{y}"),
                "WRAP" => format!("{z}+fract(({x}-{z})/max({y}-{z},vec3f(1e-8)))*({y}-{z})"),
                "SINE" => format!("sin({x})"),
                "COSINE" => format!("cos({x})"),
                "TANGENT" => format!("tan({x})"),
                _ => return Err(bad()),
            })
        }
        "Mapping" => {
            let (s, r, l) = (v("Scale"), v("Rotation"), v("Location"));
            vec(match node.mode("vector_type") {
                "TEXTURE" => format!(
                    "(transpose(euler({r}))*({xyz}-{l}))*sign({s})/max(abs({s}),vec3f(1e-8))"
                ),
                "NORMAL" => format!("unit(euler({r})*({xyz}*sign({s})/max(abs({s}),vec3f(1e-8))))"),
                "VECTOR" => format!("euler({r})*({xyz}*{s})"),
                _ => format!("euler({r})*({xyz}*{s})+{l}"),
            })
        }
        "VectorRotate" => {
            let center = v("Center");
            let mode = node.mode("rotation_type");
            let inv = node.enabled("invert");
            let rot = if mode == "EULER_XYZ" {
                let r = format!("euler({})", v("Rotation"));
                let mat = if inv { format!("transpose({r})") } else { r };
                format!("{mat}*({xyz}-{center})")
            } else {
                let axis = match mode {
                    "X_AXIS" => "vec3f(1.,0.,0.)".into(),
                    "Y_AXIS" => "vec3f(0.,1.,0.)".into(),
                    "Z_AXIS" => "vec3f(0.,0.,1.)".into(),
                    _ => format!("unit({})", v("Axis")),
                };
                format!(
                    "rotate_axis({xyz}-{center},{axis},{}{})",
                    if inv { "-" } else { "" },
                    f("Angle")
                )
            };
            vec(format!("{center}+{rot}"))
        }
        "MixRGB" | "Mix" => {
            let legacy = id == "MixRGB";
            let mut t = if legacy { fac } else { f("Factor_Float") };
            let suffix = key.strip_prefix("Result_").unwrap_or("Color");
            if suffix == "Vector" && node.mode("factor_mode") == "NON_UNIFORM" {
                t = g("Factor_Vector").into();
            }
            if legacy || node.enabled("clamp_factor") {
                t = format!("saturate({t})")
            }
            if suffix != "Color" {
                let (x, y) = (g(&format!("A_{suffix}")), g(&format!("B_{suffix}")));
                return Ok(clamp(format!("mix({x},{y},{t})")));
            }
            let (x, y) = if legacy {
                (g("Color1"), g("Color2"))
            } else {
                (g("A_Color"), g("B_Color"))
            };
            if node.enabled("use_alpha") {
                t = format!("({t}*{y}.a)")
            }
            let z = match node.mode("blend_type") {
                "MIX" => y.into(),
                "ADD" => format!("{x}+{y}"),
                "SUBTRACT" => format!("{x}-{y}"),
                "MULTIPLY" => format!("{x}*{y}"),
                "DIVIDE" => format!("{x}/max({y},vec4f(1e-8))"),
                "SCREEN" => format!("1.-(1.-{x})*(1.-{y})"),
                "DIFFERENCE" => format!("abs({x}-{y})"),
                "EXCLUSION" => format!("{x}+{y}-2.*{x}*{y}"),
                "DARKEN" => format!("min({x},{y})"),
                "LIGHTEN" => format!("max({x},{y})"),
                "OVERLAY" => format!("select(2.*{x}*{y},1.-2.*(1.-{x})*(1.-{y}),{x}>vec4f(0.5))"),
                "DODGE" => format!("saturate({x}/max(1.-{y},vec4f(1e-8)))"),
                "BURN" => format!("1.-saturate((1.-{x})/max({y},vec4f(1e-8)))"),
                "SOFT_LIGHT" => format!("(1.-2.*{y})*{x}*{x}+2.*{y}*{x}"),
                "LINEAR_LIGHT" => format!("{x}+2.*{y}-1."),
                "HUE" => vec(format!("rgb(vec3f(hsv({y}.rgb).x,hsv({x}.rgb).yz))")),
                "SATURATION" => vec(format!(
                    "rgb(vec3f(hsv({x}.rgb).x,hsv({y}.rgb).y,hsv({x}.rgb).z))"
                )),
                "VALUE" => vec(format!("rgb(vec3f(hsv({x}.rgb).xy,hsv({y}.rgb).z))")),
                "COLOR" => vec(format!("rgb(vec3f(hsv({y}.rgb).xy,hsv({x}.rgb).z))")),
                _ => return Err(unsupported(node)),
            };
            clamp(format!("vec4f(mix({x},{z},{t}).xyz,{x}.a)"))
        }
        "MapRange" => {
            let [x, lo, hi, start, end, steps] = if node.mode("data_type") == "FLOAT_VECTOR" {
                [
                    "Vector",
                    "From_Min_FLOAT3",
                    "From_Max_FLOAT3",
                    "To_Min_FLOAT3",
                    "To_Max_FLOAT3",
                    "Steps_FLOAT3",
                ]
            } else {
                ["Value", "From Min", "From Max", "To Min", "To Max", "Steps"]
            }
            .map(v);
            let mut t = format!("(({x}-{lo})*sign({hi}-{lo})/max(abs({hi}-{lo}),vec3f(1e-8)))");
            t = match node.mode("interpolation_type") {
                "STEPPED" => format!("floor({t}*({steps}+1.))/max({steps},vec3f(1.))"),
                "SMOOTHSTEP" => format!("smoothstep(vec3f(0.),vec3f(1.),{t})"),
                "SMOOTHERSTEP" => format!("smoother({t})"),
                _ => t,
            };
            if node.enabled("clamp") {
                t = format!("saturate({t})")
            }
            vec(format!("mix({start},{end},{t})"))
        }
        "Clamp" => scalar(format!(
            "clamp({},min({},{}),max({},{}))",
            f("Value"),
            f("Min"),
            f("Max"),
            f("Min"),
            f("Max")
        )),
        "Squeeze" => scalar(format!(
            "1./(1.+exp(-({}-{})*{}))",
            f("Value"),
            f("Center"),
            f("Width")
        )),
        "CombineXYZ" => vec(format!("vec3f({},{},{})", f("X"), f("Y"), f("Z"))),
        "CombineColor" => {
            let rgb = format!("vec3f({},{},{})", f("Red"), f("Green"), f("Blue"));
            vec(match node.mode("mode") {
                "HSV" => format!("rgb({rgb})"),
                "HSL" => format!("from_hsl({rgb})"),
                _ => rgb,
            })
        }
        "SeparateXYZ" | "SeparateColor" => {
            let x = if id == "SeparateXYZ" {
                xyz
            } else {
                match node.mode("mode") {
                    "HSV" => format!("hsv({c})"),
                    "HSL" => format!("hsl({c})"),
                    _ => c,
                }
            };
            let component = match key {
                "X" | "Red" => "x",
                "Y" | "Green" => "y",
                _ => "z",
            };
            scalar(format!("{x}.{component}"))
        }
        "HueSaturation" => vec(format!(
            "mix({c},adjust_hsv({c},{},{},{}),{fac})",
            f("Hue"),
            f("Saturation"),
            f("Value")
        )),
        "RGBToBW" => scalar(format!("luma({c})")),
        "Gamma" => vec(format!("pow(max({c},vec3f(0.)),vec3f({}))", f("Gamma"))),
        "Invert" => vec(format!("mix({c},1.-{c},{fac})")),
        "BrightContrast" => vec(format!(
            "max(vec3f(0.),({c}-0.5)*(1.+{})+0.5+{})",
            f("Contrast"),
            f("Bright")
        )),
        _ => return Err(unsupported(node)),
    })
}
