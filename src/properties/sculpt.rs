use super::*;
use crate::viewport::masking::{MaskMode, Operation};
use crate::{graph::Sculpt, viewport::ranges};

fn inset(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            ui.spacing_mut().button_padding.x = 5.;
            body(ui);
        });
}

fn layers(ui: &mut Ui, s: &mut Sculpt) {
    inset(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.button("New layer").clicked() {
                s.add(false);
            }
            if ui.button("Duplicate").clicked() {
                s.add(true);
            }
            if ui
                .add_enabled(s.can_merge(), Button::new("Merge down"))
                .on_hover_text("Combine two visible unlocked layers at their current strengths.")
                .clicked()
            {
                s.merge_down();
            }
        });
        for index in (0..s.layers().len()).rev() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    let mut selected = false;
                    let active = s.active() == index;
                    s.edit(index, |layer| {
                        ui.checkbox(&mut layer.visible, "").on_hover_text("Visible");
                        let name = if layer.name.is_empty() {
                            "Untitled"
                        } else {
                            &layer.name
                        };
                        let size = vec2((ui.available_width() - 62.).max(40.), 21.);
                        selected = ui
                            .add_sized(size, Button::selectable(active, name).truncate())
                            .clicked();
                        ui.toggle_value(&mut layer.locked, "Lock");
                    });
                    if selected {
                        s.select(index);
                    }
                })
            });
        }
        let index = s.active();
        s.edit(index, |layer| {
            ui.add(
                TextEdit::singleline(&mut layer.name)
                    .desired_width(f32::INFINITY)
                    .hint_text("Layer name"),
            );
            ui.add(
                Slider::new(&mut layer.strength, -2.0..=2.)
                    .text("Strength")
                    .step_by(0.01),
            );
        });
        let unlocked = !s.layers()[index].locked;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(index + 1 < s.layers().len(), Button::new("Up"))
                .clicked()
            {
                s.reorder(index + 1);
            }
            if ui.add_enabled(index > 0, Button::new("Down")).clicked() {
                s.reorder(index - 1);
            }
            if ui
                .add_enabled(unlocked, Button::new("Clear layer"))
                .clicked()
            {
                s.remove(true);
            }
            if ui
                .add_enabled(
                    unlocked && s.layers().len() > 1,
                    Button::new("Delete layer"),
                )
                .clicked()
            {
                s.remove(false);
            }
        });
        if s.influence() == 0. {
            ui.weak("This layer is hidden, locked or at zero strength.");
        }
    });
}

#[derive(Clone, Copy)]
enum MaskEdit {
    Clear,
    Fill,
    Invert,
    Process(Operation),
    Group,
    Field(NodeId),
    ClearSets,
    ClearColors,
}

