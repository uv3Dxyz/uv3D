//! Shared nearest-point and ray queries for mesh modifiers. Leaves refer to
//! caller-owned triangles or vertices, keeping attributes out of the index.
use glam::{Vec2, Vec3};

pub(super) struct Hit {
    pub bary: Vec2,
    pub offset: Vec3,
    pub distance_sq: f32,
}

pub(super) fn anchor([a, b, c]: [Vec3; 3], uv: Vec2) -> Vec3 {
    a + (b - a) * uv.x + (c - a) * uv.y
}

pub(super) fn ray_triangle([a, b, c]: [Vec3; 3], p: Vec3, axis: Vec3) -> Option<(f32, Vec2)> {
    let (u, v) = (b - a, c - a);
    let r = axis.cross(v);
    let det = u.dot(r);
    if det.abs() <= 1e-7 * u.length() * v.length() {
        return None;
    }
    let s = p - a;
    let q = s.cross(u);
    let uv = Vec2::new(s.dot(r), axis.dot(q)) / det;
    let distance = v.dot(q) / det;
    (distance >= 0. && uv.min_element() >= -1e-6 && uv.x + uv.y <= 1. + 1e-6)
        .then_some((distance, uv))
}

pub(super) fn closest(points: [Vec3; 3], p: Vec3) -> Hit {
    let [a, b, c] = points;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let normal = ab.cross(ac);
    let uv =
        Vec2::new(ap.cross(ac).dot(normal), ab.cross(ap).dot(normal)) / normal.length_squared();
    let bary = if uv.min_element() >= 0. && uv.x + uv.y <= 1. {
        uv
    } else {
        // Outside the triangle the closest feature is an edge or vertex.
        let mut best = f32::INFINITY;
        let mut nearest = Vec2::ZERO;
        for (v, w, x, y) in [
            (a, b, Vec2::ZERO, Vec2::X),
            (b, c, Vec2::X, Vec2::Y),
            (c, a, Vec2::Y, Vec2::ZERO),
        ] {
            let edge = w - v;
            let t = ((p - v).dot(edge) / edge.length_squared()).clamp(0., 1.);
            let distance = p.distance_squared(v + edge * t);
            if distance < best {
                best = distance;
                nearest = x.lerp(y, t);
            }
        }
        nearest
    };
    let offset = p - anchor(points, bary);
    Hit {
        bary,
        offset,
        distance_sq: offset.length_squared(),
    }
}

#[derive(Debug)]
struct Branch {
    min: Vec3,
    max: Vec3,
    children: Option<Box<[Branch; 2]>>,
    range: std::ops::Range<usize>,
}

#[derive(Debug)]
pub(crate) struct Tree {
    root: Branch,
    order: Vec<usize>,
}

impl Tree {
    pub fn new<const N: usize>(count: usize, item: impl Fn(usize) -> [Vec3; N]) -> Self {
        let mut order: Vec<_> = (0..count).collect();
        Self {
            root: Branch::build(&item, &mut order, 0),
            order,
        }
    }

    pub fn nearest<T>(
        &self,
        p: Vec3,
        test: impl Fn(usize) -> Option<(f32, T)>,
    ) -> Option<(usize, T)> {
        self.search(|b| p.distance_squared(p.clamp(b.min, b.max)), test)
    }

    pub fn ray<T>(
        &self,
        p: Vec3,
        dir: Vec3,
        test: impl Fn(usize) -> Option<(f32, T)>,
    ) -> Option<(usize, T)> {
        self.search(
            |b| {
                let (mut near, mut far) = (0.0_f32, f32::INFINITY);
                for axis in 0..3 {
                    if dir[axis] == 0. {
                        if p[axis] < b.min[axis] || p[axis] > b.max[axis] {
                            return f32::INFINITY;
                        }
                        continue;
                    }
                    let a = (b.min[axis] - p[axis]) / dir[axis];
                    let c = (b.max[axis] - p[axis]) / dir[axis];
                    near = near.max(a.min(c));
                    far = far.min(a.max(c));
                }
                if far < near { f32::INFINITY } else { near }
            },
            test,
        )
    }

    fn search<T>(
        &self,
        bound: impl Fn(&Branch) -> f32,
        test: impl Fn(usize) -> Option<(f32, T)>,
    ) -> Option<(usize, T)> {
        let mut best = None;
        self.root.visit(&self.order, &bound, &test, &mut best);
        best.map(|(_, i, v)| (i, v))
    }
}

impl Branch {
    fn build<const N: usize>(
        item: &impl Fn(usize) -> [Vec3; N],
        order: &mut [usize],
        start: usize,
    ) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for &i in order.iter() {
            for p in item(i) {
                min = min.min(p);
                max = max.max(p);
            }
        }
        let children = if order.len() > 8 {
            let mid = order.len() / 2;
            let axis = (max - min).max_position();
            let center = |&i: &usize| item(i).iter().map(|p| p[axis]).sum::<f32>();
            order.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
            let (left, right) = order.split_at_mut(mid);
            Some(Box::new([
                Self::build(item, left, start),
                Self::build(item, right, start + mid),
            ]))
        } else {
            None
        };
        Self {
            min,
            max,
            children,
            range: start..start + order.len(),
        }
    }

    fn visit<T>(
        &self,
        order: &[usize],
        bound: &impl Fn(&Branch) -> f32,
        test: &impl Fn(usize) -> Option<(f32, T)>,
        best: &mut Option<(f32, usize, T)>,
    ) {
        if let Some(children) = &self.children {
            let distances = children.each_ref().map(bound);
            let first = usize::from(distances[1] < distances[0]);
            for i in [first, 1 - first] {
                if distances[i].is_finite()
                    && best.as_ref().is_none_or(|(d, _, _)| distances[i] <= *d)
                {
                    children[i].visit(order, bound, test, best);
                }
            }
        } else {
            for &i in &order[self.range.clone()] {
                if let Some((distance, value)) = test(i)
                    && best
                        .as_ref()
                        .is_none_or(|(d, j, _)| distance < *d || (distance == *d && i < *j))
                {
                    *best = Some((distance, i, value));
                }
            }
        }
    }
}
