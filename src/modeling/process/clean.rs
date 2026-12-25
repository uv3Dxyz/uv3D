use super::*;

// Store winding in the low bit so incidence groups are contiguous after sorting.
fn edges<'a>(faces: impl Iterator<Item = &'a [u32]>) -> Vec<u64> {
    let mut keys = Vec::with_capacity(faces.size_hint().0 * 3);
    for f in faces {
        for (&a, &b) in f.iter().zip(f.iter().cycle().skip(1)) {
            keys.push(((a.min(b) as u64) << 32) | ((a.max(b) as u64) << 1) | u64::from(a > b));
        }
    }
    keys.par_sort_unstable();
    keys
}
fn ends(e: u64) -> (u32, u32) {
    let (a, b) = ((e >> 32) as u32, (e as u32) >> 1);
    if e & 1 == 0 { (a, b) } else { (b, a) }
}
fn degenerate(f: &[u32], p: &[Vec3]) -> bool {
    let base = p[f[0] as usize];
    let normal = f[1..]
        .windows(2)
        .map(|w| (p[w[0] as usize] - base).cross(p[w[1] as usize] - base))
        .sum::<Vec3>();
    normal.length_squared() <= f32::MIN_POSITIVE
}
pub(super) fn analysis(a: &[Part], mesh: &Mesh, points: &[Vec3]) -> Output {
    let keys = edges(mesh.faces.iter());
    let mut state = vec![0u8; points.len()];
    // Loose edges connect vertices but do not participate in face winding.
    for &edge in mesh.loose.iter() {
        for &v in &mesh.edges.as_chunks::<2>().0[edge] {
            state[v as usize] = 1;
        }
    }
    let (mut open, mut nonmanifold, mut winding, mut bad) = (0, 0, 0, 0);
    for group in keys.chunk_by(|x, y| x >> 1 == y >> 1) {
        let (i, j) = ends(group[0]);
        let flag = match group {
            [_] => {
                open += 1;
                2
            }
            [x, y] if x == y => {
                winding += 1;
                3
            }
            [_, _] => 1,
            _ => {
                nonmanifold += 1;
                4
            }
        };
        for v in [i, j] {
            state[v as usize] = state[v as usize].max(flag);
        }
    }
    for f in mesh.faces.iter() {
        if degenerate(f, points) {
            bad += 1;
            for &v in f {
                state[v as usize] = 4;
            }
        }
    }
    let isolated = state.iter().filter(|&&s| s == 0).count();
    let palette = [
        [65, 150, 255, 255],
        [0; 4],
        [255, 168, 45, 255],
        [197, 75, 255, 255],
        [255, 61, 73, 255],
    ];
    let mut out = a.to_vec();
    let mut at = 0;
    for part in &mut out {
        let n = part.shape.counts().0 as usize;
        let colors: Vec<_> = state[at..at + n]
            .iter()
            .map(|&s| palette[s as usize])
            .collect();
        part.paint = PaintField::from_values(&colors);
        at += n;
    }
    Ok((
        out,
        format!(
            "{} vertices · {} faces\n{open} boundary edges\n{nonmanifold} non-manifold edges\n{winding} winding conflicts\n{bad} degenerate faces\n{isolated} isolated vertices",
            points.len(),
            mesh.faces.len()
        ),
    ))
}

fn weld(points: &[Vec3], distance: f32) -> Vec<u32> {
    if distance == 0. {
        let mut map = ahash::HashMap::default();
        return points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                *map.entry(p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() }))
                    .or_insert(i as u32)
            })
            .collect();
    }
    let mut cells: ahash::HashMap<[i64; 3], u32> = Default::default();
    let mut next = vec![u32::MAX; points.len()];
    points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let cell = p
                .to_array()
                .map(|x| (x as f64 / distance as f64).floor() as i64);
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        let key = [
                            cell[0].saturating_add(x),
                            cell[1].saturating_add(y),
                            cell[2].saturating_add(z),
                        ];
                        let mut j = cells.get(&key).copied().unwrap_or(u32::MAX);
                        while j != u32::MAX {
                            if points[j as usize].distance_squared(p) <= distance * distance {
                                return j;
                            }
                            j = next[j as usize];
                        }
                    }
                }
            }
            if let Some(head) = cells.insert(cell, i as u32) {
                next[i] = head;
            }
            i as u32
        })
        .collect()
}

