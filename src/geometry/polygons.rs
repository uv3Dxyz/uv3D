use super::Vertex;
use glam::DVec3;
use std::ops::Range;

// Editable polygons keep the ordered boundary. A triangle is only a draw
// primitive and always maps back to one polygon for picking and overlays.
#[derive(Clone, Default)]
pub struct Polygons {
    pub corners: Vec<u32>,
    starts: Vec<usize>,
    pub triangle_faces: Vec<u32>,
    pub has_ngons: bool,
}

impl Polygons {
    pub(super) fn with_capacity(faces: usize, triangles: usize) -> Self {
        Self {
            corners: Vec::with_capacity(triangles + 2 * faces),
            starts: Vec::with_capacity(faces),
            triangle_faces: Vec::with_capacity(triangles),
            has_ngons: false,
        }
    }
    pub fn len(&self) -> usize {
        self.starts.len()
    }
    pub fn start(&self, face: usize) -> usize {
        self.starts[face]
    }
    pub fn range(&self, face: usize) -> Range<usize> {
        self.start(face)
            ..self
                .starts
                .get(face + 1)
                .copied()
                .unwrap_or(self.corners.len())
    }
    pub fn get(&self, face: usize) -> &[u32] {
        &self.corners[self.range(face)]
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &[u32]> {
        (0..self.len()).map(|i| self.get(i))
    }
    pub fn indices(&self, face: usize) -> Range<usize> {
        // A polygon of n corners contributes n - 2 triangles.
        let r = self.range(face);
        (r.start - 2 * face) * 3..(r.end - 2 * (face + 1)) * 3
    }
    pub fn push(&mut self, corners: &[u32]) {
        let face = self.len() as u32;
        self.starts.push(self.corners.len());
        self.corners.extend_from_slice(corners);
        self.triangle_faces
            .extend(std::iter::repeat_n(face, corners.len() - 2));
        self.has_ngons |= corners.len() > 4;
    }
    pub fn append(&mut self, other: &Self, offset: u32) {
        let first = self.len() as u32;
        let start = self.corners.len();
        self.starts.extend(other.starts.iter().map(|&i| i + start));
        self.corners
            .extend(other.corners.iter().map(|&v| v + offset));
        self.triangle_faces
            .extend(other.triangle_faces.iter().map(|&f| first + f));
        self.has_ngons |= other.has_ngons;
    }
}

pub(crate) fn triangulate(face: &[u32], verts: &[Vertex], out: &mut Vec<u32>) {
    let fan = |ids: &[u32], out: &mut Vec<u32>| {
        for pair in ids[1..].windows(2) {
            out.extend([ids[0], pair[0], pair[1]]);
        }
    };
    if face.len() <= 4 {
        fan(face, out);
        return;
    }

    // Ear clipping in the polygon's average plane. The cross product
    // dotted with the area normal gives the projected signed area.
    let point = |v: u32| DVec3::from(verts[v as usize].position.map(f64::from));
    let origin = point(face[0]);
    let normal = face[1..]
        .windows(2)
        .map(|p| (point(p[0]) - origin).cross(point(p[1]) - origin))
        .sum::<DVec3>();
    let turn =
        |a: u32, b: u32, c: u32| (point(b) - point(a)).cross(point(c) - point(a)).dot(normal);
    let len = face.len();
    if normal == DVec3::ZERO
        || (0..len).all(|i| turn(face[i], face[(i + 1) % len], face[(i + 2) % len]) > 0.)
    {
        fan(face, out);
        return;
    }
    let mut ring = face.to_vec();
    while ring.len() > 3 {
        let n = ring.len();
        let ear = (0..n).find(|&j| {
            let (a, b, c) = (ring[(j + n - 1) % n], ring[j], ring[(j + 1) % n]);
            turn(a, b, c) > 0.
                && !ring.iter().any(|&v| {
                    v != a
                        && v != b
                        && v != c
                        && turn(a, b, v) >= 0.
                        && turn(b, c, v) >= 0.
                        && turn(c, a, v) >= 0.
                })
        });
        // Flattened or folded geometry still needs stable draw ranges.
        let Some(j) = ear else {
            break;
        };
        out.extend([ring[(j + n - 1) % n], ring[j], ring[(j + 1) % n]]);
        ring.remove(j);
    }
    fan(&ring, out);
}
