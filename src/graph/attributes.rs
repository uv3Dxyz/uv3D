//! Type and sampling rules shared by authoring, geometry transfer and files.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttributeType {
    #[default]
    Boolean,
    Float,
    Integer,
    Vector2,
    Vector3,
    Vector4,
    Color,
    Quaternion,
    Matrix,
    String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    // f64 represents every i32 exactly. Floating-point channels are stored as f32.
    Number(f64),
    Channels(Vec<f32>),
    Text(Arc<str>),
}

impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Self::Number(v.into())
    }
}

impl Value {
    pub fn component(&self, i: usize) -> f64 {
        match self {
            Self::Number(n) => *n,
            Self::Channels(v) => v.get(i).copied().unwrap_or(0.).into(),
            Self::Text(s) => s
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(0.),
        }
    }

    pub fn scalar(&self) -> f32 {
        self.component(0) as f32
    }

    pub fn finite(&self) -> bool {
        match self {
            Self::Number(n) => (*n as f32).is_finite(),
            Self::Channels(v) => v.iter().all(|n| n.is_finite()),
            Self::Text(_) => true,
        }
    }

    pub fn matches(&self, ty: AttributeType) -> bool {
        match self {
            Self::Number(_) => ty.scalar(),
            Self::Channels(v) => ty.width() > 1 && v.len() == ty.width(),
            Self::Text(_) => ty == AttributeType::String,
        }
    }

    pub fn convert(&self, ty: AttributeType) -> Self {
        if self.matches(ty) {
            return self.clone();
        }
        if ty == AttributeType::String {
            return Self::Text(
                match self {
                    Self::Number(n) => n.to_string(),
                    _ => serde_json::to_string(self).unwrap_or_default(),
                }
                .into(),
            );
        }
        if let Self::Text(s) = self
            && let Ok(v) = serde_json::from_str::<Self>(s)
            && !matches!(v, Self::Text(_))
            && v.finite()
        {
            return v.convert(ty);
        }
        if ty.scalar() {
            return Self::Number(self.component(0));
        }
        let Self::Channels(mut dst) = ty.initial() else {
            unreachable!()
        };
        match self {
            Self::Channels(src) => {
                for (d, s) in dst.iter_mut().zip(src) {
                    *d = *s;
                }
            }
            _ if ty == AttributeType::Matrix => {
                for i in [0, 5, 10, 15] {
                    dst[i] = self.scalar();
                }
            }
            _ if ty == AttributeType::Quaternion => {}
            _ => {
                let n = if ty == AttributeType::Color {
                    3
                } else {
                    dst.len()
                };
                dst[..n].fill(self.scalar());
            }
        }
        Self::Channels(dst)
    }
}

// One contiguous buffer per part. Legacy Boolean/Float masks keep their
// existing packed representation and don't allocate a second value buffer.
#[derive(Clone, Debug, Default)]
pub enum Payload {
    #[default]
    Scalar,
    Integers(Arc<[i32]>),
    Channels(usize, Arc<[f32]>),
    Text(Arc<[Arc<str>]>),
}

impl PartialEq for Payload {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Scalar, Self::Scalar) => true,
            (Self::Integers(a), Self::Integers(b)) => same_buffer(a, b),
            (Self::Text(a), Self::Text(b)) => same_buffer(a, b),
            (Self::Channels(n, a), Self::Channels(m, b)) => n == m && same_buffer(a, b),
            _ => false,
        }
    }
}

impl Payload {
    pub fn pack(ty: AttributeType, values: Vec<Value>) -> Self {
        match ty {
            AttributeType::Boolean | AttributeType::Float => Self::Scalar,
            AttributeType::Integer => {
                Self::Integers(values.iter().map(|v| v.component(0) as i32).collect())
            }
            AttributeType::String => Self::Text(
                values
                    .into_iter()
                    .map(|v| {
                        let Value::Text(s) = v else { unreachable!() };
                        s
                    })
                    .collect(),
            ),
            _ => Self::Channels(
                ty.width(),
                values
                    .into_iter()
                    .flat_map(|v| {
                        let Value::Channels(c) = v else {
                            unreachable!()
                        };
                        c
                    })
                    .collect(),
            ),
        }
    }

