//! A character can contain a central surface, other bilateral pieces,
//! pairs of separate shells and accessories with no counterpart.
use super::*;

struct Piece {
    mesh: Mesh,
    ids: Vec<usize>,
    points: Vec<Vec3>,
    center: DVec3,
    size: f64,
}

fn split(mesh: Arc<Mesh>, points: &[Vec3]) -> Vec<Piece> {
    let mut groups = Groups((0..points.len()).collect());
    for &[a, b] in mesh.edges.as_chunks::<2>().0 {
        groups.join(a as usize, b as usize);
    }
    if (1..points.len()).all(|i| groups.root(i) == 0) {
        return vec![Piece {
            mesh: Arc::unwrap_or_clone(mesh),
            points: points.to_vec(),
            ids: (0..points.len()).collect(),
            center: mean(points),
            size: 0.,
        }];
    }
    let mut pieces = Vec::new();
    let mut slots = vec![usize::MAX; points.len()];
    let mut local = vec![0u32; points.len()];
    for (i, &p) in points.iter().enumerate() {
        let root = groups.root(i);
        if slots[root] == usize::MAX {
            slots[root] = pieces.len();
            pieces.push(Piece {
                mesh: Mesh::default(),
                ids: Vec::new(),
                points: Vec::new(),
                center: DVec3::ZERO,
                size: 0.,
            });
        }
        let k = slots[root];
        slots[i] = k;
        let part = &mut pieces[k];
        local[i] = part.ids.len() as u32;
        part.ids.push(i);
        part.points.push(p);
        part.mesh.vertices.push(mesh.vertices[i]);
    }
    for (i, &[a, b]) in mesh.edges.as_chunks::<2>().0.iter().enumerate() {
        let m = &mut pieces[slots[a as usize]].mesh;
        if mesh.loose.binary_search(&i).is_ok() {
            Arc::make_mut(&mut m.loose).push(m.edges.len() / 2);
        }
        Arc::make_mut(&mut m.edges).extend([local[a as usize], local[b as usize]]);
    }
    for (face, ring) in mesh.faces.iter().enumerate() {
        let m = &mut pieces[slots[ring[0] as usize]].mesh;
        let v: smallvec::SmallVec<[u32; 4]> = ring.iter().map(|&i| local[i as usize]).collect();
        Arc::make_mut(&mut m.faces).push(&v);
        Arc::make_mut(&mut m.indices).extend(
            mesh.indices[mesh.faces.indices(face)]
                .iter()
                .map(|&i| local[i as usize]),
        );
    }
    for part in &mut pieces {
        part.center = mean(&part.points);
        part.size = part
            .points
            .iter()
            .map(|p| part.center.distance(p.as_dvec3()))
            .fold(0., f64::max);
    }
    pieces.sort_by(|a, b| {
        b.size
            .total_cmp(&a.size)
            .then_with(|| b.ids.len().cmp(&a.ids.len()))
    });
    pieces
}

fn mean(points: &[Vec3]) -> DVec3 {
    points.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / points.len() as f64
}

#[derive(Debug)]
struct Central {
    ids: Vec<usize>,
    input: Input,
}

#[derive(Debug)]
struct Twins {
    positive: Vec<usize>,
    negative: Vec<usize>,
}

#[derive(Debug)]
pub(super) struct Assembly {
    pub points: Vec<Vec3>,
    pub normal: DVec3,
    origin: DVec3,
    pub pairs: usize,
    pub closed: bool,
    pub unmatched: usize,
    pub seam: usize,
    central: Vec<Central>,
    twins: Vec<Twins>,
    loose: Vec<Vec<usize>>,
    attachments: HashMap<usize, Vec<usize>>,
}

impl Assembly {
    pub fn pair_count(&self) -> usize {
        self.twins.len()
    }

    pub fn loose_count(&self) -> usize {
        self.loose.len()
    }

