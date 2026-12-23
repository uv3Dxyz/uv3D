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
                let field = property(ui, "Symmetry");
                data.symmetry_controls(ui, field, |ui, value| {
                    property_toggle(ui, "Topology", value, false);
                });
                let [left, right] = data.points.each_ref().map(Vec::len);
                let rect = property(ui, "Complete pairs");
                right_value(ui, rect, left.min(right));
                Frame::NONE.inner_margin(Margin::symmetric(16, 4)).show(ui, |ui| {
                    ui.weak("Click each mesh in matching order. Drag to move. Ctrl-click removes the pair and its linked mirrors.");
                    if data.topology {
                        ui.weak("Topology follows matching polygon connections on each mesh.");
                    }
                    if left != right {
                        let pane = if left < right { "Floating" } else { "Fixed" };
                        ui.colored_label(PINK, format!("{pane} needs {} more landmarks.", left.abs_diff(right)));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(left + right > 0, Button::new("Remove last")).clicked() {
                            data.remove(left.max(right) - 1);
                        }
                        if ui.add_enabled(left + right > 0, Button::new("Clear pairs")).clicked() {
                            data.points = Default::default();
                            data.mirrors.clear();
                        }
                    });
                    if !data.mirrors.is_empty() && ui.button("Unlink mirrors")
                        .on_hover_text("Keep all existing landmarks and edit them independently.").clicked() {
                        data.mirrors.clear();
                    }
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
            let scenes = graph.models.preview(|| graph.pair_scenes(node));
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
                property_toggle(ui, "Initial pose", &mut s.initial_pose, true);
                fields.integer(ui, "Fit levels", &mut s.levels, 4, 1..=6);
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
                fields.property_number(
                    ui,
                    "Normal angle",
                    &mut s.normal_angle,
                    85.,
                    0.0..=180.,
                    (0.5, 1, "°"),
                );
                property_toggle(ui, "Prevent folds", &mut s.prevent_folds, true);
                property_toggle(ui, "Adaptive stiffness", &mut s.adaptive_stiffness, true);
                fields.integer(ui, "Detail passes", &mut s.detail_passes, 2, 0..=8);
                ui.weak("Adaptive stiffness protects short edges. Extra passes refine surface detail and can pick up scan noise.");
                if s.initial_pose {
                    ui.weak("Three or more widely spaced pairs can set the starting position, rotation and scale.");
                }
                ui.weak("Iterations run at each level. Zero distance removes the limit. Use 180° for scans with inconsistent normals.");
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
                if s.smooth_start == 0. && s.smooth_end == 0. {
                    ui.weak(
                        "Zero smoothness uses direct projection without normal or fold checks.",
                    );
                } else {
                    ui.weak("Higher smoothness preserves local shape. Lower End smooth for a closer fit. Set Surface to zero to use only point pairs.");
                }
            });
        }
        _ => unreachable!(),
    }
    let kind = &graph.get(id).unwrap().kind;
    if kind.alignment() {
        let busy = graph.models.preview(|| {
            graph.evaluate_node(id);
            graph.models.preview_incomplete()
        });
        if busy {
            ui.weak("Computing preview…");
        } else if let Some(message) = graph.models.error(id, 0) {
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