    pub fn remap(&self, indices: impl Iterator<Item = usize>) -> Self {
        match self {
            Self::Scalar => Self::Scalar,
            Self::Integers(v) => Self::Integers(indices.map(|i| v[i]).collect()),
            Self::Text(v) => Self::Text(indices.map(|i| v[i].clone()).collect()),
            Self::Channels(n, v) => Self::Channels(
                *n,
                indices
                    .flat_map(|i| v[i * n..(i + 1) * n].iter().copied())
                    .collect(),
            ),
        }
    }
}

impl SelectionPart {
    pub fn at(&self, slot: usize) -> Value {
        match &self.payload {
            Payload::Scalar => self.values.get(slot).copied().unwrap_or(1.).into(),
            Payload::Integers(v) => Value::Number(v[slot].into()),
            Payload::Channels(n, v) => Value::Channels(v[slot * n..(slot + 1) * n].to_vec()),
            Payload::Text(v) => Value::Text(v[slot].clone()),
        }
    }

    pub fn typed_entries(&self) -> impl Iterator<Item = (u32, Value)> + '_ {
        self.elements
            .iter()
            .enumerate()
            .map(|(i, &element)| (element, self.at(i)))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    #[default]
    Auto,
    Linear,
    Nearest,
    Majority,
    Threshold,
    Any,
    All,
    Normalized,
    Spherical,
}

impl Interpolation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Linear => "Linear",
            Self::Nearest => "Nearest",
            Self::Majority => "Majority",
            Self::Threshold => "Threshold",
            Self::Any => "Any",
            Self::All => "All",
            Self::Normalized => "Normalized",
            Self::Spherical => "Spherical",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visualization {
    #[default]
    Auto,
    Weight,
    Grayscale,
    Signed,
    Categories,
    Color,
    Direction,
    Magnitude,
    Off,
}

impl Visualization {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Weight => "Weight",
            Self::Grayscale => "Grayscale",
            Self::Signed => "Signed",
            Self::Categories => "Categories",
            Self::Color => "Color",
            Self::Direction => "Direction",
            Self::Magnitude => "Magnitude",
            Self::Off => "Off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttributeSettings {
    pub default_value: Value,
    pub min: f64,
    pub max: f64,
    pub clamp: bool,
    pub interpolation: Interpolation,
    pub visualization: Visualization,
}

impl AttributeSettings {
    pub fn limits(&self, ty: AttributeType) -> std::ops::RangeInclusive<f32> {
        if self.clamp && ty.ranged() {
            self.min as f32..=self.max as f32
        } else {
            -f32::MAX..=f32::MAX
        }
    }
}

impl Default for AttributeSettings {
    fn default() -> Self {
        Self {
            default_value: Value::Number(0.),
            min: 0.,
            max: 1.,
            clamp: true,
            interpolation: Interpolation::Auto,
            visualization: Visualization::Auto,
        }
    }
}

