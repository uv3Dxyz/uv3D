use super::*;

fn binary(op: &str, a: f32, b: f32, c: f32) -> f32 {
    match op {
        "ADD" => a + b,
        "SUBTRACT" => a - b,
        "MULTIPLY" => a * b,
        "DIVIDE" => div(a, b),
        "MULTIPLY_ADD" => a * b + c,
        "POWER" => a.powf(b),
        "LOGARITHM" => a.log(b),
        "SQRT" => a.sqrt(),
        "INVERSE_SQRT" => div(1., a.sqrt()),
        "ABSOLUTE" => a.abs(),
        "EXPONENT" => a.exp(),
        "MINIMUM" => a.min(b),
        "MAXIMUM" => a.max(b),
        "LESS_THAN" => f32::from(a < b),
        "GREATER_THAN" => f32::from(a > b),
        "SIGN" => {
            if a == 0. {
                0.
            } else {
                a.signum()
            }
        }
        "COMPARE" => f32::from((a - b).abs() <= c.max(1e-6)),
        "SMOOTH_MIN" | "SMOOTH_MAX" => {
            let d = (c - (a - b).abs()).max(0.);
            let s = div(d * d * d, 6. * c * c);
            if op == "SMOOTH_MIN" {
                a.min(b) - s
            } else {
                a.max(b) + s
            }
        }
        "ROUND" => a.round(),
        "FLOOR" => a.floor(),
        "CEIL" => a.ceil(),
        "TRUNC" => a.trunc(),
        "FRACT" | "FRACTION" => a - a.floor(),
        "MODULO" => a % b,
        "FLOORED_MODULO" => a - b * div(a, b).floor(),
        "WRAP" => {
            if b == c {
                c
            } else {
                a - (b - c) * div(a - c, b - c).floor()
            }
        }
        "SNAP" => div(a, b).floor() * b,
        "PINGPONG" => b - (a.rem_euclid(2. * b) - b).abs(),
        "SINE" => a.sin(),
        "COSINE" => a.cos(),
        "TANGENT" => a.tan(),
        "ARCSINE" => a.clamp(-1., 1.).asin(),
        "ARCCOSINE" => a.clamp(-1., 1.).acos(),
        "ARCTANGENT" => a.atan(),
        "ARCTAN2" => a.atan2(b),
        "SINH" => a.sinh(),
        "COSH" => a.cosh(),
        "TANH" => a.tanh(),
        "RADIANS" => a.to_radians(),
        "DEGREES" => a.to_degrees(),
        _ => 0.,
    }
}
fn integer(op: &str, a: i32, b: i32, c: i32) -> i32 {
    match op {
        "AND" => a & b,
        "OR" => a | b,
        "XOR" => a ^ b,
        "NOT" => !a,
        "SHIFT" => {
            if c >= 0 {
                a.wrapping_shl(c as u32)
            } else {
                a.wrapping_shr(c.unsigned_abs())
            }
        }
        "ROTATE" => a.rotate_left(c as u32),
        "ADD" => a.wrapping_add(b),
        "SUBTRACT" => a.wrapping_sub(b),
        "MULTIPLY" => a.wrapping_mul(b),
        "MULTIPLY_ADD" => a.wrapping_mul(b).wrapping_add(c),
        "DIVIDE" => a.checked_div(b).unwrap_or_default(),
        "NEGATE" => a.wrapping_neg(),
        "POWER" => a.wrapping_pow(b.max(0) as u32),
        "DIVIDE_ROUND" => div(a as f32, b as f32).round() as i32,
        "DIVIDE_FLOOR" => div(a as f32, b as f32).floor() as i32,
        "DIVIDE_CEIL" => div(a as f32, b as f32).ceil() as i32,
        "GCD" | "LCM" => {
            let (mut x, mut y) = (a.unsigned_abs(), b.unsigned_abs());
            while y != 0 {
                (x, y) = (y, x % y);
            }
            if op == "GCD" {
                x as i32
            } else {
                (a.unsigned_abs() / x.max(1)).wrapping_mul(b.unsigned_abs()) as i32
            }
        }
        _ => binary(op, a as f32, b as f32, c as f32) as i32,
    }
}
pub(super) fn hash(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846ca68b);
    v ^ (v >> 16)
}
pub(super) fn random(v: u32) -> f32 {
    (hash(v) >> 8) as f32 / 16777216.
}
impl Args<'_> {
    pub(super) fn math(&self) -> ResultNode {
        let op = self.mode("operation");
        match self.id {
            "FunctionNodeBitMath" | "FunctionNodeIntegerMath" => {
                self.scalar(|p| integer(op, p.f(0) as i32, p.f(1) as i32, p.f(2) as i32) as f32)
            }
            "FunctionNodeBooleanMath" => self.scalar(|p| {
                let (a, b) = (p.b(0), p.b(1));
                f32::from(match op {
                    "OR" => a || b,
                    "NOT" => !a,
                    "NAND" => !(a && b),
                    "NOR" => !(a || b),
                    "XNOR" => a == b,
                    "XOR" => a != b,
                    "IMPLY" => !a || b,
                    "NIMPLY" => a && !b,
                    _ => a && b,
                })
            }),
            "ShaderNodeClamp" => self.scalar(|p| {
                let (a, b) = (p.f(1), p.f(2));
                if self.mode("clamp_type") == "RANGE" {
                    p.f(0).clamp(a.min(b), a.max(b))
                } else {
                    p.f(0).max(a).min(b)
                }
            }),
            "FunctionNodeCompare" => self.scalar(|p| {
                let mut ord = p.f(0).total_cmp(&p.f(1));
                if matches!(self.mode("data_type"), "STRING" | "OBJECT" | "FONT") {
                    ord = self.text(0).cmp(self.text(1))
                }
                if matches!(self.mode("data_type"), "VECTOR" | "RGBA") {
                    let (a, b) = (p.v(0), p.v(1));
                    ord = match self.mode("mode") {
                        "LENGTH" => a.length().total_cmp(&b.length()),
                        "AVERAGE" => a.element_sum().total_cmp(&b.element_sum()),
                        "DOT_PRODUCT" => a.dot(b).total_cmp(&0.),
                        "DIRECTION" => a
                            .normalize_or_zero()
                            .dot(b.normalize_or_zero())
                            .total_cmp(&1.),
                        _ => a
                            .to_array()
                            .partial_cmp(&b.to_array())
                            .unwrap_or(std::cmp::Ordering::Equal),
                    };
                }
                f32::from(match op {
                    "LESS_THAN" => ord.is_lt(),
                    "LESS_EQUAL" => ord.is_le(),
                    "GREATER_THAN" => ord.is_gt(),
                    "GREATER_EQUAL" => ord.is_ge(),
                    "EQUAL" => ord.is_eq(),
                    _ => ord.is_ne(),
                })
            }),
            "ShaderNodeFloatCurve" => {
                self.scalar(|p| p.f(1) + (self.curve(0, p.f(1)) - p.f(1)) * p.f(0))
            }
            "FunctionNodeFloatToInt" => self.scalar(|p| match self.mode("rounding_mode") {
                "FLOOR" => p.f(0).floor(),
                "CEILING" => p.f(0).ceil(),
                "TRUNCATE" => p.f(0).trunc(),
                _ => p.f(0).round(),
            }),
            "FunctionNodeHashValue" => self.scalar(|p| {
                let seed = hash(p.f(1).to_bits());
                let h = match &self.inputs[0] {
                    Text(t) => t.bytes().fold(seed, |h, b| hash(h ^ u32::from(b))),
                    Matrix(m) => m
                        .to_cols_array()
                        .into_iter()
                        .fold(seed, |h, v| hash(h ^ v.to_bits())),
                    _ => p
                        .c(0)
                        .to_array()
                        .into_iter()
                        .fold(seed, |h, v| hash(h ^ v.to_bits())),
                };
                h as i32 as f32
            }),
            "ShaderNodeMapRange" | "ShaderNodeMapRange:VECTOR" => self.map(|p| {
                let steps = if self.id.ends_with("VECTOR") { 11 } else { 5 };
                let v = Vec3::from(std::array::from_fn(|i| {
                    let mut t = div(p.v(0)[i] - p.v(1)[i], p.v(2)[i] - p.v(1)[i]);
                    let mode = self.mode("interpolation_type");
                    if self.flag("clamp") || mode.starts_with("SMOOTH") {
                        t = t.clamp(0., 1.);
                    }
                    t = match mode {
                        "STEPPED" => {
                            let n = p.v(steps)[i];
                            div((t * (n + 1.)).floor(), n)
                        }
                        "SMOOTHSTEP" => t * t * (3. - 2. * t),
                        "SMOOTHERSTEP" => t * t * t * (t * (t * 6. - 15.) + 10.),
                        _ => t,
                    };
                    if self.flag("clamp") {
                        t = t.clamp(0., 1.)
                    }
                    p.v(3)[i] + (p.v(4)[i] - p.v(3)[i]) * t
                }));
                v.extend(1.)
            }),
            "ShaderNodeMath" => self.scalar(|p| {
                let v = binary(op, p.f(0), p.f(1), p.f(2));
                if self.flag("use_clamp") {
                    v.clamp(0., 1.)
                } else {
                    v
                }
            }),
            "ShaderNodeMix:FLOAT" | "ShaderNodeMix:VECTOR" => self.map(|p| {
                let mut t = if self.mode("factor_mode") == "NON_UNIFORM" {
                    p.v(3)
                } else {
                    Vec3::splat(p.f(0))
                };
                if self.flag("clamp_factor") {
                    t = t.clamp(Vec3::ZERO, Vec3::ONE)
                }
                let v = p.v(1) + t * (p.v(2) - p.v(1));
                (if self.flag("clamp_result") {
                    v.clamp(Vec3::ZERO, Vec3::ONE)
                } else {
                    v
                })
                .extend(1.)
            }),
            "FunctionNodeRandomValue" => self.map(|p| {
                let seed = hash(p.f(2).to_bits()) ^ p.f(3).to_bits();
                let r = random(seed);
                let a = p.f(0);
                let b = p.f(1);
                match self.mode("data_type") {
                    "BOOLEAN" => gray(f32::from(r < a)),
                    "INT" => gray((a.min(b) + r * ((a - b).abs() + 1.)).floor()),
                    "FLOAT_VECTOR" => (p.v(0)
                        + Vec3::new(r, random(seed ^ 1), random(seed ^ 2)) * (p.v(1) - p.v(0)))
                    .extend(1.),
                    _ => gray(a + r * (b - a)),
                }
            }),
            "CompositorNodeRelativeToPixel" => self.map(|p| {
                let d = dims(self.inputs[1].size().unwrap_or(self.size));
                let k = match self.mode("reference_dimension") {
                    "Y" => d.y,
                    "Greater" => d.max_element(),
                    "Smaller" => d.min_element(),
                    "Diagonal" => d.length(),
                    _ => d.x,
                };
                if self.out == 1 || self.mode("data_type") == "VECTOR" {
                    (p.xy(2)
                        * if self.mode("reference_dimension") == "PER_DIMENSION" {
                            d
                        } else {
                            Vec2::splat(k)
                        })
                    .extend(0.)
                    .extend(1.)
                } else {
                    gray(p.f(0) * k)
                }
            }),
            "ShaderNodeCombineXYZ" => self.map(|p| Vec4::new(p.f(0), p.f(1), p.f(2), 1.)),
            "FunctionNodeGetVectorComponent" => self.scalar(|p| p.v(0)[(p.f(1) as usize).min(2)]),
            "ShaderNodeSeparateXYZ" => self.scalar(|p| p.v(0)[self.out]),
            "ShaderNodeVectorCurve" => self.map(|p| {
                let v = p.v(1);
                v.lerp(
                    Vec3::from(std::array::from_fn(|i| self.curve(i, v[i]))),
                    p.f(0),
                )
                .extend(1.)
            }),
            "ShaderNodeRadialTiling" => self.map(|p| {
                let v = p.xy(0);
                let w = TAU / p.f(1).max(1.);
                let i = ((v.to_angle() + 0.5 * w).rem_euclid(TAU) / w).floor();
                let mut q = Vec2::from_angle(-i * w).rotate(v);
                q.x += (q.length() - q.x) * p.f(2);
                if self.flag("normalize") {
                    q /= w;
                }
                match self.out {
                    1 => gray(i),
                    2 => gray(w),
                    3 => gray(i * w),
                    _ => q.extend(0.).extend(1.),
                }
            }),
            "ShaderNodeVectorMath" => self.map(|p| {
                let (a, b, c) = (p.v(0), p.v(1), p.v(2));
                let n = b.normalize_or_zero();
                let v = match op {
                    "CROSS_PRODUCT" => a.cross(b),
                    "PROJECT" => n * a.dot(n),
                    "REFLECT" => a - 2. * n * a.dot(n),
                    "REFRACT" => {
                        let k = p.f(3);
                        let d = a.dot(n);
                        let t = 1. - k * k * (1. - d * d);
                        if t < 0. {
                            Vec3::ZERO
                        } else {
                            k * a - (k * d + t.sqrt()) * n
                        }
                    }
                    "FACEFORWARD" => {
                        if b.dot(c) < 0. {
                            a
                        } else {
                            -a
                        }
                    }
                    "DOT_PRODUCT" => return gray(a.dot(b)),
                    "DISTANCE" => return gray(a.distance(b)),
                    "LENGTH" => return gray(a.length()),
                    "SCALE" => a * p.f(3),
                    "NORMALIZE" => a.normalize_or_zero(),
                    _ => Vec3::from(std::array::from_fn(|i| binary(op, a[i], b[i], c[i]))),
                };
                v.extend(1.)
            }),
            "ShaderNodeVectorRotate" => self.map(|p| {
                let t = p.f(3);
                let q = match self.mode("rotation_type") {
                    "X_AXIS" => Quat::from_rotation_x(t),
                    "Y_AXIS" => Quat::from_rotation_y(t),
                    "Z_AXIS" => Quat::from_rotation_z(t),
                    "EULER_XYZ" => euler(p.v(4)),
                    _ => Quat::from_axis_angle(p.v(2).try_normalize().unwrap_or(Vec3::Z), t),
                };
                let q = if self.flag("invert") {
                    q.conjugate()
                } else {
                    q
                };
                (p.v(1) + q * (p.v(0) - p.v(1))).extend(1.)
            }),
            _ => unreachable!(),
        }
    }
}
