//! Lower the bounded uv3D Script language to Cycles SVM nodes. Both CPU
//! and GPU evaluate the expression per shading point, without an OSL runtime.
use super::*;

struct Script<'a> {
    g: &'a mut ShaderGraph,
    arg: Endpoint,
    hit: Option<(Endpoint, Endpoint)>,
}

pub(super) fn compile(
    g: &mut ShaderGraph,
    text: &str,
    arg: Endpoint,
    hit: Option<(Endpoint, Endpoint)>,
) -> Result<Endpoint, String> {
    expression::parse(text, &mut Script { g, arg, hit })
}
impl expression::Emitter for Script<'_> {
    type Term = Endpoint;
    fn number(&mut self, n: f32) -> Endpoint {
        self.g.scalar(n)
    }
    fn apply(&mut self, name: &str, args: &[Endpoint]) -> Endpoint {
        let g = &mut self.g;
        match (name, args) {
            ("Input", []) => self.arg.clone(),
            ("P", []) => self
                .hit
                .as_ref()
                .map(|h| h.0.clone())
                .unwrap_or_else(|| g.field("geometry", "position")),
            ("N", []) => self
                .hit
                .as_ref()
                .map(|h| h.1.clone())
                .unwrap_or_else(|| g.field("geometry", "normal")),
            ("I", []) => {
                let incoming = g.field("geometry", "incoming");
                let neg = g.scalar(-1.);
                g.vec_math("multiply", &incoming, &neg)
            }
            ("u" | "v", []) => {
                let uv = if let Some((pos, _)) = &self.hit {
                    g.hit_attribute(pos.0, "uv", false)
                } else {
                    g.field("texture_coordinate", "UV")
                };
                g.component(&uv, if name == "u" { "x" } else { "y" })
            }
            ("time", []) => g.time(false),
            ("negate", [a]) => {
                let minus = g.scalar(-1.);
                g.vec_math("multiply", a, &minus)
            }
            (".x" | ".y" | ".z", [a]) => g.component(a, &name[1..]),
            ("color" | "point" | "vector" | "normal", [a]) => a.clone(),
            ("color" | "point" | "vector" | "normal", [_, _, _]) => {
                let rgb = [0, 1, 2].map(|i| g.component(&args[i], "x"));
                g.xyz(&rgb)
            }
            ("noise", [a]) => g.op(
                "noise_texture",
                &[("scale", "1"), ("detail", "0")],
                &[("vector", a)],
                "color",
            ),
            ("mix", [a, b, t]) => g.op(
                "mix_vector_non_uniform",
                &[("use_clamp", "0")],
                &[("a", a), ("b", b), ("fac", t)],
                "result",
            ),
            ("saturate", [a]) => {
                let min = g.scalar(0.);
                let max = g.scalar(1.);
                limit(g, a, &min, &max)
            }
            ("clamp", [a, b, c]) => limit(g, a, b, c),
            ("smoothstep", [a, b, x]) => {
                let top = g.vec_math("subtract", x, a);
                let width = g.vec_math("subtract", b, a);
                let t = g.vec_math("divide", &top, &width);
                let zero = g.scalar(0.);
                let one = g.scalar(1.);
                let t = limit(g, &t, &zero, &one);
                let square = g.vec_math("multiply", &t, &t);
                let double = g.vec_math("add", &t, &t);
                let three = g.scalar(3.);
                let factor = g.vec_math("subtract", &three, &double);
                g.vec_math("multiply", &square, &factor)
            }
            ("step" | "log" | "exp" | "sqrt", _) => {
                let channels = ["x", "y", "z"].map(|c| {
                    let a = g.component(&args[0], c);
                    match name {
                        "step" => {
                            let b = g.component(&args[1], c);
                            let lt = g.math("less_than", &b, &a);
                            g.invert(&lt)
                        }
                        "log" => {
                            let e = g.scalar(std::f32::consts::E);
                            g.math("logarithm", &a, &e)
                        }
                        "sqrt" => g.unary("sqrt", &a),
                        _ => g.unary("exponent", &a),
                    }
                });
                g.xyz(&channels)
            }
            _ => {
                let op = match name {
                    "+" => "add",
                    "-" => "subtract",
                    "*" => "multiply",
                    "/" => "divide",
                    "abs" => "absolute",
                    "min" => "minimum",
                    "max" => "maximum",
                    "pow" => "power",
                    "dot" => "dot_product",
                    "sin" => "sine",
                    "cos" => "cosine",
                    "tan" => "tangent",
                    "fract" => "fraction",
                    "normalize" | "length" | "floor" | "ceil" => name,
                    _ => unreachable!("validated by the shared Script parser"),
                };
                g.vec_math(op, &args[0], args.get(1).unwrap_or(&args[0]))
            }
        }
    }
}

fn limit(g: &mut ShaderGraph, x: &Endpoint, min: &Endpoint, max: &Endpoint) -> Endpoint {
    let t = g.vec_math("maximum", x, min);
    g.vec_math("minimum", &t, max)
}
