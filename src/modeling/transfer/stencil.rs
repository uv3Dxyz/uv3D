use crate::graph::{Attribute, Value};
use smallvec::{SmallVec, smallvec};
use std::ops::{Add, AddAssign, Div, Mul};

// Retain contributor identity until the final interpolation. In particular,
// never average categorical IDs or threshold each level of subdivision.
#[derive(Clone, Default)]
pub(super) struct Stencil(SmallVec<[(usize, f32); 4]>);

impl Stencil {
    pub fn source(i: usize) -> Self {
        Self(smallvec![(i, 1.)])
    }
    pub fn sample(self, field: &Attribute, values: &[Value]) -> Value {
        let sources = self
            .0
            .into_iter()
            .filter(|(_, w)| *w != 0.)
            .map(|(i, w)| (values[i].clone(), w))
            .collect::<SmallVec<[_; 4]>>();
        field.interpolate(&sources)
    }
}
impl AddAssign for Stencil {
    fn add_assign(&mut self, rhs: Self) {
        for (i, w) in rhs.0 {
            if let Some((_, sum)) = self.0.iter_mut().find(|(j, _)| i == *j) {
                *sum += w;
            } else {
                self.0.push((i, w));
            }
        }
    }
}
impl Add for Stencil {
    type Output = Self;
    fn add(mut self, rhs: Self) -> Self {
        self += rhs;
        self
    }
}
impl Mul<f32> for Stencil {
    type Output = Self;
    fn mul(mut self, w: f32) -> Self {
        for p in &mut self.0 {
            p.1 *= w;
        }
        self
    }
}
impl Div<f32> for Stencil {
    type Output = Self;
    fn div(mut self, w: f32) -> Self {
        for p in &mut self.0 {
            p.1 /= w;
        }
        self
    }
}
impl std::iter::Sum for Stencil {
    fn sum<I: Iterator<Item = Self>>(values: I) -> Self {
        values.fold(Self::default(), Self::add)
    }
}