fn mask(ui: &mut Ui, graph: &mut Graph, objects: &mut Objects, id: NodeId) {
    use MaskEdit::*;
    let brush = objects.brushes.entry(id).or_default();
    let settings = &mut objects.library.filter;
    let mut op = None;
    inset(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(brush.kind == BrushKind::Mask, "Paint mask  M")
                .clicked()
            {
                brush.kind = BrushKind::Mask;
                brush.tip.mask_mode = MaskMode::Brush;
            }
            for (name, edit) in [
                ("Clear mask", Clear),
                ("Fill mask", Fill),
                ("Invert", Invert),
                ("Grow", Process(Operation::Grow)),
                ("Shrink", Process(Operation::Shrink)),
                ("Soften", Process(Operation::Soften)),
                ("Sharpen", Process(Operation::Sharpen)),
            ] {
                if ui.button(name).clicked() {
                    op = Some(edit);
                }
            }
            let button = ui.button("From attribute…");
            Popup::menu(&button).show(|ui| {
                let mut found = false;
                for node in &graph.nodes {
                    if graph.attribute_domain(node.id) == Some(Element::Vertex) {
                        found = true;
                        if ui.button(&node.name).clicked() {
                            op = Some(Field(node.id));
                            ui.close();
                        }
                    }
                }
                if !found {
                    ui.weak("Add a vertex attribute first.");
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("Filter passes");
            ui.add(DragValue::new(&mut settings.passes).range(1..=20));
        });
        ui.collapsing("Mask by geometry", |ui| {
            ui.weak("Replace the current mask using mesh curvature or open edges.");
            ui.add(
                Slider::new(&mut settings.gain, 0.1..=200.)
                    .logarithmic(true)
                    .text("Contrast"),
            );
            ui.add(Slider::new(&mut settings.threshold, 0.0..=1.).text("Threshold"));
            ui.horizontal_wrapped(|ui| {
                for (name, action) in [
                    ("Cavities", Operation::Cavity),
                    ("Ridges", Operation::Ridges),
                    ("Curvature", Operation::Curvature),
                    ("Boundary", Operation::Boundary),
                ] {
                    if ui.button(name).clicked() {
                        op = Some(Process(action));
                    }
                }
            });
        });
        ui.weak("Dark areas are protected. Ctrl erases. Shift softens painted masks.");
        if brush.kind == BrushKind::FaceSet {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Mask this set").clicked() {
                    op = Some(Group);
                }
                if ui.button("Clear face sets").clicked() {
                    op = Some(ClearSets);
                }
            });
        }
        if brush.kind.color() && ui.button("Clear vertex colors").clicked() {
            op = Some(ClearColors);
        }
    });
    let group = brush.tip.group;
    let settings = *settings;
    let message = ui.scope_id().with(id);
    if let Some(op) = op {
        let scene = graph.evaluate_node(id);
        let mesh = matches!(op, Group | Process(_)).then(|| objects.sculpt_mesh(&scene));
        let field = if let Field(source) = op {
            graph
                .evaluated_attribute(source)
                .ok()
                .filter(|a| {
                    a.data_type.scalar() && scene.parts.iter().any(|p| a.parts.contains_key(&p.key))
                })
                .map(|a| a.into_owned())
        } else {
            None
        };
        let Kind::Sculpt(s) = &mut graph.get_mut(id).unwrap().kind else {
            return;
        };
        let invalid = matches!(op, Field(_)) && field.is_none();
        ui.data_mut(|d| d.insert_temp(message, invalid));
        match op {
            Clear => s.clear_mask(),
            Fill | Invert => s.mask_all(&scene, matches!(op, Invert)),
            _ if invalid => {}
            _ => {
                for r in ranges(&scene) {
                    let p = s.surface_mut(&r.part.key);
                    let count = r.len(Element::Vertex);
                    match op {
                        ClearColors => p.colors = Default::default(),
                        ClearSets => p.sets = Default::default(),
                        Field(_) => {
                            let a = field.as_ref().unwrap();
                            if a.parts.contains_key(&r.part.key) {
                                let weights: Vec<_> = (0..count as u32)
                                    .map(|i| a.field(&r.part.key, i).scalar().clamp(0., 1.))
                                    .collect();
                                p.mask = crate::graph::PaintField::from_values(&weights);
                            }
                        }
                        Group => {
                            let mesh = mesh.as_ref().unwrap();
                            let mut weights = vec![0.; count];
                            for (i, set) in
                                p.sets.dense(r.len(Element::Face)).into_iter().enumerate()
                            {
                                if set == group {
                                    for &v in mesh.faces.get(r.face + i) {
                                        weights[v as usize - r.first] = 1.;
                                    }
                                }
                            }
                            p.mask = crate::graph::PaintField::from_values(&weights);
                        }
                        Process(action) => {
                            p.mask = settings.evaluate(action, mesh.as_ref().unwrap(), r, &p.mask);
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        ui.ctx().request_repaint();
    }
    if ui.data(|d| d.get_temp::<bool>(message).unwrap_or_default()) {
        ui.colored_label(
            PINK,
            "Choose a scalar vertex attribute with matching mesh topology.",
        );
    }
}

pub(super) fn mask_tools(ui: &mut Ui, brush: &mut Brush) {
    inset(ui, |ui| brush.mask_options(ui));
}

pub(super) fn panels(
    ui: &mut Ui,
    graph: &mut Graph,
    objects: &mut Objects,
    id: NodeId,
    fields: &mut Parameters,
) {
    section(ui, "Sculpt layers", |ui| {
        if let Kind::Sculpt(s) = &mut graph.get_mut(id).unwrap().kind {
            layers(ui, s);
        }
    });
    section(ui, "Masking", |ui| mask(ui, graph, objects, id));
    section(ui, "Custom brush", |ui| {
        let brush = objects.brushes.entry(id).or_default();
        inset(ui, |ui| objects.library.ui(ui, id, brush));
        let tip = &mut brush.tip;
        if !brush.kind.pulls() {
            use crate::viewport::StrokeMethod;
            filter_choice(
                ui,
                "Stroke",
                &mut tip.method,
                &StrokeMethod::ALL,
                StrokeMethod::name,
            );
        }
        fields.property_number(
            ui,
            "Spacing",
            &mut tip.spacing,
            0.,
            0.0..=200.,
            (1., 0, " %"),
        );
        fields.property_number(
            ui,
            "Stabilize",
            &mut tip.stabilize,
            0.,
            0.0..=150.,
            (1., 0, " px"),
        );
        fields.property_number(ui, "Height", &mut tip.height, 0.25, 0.0..=2., (0.01, 2, ""));
        fields.property_number(
            ui,
            "Hardness",
            &mut tip.hardness,
            0.,
            0.0..=0.99,
            (0.01, 2, ""),
        );
        fields.property_number(
            ui,
            "Grazing fade",
            &mut tip.normal_fade,
            0.,
            0.0..=1.,
            (0.01, 2, ""),
        );
        if brush.kind.cloth() {
            fields.property_number(
                ui,
                "Stiffness",
                &mut tip.stiffness,
                0.6,
                0.0..=1.,
                (0.01, 2, ""),
            );
        }
        fields.property_number(
            ui,
            "Tip angle",
            &mut tip.angle,
            0.,
            -180.0..=180.,
            (1., 0, "°"),
        );
        fields.property_number(
            ui,
            "Tip scale",
            &mut tip.scale,
            1.,
            0.05..=10.,
            (0.01, 2, ""),
        );
        for (name, option) in [
            ("Tile tip", &mut tip.tile),
            ("Follow stroke", &mut tip.rake),
            ("Front faces", &mut tip.front_only),
            ("Protect open edges", &mut tip.protect_rim),
            ("Invert", &mut tip.invert),
            ("Pen radius", &mut tip.pressure_radius),
            ("Pen strength", &mut tip.pressure_strength),
        ] {
            property_toggle(ui, name, option, false);
        }
        inset(ui, |ui| {
            ui.weak("Spacing uses brush diameter. Zero uses continuous strokes.");
        });
    });
    section(ui, "Viewport shading", |ui| {
        inset(ui, |ui| {
            objects
                .sculpt_display
                .panel(ui, graph.get(id).unwrap().inputs[1].is_some());
        })
    });
}
