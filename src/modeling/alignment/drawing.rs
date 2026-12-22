//! Surface guides keep just their control anchors in the project. Build the
//! picking index once per evaluated mesh and share the sampled paths between
//! the viewport, inspector and downstream alignment nodes.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SurfaceSpline {
    pub points: Vec<Anchor>,
    pub closed: bool,
}

impl SurfaceSpline {
    pub fn insert(&mut self, i: usize, a: Anchor) -> bool {
        if i > self.points.len() || self.points.len() >= MAX_PAIRS {
            return false;
        }
        self.points.insert(i, a);
        true
    }

    pub fn valid(&self) -> bool {
        (!self.closed || self.points.len() >= 3)
            && self.points.len() <= MAX_PAIRS
            && self
                .points
                .iter()
                .all(|p| p.triangle.is_some() && p.valid())
    }

    pub fn push(&mut self, a: Anchor) {
        if self.points.len() < MAX_PAIRS && self.points.last() != Some(&a) {
            self.points.push(a);
        }
    }
}

pub struct DrawSurface {
    index: soft::Surface<Vec<Vec3>>,
    pub mesh: Arc<Mesh>,
}

impl std::fmt::Debug for DrawSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawSurface")
            .field("triangles", &self.index.triangles.len())
            .finish_non_exhaustive()
    }
}

impl DrawSurface {
    fn new(parts: &[Part]) -> ResultOf<Self> {
        let mesh = deform::evaluated(parts);
        if mesh.indices.is_empty() {
            return Err("Connect a mesh with faces to each input.");
        }
        let positions = deform::world(&mesh, parts)?;
        let index = soft::Surface::new((&mesh, positions));
        if index.triangles.is_empty() {
            return Err("Drawing needs non-degenerate triangles.");
        }
        Ok(Self { index, mesh })
    }

    pub fn position(&self, a: Anchor) -> Option<Vec3> {
        if !a.matches(&self.mesh) {
            return None;
        }
        a.resolve(&self.index.positions).ok()
    }

    pub fn hit(&self, origin: Vec3, axis: Vec3) -> Option<Anchor> {
        let (i, uv) = self.index.tree.ray(origin, axis, |i| {
            let tri = self.index.triangles[i]
                .1
                .map(|j| self.index.positions[j as usize]);
            spatial::ray_triangle(tri, origin, axis)
        })?;
        let (id, indices) = self.index.triangles[i];
        Some(Anchor::on_face(id, indices, uv))
    }

    // Subdivide each cubic on the mesh. Moving the two inner handles with
    // the projected midpoint keeps a curved span from cutting through a fold.
    fn subdivide(&self, [a, b, c, d]: [Vec3; 4], depth: u8, out: &mut Vec<Vec3>) -> ResultOf<()> {
        if depth == 0 {
            out.push(d);
            return Ok(());
        }
        let (ab, bc, cd) = (a.midpoint(b), b.midpoint(c), c.midpoint(d));
        let (left, right) = (ab.midpoint(bc), bc.midpoint(cd));
        let middle = left.midpoint(right);
        let (_, on_surface) = self.index.nearest(middle)?;
        let shift = on_surface - middle;
        self.subdivide([a, ab, left + shift, on_surface], depth - 1, out)?;
        self.subdivide([on_surface, right + shift, cd, d], depth - 1, out)
    }

    fn trace(&self, spline: &SurfaceSpline) -> ResultOf<Vec<Vec3>> {
        let controls = spline
            .points
            .iter()
            .map(|&a| {
                self.position(a)
                    .ok_or("Mesh topology changed. Redraw the affected spline pair.")
            })
            .collect::<ResultOf<Vec<_>>>()?;
        let n = controls.len();
        if n < 2 {
            return Ok(controls);
        }
        let mut path = vec![controls[0]];
        // Chord-length tangents keep short freehand spans from overshooting.
        let tangent = |i: usize| {
            if !spline.closed && i == 0 {
                return (controls[1] - controls[0]).normalize_or_zero();
            }
            if !spline.closed && i == n - 1 {
                return (controls[n - 1] - controls[n - 2]).normalize_or_zero();
            }
            let prev = controls[(i + n - 1) % n];
            let next = controls[(i + 1) % n];
            ((controls[i] - prev).normalize_or_zero() + (next - controls[i]).normalize_or_zero())
                * 0.5
        };
        for i in 0..n - usize::from(!spline.closed) {
            let j = (i + 1) % n;
            let (a, b) = (controls[i], controls[j]);
            let size = a.distance(b) / 3.;
            self.subdivide(
                [a, a + tangent(i) * size, b - tangent(j) * size, b],
                4,
                &mut path,
            )?;
        }
        Ok(path)
    }
}