// Propagate winding only over two-sided edges. Each connected component
// keeps its majority orientation, which also works for open scan patches.
fn orient(faces: &mut [Polygon<u32>]) -> usize {
    let mut pairs = Vec::with_capacity(faces.len() * 3);
    for (id, f) in faces.iter().enumerate() {
        for (&a, &b) in f.iter().zip(f.iter().cycle().skip(1)) {
            pairs.push([a.min(b), a.max(b), ((id as u32) << 1) | u32::from(a > b)]);
        }
    }
    pairs.par_sort_unstable();
    let mut adjacent = vec![Polygon::<u32>::new(); faces.len()];
    for group in pairs.chunk_by(|x, y| x[..2] == y[..2]) {
        if let [[_, _, a], [_, _, b]] = group {
            let flip = 1 ^ ((a ^ b) & 1);
            adjacent[(a >> 1) as usize].push((b & !1) | flip);
            adjacent[(b >> 1) as usize].push((a & !1) | flip);
        }
    }
    drop(pairs);
    let mut flags = vec![2u32; faces.len()];
    let mut flipped = 0;
    let mut component = vec![];
    for seed in 0..faces.len() {
        if flags[seed] != 2 {
            continue;
        }
        component.clear();
        component.push(seed);
        flags[seed] = 0;
        let mut count = 0;
        let mut cursor = 0;
        while cursor < component.len() {
            let i = component[cursor];
            cursor += 1;
            count += flags[i] as usize;
            for &edge in &adjacent[i] {
                let j = (edge >> 1) as usize;
                if flags[j] == 2 {
                    flags[j] = flags[i] ^ (edge & 1);
                    component.push(j);
                }
            }
        }
        let majority = u32::from(count > component.len() / 2);
        for &i in &component {
            if flags[i] != majority {
                faces[i].reverse();
                flipped += 1;
            }
        }
    }
    flipped
}

fn cap(faces: &mut Vec<Polygon<u32>>, max: u32, seen: &ahash::HashSet<Polygon<u32>>) {
    let keys = edges(faces.iter().map(|f| f.as_slice()));
    let mut chains = ahash::HashMap::default();
    let mut starts = Vec::new();
    for group in keys.chunk_by(|x, y| x >> 1 == y >> 1) {
        if let &[e] = group {
            let (a, b) = ends(e);
            chains.entry(b).and_modify(|v| *v = u32::MAX).or_insert(a);
            starts.push(b);
        }
    }
    for start in starts {
        let mut face = Polygon::new();
        let mut at = start;
        while let Some(to) = chains.remove(&at) {
            face.push(at);
            if to == start {
                if (3..=max as usize).contains(&face.len()) {
                    let mut key = face.clone();
                    key.sort_unstable();
                    if !seen.contains(&key) {
                        faces.push(face);
                    }
                }
                break;
            }
            at = to;
        }
    }
}
pub(super) fn repair(
    mesh: &Mesh,
    points: &[Vec3],
    distance: f32,
    fill: u32,
    winding: bool,
) -> Result<(ObjMesh, String), &'static str> {
    if mesh.faces.len() == 0 {
        return Err("Repair requires faces.");
    }
    let merged = weld(points, distance);
    let mut faces = Vec::with_capacity(mesh.faces.len());
    let mut seen = ahash::HashSet::default();
    for ring in mesh.faces.iter() {
        let mut f: Polygon<_> = ring.iter().map(|&i| merged[i as usize]).collect();
        f.dedup();
        if f.first() == f.last() {
            f.pop();
        }
        if f.len() < 3 || degenerate(&f, points) {
            continue;
        }
        let mut key = f.clone();
        key.sort_unstable();
        if key.windows(2).any(|w| w[0] == w[1]) || !seen.insert(key) {
            continue;
        }
        faces.push(f);
    }
    if faces.is_empty() {
        return Err("No valid faces remain. Reduce weld distance.");
    }
    let n = faces.len();
    let flipped = if winding { orient(&mut faces) } else { 0 };
    if fill >= 3 {
        cap(&mut faces, fill, &seen);
    }
    drop(seen);
    let mut positions = Vec::new();
    let mut remap = vec![u32::MAX; points.len()];
    for v in faces.iter_mut().flatten() {
        let j = &mut remap[*v as usize];
        if *j == u32::MAX {
            *j = positions.len() as u32;
            positions.push(points[*v as usize].to_array());
        }
        *v = *j;
    }
    let msg = format!(
        "Removed {} vertices and {} faces · flipped {flipped} faces · capped {} loops",
        points.len() - positions.len(),
        mesh.faces.len() - n,
        faces.len() - n
    );
    Ok((
        ObjMesh::generated(positions, faces, vec![], vec![], vec![])?,
        msg,
    ))
}
