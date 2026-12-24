use super::*;

// Copy only pages touched by the current stroke. Empty pages use the field
// default, so filling or clearing a million-vertex mask costs no allocation.
const PAGE: u32 = 512;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PaintField<T> {
    base: T,
    pages: Arc<BTreeMap<u32, Arc<[T]>>>,
}
impl<T: PartialEq> PartialEq for PaintField<T> {
    fn eq(&self, rhs: &Self) -> bool {
        self.base == rhs.base
            && (Arc::ptr_eq(&self.pages, &rhs.pages)
                || (self.pages.len() == rhs.pages.len()
                    && self
                        .pages
                        .iter()
                        .zip(rhs.pages.iter())
                        .all(|((i, a), (j, b))| i == j && same_buffer(a, b))))
    }
}
impl<T: Copy + Default + PartialEq> PaintField<T> {
    // Dense filters pack pages once, avoiding tree lookups per edge.
    pub fn from_values(values: &[T]) -> Self {
        let mut field = Self::default();
        if let Some(first) = values.first()
            && values.iter().all(|v| v == first)
        {
            field.base = *first;
            return field;
        }
        let pages = Arc::make_mut(&mut field.pages);
        for (page, chunk) in values.chunks(PAGE as usize).enumerate() {
            if chunk.iter().any(|v| *v != field.base) {
                let mut data = vec![field.base; PAGE as usize];
                data[..chunk.len()].copy_from_slice(chunk);
                pages.insert(page as u32, data.into());
            }
        }
        field
    }
    pub fn dense(&self, count: usize) -> Vec<T> {
        let mut result = vec![self.base; count];
        for (&page, data) in self.pages.iter() {
            let first = page as usize * PAGE as usize;
            if first < count {
                let size = data.len().min(count - first);
                result[first..first + size].copy_from_slice(&data[..size]);
            }
        }
        result
    }
    pub fn empty(&self) -> bool {
        self.pages.is_empty() && self.base == T::default()
    }
    pub fn get(&self, i: u32) -> T {
        self.pages
            .get(&(i / PAGE))
            .map_or(self.base, |v| v[(i % PAGE) as usize])
    }
    pub fn set(&mut self, i: u32, value: T) {
        if self.get(i) == value {
            return;
        }
        let page = Arc::make_mut(&mut self.pages)
            .entry(i / PAGE)
            .or_insert_with(|| vec![self.base; PAGE as usize].into());
        Arc::make_mut(page)[(i % PAGE) as usize] = value;
    }
    pub(crate) fn valid(&self, len: u32, check: impl Fn(T) -> bool) -> bool {
        check(self.base)
            && self.pages.iter().all(|(&index, p)| {
                index < len.div_ceil(PAGE)
                    && p.len() == PAGE as usize
                    && p.iter().copied().all(&check)
            })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurfacePaint {
    pub(super) key: MeshKey,
    #[serde(skip)]
    checked: TopologyCheck,
    pub mask: PaintField<f32>,
    pub colors: PaintField<[u8; 4]>,
    pub sets: PaintField<u16>,
}
impl PartialEq for SurfacePaint {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.mask == other.mask
            && self.colors == other.colors
            && self.sets == other.sets
    }
}
impl SurfacePaint {
    pub(super) fn valid(&self) -> bool {
        let Ok(shape) = self.key.shape() else {
            return false;
        };
        let (vertices, triangles) = shape.counts();
        let faces = self
            .key
            .obj
            .as_ref()
            .map_or(triangles / 2, |obj| obj.faces.len() as u32);
        self.mask.valid(vertices, |v| (0.0..=1.).contains(&v))
            && self.colors.valid(vertices, |_| true)
            && self.sets.valid(faces, |_| true)
    }
}
impl Sculpt {
    pub fn surface(&self, key: &MeshKey) -> Option<&SurfacePaint> {
        self.paint.iter().find(|p| p.checked.matches(&p.key, key))
    }
    pub fn surface_mut(&mut self, key: &MeshKey) -> &mut SurfacePaint {
        let paint = Arc::make_mut(&mut self.paint);
        if let Some(i) = paint.iter().position(|p| p.checked.matches(&p.key, key)) {
            return &mut paint[i];
        }
        paint.push(SurfacePaint {
            checked: Default::default(),
            key: key.clone(),
            mask: Default::default(),
            colors: Default::default(),
            sets: Default::default(),
        });
        paint.last_mut().unwrap()
    }
    pub fn clear_mask(&mut self) {
        for p in Arc::make_mut(&mut self.paint) {
            p.mask = Default::default();
        }
    }
    pub fn mask_all(&mut self, scene: &Scene, invert: bool) {
        for part in &scene.parts {
            let field = &mut self.surface_mut(&part.key).mask;
            if invert {
                field.base = 1. - field.base;
                for page in Arc::make_mut(&mut field.pages).values_mut() {
                    for v in Arc::make_mut(page) {
                        *v = 1. - *v;
                    }
                }
            } else {
                *field = PaintField {
                    base: 1.,
                    ..Default::default()
                };
            }
        }
    }
}
