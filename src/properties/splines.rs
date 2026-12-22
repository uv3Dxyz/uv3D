use super::*;
use crate::geometry::splines::{ControlEdit, Curve, CurvePrimitive, Spline, SplineType};
use std::sync::Arc;

mod branches;
pub(super) use branches::branches;

pub(super) fn primitive(ui: &mut Ui, fields: &mut Parameters, primitive: &mut CurvePrimitive) {
    match primitive {
        CurvePrimitive::Circle { radius, resolution } => section(ui, "Geometry", |ui| {
            fields.distance(
                ui,
                "Radius",
                radius,
                CurvePrimitive::RADIUS,
                CurvePrimitive::RADIUS_RANGE,
            );
            fields.integer(
                ui,
                "Resolution",
                resolution,
                CurvePrimitive::RESOLUTION,
                CurvePrimitive::RESOLUTION_RANGE,
            );
        }),
        CurvePrimitive::Line { start, end } => {
            fields.location_with_default(ui, "Start", start, CurvePrimitive::START);
            fields.location_with_default(ui, "End", end, CurvePrimitive::END);
        }
    }
}

pub(super) fn show(
    ui: &mut Ui,
    fields: &mut Parameters,
    graph: &mut Graph,
    objects: &mut Objects,
    id: NodeId,
) {
    // Follow viewport picks, but allow browsing the other points in the inspector.
    let scene = if objects.editing(id) || matches!(graph.get(id).unwrap().kind, Kind::Curve(_)) {
        graph.evaluate_node(id)
    } else {
        Default::default()
    };
    let picked = objects
        .active_control(&scene, id)
        .and_then(|(s, i)| (s.source == id).then(|| (s.slots.last().copied(), i)));
    let key = ui.make_persistent_id("viewport point");
    let changed = ui.data_mut(|d| {
        let old = d.get_temp::<Option<(Option<usize>, u32)>>(key).flatten();
        d.insert_temp(key, picked);
        (old != picked).then_some(picked).flatten()
    });
    let mut expose = false;
    let node = graph.get_mut(id).unwrap();
    let edit = match &mut node.kind {
        Kind::Curve(curve) => {
            let inputs = node.inputs.iter().flatten().count();
            let (mut index, removed) = collection(ui, curve, inputs, changed);
            let key = ui.make_persistent_id("local spline");
            if let Some(slot) = removed {
                ui.data_mut(|d| d.insert_temp(key, index));
                graph.edit_controls(id, Some(slot), ControlEdit::RemoveSpline);
                return;
            }
            let added = branches(ui, fields, graph, objects, id, &scene);
            drop(scene);
            let node = graph.get_mut(id).unwrap();
            let Kind::Curve(curve) = &mut node.kind else {
                unreachable!()
            };
            if added.is_some() {
                index = curve.splines.len() - 1;
            }
            ui.data_mut(|d| d.insert_temp(key, index));
            let Some((slot, s)) = curve.splines.get_mut(index) else {
                return;
            };
            let point =
                added.or_else(|| changed.and_then(|(id, i)| (id == Some(*slot)).then_some(i)));
            let attached = node
                .branches
                .iter()
                .find(|b| b.child.source == id && b.child.slots == [*slot])
                .map(|b| b.end);
            ui.push_id(*slot, |ui| {
                editor(ui, fields, s, true, point, attached, &mut expose)
            })
            .inner
            .map(|change| (Some(*slot), change))
        }
        Kind::Spline(s) => {
            drop(scene);
            editor(
                ui,
                fields,
                s,
                false,
                changed.map(|(_, i)| i),
                None,
                &mut expose,
            )
            .map(|edit| (None, edit))
        }
        _ => return,
    };
    if let Some((slot, edit)) = edit {
        graph.edit_controls(id, slot, edit);
    }
    if expose {
        objects.set_mode(graph, id, Mode::Edit);
        objects.toggle_expose();
        ui.ctx().request_repaint();
    }
}

fn collection(
    ui: &mut Ui,
    curve: &mut Curve,
    inputs: usize,
    picked: Option<(Option<usize>, u32)>,
) -> (usize, Option<usize>) {
    let mut removed = None;
    let key = ui.make_persistent_id("local spline");
    let mut index = ui.data(|d| d.get_temp::<usize>(key)).unwrap_or_default();
    if let Some((Some(slot), _)) = picked
        && let Some(i) = curve.splines.iter().position(|(id, _)| *id == slot)
    {
        index = i;
    }
    section(ui, "Splines", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.);
            ui.menu_button("+ Add spline", |ui| {
                for t in SplineType::ALL {
                    if ui.button(t.name()).clicked() {
                        curve.add(t);
                        index = curve.splines.len() - 1;
                        ui.close();
                    }
                }
            });
            ui.weak(format!(
                "{inputs} connected  ·  {} local",
                curve.splines.len()
            ));
        });
        if curve.splines.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(12.);
                ui.weak(if inputs == 0 {
                    "Use Add spline to create the first spline."
                } else {
                    "Add a local spline to the connected curves."
                });
            });
            return;
        }
        index = index.min(curve.splines.len() - 1);
        ui.horizontal(|ui| {
            ui.add_space(12.);
            ComboBox::from_id_salt("local splines")
                .selected_text(format!(
                    "{}   {}",
                    index + 1,
                    curve.splines[index].1.kind.name()
                ))
                .show_ui(ui, |ui| {
                    for (i, (_, s)) in curve.splines.iter().enumerate() {
                        ui.selectable_value(
                            &mut index,
                            i,
                            format!("{}   {}", i + 1, s.kind.name()),
                        );
                    }
                });
            if ui.button("Remove spline").clicked() {
                let (slot, _) = curve.splines.remove(index);
                curve.materials.remove(&slot);
                removed = Some(slot);
                index = index.saturating_sub(1);
            }
        });
    });
    (index, removed)
}

