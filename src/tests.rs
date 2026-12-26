//! Exercise the real panel widgets without a window or graphics driver.
use super::*;
use crate::{
    geometry::{Primitive, Tube},
    graph::{Attribute, Element, Kind, Material, Transform},
};
use eframe::App;

mod addons;
mod alignment;
mod attribute_files;
mod attributes;
mod blend_shape;
mod bone_deform;
mod bones;
mod camera;
mod commands;
mod constraints;
mod conversion;
mod curve_primitives;
mod drivers;
mod filters;
mod graph_editor;
mod join_attributes;
mod join_curve;
mod keymap;
mod materials;
mod mesh_tools;
mod modal_tools;
mod modeling_nodes;
mod node_tools;
mod obj_files;
mod panels;
mod parameters;
pub(crate) mod performance;
mod project;
mod proportional;
mod remap;
mod render;
mod sculpt;
mod selection;
mod snapping;
mod splines;
mod timeline;
mod transform_reuse;
mod transforms;
mod typed_attributes;
mod wire_cut;

struct Harness {
    ctx: Context,
    studio: Studio,
    size: Vec2,
    labels: Vec<(String, Pos2)>,
    clipboard: Option<String>,
}

impl Harness {
    fn new(size: Vec2) -> Self {
        let ctx = Context::default();
        ui::style(&ctx);
        let mut h = Self {
            ctx,
            studio: Studio {
                selected: vec![1],
                ..Default::default()
            },
            size,
            labels: Vec::new(),
            clipboard: None,
        };
        h.frame(vec![]);
        h
    }

    fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(raw, |ui| {
            self.studio.ui(ui, &mut eframe::Frame::_new_kittest());
        });
        self.labels = output
            .shapes
            .iter()
            .filter_map(|s| {
                if let Shape::Text(text) = &s.shape {
                    Some((
                        text.galley.text().to_owned(),
                        text.pos + text.galley.size() * 0.5,
                    ))
                } else {
                    None
                }
            })
            .collect();
        for command in output.platform_output.commands {
            if let OutputCommand::CopyText(text) = command {
                self.clipboard = Some(text);
            }
        }
        output.textures_delta.clear();
    }

    fn pointer_button(&mut self, button: PointerButton, pos: Pos2, pressed: bool) {
        let event = Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: self.ctx.input(|i| i.modifiers),
        };
        self.frame(vec![Event::PointerMoved(pos), event]);
    }

    fn drag(&mut self, button: PointerButton, from: Pos2, to: Pos2) {
        self.pointer_button(button, from, true);
        self.frame(vec![Event::PointerMoved(to)]);
        self.pointer_button(button, to, false);
        self.frame(vec![]);
    }

    fn click(&mut self, pos: Pos2) {
        self.drag(PointerButton::Primary, pos, pos);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![Event::ModifiersChanged(modifiers), event(true)]);
        self.frame(vec![event(false), Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn tab_search(&mut self, at: Pos2, query: &str) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.key(Key::Tab, Modifiers::NONE);
        assert!(Popup::is_any_open(&self.ctx));
        assert!(self.ctx.text_edit_focused());
        self.frame(vec![Event::Text(query.to_owned())]);
    }

    fn label(&self, name: &str) -> Pos2 {
        self.labels
            .iter()
            .rev()
            .find(|(text, _)| text == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .1
    }

    fn add(&mut self, kind: &str) -> NodeId {
        // The Math operation picker may also be showing "Add".
        let header = self
            .labels
            .iter()
            .find(|(text, _)| text == "Add")
            .unwrap()
            .1;
        self.click(header);
        assert!(Popup::is_any_open(&self.ctx));
        self.click(self.label(kind));
        assert!(!Popup::is_any_open(&self.ctx));
        *self.studio.selected.last().unwrap()
    }

    fn knot(&self) -> Tube {
        let Primitive::Tube(shape) = self.studio.graph.evaluate().parts[0].shape else {
            panic!("expected tube")
        };
        shape
    }

    fn only_cube(&mut self) -> NodeId {
        self.click(self.label("Scene"));
        self.click(self.label("Clear graph"));
        self.add("Cube")
    }

    fn rect(&self, id: impl std::hash::Hash + std::fmt::Debug) -> Rect {
        self.ctx.read_response(Id::unique(id)).unwrap().rect
    }

    fn node(&self, id: NodeId) -> Rect {
        self.rect(("node", id))
    }
}

#[test]
fn node_editor_has_no_bake_actions_or_shortcut() {
    let mut h = transforms::cube();
    let cube = h.studio.selected[0];
    let curve = h.add("NURBS");
    for selected in [vec![curve], vec![cube]] {
        h.studio.selected = selected.clone();
        h.frame(vec![Event::PointerMoved(h.rect("canvas").center())]);
        let before = h.studio.graph.clone();
        h.key(Key::B, Modifiers::CTRL);
        assert_eq!(before, h.studio.graph);
        assert_eq!(selected, h.studio.selected);
    }
    h.click(h.label("Edit"));
    h.label("Duplicate selection");
    h.label("Shift+D");
    assert!(!h.labels.iter().any(|(s, _)| s.contains("Bake")));
    h.key(Key::Escape, Modifiers::NONE);
    h.tab_search(h.rect("canvas").center(), "empty curve");
    h.label("No matching nodes");
}

#[test]
fn box_select_shift_toggle_and_pan() {
    let mut h = Harness::new(vec2(1440., 920.));
    let start = h.node(1).min - Vec2::splat(18.);
    let end = h.node(2).max + Vec2::splat(18.);
    h.drag(PointerButton::Primary, end, start);
    assert_eq!(h.studio.selected, [1, 2]);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(h.node(1).center());
    assert_eq!(h.studio.selected, [2]);
    h.click(h.node(3).center());
    assert_eq!(h.studio.selected, [2, 3]);
    h.drag(PointerButton::Primary, start, h.node(1).center());
    assert_eq!(h.studio.selected, [2, 3, 1]);
    h.label("3 selected");
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let before = h.node(1).center();
    h.drag(PointerButton::Middle, start, start + vec2(32., -16.));
    assert_eq!(h.node(1).center(), before + vec2(32., -16.));
    assert_eq!(h.studio.selected, [2, 3, 1]);
    h.click(start);
    assert!(h.studio.selected.is_empty());
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn escape_restores_selection_during_a_live_box_drag() {
    let mut h = Harness::new(vec2(1440., 920.));
    let area = h.rect("canvas").shrink(18.);
    h.pointer_button(PointerButton::Primary, area.min, true);
    h.frame(vec![Event::PointerMoved(area.max)]);
    assert_eq!(h.studio.selected, [1, 2, 3]);
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, area.max, false);
    assert_eq!(h.studio.selected, [1]);
}

#[test]
fn group_drag_snaps_only_the_grabbed_node_and_undo_moves_every_node_back() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.studio.graph.get_mut(2).unwrap().position = [7., 87.];
    h.frame(vec![]);
    let initial = h.studio.graph.clone();
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(h.node(2).center());
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let from = h.node(1).center();
    let to = from + vec2(45., 37.);
    h.pointer_button(PointerButton::Primary, from, true);
    h.frame(vec![Event::PointerMoved(from + vec2(20., 20.))]);
    h.ctx.input_mut(|i| i.time += 2.);
    h.frame(vec![]);
    h.frame(vec![Event::PointerMoved(to)]);
    h.pointer_button(PointerButton::Primary, to, false);
    assert_eq!(h.studio.selected, [2, 1]);
    assert_eq!(h.studio.graph.get(1).unwrap().position, [40., 40.]);
    assert_eq!(h.studio.graph.get(2).unwrap().position, [47., 127.]);
    assert_eq!(h.studio.graph.get(3), initial.get(3));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn duplicate_rewires_copies_in_reverse_selection_order_and_delete_is_undoable() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.node(3).center());
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(h.node(2).center());
    h.key(Key::D, Modifiers::SHIFT);
    assert_eq!(h.studio.selected, [4, 5]);
    assert!(h.studio.editor.placing());
    let place = h.rect("canvas").right_center() - vec2(95., 0.);
    h.frame(vec![Event::PointerMoved(place)]);
    h.frame(vec![]);
    assert!(h.node(5).center().distance(place) < 16.);
    h.click(place);
    assert!(!h.studio.editor.placing());
    let g = &h.studio.graph;
    assert_eq!(g.get(4).unwrap().inputs, [Some(5)]);
    assert_eq!(g.get(5).unwrap().inputs, [Some(1), None]);
    assert_eq!(g.get(3).unwrap().inputs, [Some(2)]);
    assert_eq!(g.evaluate().parts.len(), 2);
    assert_eq!(g.get(5).unwrap().position[0], g.get(4).unwrap().position[0]);
    assert_eq!(
        g.get(4).unwrap().position[1] - g.get(5).unwrap().position[1],
        80.
    );
    let copies = g.clone();
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.studio.graph.nodes, Graph::default().nodes);
    assert!(h.studio.selected.is_empty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, copies);
    assert_eq!(h.studio.selected, [4, 5]);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.nodes, Graph::default().nodes);
}

#[test]
fn deleting_multiple_modifiers_bypasses_the_chain_and_restores_the_preview() {
    let mut g = Graph::default();
    let tail = g.add(Kind::Transform(Default::default()), Some(3));
    g.remove(&[3, 2]);
    assert_eq!(g.get(tail).unwrap().inputs, [Some(1), None]);
    assert!(!g.get(1).unwrap().visible);
    let mut g = Graph::default();
    g.remove(&[2, 3]);
    assert!(g.get(1).unwrap().visible);
    assert_eq!(g.evaluate().parts.len(), 1);
}

#[test]
fn tab_search_follows_the_pointer_until_placed_and_duplicate_can_cancel() {
    let mut h = Harness::new(vec2(1440., 920.));
    let at = h.rect("canvas").min + vec2(104., 36.);
    h.tab_search(at, "CuBE");
    h.label("Cube");
    h.frame(vec![Event::PointerMoved(at + vec2(200., 80.))]);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(h.studio.selected, [4]);
    assert_eq!(
        h.studio.graph.get(4).unwrap().kind,
        Kind::Source(Primitive::CUBE)
    );
    assert!(h.studio.editor.placing());
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![]);
    assert!(h.node(4).center().distance(at) < 16.);
    h.click(at);
    let placed = h.studio.graph.clone();
    h.key(Key::D, Modifiers::SHIFT);
    assert_eq!(h.studio.selected, [5]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.selected, [4]);
    assert_eq!(h.studio.graph, placed);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, Graph::default());
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, placed);
}

