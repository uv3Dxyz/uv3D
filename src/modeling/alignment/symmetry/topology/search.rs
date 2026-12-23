//! Find an orientation-reversing involution of the polygon mesh without
//! assuming a plane, vertex order, or rest pose. Once one oriented edge
//! has a mate, reversed face winding determines the rest of the mapping.
use super::*;
use glam::DMat3;

const MANIFOLD: &str = "Fix Symmetry needs consistently wound manifold faces. Repair duplicate edges or split vertices.";
const DISCONNECTED: &str = "This piece contains loose vertices or disconnected face fans.";
const NO_MATCH: &str =
    "No matching symmetry found. Check the plane and the polygon topology on both sides.";

#[derive(Debug)]
pub(in crate::modeling::alignment) struct Reflection {
    pub vertices: Vec<u32>,
    pub side: Vec<i8>,
    pub pairs: usize,
    pub normal: DVec3,
    pub center: DVec3,
    pub closed: bool,
}

// Side labels must follow connectivity. A twisted hand may cross the
// plane even though it still belongs to the same arm. Removing the
// seam and self-reflected edges must separate every pair of mates.
fn sides(mesh: &Mesh, map: &[u32], p: &[DVec3], n: DVec3) -> Option<Vec<i8>> {
    let mut groups = Groups((0..map.len()).collect());
    for &[a, b] in mesh.edges.as_chunks::<2>().0 {
        let i = a as usize;
        let j = b as usize;
        if map[i] != a && map[j] != b && map[i] != b {
            groups.join(i, j);
        }
    }
    let mut signed = vec![0.; map.len()];
    for (i, &j) in map.iter().enumerate() {
        signed[groups.root(i)] += n.dot(p[i] - p[j as usize]);
    }
    let mut side = vec![0; map.len()];
    for (i, &j) in map.iter().enumerate() {
        if i >= j as usize {
            continue;
        }
        let a = groups.root(i);
        let b = groups.root(j as usize);
        if a == b {
            return None;
        }
        side[i] = if signed[a] > signed[b] || (signed[a] == signed[b] && a < b) {
            1
        } else {
            -1
        };
        side[j as usize] = -side[i];
    }
    Some(side)
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb) ^ (x >> 31)
}

// Equal signatures are a necessary condition only. Every surviving
// candidate still has to pass an exact topology and bijection check.
fn signatures(mesh: &Mesh, edges: &Edges) -> Vec<u64> {
    let n = mesh.vertices.len();
    let mut colors = vec![0_u64; n];
    for (&(a, b), &(f, _)) in edges {
        let c = mix(mesh.faces.get(f as usize).len() as u64);
        colors[a as usize] = colors[a as usize].wrapping_add(c);
        if !edges.contains_key(&(b, a)) {
            for i in [a, b] {
                colors[i as usize] = colors[i as usize].wrapping_add(1);
            }
        }
    }
    let mut next = vec![0_u64; n];
    for _ in 0..10 {
        for (c, &v) in next.iter_mut().zip(&colors) {
            *c = mix(v);
        }
        for &[a, b] in mesh.edges.as_chunks::<2>().0 {
            let (a, b) = (a as usize, b as usize);
            next[a] = next[a].wrapping_add(mix(colors[b].rotate_left(17)));
            next[b] = next[b].wrapping_add(mix(colors[a].rotate_left(17)));
        }
        std::mem::swap(&mut colors, &mut next);
    }
    colors
}

