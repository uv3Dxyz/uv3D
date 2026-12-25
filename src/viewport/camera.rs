use super::*;
use crate::graph::{Camera, Transform};
use glam::{EulerRot, Mat3, Quat};

impl Viewport {
    pub(super) fn node_camera(&self, graph: &Graph) -> Option<Camera> {
        let Kind::Camera(c) = graph.get(self.camera_node?)?.kind else {
            return None;
        };
        Some(c)
    }

    pub(crate) fn capture_camera(&self, graph: &Graph) -> Camera {
        if let Some(camera) = self.node_camera(graph) {
            return camera;
        }
        let (right, up, back) = self.axes();
        let (x, y, z) = Quat::from_mat3(&Mat3::from_cols(right, up, back)).to_euler(EulerRot::XYZ);
        Camera {
            transform: Transform {
                translation: (self.target + back * self.distance).into(),
                rotation: [x, y, z].map(f32::to_degrees),
                ..Default::default()
            },
            ortho: self.ortho,
            height: self.ortho_height().clamp(0.001, 1e7),
            ..Default::default()
        }
    }

    pub(super) fn resolve_camera(&mut self, graph: &Graph, objects: &Objects) {
        self.lens = self.node_camera(graph);
        if let (Some(id), Some(camera)) = (self.camera_node, &mut self.lens) {
            if let Some(t) = objects.preview_transform(id) {
                camera.transform = t;
            }
        } else {
            self.camera_node = None;
        }
    }

    pub(super) fn free_view(&mut self) {
        self.camera_node = None;
        self.lens = None;
    }

    pub(super) fn orthographic(&self) -> bool {
        self.lens.map_or(self.ortho, |c| c.ortho)
    }

    pub(super) fn fov(&self) -> f32 {
        self.lens.map_or(Self::FOV, |c| c.fov.to_radians())
    }

    pub(super) fn ortho_height(&self) -> f32 {
        self.lens.map_or_else(
            || 2. * self.distance * (Self::FOV * 0.5).tan(),
            |c| c.height,
        )
    }

    pub(super) fn ortho_origin(&self) -> Vec3 {
        self.lens
            .map_or(self.target, |c| c.transform.translation.into())
    }

    pub(super) fn view_distance(&self) -> f32 {
        self.lens.map_or(self.distance, |c| {
            Vec3::from(c.transform.translation).length().clamp(1., 1e7)
        })
    }

    pub(super) fn projection_options(&mut self, ui: &mut Ui, graph: &Graph) {
        for (ortho, title) in [(false, "Perspective"), (true, "Orthographic")] {
            if ui
                .selectable_label(self.camera_node.is_none() && self.ortho == ortho, title)
                .clicked()
            {
                self.free_view();
                self.ortho = ortho;
            }
        }
        let mut cameras = graph.nodes.iter().filter(|n| n.camera()).peekable();
        if cameras.peek().is_some() {
            ui.separator();
            for node in cameras {
                ui.push_id(node.id, |ui| {
                    ui.selectable_value(&mut self.camera_node, Some(node.id), &node.name);
                });
            }
        }
    }
}

pub(super) fn visible(
    graph: &Graph,
    viewing: Option<NodeId>,
) -> impl Iterator<Item = (NodeId, Camera)> + '_ {
    graph.nodes.iter().filter_map(move |node| {
        let Kind::Camera(c) = node.kind else {
            return None;
        };
        (node.visible && Some(node.id) != viewing).then_some((node.id, c))
    })
}

// Keep the guide separate from evaluated meshes, exports and ray tracing.
pub(super) fn guide(view: &View, camera: Camera) -> impl Iterator<Item = [Pos2; 2]> {
    let t = camera.transform;
    let center = Vec3::from(t.translation);
    let h = if camera.ortho {
        0.4
    } else {
        (camera.fov.to_radians() * 0.5).tan()
    };
    let w = h * view.rect.aspect_ratio();
    let corners = [
        Vec3::new(-w, h, -1.),
        Vec3::new(w, h, -1.),
        Vec3::new(w, -h, -1.),
        Vec3::new(-w, -h, -1.),
    ];
    let rotation = t.rotation();
    let project = |v: Vec3| {
        let p = center + rotation * (v * Vec3::from(t.scale));
        (view.scale_at(p) > view.scale * 0.001).then(|| view.screen(p))
    };
    let points = corners.map(project);
    let back = corners.map(|v| {
        project(if camera.ortho {
            v.with_z(0.)
        } else {
            Vec3::ZERO
        })
    });
    let top = project(Vec3::new(0., h * 1.65, -1.));
    let left = project(Vec3::new(-w * 0.3, h, -1.));
    let right = project(Vec3::new(w * 0.3, h, -1.));
    let in_front = view.scale_at(center) > view.scale * 0.001;
    (0..4)
        .flat_map(move |i| {
            let j = (i + 1) % 4;
            [
                (points[i], points[j]),
                (points[i], back[i]),
                (back[i], back[j]),
            ]
        })
        .chain([(left, top), (top, right)])
        .filter_map(|(a, b)| Some([a?, b?]))
        .filter(move |[a, b]| in_front && a != b && a.is_finite() && b.is_finite())
}

pub(super) fn draw(
    p: &Painter,
    view: &View,
    graph: &Graph,
    selected: &[NodeId],
    objects: &Objects,
    viewing: Option<NodeId>,
) {
    for (id, mut camera) in visible(graph, viewing) {
        if let Some(t) = objects.preview_transform(id) {
            camera.transform = t;
        }
        let color = if selected.contains(&id) {
            PURPLE
        } else {
            LABEL
        };
        for line in guide(view, camera) {
            p.line_segment(line, Stroke::new(1.6, color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capturing_the_view_preserves_screen_positions_and_tracks_lens_settings() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        for ortho in [true, false] {
            let mut viewport = Viewport {
                ortho,
                ..Default::default()
            };
            let mut graph = Graph::empty();
            let free = viewport.view(rect);
            let camera = viewport.capture_camera(&graph);
            let id = graph.add(Kind::Camera(camera), None);
            viewport.camera_node = Some(id);
            let objects = Objects::default();
            viewport.resolve_camera(&graph, &objects);
            let captured = viewport.view(rect);
            for point in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
                assert!(free.screen(point).distance(captured.screen(point)) < 0.001);
            }
            let Kind::Camera(c) = &mut graph.get_mut(id).unwrap().kind else {
                panic!()
            };
            c.height *= 2.;
            c.fov *= 2.;
            viewport.resolve_camera(&graph, &objects);
            assert!(viewport.view(rect).scale > free.scale * 1.99);
            assert_eq!(visible(&graph, Some(id)).count(), 0);
            graph.nodes.clear();
            viewport.resolve_camera(&graph, &objects);
            assert_eq!(viewport.camera_node, None);
            assert_eq!(free.vp, viewport.view(rect).vp);
        }
    }
}
