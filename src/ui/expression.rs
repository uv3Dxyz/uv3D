//! A bounded arithmetic grammar for numeric fields. Input never invokes a shell
//! or scripting engine, including text pasted from the system clipboard.

pub fn evaluate(text: &str) -> Option<f64> {
    if text.len() > 1024 {
        return None;
    }
    let input = text
        .trim()
        .replace(['−', '–'], "-")
        .replace(',', ".")
        .replace('π', "pi")
        .replace('×', "*")
        .replace('÷', "/")
        .to_ascii_lowercase();
    let mut parser = Parser(input.as_str());
    let result = parser.expr(0, 0)?;
    (parser.0.trim().is_empty() && result.is_finite()).then_some(result)
}

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn expr(&mut self, min: u8, depth: u8) -> Option<f64> {
        if depth > 48 {
            return None;
        }
        let mut left = if self.take("-") {
            -self.expr(3, depth + 1)?
        } else if self.take("+") {
            self.expr(3, depth + 1)?
        } else if self.take("(") {
            let v = self.expr(0, depth + 1)?;
            self.take(")").then_some(v)?
        } else if self.0.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let n = self
                .0
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(self.0.len());
            let (name, rest) = self.0.split_at(n);
            self.0 = rest;
            match name {
                "pi" => std::f64::consts::PI,
                "tau" => std::f64::consts::TAU,
                "e" => std::f64::consts::E,
                _ => {
                    let f: fn(f64) -> f64 = match name {
                        "sin" => f64::sin,
                        "cos" => f64::cos,
                        "tan" => f64::tan,
                        "sqrt" => f64::sqrt,
                        "abs" => f64::abs,
                        "round" => f64::round,
                        "floor" => f64::floor,
                        "ceil" => f64::ceil,
                        "radians" => f64::to_radians,
                        "degrees" => f64::to_degrees,
                        _ => return None,
                    };
                    if !self.take("(") {
                        return None;
                    }
                    let arg = self.expr(0, depth + 1)?;
                    self.take(")").then(|| f(arg))?
                }
            }
        } else {
            let bytes = self.0.as_bytes();
            let mut end = 0;
            while matches!(bytes.get(end), Some(b'0'..=b'9' | b'.')) {
                end += 1;
            }
            if bytes.get(end) == Some(&b'e') {
                end += 1;
                if matches!(bytes.get(end), Some(b'+' | b'-')) {
                    end += 1;
                }
                while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                    end += 1;
                }
            }
            let v = self.0[..end].parse::<f64>().ok()?;
            self.0 = &self.0[end..];
            v
        };
        loop {
            if !left.is_finite() {
                return None;
            }
            self.0 = self.0.trim_start();
            let (op, precedence) = match self.0.as_bytes() {
                [b'*', b'*', ..] => ("**", 4),
                [b'^', ..] => ("^", 4),
                [b'*', ..] => ("*", 2),
                [b'/', ..] => ("/", 2),
                [b'%', ..] => ("%", 2),
                [b'+', ..] => ("+", 1),
                [b'-', ..] => ("-", 1),
                _ => break,
            };
            if precedence < min {
                break;
            }
            self.0 = &self.0[op.len()..];
            // Powers associate right to left, above unary minus.
            let right = self.expr(if precedence == 4 { 4 } else { precedence + 1 }, depth + 1)?;
            left = match op {
                "+" => left + right,
                "-" => left - right,
                "*" => left * right,
                "/" => left / right,
                "%" => left % right,
                _ => left.powf(right),
            };
        }
        Some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic_precedence_and_functions() {
        for (text, expected) in [
            ("2 + 3 * 4", 14.),
            ("1 / (2 + 3)", 0.2),
            ("-2^2", -4.),
            ("2**3^2", 512.),
            ("2^-3", 0.125),
            ("sin(pi/2)+sqrt(9)", 4.),
            ("1,5e-2 * 100", 1.5),
            ("9%4", 1.),
            ("-(-3)", 3.),
            ("2 × π ÷ pi", 2.),
        ] {
            assert_eq!(evaluate(text), Some(expected), "{text}");
        }
    }
    #[test]
    fn invalid_arithmetic_never_commits() {
        for text in [
            "", "3+", "1/0", "nan", "sqrt(-1)", "(1+2", "2e400", "2 4", "1/0^0/0", "bad(1)",
            "1 + * 2",
        ] {
            assert_eq!(evaluate(text), None, "{text}");
        }
        assert!(evaluate(&"-".repeat(900)).is_none());
    }
}
