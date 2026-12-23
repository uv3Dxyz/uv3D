use super::*;
use crate::modeling::Correspondences;

impl Graph {
    pub fn surface_splines(&self, node: &Node) -> bool {
        matches!(node.kind, Kind::SplinesToPointPairs(_))
            && !node.inputs.iter().flatten().any(|&id| self.is_curve(id))
    }

    pub(super) fn add_alignment(&mut self, kind: Kind, selected: &[NodeId]) -> NodeId {
        let curves = matches!(kind, Kind::SplinesToPointPairs(_))
            && selected
                .iter()
                .filter_map(|&id| self.get(id))
                .find(|n| n.mesh())
                .is_some_and(|n| self.is_curve(n.id));
        let soft = matches!(kind, Kind::SoftAlignment(_));
        let mut inputs = vec![
            None;
            if soft {
                4
            } else if kind.alignment() {
                3
            } else {
                2
            }
        ];
        let nodes = || selected.iter().filter_map(|&id| self.get(id));
        for (slot, n) in nodes()
            .filter(|n| n.mesh() && self.is_curve(n.id) == curves)
            .take(2)
            .enumerate()
        {
            inputs[slot] = Some(n.id);
        }
        if kind.alignment() {
            if let Some(pairs) = nodes().find(|n| n.kind.point_pairs()) {
                inputs[2] = Some(pairs.id);
                if matches!(pairs.kind, Kind::SelectPointPairs(_)) || self.surface_splines(pairs) {
                    for (dst, src) in inputs.iter_mut().zip(&pairs.inputs) {
                        *dst = dst.or(*src);
                    }
                }
            }
            if soft {
                if let Some(rigid) = inputs[0].and_then(|id| self.get(id))
                    && matches!(rigid.kind, Kind::RigidAlignment(_))
                {
                    inputs[1] = inputs[1].or(rigid.inputs[1]);
                    inputs[2] = inputs[2].or(rigid.inputs[2]);
                }
                for &id in selected {
                    if let Some((Some(mesh), Element::Vertex)) = self.attribute_context(id)
                        && !self.is_curve(mesh)
                        && inputs[0].is_none_or(|a| self.same_topology(a, mesh))
                    {
                        inputs[0].get_or_insert(mesh);
                        inputs[3] = Some(id);
                        break;
                    }
                }
            }
        }
        self.add_branch(kind, inputs, 2, 0)
    }

    pub fn pair_scenes(&self, node: &Node) -> [Scene; 2] {
        [0, 1].map(|i| {
            node.inputs[i]
                .map(|id| self.evaluate_node(id))
                .unwrap_or_default()
        })
    }

    pub(super) fn alignment_pairs(&self, node: &Node) -> Result<Correspondences, &'static str> {
        let Some(provider) = node.inputs[2].and_then(|id| self.get(id)) else {
            return Ok(Correspondences::Guides(Vec::new()));
        };
        if matches!(provider.kind, Kind::SelectPointPairs(_)) || self.surface_splines(provider) {
            for (a, b) in node.inputs.iter().zip(&provider.inputs) {
                if !a.zip(*b).is_some_and(|(x, y)| self.same_topology(x, y)) {
                    return Err(
                        "Use the same floating and fixed meshes as the point pair node, in that order.",
                    );
                }
            }
        }
        match &provider.kind {
            // Editor settings and mirror links don't affect the solve.
            Kind::SelectPointPairs(data) => {
                Ok(Correspondences::Picks(crate::modeling::PointPairs {
                    points: data.points.clone(),
                    ..Default::default()
                }))
            }
            Kind::SplinesToPointPairs(settings) if self.surface_splines(provider) => self
                .models
                .surface_drawing(provider.id, &self.pair_scenes(provider), settings)
                .pairs
                .clone()
                .map(Correspondences::Picks),
            Kind::SplinesToPointPairs(settings) => {
                let [a, b] = self.pair_scenes(provider);
                let mut points = settings.sample(&a, &b)?;
                // Guides are in world space. Apply the same rigid transform as
                // the upstream mesh when both stages share the same guides.
                if let Some(rigid) = node.inputs[0].and_then(|id| self.get(id))
                    && matches!(rigid.kind, Kind::RigidAlignment(_))
                    && rigid.inputs[2] == Some(provider.id)
                    && let Some(m) = self.models.rigid_matrix(rigid.id)
                {
                    for [p, _] in &mut points {
                        *p = m.transform_point3(*p);
                    }
                }
                Ok(Correspondences::Guides(points))
            }
            _ => Err("Connect a point pair output."),
        }
    }
}