fn half_edges(mesh: &Mesh) -> ResultOf<(Edges, bool)> {
    let faces = &mesh.faces;
    if faces.len() == 0 {
        return Err("Connect a mesh with polygon faces.");
    }
    if !mesh.loose.is_empty() {
        return Err(DISCONNECTED);
    }
    let mut edges = Edges::with_capacity(faces.corners.len());
    let mut components = Groups((0..faces.len()).collect());
    // Each vertex needs one connected fan, even when two distinct fans
    // are connected elsewhere on the surface.
    let mut fans = Groups((0..faces.corners.len()).collect());
    for (f, ring) in faces.iter().enumerate() {
        for (i, (a, b)) in ring_edges(ring).enumerate() {
            if a == b || edges.insert((a, b), (f as u32, i)).is_some() {
                return Err(MANIFOLD);
            }
            if let Some(&(other, j)) = edges.get(&(b, a)) {
                let other = other as usize;
                components.join(f, other);
                let u = faces.start(f);
                let v = faces.start(other);
                fans.join(u + i, v + (j + 1) % faces.get(other).len());
                fans.join(u + (i + 1) % ring.len(), v + j);
            }
        }
    }
    if (1..faces.len()).any(|i| components.root(i) != 0) {
        return Err(DISCONNECTED);
    }
    let mut seen = vec![usize::MAX; mesh.vertices.len()];
    for (i, &v) in faces.corners.iter().enumerate() {
        let root = fans.root(i);
        let id = &mut seen[v as usize];
        if *id != usize::MAX && *id != root {
            return Err(MANIFOLD);
        }
        *id = root;
    }
    if seen.contains(&usize::MAX) {
        return Err(DISCONNECTED);
    }
    let closed = edges.keys().all(|&(i, j)| edges.contains_key(&(j, i)));
    Ok((edges, closed))
}

