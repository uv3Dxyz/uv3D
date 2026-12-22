use super::*;
use crate::graph::{BranchPosition, Part, Scene, SplineBranch, SplineRef};
use glam::Vec3;

fn position_editor(
    ui: &mut Ui,
    fields: &mut Parameters,
    s: &Spline,
    position: &mut BranchPosition,
) {
    let mut point = matches!(position, BranchPosition::Point(_));
    let field = property(ui, "");
    let modes = Rect::from_min_max(
        pos2(ui.max_rect().left() + 14., field.top()),
        field.left_bottom() - vec2(6., 0.),
    );
    let mid = modes.center().x;
    for (enabled, label, range) in [
        (true, "Point", modes.left()..=mid - 1.),
        (false, "Path %", mid + 1. ..=modes.right()),
    ] {
        let rect = Rect::from_x_y_ranges(range, modes.y_range());
        if ui
            .place(rect, Button::selectable(point == enabled, label))
            .clicked()
        {
            point = enabled;
        }
    }
    // Numeric fields normally capture drags on the label too. Keep this
    // field's drag area clear of the two mode buttons.
    let mut number = ui.new_child(UiBuilder::new().max_rect(field));
    if point {
        let count = s.points.len() as u32;
        let mut index = match *position {
            BranchPosition::Point(i) => (i + 1).min(count),
            BranchPosition::Percent(t) => (t * (count - 1) as f32 / 100.).round() as u32 + 1,
        };
        fields.number(&mut number, field, &mut index, 1, 1..=count, (0.2, 0, ""))
            .on_hover_text("Parent control point. On NURBS and B-Splines the junction follows the smooth path.");
        *position = BranchPosition::Point(index - 1);
    } else {
        let mut percent = match *position {
            BranchPosition::Point(_) => {
                let segments = s.mesh_vertex_count() - usize::from(!s.cyclic);
                (position.sample_index(s) * 100. / segments as f64) as f32
            }
            BranchPosition::Percent(t) => t,
        };
        fields
            .number(
                &mut number,
                field,
                &mut percent,
                50.,
                0.0..=100.,
                (0.25, 2, " %"),
            )
            .on_hover_text("Position along the parent spline, from start to end");
        *position = BranchPosition::Percent(percent);
    }
}

// Start with an editable tip off the parent in the default XZ view. Fan
// successive branches out so several from one point remain easy to pick.
fn new_branch(parent: &Part, position: BranchPosition, siblings: usize) -> Spline {
    let path = parent.spline_path().unwrap();
    let at = position.sample_index(parent.spline.as_ref().unwrap());
    let i = at.floor() as usize;
    let j = (i + 1).min(path.len() - 1);
    let origin = path[i].lerp(path[j], at.fract() as f32);
    let tangent = path[j] - path[j - 1];
    let normal = tangent.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
    let angle = siblings as f32 * 2.4;
    let tip = origin + glam::Quat::from_rotation_y(angle) * normal * 1.5;
    Spline::polyline([origin.into(), tip.into()], false)
}

fn attachment_row(
    ui: &mut Ui,
    fields: &mut Parameters,
    parts: &[Part],
    branch: &mut SplineBranch,
    parent: Option<usize>,
    child: Option<usize>,
) -> bool {
    let caption = match (parent, child) {
        (Some(p), Some(c)) if parts[c].branch.is_some_and(|link| link.parent(c) == p) => {
            format!(
                "{} {} → {}",
                c + 1,
                if branch.end { "end" } else { "start" },
                p + 1
            )
        }
        _ => "Inactive branch".to_owned(),
    };
    let field = property(ui, &caption);
    if ui.place(field, Button::new("Disconnect")).clicked() {
        return false;
    }
    if let Some(p) = parent {
        ui.collapsing("Edit attachment", |ui| {
            filter_choice(ui, "Endpoint", &mut branch.end, &[false, true], |end| {
                if end { "End" } else { "Start" }
            });
            position_editor(
                ui,
                fields,
                parts[p].spline.as_ref().unwrap(),
                &mut branch.position,
            );
        });
    }
    true
}

