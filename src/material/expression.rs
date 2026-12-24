//! Parse the same bounded Script expression for every backend. Only validated
//! operations reach the emitter. Nothing in a project is executed as code.
pub(super) trait Emitter {
    type Term;
    fn number(&mut self, n: f32) -> Self::Term;
    fn apply(&mut self, name: &str, args: &[Self::Term]) -> Self::Term;
}

struct Parser<'a, E> {
    rest: &'a str,
    emitter: &'a mut E,
    budget: usize,
}
pub(super) fn parse<E: Emitter>(source: &str, emitter: &mut E) -> Result<E::Term, String> {
    let source = source.trim();
    let rhs = if let Some((_, body)) = source.split_once('{') {
        let statement = body.strip_suffix('}').ok_or("Missing } in Script")?;
        statement
            .split_once('=')
            .ok_or("Use a single output assignment in Script")?
            .1
    } else {
        source.strip_prefix("Result =").unwrap_or(source)
    };
    let mut parser = Parser {
        rest: rhs.trim().trim_end_matches(';'),
        emitter,
        budget: 256,
    };
    let expr = parser.expression(0, 0)?;
    if !parser.rest.trim().is_empty() {
        return Err("Script supports a single expression".into());
    }
    Ok(expr)
}
impl<E: Emitter> Parser<'_, E> {
    fn take(&mut self, token: &str) -> bool {
        if let Some(t) = self.rest.trim_start().strip_prefix(token) {
            self.rest = t;
            true
        } else {
            false
        }
    }
    fn expression(&mut self, min: u8, depth: usize) -> Result<E::Term, String> {
        if depth > 32 || self.budget == 0 {
            return Err("Script expression too complex".into());
        }
        self.budget -= 1;
        self.rest = self.rest.trim_start();
        let mut x = if self.take("(") {
            let t = self.expression(0, depth + 1)?;
            if !self.take(")") {
                return Err("Missing ) in Script".into());
            }
            t
        } else if self.take("-") {
            let arg = self.expression(3, depth + 1)?;
            self.emitter.apply("negate", &[arg])
        } else if self
            .rest
            .starts_with(|c: char| c.is_ascii_digit() || c == '.')
        {
            let len = self
                .rest
                .char_indices()
                .take_while(|&(i, c)| {
                    c.is_ascii_digit()
                        || matches!(c, '.' | 'e' | 'E')
                        || (matches!(c, '+' | '-') && self.rest[..i].ends_with(['e', 'E']))
                })
                .count();
            let value = self.rest[..len]
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or("Invalid Script number")?;
            self.rest = &self.rest[len..];
            self.emitter.number(value)
        } else {
            let end = self
                .rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(self.rest.len());
            let name = &self.rest[..end];
            self.rest = &self.rest[end..];
            if self.take("(") {
                let mut args = vec![self.expression(0, depth + 1)?];
                while self.take(",") {
                    args.push(self.expression(0, depth + 1)?);
                }
                if !self.take(")") {
                    return Err("Missing ) after function".into());
                }
                match (name, args.len()) {
                    ("color" | "point" | "vector" | "normal", 1 | 3)
                    | (
                        "sin" | "cos" | "tan" | "sqrt" | "abs" | "floor" | "ceil" | "fract" | "exp"
                        | "log" | "normalize" | "saturate" | "length" | "noise",
                        1,
                    )
                    | ("pow" | "min" | "max" | "step" | "dot", 2)
                    | ("mix" | "clamp" | "smoothstep", 3) => self.emitter.apply(name, &args),
                    _ => {
                        return Err(format!(
                            "Unknown Script function or argument count · {name}"
                        ));
                    }
                }
            } else {
                match name {
                    "Input" | "P" | "N" | "I" | "u" | "v" | "time" => self.emitter.apply(name, &[]),
                    "M_PI" | "pi" => self.emitter.number(std::f32::consts::PI),
                    _ => return Err(format!("Unknown Script variable · {name}")),
                }
            }
        };
        loop {
            if self.take(".") {
                let c = match self.rest.chars().next() {
                    Some('x' | 'r') => 'x',
                    Some('y' | 'g') => 'y',
                    Some('z' | 'b') => 'z',
                    _ => return Err("Expected x, y, z, r, g or b".into()),
                };
                self.rest = &self.rest[1..];
                self.budget = self.budget.checked_sub(1).ok_or("Too many swizzles")?;
                x = self.emitter.apply(
                    match c {
                        'x' => ".x",
                        'y' => ".y",
                        _ => ".z",
                    },
                    &[x],
                );
                continue;
            }
            let Some(op) = self.rest.trim_start().chars().next() else {
                break;
            };
            let priority = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                _ => break,
            };
            if priority < min {
                break;
            }
            self.rest = &self.rest.trim_start()[1..];
            let y = self.expression(priority + 1, depth + 1)?;
            x = self.emitter.apply(
                match op {
                    '+' => "+",
                    '-' => "-",
                    '*' => "*",
                    _ => "/",
                },
                &[x, y],
            );
        }
        Ok(x)
    }
}
