//! Proportional editing uses the evaluated geometry at the start of a gesture.
//! Changing the radius or falloff only rebuilds the sparse transform mask.
use super::{
    objects::Objects,
    operation::{Operation, Target},
    pick::View,
    ranges,
};
use crate::keymap::Action as Shortcut;
use crate::{
    geometry::Mesh,
    graph::{Attribute, AttributeType, Element, Graph, Island, Kind, NodeId, Scene, SelectionPart},
    modeling::PointTree,
    ui::*,
};
use eframe::egui::*;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) enum Falloff {
    #[default]
    Smooth,
    Sphere,
    Root,
    InverseSquare,
    Sharp,
    Linear,
    Constant,
    Random,
}

impl Falloff {
    const ALL: [Self; 8] = [
        Self::Smooth,
        Self::Sphere,
        Self::Root,
        Self::InverseSquare,
        Self::Sharp,
        Self::Linear,
        Self::Constant,
        Self::Random,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Smooth => "Smooth",
            Self::Sphere => "Sphere",
            Self::Root => "Root",
            Self::InverseSquare => "Inverse Square",
            Self::Sharp => "Sharp",
            Self::Linear => "Linear",
            Self::Constant => "Constant",
            Self::Random => "Random",
        }
    }

    fn sample(self, x: f32, index: usize) -> f32 {
        if x <= 0. {
            return 1.;
        }
        if x >= 1. {
            return 0.;
        }
        let t = 1. - x;
        match self {
            Self::Smooth => t * t * (3. - 2. * t),
            Self::Sphere => (1. - x * x).sqrt(),
            Self::Root => t.sqrt(),
            Self::InverseSquare => 1. - x * x,
            Self::Sharp => t * t,
            Self::Linear => t,
            Self::Constant => 1.,
            Self::Random => {
                // Stable per vertex, including while scrubbing the radius.
                let bits = (index as u32 + 1).wrapping_mul(0x9e37_79b9);
                t * (bits ^ bits.rotate_left(13)) as f32 / u32::MAX as f32
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) enum Distance {
    #[default]
    Spatial,
    Connected,
    Projected,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Proportional {
    pub enabled: bool,
    pub objects: bool,
    pub radius: f32,
    pub distance: Distance,
    pub falloff: Falloff,
}

impl Default for Proportional {
    fn default() -> Self {
        Self {
            enabled: false,
            objects: false,
            radius: 1.,
            distance: Distance::Spatial,
            falloff: Falloff::Smooth,
        }
    }
}

impl Proportional {
    pub(super) const RANGE: std::ops::RangeInclusive<f32> = 0.0001..=1_000_000.;

    pub(super) fn active(self, edit: bool) -> bool {
        if edit { self.enabled } else { self.objects }
    }

    fn toggle(&mut self, edit: bool) {
        if edit {
            self.enabled ^= true
        } else {
            self.objects ^= true
        }
    }

    pub(super) fn shortcut(
        &mut self,
        keys: &crate::keymap::Keymap,
        event: &Event,
        edit: bool,
    ) -> bool {
        self.command(|a| keys.event(a, event), edit)
    }

    pub(super) fn command(&mut self, matches: impl Fn(Shortcut) -> bool, edit: bool) -> bool {
        if matches(Shortcut::Proportional) {
            self.toggle(edit);
        } else if edit && matches(Shortcut::Connected) {
            self.distance = if self.distance == Distance::Connected {
                Distance::Spatial
            } else {
                Distance::Connected
            };
            self.enabled = true;
        } else if matches(Shortcut::CycleFalloff) {
            let current = Falloff::ALL
                .iter()
                .position(|&f| f == self.falloff)
                .unwrap();
            self.falloff = Falloff::ALL[(current + 1) % Falloff::ALL.len()];
        } else {
            return false;
        }
        true
    }

    pub(super) fn resize(&mut self, events: &[Event]) {
        for event in events {
            let steps = match event {
                Event::MouseWheel { delta, unit, .. } if delta.y != 0. => match unit {
                    MouseWheelUnit::Point => (-delta.y / 40.).clamp(-4., 4.),
                    MouseWheelUnit::Line => -delta.y,
                    MouseWheelUnit::Page => -delta.y.signum(),
                },
                Event::Key {
                    key: Key::PageUp,
                    pressed: true,
                    ..
                } => 1.,
                Event::Key {
                    key: Key::PageDown,
                    pressed: true,
                    ..
                } => -1.,
                _ => continue,
            };
            self.radius = (self.radius * 1.15_f32.powf(steps))
                .clamp(*Self::RANGE.start(), *Self::RANGE.end());
        }
    }

    pub(super) fn menu(&mut self, ui: &Ui, at: Pos2, edit: bool) {
        if tool(
            ui,
            at,
            Icon::Proportional,
            "Proportional Editing  (O)",
            self.active(edit),
        )
        .clicked()
        {
            self.toggle(edit);
        }
        super::controls::dropdown(ui, at, "Proportional Editing options").show(|ui| {
            ui.set_min_width(210.);
            ui.strong("Proportional Editing");
            ui.horizontal(|ui| {
                ui.add_sized([72., 24.], Label::new("Radius"));
                let (_, r) = ui.allocate_space(vec2(124., 24.));
                let mut fields = Parameters::begin(ui);
                fields.number(ui, r, &mut self.radius, 1., Self::RANGE, (0.025, 4, " m"));
                fields.finish(ui);
            });
            if edit {
                for (mode, label, tip) in [
                    (
                        Distance::Connected,
                        "Connected Only",
                        "Follow visible edges from the selection  (Alt+O)",
                    ),
                    (
                        Distance::Projected,
                        "Projected from View",
                        "Measure in the view plane, ignoring depth",
                    ),
                ] {
                    let mut on = self.distance == mode;
                    if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                        self.distance = if on { mode } else { Distance::Spatial };
                    }
                }
            } else {
                ui.weak("Affects nearby visible objects.");
            }
            ui.separator();
            ui.strong("Falloff");
            for f in Falloff::ALL {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.falloff, f, f.name());
                    let r = Rect::from_center_size(
                        ui.max_rect().right_center() - vec2(29., 0.),
                        vec2(46., 14.),
                    );
                    let points = (0..=24)
                        .map(|i| {
                            let x = i as f32 / 24.;
                            r.left_bottom() + vec2(x * r.width(), -r.height() * f.sample(x, i))
                        })
                        .collect();
                    ui.painter().line(
                        points,
                        Stroke::new(1.4, if self.falloff == f { PURPLE } else { MUTED }),
                    );
                });
            }
            ui.separator();
            ui.weak("Shift+O cycles falloff. Scroll during\na transform to adjust the radius.");
        });
    }

    pub(super) fn draw(self, p: &Painter, view: &View, position: Vec3, edit: bool) {
        let scale = view.scale_at(position);
        let at = view.screen(position);
        let radius = self.radius / scale;
        if scale > 0.
            && at.is_finite()
            && radius < at.distance(view.rect.center()) + view.rect.size().length()
        {
            p.circle_stroke(at, radius, Stroke::new(3., Color32::from_black_alpha(125)));
            p.circle_stroke(
                at,
                radius,
                Stroke::new(1.4, Color32::from_rgb(207, 189, 255)),
            );
        }
        let mode = match (edit, self.distance) {
            (true, Distance::Connected) => "  ·  Connected",
            (true, Distance::Projected) => "  ·  Projected",
            _ => "",
        };
        let text = format!(
            "{}{}  ·  Radius {:.4} m  ·  Wheel",
            self.falloff.name(),
            mode,
            self.radius
        );
        let galley = p.layout_no_wrap(text, FontId::proportional(13.), PURPLE);
        let rect = Rect::from_center_size(
            view.rect.center_bottom() - vec2(0., 87.),
            galley.size() + vec2(20., 9.),
        );
        p.rect_filled(rect, 5, BAR);
        p.galley(rect.center() - galley.size() * 0.5, galley, PURPLE);
    }
}