fn editor(
    ui: &mut Ui,
    fields: &mut Parameters,
    data: &mut Arc<Spline>,
    local: bool,
    picked: Option<u32>,
    attached: Option<bool>,
    expose: &mut bool,
) -> Option<ControlEdit> {
    let mut edit = None;
    let spline = Arc::make_mut(data);
    let key = ui.make_persistent_id("control point");
    let mut index = picked
        .map(|i| i + 1)
        .or_else(|| ui.data(|d| d.get_temp::<u32>(key)))
        .unwrap_or(1)
        .clamp(1, spline.points.len() as u32);
    section(ui, "Spline", |ui| {
        if local && spline.points.len() <= Spline::MAX_POINTS {
            filter_choice(
                ui,
                "Type",
                &mut spline.kind,
                &SplineType::ALL,
                SplineType::name,
            );
        }
        property_toggle(ui, "Cyclic", &mut spline.cyclic, false);
        if spline.kind != SplineType::Polyline {
            fields.integer(
                ui,
                "Resolution",
                &mut spline.resolution,
                16,
                1..=Spline::MAX_RESOLUTION,
            );
        }
        if matches!(spline.kind, SplineType::Nurbs | SplineType::BSpline) {
            let max = spline.max_degree();
            fields.integer(ui, "Degree", &mut spline.degree, 3.min(max), 1..=max);
        }
    });
    section(ui, "Control points", |ui| {
        fields.integer(ui, "Point", &mut index, 1, 1..=spline.points.len() as u32);
        ui.horizontal(|ui| {
            ui.add_space(12.);
            if ui
                .add_enabled(
                    spline.points.len() < spline.point_limit(),
                    Button::new("+ Add point"),
                )
                .on_hover_text("Insert after the active point")
                .clicked()
            {
                let i = index as usize;
                let mut next = spline.points[i - 1].clone();
                let a = glam::Vec3::from(next.position);
                let b = if i < spline.points.len() || spline.cyclic {
                    let p = &spline.points[i % spline.points.len()];
                    next.weight = (next.weight + p.weight) * 0.5;
                    (a + glam::Vec3::from(p.position)) * 0.5
                } else {
                    a + (a - glam::Vec3::from(spline.points[i - 2].position))
                };
                next.position = b.into();
                edit = Some(ControlEdit::Insert(i as u32));
                spline.points.insert(i, next);
                index += 1;
            }
            if ui
                .add_enabled(spline.points.len() > 2, Button::new("Remove point"))
                .clicked()
            {
                edit = Some(ControlEdit::Remove(index - 1));
                spline.points.remove(index as usize - 1);
                spline.degree = spline.degree.min(spline.max_degree());
                index = index.min(spline.points.len() as u32);
            }
            ui.weak(format!("{} points", spline.points.len()));
        });
        if spline.kind == SplineType::Nurbs {
            fields.property_number(
                ui,
                "Weight",
                &mut spline.points[index as usize - 1].weight,
                1.,
                0.001..=1000.,
                (0.01, 3, ""),
            );
            ui.horizontal_wrapped(|ui| {
                ui.add_space(12.);
                *expose = ui.button("Expose knots")
                    .on_hover_text("Show NURBS knots in Edit Mode (K). Click anywhere on the path to create a movable corner.")
                    .clicked();
                if let Ok(i) = spline.corners.binary_search(&(index - 1)) {
                    if ui.button("Smooth corner")
                        .on_hover_text("Release this corner and keep the added controls")
                        .clicked()
                    {
                        spline.corners.remove(i);
                    }
                } else if !spline.corners.is_empty() {
                    ui.weak(format!("{} exposed", spline.corners.len()));
                }
            });
        }
    });
    spline.update_corners(edit);
    ui.data_mut(|d| d.insert_temp(key, index));
    let pinned = !spline.cyclic
        && attached.is_some_and(|end| index == if end { spline.points.len() as u32 } else { 1 });
    let point = &mut spline.points[index as usize - 1];
    if pinned {
        ui.weak("This endpoint follows its parent spline.");
    } else {
        fields.location(ui, "Position", &mut point.position);
    }
    if spline.kind == SplineType::Bezier {
        fields.location(ui, "Left handle offset", &mut point.left);
        fields.location(ui, "Right handle offset", &mut point.right);
    }
    edit
}
