use super::*;

struct Wgsl<'a> {
    arg: &'a str,
    program: &'a mut Program,
}

pub(super) fn compile(source: &str, arg: &str, program: &mut Program) -> Expr {
    let expr = expression::parse(source, &mut Wgsl { arg, program })?;
    Ok(format!("vec4f(({expr}).xyz,1.)"))
}

impl expression::Emitter for Wgsl<'_> {
    type Term = String;
    fn number(&mut self, n: f32) -> String {
        self.program.parameter(&json!(n))
    }
    fn apply(&mut self, name: &str, args: &[String]) -> String {
        match (name, args) {
            ("Input", []) => self.arg.into(),
            ("P", []) => "vec4f(input.position,1.)".into(),
            ("N", []) => "vec4f(n,1.)".into(),
            ("I", []) => "vec4f(-v,1.)".into(),
            ("u" | "v", []) => {
                self.program.uv = true;
                if name == "u" {
                    "gray(uv.x)".into()
                } else {
                    "gray(uv.y)".into()
                }
            }
            ("time", []) => {
                self.program.animated = true;
                "gray(scene.tint.w)".into()
            }
            ("negate", [a]) => format!("(-{a})"),
            ("+" | "-" | "*" | "/", [a, b]) => format!("({a} {name} {b})"),
            (".x" | ".y" | ".z", [a]) => format!("gray(({a}){name})"),
            ("color" | "point" | "vector" | "normal", [a, b, c]) => {
                format!("vec4f(({a}).x,({b}).x,({c}).x,1.)")
            }
            ("color" | "point" | "vector" | "normal", [a]) => a.clone(),
            ("dot", [a, b]) => format!("gray(dot(({a}).xyz,({b}).xyz))"),
            ("length", [a]) => format!("gray(length(({a}).xyz))"),
            ("noise", [a]) => format!("vec4f(noise3(({a}).xyz),1.)"),
            _ => format!("{name}({})", args.join(",")),
        }
    }
}
