use super::*;

pub(super) fn normals(mesh: &Mesh, positions: &[Vec3]) -> Vec<Vec3> {
    let mut result = vec![Vec3::ZERO; positions.len()];
    for &ids in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = ids.map(|i| positions[i as usize]);
        let n = (b - a).cross(c - a);
        for id in ids {
            result[id as usize] += n;
        }
    }
    for n in &mut result {
        *n = n.normalize_or_zero();
    }
    result
}

#[derive(Clone, Copy, Default)]
pub(super) struct Contact {
    pub offset: Vec3,
    pub normal: Vec3,
    pub plane: f32,
    pub tangent: f32,
}

impl Contact {
    pub fn apply(self, v: Vec3) -> Vec3 {
        self.tangent * v + self.plane * self.normal.dot(v) * self.normal
    }
}

#[derive(Debug)]
pub(in crate::modeling::alignment) struct Index {
    surface: Surface<Vec<Vec3>>,
    normals: Vec<Vec3>,
    rim: Vec<bool>,
    open: ahash::AHashSet<(u32, u32)>,
}

pub(super) struct Target<'a> {
    index: &'a Index,
    distance_sq: f32,
    min_dot: f32,
    search_sq: f32,
    rim_band_sq: f32,
    weight: f32,
}

impl Index {
    pub fn positions(&self) -> &[Vec3] {
        &self.surface.positions
    }

    pub fn new(target: (&Mesh, Vec<Vec3>)) -> Self {
        let surface = Surface::new(target);
        // Mark open borders, including holes in the scan. Count the
        // triangulation edges so internal polygon diagonals cancel too.
        let mut open = ahash::AHashSet::default();
        for &(_, [a, b, c]) in &surface.triangles {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                let edge = (i.min(j), i.max(j));
                if !open.remove(&edge) {
                    open.insert(edge);
                }
            }
        }
        let mut rim = vec![false; surface.positions.len()];
        open.shrink_to_fit();
        for &(i, j) in &open {
            rim[i as usize] = true;
            rim[j as usize] = true;
        }
        let normals = surface
            .triangles
            .iter()
            .map(|&(_, ids)| {
                let [a, b, c] = ids.map(|i| surface.positions[i as usize]);
                (b - a).cross(c - a).normalize()
            })
            .collect();
        Self {
            surface,
            normals,
            rim,
            open,
        }
    }
}

impl<'a> Target<'a> {
    pub fn new(index: &'a Index, settings: SoftAlignment, extent: f32) -> Self {
        Self {
            index,
            distance_sq: if settings.distance == 0. {
                f32::INFINITY
            } else {
                settings.distance.powi(2)
            },
            min_dot: settings.normal_angle.to_radians().cos(),
            search_sq: (0.065 * extent).powi(2),
            rim_band_sq: (0.01 * extent).powi(2).max(f32::MIN_POSITIVE),
            weight: settings.surface,
        }
    }

    fn border(&self, [a, b, c]: [u32; 3], uv: Vec2) -> bool {
        let edge = |i: u32, j: u32| self.index.open.contains(&(i.min(j), i.max(j)));
        match [1. - uv.x - uv.y, uv.x, uv.y].map(|w| w > 1e-6) {
            [true, true, false] => edge(a, b),
            [false, true, true] => edge(b, c),
            [true, false, true] => edge(a, c),
            [true, false, false] => self.index.rim[a as usize],
            [false, true, false] => self.index.rim[b as usize],
            [false, false, true] => self.index.rim[c as usize],
            _ => false,
        }
    }

    fn find(&self, p: Vec3, normal: Vec3, project: bool) -> Contact {
        let Index {
            surface, normals, ..
        } = self.index;
        let points = &surface.positions;
        if project || normals.is_empty() {
            if let Ok((_, q)) = surface.nearest(p)
                && p.distance_squared(q) <= self.distance_sq
            {
                return Contact {
                    offset: q - p,
                    tangent: self.weight,
                    ..Default::default()
                };
            }
            return Contact::default();
        }
        let oriented = self.min_dot > -1. && normal != Vec3::ZERO;
        let found = surface.tree.nearest(p, |i| {
            let n = normals[i];
            let ids = surface.triangles[i].1;
            let hit = spatial::closest(ids.map(|j| points[j as usize]), p);
            let dot = if oriented { n.dot(normal) } else { 1. };
            if hit.distance_sq > self.distance_sq || dot + 1e-6 < self.min_dot {
                // Keep a finite bound even for a completely reversed scan.
                // A slightly farther compatible surface can still win.
                return Some((hit.distance_sq + self.search_sq, None));
            }
            let confidence = 0.25 + 0.75 * dot.max(0.).powi(2);
            Some((
                hit.distance_sq / confidence,
                Some((hit, self.weight * confidence)),
            ))
        });
        let Some((i, Some((hit, w)))) = found else {
            return Contact::default();
        };
        let n = normals[i];
        // Snap nearly coincident borders together, then smoothly drop
        // sideways attraction outside a narrow band. Otherwise holes
        // or cropped scan edges drag whole regions into the cut.
        let mut offset = -hit.offset;
        let mut tangent = 0.035;
        if self.border(surface.triangles[i].1, hit.bary) {
            let perpendicular = n.dot(offset) * n;
            let lateral = offset - perpendicular;
            let capture = (1. - lateral.length_squared() / self.rim_band_sq)
                .max(0.)
                .powi(2);
            offset = perpendicular + capture * lateral;
            tangent += 0.965 * capture;
        }
        Contact {
            offset,
            normal: n,
            // Most of the force acts across the surface. The small
            // isotropic part also constrains borders and planar slides.
            tangent: tangent * w,
            plane: (1. - tangent) * w,
        }
    }

    pub fn update(
        &self,
        state: &State,
        contacts: &mut [Contact],
        project: bool,
        spacing: f32,
        distances: &mut Vec<f32>,
    ) {
        let find = |start: usize, out: &mut [Contact]| {
            for (j, c) in out.iter_mut().enumerate() {
                let i = start + j;
                let p = state.rest[i] + state.delta[i];
                let normal = state.rotations[i] * state.normals[i];
                *c = self.find(p, normal, project);
                c.offset += state.delta[i];
            }
        };
        let workers = if contacts.len() < 4096 {
            1
        } else {
            std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(12)
                .min(contacts.len() / 1024)
        };
        if workers == 1 {
            find(0, contacts);
        } else {
            let size = contacts.len().div_ceil(workers);
            std::thread::scope(|scope| {
                for (i, chunk) in contacts.chunks_mut(size).enumerate() {
                    scope.spawn(move || find(i * size, chunk));
                }
            });
        }
        if project {
            return;
        }
        // Downweight isolated outliers without rejecting a coherent offset
        // of the whole scan. Use a robust scale in model units.
        distances.clear();
        distances.extend(
            contacts
                .iter()
                .zip(&state.delta)
                .filter(|(c, _)| c.tangent > 0.)
                .map(|(c, d)| c.offset.distance_squared(*d)),
        );
        if !distances.is_empty() {
            let mid = distances.len() / 2;
            let median_sq = *distances.select_nth_unstable_by(mid, f32::total_cmp).1;
            let scale = (16. * median_sq)
                .max((1.5 * spacing).powi(2))
                .max(f32::MIN_POSITIVE);
            for (c, d) in contacts.iter_mut().zip(&state.delta) {
                let weight = scale / (scale + c.offset.distance_squared(*d));
                c.plane *= weight;
                c.tangent *= weight;
            }
        }
    }
}
