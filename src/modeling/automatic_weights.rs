//! Bone heat weights on the evaluated mesh. Visible rest segments supply
//! heat, which diffuses across mesh edges, never between disconnected parts.
use super::*;
use crate::{
    graph::{AttributeType, SelectionPart},
    viewport::ranges,
};
use deform::ResultOf;
use smallvec::SmallVec;

type Bones = Vec<(NodeId, [Vec3; 2])>;
type Fields = HashMap<NodeId, Attribute>;

#[derive(Debug)]
pub(super) struct Cache {
    parts: Vec<Part>,
    bones: Bones,
    fields: ResultOf<Fields>,
}

impl ModelCache {
    pub(crate) fn automatic_weights(
        &self,
        id: NodeId,
        scene: Scene,
        bones: Bones,
    ) -> ResultOf<Fields> {
        let mut caches = self.weights.borrow_mut();
        if let Some(c) = caches.get(&id)
            && c.bones == bones
            && same_geometry(&c.parts, &scene.parts)
        {
            return c.fields.clone();
        }
        let fields = generate(&scene, &bones);
        caches.insert(
            id,
            Cache {
                parts: scene.parts,
                bones,
                fields: fields.clone(),
            },
        );
        fields
    }
}

fn generate(scene: &Scene, bones: &Bones) -> ResultOf<Fields> {
    let mesh = deform::evaluated(&scene.parts);
    let points = deform::world(&mesh, &scene.parts)?;
    if points.is_empty() {
        return Err("Connect a mesh with vertices to Automatic Weights.");
    }
    if bones.is_empty() {
        return Err("Connect bones to Automatic Weights.");
    }
    let weights = if bones.len() == 1 {
        vec![(0..points.len() as u32).map(|i| (i, 1.)).collect()]
    } else {
        diffuse(&mesh, &points, bones)?
    };
    let mut fields = Fields::with_capacity(bones.len());
    for (&(bone, _), entries) in bones.iter().zip(weights) {
        let mut field = Attribute {
            data_type: AttributeType::Float,
            domain: Element::Vertex,
            ..Default::default()
        };
        let mut remaining = entries.as_slice();
        for range in ranges(scene) {
            let end = range.first + range.len(Element::Vertex);
            let count = remaining.partition_point(|&(i, _)| (i as usize) < end);
            let local = remaining[..count]
                .iter()
                .map(|&(i, w)| (i - range.first as u32, w));
            if let Some(part) = SelectionPart::from_sorted(range, &mesh, Element::Vertex, local) {
                field.parts.insert(range.part.key.clone(), part);
            }
            remaining = &remaining[count..];
        }
        fields.insert(bone, field);
    }
    Ok(fields)
}

// A source on the far side of the surface must not bleed across a fold.
// Exclude the two endpoints and the triangles incident to the query vertex.
fn visible(
    tree: &spatial::Tree,
    triangles: &[[u32; 3]],
    points: &[Vec3],
    vertex: usize,
    delta: Vec3,
) -> bool {
    let p = points[vertex];
    if delta == Vec3::ZERO || triangles.is_empty() {
        return true;
    }
    tree.ray(p, delta, |i| {
        let tri = triangles[i];
        if tri.contains(&(vertex as u32)) {
            return None;
        }
        let [a, b, c] = tri.map(|j| points[j as usize]);
        let (e, f) = (b - a, c - a);
        let r = delta.cross(f);
        let det = e.dot(r);
        if det.abs() <= 1e-7 * e.length() * r.length() {
            return None;
        }
        let q = (p - a).cross(e);
        let t = f.dot(q) / det;
        let u = (p - a).dot(r) / det;
        let v = delta.dot(q) / det;
        (t > 1e-5 && t < 1. - 1e-5 && u >= -1e-6 && v >= -1e-6 && u + v <= 1.000001)
            .then_some((t, ()))
    })
    .is_none()
}

struct Seed {
    sources: SmallVec<[usize; 2]>,
    heat: f64,
    visible: bool,
}

struct Edge {
    a: usize,
    b: usize,
    conductance: f64,
}

