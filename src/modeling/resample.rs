//! Bind destinations to source elements in world space. Bindings contain
//! indices and weights only and can be reused for another field or pose.
use super::*;
use crate::viewport::ranges;
use deform::ResultOf;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Sampling {
    #[default]
    Surface,
    Nearest,
    Index,
}
impl Sampling {
    pub const ALL: [Self; 3] = [Self::Surface, Self::Nearest, Self::Index];
    pub fn name(self) -> &'static str {
        match self {
            Self::Surface => "Closest surface",
            Self::Nearest => "Nearest element",
            Self::Index => "By index",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferAttributes {
    pub sampling: Sampling,
    pub distance: f32,
}

impl TransferAttributes {
    pub fn valid(self) -> bool {
        (0.0..=1e9).contains(&self.distance)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferMorphs {
    pub sampling: Sampling,
    pub distance: f32,
    pub strength: f32,
    pub rotate_offset: bool,
}

impl Default for TransferMorphs {
    fn default() -> Self {
        Self {
            sampling: Sampling::Surface,
            distance: 0.,
            strength: 1.,
            rotate_offset: true,
        }
    }
}
impl TransferMorphs {
    pub fn valid(self) -> bool {
        (-10.0..=10.).contains(&self.strength) && (0.0..=1e9).contains(&self.distance)
    }
}

#[derive(Debug)]
struct Sample {
    anchor: Anchor,
    distance: f32,
}

fn centers(mesh: &Mesh, points: &[Vec3], domain: Element) -> Vec<Vec3> {
    match domain {
        Element::Vertex => points.to_vec(),
        Element::Edge => mesh
            .edges
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[a, b]| points[a as usize].midpoint(points[b as usize]))
            .collect(),
        Element::Face => mesh
            .faces
            .iter()
            .map(|face| face.iter().map(|&i| points[i as usize]).sum::<Vec3>() / face.len() as f32)
            .collect(),
    }
}

fn bind(
    mesh: &Mesh,
    points: &[Vec3],
    queries: &[Vec3],
    sampling: Sampling,
    domain: Element,
) -> ResultOf<Vec<Sample>> {
    let single = |i: usize, distance| Sample {
        anchor: Anchor::vertex(i as u32),
        distance,
    };
    if sampling == Sampling::Surface {
        if domain == Element::Edge {
            let edges = mesh.edges.as_chunks::<2>().0;
            if edges.is_empty() {
                return Err("The source has no edges.");
            }
            let tree = spatial::Tree::new(edges.len(), |i| edges[i].map(|v| points[v as usize]));
            return queries
                .iter()
                .map(|&p| {
                    tree.nearest(p, |i| {
                        let [a, b] = edges[i].map(|v| points[v as usize]);
                        let e = b - a;
                        let t = (e.dot(p - a) / e.length_squared().max(f32::MIN_POSITIVE))
                            .clamp(0., 1.);
                        let d = p.distance_squared(a + t * e);
                        Some((d, d))
                    })
                    .map(|(i, d)| single(i, d.sqrt()))
                    .ok_or("No matching edge.")
                })
                .collect();
        }
        let surface = alignment::Surface::new((mesh, points));
        return queries
            .iter()
            .map(|&p| {
                let (anchor, q) = surface.nearest(p)?;
                let distance = q.distance(p);
                if domain == Element::Face {
                    let t = anchor.triangle.ok_or("The source has no usable faces.")?;
                    Ok(single(
                        mesh.faces.triangle_faces[t as usize] as usize,
                        distance,
                    ))
                } else {
                    Ok(Sample { anchor, distance })
                }
            })
            .collect();
    }
    let source = centers(mesh, points, domain);
    if source.is_empty() {
        return Err("The source has no elements on this domain.");
    }
    if sampling == Sampling::Index {
        if source.len() != queries.len() {
            return Err("By index requires equal element counts.");
        }
        return Ok(queries
            .iter()
            .enumerate()
            .map(|(i, &p)| single(i, p.distance(source[i])))
            .collect());
    }
    let tree = spatial::Tree::new(source.len(), |i| [source[i]]);
    queries
        .iter()
        .map(|&p| {
            tree.nearest(p, |i| {
                let d = p.distance_squared(source[i]);
                Some((d, d))
            })
            .map(|(i, d)| single(i, d.sqrt()))
            .ok_or("No matching element.")
        })
        .collect()
}

pub(super) struct MorphBinding {
    positions: Vec<Vec3>,
    samples: Vec<Sample>,
}
impl MorphBinding {
    pub fn new(
        source: &Mesh,
        rest: &[Vec3],
        positions: Vec<Vec3>,
        s: TransferMorphs,
    ) -> ResultOf<Self> {
        let samples = bind(source, rest, &positions, s.sampling, Element::Vertex)?;
        Ok(Self { positions, samples })
    }

    pub fn point(
        &self,
        i: usize,
        base: &[Vec3],
        morph: &[Vec3],
        settings: TransferMorphs,
        influence: f32,
    ) -> ResultOf<Option<Vec3>> {
        let sample = &self.samples[i];
        if settings.distance > 0. && sample.distance > settings.distance {
            return Ok(None);
        }
        let anchor = sample.anchor;
        let p = self.positions[i];
        let mut delta = anchor
            .position(|v| Some(morph[v as usize] - base[v as usize]))
            .unwrap();
        // Keep the receiver's own shape. An offset from the source surface
        // should turn with a bent limb instead of staying in world axes.
        if settings.rotate_offset && anchor.triangle.is_some() && sample.distance > 0. {
            let frame = |points: &[Vec3]| {
                let [a, b, c] = anchor.indices.map(|j| points[j as usize]);
                let x = (b - a).try_normalize()?;
                let z = x.cross(c - a).try_normalize()?;
                Some(glam::Mat3::from_cols(x, z.cross(x), z))
            };
            if let (Some(a), Some(b)) = (frame(base), frame(morph)) {
                let offset = p - anchor.position(|j| Some(base[j as usize])).unwrap();
                delta += b * (a.transpose() * offset) - offset;
            }
        }
        let q = p + delta * (influence * settings.strength);
        Ok((p != q).then_some(q))
    }
}

pub(super) struct FieldMap {
    source: Vec<Part>,
    destination: Vec<Part>,
    mesh: Arc<Mesh>,
    sampling: Sampling,
    samples: Vec<Sample>,
}
impl std::fmt::Debug for FieldMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldMap")
            .field("samples", &self.samples.len())
            .finish_non_exhaustive()
    }
}

impl ModelCache {
    pub(crate) fn resample(
        &self,
        id: NodeId,
        source_id: NodeId,
        s: TransferAttributes,
        source: &Scene,
        dest: &Scene,
        data: &Attribute,
    ) -> ResultOf<Attribute> {
        let domain = data.domain;
        let mut maps = self.resampling.borrow_mut();
        let key = (id, source_id, domain);
        if maps.get(&key).is_none_or(|m| {
            m.sampling != s.sampling
                || !same_geometry(&source.parts, &m.source)
                || !same_geometry(&dest.parts, &m.destination)
        }) {
            if source.parts.is_empty() || dest.parts.is_empty() {
                return Err("Connect a destination mesh and a source attribute.");
            }
            let a = deform::evaluated(&source.parts);
            let b = deform::evaluated(&dest.parts);
            let queries = centers(&b, &deform::world(&b, &dest.parts)?, domain);
            let samples = bind(
                &a,
                &deform::world(&a, &source.parts)?,
                &queries,
                s.sampling,
                domain,
            )?;
            maps.insert(
                key,
                FieldMap {
                    source: source.parts.clone(),
                    destination: dest.parts.clone(),
                    mesh: b,
                    sampling: s.sampling,
                    samples,
                },
            );
        }
        let map = &maps[&key];
        let mut values = Vec::new();
        for r in ranges(source) {
            for i in 0..r.len(domain) {
                values.push(data.field(&r.part.key, i as u32));
            }
        }
        let mut output = data.empty_like(domain);
        let mut samples = map.samples.iter();
        for r in ranges(dest) {
            let entries = (0..r.len(domain) as u32).filter_map(|i| {
                let sample = samples.next()?;
                if s.distance > 0. && sample.distance > s.distance {
                    return None;
                }
                let a = sample.anchor;
                let v = if a.triangle.is_none() {
                    values[a.indices[0] as usize].clone()
                } else {
                    let terms = std::array::from_fn::<_, 3, _>(|k| {
                        (values[a.indices[k] as usize].clone(), a.weights[k])
                    });
                    data.interpolate(&terms)
                };
                Some((i, v))
            });
            if let Some(part) = SelectionPart::from_field(r, &map.mesh, &output, entries) {
                output.parts.insert(r.part.key.clone(), part);
            }
        }
        Ok(output)
    }
}
