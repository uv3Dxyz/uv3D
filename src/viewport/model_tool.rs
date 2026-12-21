//! An interactive edit owns its tentative graph. The original graph, input
//! selection and undo stack stay intact until the gesture is confirmed.
use super::{elements::Edit, operation::Numbers, *};
use crate::modeling::MAX_SEGMENTS;
use std::sync::Arc;

pub(super) struct Preview {
    graph: Graph,
    output: NodeId,
    original: Arc<Edit>,
    start: Pos2,
    pointer: Pos2,
    scale: f32,
    numbers: Numbers,
    scene: Scene,
    selection: Arc<Edit>,
    error: Option<&'static str>,
}

impl Preview {
    pub fn begin(
        graph: &Graph,
        objects: &mut Objects,
        id: NodeId,
        mut kind: Kind,
        view: &View,
        start: Pos2,
    ) -> Option<Box<Self>> {
        let (source, _, mask) = objects.model_input(graph, id)?;
        let center = objects.cache.selection_center()?;
        let original = objects.editing.get(&id)?.clone();
        let scale = view.scale_at(center).abs();
        let mut pending = graph.clone();
        let attr = pending.add(Kind::Attribute(mask), Some(source));
        *amount(&mut kind) = 0.;
        let output = pending.add(kind, Some(attr));
        let scene = pending.viewport_scene(Some(output), &[]);
        Some(Box::new(Self {
            graph: pending,
            output,
            start,
            pointer: start,
            scale,
            numbers: Numbers::default(),
            scene,
            selection: original.clone(),
            original,
            error: None,
        }))
    }

    pub fn hint(&self) -> String {
        let motion = match self.graph.get(self.output).unwrap().kind {
            Kind::Extrude(_) => "Right or up  Extend    •    Left or down  Retract",
            Kind::Bevel(_) => "Move  Width    •    Wheel  Segments",
            _ => "Move  Thickness",
        };
        format!(
            "{motion}    •    Type a value    •    Left click or Enter  Confirm    •    Right click or Esc  Cancel"
        )
    }

    fn update(&mut self, ctx: &Context) {
        let kind = &mut self.graph.get_mut(self.output).unwrap().kind;
        let delta = self.pointer - self.start;
        let (shortcut, motion) = match kind {
            Kind::Extrude(_) => ("e", delta.x - delta.y),
            Kind::Inset(_) => ("i", delta.length()),
            Kind::Bevel(_) => ("b", delta.length()),
            _ => unreachable!(),
        };
        let mut changed = false;
        ctx.input(|i| {
            self.numbers.distance_input(&i.events, shortcut);
            if let Kind::Bevel(bevel) = kind {
                for event in &i.events {
                    if let Event::MouseWheel { delta, .. } = event
                        && delta.y != 0.
                    {
                        let previous = bevel.segments;
                        bevel.segments = (previous as i32 + delta.y.signum() as i32)
                            .clamp(1, MAX_SEGMENTS as i32)
                            as u32;
                        changed |= previous != bevel.segments;
                    }
                }
            }
        });
        let value = self.numbers.distance(motion * self.scale);
        let invalid = match value {
            None => Some("Enter a valid distance up to 10,000 m"),
            Some(v) if v < 0. && !matches!(kind, Kind::Extrude(_)) => {
                Some("Use a nonnegative value")
            }
            _ => None,
        };
        if invalid.is_none()
            && let Some(v) = value
            && *amount(kind) != v
        {
            *amount(kind) = v;
            changed = true;
        }
        let zero = *amount(kind) == 0.;
        if changed {
            self.scene = self.graph.viewport_scene(Some(self.output), &[]);
            self.selection = if zero {
                self.original.clone()
            } else {
                Objects::model_result(&self.graph, self.output, &self.scene)
            };
        }
        self.error = invalid.or_else(|| {
            if zero {
                return None;
            }
            self.scene
                .parts
                .iter()
                .filter(|p| p.owner == self.output)
                .enumerate()
                .find_map(|(i, _)| self.graph.models.error(self.output, i))
        });
    }

