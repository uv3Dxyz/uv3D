use super::*;
use crate::{renderer::workbench::CyclesDevice, viewport::Viewport};
use eframe::egui::{self, ComboBox, DragValue, Ui};

pub(super) fn format_picker(ui: &mut Ui, format: &mut Format) {
    ComboBox::from_id_salt("image format")
        .selected_text(format.extension().to_uppercase())
        .width(72.)
        .show_ui(ui, |ui| {
            for f in [Format::Png, Format::Jpeg, Format::Exr] {
                ui.selectable_value(format, f, f.extension().to_uppercase());
            }
        });
}
pub(super) fn destination(format: Format) -> Option<PathBuf> {
    let ext = format.extension();
    let mut path = rfd::FileDialog::new()
        .add_filter(ext.to_uppercase(), &[ext])
        .set_file_name(format!("Render.{ext}"))
        .save_file()?;
    if path.extension().is_none() {
        path.set_extension(ext);
    }
    Some(path)
}
pub(crate) fn properties(
    ui: &mut Ui,
    g: &mut Graph,
    id: NodeId,
    view: &Viewport,
    fields: &mut crate::ui::Parameters,
) {
    let busy = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::unique("render active")))
        .unwrap_or_default();
    let render = matches!(g.get(id).unwrap().kind, Kind::Render(_));
    if render {
        if g.active_render() == Some(id) {
            ui.strong("Active render   ·   F12");
        } else if ui.button("Set Active Render").clicked() {
            g.set_active_render(id);
        }
    }
    ui.horizontal_wrapped(|ui| {
        if busy {
            if ui.button("Cancel Render").clicked() {
                request(ui.ctx(), Request::Cancel);
            }
        } else {
            if ui
                .button(if render {
                    "Render Image"
                } else {
                    "Preview Output"
                })
                .clicked()
            {
                request(ui.ctx(), Request::Still(Some(id)));
            }
            if render && ui.button("Animation").clicked() {
                request(ui.ctx(), Request::Animation(Some(id)));
            }
        }
        if ui.button("Viewer").clicked() {
            request(ui.ctx(), Request::Toggle);
        }
    });
    ui.separator();
    blender::properties(ui, g, id, fields);
    if let Kind::Compositor(c) = &mut g.get_mut(id).unwrap().kind {
        compositor(ui, id, c, busy, fields);
        return;
    }
    for (index, title, fallback) in [
        (0, "Camera", "Captured view"),
        (1, "Timeline", "Current timeline"),
    ] {
        let current = g.get(id).unwrap().inputs[index];
        let mut selected = current;
        ComboBox::from_label(title)
            .selected_text(
                current
                    .and_then(|id| g.get(id))
                    .map_or(fallback, |n| &n.name),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, None, fallback);
                for n in &g.nodes {
                    if if index == 0 {
                        n.camera()
                    } else {
                        n.kind.timeline_node()
                    } {
                        ui.selectable_value(&mut selected, Some(n.id), &n.name);
                    }
                }
            });
        if current != selected {
            if let Some(from) = selected {
                g.connect(from, id, index);
            } else {
                g.disconnect(id, index);
            }
        }
    }
    let camera = view.capture_camera(g);
    let node = g.get_mut(id).unwrap();
    let Kind::Render(s) = &mut node.kind else {
        return;
    };
    if node.inputs[0].is_none() && ui.button("Capture Current View").clicked() {
        s.camera = camera;
    }
    let count = node.inputs[2..].iter().flatten().count();
    if count == 0 {
        ui.weak("Rendering all visible geometry");
    } else {
        ui.weak(format!("{count} connected geometry inputs"));
    }
    ui.separator();
    let wb = &mut s.shading;
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut wb.engine, Engine::Workbench, "Workbench");
        ui.selectable_value(&mut wb.engine, Engine::Eevee, "EEVEE");
        ui.selectable_value(&mut wb.engine, Engine::Cycles, "Cycles");
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(DragValue::new(&mut s.width).range(1..=8192).prefix("W "));
        ui.add(DragValue::new(&mut s.height).range(1..=8192).prefix("H "));
        ui.add(DragValue::new(&mut s.percent).range(1..=100).suffix("%"));
    });
    ui.horizontal_wrapped(|ui| {
        for (label, w, h) in [
            ("HD", 1280, 720),
            ("1080p", 1920, 1080),
            ("4K", 3840, 2160),
            ("Square", 1024, 1024),
        ] {
            if ui.button(label).clicked() {
                (s.width, s.height) = (w, h);
            }
        }
    });
    if wb.engine == Engine::Cycles {
        ComboBox::from_label("Device")
            .selected_text(wb.cycles_device.label())
            .show_ui(ui, |ui| {
                for device in CyclesDevice::ALL {
                    ui.selectable_value(&mut wb.cycles_device, device, device.label());
                }
            });
        fields.property_number(
            ui,
            "Samples",
            &mut wb.cycles_samples,
            128,
            1..=4096,
            (1., 0, ""),
        );
        fields.property_number(
            ui,
            "Bounces",
            &mut wb.cycles_bounces,
            6,
            0..=32,
            (1., 0, ""),
        );
    }
    ui.checkbox(&mut s.denoise, "Denoise")
        .on_hover_text("Edge-aware bilateral filter");
    ui.checkbox(&mut s.transparent, "Transparent film");
    if !s.transparent {
        ui.horizontal(|ui| {
            ui.checkbox(&mut wb.custom_background, "Background");
            if wb.custom_background {
                ui.color_edit_button_srgb(&mut wb.background);
            }
        });
    }
    if wb.engine != Engine::Workbench {
        fields.property_number(
            ui,
            "Exposure",
            &mut wb.exposure,
            0.,
            -6.0..=6.,
            (0.05, 2, ""),
        );
        fields.property_number(ui, "Sun", &mut wb.sunlight, 3.2, 0.0..=16., (0.05, 2, ""));
        fields.property_number(
            ui,
            "Environment",
            &mut wb.environment,
            0.8,
            0.0..=4.,
            (0.05, 2, ""),
        );
        if wb.engine == Engine::Eevee {
            ui.checkbox(&mut wb.eevee_shadows, "Shadows");
        }
    } else {
        ui.checkbox(&mut wb.shadows, "Shadows");
        ui.checkbox(&mut wb.cavity, "Cavity");
        ui.checkbox(&mut wb.outline, "Outline");
    }
    ui.collapsing("Animation output", |ui| {
        ui.checkbox(&mut s.timeline_range, "Use timeline range");
        if !s.timeline_range {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    DragValue::new(&mut s.start)
                        .range(-100_000..=1_000_000)
                        .prefix("From "),
                );
                ui.add(
                    DragValue::new(&mut s.end)
                        .range(-100_000..=1_000_000)
                        .prefix("To "),
                );
            });
        }
        ui.add(DragValue::new(&mut s.step).range(1..=10000).prefix("Step "));
        if ui.button("Choose Folder…").clicked()
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            s.folder = path;
        }
        ui.weak(s.folder.display().to_string());
        ui.label("Filename prefix");
        ui.text_edit_singleline(&mut s.prefix);
        format_picker(ui, &mut s.format);
        ui.checkbox(&mut s.resume, "Skip existing frames");
    });
}