impl AttributeType {
    pub const ALL: [Self; 10] = [
        Self::Boolean,
        Self::Float,
        Self::Integer,
        Self::Vector2,
        Self::Vector3,
        Self::Vector4,
        Self::Color,
        Self::Quaternion,
        Self::Matrix,
        Self::String,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Boolean => "Boolean",
            Self::Float => "Float",
            Self::Integer => "Integer",
            Self::Vector2 => "Vector 2",
            Self::Vector3 => "Vector 3",
            Self::Vector4 => "Vector 4",
            Self::Color => "Color",
            Self::Quaternion => "Quaternion",
            Self::Matrix => "Matrix",
            Self::String => "String",
        }
    }
    pub fn width(self) -> usize {
        match self {
            Self::Boolean | Self::Float | Self::Integer => 1,
            Self::Vector2 => 2,
            Self::Vector3 => 3,
            Self::Vector4 | Self::Color | Self::Quaternion => 4,
            Self::Matrix => 16,
            Self::String => 0,
        }
    }
    pub fn scalar(self) -> bool {
        self.width() == 1
    }
    pub fn ranged(self) -> bool {
        !matches!(self, Self::Boolean | Self::String | Self::Quaternion)
    }
    pub fn initial(self) -> Value {
        match self {
            Self::String => Value::Text("".into()),
            Self::Boolean | Self::Float | Self::Integer => Value::Number(0.),
            Self::Matrix => Value::Channels(Mat4::IDENTITY.to_cols_array().to_vec()),
            Self::Color | Self::Quaternion => Value::Channels(vec![0., 0., 0., 1.]),
            _ => Value::Channels(vec![0.; self.width()]),
        }
    }
    pub fn settings(self) -> AttributeSettings {
        AttributeSettings {
            default_value: self.initial(),
            clamp: matches!(self, Self::Boolean | Self::Float | Self::Color),
            min: if matches!(
                self,
                Self::Vector2 | Self::Vector3 | Self::Vector4 | Self::Quaternion | Self::Matrix
            ) {
                -1.
            } else {
                0.
            },
            max: if self == Self::Integer { 100. } else { 1. },
            ..Default::default()
        }
    }
    pub fn interpolations(self) -> &'static [Interpolation] {
        use Interpolation::*;
        match self {
            Self::String => &[Auto, Nearest, Majority],
            Self::Integer => &[Auto, Nearest, Majority, Linear],
            Self::Boolean => &[Auto, Threshold, Nearest, Any, All, Majority],
            Self::Quaternion => &[Auto, Spherical, Nearest],
            Self::Vector2 | Self::Vector3 | Self::Vector4 => &[Auto, Linear, Nearest, Normalized],
            _ => &[Auto, Linear, Nearest],
        }
    }
    pub fn visualizations(self) -> &'static [Visualization] {
        use Visualization::*;
        match self {
            Self::String => &[Auto, Categories, Off],
            Self::Boolean => &[Auto, Weight, Grayscale, Off],
            Self::Float | Self::Integer => &[Auto, Weight, Grayscale, Signed, Categories, Off],
            Self::Matrix => &[Auto, Magnitude, Categories, Off],
            _ => &[Auto, Color, Direction, Magnitude, Categories, Off],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Mask,
    Weight,
    Scalar,
    Id,
    Crease,
    Stiffness,
    Uv,
    Normal,
    Velocity,
    Color,
    Rotation,
    Transform,
    Label,
}

impl Preset {
    pub const ALL: [Self; 13] = [
        Self::Mask,
        Self::Weight,
        Self::Scalar,
        Self::Id,
        Self::Crease,
        Self::Stiffness,
        Self::Uv,
        Self::Normal,
        Self::Velocity,
        Self::Color,
        Self::Rotation,
        Self::Transform,
        Self::Label,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Mask => "Selection mask",
            Self::Weight => "Weight",
            Self::Scalar => "Unbounded float",
            Self::Id => "ID",
            Self::Crease => "Crease",
            Self::Stiffness => "Stiffness",
            Self::Uv => "UV",
            Self::Normal => "Normal",
            Self::Velocity => "Velocity",
            Self::Color => "RGBA color",
            Self::Rotation => "Rotation",
            Self::Transform => "Transform matrix",
            Self::Label => "Text label",
        }
    }
    pub fn spec(self) -> (AttributeType, AttributeSettings) {
        use AttributeType as T;
        let ty = match self {
            Self::Mask => T::Boolean,
            Self::Id => T::Integer,
            Self::Uv => T::Vector2,
            Self::Normal | Self::Velocity => T::Vector3,
            Self::Color => T::Color,
            Self::Rotation => T::Quaternion,
            Self::Transform => T::Matrix,
            Self::Label => T::String,
            _ => T::Float,
        };
        let mut s = ty.settings();
        match self {
            Self::Scalar => {
                s.clamp = false;
                s.min = -1.;
                s.visualization = Visualization::Signed;
            }
            Self::Crease => {
                s.visualization = Visualization::Grayscale;
                s.interpolation = Interpolation::Nearest;
            }
            Self::Stiffness => {
                s.default_value = Value::Number(1.);
                s.visualization = Visualization::Grayscale;
            }
            Self::Normal => {
                s.interpolation = Interpolation::Normalized;
                s.default_value = Value::Channels(vec![0., 0., 1.]);
            }
            Self::Velocity => {
                s.visualization = Visualization::Magnitude;
                s.min = 0.;
            }
            Self::Uv => {
                s.visualization = Visualization::Color;
                s.min = 0.;
            }
            Self::Id => {
                s.interpolation = Interpolation::Nearest;
                s.min = 0.;
                s.clamp = true;
                s.max = i32::MAX as f64;
            }
            _ => {}
        }
        (ty, s)
    }
}