    pub(super) fn new(parts: &[Part], settings: FixSymmetry) -> ResultOf<Self> {
        if parts.is_empty() {
            return Err("Connect a mesh to Fix Symmetry.");
        }
        let mesh = deform::evaluated(parts);
        if mesh.faces.len() == 0 {
            return Err("Connect a mesh with polygon faces.");
        }
        let points = deform::world(&mesh, parts)?;
        let mut pieces = split(mesh, &points);
        let fixed = settings.axis.index().map(|k| glam::DMat3::IDENTITY.col(k));
        let axis = |v: DVec3| {
            if v[v.abs().max_position()] < 0. {
                -v
            } else {
                v
            }
        };
        // If the largest piece is one of two separate counterparts (e.g.
        // an eye pair on its own), use their midpoint as the shared plane.
        let first = pieces.iter().find(|p| p.mesh.faces.len() != 0).unwrap();
        let peer = pieces
            .iter()
            .skip(1)
            .filter(|b| {
                first.ids.len() == b.ids.len()
                    && first.mesh.faces.len() == b.mesh.faces.len()
                    && first.center.distance(b.center) > first.size
                    && b.size > first.size * 0.55
            })
            .max_by(|a, b| {
                first
                    .center
                    .distance_squared(a.center)
                    .total_cmp(&first.center.distance_squared(b.center))
            });
        let mut primary = None;
        let (normal, origin) = if let Some(n) = fixed {
            (n, n * f64::from(settings.offset))
        } else if let Some(other) = peer {
            (
                axis((first.center - other.center).normalize()),
                (first.center + other.center) * 0.5,
            )
        } else {
            // A large asymmetric accessory should not prevent a smaller
            // central surface from defining the mirror plane.
            let mut reason = None;
            for (i, piece) in pieces.iter().enumerate() {
                if piece.mesh.faces.len() == 0 {
                    continue;
                }
                match symmetry::detect(&piece.mesh, &piece.points, None) {
                    Ok(main) => {
                        primary = Some((i, main));
                        break;
                    }
                    Err(e) => {
                        reason.get_or_insert(e);
                    }
                }
            }
            let (_, main) = primary
                .as_ref()
                .ok_or(reason.unwrap_or("No symmetry plane found."))?;
            (main.normal, main.center)
        };
        let mut out = Self {
            points,
            normal,
            origin,
            pairs: 0,
            closed: true,
            unmatched: 0,
            seam: 0,
            central: Vec::new(),
            twins: Vec::new(),
            loose: Vec::new(),
            attachments: HashMap::new(),
        };
        let mut used = vec![false; pieces.len()];
        let distance = |v: DVec3| (v - origin).dot(normal);
        for (i, piece) in pieces.iter_mut().enumerate() {
            let crosses = piece.points.iter().any(|p| distance(p.as_dvec3()) > 0.)
                && piece.points.iter().any(|p| distance(p.as_dvec3()) < 0.);
            // A manual plane may be deliberately offset from the whole model.
            let is_primary = primary.as_ref().is_some_and(|(index, _)| i == *index);
            if !crosses && used.len() != 1 && !is_primary {
                continue;
            }
            let detected = if is_primary {
                Ok(primary.take().unwrap().1)
            } else {
                symmetry::detect(&piece.mesh, &piece.points, Some(normal))
            };
            let mut reflection = match detected {
                Ok(r) => r,
                Err(e) if used.len() == 1 => return Err(e),
                Err(_) => continue,
            };
            reflection.center = origin;
            out.closed &= reflection.closed;
            out.pairs += reflection.pairs;
            out.seam += piece.ids.len() - reflection.pairs * 2;
            out.central.push(Central {
                ids: std::mem::take(&mut piece.ids),
                input: Input::new(&piece.mesh, std::mem::take(&mut piece.points), reflection),
            });
            used[i] = true;
        }
        // Rank candidates globally, so a nearby tooth takes its own mate
        // before any more distant tooth with identical connectivity.
        let mut candidates = Vec::new();
        for (i, a) in pieces.iter().enumerate() {
            if used[i] || a.mesh.faces.len() == 0 || distance(a.center) <= 0. {
                continue;
            }
            let reflected = origin + (a.center - origin).reflect(normal);
            let mut nearest = Vec::new();
            for (j, b) in pieces.iter().enumerate() {
                if used[j]
                    || distance(b.center) >= 0.
                    || a.ids.len() != b.ids.len()
                    || a.mesh.faces.len() != b.mesh.faces.len()
                    || a.mesh.edges.len() != b.mesh.edges.len()
                {
                    continue;
                }
                let scale = a.size.max(b.size).max(f64::MIN_POSITIVE);
                let d = reflected.distance(b.center);
                if d > scale * 3. + 0.35 * distance(a.center) {
                    continue;
                }
                nearest.push((d / scale + ((a.size - b.size) / scale).abs(), j));
            }
            nearest.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            for (cost, j) in nearest.into_iter().take(6) {
                candidates.push((cost, i, j));
            }
        }
        candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        for (_, i, j) in candidates {
            if used[i] || used[j] {
                continue;
            }
            let (a, b) = (&pieces[i], &pieces[j]);
            let Some((map, error)) =
                symmetry::match_shells((&a.mesh, &a.points), (&b.mesh, &b.points), normal)
            else {
                continue;
            };
            if error > 0.6 {
                continue;
            }
            out.pairs += map.len();
            out.twins.push(Twins {
                positive: a.ids.clone(),
                negative: map.iter().map(|&k| b.ids[k as usize]).collect(),
            });
            used[i] = true;
            used[j] = true;
        }
        for (piece, matched) in pieces.into_iter().zip(used) {
            if !matched {
                out.unmatched += piece.ids.len();
                out.loose.push(piece.ids);
            }
        }
        if out.pairs == 0 {
            return Err("No symmetric mesh or compatible pair of opposite pieces found.");
        }
        out.bind_accessories();
        Ok(out)
    }