#[test]
fn search_handles_arrow_navigation_no_results_and_escape() {
    let mut h = Harness::new(vec2(940., 620.));
    let at = h.rect("canvas").center();
    h.tab_search(at, "missing");
    h.key(Key::D, Modifiers::SHIFT);
    h.key(Key::Delete, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    h.label("No matching nodes");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(h.studio.graph, Graph::default());
    assert_eq!(h.studio.selected, [1]);
    h.tab_search(at, "tor");
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(
        h.studio.graph.get(4).unwrap().kind,
        Kind::Source(Primitive::Tube(Tube::TORUS))
    );
    h.drag(PointerButton::Secondary, at, at);
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn cancelling_clicked_menu_entry_restores_wiring_visibility_and_selection() {
    let mut h = Harness::new(vec2(1440., 920.));
    for (query, label) in [("tr", "Transform"), ("jm", "Join Mesh")] {
        h.tab_search(h.rect("canvas").center(), query);
        h.frame(vec![]);
        h.click(h.label(label));
        assert!(h.studio.editor.placing());
        assert_eq!(h.studio.graph.nodes.len(), 4);
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.studio.selected, [1]);
        assert_eq!(h.studio.graph, Graph::default());
        assert!(!h.studio.history.has_undo(&h.studio.graph));
    }
}

#[test]
fn control_click_solos_a_preview_without_changing_selection() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(h.rect(("visibility", 2_u64)).center());
    assert_eq!(h.studio.selected, [1]);
    assert_eq!(
        h.studio
            .graph
            .nodes
            .iter()
            .filter(|n| n.visible)
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        [2]
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn viewport_pick_selects_the_visible_output_and_misses_the_hole() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(pos2(488., 456.));
    assert_eq!(h.studio.selected, [3]);
    h.click(pos2(458., 354.));
    assert!(h.studio.selected.is_empty());
    h.click(h.rect(("visibility", 3_u64)).center());
    h.click(h.rect(("visibility", 2_u64)).center());
    h.click(pos2(488., 456.));
    assert_eq!(h.studio.selected, [2]);
    h.add("Cube");
    let join = h.add("Join Mesh");
    h.click(h.node(1).center());
    h.click(pos2(488., 456.));
    assert_eq!(h.studio.selected, [join]);
}

#[test]
fn picking_prefers_the_front_cube_in_both_projections_and_moves_it() {
    let mut h = Harness::new(vec2(1440., 920.));
    let front = h.only_cube();
    let back = h.add("Cube");
    let back_output = h.studio.graph.add_transform(
        back,
        Transform {
            translation: [0., 2.5, 0.],
            ..Default::default()
        },
        None,
    );
    let initial = h.studio.graph.clone();
    h.frame(vec![]);
    let center = h.rect("orbit").center();
    h.click(center);
    assert_eq!(h.studio.selected, [front]);
    h.click(h.label("Perspective"));
    h.click(h.label("Orthographic"));
    h.click(h.node(back).center());
    h.click(center);
    assert_eq!(h.studio.selected, [front]);
    let camera = h.studio.camera.clone();
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.drag(PointerButton::Primary, center, center + vec2(80., 16.));
    assert!(h.studio.camera == camera);
    let moved = h.studio.graph.get(h.studio.selected[0]).unwrap();
    assert_eq!(moved.inputs, [Some(front), None]);
    assert!(matches!(moved.kind, Kind::Transform(t) if t.translation[0]>0.));
    assert_eq!(h.studio.graph.get(back_output), initial.get(back_output));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, initial);
}

#[test]
fn mode_is_per_node_and_hidden_edit_preview_does_not_change_visibility() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.label("Object Mode"));
    h.click(h.label("Edit Mode"));
    assert!(h.studio.objects.editing(1));
    h.click(h.node(3).center());
    h.label("Object Mode");
    h.click(h.node(1).center());
    h.label("Edit Mode");
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(!h.studio.objects.editing(1));
    assert_eq!(h.studio.graph, Graph::default());
    assert!(!h.studio.history.has_undo(&h.studio.graph));
}

#[test]
fn solo_exits_a_hidden_preview_and_viewport_delete_does_not_remove_an_edited_node() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.studio.graph, Graph::default());
    assert!(h.studio.objects.editing(1));
    h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
    h.click(h.rect(("visibility", 2_u64)).center());
    assert!(!h.studio.objects.editing(1));
    assert_eq!(h.studio.selected, [1]);
    let scene = h.studio.graph.evaluate();
    assert_eq!(scene.parts.len(), 1);
    assert_eq!(scene.parts[0].owner, 2);
}

