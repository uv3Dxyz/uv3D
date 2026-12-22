use super::{pick::Picker, *};
use crate::modeling::{Connectivity, LoopCut, MAX_CUTS};

pub(super) struct PickCut {
    id: NodeId,
    replace: bool,
    settings: Option<LoopCut>,
    projection: Option<(Picker, Connectivity)>,
}

impl PickCut {
    pub fn new(id: NodeId, replace: bool) -> Self {
        Self {
            id,
            replace,
            settings: None,
            projection: None,
        }
    }
}

impl Viewport {
    pub(super) fn pick_cut(
        &self,
        ui: &Ui,
        [head, body]: [Rect; 2],
        graph: &mut Graph,
        selected: &mut Vec<NodeId>,
        objects: &mut Objects,
        tool: &mut PickCut,
    ) -> bool {
        let ctx = ui.ctx();
        let Some(node) = graph.get(tool.id) else {
            return true;
        };
        let (source, initial) = if tool.replace {
            let (Kind::LoopCut(settings), Some(src)) = (&node.kind, node.inputs[0]) else {
                return true;
            };
            (src, *settings)
        } else {
            (graph.transform_output(node.id), LoopCut::default())
        };
        let scene = graph.evaluate_node(source);
        if scene.parts.is_empty()
            || ctx.input(|i| {
                i.key_pressed(Key::Escape)
                    || i.pointer.secondary_pressed()
                    || i.events.contains(&Event::WindowFocused(false))
            })
        {
            ctx.request_repaint();
            return true;
        }
        let settings = tool.settings.get_or_insert(initial);
        let mesh = objects.mesh(&scene, None);
        let view = self.view(body);
        if tool.projection.as_ref().is_none_or(|(picker, _)| {
            !picker.matches(&view) || !std::ptr::eq(picker.mesh(), mesh.as_ref())
        }) {
            tool.projection = Some((
                Picker::new(&view, &scene, mesh.clone()),
                Connectivity::new(&mesh),
            ));
        }
        let p = ui.painter().with_clip_rect(body);
        renderer::paint(
            &p,
            body,
            &scene,
            mesh.clone(),
            renderer::Display {
                view_proj: view.vp,
                eye: self.target + self.axes().2 * if self.ortho { 10000. } else { self.distance },
                grid: objects.overlays.enabled && self.grid,
                xray: false,
                wire: true,
                selected: &[],
                edit: None,
                domain: None,
            },
        );
        let (picker, connectivity) = tool.projection.as_ref().unwrap();
        let mut hint = "Hover an edge";
        let mut valid = false;
        if let Some(pos) = ctx.pointer_interact_pos().filter(|p| body.contains(*p)) {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            ctx.input(|i| {
                for event in &i.events {
                    if let Event::MouseWheel { delta, .. } = event
                        && delta.y != 0.
                    {
                        settings.cuts = (settings.cuts as i32 + delta.y.signum() as i32)
                            .clamp(1, MAX_CUTS as i32)
                            as u32;
                    }
                }
            });
            if let Some(edge) = picker
                .loop_edge(pos)
                .and_then(|pair| connectivity.edge(pair))
                && let Some((index, r)) = ranges(&scene)
                    .enumerate()
                    .find(|(_, r)| (r.edge..r.edge + r.len(Element::Edge)).contains(&edge))
            {
                settings.part = index as u32 + 1;
                settings.edge = (edge - r.edge) as u32 + 1;
                match connectivity.ring(&mesh, edge) {
                    Err(message) => hint = message,
                    Ok(ring) => {
                        let screen = |point| view.screen(r.part.model.transform_point3(point));
                        ring.preview(&mesh, *settings, |a, b| {
                            let line = [screen(a), screen(b)];
                            p.line_segment(line, (4., Color32::from_black_alpha(160)));
                            p.line_segment(line, (2., Color32::from_rgb(255, 215, 70)));
                        });
                        valid = true;
                        hint = "Click to confirm";
                    }
                }
            }
        }
        label(
            ui.painter(),
            head.left_center() + vec2(155., 0.),
            format!(
                "Loop Cut    ·    {} {}",
                settings.cuts,
                if settings.cuts == 1 { "cut" } else { "cuts" }
            ),
            14.,
            MINT,
        );
        label(&p, body.left_top() + vec2(16., 21.), hint, 14., TEXT);
        if valid && ctx.input(|i| i.pointer.primary_clicked()) {
            let output = if tool.replace {
                graph.get_mut(tool.id).unwrap().kind = Kind::LoopCut(*settings);
                tool.id
            } else {
                let output = graph.add(Kind::LoopCut(*settings), Some(source));
                *selected = vec![output];
                output
            };
            if objects.editing(tool.id) {
                let old = ranges(&scene)
                    .nth(settings.part as usize - 1)
                    .unwrap()
                    .len(Element::Vertex);
                objects.select_new_loops(&graph.evaluate_node(output), output, *settings, old);
            }
            ctx.request_repaint();
            return true;
        }
        false
    }
}
