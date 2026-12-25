use super::{Context, Variable};
use std::f64::consts::{E, PI, TAU};

const BUILTINS: &[&str] = &[
    "frame", "fps", "time", "channel", "base", "animated", "pi", "tau", "e", "true", "false",
];
const UNARY: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "abs", "sqrt", "exp", "log", "log10", "floor",
    "ceil", "round", "trunc", "fract", "sign", "radians", "degrees", "saturate",
];
const BINARY: &[&str] = &["atan2", "pow", "min", "max", "step"];
const TERNARY: &[&str] = &["clamp", "lerp", "mix", "smoothstep", "if"];

pub(super) fn reserved(name: &str) -> bool {
    [BUILTINS, UNARY, BINARY, TERNARY]
        .iter()
        .any(|set| set.contains(&name))
        || name == "else"
}

#[derive(Clone, Debug)]
pub(super) struct Expression {
    root: Term,
    pub uses_clock: bool,
}

#[derive(Clone, Debug)]
enum Term {
    Number(f64),
    Symbol(&'static str),
    Variable(usize),
    Call(&'static str, Vec<Term>),
}

impl Expression {
    pub fn parse(source: &str, variables: &[Variable]) -> Result<Self, String> {
        if source.len() > 1024 {
            return Err("Expression exceeds 1024 bytes".into());
        }
        let mut p = Parser {
            rest: source,
            variables,
            budget: 128,
            uses_clock: false,
        };
        let root = p.expr(0, 0)?;
        if !p.rest.trim().is_empty() {
            return Err(format!("Unexpected input '{}'", p.rest.trim()));
        }
        Ok(Self {
            root,
            uses_clock: p.uses_clock,
        })
    }
    pub fn run(&self, c: &Context<'_>) -> Result<f64, String> {
        self.root.run(c).map_err(String::from)
    }
}

impl Term {
    fn run(&self, c: &Context<'_>) -> Result<f64, &'static str> {
        let value = match self {
            Self::Number(n) => *n,
            Self::Variable(i) => c.vars[*i],
            Self::Symbol(name) => match *name {
                "pi" => PI,
                "tau" => TAU,
                "e" => E,
                "true" => 1.,
                "false" => 0.,
                "base" => c.base,
                "animated" => c.animated,
                "channel" => c.channel as f64,
                "frame" => c.clock.frame as f64,
                "fps" => c.clock.fps as f64,
                "time" => (c.clock.frame as f64 - 1.) / c.clock.fps as f64,
                _ => unreachable!(),
            },
            Self::Call(op, args) => {
                let a = args[0].run(c)?;
                if *op == "if" {
                    return args[if a != 0. { 1 } else { 2 }].run(c);
                }
                if *op == "&&" && a == 0. {
                    return Ok(0.);
                }
                if *op == "||" && a != 0. {
                    return Ok(1.);
                }
                let b = if args.len() > 1 { args[1].run(c)? } else { 0. };
                let d = if args.len() > 2 { args[2].run(c)? } else { 0. };
                match *op {
                    "neg" => -a,
                    "!" => f64::from(a == 0.),
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" | "%" if b == 0. => return Err("Division by zero"),
                    "/" => a / b,
                    "%" => a % b,
                    "^" | "**" | "pow" => a.powf(b),
                    "<" => f64::from(a < b),
                    ">" => f64::from(a > b),
                    "<=" => f64::from(a <= b),
                    ">=" => f64::from(a >= b),
                    "==" => f64::from(a == b),
                    "!=" => f64::from(a != b),
                    "&&" | "||" => f64::from(b != 0.),
                    "sin" => a.sin(),
                    "cos" => a.cos(),
                    "tan" => a.tan(),
                    "asin" => a.asin(),
                    "acos" => a.acos(),
                    "atan" => a.atan(),
                    "atan2" => a.atan2(b),
                    "abs" => a.abs(),
                    "sqrt" => a.sqrt(),
                    "exp" => a.exp(),
                    "log" => a.ln(),
                    "log10" => a.log10(),
                    "floor" => a.floor(),
                    "ceil" => a.ceil(),
                    "round" => a.round(),
                    "trunc" => a.trunc(),
                    "fract" => a - a.floor(),
                    "sign" => {
                        if a == 0. {
                            0.
                        } else {
                            a.signum()
                        }
                    }
                    "radians" => a.to_radians(),
                    "degrees" => a.to_degrees(),
                    "min" => a.min(b),
                    "max" => a.max(b),
                    "saturate" => a.clamp(0., 1.),
                    "clamp" if b > d => return Err("Clamp minimum exceeds maximum"),
                    "clamp" => a.clamp(b, d),
                    "lerp" | "mix" => a + (b - a) * d,
                    "step" => f64::from(b >= a),
                    "smoothstep" if a == b => return Err("Smoothstep requires distinct edges"),
                    "smoothstep" => {
                        let t = ((d - a) / (b - a)).clamp(0., 1.);
                        t * t * (3. - 2. * t)
                    }
                    _ => unreachable!(),
                }
            }
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Err("Math domain error or non-finite result")
        }
    }
}

struct Parser<'a> {
    rest: &'a str,
    variables: &'a [Variable],
    budget: u16,
    uses_clock: bool,
}

impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(tail) = self.rest.strip_prefix(token) {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    fn word(&mut self, word: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(tail) = self.rest.strip_prefix(word)
            && !tail.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    fn expr(&mut self, min: u8, depth: u8) -> Result<Term, String> {
        if depth > 32 || self.budget == 0 {
            return Err("Expression too complex".into());
        }
        self.budget -= 1;
        let mut left = if self.take("(") {
            let t = self.expr(0, depth + 1)?;
            if !self.take(")") {
                return Err("Expected ')'".into());
            }
            t
        } else if self.take("-") {
            Term::Call("neg", vec![self.expr(6, depth + 1)?])
        } else if self.take("!") {
            Term::Call("!", vec![self.expr(6, depth + 1)?])
        } else if self.take("+") {
            self.expr(6, depth + 1)?
        } else if self
            .rest
            .starts_with(|c: char| c.is_ascii_digit() || c == '.')
        {
            let end = self
                .rest
                .char_indices()
                .take_while(|&(i, c)| {
                    c.is_ascii_digit()
                        || matches!(c, '.' | 'e' | 'E')
                        || (matches!(c, '-' | '+') && self.rest[..i].ends_with(['e', 'E']))
                })
                .count();
            let n = self.rest[..end]
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or("Invalid number")?;
            self.rest = &self.rest[end..];
            Term::Number(n)
        } else {
            let end = self
                .rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(self.rest.len());
            if end == 0 {
                return Err("Expected a number, variable or function".into());
            }
            let name = &self.rest[..end];
            self.rest = &self.rest[end..];
            if self.take("(") {
                let (arity, op) = [UNARY, BINARY, TERNARY]
                    .into_iter()
                    .enumerate()
                    .find_map(|(i, fns)| fns.iter().find(|f| **f == name).map(|&f| (i + 1, f)))
                    .ok_or_else(|| format!("Unknown function '{name}'"))?;
                let mut args = vec![self.expr(0, depth + 1)?];
                while self.take(",") {
                    args.push(self.expr(0, depth + 1)?);
                }
                if !self.take(")") {
                    return Err(format!("Missing ')' after {name}"));
                }
                if args.len() != arity {
                    return Err(format!("{name} expects {arity} arguments"));
                }
                Term::Call(op, args)
            } else if let Some(&symbol) = BUILTINS.iter().find(|s| **s == name) {
                self.uses_clock |= matches!(symbol, "time" | "frame" | "fps");
                Term::Symbol(symbol)
            } else {
                let index = self
                    .variables
                    .iter()
                    .position(|v| v.name == name)
                    .ok_or_else(|| format!("Unknown variable '{name}'"))?;
                Term::Variable(index)
            }
        };
        const OPS: [(&str, u8); 15] = [
            ("||", 1),
            ("&&", 2),
            ("==", 3),
            ("!=", 3),
            ("<=", 3),
            (">=", 3),
            ("<", 3),
            (">", 3),
            ("+", 4),
            ("-", 4),
            ("**", 7),
            ("*", 5),
            ("/", 5),
            ("%", 5),
            ("^", 7),
        ];
        loop {
            self.rest = self.rest.trim_start();
            let Some(&(op, priority)) = OPS.iter().find(|(op, _)| self.rest.starts_with(op)) else {
                break;
            };
            if priority < min {
                break;
            }
            self.rest = &self.rest[op.len()..];
            let right = self.expr(if priority == 7 { 7 } else { priority + 1 }, depth + 1)?;
            left = Term::Call(op, vec![left, right]);
        }
        if min == 0 && self.word("if") {
            let cond = self.expr(1, depth + 1)?;
            if !self.word("else") {
                return Err("Expected 'else' after condition".into());
            }
            left = Term::Call("if", vec![cond, left, self.expr(0, depth + 1)?]);
        }
        Ok(left)
    }
}