impl Attribute {
    pub fn legacy_weights(&self) -> bool {
        matches!(
            self.data_type,
            AttributeType::Boolean | AttributeType::Float
        ) && self.settings.clamp
            && self.settings.min == 0.
            && self.settings.max == 1.
            && self.settings.default_value == Value::Number(0.)
            && self.settings.interpolation == Interpolation::Auto
    }

    pub fn empty_like(&self, domain: Element) -> Self {
        Self {
            data_type: self.data_type,
            settings: self.settings.clone(),
            domain,
            ..Default::default()
        }
    }

    pub fn compatible(&self, other: &Self) -> bool {
        self.data_type == other.data_type || self.legacy_weights() && other.legacy_weights()
    }

    pub fn include_range(&mut self, other: &Self) {
        if other.data_type == AttributeType::Float {
            self.data_type = AttributeType::Float;
        }
        self.settings.min = self.settings.min.min(other.settings.min);
        self.settings.max = self.settings.max.max(other.settings.max);
        self.settings.clamp &= other.settings.clamp;
    }

    pub fn include_default(&mut self) {
        if self.data_type.ranged() && self.settings.clamp {
            for i in 0..self.data_type.width() {
                let v = self.settings.default_value.component(i);
                self.settings.min = self.settings.min.min(v);
                self.settings.max = self.settings.max.max(v);
            }
        }
    }

    // Joining different defaults requires explicit values on the original
    // island. Missing branches use the type's neutral value.
    pub fn rebase(&self, scene: &Scene, default: Value) -> Self {
        use crate::viewport::{MeshCache, ranges};
        let mut result = self.empty_like(self.domain);
        result.settings.default_value = default;
        result.include_default();
        let mesh = if self.domain == Element::Vertex {
            Arc::default()
        } else {
            MeshCache::default().update(scene, None)
        };
        for r in ranges(scene) {
            let entries = (0..r.len(self.domain) as u32).map(|i| (i, self.field(&r.part.key, i)));
            if let Some(part) = SelectionPart::from_field(r, &mesh, &result, entries) {
                result.parts.insert(r.part.key.clone(), part);
            }
        }
        result
    }

    pub fn field(&self, key: &MeshKey, i: u32) -> Value {
        if let Some(part) = self.parts.get(key)
            && let Ok(slot) = part.elements.binary_search(&i)
        {
            return part.at(slot);
        }
        self.settings.default_value.clone()
    }
    pub fn interpolation(&self) -> Interpolation {
        use AttributeType as T;
        use Interpolation::*;
        match (self.settings.interpolation, self.data_type) {
            (Auto, T::Boolean) => Threshold,
            (Auto, T::Integer | T::String) => Nearest,
            (Auto, T::Quaternion) => Spherical,
            (Auto, _) => Linear,
            (mode, _) => mode,
        }
    }
    pub fn visualization(&self) -> Visualization {
        use AttributeType as T;
        use Visualization::*;
        match (self.settings.visualization, self.data_type) {
            (Auto, T::String | T::Integer) => Categories,
            (Auto, T::Color) => Color,
            (Auto, T::Quaternion | T::Vector2 | T::Vector3 | T::Vector4) => Direction,
            (Auto, T::Matrix) => Magnitude,
            (Auto, _) => Weight,
            (mode, _) => mode,
        }
    }
    pub fn sanitize(&self, mut v: Value) -> Value {
        let ty = self.data_type;
        if !v.matches(ty) {
            v = v.convert(ty);
        }
        let s = &self.settings;
        let clamp = |v: f64| {
            if s.clamp && ty.ranged() {
                v.clamp(s.min, s.max)
            } else {
                v
            }
        };
        match &mut v {
            Value::Number(n) => {
                *n = match ty {
                    AttributeType::Boolean => f64::from(*n != 0.),
                    AttributeType::Integer => (clamp(*n).round() as i32) as f64,
                    _ => clamp(*n) as f32 as f64,
                };
            }
            Value::Channels(c) if ty == AttributeType::Quaternion => {
                let q = Quat::from_slice(c);
                *c = if q.is_normalized() {
                    q
                } else if q.length_squared().is_finite() && q.length_squared() > 1e-20 {
                    q.normalize()
                } else {
                    Quat::IDENTITY
                }
                .to_array()
                .to_vec();
            }
            Value::Channels(c) => {
                for v in c {
                    *v = clamp((*v).into()) as f32;
                }
            }
            _ => {}
        }
        if v.finite() { v } else { ty.initial() }
    }
    pub fn valid_settings(&self) -> bool {
        let t = self.data_type;
        let s = &self.settings;
        (s.min as f32).is_finite()
            && (s.max as f32).is_finite()
            && s.min <= s.max
            && (t != AttributeType::Integer
                || [s.min, s.max].iter().all(|&n| n == (n as i32) as f64))
            && s.default_value.matches(t)
            && s.default_value.finite()
            && t.interpolations().contains(&s.interpolation)
            && t.visualizations().contains(&s.visualization)
    }