pub(crate) fn branches(
    ui: &mut Ui,
    fields: &mut Parameters,
    graph: &mut Graph,
    objects: &Objects,
    id: NodeId,
    scene: &Scene,
) -> Option<u32> {
    let parts = &scene.parts;
    let node = graph.get(id).unwrap();
    let local = matches!(node.kind, Kind::Curve(_));
    if node.branches.is_empty() && (parts.is_empty() || (!local && parts.len() < 2)) {
        return None;
    }
    let mut added = None;
    section(ui, "Branches", |ui| {
        let find = |s: &SplineRef| {
            parts
                .iter()
                .position(|p| p.key.source == s.source && p.key.slots == s.slots)
        };
        let picked = objects.active_control(scene, id);
        let key = ui.make_persistent_id("branch parent");
        let previous = ui.make_persistent_id("picked parent");
        let draft = ui.data_mut(|d| {
            let old = d.get_temp::<Option<(SplineRef, u32)>>(previous).flatten();
            d.insert_temp(previous, picked.clone());
            if old != picked
                && let Some((s, point)) = picked
            {
                return Some((s, BranchPosition::Point(point)));
            }
            d.get_temp::<(SplineRef, BranchPosition)>(key)
        });
        let (mut parent, mut position) = draft
            .and_then(|(s, p)| Some((find(&s)?, p)))
            .unwrap_or((0, BranchPosition::Percent(50.)));
        let mut connect = None;
        let mut create = false;
        if !parts.is_empty() {
            let name = |i: usize| {
                let part = &parts[i];
                let title = if part.key.source == id {
                    part.spline.as_ref().unwrap().kind.name()
                } else {
                    &graph.get(part.key.source).unwrap().name
                };
                format!("{} · {title}", i + 1)
            };
            let field = property(ui, "Parent spline");
            let response = ui.place(field, Button::new(name(parent)).truncate());
            Popup::menu(&response).show(|ui| {
                for i in 0..parts.len() {
                    if ui.selectable_value(&mut parent, i, name(i)).clicked() {
                        position = BranchPosition::Percent(50.);
                        ui.close();
                    }
                }
            });
            position_editor(
                ui,
                fields,
                parts[parent].spline.as_ref().unwrap(),
                &mut position,
            );
            ui.data_mut(|d| d.insert_temp(key, (SplineRef::from(&parts[parent].key), position)));
            ui.horizontal_wrapped(|ui| {
                ui.add_space(12.);
                if local {
                    create = ui
                        .button("+ Add branch")
                        .on_hover_text("Grow a new polyline from this position")
                        .clicked();
                }
                if parts.len() > 1 {
                    ui.menu_button("Connect spline", |ui| {
                        let candidates = graph.get(id).unwrap().branch_candidates(scene, parent);
                        if candidates.is_empty() {
                            ui.weak("No other open spline is available.");
                        }
                        for i in candidates {
                            ui.horizontal(|ui| {
                                ui.label(name(i));
                                for end in [false, true] {
                                    if ui.button(if end { "End" } else { "Start" }).clicked() {
                                        connect = Some((SplineRef::from(&parts[i].key), end));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
                }
            });
        }
        let node = graph.get_mut(id).unwrap();
        if create && let Kind::Curve(curve) = &mut node.kind {
            let source = SplineRef::from(&parts[parent].key);
            let siblings = node
                .branches
                .iter()
                .filter(|b| b.parent == source && b.position == position)
                .count();
            let slot = curve.push(new_branch(&parts[parent], position, siblings));
            connect = Some((
                SplineRef {
                    source: id,
                    slots: vec![slot],
                },
                false,
            ));
            added = Some(1);
        }
        if let Some((child, end)) = connect {
            node.branches.push(SplineBranch {
                parent: SplineRef::from(&parts[parent].key),
                child,
                end,
                position,
            });
            return;
        }
        node.branches.retain_mut(|b| {
            let parent = find(&b.parent);
            let child = find(&b.child);
            let key = ui.make_persistent_id(&b.child);
            ui.push_id(key, |ui| {
                attachment_row(ui, fields, parts, b, parent, child)
            })
            .inner
        });
    });
    added
}
