use super::*;

pub(super) fn show(
    ui: &mut Ui,
    graph: &mut Graph,
    id: NodeId,
    selected: &mut Vec<NodeId>,
    fields: &mut Parameters,
    objects: &mut Objects,
) {
    let surface = graph.surface_splines(graph.get(id).unwrap());
    let node = graph.get_mut(id).unwrap();
    let mut add = None;
    if node.kind.point_pairs() {
        property_toggle(ui, "Sync Cameras", &mut node.sync_cameras, false);
    }
    match &mut node.kind {
        Kind::SelectPointPairs(data) => {
            section(ui, "Landmarks", |ui| {
                let [left, right] = data.points.each_ref().map(Vec::len);
                let rect = property(ui, "Complete pairs");
                right_value(ui, rect, left.min(right));
                Frame::NONE.inner_margin(Margin::symmetric(16,4)).show(ui,|ui| {
                    ui.weak("Click each mesh in matching order. Drag a marker to move it. Ctrl-click removes both points of a pair.");
                    if left!=right {
                        ui.colored_label(PINK,format!("Pick {} more on {}.",left.abs_diff(right),if left<right {"Floating"} else {"Fixed"}));
                    }
                    ui.horizontal(|ui|{
                        if ui.add_enabled(left+right>0,Button::new("Remove last")).clicked() {
                            data.remove(left.max(right)-1);
                        }
                        if ui.add_enabled(left+right>0,Button::new("Clear pairs")).clicked() {
                            *data = Default::default();
                        }
                    });
                });
            });
        }
        Kind::SplinesToPointPairs(s) => {
            if surface {
                section(ui, "Surface splines", |ui| {
                    objects.spline_pair_tools(ui, id, s)
                });
            }
            section(ui, "Spline sampling", |ui| {
                fields.integer(ui, "Per spline", &mut s.samples, 16, 2..=256);
                property_toggle(ui, "Reverse fixed", &mut s.reverse, false);
                fields.property_number(
                    ui,
                    "Closed offset",
                    &mut s.phase,
                    0.,
                    0.0..=1.,
                    (0.005, 3, ""),
                );
                ui.weak("Samples are spaced by distance along each spline. Offset shifts the seam on closed fixed curves.");
            });
            let node = graph.get(id).unwrap();
            let Kind::SplinesToPointPairs(settings) = &node.kind else {
                unreachable!()
            };
            let scenes = graph.pair_scenes(node);
            let count = if surface {
                graph
                    .models
                    .surface_drawing(id, &scenes, settings)
                    .pairs
                    .as_ref()
                    .map(|p| p.points[0].len())
                    .map_err(|&e| e)
            } else {
                settings.sample(&scenes[0], &scenes[1]).map(|p| p.len())
            };
            match count {
                Ok(count) => {
                    let rect = property(ui, "Point pairs");
                    right_value(ui, rect, count);
                }
                Err(message) => {
                    ui.colored_label(PINK, message);
                }
            }
        }
        Kind::RigidAlignment(s) => {
            section(ui, "Fit transform", |ui| {
                property_toggle(ui, "Translation", &mut s.translation, true);
                property_toggle(ui, "Rotation", &mut s.rotation, true);
                property_toggle(ui, "Uniform scale", &mut s.scale, false);
                ui.weak(
                    "Fit Floating to Fixed. Pick at least three widely spaced pairs for rotation.",
                );
            });
        }
        Kind::SoftAlignment(s) => {
            section(ui, "Surface fitting", |ui| {
                fields.integer(ui, "Iterations", &mut s.iterations, 8, 1..=64);
                fields.property_number(
                    ui,
                    "Strength",
                    &mut s.strength,
                    1.,
                    0.0..=1.,
                    (0.01, 2, ""),
                );
                fields.distance(ui, "Max distance", &mut s.distance, 0., 0.0..=1e9);
                ui.weak("Zero distance allows any match. Use a floating vertex attribute to limit the result.");
            });
            section(ui, "Weights", |ui| {
                for (title, v, default) in [
                    ("Surface", &mut s.surface, 1.),
                    ("Point pairs", &mut s.landmarks, 100.),
                    ("Start smooth", &mut s.smooth_start, 10.),
                    ("End smooth", &mut s.smooth_end, 0.2),
                ] {
                    fields.property_number(ui, title, v, default, 0.0..=10000., (0.05, 2, ""));
                }
                ui.weak("Higher smoothness keeps neighboring vertices moving together. Set Surface to zero for a landmark-only fit.");
            });
        }
        _ => unreachable!(),
    }
    let kind = &graph.get(id).unwrap().kind;
    if kind.alignment() {
        graph.evaluate_node(id);
        if let Some(message) = graph.models.error(id, 0) {
            ui.colored_label(PINK, message);
        }
    }
    if !matches!(kind, Kind::SoftAlignment(_)) {
        section(ui, "Create alignment", |ui| {
            if kind.point_pairs() && ui.button("+ Rigid Alignment").clicked() {
                add = Some(Kind::RigidAlignment(Default::default()));
            }
            if ui.button("+ Soft Alignment").clicked() {
                add = Some(Kind::SoftAlignment(Default::default()));
            }
            if matches!(kind, Kind::SplinesToPointPairs(_)) && !surface {
                ui.weak("Connect the two meshes to the new alignment node. Place each guide on its mesh in world space.");
            }
        });
    }
    if let Some(kind) = add {
        *selected = vec![graph.add(kind, Some(id))];
        ui.ctx().request_repaint();
    }
}

fn right_value(ui: &Ui, rect: Rect, count: usize) {
    right(ui.painter(), rect.right_center(), count, 14., TEXT);
}