fn vertex_mask(part: &graph::Part, index: u32) -> Attribute {
    let vertices = std::sync::Arc::<[u32]>::from([index]);
    Attribute {
        domain: Element::Vertex,
        parts: [(
            part.key.clone(),
            graph::SelectionPart {
                elements: vertices.clone(),
                vertices,
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    }
}

#[test]
fn masked_transforms_follow_copied_branches_and_are_scoped_to_their_resolution() {
    let mut graph = Graph::default();
    let source = graph.evaluate_node(1).parts.remove(0);
    let output = graph.add_transform(
        1,
        Transform {
            translation: [0., 1., 0.],
            ..Default::default()
        },
        Some(vertex_mask(&source, 7)),
    );
    let attr = graph.get(output).unwrap().inputs[1].unwrap();
    let [copy, mask, transform] = graph.duplicate(&[1, attr, output]).try_into().unwrap();
    assert_eq!(graph.get(mask).unwrap().inputs, [Some(copy)]);
    assert_eq!(
        graph.get(transform).unwrap().inputs,
        [Some(copy), Some(mask)]
    );
    let result = graph.evaluate_node(transform);
    assert_eq!(&*result.parts[0].deformations[0].vertices, &[7]);
    graph.get_mut(copy).unwrap().kind = Kind::Source(Primitive::Tube(Tube {
        sides: 12,
        ..Tube::KNOT
    }));
    assert!(
        graph.evaluate_node(transform).parts[0]
            .deformations
            .is_empty()
    );
    assert_eq!(
        graph.evaluate_node(3).parts[0].deformations[0]
            .matrix
            .w_axis
            .truncate(),
        glam::Vec3::Y
    );
}

#[test]
fn editing_one_join_input_does_not_modify_another_instance_of_the_same_source() {
    let mut graph = Graph::default();
    graph.get_mut(1).unwrap().visible = true;
    let join = graph.add(Kind::JoinMesh, None);
    let scene = graph.evaluate();
    assert_eq!(scene.parts.len(), 2);
    let transform = graph.add_transform(
        join,
        Transform {
            translation: [1., 0., 0.],
            ..Default::default()
        },
        Some(vertex_mask(&scene.parts[0], 0)),
    );
    let scene = graph.evaluate();
    assert_eq!(
        scene.parts[0].deformations[0].matrix.w_axis.truncate(),
        glam::Vec3::X
    );
    assert!(scene.parts[1].deformations.is_empty());
    assert!(graph.evaluate_node(1).parts[0].deformations.is_empty());
    let attr = graph.get(transform).unwrap().inputs[1].unwrap();
    assert!(!graph.connect(attr, transform, 0));
    assert!(!graph.connect(1, transform, 1));
    graph.remove(&[transform]);
    assert!(graph.get(join).unwrap().visible);
    assert!(!graph.get(attr).unwrap().visible);
}

#[test]
fn dragging_cube_vertices_changes_only_the_active_node_and_is_undoable() {
    let mut h = Harness::new(vec2(1440., 920.));
    let cube = h.only_cube();
    let join = h.add("Join Mesh");
    // Front upper corners in the default perspective view.
    let a = pos2(294., 420.);
    let b = pos2(582., 433.);
    h.frame(vec![Event::PointerMoved(a)]);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(h.studio.objects.editing(join));
    // The rear lower-left corner is behind the front face.
    h.click(pos2(381., 600.));
    assert_eq!(h.studio.objects.count(), 0);
    h.click(a);
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(b);
    assert_eq!(h.studio.objects.count(), 2);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let initial = h.studio.graph.clone();
    h.drag(PointerButton::Primary, b, b + vec2(0., -50.));
    let scene = h.studio.graph.evaluate();
    let output = h.studio.selected[0];
    let edits = &scene.parts[0].deformations;
    assert_eq!(&*edits[0].vertices, &[4, 5]);
    assert!(edits[0].matrix.w_axis.z > 0.);
    assert!(
        h.studio.graph.evaluate_node(cube).parts[0]
            .deformations
            .is_empty()
    );
    assert!(
        h.studio.graph.evaluate_node(join).parts[0]
            .deformations
            .is_empty()
    );
    let mesh = h.studio.objects.mesh(&scene, Some(output));
    assert!(mesh.vertices[4].position[2] > 1.);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, initial);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.evaluate().parts, scene.parts);
    assert!(h.studio.objects.editing(output));
    h.key(Key::A, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 8);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(!h.studio.objects.editing(output));
    assert_eq!(h.studio.graph.evaluate().parts, scene.parts);
}

#[test]
fn mask_transforms_in_output_space_and_respects_the_order_of_the_stack() {
    let mut graph = Graph::default();
    graph.nodes.clear();
    let cube = graph.add(Kind::Source(Primitive::CUBE), None);
    let before = graph.add_transform(
        cube,
        Transform {
            rotation: [0., 0., 90.],
            scale: [2.; 3],
            ..Transform::default()
        },
        None,
    );
    let mask = vertex_mask(&graph.evaluate().parts[0], 0);
    let masked = graph.add_transform(
        before,
        Transform {
            translation: [1., 0., 0.],
            ..Transform::default()
        },
        Some(mask),
    );
    let attr = graph.get(masked).unwrap().inputs[1].unwrap();
    graph.add_transform(
        masked,
        Transform {
            scale: [3.; 3],
            ..Transform::default()
        },
        None,
    );
    let mut objects = Objects::default();
    let mut points = |graph: &Graph| {
        let scene = graph.evaluate();
        let mesh = objects.mesh(&scene, None);
        [0, 1].map(|i| {
            scene.parts[0]
                .model
                .transform_point3(mesh.vertices[i].position.into())
        })
    };
    let [a, b] = points(&graph);
    assert!(a.abs_diff_eq(glam::vec3(9., -6., -6.), 0.0001));
    assert!(b.abs_diff_eq(glam::vec3(6., 6., -6.), 0.0001));
    graph.disconnect(masked, 1);
    assert!(points(&graph)[1].abs_diff_eq(glam::vec3(9., 6., -6.), 0.0001));
    assert!(graph.connect(attr, masked, 1));
    assert!(points(&graph)[1].abs_diff_eq(b, 0.0001));
    let Kind::Transform(t) = &mut graph.get_mut(masked).unwrap().kind else {
        panic!()
    };
    t.translation = [0., 0., 2.];
    let [modified, other] = points(&graph);
    assert!(modified.abs_diff_eq(glam::vec3(6., -6., 0.), 0.0001));
    assert!(other.abs_diff_eq(b, 0.0001));
}

#[test]
fn component_modes_box_select_visible_elements_and_convert_the_selection() {
    let mut h = Harness::new(vec2(1440., 920.));
    let id = h.only_cube();
    h.frame(vec![Event::PointerMoved(pos2(400., 530.))]);
    h.key(Key::Tab, Modifiers::NONE);
    for (key, domain, visible, total) in [
        (Key::Num1, Element::Vertex, 7, 8),
        (Key::Num2, Element::Edge, 9, 12),
        (Key::Num3, Element::Face, 3, 6),
    ] {
        h.key(key, Modifiers::NONE);
        assert_eq!(h.studio.objects.domain(id), domain);
        h.drag(PointerButton::Primary, pos2(228., 320.), pos2(668., 763.));
        assert_eq!(h.studio.objects.count(), visible, "{domain:?}");
        h.key(Key::A, Modifiers::NONE);
        assert_eq!(h.studio.objects.count(), total);
    }
    h.click(pos2(440., 550.));
    assert_eq!(h.studio.objects.count(), 1);
    h.key(Key::Num2, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 4);
    h.key(Key::Num1, Modifiers::NONE);
    assert_eq!(h.studio.objects.count(), 4);
    h.click(h.label("Face"));
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos2(480., 399.));
    assert_eq!(h.studio.objects.count(), 2);
    h.click(pos2(480., 399.));
    assert_eq!(h.studio.objects.count(), 1);
    assert_eq!(h.studio.graph.nodes.len(), 1);
}

