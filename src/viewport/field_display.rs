use crate::graph::{Attribute, AttributeType, Value, Visualization};
use glam::Vec3;

impl Attribute {
    pub(super) fn display_sample(&self, value: &Value) -> (f32, [u8; 4]) {
        use Visualization::*;
        let s = &self.settings;
        let normalize = |x: f64| {
            if s.max > s.min {
                ((x - s.min) / (s.max - s.min)).clamp(0., 1.) as f32
            } else {
                f32::from(x > s.min)
            }
        };
        let c = |i| value.component(i) as f32;
        let v = Vec3::new(c(0), c(1), c(2));
        let color = match self.visualization() {
            Weight => return (normalize(value.component(0)), [0; 4]),
            Magnitude => {
                let length = (0..self.data_type.width())
                    .map(|i| value.component(i).powi(2))
                    .sum::<f64>()
                    .sqrt();
                return (normalize(length), [0; 4]);
            }
            Grayscale => Vec3::splat(normalize(value.component(0))),
            Signed => {
                let x = value.component(0);
                let bound = if x < 0. { s.min.abs() } else { s.max.abs() };
                let tint = if x < 0. {
                    Vec3::new(0.08, 0.28, 1.)
                } else {
                    Vec3::new(1., 0.17, 0.05)
                };
                Vec3::splat(0.88).lerp(tint, (x.abs() / bound.max(1e-12)).min(1.) as f32)
            }
            Direction => v.normalize_or_zero() * 0.5 + Vec3::splat(0.5),
            Color => {
                if self.data_type == AttributeType::Color {
                    Vec3::splat(0.18).lerp(v, c(3).clamp(0., 1.))
                } else {
                    v
                }
            }
            Categories => {
                // FNV-1a gives the same swatch after reloading or reordering a graph.
                let mut hash = 2166136261_u32;
                let mut add = |byte: u8| hash = (hash ^ u32::from(byte)).wrapping_mul(16777619);
                match value {
                    Value::Text(s) => s.bytes().for_each(add),
                    Value::Number(x) => x.to_le_bytes().into_iter().for_each(add),
                    Value::Channels(values) => {
                        for x in values {
                            for b in x.to_le_bytes() {
                                add(b)
                            }
                        }
                    }
                }
                let hue = (hash as f64 * 0.618033988749895).fract() as f32 * std::f32::consts::TAU;
                Vec3::new(hue.cos(), (hue + 2.094395).cos(), (hue - 2.094395).cos()) * 0.43
                    + Vec3::splat(0.56)
            }
            Off | Auto => return (-1., [0; 4]),
        };
        let [r, g, b] = color
            .to_array()
            .map(|x| (255. * x.clamp(0., 1.)).round() as u8);
        (0., [r, g, b, 255])
    }
}
