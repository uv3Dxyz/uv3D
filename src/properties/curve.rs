use super::{Parameters, line};
use crate::{
    curve::{Curve, Handle, Point},
    ui,
};
use eframe::egui::*;

pub(super) fn editor(
    ui: &mut Ui,
    fields: &mut Parameters,
    node: crate::graph::NodeId,
    curve: &mut Curve,
) {
    fields.property_number(
        ui,
        "Factor",
        &mut curve.factor,
        1.,
        0.0..=1.,
        (0.005, 3, ""),
    );
    let id = Id::unique(("remap curve", node));
    let row = line(ui, 174.);
    let rect = row.shrink2(vec2(18., 5.));
    let graph = rect.shrink(10.);
    let response = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Crosshair)
        .on_hover_text(
            "Click to add or select a point. Drag to move it. Delete removes an interior point.",
        );
    if ui::reset_requested(ui, rect) {
        curve.points = Curve::default().points;
    }
    if let Some(text) = ui::clipboard(ui, rect, || serde_json::to_string(curve).unwrap())
        && let Ok(pasted) = serde_json::from_str::<Curve>(&text)
        && pasted.valid()
    {
        *curve = pasted;
    }
    let mut selected = ui
        .data(|d| d.get_temp::<usize>(id))
        .unwrap_or(0)
        .min(curve.points.len() - 1);
    let at = |x: f32, y: f32| graph.left_bottom() + vec2(x * graph.width(), -y * graph.height());
    let coords = |p: Pos2| {
        (
            ((p.x - graph.left()) / graph.width()).clamp(0., 1.),
            ((graph.bottom() - p.y) / graph.height()).clamp(0., 1.),
        )
    };
    let nearest = |p: Pos2| {
        curve
            .points
            .iter()
            .enumerate()
            .map(|(i, k)| (i, p.distance(at(k.x, k.y))))
            .filter(|&(_, d)| d <= 9.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let hovered = response.hover_pos().and_then(nearest);
    if (response.clicked() || response.drag_started())
        && let Some(origin) = ui
            .input(|i| i.pointer.press_origin())
            .or(response.interact_pointer_pos())
    {
        if let Some(i) = nearest(origin) {
            selected = i;
        } else {
            let (x, y) = coords(origin);
            let index = curve.points.partition_point(|p| p.x < x);
            if let Some(i) = curve.points.iter().position(|p| (p.x - x).abs() < 0.001) {
                selected = i;
            } else {
                curve.points.insert(index, Point::new(x, y));
                selected = index;
            }
        }
    }
    if (response.dragged() || response.drag_stopped())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let (x, y) = coords(pointer);
        let limits = curve.x_limits(selected);
        curve.points[selected].x = x.clamp(*limits.start(), *limits.end());
        curve.points[selected].y = y;
    }
    let interior = selected > 0 && selected + 1 < curve.points.len();
    let mut delete = interior
        && response.hovered()
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete));
    ui.horizontal(|ui| {
        ui.add_space(12.);
        ui.spacing_mut().item_spacing.x = 3.;
        for (mode, label, tip) in [
            (Handle::Auto, "Auto", "Smooth tangent"),
            (
                Handle::Clamped,
                "Clamped",
                "Smooth without overshooting peaks",
            ),
            (Handle::Vector, "Vector", "Straight toward adjacent points"),
        ] {
            ui.selectable_value(&mut curve.points[selected].handle, mode, label)
                .on_hover_text(tip);
        }
        delete |= ui.add_enabled(interior, Button::new("Delete")).clicked();
        if ui.button("Reset").clicked() {
            curve.points = Curve::default().points;
            selected = 0;
            delete = false;
        }
    });
    if delete {
        curve.points.remove(selected);
        selected -= 1;
    }
    let limits = curve.x_limits(selected);
    let point = &mut curve.points[selected];
    let default_x = 0.5_f32.clamp(*limits.start(), *limits.end());
    ui.add_enabled_ui(limits.start() != limits.end(), |ui| {
        fields.property_number(
            ui,
            "X · Input",
            &mut point.x,
            default_x,
            limits,
            (0.005, 3, ""),
        );
    });
    fields.property_number(
        ui,
        "Y · Output",
        &mut point.y,
        point.x,
        0.0..=1.,
        (0.005, 3, ""),
    );
    ui.data_mut(|d| d.insert_temp(id, selected));
    let p = ui.painter();
    p.rect_filled(rect, 5, ui::CANVAS);
    for i in 0..=8 {
        let t = i as f32 / 8.;
        let col = if i % 4 == 0 { ui::FIELD } else { ui::BAR };
        p.line_segment([at(t, 0.), at(t, 1.)], (1., col));
        p.line_segment([at(0., t), at(1., t)], (1., col));
    }
    p.line_segment(
        [at(0., 0.), at(1., 1.)],
        (1., ui::MUTED.gamma_multiply(0.5)),
    );
    let samples = (0..=256)
        .map(|i| {
            let t = i as f32 / 256.;
            at(t, curve.sample(t))
        })
        .collect();
    p.line(samples, Stroke::new(2., ui::PURPLE));
    let k = curve.points[selected];
    p.line_segment(
        [at(k.x, 0.), at(k.x, 1.)],
        (1., ui::MINT.gamma_multiply(0.35)),
    );
    p.line_segment(
        [at(0., k.y), at(1., k.y)],
        (1., ui::MINT.gamma_multiply(0.35)),
    );
    for (i, k) in curve.points.iter().enumerate() {
        let color = if i == selected {
            ui::MINT
        } else if Some(i) == hovered {
            ui::PURPLE
        } else {
            ui::TEXT
        };
        p.circle(
            at(k.x, k.y),
            if i == selected { 5. } else { 4. },
            color,
            (1.5, ui::CANVAS),
        );
    }
}