#[test]
fn edge_selection_ignores_diagonals_and_shift_box_extends_the_set() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.only_cube();
    h.frame(vec![Event::PointerMoved(pos2(440., 555.))]);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Num2, Modifiers::NONE);
    h.click(pos2(442., 560.));
    assert_eq!(h.studio.objects.count(), 0);
    h.click(pos2(433., 426.));
    assert_eq!(h.studio.objects.count(), 1);
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.click(pos2(437., 701.));
    assert_eq!(h.studio.objects.count(), 2);
    h.drag(PointerButton::Primary, pos2(250., 510.), pos2(320., 600.));
    assert_eq!(h.studio.objects.count(), 3);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.key(Key::G, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(pos2(330., 600.))]);
    h.key(Key::Enter, Modifiers::NONE);
    let scene = h.studio.graph.evaluate();
    assert_eq!(scene.parts[0].deformations[0].vertices.len(), 4);
}

#[test]
fn modal_transforms_preview_then_create_an_attribute_and_transform_together() {
    for key in [Key::G, Key::R, Key::S] {
        let mut h = Harness::new(vec2(1440., 920.));
        let cube = h.only_cube();
        let start = pos2(490., 570.);
        h.frame(vec![Event::PointerMoved(start)]);
        h.key(Key::Tab, Modifiers::NONE);
        h.key(Key::Num3, Modifiers::NONE);
        h.click(start);
        let original = h.studio.graph.clone();
        let to = pos2(542., 490.);
        h.key(key, Modifiers::NONE);
        assert!(h.studio.objects.busy());
        h.frame(vec![Event::PointerMoved(to)]);
        let draft = h.studio.graph.transform_output(cube);
        assert_ne!(draft, cube);
        assert_eq!(h.studio.selected, [draft]);
        assert_eq!(h.studio.objects.domain(draft), Element::Face);
        assert!(h.studio.objects.preview_transform(draft).is_some());
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.studio.selected, [cube]);
        assert!(!h.studio.objects.busy());
        assert_eq!(h.studio.graph, original);
        h.frame(vec![Event::PointerMoved(start)]);
        h.key(key, Modifiers::NONE);
        h.click(to);
        assert!(!h.studio.objects.busy());
        let graph = &h.studio.graph;
        assert_eq!(graph.nodes.len(), 3);
        let output = graph.transform_output(cube);
        assert_eq!(h.studio.selected, [output]);
        assert!(h.studio.objects.editing(cube));
        let node = graph.get(output).unwrap();
        let Kind::Transform(t) = node.kind else {
            panic!()
        };
        assert_eq!(node.inputs[0], Some(cube));
        let attr = graph.get(node.inputs[1].unwrap()).unwrap();
        let Kind::Attribute(a) = &attr.kind else {
            panic!()
        };
        assert_eq!(a.domain, Element::Face);
        assert_eq!(attr.inputs, [Some(cube)]);
        assert_eq!(a.count(), 1);
        let part = a.parts.values().next().unwrap();
        assert_eq!(&*part.elements, &[2]);
        assert_eq!(&*part.vertices, &[0, 1, 4, 5]);
        assert_eq!(t.pivot, [0., -1., 0.]);
        assert!(match key {
            Key::G => t.translation != [0.; 3],
            Key::R => t.rotation != [0.; 3],
            Key::S => t.scale != [1.; 3],
            _ => false,
        });
        let scene = graph.evaluate();
        let mesh = h.studio.objects.mesh(&scene, Some(output));
        assert_ne!(mesh.vertices[4].position, [-1., -1., 1.]);
        assert_eq!(mesh.vertices[6].position, [-1., 1., 1.]);
        assert!(h.studio.objects.editing(output));
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.graph, original);
        assert_eq!(h.studio.selected, [cube]);
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.studio.selected, [output]);
        assert!(h.studio.objects.editing(output));
        assert_eq!(h.studio.objects.domain(output), Element::Face);
        assert_eq!(h.studio.objects.count(), 1);
        assert_eq!(h.studio.graph.evaluate().parts, scene.parts);
    }
}