#[derive(Clone, Copy)]
struct Sample {
    distance: f32,
    island: usize,
}

struct Field {
    samples: Vec<Sample>,
    offsets: Vec<Vec3>,
}

impl Field {
    fn new(
        scene: &Scene,
        mesh: &Mesh,
        id: NodeId,
        selection: &Attribute,
        mode: Distance,
        view: &View,
    ) -> Self {
        let mut samples = vec![
            Sample {
                distance: f32::INFINITY,
                island: 0
            };
            mesh.vertices.len()
        ];
        let mut seeds = Vec::new();
        let mut offsets = Vec::new();
        let mut positions = vec![Vec3::ZERO; mesh.vertices.len()];
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            for i in r.first..r.first + r.len(Element::Vertex) {
                let p = r
                    .part
                    .model
                    .transform_point3(mesh.vertices[i].position.into());
                positions[i] = if mode == Distance::Projected {
                    Vec3::new(p.dot(view.right), p.dot(view.up), 0.)
                } else {
                    p
                };
            }
            if let Some(part) = selection.parts.get(&r.part.key) {
                for &v in &*part.vertices {
                    let i = r.first + v as usize;
                    samples[i].distance = 0.;
                    seeds.push(i);
                }
                for island in &*part.islands {
                    for &v in &*island.vertices {
                        samples[r.first + v as usize].island = offsets.len();
                    }
                    offsets.push(island.offset);
                }
            }
        }
        if !seeds.is_empty() {
            if mode == Distance::Connected {
                // Multi-source shortest paths over actual edges, including loose
                // edges and spline segments. Hidden edges cannot act as bridges.
                let mut adjacent = vec![smallvec::SmallVec::<[u32; 4]>::new(); mesh.vertices.len()];
                for r in ranges(scene).filter(|r| r.part.owner == id) {
                    for e in 0..r.len(Element::Edge) {
                        let [a, b] = r.edge_vertices(mesh, e);
                        if !r.hidden(mesh, Element::Edge, e)
                            && !mesh.hidden.get(Element::Vertex, a)
                            && !mesh.hidden.get(Element::Vertex, b)
                        {
                            adjacent[a].push(b as u32);
                            adjacent[b].push(a as u32);
                        }
                    }
                }
                let mut queue = seeds
                    .iter()
                    .map(|&i| Reverse((0u32, i)))
                    .collect::<BinaryHeap<_>>();
                while let Some(Reverse((bits, i))) = queue.pop() {
                    let sample = samples[i];
                    if sample.distance.to_bits() != bits {
                        continue;
                    }
                    for &neighbor in &adjacent[i] {
                        let j = neighbor as usize;
                        let distance = sample.distance + positions[i].distance(positions[j]);
                        if distance < samples[j].distance {
                            samples[j] = Sample { distance, ..sample };
                            // Nonnegative finite floats have the same ordering as their bits.
                            queue.push(Reverse((distance.to_bits(), j)));
                        }
                    }
                }
            } else {
                let tree = PointTree::new(seeds.len(), |i| [positions[seeds[i]]]);
                for r in ranges(scene).filter(|r| r.part.owner == id) {
                    for i in r.first..r.first + r.len(Element::Vertex) {
                        if samples[i].distance == 0. || mesh.hidden.get(Element::Vertex, i) {
                            continue;
                        }
                        let p = positions[i];
                        if let Some((j, sq)) = tree.nearest(p, |k| {
                            let d = p.distance_squared(positions[seeds[k]]);
                            Some((d, d))
                        }) {
                            samples[i] = Sample {
                                distance: sq.sqrt(),
                                island: samples[seeds[j]].island,
                            };
                        }
                    }
                }
            }
        }
        Self { samples, offsets }
    }

    fn mask(
        &self,
        scene: &Scene,
        mesh: &Mesh,
        id: NodeId,
        options: Proportional,
        pivot: Option<Vec3>,
    ) -> Attribute {
        let mut mask = Attribute {
            domain: Element::Vertex,
            data_type: AttributeType::Float,
            individual_pivot: pivot,
            ..Default::default()
        };
        for r in ranges(scene).filter(|r| r.part.owner == id) {
            let entries = (0..r.len(Element::Vertex)).map(|v| {
                let i = r.first + v;
                (
                    v as u32,
                    options
                        .falloff
                        .sample(self.samples[i].distance / options.radius, i),
                )
            });
            if let Some(mut part) = SelectionPart::from_sorted(r, mesh, Element::Vertex, entries) {
                if pivot.is_some() {
                    // A soft halo belongs to its nearest original selection island.
                    // Expanding it must not shift the pivot or merge origins.
                    let mut groups = BTreeMap::<usize, Vec<u32>>::new();
                    for &v in &*part.vertices {
                        groups
                            .entry(self.samples[r.first + v as usize].island)
                            .or_default()
                            .push(v);
                    }
                    part.islands = groups
                        .into_iter()
                        .map(|(i, vertices)| Island {
                            offset: self.offsets[i],
                            vertices: vertices.into(),
                        })
                        .collect();
                }
                mask.parts.insert(r.part.key.clone(), part);
            }
        }
        mask
    }
}

