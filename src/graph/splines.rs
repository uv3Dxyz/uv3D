use super::*;
use crate::geometry::splines::ControlEdit;

impl SelectionPart {
    // Broadcast one spline value to its controls for the transform and display
    // paths. Both arrays share storage, just like a vertex-domain mask.
    fn uniform_spline(&mut self, count: u32) {
        let value = self.entries().next().map_or(1., |(_, w)| w);
        self.payload = self.payload.remap(std::iter::repeat_n(0, count as usize));
        self.elements = (0..count).collect();
        self.vertices = self.elements.clone();
        self.values = if value == 1. {
            Arc::default()
        } else {
            vec![value; count as usize].into()
        };
        self.weights = self.values.clone();
        self.islands = Arc::default();
    }

    fn remap_points(&mut self, edit: ControlEdit) {
        self.payload = self.payload.remap(
            self.elements
                .iter()
                .enumerate()
                .filter_map(|(i, &old)| edit.remap(old).map(|_| i)),
        );
        let mut elements = Vec::new();
        let mut values = Vec::new();
        for (old, value) in self.entries() {
            if let Some(new) = edit.remap(old) {
                elements.push(new);
                if !self.values.is_empty() {
                    values.push(value);
                }
            }
        }
        self.elements = elements.into();
        self.vertices = self.elements.clone();
        self.values = values.into();
        self.weights = self.values.clone();
        self.islands = self
            .islands
            .iter()
            .filter_map(|island| {
                let vertices: Arc<[_]> = island
                    .vertices
                    .iter()
                    .filter_map(|&v| edit.remap(v))
                    .collect();
                (!vertices.is_empty()).then_some(Island {
                    vertices,
                    offset: island.offset,
                })
            })
            .collect();
    }
}

impl Attribute {
    // Sample all components with the spline's basis. Keep original IDs for
    // nearest/majority and combine rotations only after finding the weights.
    pub(crate) fn sample_spline(&self, key: &MeshKey, s: &Spline) -> Vec<Value> {
        let n = s.points.len();
        if n < 2 {
            return vec![];
        }
        if self.legacy_weights() {
            return s
                .sample_field((0..n as u32).map(|i| self.field(key, i).scalar()))
                .into_iter()
                .map(|w| {
                    if self.data_type == AttributeType::Boolean {
                        Value::Number(f64::from(w >= 0.5))
                    } else {
                        Value::from(w.clamp(0., 1.))
                    }
                })
                .collect();
        }
        let controls = (0..n as u32)
            .map(|i| self.field(key, i))
            .collect::<Vec<_>>();
        if s.kind == SplineType::Polyline {
            let mut out = controls;
            if s.cyclic {
                out.push(out[0].clone());
            }
            return out;
        }
        let p = if s.kind == SplineType::Bezier {
            1
        } else {
            s.degree as usize
        };
        let steps = s.resolution as usize;
        let spans = if s.cyclic { n } else { n - p };
        let knot = |i: usize| if s.cyclic { i } else { i.clamp(p, n) } as f32;
        let mut path = Vec::with_capacity(spans * steps + 1);
        let mut basis = vec![0.; p + 1];
        let mut samples = Vec::with_capacity(p + 1);
        for span in 0..spans {
            for step in 0..steps {
                let u = (span + p) as f32 + step as f32 / steps as f32;
                basis.fill(0.);
                basis[p] = 1.;
                // Run de Boor's linear combinations backwards to recover
                // the contribution of every local control point.
                for r in (1..=p).rev() {
                    for i in r..=p {
                        let lo = knot(span + i);
                        let hi = knot(span + i + 1 + p - r);
                        let t = (u - lo) / (hi - lo);
                        basis[i - 1] += basis[i] * (1. - t);
                        basis[i] *= t;
                    }
                }
                samples.clear();
                for (i, &w) in basis.iter().enumerate() {
                    let k = (span + i) % n;
                    let w = if s.kind == SplineType::Nurbs {
                        w * s.points[k].weight
                    } else {
                        w
                    };
                    if w > 0. {
                        samples.push((controls[k].clone(), w));
                    }
                }
                path.push(self.interpolate(&samples));
            }
        }
        path.push(if s.cyclic {
            path[0].clone()
        } else {
            controls[n - 1].clone()
        });
        path
    }

    pub fn select_splines(&mut self, scene: &Scene) {
        for p in &scene.parts {
            if let Some(part) = self.parts.get_mut(&p.key) {
                part.uniform_spline(p.shape.counts().0);
            }
        }
    }
}

impl Graph {
    // An inserted point starts at the field default. Existing control points
    // retain their values and spline-wide fields cover the new point as well.
    pub fn edit_controls(&mut self, source: NodeId, slot: Option<usize>, edit: ControlEdit) {
        let data = match &self.get(source).unwrap().kind {
            Kind::Spline(s) => Some(s),
            Kind::Curve(c) => c
                .splines
                .iter()
                .find(|(i, _)| Some(*i) == slot)
                .map(|(_, s)| s),
            _ => return,
        };
        let topology = data.map(|s| {
            let Primitive::Obj(Some(cage)) = self.splines.controls(source, slot, s) else {
                unreachable!()
            };
            cage.topology.clone()
        });
        if topology.is_none() {
            self.splines.remove(source);
        }
        for node in &mut self.nodes {
            let external = if let Kind::CurveAttribute(domain, attribute) = &mut node.kind {
                Some((*domain, attribute))
            } else {
                None
            };
            for (domain, attribute) in external.into_iter().chain(
                node.baked
                    .iter_mut()
                    .filter_map(|field| field.curve_domain.map(|d| (d, &mut field.data))),
            ) {
                let matches = |key: &MeshKey| {
                    key.source == source && slot.is_none_or(|slot| key.slots.last() == Some(&slot))
                };
                if !attribute.parts.keys().any(matches) {
                    continue;
                }
                for (mut key, mut part) in std::mem::take(&mut attribute.parts) {
                    if matches(&key) {
                        let Some(t) = &topology else { continue };
                        match domain {
                            CurveDomain::Point => part.remap_points(edit),
                            CurveDomain::Spline => part.uniform_spline(t.vertices),
                        }
                        if part.elements.is_empty() {
                            continue;
                        }
                        key.obj = Some(t.clone());
                    }
                    attribute.parts.insert(key, part);
                }
            }
        }
    }
}