    // Bind each accessory to a small patch on the main surface. A single
    // rigid motion per island retains the shape of the eye, tooth or lash.
    fn bind_accessories(&mut self) {
        let Some(main) = self.central.first() else {
            return;
        };
        if self.central.len() == 1 && self.twins.is_empty() && self.loose.is_empty() {
            return;
        }
        let pos = &main.input.points;
        let tree = spatial::Tree::new(pos.len(), |i| [pos[i]]);
        let mut neighbors = vec![smallvec::SmallVec::<[usize; 8]>::new(); pos.len()];
        let mut span = 0_f32;
        for &(i, j, d) in &main.input.bars {
            neighbors[i as usize].push(j as usize);
            neighbors[j as usize].push(i as usize);
            span = span.max(d as f32);
        }
        let extent = pos.iter().map(|p| p.distance(pos[0])).fold(0., f32::max);
        for ids in self
            .central
            .iter()
            .skip(1)
            .map(|c| &c.ids)
            .chain(self.twins.iter().flat_map(|t| [&t.positive, &t.negative]))
            .chain(&self.loose)
        {
            let center = ids
                .iter()
                .map(|&i| self.points[i].as_dvec3())
                .sum::<DVec3>()
                / ids.len() as f64;
            let center = center.as_vec3();
            let Some((seed, _)) =
                tree.nearest(center, |i| Some((center.distance_squared(pos[i]), ())))
            else {
                continue;
            };
            if center.distance(pos[seed]) > (0.12 * extent).max(span) {
                continue;
            }
            let mut patch = vec![seed];
            let mut k = 0;
            while k < patch.len() && patch.len() < 16 {
                for &j in &neighbors[patch[k]] {
                    if !patch.contains(&j) {
                        patch.push(j);
                    }
                    if patch.len() >= 16 {
                        break;
                    }
                }
                k += 1;
            }
            self.attachments
                .insert(ids[0], patch.iter().map(|&i| main.ids[i]).collect());
        }
    }