#[test]
fn object_shortcuts_reuse_the_unmasked_transform_and_right_click_cancels() {
    let mut h = Harness::new(vec2(1440., 920.));
    let cube = h.only_cube();
    let mut transform = None;
    h.frame(vec![Event::PointerMoved(pos2(350., 450.))]);
    h.key(Key::G, Modifiers::NONE);
    h.drag(PointerButton::Secondary, pos2(480., 455.), pos2(480., 455.));
    assert_eq!(h.studio.graph.nodes.len(), 1);
    assert!(!h.studio.objects.busy());
    for key in [Key::G, Key::R, Key::S] {
        h.frame(vec![Event::PointerMoved(pos2(350., 450.))]);
        h.key(key, Modifiers::NONE);
        h.frame(vec![Event::PointerMoved(pos2(465., 500.))]);
        h.key(Key::Enter, Modifiers::NONE);
        let output = h.studio.graph.transform_output(cube);
        assert_eq!(h.studio.selected, [output]);
        assert!(!h.studio.objects.editing(output));
        assert_eq!(*transform.get_or_insert(output), output);
        assert_eq!(
            h.studio.graph.get(output).unwrap().inputs,
            [Some(cube), None]
        );
    }
    assert_eq!(h.studio.graph.nodes.len(), 2);
    assert!(h.studio.graph.evaluate().parts[0].deformations.is_empty());
}

#[test]
fn searchable_add_button_matches_initials_and_tab_is_scoped_to_the_graph() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(!Popup::is_any_open(&h.ctx));
    h.click(h.label("Add"));
    h.frame(vec![Event::Text("JM".into())]);
    assert!(!h.labels.iter().any(|(label, _)| label == "Cube"));
    h.click(h.label("Join Mesh"));
    assert_eq!(h.studio.graph.get(4).unwrap().kind, Kind::JoinMesh);
    assert_eq!(h.studio.selected, [4]);
}

#[test]
fn layout_stacks_the_graph_above_properties_on_the_right() {
    for size in [vec2(1440., 920.), vec2(940., 620.)] {
        let h = Harness::new(size);
        let canvas = h.rect("canvas");
        let viewport = h.rect("orbit");
        let split = h.rect("height");
        assert!(viewport.right() < canvas.left());
        assert_eq!(viewport.top(), canvas.top());
        assert_eq!(split.left(), canvas.left());
        assert!(split.center().y > canvas.bottom());
        assert!(viewport.bottom() > split.bottom() + 200.);
        let mut top = canvas.top();
        for id in [1, 2, 3] {
            let node = h.node(id);
            assert!(node.top() > top && node.bottom() < canvas.bottom());
            assert!((node.center().x - canvas.center().x).abs() < 1.);
            top = node.bottom();
        }
    }
}

#[test]
fn edit_geometry_select_node_and_undo() {
    let mut h = Harness::new(vec2(1440., 920.));
    let before = h.knot();
    let radius = pos2(1320., h.label("Radius").y);
    h.drag(PointerButton::Primary, radius, radius + vec2(30., 0.));
    assert!(h.knot().radius > before.radius);
    h.click(pos2(1340., 24.));
    assert_eq!(h.knot(), before);
    h.click(pos2(1373., 24.));
    assert!(h.knot().radius > before.radius);
    h.click(pos2(1414., h.label("Turns (P)").y));
    assert_eq!(h.knot().p, before.p + 1);
    let transform = h.node(2).center();
    h.click(transform);
    assert_eq!(h.studio.selected, [2]);
    h.drag(
        PointerButton::Primary,
        transform,
        transform + vec2(20., 27.),
    );
    assert!(h.node(2).center().y > transform.y);
}

