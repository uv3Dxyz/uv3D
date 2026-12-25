//! F-curves use frame/value coordinates. Manual handles are offsets from
//! their key, so moving or duplicating the key carries both handles with it.
use super::*;

pub(super) type Point = [f64; 2];

#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) enum Mode {
    Auto,
    #[default]
    Clamped,
    Vector,
    Aligned,
    Free,
}

impl Mode {
    pub(super) const ALL: [Self; 5] = [
        Self::Clamped,
        Self::Auto,
        Self::Vector,
        Self::Aligned,
        Self::Free,
    ];
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Clamped => "Auto Clamped",
            Self::Auto => "Automatic",
            Self::Vector => "Vector",
            Self::Aligned => "Aligned",
            Self::Free => "Free",
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Handles {
    pub mode: Mode,
    offsets: [Point; 2],
}

pub(super) fn automatic(handles: &[Handles; 3]) -> bool {
    *handles == [Handles::default(); 3]
}

impl Handles {
    pub(super) fn scale(&mut self, [sx, sy]: Point) {
        if sx < 0. {
            self.offsets.swap(0, 1);
        }
        let x_limit = f64::from(MAX - MIN);
        let y_limit = 2. * f64::from(f32::MAX);
        for [x, y] in &mut self.offsets {
            *x = (*x * sx).clamp(-x_limit, x_limit);
            *y = (*y * sy).clamp(-y_limit, y_limit);
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.offsets[0][0] <= 0.
            && self.offsets[1][0] >= 0.
            && self.offsets.iter().all(|[x, y]| {
                x.abs() <= f64::from(MAX - MIN) && y.abs() <= 2. * f64::from(f32::MAX)
            })
    }
}

pub(super) struct Segment {
    mode: Interpolation,
    pub points: [Point; 4],
}

fn cubic([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    let u = 1. - t;
    u * u * (u * a + 3. * t * b) + t * t * (3. * u * c + t * d)
}

impl Segment {
    pub(super) fn value(&self, frame: f64) -> f64 {
        let [a, _, _, b] = self.points;
        if frame <= a[0] {
            return a[1];
        }
        if frame >= b[0] {
            return b[1];
        }
        let t = (frame - a[0]) / (b[0] - a[0]);
        let t = match self.mode {
            Interpolation::Constant => return a[1],
            Interpolation::Linear => t,
            Interpolation::Smooth => t * t * (3. - 2. * t),
            Interpolation::Bezier => {
                // Both time controls stay in the segment. This makes x(t)
                // monotone even with vertical tangents or crossing handles.
                return cubic(self.points.map(|p| p[1]), self.parameter(frame));
            }
        };
        a[1] * (1. - t) + b[1] * t
    }

    fn parameter(&self, frame: f64) -> f64 {
        let times = self.points.map(|p| p[0]);
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..40 {
            let mid = (lo + hi) * 0.5;
            let x = cubic(times, mid);
            if x == frame {
                return mid;
            }
            if x < frame { lo = mid } else { hi = mid }
        }
        (lo + hi) * 0.5
    }

    // Split in time, retaining the control points of the unbaked side.
    fn split_handles(&self, frame: i32, left: bool) -> [Point; 2] {
        let t = self.parameter(f64::from(frame));
        let mix = |a: Point, b: Point| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let [a, b, c, d] = self.points;
        let (ab, bc, cd) = (mix(a, b), mix(b, c), mix(c, d));
        if left {
            [ab, mix(ab, bc)]
        } else {
            [mix(bc, cd), cd]
        }
    }
}

impl Keyframe {
    pub(super) fn point(&self, c: usize) -> Point {
        [self.frame as f64, self.value[c] as f64]
    }
}

impl Track {
    // Copy an exterior section of a scalar curve, including one boundary
    // key. Freeze only the adjacent handles that would acquire new neighbors.
    pub(super) fn bake_exterior(&self, frame: i32, left: bool, boundary: Value) -> Vec<Keyframe> {
        let i = self.keys.partition_point(|k| k.frame < frame);
        let exact = self.keys.get(i).is_some_and(|k| k.frame == frame);
        let split = i + usize::from(exact && left);
        let mut keys = if left {
            self.keys[..split].to_vec()
        } else {
            self.keys[i..].to_vec()
        };
        let neighbor = if left {
            keys.last_mut()
        } else {
            keys.first_mut()
        };
        let mut guard = Keyframe {
            frame,
            value: boundary,
            interpolation: Interpolation::Constant,
            handles: Default::default(),
        };
        if let Some(key) = neighbor {
            let j = if left { split - 1 } else { i };
            let outer_bezier = if left {
                j > 0 && self.keys[j - 1].interpolation == Interpolation::Bezier
            } else {
                key.interpolation == Interpolation::Bezier && j + 1 < self.keys.len()
            };
            let crosses = !exact && i > 0 && i < self.keys.len();
            let curved = crosses
                && matches!(
                    self.keys[i - 1].interpolation,
                    Interpolation::Bezier | Interpolation::Smooth
                );
            if outer_bezier || curved {
                key.handles[0] = Handles {
                    mode: Mode::Free,
                    offsets: [self.offset(j, 0, 0), self.offset(j, 0, 1)],
                };
            }
            if !exact {
                let (a, b) = if left {
                    (key, &mut guard)
                } else {
                    (&mut guard, key)
                };
                a.interpolation = if crosses {
                    self.keys[i - 1].interpolation
                } else {
                    Interpolation::Constant
                };
                if curved {
                    let [right, incoming] = self.segment(i - 1, 0).split_handles(frame, left);
                    a.interpolation = Interpolation::Bezier;
                    a.handles[0].mode = Mode::Free;
                    b.handles[0].mode = Mode::Free;
                    a.handles[0].offsets[1] =
                        [right[0] - a.frame as f64, right[1] - a.value[0] as f64];
                    b.handles[0].offsets[0] = [
                        incoming[0] - b.frame as f64,
                        incoming[1] - b.value[0] as f64,
                    ];
                }
            }
        }
        if !exact {
            if left {
                keys.push(guard)
            } else {
                keys.insert(0, guard)
            }
        }
        if left {
            keys.last_mut().unwrap().interpolation = Interpolation::Constant;
        }
        keys
    }

    pub(super) fn components(&self) -> usize {
        if self.rgb.unwrap_or(self.path == "base_color") {
            3
        } else {
            1
        }
    }

    fn slope(&self, i: usize, c: usize, clamped: bool) -> f64 {
        let a = self.keys[i.saturating_sub(1)].point(c);
        let b = self.keys[i].point(c);
        let d = self.keys[(i + 1).min(self.keys.len() - 1)].point(c);
        if a[0] == d[0] {
            return 0.;
        }
        let slope = (d[1] - a[1]) / (d[0] - a[0]);
        if !clamped {
            return slope;
        }
        if a[0] == b[0] || b[0] == d[0] {
            return 0.;
        }
        let left = (b[1] - a[1]) / (b[0] - a[0]);
        let right = (d[1] - b[1]) / (d[0] - b[0]);
        if left * right <= 0. {
            0.
        } else {
            slope.signum() * slope.abs().min(2. * left.abs().min(right.abs()))
        }
    }

    fn offset(&self, i: usize, c: usize, side: usize) -> Point {
        let key = &self.keys[i];
        let h = key.handles[c];
        let neighbor = if side == 0 {
            i.checked_sub(1)
        } else {
            Some(i + 1)
        }
        .and_then(|j| self.keys.get(j));
        let span = neighbor.map_or_else(
            || {
                let other = if side == 0 {
                    self.keys.get(i + 1)
                } else {
                    i.checked_sub(1).and_then(|j| self.keys.get(j))
                };
                other.map_or(if side == 0 { -30. } else { 30. }, |n| {
                    f64::from(key.frame - n.frame)
                })
            },
            |n| f64::from(n.frame - key.frame),
        );
        let dx = span / 3.;
        match h.mode {
            Mode::Vector => [
                dx,
                neighbor.map_or(0., |n| {
                    (f64::from(n.value[c]) - f64::from(key.value[c])) / 3.
                }),
            ],
            Mode::Auto | Mode::Clamped => [dx, dx * self.slope(i, c, h.mode == Mode::Clamped)],
            Mode::Free | Mode::Aligned => {
                let [x, y] = h.offsets[side];
                if x.abs() > span.abs() {
                    [span, y * span / x]
                } else {
                    [x, y]
                }
            }
        }
    }

    pub(super) fn segment(&self, i: usize, c: usize) -> Segment {
        let (a, b) = (self.keys[i].point(c), self.keys[i + 1].point(c));
        let mode = self.keys[i].interpolation;
        let (mut right, mut left) = (a, b);
        if mode == Interpolation::Bezier {
            let r = self.offset(i, c, 1);
            let l = self.offset(i + 1, c, 0);
            right = [a[0] + r[0], a[1] + r[1]];
            left = [b[0] + l[0], b[1] + l[1]];
        } else if mode == Interpolation::Smooth {
            right[0] += (b[0] - a[0]) / 3.;
            left[0] -= (b[0] - a[0]) / 3.;
        }
        Segment {
            mode,
            points: [a, right, left, b],
        }
    }

    pub(super) fn change_mode(&mut self, i: usize, c: usize, mode: Mode) {
        let mut offsets = std::array::from_fn(|side| self.offset(i, c, side));
        if mode == Mode::Aligned {
            let side = usize::from(i + 1 < self.keys.len());
            Self::align(&mut offsets, side);
        }
        self.keys[i].handles[c] = Handles {
            mode,
            offsets: if matches!(mode, Mode::Free | Mode::Aligned) {
                offsets
            } else {
                Default::default()
            },
        };
    }

    fn align(offsets: &mut [Point; 2], side: usize) {
        let [x, y] = offsets[side];
        let [ox, oy] = offsets[1 - side];
        let length = x.hypot(y);
        if length > 0. {
            let opposite = if ox == 0. && oy == 0. {
                length
            } else {
                ox.hypot(oy)
            };
            let mut dx = -x / length * opposite;
            let mut dy = -y / length * opposite;
            let limit = (dx.abs() / f64::from(MAX - MIN))
                .max(dy.abs() / (2. * f32::MAX as f64))
                .max(1.);
            dx /= limit;
            dy /= limit;
            offsets[1 - side] = [dx, dy];
        }
    }

    // Converting an existing smoothstep to editable Bézier keeps its
    // horizontal tangents, including the other components of a color.
    fn make_editable(&mut self, segment: usize) {
        if self.keys[segment].interpolation == Interpolation::Smooth {
            let span = f64::from(self.keys[segment + 1].frame - self.keys[segment].frame) / 3.;
            for c in 0..self.components() {
                for (i, side, dx) in [(segment, 1, span), (segment + 1, 0, -span)] {
                    self.change_mode(i, c, Mode::Free);
                    self.keys[i].handles[c].offsets[side] = [dx, 0.];
                }
            }
        }
        self.keys[segment].interpolation = Interpolation::Bezier;
    }

    pub(super) fn move_handle(
        &mut self,
        i: usize,
        c: usize,
        side: usize,
        point: Point,
        free: bool,
    ) {
        let seg = i + side - 1;
        self.make_editable(seg);
        let mode = self.keys[i].handles[c].mode;
        if free || matches!(mode, Mode::Vector | Mode::Free) {
            self.change_mode(i, c, Mode::Free);
        } else if mode != Mode::Aligned {
            self.change_mode(i, c, Mode::Aligned);
        }
        let [x, y] = self.keys[i].point(c);
        let dx = point[0].clamp(self.keys[seg].frame as f64, self.keys[seg + 1].frame as f64) - x;
        let dy = point[1].clamp(f32::MIN as f64, f32::MAX as f64) - y;
        let h = &mut self.keys[i].handles[c];
        h.offsets[side] = [dx, dy];
        if h.mode == Mode::Aligned {
            Self::align(&mut h.offsets, side);
        }
    }
}