    fn paint(&self, ui: &Ui, [head, body]: [Rect; 2], view: &Viewport, objects: &mut Objects) {
        let p = ui.painter().with_clip_rect(body);
        let mesh = objects
            .cache
            .update(&self.scene, Some((self.output, &self.selection)));
        let mesh = objects.cache.visible(mesh);
        let overlays = objects.overlays.enabled;
        renderer::paint(
            &p,
            body,
            &self.scene,
            mesh,
            renderer::Display {
                view_proj: view.view(body).vp,
                eye: view.target + view.axes().2 * if view.ortho { 10000. } else { view.distance },
                grid: overlays && view.grid,
                xray: objects.selection.xray,
                wire: overlays,
                selected: &[],
                edit: overlays.then_some(self.output),
                domain: overlays.then_some(self.selection.domain),
            },
        );
        let kind = &self.graph.get(self.output).unwrap().kind;
        let (field, value, segments) = match kind {
            Kind::Extrude(e) => ("Distance", e.distance, None),
            Kind::Inset(i) => ("Thickness", i.thickness, None),
            Kind::Bevel(b) => ("Width", b.width, Some(b.segments)),
            _ => unreachable!(),
        };
        let x = if head.width() < 580. { 46. } else { 155. };
        let at = head.left_center() + vec2(x, 0.);
        kind.style().0.draw(ui.painter(), at, 18., MINT);
        label(ui.painter(), at + vec2(18., 0.), kind.name(), 14., MINT);
        let mut readout = if self.numbers.text().is_empty() {
            format!("{field}   {value:.4} m")
        } else {
            format!("{field}   [{}] m", self.numbers.text())
        };
        if let Some(n) = segments {
            readout.push_str(&format!("    •    Segments   {n}"));
        }
        let guide = Stroke::new(1.25, Color32::from_white_alpha(180));
        p.circle(self.start, 4., BAR, guide);
        if self.pointer.distance(self.start) > 7. {
            p.extend(Shape::dashed_line(
                &[self.start, self.pointer],
                guide,
                5.,
                4.,
            ));
        }
        let text = p.layout_no_wrap(
            readout,
            FontId::monospace(14.),
            if self.error.is_some() { PINK } else { TEXT },
        );
        let rect = Rect::from_center_size(
            body.center_bottom() - vec2(0., 55.),
            text.size() + vec2(28., 16.),
        );
        p.rect(rect, 6, BAR, Stroke::new(1., LINE), StrokeKind::Inside);
        p.galley(rect.center() - text.size() * 0.5, text, TEXT);
        if let Some(message) = self.error {
            let at = body.center_bottom() - vec2(0., 91.);
            let galley = p.layout_no_wrap(message.to_string(), FontId::proportional(14.), PINK);
            p.rect_filled(
                Rect::from_center_size(at, galley.size() + vec2(22., 10.)),
                5,
                BAR,
            );
            p.galley(at - galley.size() * 0.5, galley, PINK);
        }
    }
}

fn amount(kind: &mut Kind) -> &mut f32 {
    match kind {
        Kind::Extrude(e) => &mut e.distance,
        Kind::Inset(i) => &mut i.thickness,
        Kind::Bevel(b) => &mut b.width,
        _ => unreachable!(),
    }
}

impl Viewport {
    pub(super) fn model_preview(
        &self,
        ui: &Ui,
        rects: [Rect; 2],
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
        mut preview: Box<Preview>,
    ) {
        let ctx = ui.ctx();
        ctx.set_cursor_icon(CursorIcon::Crosshair);
        if let Some(pos) = ctx.pointer_interact_pos() {
            preview.pointer = pos;
        }
        preview.update(ctx);
        preview.paint(ui, rects, self, objects);
        if preview.error.is_none()
            && ctx.input(|i| i.pointer.primary_clicked() || i.key_pressed(Key::Enter))
        {
            *selected = vec![preview.output];
            *graph = preview.graph;
            objects.editing.insert(preview.output, preview.selection);
            ctx.request_repaint();
        } else {
            objects.modeling = Some(preview);
        }
    }
}
