//! Solid operations on the evaluated world-space inputs.
use super::*;
use boolmesh::prelude::{Manifold, OpType, compute_boolean};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BooleanOp {
    Difference,
    Union,
    Intersection,
}

impl BooleanOp {
    pub fn name(self) -> &'static str {
        match self {
            Self::Difference => "Difference",
            Self::Union => "Union",
            Self::Intersection => "Intersection",
        }
    }
}

fn solid(parts: &[Part], invalid: &'static str) -> Result<Option<Manifold>, &'static str> {
    let mesh = deform::evaluated(parts);
    let points = deform::world(&mesh, parts)?;
    if points.is_empty() {
        return Ok(None);
    }
    if mesh.indices.is_empty() {
        return Err(invalid);
    }
    // A mirrored transform reverses winding. Measure each part independently
    // and keep the relative winding of cavity walls within the same part.
    let origin = points[0].as_dvec3();
    let mut volumes = vec![0.; parts.len()];
    let triangles = mesh.indices.as_chunks::<3>().0;
    for tri in triangles {
        let [a, b, c] = tri.map(|i| points[i as usize].as_dvec3() - origin);
        volumes[mesh.vertices[tri[0] as usize].part as usize] += a.dot(b.cross(c));
    }
    let mut indices = Vec::with_capacity(mesh.indices.len());
    for tri in triangles {
        let mut face = tri.map(|i| i as usize);
        let volume = volumes[mesh.vertices[face[0]].part as usize];
        if volume == 0. {
            return Err(invalid);
        }
        if volume < 0. {
            face.swap(1, 2);
        }
        indices.extend(face);
    }
    // Weld UV seams, including coordinates that differ only by signed zero.
    let positions: Vec<_> = points
        .iter()
        .flat_map(|p| p.to_array().map(|x| f64::from(x) + 0.))
        .collect();
    Manifold::new(&positions, &indices)
        .map(Some)
        .map_err(|_| invalid)
}

fn solve(op: BooleanOp, a: &[Part], b: &[Part]) -> Result<Option<Manifold>, &'static str> {
    let a = solid(
        a,
        "Mesh A must be a closed solid. Check winding and open edges with Mesh Analysis.",
    )?;
    background::progress(0.25);
    if background::cancelled() {
        return Err("Processing cancelled.");
    }
    let b = solid(
        b,
        "Mesh B must be a closed solid. Check winding and open edges with Mesh Analysis.",
    )?;
    background::progress(0.5);
    if background::cancelled() {
        return Err("Processing cancelled.");
    }
    // A successful Boolean may itself be empty, which is a valid operand.
    let (Some(left), Some(right)) = (&a, &b) else {
        return Ok(match op {
            BooleanOp::Difference => a,
            BooleanOp::Intersection => None,
            BooleanOp::Union => a.or(b),
        });
    };
    let operation = match op {
        BooleanOp::Difference => OpType::Subtract,
        BooleanOp::Union => OpType::Add,
        BooleanOp::Intersection => OpType::Intersect,
    };
    match compute_boolean(left, right, operation) {
        Ok(mesh) => Ok(Some(mesh)),
        // boolmesh reports a zero-face result through its manifold constructor.
        Err(err) if matches!(err.as_str(), "empty pos matrix" | "empty idx matrix") => Ok(None),
        Err(_) => {
            Err("Boolean failed. Check both meshes for self-intersections or degenerate faces.")
        }
    }
}

pub(super) fn run(id: NodeId, op: BooleanOp, a: &[Part], b: &[Part]) -> Output {
    if a.is_empty() || b.is_empty() {
        return Err("Connect two closed meshes to Mesh A and Mesh B.");
    }
    // Isolate library failures on malformed geometry in both the foreground
    // evaluator and background previews, just like reported solver errors.
    let result = std::panic::catch_unwind(|| solve(op, a, b))
        .map_err(|_| "Boolean failed. Repair the input meshes and try again.")??;
    background::progress(0.9);
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    if let Some(result) = result {
        positions = result
            .ps
            .into_iter()
            .map(|p| p.as_vec3().to_array())
            .collect();
        faces = result
            .hs
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| tri.iter().map(|edge| edge.tail as u32).collect())
            .collect();
    }
    let report = format!(
        "{} · {} vertices · {} triangles",
        op.name(),
        positions.len(),
        faces.len()
    );
    let obj = ObjMesh::generated(positions, faces, vec![], vec![], vec![])?;
    let part = Part::new(
        id,
        id,
        vec![],
        Primitive::Obj(Some(Arc::new(obj))),
        a[0].material,
    );
    Ok((vec![part], report))
}
