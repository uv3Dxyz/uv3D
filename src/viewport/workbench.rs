use crate::renderer::{
    MatCap, Workbench,
    workbench::{Colors, CyclesDevice, Engine, Lighting, Studio},
};
use eframe::egui::*;

impl Workbench {
    pub(super) fn cycles_devices(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for device in CyclesDevice::ALL {
                let hint = match device {
                    CyclesDevice::Auto => "Try OptiX, HIP RT, CUDA, HIP, then CPU. The viewport shows the active device.",
                    CyclesDevice::Cpu => "Render with the system processor",
                    CyclesDevice::Cuda => "NVIDIA GPU with a matching CUDA kernel",
                    CyclesDevice::Optix => "Hardware ray tracing on NVIDIA RTX GPUs",
                    CyclesDevice::Hip => "AMD Radeon GPU with a matching HIP kernel",
                    CyclesDevice::HipRt => {
                        "Hardware ray tracing on supported AMD RDNA 2 or newer GPUs"
                    }
                };
                ui.selectable_value(&mut self.cycles_device, device, device.label())
                    .on_hover_text(hint);
            }
        });
    }

    pub(super) fn panel(
        &mut self,
        ui: &mut Ui,
        xray: bool,
        sculpt_cap: bool,
        texture: &mut super::texture::Preview,
        cycles: &mut super::cycles::Preview,
    ) {
        ui.set_width(318.);
        ui.horizontal(|ui| {
            if ui
                .selectable_value(&mut self.engine, Engine::Workbench, "Workbench")
                .clicked()
            {
                ui.ctx().request_repaint();
            }
            if ui
                .selectable_value(&mut self.engine, Engine::Eevee, "EEVEE")
                .clicked()
            {
                self.colors = Colors::Material;
                self.nodes = true;
            }
            if ui
                .selectable_value(&mut self.engine, Engine::Cycles, "Cycles")
                .clicked()
            {
                self.colors = Colors::Material;
                self.nodes = true;
                texture.solo = None;
                texture.frame = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("Reset")
                    .on_hover_text("Reset shading in this viewport")
                    .clicked()
                {
                    *self = Self::default();
                    *texture = Default::default();
                }
            });
        });
        let height = (ui.ctx().content_rect().height() - 172.).clamp(150., 600.);
        // A popup starts with the previous frame's size. Let the scroll
        // region grow when an option reveals its nested controls.
        ScrollArea::vertical()
            .min_scrolled_height(height)
            .max_height(height)
            .show(ui, |ui| {
                ui.separator();
                let eevee = self.engine == Engine::Eevee;
                let trace = self.engine == Engine::Cycles;
                if trace {
                    ui.strong("Path tracing");
                    self.cycles_devices(ui);
                    ui.add(
                        Slider::new(&mut self.cycles_samples, 1..=4096)
                            .logarithmic(true)
                            .text("Samples"),
                    );
                    ui.add(Slider::new(&mut self.cycles_bounces, 0..=32).text("Max bounces"));
                    ui.add(
                        Slider::new(&mut self.cycles_scale, 25..=100)
                            .suffix("%")
                            .text("Resolution"),
                    );
                    ui.checkbox(&mut self.nodes, "Material nodes");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.custom_background, "Custom background");
                        if self.custom_background {
                            ui.color_edit_button_srgb(&mut self.background);
                        }
                    });
                    cycles.controls(ui, *self);
                    ui.separator();
                }
                if eevee || trace {
                    ui.strong(if trace {
                        "Lighting"
                    } else {
                        "Real-time lighting"
                    });
                    ui.add(
                        Slider::new(&mut self.exposure, -6.0..=6.)
                            .text("Exposure")
                            .suffix(" EV"),
                    );
                    ui.add(Slider::new(&mut self.sunlight, 0.0..=16.).text("Sun"));
                    ui.add(Slider::new(&mut self.environment, 0.0..=4.).text("Environment"));
                    if eevee {
                        ui.add(Slider::new(&mut self.occlusion, 0.0..=1.).text("Occlusion"));
                    }
                    ui.add(
                        Slider::new(&mut self.azimuth, -180.0..=180.)
                            .suffix("°")
                            .text("Azimuth"),
                    );
                    ui.add(
                        Slider::new(&mut self.elevation, 1.0..=89.)
                            .suffix("°")
                            .text("Elevation"),
                    );
                } else {
                    ui.strong("Shading");
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.lighting, Lighting::Studio, "Studio");
                        ui.selectable_value(&mut self.lighting, Lighting::MatCap, "MatCap");
                        ui.selectable_value(&mut self.lighting, Lighting::Flat, "Flat");
                        ui.selectable_value(&mut self.lighting, Lighting::Wireframe, "Wireframe");
                    });
                    if sculpt_cap {
                        ui.weak("The Sculpt MatCap overrides viewport lighting.");
                    }
                    match self.lighting {
                        Lighting::Studio => {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.studio, Studio::Soft, "Soft");
                                ui.selectable_value(&mut self.studio, Studio::Contrast, "Contrast");
                                ui.selectable_value(&mut self.studio, Studio::Rim, "Rim");
                            });
                            ui.checkbox(&mut self.world, "World space lighting")
                                .on_hover_text("Keep lights fixed in the scene as you orbit");
                            ui.add(
                                Slider::new(&mut self.rotation, -180.0..=180.)
                                    .suffix("°")
                                    .text("Rotation"),
                            );
                            ui.checkbox(&mut self.highlights, "Specular highlights");
                        }
                        Lighting::MatCap => {
                            ui.horizontal(|ui| {
                                for cap in MatCap::ALL.into_iter().skip(1) {
                                    let map = cap.thumbnail(ui);
                                    if ui
                                        .add(
                                            Button::image((map.id(), vec2(30., 30.)))
                                                .selected(self.matcap == cap),
                                        )
                                        .on_hover_text(cap.name())
                                        .clicked()
                                    {
                                        self.matcap = cap;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(self.matcap.name());
                                ui.checkbox(&mut self.flip, "Flip horizontally");
                            });
                        }
                        Lighting::Wireframe => {
                            ui.weak("Enable X-ray to show occluded edges.");
                        }
                        Lighting::Flat => {}
                    }
                }
                if trace {
                    return;
                }
                ui.separator();
                ui.strong("Color");
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.colors, Colors::Material, "Material")
                        .on_hover_text("Material and vertex paint");
                    ui.selectable_value(&mut self.colors, Colors::Single, "Single");
                    ui.selectable_value(&mut self.colors, Colors::Random, "Random")
                        .on_hover_text("A stable color per graph object");
                    ui.selectable_value(&mut self.colors, Colors::Vertex, "Vertex")
                        .on_hover_text("Vertex paint over a white base");
                    if ui
                        .selectable_value(&mut self.colors, Colors::Texture, "Texture")
                        .on_hover_text("Preview a baked PNG on the mesh UVs")
                        .clicked()
                        && self.lighting == Lighting::Wireframe
                    {
                        self.lighting = Lighting::Studio;
                    }
                });
                if self.colors == Colors::Texture {
                    texture.controls(ui);
                }
                if self.colors == Colors::Material {
                    ui.checkbox(&mut self.nodes, "Material nodes")
                        .on_hover_text("Evaluate the connected surface graph in this viewport");
                }
                if self.colors == Colors::Single {
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut self.single);
                        ui.label("Surface color");
                    });
                }
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.custom_background, "Custom background");
                    if self.custom_background {
                        ui.color_edit_button_srgb(&mut self.background);
                    }
                });
                ui.separator();
                ui.strong("Options");
                if xray {
                    ui.add(Slider::new(&mut self.xray_opacity, 0.05..=0.95).text("X-ray opacity"));
                }
                if !eevee && self.lighting == Lighting::Wireframe {
                    if !xray {
                        ui.weak("Surface effects are available in solid modes.");
                    }
                    return;
                }
                if xray {
                    ui.weak("Surface effects pause in X-ray.");
                }
                ui.add_enabled_ui(!xray, |ui| {
                    ui.checkbox(&mut self.cull, "Backface culling");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.outline, "Object outlines");
                        if self.outline {
                            ui.color_edit_button_srgb(&mut self.outline_color);
                        }
                    });
                    ui.checkbox(&mut self.cavity, "Cavity")
                        .on_hover_text("Emphasize ridges and valleys in screen space");
                    if self.cavity {
                        ui.add(Slider::new(&mut self.ridge, 0.0..=2.5).text("Ridge"));
                        ui.add(Slider::new(&mut self.valley, 0.0..=2.5).text("Valley"));
                    }
                    let shadows = if eevee {
                        &mut self.eevee_shadows
                    } else {
                        &mut self.shadows
                    };
                    ui.checkbox(shadows, "Shadows");
                    if *shadows {
                        ui.add(Slider::new(&mut self.shadow_strength, 0.0..=1.).text("Strength"));
                    }
                    if !eevee && self.shadows {
                        ui.add(
                            Slider::new(&mut self.azimuth, -180.0..=180.)
                                .suffix("°")
                                .text("Azimuth"),
                        );
                        ui.add(
                            Slider::new(&mut self.elevation, 1.0..=89.)
                                .suffix("°")
                                .text("Elevation"),
                        );
                    }
                });
            });
    }
}
