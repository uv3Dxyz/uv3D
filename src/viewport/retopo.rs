//! Dedicated quad drawing view. The reference mesh and its pick tree stay
//! resident for the session, while the cage is a lightweight overlay.
use super::*;
use crate::{
    modeling::surface_map::Surface,
    obj::{ObjMesh, Polygon},
};

enum Edit {
    Corner { new: bool },
    Face { pending: Vec<u32>, new: bool },
    Move(u32, Vec3),
    Relax(Vec<Vec3>),
    Clear(Vec<u32>),
}
#[test]
fn drawing_reuses_corners_and_undo_removes_an_extruded_quad() {
    let mut graph = Graph::empty();
    let id = graph.add(Kind::Source(crate::geometry::Primitive::CUBE), None);
    let mut tool = Retopo::new(graph.evaluate_node(id)).unwrap();
    tool.strip = true;
    for (x, y) in [(-1., -1.), (0., -1.), (0., 1.), (-1., 1.)] {
        tool.place(Vec3::new(x, y, 1.), None);
    }
    assert_eq!(tool.pending.len(), 2);
    assert_eq!(tool.build().unwrap().topology.faces.len(), 1);
    tool.undo();
    assert_eq!(tool.points.len(), 3);
    assert_eq!(tool.pending.len(), 3);
    assert!(tool.faces.is_empty());
}
pub(crate) struct Retopo {
    scene: Scene,
    surface: Surface,
    camera: Viewport,
    points: Vec<Vec3>,
    faces: Vec<Polygon<u32>>,
    pending: Vec<u32>,
    undo: Vec<Edit>,
    drag: Option<u32>,
    strip: bool,
    triangle: bool,
    message: Option<&'static str>,
}