type CachedSurface = (Vec<Part>, ResultOf<Arc<DrawSurface>>);

#[derive(Debug, Default)]
pub(in crate::modeling) struct DrawingCache {
    surfaces: [Option<CachedSurface>; 2],
    result: Option<(SplinePairs, Arc<Drawing>)>,
}

#[derive(Debug)]
pub struct Drawing {
    pub paths: Vec<[Vec<Vec3>; 2]>,
    pub pairs: ResultOf<PointPairs>,
}

impl Drawing {
    fn new(settings: &SplinePairs, surfaces: &[ResultOf<Arc<DrawSurface>>; 2]) -> Self {
        // Keep showing the completed side while its partner is being drawn.
        let mut paths = Vec::with_capacity(settings.drawn.len());
        let mut error = surfaces.iter().find_map(|s| s.as_ref().err().copied());
        for pair in &settings.drawn {
            paths.push(std::array::from_fn(|side| {
                let Ok(surface) = &surfaces[side] else {
                    return Vec::new();
                };
                surface.trace(&pair[side]).unwrap_or_else(|message| {
                    error.get_or_insert(message);
                    Vec::new()
                })
            }));
        }
        let pairs = match error {
            Some(message) => Err(message),
            None => Self::sample(settings, surfaces, &paths),
        };
        Self { paths, pairs }
    }

    fn sample(
        settings: &SplinePairs,
        surfaces: &[ResultOf<Arc<DrawSurface>>; 2],
        paths: &[[Vec<Vec3>; 2]],
    ) -> ResultOf<PointPairs> {
        if settings.drawn.len() * settings.samples as usize > MAX_PAIRS {
            return Err("Reduce the number of samples or spline pairs.");
        }
        if settings.drawn.is_empty() {
            return Err("Draw a matching spline on each mesh.");
        }
        let mut pairs = PointPairs::default();
        for (pair, lines) in settings.drawn.iter().zip(paths) {
            if lines.iter().any(|line| line.len() < 2) {
                return Err("Add at least two points to each side of every spline pair.");
            }
            if pair[0].closed != pair[1].closed {
                return Err("Both splines in each pair must be open or both closed.");
            }
            for side in 0..2 {
                let surface = surfaces[side].as_ref().map_err(|&e| e)?;
                let spline = &pair[side];
                let sample = arc_sampler(&lines[side])?;
                for i in 0..settings.samples as usize {
                    let t = settings.fraction(i, side, spline.closed);
                    let anchor = if t == 0. {
                        spline.points[0]
                    } else if t == 1. {
                        *spline.points.last().unwrap()
                    } else {
                        surface.index.nearest(sample(t))?.0
                    };
                    pairs.points[side].push(anchor);
                }
            }
        }
        Ok(pairs)
    }
}

impl ModelCache {
    pub(crate) fn draw_surfaces(
        &self,
        id: NodeId,
        scenes: &[Scene; 2],
    ) -> [ResultOf<Arc<DrawSurface>>; 2] {
        let mut caches = self.drawings.borrow_mut();
        let cache = caches.entry(id).or_default();
        std::array::from_fn(|side| {
            let parts = &scenes[side].parts;
            let entry = &mut cache.surfaces[side];
            if entry
                .as_ref()
                .is_none_or(|(old, _)| !same_geometry(old, parts))
            {
                *entry = Some((parts.clone(), DrawSurface::new(parts).map(Arc::new)));
                cache.result = None;
            }
            entry.as_ref().unwrap().1.clone()
        })
    }

    pub(crate) fn surface_drawing(
        &self,
        id: NodeId,
        scenes: &[Scene; 2],
        settings: &SplinePairs,
    ) -> Arc<Drawing> {
        let surfaces = self.draw_surfaces(id, scenes);
        let mut caches = self.drawings.borrow_mut();
        let cache = caches.get_mut(&id).unwrap();
        if let Some((prev, drawing)) = &cache.result
            && prev == settings
        {
            return drawing.clone();
        }
        let drawing = Arc::new(Drawing::new(settings, &surfaces));
        cache.result = Some((settings.clone(), drawing.clone()));
        drawing
    }
}