pub(super) struct Influence {
    pub settings: Proportional,
    source: Source,
}

enum Source {
    Elements {
        original: Attribute,
        field: Field,
    },
    Objects {
        neighbors: Vec<(Target, f32)>,
        included: usize,
    },
}

fn neighbors(graph: &Graph, scene: &Scene, selected: &[Target]) -> Vec<(Target, f32)> {
    // Each visible output counts once, even when it contains many parts.
    // Avoid applying the gesture a second time on the same transform stack.
    let mut skip = std::collections::HashSet::new();
    for t in selected {
        skip.insert(t.id);
        skip.insert(graph.transform_output(t.id));
        if let Some(n) = &t.node {
            skip.insert(n.id);
        }
    }
    let mut objects = BTreeMap::new();
    for part in &scene.parts {
        if !skip.contains(&part.owner) {
            let (origin, n, _) =
                objects
                    .entry(part.owner)
                    .or_insert((Vec3::ZERO, 0, part.orientation));
            *origin += part.model.w_axis.truncate();
            *n += 1;
        }
    }
    let mut result = Vec::new();
    for (id, (sum, n, rotation)) in objects {
        let Some(node) = graph.get(id).filter(|n| n.visible && n.mesh() && !n.bone()) else {
            continue;
        };
        let target = if matches!(node.kind, Kind::Transform(_)) && node.inputs[1].is_none() {
            Objects::node_target(graph, id, node, false)
        } else {
            Target {
                id,
                origin: sum / n as f32,
                rotation,
                node: None,
                influence: None,
            }
        };
        let distance = selected
            .iter()
            .map(|seed| seed.origin.distance(target.origin))
            .fold(f32::INFINITY, f32::min);
        result.push((target, distance));
    }
    result
}

