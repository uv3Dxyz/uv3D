use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Float(f32),
    Integer(i64),
    Bool(bool),
    Color([u8; 3]),
    Vector(Vec<f32>),
    Choice(String),
    Text(String),
}

impl Value {
    pub fn same_type(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Vector(a), Self::Vector(b)) => a.len() == b.len(),
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Descriptor {
    pub key: String,
    pub label: String,
    /// The variant of this value defines the parameter type.
    pub default: Value,
    pub limits: Option<[f64; 2]>,
    pub choices: Vec<String>,
    pub animatable: bool,
    pub linkable: bool,
}

impl Descriptor {
    pub fn new(key: impl Into<String>, label: impl Into<String>, default: Value) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            default,
            limits: None,
            choices: vec![],
            animatable: false,
            linkable: false,
        }
    }
    pub fn bounded(mut self, min: impl Into<f64>, max: impl Into<f64>) -> Self {
        self.limits = Some([min.into(), max.into()]);
        self
    }
    pub fn animatable(mut self) -> Self {
        self.animatable = true;
        self
    }
    pub fn linkable(mut self) -> Self {
        self.linkable = true;
        self
    }

    pub fn accepts(&self, value: &Value) -> bool {
        let in_range =
            |n: f64| n.is_finite() && self.limits.is_none_or(|[lo, hi]| n >= lo && n <= hi);
        self.default.same_type(value)
            && match value {
                Value::Float(x) => in_range((*x).into()),
                Value::Integer(x) => in_range(*x as f64),
                Value::Color(rgb) => rgb.iter().all(|n| in_range((*n).into())),
                Value::Vector(v) => !v.is_empty() && v.iter().all(|n| in_range((*n).into())),
                Value::Choice(key) => self.choices.contains(key),
                _ => true,
            }
    }

    /// Interpolation and links may overshoot a destination's legal interval.
    /// Explicit authored writes are validated strictly instead.
    pub fn constrained(&self, mut value: Value) -> Option<Value> {
        if let Some([lo, hi]) = self.limits {
            if !lo.is_finite() || !hi.is_finite() || lo > hi {
                return None;
            }
            match &mut value {
                Value::Float(x) if x.is_finite() => *x = x.clamp(lo as f32, hi as f32),
                Value::Integer(x) if lo.ceil() <= hi.floor() => {
                    *x = (*x).clamp(lo.ceil() as i64, hi.floor() as i64)
                }
                Value::Color(rgb) if lo.ceil() <= hi.floor() => {
                    for x in rgb {
                        *x = (*x).clamp(lo.ceil() as u8, hi.floor() as u8);
                    }
                }
                Value::Vector(v) => {
                    for x in v.iter_mut().filter(|x| x.is_finite()) {
                        *x = x.clamp(lo as f32, hi as f32);
                    }
                }
                _ => {}
            }
        }
        self.accepts(&value).then_some(value)
    }
}

impl Value {
    /// Numeric channels exposed to expressions. RGB uses the native 0–255 range.
    pub fn channels(&self) -> usize {
        match self {
            Self::Float(_) | Self::Integer(_) | Self::Bool(_) => 1,
            Self::Color(_) => 3,
            Self::Vector(v) => v.len(),
            Self::Choice(_) | Self::Text(_) => 0,
        }
    }

    pub fn component(&self, index: usize) -> Option<f64> {
        if index >= self.channels() {
            return None;
        }
        match self {
            Self::Float(x) => Some(f64::from(*x)),
            Self::Integer(x) => Some(*x as f64),
            Self::Bool(b) => Some(f64::from(*b)),
            Self::Color(c) => Some(f64::from(c[index])),
            Self::Vector(v) => Some(f64::from(v[index])),
            _ => None,
        }
    }
}