fn diffuse(mesh: &Mesh, points: &[Vec3], bones: &Bones) -> ResultOf<Vec<Vec<(u32, f32)>>> {
    let n = points.len();
    let mut groups = Groups((0..n).collect());
    let mut area = vec![0_f64; n];
    let mut degree = vec![0_u32; n];
    let mut edges = Vec::with_capacity(mesh.edges.len() / 2);
    for &[a, b] in mesh.edges.as_chunks::<2>().0 {
        let (a, b) = (a as usize, b as usize);
        groups.join(a, b);
        let d2 = points[a].as_dvec3().distance_squared(points[b].as_dvec3());
        for v in [a, b] {
            area[v] += d2;
            degree[v] += 1;
        }
        edges.push(Edge {
            a,
            b,
            conductance: d2,
        });
    }
    // Local squared edge spacing approximates the area at each vertex.
    // Inverse-length conductance also handles wires and degenerate faces.
    for (a, count) in area.iter_mut().zip(degree) {
        *a /= count.max(1) as f64;
    }
    let mut diagonal = vec![0.; n];
    for edge in &mut edges {
        let Edge {
            a,
            b,
            conductance: d2,
        } = *edge;
        edge.conductance = if d2 == 0. {
            1.
        } else {
            ((area[a] * area[b]).sqrt() / d2).sqrt().clamp(0.05, 20.)
        };
        diagonal[a] += edge.conductance;
        diagonal[b] += edge.conductance;
    }

    let triangles = mesh.indices.as_chunks::<3>().0;
    let tree = spatial::Tree::new(triangles.len(), |i| {
        triangles[i].map(|v| points[v as usize])
    });
    let mut seeds = Vec::with_capacity(n);
    let mut lit = vec![false; n];
    let mut candidates = Vec::with_capacity(bones.len());
    for (i, &p) in points.iter().enumerate() {
        let mut nearest = f32::INFINITY;
        candidates.clear();
        for &(_, [head, tail]) in bones {
            let axis = tail - head;
            let t =
                ((p - head).dot(axis) / axis.length_squared().max(f32::MIN_POSITIVE)).clamp(0., 1.);
            let delta = (head - p) + axis * t;
            nearest = nearest.min(delta.length_squared());
            candidates.push(delta);
        }
        if !nearest.is_finite() {
            return Err("Automatic Weights needs finite mesh and bone coordinates.");
        }
        // Split a tie at a shared joint, independent of bone connection order.
        let mut sources = SmallVec::new();
        let mut seen = false;
        for (j, &delta) in candidates.iter().enumerate() {
            if delta.length_squared() > nearest * 1.00001 + (area[i] * 1e-12) as f32 {
                continue;
            }
            let clear = visible(&tree, triangles, points, i, delta);
            if clear && !seen {
                sources.clear();
                seen = true;
            }
            if clear == seen {
                sources.push(j);
            }
        }
        lit[groups.root(i)] |= seen;
        let heat = if area[i] == 0. {
            1.
        } else {
            (2. * area[i] / f64::from(nearest)).clamp(1e-6, 1e4)
        };
        seeds.push(Seed {
            sources,
            heat,
            visible: seen,
        });
    }
    drop(tree);
    // If a whole island has no line of sight (e.g. nested clothing),
    // fall back to proximity on that island instead of leaving it unbound.
    let mut rhs = vec![Vec::new(); bones.len()];
    for (i, seed) in seeds.iter().enumerate() {
        if seed.visible || !lit[groups.root(i)] {
            diagonal[i] += seed.heat;
            for &j in &seed.sources {
                rhs[j].push((i, seed.heat / seed.sources.len() as f64));
            }
        }
    }
    let mut solver = Solver::new(n);
    let mut totals = vec![0_f32; n];
    let mut weights = vec![Vec::new(); bones.len()];
    for (field, sources) in weights.iter_mut().zip(rhs) {
        if sources.is_empty() {
            continue;
        }
        solver.solve(&diagonal, &edges, sources);
        for (i, &weight) in solver.x.iter().enumerate() {
            if weight > 1e-4 {
                let w = weight.min(1.) as f32;
                field.push((i as u32, w));
                totals[i] += w;
            }
        }
    }
    // Keep sparse fields normalized even when small tails are discarded or
    // a large poorly conditioned island reaches the iteration budget.
    for (i, &total) in totals.iter().enumerate() {
        if total == 0. {
            for &j in &seeds[i].sources {
                weights[j].push((i as u32, 1. / seeds[i].sources.len() as f32));
            }
        }
    }
    for field in &mut weights {
        if !field.is_sorted_by_key(|&(i, _)| i) {
            field.sort_unstable_by_key(|&(i, _)| i);
        }
        for (i, w) in field {
            let total = totals[*i as usize];
            if total > 0. {
                *w /= total;
            }
        }
    }
    Ok(weights)
}

// Jacobi-preconditioned conjugate gradients for (L + H) w = H source.
// One sparse matrix for all bones, four scratch vectors per mesh.
struct Solver {
    x: Vec<f64>,
    residual: Vec<f64>,
    direction: Vec<f64>,
    product: Vec<f64>,
}

impl Solver {
    fn new(n: usize) -> Self {
        Self {
            x: vec![0.; n],
            residual: vec![0.; n],
            direction: vec![0.; n],
            product: vec![0.; n],
        }
    }

    fn solve(&mut self, diagonal: &[f64], edges: &[Edge], sources: Vec<(usize, f64)>) {
        let Self {
            x,
            residual,
            direction,
            product,
        } = self;
        x.fill(0.);
        residual.fill(0.);
        direction.fill(0.);
        let mut norm = 0.;
        for (i, source) in sources {
            residual[i] = source;
            direction[i] = source / diagonal[i];
            norm += source * direction[i];
        }
        let tolerance = norm * 1e-14;
        for _ in 0..(2 * diagonal.len() + 4).min(192) {
            for i in 0..diagonal.len() {
                product[i] = diagonal[i] * direction[i];
            }
            for &Edge { a, b, conductance } in edges {
                product[a] -= conductance * direction[b];
                product[b] -= conductance * direction[a];
            }
            let denom: f64 = product
                .iter()
                .zip(direction.iter())
                .map(|(a, b)| a * b)
                .sum();
            if denom <= 0. || !denom.is_finite() {
                break;
            }
            let alpha = norm / denom;
            let mut next = 0.;
            for i in 0..diagonal.len() {
                x[i] += alpha * direction[i];
                residual[i] -= alpha * product[i];
                next += residual[i] * residual[i] / diagonal[i];
            }
            if next <= tolerance {
                break;
            }
            let beta = next / norm;
            for i in 0..diagonal.len() {
                direction[i] = residual[i] / diagonal[i] + beta * direction[i];
            }
            norm = next;
        }
    }
}
