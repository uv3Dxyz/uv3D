//! A temporary spatial index for the bind step. Only the attachments
//! survive a bind, so changing the target never repeats a nearest search.
use super::*;

struct Branch {
    min: Vec3,
    max: Vec3,
    children: Option<Box<[Branch; 2]>>,
    range: std::ops::Range<usize>,
}

pub(super) struct Tree {
    root: Branch,
    order: Vec<usize>,
}

impl Tree {
    pub fn new(tris: &[Triangle]) -> Self {
        let mut order: Vec<_> = (0..tris.len()).collect();
        Self {
            root: Branch::build(tris, &mut order, 0),
            order,
        }
    }

    pub fn nearest(&self, tris: &[Triangle], p: Vec3) -> (usize, Hit) {
        let mut best = (self.order[0], tris[self.order[0]].closest(p));
        self.root.visit(&self.order, tris, p, &mut best);
        best
    }
}

impl Branch {
    fn build(tris: &[Triangle], order: &mut [usize], start: usize) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for &i in order.iter() {
            for p in tris[i].points {
                min = min.min(p);
                max = max.max(p);
            }
        }
        let children = if order.len() > 8 {
            let mid = order.len() / 2;
            let axis = (max - min).max_position();
            let center = |&i: &usize| {
                let [a, b, c] = tris[i].points;
                a[axis] + b[axis] + c[axis]
            };
            order.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
            let (left, right) = order.split_at_mut(mid);
            Some(Box::new([
                Self::build(tris, left, start),
                Self::build(tris, right, start + mid),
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

    fn distance_sq(&self, p: Vec3) -> f32 {
        p.distance_squared(p.clamp(self.min, self.max))
    }

    fn visit(&self, order: &[usize], tris: &[Triangle], p: Vec3, best: &mut (usize, Hit)) {
        if let Some(children) = &self.children {
            let distances = children.each_ref().map(|b| b.distance_sq(p));
            let first = usize::from(distances[1] < distances[0]);
            for i in [first, 1 - first] {
                if distances[i] <= best.1.distance_sq {
                    children[i].visit(order, tris, p, best);
                }
            }
        } else {
            for &i in &order[self.range.clone()] {
                let hit = tris[i].closest(p);
                if hit.distance_sq < best.1.distance_sq
                    || (hit.distance_sq == best.1.distance_sq && i < best.0)
                {
                    *best = (i, hit);
                }
            }
        }
    }
}
