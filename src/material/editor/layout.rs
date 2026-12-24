use super::*;

pub(super) const ROW: f32 = 80.;

pub(super) struct Card {
    pub bounds: Rect,
    pub ports: Vec<Port>,
    inputs: usize,
}

impl Card {
    pub fn point(&self, port: Port) -> Option<Pos2> {
        let (pins, y) = if port.output {
            (&self.ports[self.inputs..], self.bounds.bottom())
        } else {
            (&self.ports[..self.inputs], self.bounds.top())
        };
        let slot = pins.iter().position(|&s| s == port)?;
        let x =
            self.bounds.left() + self.bounds.width() * (slot + 1) as f32 / (pins.len() + 1) as f32;
        Some(pos2(x, y))
    }
}

impl Tree {
    pub(super) fn cards(&self, group: bool, expanded: Option<usize>) -> Vec<Card> {
        let linked: HashSet<_> = self
            .links
            .iter()
            .flat_map(|l| [(l.from, true, &l.output), (l.to, false, &l.input)])
            .collect();
        self.nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let spec = node.spec();
                let mut ports = vec![];
                let mut inputs = 0;
                for (output, list) in [(false, &spec.inputs), (true, &spec.outputs)] {
                    if group && ((index == 0 && !output) || (index == 1 && output)) {
                        continue;
                    }
                    for (slot, s) in list.iter().enumerate() {
                        let advanced = node.id == PRINCIPLED && !output && slot >= 7;
                        if s.key != "__extend__"
                            && ((node.visible(slot, output) && !advanced)
                                || expanded == Some(index)
                                || linked.contains(&(index, output, &s.key)))
                        {
                            ports.push(Port {
                                node: index,
                                output,
                                slot,
                            });
                        }
                    }
                    if !output {
                        inputs = ports.len();
                    }
                }
                // Keep each hit area separate even on expanded multi-input shaders.
                let count = inputs.max(ports.len() - inputs);
                let name_width = (spec.name.chars().count() as f32 * 7.5 + 60.).clamp(180., 290.);
                let width = name_width.max(24. * (count + 1) as f32);
                Card {
                    bounds: Rect::from_center_size(node.position.into(), vec2(width, 36.)),
                    ports,
                    inputs,
                }
            })
            .collect()
    }

    /// Work backwards from the outputs so short branches meet long ones at
    /// the right level. Within a level, preserve the previous branch order.
    pub(in crate::material) fn arrange(&mut self, order_axis: usize) {
        let cards = self.cards(false, None);
        let mut sources = vec![vec![]; self.nodes.len()];
        let mut outgoing = vec![0; self.nodes.len()];
        for link in &self.links {
            sources[link.to].push(link.from);
            outgoing[link.from] += 1;
        }
        let mut ready: Vec<_> = (0..self.nodes.len())
            .filter(|&i| outgoing[i] == 0)
            .collect();
        let mut row = 0;
        while !ready.is_empty() {
            ready.sort_by(|&a, &b| {
                self.nodes[a].position[order_axis].total_cmp(&self.nodes[b].position[order_axis])
            });
            let span = |i: usize| (cards[i].bounds.width() / 40.).ceil() * 40. + 40.;
            let mut x = -ready.iter().map(|&i| span(i)).sum::<f32>() * 0.5;
            for i in std::mem::take(&mut ready) {
                self.nodes[i].position = [x + span(i) * 0.5, -(row as f32) * ROW];
                x += span(i);
                for &src in &sources[i] {
                    outgoing[src] -= 1;
                    if outgoing[src] == 0 {
                        ready.push(src);
                    }
                }
            }
            row += 1;
        }
    }

    pub(super) fn spare_position(&self, anchor: Option<usize>, below: bool, pair: bool) -> Vec2 {
        let direction = if below { 1. } else { -1. };
        let mut at = anchor
            .and_then(|i| self.nodes.get(i))
            .map_or(Vec2::ZERO, |n| {
                Vec2::from(n.position) + vec2(0., direction * ROW)
            });
        if pair && !below {
            at.y -= 2. * ROW;
        }
        let cards = self.cards(false, None);
        while cards.iter().any(|c| {
            let r = Rect::from_center_size(at.to_pos2(), vec2(300., 60.));
            c.bounds.intersects(r) || (pair && c.bounds.intersects(r.translate(vec2(0., 2. * ROW))))
        }) {
            at.y += direction * ROW;
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_socket_uses_the_vertical_node_edges() {
        let entries = catalog();
        assert_eq!(CATALOG.len(), 140);
        for spec in CATALOG.iter() {
            assert!(
                entries
                    .iter()
                    .any(|e| e.spec.id == spec.id && e.preset.is_none())
            );
            let tree = Tree {
                nodes: vec![Shader::new(&spec.id, [60., 80.])],
                links: vec![],
            };
            let card = tree.cards(false, Some(0)).pop().unwrap();
            for (output, list) in [(false, &spec.inputs), (true, &spec.outputs)] {
                let mut x = card.bounds.left();
                for (slot, s) in list.iter().enumerate() {
                    let pos = card.point(Port {
                        node: 0,
                        output,
                        slot,
                    });
                    if s.key == "__extend__" {
                        assert!(pos.is_none());
                        continue;
                    }
                    let p = pos.unwrap();
                    assert_eq!(
                        p.y,
                        if output {
                            card.bounds.bottom()
                        } else {
                            card.bounds.top()
                        }
                    );
                    assert!(
                        p.x - x > 18. && p.x < card.bounds.right(),
                        "{} · {}",
                        spec.id,
                        s.key
                    );
                    x = p.x;
                }
            }
        }
    }

    #[test]
    fn legacy_graphs_and_groups_migrate_once_without_rewiring() {
        let mut tree = Tree::new(Material::default());
        tree.nodes[1].position = [335., 0.];
        tree.nodes.push(Shader::new("ShaderNodeGroup", [-320., 0.]));
        tree.nodes
            .push(Shader::new("ShaderNodeTexNoise", [-320., 340.]));
        tree.wire(Link {
            from: 2,
            to: 0,
            output: "Result".into(),
            input: "Base Color".into(),
        })
        .unwrap();
        tree.wire(Link {
            from: 3,
            to: 0,
            output: "Fac".into(),
            input: "Roughness".into(),
        })
        .unwrap();
        let mut legacy = serde_json::to_value(&tree).unwrap();
        legacy.as_object_mut().unwrap().remove("vertical");
        let group = &mut legacy["nodes"][2]["group"];
        group.as_object_mut().unwrap().remove("vertical");
        group["nodes"][1]["position"] = json!([560., 0.]);
        let mut migrated: Tree = serde_json::from_value(legacy).unwrap();
        assert_eq!(migrated.links, tree.links);
        let group = migrated.nodes[2].group.as_ref().unwrap();
        for graph in [&migrated, group.as_ref()] {
            for link in &graph.links {
                assert!(graph.nodes[link.from].position[1] < graph.nodes[link.to].position[1]);
            }
        }
        let cards = migrated.cards(false, None);
        assert!(cards[2].bounds.right() < cards[3].bounds.left());
        migrated.nodes[2].position = [230., -640.];
        let saved = serde_json::to_value(&migrated).unwrap();
        assert_eq!(serde_json::from_value::<Tree>(saved).unwrap(), migrated);
    }
}
