use super::*;
use crate::graph::{Constraint, ConstraintKind, SnapMode, TrackAxis};

struct Switch {
    id: NodeId,
    mode: SnapMode,
    key: bool,
    status: Id,
}

impl Switch {
    fn apply(self, ui: &Ui, graph: &mut Graph) {
        let status = match graph.snap_ik(self.id, self.mode, self.key) {
            Ok(Some(id)) => Some((
                MUTED,
                format!(
                    "Keyed on {}. The viewport is using a different timeline.",
                    graph.get(id).unwrap().name
                ),
            )),
            Ok(None) => None,
            Err(message) => Some((PINK, message)),
        };
        ui.data_mut(|d| {
            d.remove::<(Color32, String)>(self.status);
            if let Some(message) = status {
                d.insert_temp(self.status, message);
            }
        });
        ui.ctx().request_repaint();
    }
}

fn snap_buttons(
    ui: &mut Ui,
    node: &crate::graph::Node,
    influence: f32,
    action: &mut Option<Switch>,
) {
    if node.inputs[1].is_none() {
        ui.weak("Choose a target to switch between IK and FK.");
        return;
    }
    let status = ui.make_persistent_id(("ik snap", node.id));
    let amount = if node.muted { 0. } else { influence };
    ui.horizontal_wrapped(|ui| {
        let mode = if node.muted {
            "IK muted".to_owned()
        } else if amount == 0. {
            "FK active".to_owned()
        } else if amount == 1. {
            "IK active".to_owned()
        } else {
            format!("{:.0}% IK", amount * 100.)
        };
        ui.colored_label(PURPLE, mode);
        for (mode, label, active, hint) in [
            (
                SnapMode::Fk,
                "Snap to FK",
                amount == 0.,
                "Copy the displayed pose to the bone rotations and set IK influence to zero.",
            ),
            (
                SnapMode::Ik,
                "Snap to IK",
                amount == 1.,
                "Match the target and pole to this pose and enable full IK.",
            ),
        ] {
            let response = ui
                .add_enabled(!active, Button::new(label))
                .on_hover_text(format!(
                    "{hint}\nShift-click to key the switch. Auto Key also records it."
                ))
                .on_disabled_hover_text("This mode is already active.");
            if response.clicked() {
                *action = Some(Switch {
                    id: node.id,
                    mode,
                    key: ui.input(|i| i.modifiers.shift),
                    status,
                });
            }
        }
        if ui.available_width() > 112. {
            ui.weak("Shift-click to key");
        }
    });
    if let Some((color, message)) = ui.data(|d| d.get_temp::<(Color32, String)>(status)) {
        ui.colored_label(color, message);
    }
}

pub(super) fn stack(ui: &mut Ui, graph: &mut Graph, id: NodeId, selected: &mut Vec<NodeId>) {
    section(ui, "Constraints", |ui| {
        let head = graph.get(id).unwrap().constraint_stack();
        let mut mute = None;
        let mut add = None;
        let mut switch = None;
        Frame::new()
            .inner_margin(Margin::symmetric(12, 4))
            .show(ui, |ui| {
                for (i, node) in graph.stack_nodes(head).into_iter().enumerate() {
                    ui.push_id(node.id, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!("{:02}", i + 1));
                            if ui
                                .selectable_label(false, &node.name)
                                .on_hover_text("Edit constraint")
                                .clicked()
                            {
                                *selected = vec![node.id];
                            }
                            if ui.selectable_label(node.muted, "Mute").clicked() {
                                mute = Some(node.id);
                            }
                            if let Kind::Constraint(c) = node.kind {
                                if !c.kind.limit() && node.inputs[1].is_none() {
                                    ui.colored_label(PINK, "No target");
                                } else {
                                    ui.weak(format!("{:.0}%", c.influence * 100.));
                                }
                            }
                        });
                        if let Kind::Constraint(c) = node.kind
                            && node.ik()
                        {
                            snap_buttons(ui, node, c.influence, &mut switch);
                        }
                    });
                }
                if head.is_some() {
                    crate::timeline::request_fk_bake(ui);
                }
                ui.menu_button("+ Add constraint", |ui| {
                    for kind in ConstraintKind::ALL {
                        if kind == ConstraintKind::Ik && !graph.get(id).unwrap().bone() {
                            continue;
                        }
                        if ui.button(kind.name()).clicked() {
                            add = Some(kind);
                            ui.close();
                        }
                    }
                });
            });
        if let Some(node) = mute {
            graph.toggle_mute(&[node]);
        }
        if let Some(switch) = switch {
            switch.apply(ui, graph);
        }
        if let Some(kind) = add {
            let new = graph.add_from_selection(Kind::Constraint(Constraint::new(kind)), selected);
            *selected = vec![new];
        }
    });
}

