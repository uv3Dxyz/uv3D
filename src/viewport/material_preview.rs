use super::*;
use renderer::workbench::{Colors, Engine, Lighting};

#[derive(Default)]
pub(crate) struct MaterialPreview {
    cache: MeshCache,
    camera: Option<Viewport>,
    framed: bool,
}

impl Viewport {
    pub(crate) fn material_settings(&self) -> renderer::Workbench {
        self.workbench
    }

    pub(crate) fn frame_material(
        &mut self,
        scene: &Scene,
        mesh: &crate::geometry::Mesh,
        settings: renderer::Workbench,
    ) {
        self.workbench = settings;
        self.show_material_nodes();
        self.frame(scene, mesh, 1.);
    }

    pub(crate) fn show_material_nodes(&mut self) {
        self.select_engine(self.workbench.engine);
    }

    pub(crate) fn select_engine(&mut self, engine: Engine) {
        self.workbench.engine = engine;
        self.workbench.nodes = true;
        self.workbench.colors = Colors::Material;
        if self.workbench.lighting == Lighting::Wireframe {
            self.workbench.lighting = Lighting::Studio;
        }
        self.texture.solo = None;
        self.texture.frame = false;
    }
}

impl MaterialPreview {
    /// Render a small, read-only view with the same shader graphs and mesh
    /// buffers as the main viewport. It never receives navigation events.
    pub(crate) fn thumbnail(
        cache: &mut MeshCache,
        p: &Painter,
        area: Rect,
        scene: &Scene,
        graph: &Graph,
        source: std::sync::Arc<crate::geometry::Mesh>,
    ) {
        if !area.is_positive() || scene.parts.is_empty() || !p.clip_rect().intersects(area) {
            return;
        }
        let mut cam = Viewport::default();
        cam.select_engine(Engine::Eevee);
        cam.frame(scene, &source, area.aspect_ratio());
        let (mesh, nodes, _) = cache.material(p.ctx(), scene, source, cam.workbench, Some(graph));
        renderer::paint_live(
            p,
            area,
            scene,
            mesh,
            renderer::Display {
                workbench: cam.workbench,
                view_proj: cam.view(area).vp,
                eye: cam.eye(),
                grid: false,
                xray: false,
                wire: false,
                selected: &[],
                edit: None,
                domain: None,
            },
            None,
            renderer::Shading {
                nodes,
                ..Default::default()
            },
        );
    }

    pub(crate) fn settings(&self, main: &Viewport) -> renderer::Workbench {
        self.camera.as_ref().unwrap_or(main).material_settings()
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        scene: &Scene,
        graph: &Graph,
        main: &mut Viewport,
    ) -> bool {
        let cam = self.camera.get_or_insert_with(|| {
            let mut view = Viewport {
                workbench: main.workbench,
                ..Default::default()
            };
            view.show_material_nodes();
            view
        });
        let mut panel = ui.new_child(
            UiBuilder::new()
                .id_salt("Live material")
                .max_rect(area.shrink(8.)),
        );
        panel.set_clip_rect(area);
        ui.painter().rect_filled(area, 0, PANEL);
        let mut exit = false;
        panel.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut cam.workbench.engine, Engine::Workbench, "Workbench");
            ui.selectable_value(&mut cam.workbench.engine, Engine::Eevee, "EEVEE");
            ui.selectable_value(&mut cam.workbench.engine, Engine::Cycles, "Cycles");
            if ui
                .button("View on mesh")
                .on_hover_text("Use this shading in the main viewport")
                .clicked()
            {
                main.select_engine(cam.workbench.engine);
                if cam.workbench.engine == Engine::Cycles {
                    main.workbench.cycles_device = cam.workbench.cycles_device;
                }
                exit = true;
            }
        });
        let source = self.cache.update(scene, None);
        let trace = cam.workbench.engine == Engine::Cycles;
        if trace {
            cam.workbench.cycles_devices(&mut panel);
        }
        let mut data = Default::default();
        let (mesh, nodes, status) = if trace {
            let (mesh, channels) = self.cache.cycles_mesh(scene, source, graph);
            data = channels;
            (mesh, None, None)
        } else {
            cam.cycles = Default::default();
            self.cache
                .material(ui.ctx(), scene, source, cam.workbench, Some(graph))
        };
        if let Some(msg) = status {
            panel
                .add(
                    Label::new(
                        RichText::new(&msg)
                            .small()
                            .color(Color32::from_rgb(240, 185, 104)),
                    )
                    .truncate(),
                )
                .on_hover_text(msg);
        }
        let rect = panel.available_rect_before_wrap();
        if rect.height() < 20. || rect.width() < 20. {
            return exit;
        }
        let response = panel
            .allocate_rect(rect, Sense::click_and_drag())
            .on_hover_text("Drag to orbit · Scroll to zoom · Double-click to frame");
        if !self.framed || response.double_clicked() {
            cam.frame(scene, &mesh, rect.aspect_ratio());
            self.framed = !mesh.vertices.is_empty();
        }
        if response.dragged() {
            let d = response.drag_delta();
            cam.yaw -= d.x * 0.012;
            cam.pitch = (cam.pitch + d.y * 0.012).clamp(-FRAC_PI_2, FRAC_PI_2);
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            cam.distance = (cam.distance * (-0.004 * scroll).exp()).clamp(0.001, 1e7);
        }
        let painter = panel.painter().with_clip_rect(rect);
        if mesh.indices.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No mesh to preview",
                FontId::proportional(13.),
                LABEL,
            );
        } else {
            let (rendered, status) = if trace {
                cam.draw_cycles(&painter, rect, scene, mesh.clone(), data)
            } else {
                (false, String::new())
            };
            if !rendered {
                renderer::paint_live(
                    &painter,
                    rect,
                    scene,
                    mesh,
                    renderer::Display {
                        workbench: cam.workbench,
                        view_proj: cam.view(rect).vp,
                        eye: cam.eye(),
                        grid: false,
                        xray: false,
                        wire: false,
                        selected: &[],
                        edit: None,
                        domain: None,
                    },
                    None,
                    renderer::Shading {
                        nodes,
                        ..Default::default()
                    },
                );
            }
            if trace {
                cycles::status(&painter, rect, status);
            }
        }
        if exit {
            cam.cycles = Default::default();
        }
        exit
    }
}