impl Retopo {
    pub(crate) fn new(scene: Scene) -> Result<Self, &'static str> {
        let surface = Surface::new(&scene.parts)?;
        let mut camera = Viewport::default();
        camera.frame(&scene, &surface.mesh, 1.);
        Ok(Self {
            scene,
            surface,
            camera,
            points: vec![],
            faces: vec![],
            pending: vec![],
            undo: vec![],
            drag: None,
            strip: false,
            triangle: false,
            message: None,
        })
    }
    fn hit(&self, view: &View, pos: Pos2) -> Option<Vec3> {
        let delta = pos - view.rect.center();
        let (_, _, back) = self.camera.axes();
        let dir = ((view.right * delta.x - view.up * delta.y) * view.scale - back).normalize();
        let eye = self.camera.target + back * self.camera.distance;
        self.surface
            .ray(eye, dir, f32::INFINITY)
            .map(|(_, t)| eye + t * dir)
    }
    fn place(&mut self, p: Vec3, snap: Option<u32>) {
        self.message = None;
        let v = snap.unwrap_or(self.points.len() as u32);
        if self.pending.contains(&v) {
            self.message = Some("Choose a different corner.");
            return;
        }
        if snap.is_none() {
            self.points.push(p);
        }
        let before = self.pending.clone();
        self.pending.push(v);
        if self.pending.len() < if self.triangle { 3 } else { 4 } {
            self.undo.push(Edit::Corner {
                new: snap.is_none(),
            });
            return;
        }
        let mut f = Polygon::from_slice(&self.pending);
        let point = |i: usize| self.points[f[i] as usize];
        let normal = (point(1) - point(0)).cross(point(2) - point(0));
        if normal.length_squared() < 1e-20
            || self
                .faces
                .iter()
                .any(|other| other.len() == f.len() && f.iter().all(|i| other.contains(i)))
        {
            self.pending = before;
            if snap.is_none() {
                self.points.pop();
            }
            self.message = Some("Duplicate or collapsed face.");
            return;
        }
        if let Some(s) = self.surface.closest(point(0))
            && normal.dot(s.normal(&self.surface)) < 0.
        {
            f.reverse();
        }
        self.faces.push(f);
        self.undo.push(Edit::Face {
            pending: before,
            new: snap.is_none(),
        });
        self.pending = if self.strip {
            self.pending.iter().rev().take(2).copied().collect()
        } else {
            vec![]
        };
    }
    fn relax(&mut self) {
        // Keep the outline of each open patch pinned to the artist's guide.
        let mut edges = ahash::HashMap::<[u32; 2], usize>::default();
        let mut sums = vec![glam::Vec4::ZERO; self.points.len()];
        let mut border = vec![false; self.points.len()];
        for face in &self.faces {
            for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                *edges.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
        for ([a, b], n) in edges {
            let (a, b) = (a as usize, b as usize);
            if n != 2 {
                border[a] = true;
                border[b] = true;
            }
            sums[a] += self.points[b].extend(1.);
            sums[b] += self.points[a].extend(1.);
        }
        let mut relaxed = self.points.clone();
        for (i, p) in relaxed.iter_mut().enumerate() {
            let sum = sums[i];
            if border[i] || sum.w == 0. {
                continue;
            }
            let q = p.lerp(sum.truncate() / sum.w, 0.5);
            if let Some(hit) = self.surface.closest(q) {
                *p = hit.point(&self.surface);
            }
        }
        if relaxed != self.points {
            self.undo
                .push(Edit::Relax(std::mem::replace(&mut self.points, relaxed)));
        }
    }

    fn undo(&mut self) {
        self.drag = None;
        self.message = None;
        match self.undo.pop() {
            Some(Edit::Corner { new }) => {
                self.pending.pop();
                if new {
                    self.points.pop();
                }
            }
            Some(Edit::Face { pending, new }) => {
                self.pending = pending;
                self.faces.pop();
                if new {
                    self.points.pop();
                }
            }
            Some(Edit::Move(v, p)) => self.points[v as usize] = p,
            Some(Edit::Relax(points)) => self.points = points,
            Some(Edit::Clear(pending)) => self.pending = pending,
            None => {}
        }
    }
    fn build(&self) -> Result<ObjMesh, &'static str> {
        let mut map = vec![u32::MAX; self.points.len()];
        let mut positions = Vec::new();
        let mut faces = self.faces.clone();
        for v in faces.iter_mut().flatten() {
            let i = &mut map[*v as usize];
            if *i == u32::MAX {
                *i = positions.len() as u32;
                positions.push(self.points[*v as usize].to_array());
            }
            *v = *i;
        }
        ObjMesh::generated(positions, faces, vec![], vec![], vec![])
    }
    pub(crate) fn show(&mut self, ui: &mut Ui) -> Option<Option<ObjMesh>> {
        let mut exit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Retopology");
            ui.label(format!(
                "Faces  {}    Corners  {}",
                self.faces.len(),
                self.pending.len()
            ));
            if ui.checkbox(&mut self.triangle, "Triangles").changed()
                || ui.button("End strip").clicked()
            {
                self.undo
                    .push(Edit::Clear(std::mem::take(&mut self.pending)));
            }
            ui.checkbox(&mut self.strip, "Continue strip");
            if ui.button("Relax").on_hover_text("Even out interior spacing and project back to the surface. Boundary points stay pinned.").clicked(){self.relax();}
            if ui.button("Undo").clicked()
                || ui.input(|i| {
                    i.key_pressed(Key::Backspace) || (i.modifiers.command && i.key_pressed(Key::Z))
                })
            {
                self.undo();
            }
            if ui.button("Frame").clicked() {
                self.camera.frame(&self.scene, &self.surface.mesh, 1.);
            }
            if ui
                .add_enabled(!self.faces.is_empty(), Button::new("Create mesh"))
                .clicked()
            {
                match self.build() {
                    Ok(obj) => exit = Some(Some(obj)),
                    Err(e) => self.message = Some(e),
                }
            }
            if ui.button("Cancel").clicked() {
                exit = Some(None);
            }
        });
        ui.label("Click corners in order · Shift drag to move · Right click to undo · Middle drag to orbit · Shift middle to pan · Wheel to zoom");
        if let Some(msg) = self.message {
            ui.colored_label(PINK, msg);
        }
        let (body, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if body.width() < 2. || body.height() < 2. {
            return exit;
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if response.dragged_by(PointerButton::Middle) {
            let delta = response.drag_delta();
            if shift {
                let (r, u, _) = self.camera.axes();
                self.camera.target += (u * delta.y - r * delta.x)
                    * self.camera.distance
                    * self.camera.view(body).scale;
            } else {
                self.camera.yaw -= delta.x * 0.008;
                self.camera.pitch = (self.camera.pitch + delta.y * 0.008).clamp(-1.56, 1.56);
            }
        }
        if response.hovered() {
            let zoom = ui.input(|i| (-i.smooth_scroll_delta.y * 0.003).exp());
            self.camera.distance = (self.camera.distance * zoom).clamp(0.001, 1e7);
        }
        let view = self.camera.view(body);
        let p = ui.painter().with_clip_rect(body);
        renderer::paint(
            &p,
            body,
            &self.scene,
            self.surface.mesh.clone(),
            renderer::Display {
                workbench: self.camera.workbench,
                view_proj: view.vp,
                eye: self.camera.eye(),
                grid: false,
                xray: false,
                wire: false,
                selected: &[],
                edit: None,
                domain: None,
            },
        );
        let screen: Vec<_> = self.points.iter().map(|&v| view.screen(v)).collect();
        let hover = response
            .hover_pos()
            .and_then(|pos| self.hit(&view, pos).map(|hit| (pos, hit)));
        let snap = hover.and_then(|(pos, hit)| {
            screen
                .iter()
                .enumerate()
                .filter(|(i, v)| {
                    v.distance(pos) < 10.
                        && self.points[*i].distance(hit) < view.scale_at(hit) * 32.
                })
                .min_by(|(_, a), (_, b)| a.distance_sq(pos).total_cmp(&b.distance_sq(pos)))
                .map(|(i, _)| i as u32)
        });
        if response.secondary_clicked() {
            self.undo();
        }
        if shift && response.drag_started_by(PointerButton::Primary) {
            self.drag = snap;
            if let Some(i) = snap {
                self.undo.push(Edit::Move(i, self.points[i as usize]));
            }
        }
        if response.drag_stopped() {
            self.drag = None;
        }
        if let Some((pos, hit)) = hover {
            if let Some(i) = self.drag {
                self.points[i as usize] = hit;
            } else if response.clicked() && !shift {
                self.place(hit, snap);
            }
            let next = snap.map_or(pos, |v| screen[v as usize]);
            p.circle_stroke(
                next,
                if snap.is_some() { 7. } else { 4. },
                Stroke::new(1.5, MINT),
            );
            if let Some(&v) = self.pending.last()
                && let Some(&a) = screen.get(v as usize)
            {
                p.line_segment([a, next], Stroke::new(1.5, MINT));
            }
        }
        let screen: Vec<_> = self.points.iter().map(|&v| view.screen(v)).collect();
        for face in &self.faces {
            let poly: Vec<_> = face.iter().map(|&v| screen[v as usize]).collect();
            p.add(Shape::convex_polygon(
                poly,
                MINT.gamma_multiply(0.18),
                Stroke::new(1.5, MINT),
            ));
        }
        for w in self.pending.windows(2) {
            p.line_segment(
                [screen[w[0] as usize], screen[w[1] as usize]],
                Stroke::new(2., Color32::WHITE),
            );
        }
        for (i, &pos) in screen.iter().enumerate() {
            p.circle_filled(
                pos,
                3.,
                if self.pending.contains(&(i as u32)) {
                    Color32::WHITE
                } else {
                    MINT
                },
            );
        }
        exit
    }
}