fn compositor(
    ui: &mut Ui,
    id: NodeId,
    c: &mut Compositor,
    busy: bool,
    fields: &mut crate::ui::Parameters,
) {
    if c.op == Op::Image {
        if ui.button("Open Image…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "jpg", "jpeg", "exr"])
                .pick_file()
        {
            c.path = path;
        }
        ui.label(c.path.display().to_string());
    }
    if c.op.is_file() {
        format_picker(ui, &mut c.format);
        ui.checkbox(&mut c.sequence, "Write with animation");
        if c.sequence {
            ui.weak(format!(
                "Saves a separate sequence in the Render folder using the prefix node_{id}_."
            ));
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Render and Save As…"))
            .clicked()
        {
            request(ui.ctx(), Request::Export(id, c.format));
        }
    }
    if c.op.is_pass() {
        ComboBox::from_label("Pass")
            .selected_text(c.pass.name())
            .show_ui(ui, |ui| {
                for pass in passes::Pass::ALL {
                    ui.selectable_value(&mut c.pass, pass, pass.name());
                }
            });
    }
    let modes = c.op.modes();
    if !modes.is_empty() {
        ComboBox::from_id_salt("operation")
            .selected_text(modes[c.mode])
            .show_ui(ui, |ui| {
                for (i, &name) in modes.iter().enumerate() {
                    ui.selectable_value(&mut c.mode, i, name);
                }
            });
    }
    let colors: &[&str] = match c.op {
        Op::Balance => &["Lift", "Gamma", "Gain"],
        Op::Ramp => &["Start", "End"],
        Op::Color => &["Color"],
        Op::Key => &["Key color"],
        _ => &[],
    };
    for (&name, color) in colors.iter().zip(&mut c.colors) {
        ui.horizontal(|ui| {
            ui.color_edit_button_rgb(color);
            ui.label(name);
        });
    }
    for (value, &(label, default, lo, hi)) in c.values.iter_mut().zip(c.op.controls()) {
        fields.property_number(
            ui,
            label,
            value,
            default,
            lo..=hi,
            (((hi - lo) as f64 / 250.).clamp(0.001, 1.), 3, ""),
        );
    }
    match c.op {
        Op::Composite => {
            ui.weak("Final output for connected renders");
        }
        Op::Viewer => {
            ui.weak("Preview this branch in the Render Viewer");
        }
        Op::Denoise => {
            ui.weak("Edge-aware bilateral filter");
        }
        Op::Glare => {
            ui.weak("Fog glow around bright areas");
        }
        _ => {}
    }
}
