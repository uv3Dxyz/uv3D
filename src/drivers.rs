//! Native numeric expressions for parameter drivers. A compiled driver holds
//! only a bounded expression tree and indices into its declared variable list.
mod expression;

use crate::parameters::{ParameterRef, Value};
use expression::Expression;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    pub source: ParameterRef,
    /// None maps matching output channels, or the first component for a scalar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<usize>,
}

impl Variable {
    pub fn new(name: impl Into<String>, source: ParameterRef) -> Self {
        Self {
            name: name.into(),
            source,
            component: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Driver {
    pub expression: String,
    #[serde(default)]
    pub variables: Vec<Variable>,
    #[serde(default)]
    pub muted: bool,
}

impl Driver {
    pub fn new(expression: impl Into<String>) -> Self {
        Self {
            expression: expression.into(),
            variables: Vec::new(),
            muted: false,
        }
    }

    pub fn with_variable(mut self, name: impl Into<String>, source: ParameterRef) -> Self {
        self.variables.push(Variable::new(name, source));
        self
    }

    pub fn compile(&self) -> Result<Program, String> {
        if self.variables.len() > 32 {
            return Err("Use at most 32 variables".into());
        }
        for (index, v) in self.variables.iter().enumerate() {
            let name = &v.name;
            if name.is_empty()
                || name.len() > 64
                || !name.bytes().enumerate().all(|(i, b)| {
                    b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit())
                })
            {
                return Err(format!("Variable {} needs a valid identifier", index + 1));
            }
            if expression::reserved(name) {
                return Err(format!("Reserved variable name '{name}'"));
            }
            if self.variables[..index]
                .iter()
                .any(|other| other.name == *name)
            {
                return Err(format!("Duplicate variable '{name}'"));
            }
        }
        let expression = Expression::parse(&self.expression, &self.variables)?;
        Ok(Program {
            expression,
            variables: self.variables.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub frame: i32,
    pub fps: u32,
}
impl Default for Clock {
    fn default() -> Self {
        Self { frame: 1, fps: 24 }
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    expression: Expression,
    variables: Vec<Variable>,
}

pub(super) struct Context<'a> {
    clock: Clock,
    channel: usize,
    base: f64,
    animated: f64,
    vars: &'a [f64],
}

impl Program {
    pub fn uses_clock(&self) -> bool {
        self.expression.uses_clock
    }
    /// Evaluate against an immutable set of upstream values. The host applies
    /// the destination descriptor's limits before publishing the result.
    pub fn evaluate<'a>(
        &self,
        clock: Clock,
        base: &Value,
        animated: &Value,
        lookup: impl Fn(&ParameterRef) -> Option<&'a Value>,
    ) -> Result<Value, String> {
        if clock.fps == 0 || !base.same_type(animated) || base.channels() == 0 {
            return Err("Invalid clock or driver destination".into());
        }
        let mut output = animated.clone();
        let mut vars = [0.; 32];
        for channel in 0..base.channels() {
            for (i, var) in self.variables.iter().enumerate() {
                let Some(v) = lookup(&var.source) else {
                    return Err(format!("Missing source for '{}'", var.name));
                };
                let index = var.component.unwrap_or(if v.channels() == base.channels() {
                    channel
                } else {
                    0
                });
                vars[i] = v
                    .component(index)
                    .ok_or_else(|| format!("Invalid component for '{}'", var.name))?;
            }
            let n = self.expression.run(&Context {
                clock,
                channel,
                base: base.component(channel).unwrap(),
                animated: animated.component(channel).unwrap(),
                vars: &vars,
            })?;
            match &mut output {
                Value::Float(x) => *x = to_float(n)?,
                Value::Integer(x) => *x = n.round() as i64,
                Value::Bool(b) => *b = n != 0.,
                Value::Color(rgb) => rgb[channel] = n.round() as u8,
                Value::Vector(v) => v[channel] = to_float(n)?,
                _ => unreachable!(),
            }
        }
        Ok(output)
    }
}

fn to_float(n: f64) -> Result<f32, String> {
    let x = n as f32;
    if x.is_finite() {
        Ok(x)
    } else {
        Err("Result exceeds float range".into())
    }
}