    fn motion(&self, ids: &[usize], out: &[Vec3]) -> Mat4 {
        let Some(patch) = self.attachments.get(&ids[0]) else {
            return Mat4::IDENTITY;
        };
        if patch.iter().all(|&i| self.points[i] == out[i]) {
            return Mat4::IDENTITY;
        }
        let pairs: Vec<_> = patch.iter().map(|&i| [self.points[i], out[i]]).collect();
        match RigidAlignment::default().fit(&pairs) {
            Ok(Fit::Rigid(m, _)) => m,
            _ => Mat4::IDENTITY,
        }
    }

    pub(super) fn solve(&self, settings: FixSymmetry) -> ResultOf<Vec<Vec3>> {
        let n = self.normal;
        let k = n.abs().max_position();
        let align = settings.axis == SymmetryAxis::Auto && settings.align;
        let axis = glam::DMat3::IDENTITY.col(k);
        let rot = if align {
            DQuat::from_rotation_arc(n, axis)
        } else {
            DQuat::IDENTITY
        };
        let center = if align {
            self.origin - axis * self.origin[k]
        } else {
            self.origin
        };
        let mut result = self.points.clone();
        for c in &self.central {
            let fitted = c.input.solve(settings, self.motion(&c.ids, &result));
            for (&i, p) in c.ids.iter().zip(fitted) {
                result[i] = p;
            }
        }
        for ids in self
            .twins
            .iter()
            .flat_map(|pair| [&pair.positive, &pair.negative])
            .chain(&self.loose)
        {
            let motion = self.motion(ids, &result);
            for &i in ids {
                result[i] = motion.transform_point3(self.points[i]);
            }
        }
        for pair in &self.twins {
            pair.fit(&mut result, n, self.origin, settings);
        }
        if align {
            for p in &mut result {
                *p = (rot * (p.as_dvec3() - self.origin) + center).as_vec3();
            }
            for piece in &self.central {
                for (&i, &side) in piece.ids.iter().zip(&piece.input.reflection.side) {
                    if side == 0 {
                        result[i][k] = 0.;
                    }
                }
            }
        }
        if result.iter().any(|p| !p.is_finite()) {
            return Err("Symmetry correction exceeded the coordinate range.");
        }
        Ok(result)
    }
}

impl Twins {
    fn fit(&self, out: &mut [Vec3], normal: DVec3, origin: DVec3, s: FixSymmetry) {
        let t = 0.5 * (1. - f64::from(s.dominance));
        let a: Vec<_> = self
            .positive
            .iter()
            .map(|&i| out[i].as_dvec3() - origin)
            .collect();
        let b: Vec<_> = self
            .negative
            .iter()
            .map(|&i| (out[i].as_dvec3() - origin).reflect(normal))
            .collect();
        let centers = |v: &[DVec3]| v.iter().sum::<DVec3>() / v.len() as f64;
        let (ca, cb) = (centers(&a), centers(&b));
        let mut q = DQuat::IDENTITY;
        if s.preserve_volume && t > 0. && t < 1. {
            let mut cov = [[0.; 3]; 3];
            for (&x, &y) in a.iter().zip(&b) {
                let (x, y) = (x - ca, y - cb);
                for i in 0..3 {
                    for j in 0..3 {
                        cov[i][j] += x[i] * y[j];
                    }
                }
            }
            q = best_rotation(cov);
        }
        let r = DQuat::IDENTITY.slerp(q, t);
        for (i, (&u, &v)) in self.positive.iter().zip(&self.negative).enumerate() {
            let p = ca.lerp(cb, t) + r * ((a[i] - ca).lerp(q.conjugate() * (b[i] - cb), t));
            out[u] = (origin + p).as_vec3();
            out[v] = (origin + p.reflect(normal)).as_vec3();
        }
    }
}