#[test]
fn viewport_navigation_leaves_the_graph_unchanged() {
    let mut h = Harness::new(vec2(1440., 920.));
    let start = pos2(550., 320.);
    let end = pos2(610., 340.);
    h.drag(PointerButton::Middle, start, end);
    let orbit = h.studio.camera.clone();
    assert!(orbit != Viewport::default());
    h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    h.drag(PointerButton::Middle, start, end);
    h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(h.studio.camera != orbit);
    let pan = h.studio.camera.clone();
    h.click(h.rect("orbit").right_top() - vec2(58., 20.));
    assert!(h.studio.camera != pan);
    assert_eq!(h.studio.graph, Graph::default());
}

#[test]
fn disconnect_and_rewire_a_socket() {
    let mut h = Harness::new(vec2(1440., 920.));
    let source = h.node(1).center_bottom();
    let input = h.node(3).center_top();
    h.drag(PointerButton::Secondary, input, input);
    assert!(h.studio.graph.evaluate().parts.is_empty());
    h.drag(PointerButton::Primary, source, input);
    assert_eq!(h.studio.graph.get(3).unwrap().inputs, [Some(1)]);
    assert_eq!(h.studio.graph.evaluate().parts.len(), 1);
    h.drag(PointerButton::Primary, input, h.node(2).center_bottom());
    assert_eq!(h.studio.graph.get(3).unwrap().inputs, [Some(2)]);
}

#[test]
fn join_group_socket_adds_in_either_direction_and_removes_one_named_link() {
    let mut h = Harness::new(vec2(1440., 920.));
    let cube = h.add("Cube");
    assert_eq!(h.studio.graph.evaluate().counts(), (8200, 16396));
    let size = h.label("Size") + vec2(300., 0.);
    h.drag(PointerButton::Primary, size, size + vec2(50., 0.));
    assert!(
        matches!(h.studio.graph.get(cube).unwrap().kind,Kind::Source(Primitive::Cube{size}) if size>2.)
    );
    let shift = h.add("Transform");
    assert_eq!(
        h.studio.graph.get(shift).unwrap().inputs,
        [Some(cube), None]
    );
    let joined = h.add("Join Mesh");
    assert_eq!(
        h.studio.graph.get(joined).unwrap().inputs,
        [Some(3), Some(shift), None]
    );
    assert_eq!(h.studio.graph.evaluate().counts(), (8200, 16396));
    let group = h.node(joined).left_top() + vec2(h.node(joined).width() / 3., 0.);
    assert_eq!(h.studio.graph.get(joined).unwrap().input_socket_count(), 2);
    h.drag(PointerButton::Secondary, group, group);
    h.label("Disconnect mesh");
    h.click(h.label("Transform.001"));
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(h.studio.graph.evaluate().counts(), Tube::KNOT.counts());
    h.drag(PointerButton::Primary, h.node(shift).center_bottom(), group);
    assert_eq!(h.studio.graph.evaluate().counts(), (8200, 16396));
    let two_inputs = h.studio.graph.clone();
    h.drag(PointerButton::Primary, group, h.node(cube).center_bottom());
    assert_eq!(h.studio.graph.evaluate().counts(), (8208, 16408));
    assert_eq!(
        h.studio.graph.get(joined).unwrap().inputs,
        [Some(3), Some(shift), Some(cube), None]
    );
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.graph, two_inputs);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.studio.graph.evaluate().parts.len(), 3);
}

#[test]
fn join_stays_compact_from_zero_to_many_meshes() {
    let mut h = Harness::new(vec2(1440., 920.));
    let cube = h.only_cube();
    let join = h.add("Join Mesh");
    let group = h.node(join).left_top() + vec2(h.node(join).width() / 3., 0.);
    h.drag(PointerButton::Secondary, group, group);
    assert!(!Popup::is_any_open(&h.ctx));
    assert!(h.studio.graph.evaluate_node(join).parts.is_empty());
    // Both ends of the wider hit area should work while the group is empty or full.
    h.drag(
        PointerButton::Primary,
        h.node(cube).center_bottom(),
        group - vec2(13., 0.),
    );
    let g = &mut h.studio.graph;
    for _ in 0..15 {
        let next = g.add(Kind::Source(Primitive::CUBE), None);
        assert!(g.connect(next, join, 0));
    }
    assert_eq!(g.evaluate_node(join).parts.len(), 16);
    assert_eq!(g.get(join).unwrap().input_socket_count(), 2);
    assert!(g.validate().is_ok());
    h.frame(vec![]);
    assert_eq!(h.node(join).width(), h.node(cube).width());
    h.drag(
        PointerButton::Secondary,
        group + vec2(13., 0.),
        group + vec2(13., 0.),
    );
    h.label("Disconnect mesh");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(h.studio.graph.evaluate_node(join).parts.len(), 16);
}

#[test]
fn visibility_is_independent_of_selection_and_undoable() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.rect(("visibility", 3_u64)).center());
    assert!(h.studio.graph.evaluate().parts.is_empty());
    assert_eq!(h.studio.selected, [1]);
    h.studio.history_step(false);
    assert_eq!(h.studio.graph.evaluate().parts.len(), 1);
    h.click(h.rect(("visibility", 1_u64)).center());
    assert_eq!(h.studio.graph.evaluate().parts.len(), 2);
}