impl Operation {
    pub(super) fn supports_proportional(&self) -> bool {
        self.bezier.is_none()
            && !self.frame.pivot_edit
            && self
                .frame
                .targets
                .iter()
                .all(|t| t.node.as_ref().is_none_or(|n| n.parent.is_none()))
    }

    pub(super) fn update_influence(
        &mut self,
        settings: Proportional,
        scene: &Scene,
        graph: &Graph,
        view: &View,
    ) {
        if !self.supports_proportional() {
            return;
        }
        let active = settings.active(self.mask.is_some());
        if self
            .influence
            .as_ref()
            .is_some_and(|i| i.settings == settings)
        {
            return;
        }
        if !active && self.influence.is_none() {
            return;
        }
        self.snap.invalidate();
        if let Some(prev) = &mut self.influence {
            match &mut prev.source {
                Source::Elements { original, .. } => self.mask = Some(original.clone()),
                Source::Objects { included, .. } => {
                    self.frame.targets.drain(..*included);
                    *included = 0;
                }
            }
            if !active || prev.settings.distance != settings.distance {
                self.influence = None;
            }
        }
        if !active {
            return;
        }
        let mesh = &self.snap.mesh;
        let influence = self.influence.get_or_insert_with(|| {
            let source = if let Some(original) = &self.mask {
                Source::Elements {
                    field: Field::new(
                        scene,
                        mesh,
                        self.frame.targets[0].id,
                        original,
                        settings.distance,
                        view,
                    ),
                    original: original.clone(),
                }
            } else {
                Source::Objects {
                    neighbors: neighbors(graph, scene, &self.frame.targets),
                    included: 0,
                }
            };
            Box::new(Influence { settings, source })
        });
        influence.settings = settings;
        match &mut influence.source {
            Source::Elements { original, field } => {
                self.mask = Some(field.mask(
                    scene,
                    mesh,
                    self.frame.targets[0].id,
                    settings,
                    original.individual_pivot,
                ));
            }
            Source::Objects {
                neighbors,
                included,
            } => {
                let selected = self.frame.targets.len();
                let affected = neighbors.iter().filter_map(|(target, distance)| {
                    let w = settings
                        .falloff
                        .sample(*distance / settings.radius, target.id as usize);
                    (w > 0.).then_some(Target {
                        influence: Some(w),
                        ..*target
                    })
                });
                self.frame.targets.splice(0..0, affected);
                *included = self.frame.targets.len() - selected;
            }
        }
    }
}