pub(super) fn show(
    ui: &mut Ui,
    graph: &mut Graph,
    id: NodeId,
    selected: &mut Vec<NodeId>,
    fields: &mut Parameters,
) {
    let node = graph.get(id).unwrap();
    let Kind::Constraint(mut c) = node.kind else {
        return;
    };
    let old_length = c.ik.chain_length;
    let mut muted = node.muted;
    let mut target = node.inputs.get(1).copied().flatten();
    let previous = target;
    let mut pole = node.inputs.get(2).copied().flatten();
    let previous_pole = pole;
    let mut switch = None;
    let downstream = if node.ik() {
        graph.ik_excluded(id, c.ik.chain_length)
    } else {
        graph.downstream(id)
    };
    section(ui, "Constraint", |ui| {
        Frame::new().inner_margin(Margin::symmetric(12, 4)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.toggle_value(&mut muted, "Mute").on_hover_text("Bypass only this constraint (M)");
                ui.weak("Owner");
                let mut connected = false;
                for owner in graph.constraint_owners(id) {
                    connected = true;
                    if ui.button(&owner.name).on_hover_text("Show the constraint stack").clicked() {
                        *selected = vec![owner.id];
                    }
                }
                if !connected { ui.colored_label(PINK, if node.ik() { "Connect the purple output to the last bone" } else { "Connect the purple output to a Bone or Transform" }); }
                if connected { crate::timeline::request_fk_bake(ui); }
            });
            if !c.kind.limit() {
                let picker = |ui: &mut Ui, title: &'static str, value: &mut Option<NodeId>, other, empty: &'static str| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(title);
                        ComboBox::from_id_salt(title).width((ui.available_width()-8.).clamp(110.,260.))
                            .selected_text(value.and_then(|id| graph.get(id)).map_or(empty, |n| n.name.as_str()))
                            .truncate().show_ui(ui, |ui| {
                                ui.selectable_value(value, None, "Disconnected");
                                for n in graph.nodes.iter().filter(|n| n.pose_node() && Some(n.id) != other && !downstream.contains(&n.id)) {
                                    ui.selectable_value(value, Some(n.id), &n.name);
                                }
                            });
                    });
                };
                picker(ui, "Target", &mut target, pole, "Choose bone or transform…");
                if node.ik() {
                    picker(ui, "Pole target", &mut pole, target, "Optional bend guide");
                    snap_buttons(ui, node, c.influence, &mut switch);
                }
            }
            if c.kind == ConstraintKind::ChildOf {
                ui.horizontal_wrapped(|ui| {
                    let inverse = target.and_then(|id| graph.parent_inverse(id));
                    if ui.add_enabled(inverse.is_some(), Button::new("Set Inverse"))
                        .on_hover_text("Keep the incoming pose at this frame and follow the target’s subsequent motion")
                        .on_disabled_hover_text("Connect a target with nonzero scale")
                        .clicked() {
                        c.inverse = inverse;
                    }
                    if ui.add_enabled(c.inverse.is_some(), Button::new("Clear Inverse")).clicked() {
                        c.inverse = None;
                    }
                });
            }
            if c.kind.copy_channels() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Space");
                    ui.selectable_value(&mut c.local, false, "World").on_hover_text("Use the bone head or Transform pivot in world space");
                    ui.selectable_value(&mut c.local, true, "Local").on_hover_text("Copy the target’s pose channels directly");
                    ui.checkbox(&mut c.offset, "Offset").on_hover_text("Add location, compose rotation and multiply scale with the incoming pose");
                });
            }
            if c.kind.copy_channels() || c.kind.limit() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Axes");
                    for (axis, enabled) in ["X","Y","Z"].into_iter().zip(&mut c.axes) {
                        ui.toggle_value(enabled, axis);
                    }
                    if c.kind.limit() { ui.weak("Local channels"); }
                });
            }
            if c.kind == ConstraintKind::DampedTrack {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Track axis");
                    for axis in TrackAxis::ALL {
                        ui.selectable_value(&mut c.track, axis, axis.label());
                    }
                });
            }
        });
        fields.property_number(
            ui,
            "Influence",
            &mut c.influence,
            1.,
            0.0..=1.,
            (0.01, 3, ""),
        );
        if c.kind == ConstraintKind::LimitDistance {
            fields.distance(ui, "Distance", &mut c.distance, 1., 0.0..=f32::MAX);
        }
        if node.ik() {
            fields.integer(ui, "Chain length", &mut c.ik.chain_length, 2, 0..=256);
            fields.property_number(
                ui,
                "Pole angle",
                &mut c.ik.pole_angle,
                0.,
                -360000.0..=360000.,
                (0.5, 2, "°"),
            );
            fields.integer(ui, "Iterations", &mut c.ik.iterations, 32, 1..=128);
            ui.weak("Length 0 includes every parent. The last bone’s tip follows the target.");
        }
    });
    if c.kind.limit() {
        let defaults = Constraint::new(c.kind);
        let format = match c.kind {
            ConstraintKind::LimitRotation => (0.5, 2, "°"),
            ConstraintKind::LimitScale => (0.01, 3, ""),
            _ => (0.01, 3, " m"),
        };
        for (title, values, defaults) in [
            ("Minimum", &mut c.min, defaults.min),
            ("Maximum", &mut c.max, defaults.max),
        ] {
            fields.keys.group = title.to_owned();
            section(ui, title, |ui| {
                for (i, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                    ui.add_enabled_ui(c.axes[i], |ui| {
                        fields.property_number(
                            ui,
                            label,
                            &mut values[i],
                            defaults[i],
                            f32::MIN..=f32::MAX,
                            format,
                        );
                    });
                }
            });
        }
        fields.keys.group.clear();
    }
    if muted != node.muted {
        graph.toggle_mute(&[id]);
    }
    graph.get_mut(id).unwrap().kind = Kind::Constraint(c);
    if old_length != c.ik.chain_length && !graph.check_ik_length(id, old_length) {
        ui.colored_label(
            PINK,
            "This chain length would create a circular IK dependency.",
        );
    }
    if target != previous {
        if let Some(target) = target {
            graph.connect(target, id, 1);
        } else {
            graph.disconnect(id, 1);
        }
    }
    if pole != previous_pole {
        if let Some(pole) = pole {
            graph.connect(pole, id, 2);
        } else {
            graph.disconnect(id, 2);
        }
    }
    if let Some(switch) = switch {
        switch.apply(ui, graph);
    }
}