// For centered matched points x,y, reflecting across n costs
// |x-y|² + 4(n·x)(n·y). The least eigenvector of the symmetric
// cross-covariance therefore minimizes the full paired residual.
fn plane(p: &[DVec3], map: &[u32]) -> Option<DVec3> {
    let mut m = DMat3::ZERO;
    for (&a, &i) in p.iter().zip(map) {
        let b = p[i as usize];
        m += DMat3::from_cols(a * b.x, a * b.y, a * b.z);
    }
    let mut basis = DMat3::IDENTITY;
    let tol = m
        .to_cols_array()
        .into_iter()
        .map(f64::abs)
        .fold(0., f64::max)
        * 1e-14;
    for _ in 0..18 {
        let (i, j) = [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .max_by(|&(a, b), &(c, d)| m.col(a)[b].abs().total_cmp(&m.col(c)[d].abs()))
            .unwrap();
        if m.col(i)[j].abs() <= tol {
            break;
        }
        let (s, c) = (0.5 * (2. * m.col(i)[j]).atan2(m.col(j)[j] - m.col(i)[i])).sin_cos();
        let mut r = DMat3::IDENTITY;
        r.col_mut(i)[i] = c;
        r.col_mut(j)[j] = c;
        r.col_mut(i)[j] = -s;
        r.col_mut(j)[i] = s;
        m = r.transpose() * m * r;
        basis *= r;
    }
    let k = (0..3)
        .min_by(|&a, &b| m.col(a)[a].total_cmp(&m.col(b)[b]))
        .unwrap();
    (m.col(k)[k] < -tol).then(|| basis.col(k).normalize())
}

// A raised arm can tilt a least-squares plane away from a symmetric head
// and torso. Prefer a consensus plane if a majority of pairs support it.
fn consensus(points: &[Vec3], result: &mut Reflection) {
    let mut dirs = Vec::new();
    for (i, &j) in result.vertices.iter().enumerate() {
        if i >= j as usize {
            continue;
        }
        if let Some(mut dir) =
            (points[i].as_dvec3() - points[j as usize].as_dvec3()).try_normalize()
        {
            if dir.dot(result.normal) < 0. {
                dir = -dir;
            }
            dirs.push(dir);
        }
    }
    if dirs.len() < 3 {
        return;
    }
    let median = |mut x: Vec<f64>| {
        let k = x.len() / 2;
        *x.select_nth_unstable_by(k, f64::total_cmp).1
    };
    let Some(mut n) =
        DVec3::from_array([0, 1, 2].map(|k| median(dirs.iter().map(|d| d[k]).collect())))
            .try_normalize()
    else {
        return;
    };
    let residual = |n: DVec3, center: DVec3| {
        median(
            points
                .iter()
                .zip(&result.vertices)
                .map(|(p, &j)| {
                    let a = p.as_dvec3() - center;
                    let b = points[j as usize].as_dvec3() - center;
                    a.reflect(n).distance_squared(b)
                })
                .collect(),
        )
    };
    let offset = median(
        points
            .iter()
            .zip(&result.vertices)
            .map(|(p, &j)| {
                ((p.as_dvec3() + points[j as usize].as_dvec3()) * 0.5 - result.center).dot(n)
            })
            .collect(),
    );
    let center = result.center + n * offset;
    if residual(n, center) < 0.25 * residual(result.normal, result.center) {
        if n[n.abs().max_position()] < 0. {
            n = -n;
            for s in &mut result.side {
                *s = -*s;
            }
        }
        result.normal = n;
        result.center = center;
    }
}

pub(in crate::modeling::alignment) fn detect(
    mesh: &Mesh,
    points: &[Vec3],
    fixed: Option<DVec3>,
) -> ResultOf<Reflection> {
    let (edges, closed) = half_edges(mesh)?;
    let center = points.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / points.len() as f64;
    let p: Vec<_> = points.iter().map(|v| v.as_dvec3() - center).collect();
    let energy = p.iter().map(|v| v.length_squared()).sum::<f64>();
    if energy <= 0. {
        return Err("The input mesh has no spatial extent.");
    }
    let colors = signatures(mesh, &edges);
    let mut freq = ahash::AHashMap::default();
    for &c in &colors {
        *freq.entry(c).or_insert(0usize) += 1;
    }
    // Start from a rare neighborhood. On an irregular production mesh
    // this typically leaves only a single compatible reversed edge.
    let &(a, b) = edges
        .keys()
        .min_by_key(|&&(a, b)| {
            (
                freq[&colors[a as usize]].saturating_mul(freq[&colors[b as usize]]),
                a,
                b,
            )
        })
        .unwrap();
    let src = edges[&(a, b)];
    let mut seeds = Vec::new();
    for (&(d, c), &dst) in &edges {
        if colors[a as usize] != colors[c as usize]
            || colors[b as usize] != colors[d as usize]
            || mesh.faces.get(src.0 as usize).len() != mesh.faces.get(dst.0 as usize).len()
            || edges.contains_key(&(b, a)) != edges.contains_key(&(c, d))
        {
            continue;
        }
        let [x, y, u, v] = [a, b, c, d].map(|i| p[i as usize]);
        let n = fixed.unwrap_or_else(|| {
            let diff = (x - u) + (y - v);
            diff.try_normalize()
                .unwrap_or_else(|| x.cross(y).normalize_or_zero())
        });
        let error = if n == DVec3::ZERO {
            0.
        } else {
            (x.reflect(n) - u).length_squared() + (y.reflect(n) - v).length_squared()
        };
        seeds.push((error, dst));
    }
    seeds.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut map = Mapping {
        vertices: vec![NONE; p.len()],
        faces: vec![NONE; mesh.faces.len()],
    };
    let mut best = None;
    let mut score = f64::INFINITY;
    // Bound the search on highly regular grids with many automorphisms.
    let limit = (6_000_000 / mesh.faces.len()).clamp(24, 512);
    for (_, dst) in seeds.into_iter().take(limit) {
        map.vertices.fill(NONE);
        map.faces.fill(NONE);
        if !map.trace(mesh, &edges, src, dst)
            || map
                .vertices
                .iter()
                .enumerate()
                .any(|(i, &j)| j == NONE || map.vertices[j as usize] != i as u32)
            || map
                .faces
                .iter()
                .enumerate()
                .any(|(i, &j)| j == NONE || map.faces[j as usize] != i as u32)
        {
            continue;
        }
        let Some(mut n) = fixed.or_else(|| plane(&p, &map.vertices)) else {
            continue;
        };
        let k = n.abs().max_position();
        if n[k] < 0. {
            n = -n;
        }
        let mut error = 0.;
        let mut spread = 0.;
        for (&v, &j) in p.iter().zip(&map.vertices) {
            error += v.reflect(n).distance_squared(p[j as usize]);
            spread += v.dot(n).powi(2);
        }
        // Reject flat identity maps and unrelated symmetries on the wrong axis.
        if spread <= 1e-14 * energy || error >= 4. * spread {
            continue;
        }
        // Prefer a coordinate plane, then X, Y, Z on exact ties.
        let candidate = error / energy + 1e-10 * (1. - n[k]) + 1e-12 * k as f64;
        if candidate < score
            && let Some(side) = sides(mesh, &map.vertices, &p, n)
        {
            score = candidate;
            best = Some(Reflection {
                vertices: map.vertices.clone(),
                pairs: side.iter().filter(|&&s| s > 0).count(),
                side,
                normal: n,
                center,
                closed,
            });
            if score < 1e-16 {
                break;
            }
        }
    }
    let mut result = best.ok_or(NO_MATCH)?;
    if fixed.is_none() {
        consensus(points, &mut result);
    }
    Ok(result)
}

// Detached counterparts have no seam to start from. Try an oriented
// edge from one shell against compatible edges of the other. The score
// uses centered coordinates, so moving an eye doesn't change its match.
pub(in crate::modeling::alignment) fn match_shells(
    left: (&Mesh, &[Vec3]),
    right: (&Mesh, &[Vec3]),
    normal: DVec3,
) -> Option<(Vec<u32>, f64)> {
    let (a, x) = left;
    let (b, y) = right;
    if x.len() != y.len() || a.faces.len() != b.faces.len() || a.edges.len() != b.edges.len() {
        return None;
    }
    let (edges, _) = half_edges(a).ok()?;
    let (opposite, _) = half_edges(b).ok()?;
    let ca = signatures(a, &edges);
    let cb = signatures(b, &opposite);
    let mut freq = ahash::AHashMap::default();
    for &c in &ca {
        *freq.entry(c).or_insert(0usize) += 1;
    }
    let &(u, v) = edges.keys().min_by_key(|&&(i, j)| {
        (
            freq[&ca[i as usize]].saturating_mul(freq[&ca[j as usize]]),
            i,
            j,
        )
    })?;
    let src = edges[&(u, v)];
    let center = |p: &[Vec3]| p.iter().map(|q| q.as_dvec3()).sum::<DVec3>() / p.len() as f64;
    let (cx, cy) = (center(x), center(y));
    let x: Vec<_> = x
        .iter()
        .map(|p| (p.as_dvec3() - cx).reflect(normal))
        .collect();
    let y: Vec<_> = y.iter().map(|p| p.as_dvec3() - cy).collect();
    let scale = x
        .iter()
        .chain(&y)
        .map(|p| p.length_squared())
        .sum::<f64>()
        .max(f64::MIN_POSITIVE);
    let mut best = None;
    let mut score = f64::INFINITY;
    let mut map = Mapping {
        vertices: vec![NONE; x.len()],
        faces: vec![NONE; a.faces.len()],
    };
    // Mirrored imports can retain the original winding (negative scale).
    // Reverse the search copy only. Never change the actual polygons.
    for reverse in [false, true] {
        let mut flipped;
        let other;
        let (target, lookup) = if reverse {
            flipped = b.clone();
            for f in 0..b.faces.len() {
                Arc::make_mut(&mut flipped.faces).corners[b.faces.range(f)].reverse();
            }
            other = half_edges(&flipped).ok()?.0;
            (&flipped, &other)
        } else {
            (b, &opposite)
        };
        let mut seeds = Vec::new();
        for (&(j, i), &dst) in lookup {
            if ca[u as usize] != cb[i as usize]
                || ca[v as usize] != cb[j as usize]
                || a.faces.get(src.0 as usize).len() != target.faces.get(dst.0 as usize).len()
            {
                continue;
            }
            let d = x[u as usize].distance_squared(y[i as usize])
                + x[v as usize].distance_squared(y[j as usize]);
            seeds.push((d, dst));
        }
        seeds.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, dst) in seeds.into_iter().take(24) {
            map.vertices.fill(NONE);
            map.faces.fill(NONE);
            if !map.trace_into(a, &edges, target, lookup, src, dst)
                || map.vertices.contains(&NONE)
                || map.faces.contains(&NONE)
            {
                continue;
            }
            let mut used = vec![false; y.len()];
            if map
                .vertices
                .iter()
                .any(|&i| std::mem::replace(&mut used[i as usize], true))
            {
                continue;
            }
            let d = x
                .iter()
                .zip(&map.vertices)
                .map(|(p, &j)| p.distance_squared(y[j as usize]))
                .sum::<f64>()
                / scale;
            if d < score {
                score = d;
                best = Some((map.vertices.clone(), score));
                if d < 1e-14 {
                    return best;
                }
            }
        }
    }
    best
}