#[test]
fn grid_settings_control_node_drag_in_graph_coordinates() {
    let mut h = Harness::new(vec2(1440., 920.));
    let arrow = h.rect("canvas").right_top() - vec2(54., 20.);
    h.click(arrow);
    for (name, dx) in [("Grid width", 40.), ("Grid height", 20.)] {
        let field = h.label(name) + vec2(93., 0.);
        h.drag(PointerButton::Primary, field, field + vec2(dx, 0.));
    }
    h.click(arrow);
    let at = h.node(1).center();
    h.drag(PointerButton::Primary, at, at + vec2(45., 37.));
    assert_eq!(h.studio.graph.get(1).unwrap().position, [40., 30.]);
    h.click(arrow - vec2(26., 0.));
    let at = h.node(1).center();
    h.drag(PointerButton::Primary, at, at + vec2(11., 11.));
    assert_eq!(h.studio.graph.get(1).unwrap().position, [50., 40.]);
}

#[test]
fn empty_graph_can_be_rebuilt() {
    let mut h = Harness::new(vec2(1440., 920.));
    h.click(h.label("Scene"));
    h.click(h.label("Clear graph"));
    assert!(h.studio.graph.nodes.is_empty());
    assert!(h.studio.selected.is_empty());
    let id = h.add("Cube");
    assert!(h.node(id).is_positive());
    assert_eq!(h.studio.graph.evaluate().counts(), (8, 12));
    h.studio.delete();
    assert!(h.studio.graph.nodes.is_empty());
    assert!(h.studio.selected.is_empty());
}

#[test]
fn join_preserves_each_branch_and_composes_downstream_changes() {
    let mut g = Graph::default();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let shift = g.add(
        Kind::Transform(Transform {
            translation: [4., 0., 0.],
            ..Default::default()
        }),
        Some(cube),
    );
    let tint = Material {
        color: [255, 0, 0],
        ..Default::default()
    };
    let paint = g.add(Kind::Material(tint), Some(shift));
    let before = g.evaluate();
    let join = g.add(Kind::JoinMesh, Some(paint));
    let joined = g.evaluate();
    assert_eq!(joined.parts.len(), before.parts.len());
    for (part, original) in joined.parts.iter().zip(&before.parts) {
        assert_eq!(part.owner, join);
        assert_eq!(part.shape, original.shape);
        assert_eq!(part.model, original.model);
        assert_eq!(part.material, original.material);
        assert_eq!(part.deformations, original.deformations);
    }
    assert_eq!(g.nodes.iter().filter(|n| n.visible).count(), 1);
    assert_eq!(g.evaluate().parts[1].material, tint);
    let scale = g.add(
        Kind::Transform(Transform {
            scale: [2.; 3],
            ..Default::default()
        }),
        Some(join),
    );
    let scene = g.evaluate();
    assert_eq!(
        scene.parts[1].model.transform_point3(glam::Vec3::ZERO),
        glam::Vec3::X * 8.
    );
    let mesh = viewport::MeshCache::default().update(&scene, None);
    let (center, radius) = scene.bounds(&mesh).unwrap();
    assert!(center.x > 0. && radius > 8. - center.x);
    g.remove(&[scale]);
    assert_eq!(g.evaluate().parts, joined.parts);
    g.remove(&[join]);
    assert_eq!(g.evaluate().parts, before.parts);
}

#[test]
fn branching_graph_rejects_cycles_and_duplicate_connections() {
    let mut g = Graph::default();
    let cube = g.add(Kind::Source(Primitive::CUBE), None);
    let shift = g.add(Kind::Transform(Transform::default()), Some(cube));
    let join = g.add(Kind::JoinMesh, Some(shift));
    let before = g.clone();
    for (from, to, slot) in [
        (join, 2, 0),
        (join, shift, 0),
        (join, join, 0),
        (cube, 1, 0),
        (shift, join, 0),
        (99, 2, 0),
        (1, join, 1),
    ] {
        assert!(!g.connect(from, to, slot));
    }
    assert_eq!(g, before);
    assert!(g.connect(1, join, 0));
    assert_eq!(g.get(join).unwrap().inputs.len(), 4);
    assert_eq!(g.evaluate().parts.len(), 3);
    g.remove(&[shift]);
    assert_eq!(g.get(join).unwrap().inputs[1], Some(cube));
    g.disconnect(join, 2);
    assert_eq!(g.get(join).unwrap().inputs.len(), 3);
}

#[test]
fn resize_panels_and_switch_workspaces_at_minimum_size() {
    let mut h = Harness::new(vec2(940., 620.));
    let initial = h.rect("canvas");
    let width = h.rect("width").center();
    h.drag(PointerButton::Primary, width, width + vec2(25., 0.));
    assert!(h.rect("canvas").width() < initial.width());
    let height = h.rect("height").center();
    h.drag(PointerButton::Primary, height, height + vec2(0., 42.));
    assert!(h.rect("canvas").height() > initial.height());
    h.click(pos2(488., 24.));
    assert!(h.studio.workspace == Workspace::Viewport);
    h.click(pos2(588., 24.));
    assert!(h.studio.workspace == Workspace::Nodes);
    h.click(pos2(916., 24.));
    assert!(h.studio.workspace == Workspace::Layout);
    assert_eq!(h.rect("canvas"), initial);
}