    // Weighted source samples are also used by strokes and domain conversion.
    pub fn interpolate(&self, sources: &[(Value, f32)]) -> Value {
        use Interpolation::*;
        let fallback = || self.settings.default_value.clone();
        let Some((first, _)) = sources.first() else {
            return fallback();
        };
        if sources.len() == 1 {
            return first.clone();
        }
        let mode = self.interpolation();
        if matches!(mode, Nearest | Majority) {
            // Small neighborhoods are cheaper to scan. For high-valence
            // vertices and large polygons, total each label's weight once.
            // Keep the original iteration order below to break ties.
            #[derive(PartialEq, Eq, Hash)]
            enum Label<'a> {
                Number(u64),
                Text(&'a str),
            }
            fn label(v: &Value) -> Label<'_> {
                match v {
                    Value::Text(s) => Label::Text(s),
                    Value::Number(n) => Label::Number(if *n == 0. { 0 } else { n.to_bits() }),
                    Value::Channels(_) => unreachable!("Majority uses discrete labels"),
                }
            }
            let totals = (mode == Majority && sources.len() > 16).then(|| {
                let mut weights = ahash::HashMap::default();
                for (v, w) in sources {
                    *weights.entry(label(v)).or_insert(0f32) += w;
                }
                weights
            });
            let mut best = f32::NEG_INFINITY;
            let mut selected = first;
            for (v, w) in sources {
                let score = if mode == Nearest {
                    *w
                } else if let Some(weights) = &totals {
                    weights[&label(v)]
                } else {
                    sources
                        .iter()
                        .filter(|(other, _)| v == other)
                        .map(|p| p.1)
                        .sum()
                };
                if score > best {
                    best = score;
                    selected = v;
                }
            }
            return selected.clone();
        }
        if mode == Spherical {
            let mut q = Quat::IDENTITY;
            let mut total = 0.;
            for (v, w) in sources {
                if let Value::Channels(c) = v
                    && *w > 0.
                {
                    total += w;
                    let target = Quat::from_slice(c);
                    q = if total == *w {
                        target
                    } else {
                        q.slerp(target, w / total)
                    };
                }
            }
            return self.sanitize(Value::Channels(q.to_array().to_vec()));
        }
        let sum = sources.iter().map(|v| f64::from(v.1)).sum::<f64>();
        if sum.abs() < 1e-12 {
            return fallback();
        }
        let average = |i| {
            sources
                .iter()
                .map(|(v, w)| v.component(i) * f64::from(*w))
                .sum::<f64>()
                / sum
        };
        if self.data_type.scalar() {
            return self.sanitize(Value::Number(match mode {
                Any => f64::from(sources.iter().any(|(v, w)| *w > 0. && v.scalar() != 0.)),
                All => f64::from(sources.iter().all(|(v, w)| *w <= 0. || v.scalar() != 0.)),
                Threshold => f64::from(average(0) >= 0.5),
                _ => average(0),
            }));
        }
        let mut v = (0..self.data_type.width())
            .map(|i| average(i) as f32)
            .collect::<Vec<_>>();
        if mode == Normalized {
            let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            if len > 0. {
                for x in &mut v {
                    *x /= len;
                }
            }
        }
        self.sanitize(Value::Channels(v))
    }
}
