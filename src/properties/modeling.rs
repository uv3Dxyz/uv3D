use super::*;
use crate::{
    modeling::{
        Bevel, Delete, Direction, Dissolve, DissolveMode, Extrude, FaceMode, Inset, MAX_CUTS,
        MAX_LEVELS, MAX_SEGMENTS, Merge, MergeMode, Method, NgonMethod, PokeCenter, QuadMethod,
        TrisToQuads,
    },
    viewport::ranges,
};

pub(super) fn properties(
    ui: &mut Ui,
    graph: &mut Graph,
    id: NodeId,
    objects: &mut Objects,
    fields: &mut Parameters,
) {
    let node = graph.get(id).unwrap();
    let input = node
        .primary_input()
        .filter(|_| !node.kind.weighted_deform())
        .map(|i| graph.models.preview(|| graph.evaluate_node(i)))
        .unwrap_or_default();
    let masked = node.inputs.get(1).is_some_and(Option::is_some);
    let face_mode = |ui: &mut Ui, mode: &mut FaceMode| {
        filter_choice(
            ui,
            "Faces",
            mode,
            &[FaceMode::Auto, FaceMode::Region, FaceMode::Individual],
            FaceMode::name,
        );
    };
    let node = graph.get_mut(id).unwrap();
    let before = node.kind.tracks_face_selection().then(|| node.kind.clone());
    match &mut node.kind {
        Kind::FixSymmetry(s) => section(ui, "Fix Symmetry", |ui| {
            use crate::modeling::SymmetryAxis;
            filter_choice(
                ui,
                "Plane normal",
                &mut s.axis,
                &SymmetryAxis::ALL,
                SymmetryAxis::name,
            );
            if s.axis == SymmetryAxis::Auto {
                property_toggle(ui, "Align to axis", &mut s.align, true);
            } else {
                fields.distance(ui, "Plane offset", &mut s.offset, 0., -1e9..=1e9);
            }
            fields.property_number(
                ui,
                "Side dominance",
                &mut s.dominance,
                0.,
                -1.0..=1.,
                (0.01, 2, ""),
            );
            Frame::NONE
                .inner_margin(Margin::symmetric(16, 3))
                .show(ui, |ui| {
                    let row = ui.horizontal(|ui| {
                        for (title, v) in [("Negative", -1.), ("Average", 0.), ("Positive", 1.)] {
                            if ui.selectable_label(s.dominance == v, title).clicked() {
                                s.dominance = v;
                            }
                        }
                    });
                    if reset_requested(ui, row.response.rect) {
                        s.dominance = 0.;
                    }
                    ui.weak("Choose which side supplies the shape. Average blends both sides.");
                });
            if s.axis == SymmetryAxis::Auto && s.preserve_volume {
                property_toggle(ui, "Balance pose", &mut s.balance_pose, true);
                if s.balance_pose && s.dominance != 0. {
                    fields.property_number(
                        ui,
                        "Joint bias",
                        &mut s.joint_bias,
                        0.55,
                        0.0..=1.,
                        (0.01, 2, ""),
                    );
                    ui.weak(
                        "Higher values follow the dominant side’s joint rotations more closely.",
                    );
                }
                Frame::NONE.inner_margin(Margin::symmetric(16, 3)).show(ui, |ui| {
                    ui.weak("Balance pose reduces stretching when limbs are posed differently. Turn it off to copy a side exactly.");
                });
            }
            property_toggle(ui, "Preserve volume", &mut s.preserve_volume, true);
            if s.preserve_volume
                && (s.dominance.abs() < 1. || (s.balance_pose && s.axis == SymmetryAxis::Auto))
            {
                fields.integer(ui, "Iterations", &mut s.iterations, 12, 1..=64);
            }
            fields.property_number(ui, "Strength", &mut s.strength, 1., 0.0..=1., (0.01, 2, ""));
            Frame::NONE.inner_margin(Margin::symmetric(16, 3)).show(ui, |ui| {
                ui.weak(if s.axis == SymmetryAxis::Auto {
                    "Auto fits a plane to matching polygons. Align to axis places it on the nearest world coordinate plane."
                } else {
                    "Plane offset is measured along the selected world axis. Zero passes through the origin."
                });
            });
        }),
        Kind::CorrectiveSmooth(s) => section(ui, "Corrective Smooth", |ui| {
            use crate::modeling::{CorrectiveSmooth, SmoothType};
            let defaults = CorrectiveSmooth::default();
            fields.property_number(
                ui,
                "Factor",
                &mut s.factor,
                defaults.factor,
                f32::MIN..=f32::MAX,
                (0.01, 3, ""),
            );
            fields.integer(
                ui,
                "Iterations",
                &mut s.iterations,
                defaults.iterations,
                0..=CorrectiveSmooth::MAX_ITERATIONS,
            );
            ui.add_enabled_ui(!s.only_smooth, |ui| {
                fields.property_number(
                    ui,
                    "Scale",
                    &mut s.scale,
                    defaults.scale,
                    f32::MIN..=f32::MAX,
                    (0.01, 3, ""),
                );
            });
            filter_choice(
                ui,
                "Smooth Type",
                &mut s.smooth_type,
                &SmoothType::ALL,
                SmoothType::name,
            );
            property_toggle(ui, "Only Smooth", &mut s.only_smooth, defaults.only_smooth);
            property_toggle(
                ui,
                "Pin Boundaries",
                &mut s.pin_boundaries,
                defaults.pin_boundaries,
            );
            Frame::NONE
                .inner_margin(Margin::symmetric(19, 3))
                .show(ui, |ui| {
                    ui.weak(if s.only_smooth {
                        "Only Smooth previews the surface before detail is restored."
                    } else {
                        "Scale 1 preserves the rest shape. Enable Only Smooth to preview smoothing."
                    });
                });
        }),
        Kind::LaplacianSmooth(s) => section(ui, "Laplacian Smooth", |ui| {
            use crate::modeling::LaplacianSmooth;
            let defaults = LaplacianSmooth::default();
            for (name, value, default) in [
                ("Factor", &mut s.factor, defaults.factor),
                ("Border", &mut s.border, defaults.border),
            ] {
                fields.property_number(
                    ui,
                    name,
                    value,
                    default,
                    f32::MIN..=f32::MAX,
                    (0.01, 3, ""),
                );
            }
            fields.integer(
                ui,
                "Iterations",
                &mut s.iterations,
                defaults.iterations,
                0..=LaplacianSmooth::MAX_ITERATIONS,
            );
            let field = property(ui, "Axis");
            axis_buttons(
                ui,
                field,
                "Laplacian Smooth",
                &mut s.axes,
                defaults.axes,
                |axis| format!("Smooth along the local {axis} axis"),
            );
            property_toggle(
                ui,
                "Preserve Volume",
                &mut s.preserve_volume,
                defaults.preserve_volume,
            );
            property_toggle(ui, "Normalized", &mut s.normalized, defaults.normalized);
            Frame::NONE
                .inner_margin(Margin::symmetric(19, 3))
                .show(ui, |ui| {
                    ui.weak("Factor controls the interior. Set Border to zero to pin open edges.");
                });
        }),
        Kind::SmoothMesh(s) => section(ui, "Smooth Mesh", |ui| {
            use crate::modeling::SmoothMesh;
            let defaults = SmoothMesh::default();
            fields.property_number(
                ui,
                "Factor",
                &mut s.factor,
                defaults.factor,
                f32::MIN..=f32::MAX,
                (0.01, 3, ""),
            );
            fields.integer(
                ui,
                "Iterations",
                &mut s.iterations,
                defaults.iterations,
                1..=SmoothMesh::MAX_ITERATIONS,
            );
            let field = property(ui, "Axis");
            axis_buttons(
                ui,
                field,
                "Smooth Mesh",
                &mut s.axes,
                defaults.axes,
                |axis| format!("Smooth along the local {axis} axis"),
            );
            Frame::NONE
                .inner_margin(Margin::symmetric(19, 3))
                .show(ui, |ui| {
                    ui.weak(if masked {
                        "Weights multiply Factor on every pass. A weight of zero pins the vertex."
                    } else {
                        "Connect a Vertex Attribute to vary Factor across the mesh."
                    });
                });
        }),
        Kind::Shrinkwrap(settings) => section(ui, "Shrinkwrap", |ui| {
            use crate::modeling::{ProjectAxis, ProjectDirection, WrapMethod, WrapSnap};
            filter_choice(
                ui,
                "Wrap Method",
                &mut settings.method,
                &WrapMethod::ALL,
                WrapMethod::name,
            );
            if settings.method != WrapMethod::NearestVertex {
                filter_choice(
                    ui,
                    "Snap Mode",
                    &mut settings.snap,
                    &WrapSnap::ALL,
                    WrapSnap::name,
                );
            }
            fields.property_number(
                ui,
                "Offset",
                &mut settings.offset,
                0.,
                -1000.0..=1000.,
                (0.01, 4, " m"),
            );
            if settings.method == WrapMethod::Project {
                filter_choice(
                    ui,
                    "Project Axis",
                    &mut settings.axis,
                    &ProjectAxis::ALL,
                    ProjectAxis::name,
                );
                filter_choice(
                    ui,
                    "Direction",
                    &mut settings.direction,
                    &ProjectDirection::ALL,
                    ProjectDirection::name,
                );
                fields.property_number(
                    ui,
                    "Limit",
                    &mut settings.limit,
                    0.,
                    0.0..=10000.,
                    (0.01, 4, " m"),
                );
            }
            Frame::NONE.inner_margin(Margin::symmetric(19,3)).show(ui,|ui|{
                ui.weak(if settings.method==WrapMethod::Project {
                    "Project uses Source’s local axes or vertex normals. A limit of 0 allows any distance."
                } else {
                    "Source wraps onto Target. Connect a Vertex Attribute from Source to control influence."
                });
            });
        }),
        Kind::MeshDeform(settings) => section(ui, "Mesh Deform", |ui| {
            fields.property_number(
                ui,
                "Strength",
                &mut settings.strength,
                crate::modeling::MeshDeform::default().strength,
                -10.0..=10.,
                (0.01, 3, ""),
            );
            Frame::NONE.inner_margin(Margin::symmetric(19, 3)).show(ui, |ui| {
                ui.weak("Enclose Deform in a closed Source cage. Edit the same cage for Target. The optional Vertex Attribute on Deform controls influence.");
            });
        }),
        Kind::TransferMorphs(s) => section(ui, "Transfer Morphs", |ui| {
            sampling_controls(ui, fields, &mut s.sampling, &mut s.distance);
            fields.property_number(
                ui,
                "Strength",
                &mut s.strength,
                1.,
                -10.0..=10.,
                (0.01, 3, ""),
            );
            if s.sampling == crate::modeling::Sampling::Surface {
                property_toggle(ui, "Rotate offsets", &mut s.rotate_offset, true);
            }
            ui.weak("Transfer the change from Base to Morph onto Destination. Use a Vertex Attribute on Destination to limit influence.");
        }),
        Kind::SurfaceDeform(settings) => section(ui, "Surface Deform", |ui| {
            let defaults = crate::modeling::SurfaceDeform::default();
            fields.property_number(
                ui,
                "Strength",
                &mut settings.strength,
                defaults.strength,
                -10.0..=10.,
                (0.01, 3, ""),
            );
            fields.property_number(
                ui,
                "Interpolation falloff",
                &mut settings.falloff,
                defaults.falloff,
                1.0..=16.,
                (0.05, 2, ""),
            );
            Frame::NONE.inner_margin(Margin::symmetric(19, 3)).show(ui, |ui| {
                ui.weak("Paint a Float Vertex Attribute on Deform to vary Strength. Unpainted vertices stay fixed when connected.");
            });
        }),
        Kind::Subset => section(ui, "Subset", |ui| {
            ui.weak("Connect a Face Attribute to extract those faces. Keep the vertex order when editing the subset.");
        }),
        Kind::ApplySubset(shared) => section(ui, "Apply Subset", |ui| {
            use crate::modeling::SharedVertices::{Original, Subset};
            let field = property(ui, "Shared vertices");
            let choices = [Subset, Original];
            choice_shortcuts(
                ui,
                row_rect(ui, field),
                shared,
                &choices,
                crate::modeling::SharedVertices::name,
            );
            for (index, choice) in choices.into_iter().enumerate() {
                let mut rect = field;
                if index == 0 {
                    rect.set_right(field.center().x - 2.);
                } else {
                    rect.set_left(field.center().x + 2.);
                }
                if ui
                    .place(rect, Button::new(choice.name()).selected(*shared == choice))
                    .clicked()
                {
                    *shared = choice;
                }
            }
            ui.weak(match *shared {
                Original=>"Shared vertices keep their original positions. Only vertices exclusive to the subset move.",
                Subset=>"Shared vertices follow the edited subset. Neighboring faces stretch to meet the boundary.",
            });
        }),
        Kind::Extrude(e) => section(ui, "Extrude", |ui| {
            fields.distance(
                ui,
                "Distance",
                &mut e.distance,
                Extrude::default().distance,
                -10000.0..=10000.,
            );
            filter_choice(
                ui,
                "Direction",
                &mut e.direction,
                &[Direction::Normal, Direction::X, Direction::Y, Direction::Z],
                Direction::name,
            );
            face_mode(ui, &mut e.mode);
        }),
        Kind::Inset(i) => section(ui, "Inset", |ui| {
            fields.distance(
                ui,
                "Thickness",
                &mut i.thickness,
                Inset::default().thickness,
                0.0..=10000.,
            );
            fields.distance(ui, "Depth", &mut i.depth, 0., -10000.0..=10000.);
            face_mode(ui, &mut i.mode);
        }),
        Kind::Bevel(b) => section(ui, "Bevel", |ui| {
            fields.distance(
                ui,
                "Width",
                &mut b.width,
                Bevel::default().width,
                0.0..=10000.,
            );
            fields.integer(ui, "Segments", &mut b.segments, 1, 1..=MAX_SEGMENTS);
        }),
        Kind::Delete(d) => section(ui, "Delete", |ui| {
            filter_choice(ui, "Mode", d, &Delete::OPTIONS, Delete::name);
        }),
        Kind::Dissolve(d) => section(ui, "Dissolve", |ui| {
            filter_choice(
                ui,
                "Mode",
                &mut d.mode,
                &DissolveMode::OPTIONS,
                DissolveMode::name,
            );
            if d.mode == DissolveMode::Limited {
                fields.property_number(
                    ui,
                    "Max angle",
                    &mut d.angle,
                    Dissolve::default().angle,
                    0.0..=180.,
                    (0.1, 2, "°"),
                );
            }
        }),
        Kind::BridgeEdgeLoops(b) => section(ui, "Bridge Edge Loops", |ui| {
            fields.integer(ui, "Number of Cuts", &mut b.cuts, 0, 0..=MAX_CUTS);
            fields.property_number(ui, "Twist", &mut b.twist, 0, -10000..=10000, (0.2, 0, ""));
            ui.weak(if masked {
                "Twist shifts the connections around closed loops."
            } else {
                "Connect an Edge Attribute or bridge all open borders and loose edges."
            });
        }),
        Kind::TriangulateFaces(t) => section(ui, "Triangulate Faces", |ui| {
            filter_choice(
                ui,
                "Quad Method",
                &mut t.quad_method,
                &QuadMethod::OPTIONS,
                QuadMethod::name,
            );
            filter_choice(
                ui,
                "N-gon Method",
                &mut t.ngon_method,
                &[NgonMethod::Beauty, NgonMethod::Clip],
                |method| match method {
                    NgonMethod::Beauty => "Beauty",
                    NgonMethod::Clip => "Clip",
                },
            );
            if !masked {
                ui.weak("Connect a Face Attribute to limit which faces are split.");
            }
        }),
        Kind::TrisToQuads(q) => section(ui, "Tris to Quads", |ui| {
            let defaults = TrisToQuads::default();
            fields.property_number(
                ui,
                "Face Angle",
                &mut q.face_angle,
                defaults.face_angle,
                0.0..=180.,
                (0.1, 2, "°"),
            );
            fields.property_number(
                ui,
                "Shape Angle",
                &mut q.shape_angle,
                defaults.shape_angle,
                0.0..=90.,
                (0.1, 2, "°"),
            );
            property_toggle(ui, "Compare UVs", &mut q.compare_uvs, defaults.compare_uvs);
            ui.weak("Face Angle limits the bend. Shape Angle limits deviation from 90°.");
        }),
        Kind::Solidify(s) => section(ui, "Solidify", |ui| {
            let defaults = crate::modeling::Solidify::default();
            fields.property_number(
                ui,
                "Thickness",
                &mut s.thickness,
                defaults.thickness,
                -10000.0..=10000.,
                (0.001, 4, " m"),
            );
            fields.property_number(
                ui,
                "Offset",
                &mut s.offset,
                defaults.offset,
                -1.0..=1.,
                (0.01, 3, ""),
            );
            ui.weak(if s.thickness == 0. {
                "Zero thickness leaves the input unchanged."
            } else if s.thickness < 0. {
                "Offset −1 builds outward, 0 centers the shell, +1 builds inward."
            } else {
                "Offset −1 builds inward, 0 centers the shell, +1 builds outward."
            });
        }),
        Kind::PokeFaces(p) => section(ui, "Poke Faces", |ui| {
            let units = if p.relative_offset { "" } else { " m" };
            fields.property_number(
                ui,
                "Offset",
                &mut p.offset,
                0.,
                -1000.0..=1000.,
                (0.01, 3, units),
            );
            property_toggle(ui, "Relative Offset", &mut p.relative_offset, false);
            filter_choice(
                ui,
                "Center Mode",
                &mut p.center_mode,
                &PokeCenter::OPTIONS,
                PokeCenter::name,
            );
            ui.weak(if p.relative_offset {
                "Offset 1 moves each center by its average distance to the corners."
            } else {
                "Offset moves each center along its face normal."
            });
        }),
        Kind::GridFill(g) => section(ui, "Grid Fill", |ui| {
            fields.integer(ui, "Span", &mut g.span, 0, 0..=10000);
            fields.property_number(ui, "Offset", &mut g.offset, 0, -10000..=10000, (0.2, 0, ""));
            ui.weak("Span 0 fits the boundary. Offset shifts the starting corner.");
        }),
        Kind::Fill(f) => section(ui, "Fill", |ui| {
            filter_choice(ui, "Face normals", &mut f.flip, &[false, true], |flip| {
                if flip { "Flipped" } else { "Auto" }
            });
            if !masked {
                ui.weak("Fill open boundaries or connect a Vertex or Edge Attribute. Two vertices make an edge.");
            }
        }),
        Kind::Merge(m) => {
            section(ui, "Merge", |ui| {
                filter_choice(
                    ui,
                    "Mode",
                    &mut m.mode,
                    &MergeMode::OPTIONS,
                    MergeMode::name,
                );
                if m.mode == MergeMode::Distance {
                    fields.property_number(
                        ui,
                        "Distance",
                        &mut m.distance,
                        Merge::default().distance,
                        0.0..=10000.,
                        (0.0001, 5, " m"),
                    );
                }
                if m.mode == MergeMode::Cursor && ui.button("Use 3D Cursor").clicked() {
                    m.cursor = objects.settings.cursor.to_array();
                }
            });
            if m.mode == MergeMode::Cursor {
                fields.location(ui, "Cursor Position", &mut m.cursor);
            }
        }
        Kind::Subdivision(s) => section(ui, "Subdivision", |ui| {
            filter_choice(
                ui,
                "Method",
                &mut s.method,
                &[Method::CatmullClark, Method::Simple],
                Method::name,
            );
            fields.property_number(
                ui,
                "Levels",
                &mut s.levels,
                1,
                0..=MAX_LEVELS,
                (0.05, 0, ""),
            );
            ui.weak(if s.method == Method::Simple {
                "Simple keeps the original shape and ignores crease weights."
            } else {
                "Connect Vertex Crease or Edge Crease to the round orange inputs. Use 0 for smooth and 1 for sharp."
            });
        }),
        Kind::LoopCut(c) => section(ui, "Loop cut", |ui| {
            fields.property_number(ui, "Cuts", &mut c.cuts, 1, 1..=MAX_CUTS, (0.05, 0, ""));
            fields.property_number(ui, "Slide", &mut c.slide, 0., -0.99..=0.99, (0.005, 3, ""));
            if masked {
                ui.weak("The Edge Attribute selects the rings. Disconnect it to pick an edge.");
                return;
            }
            if input.parts.len() > 1 || c.part > 1 {
                let max = (input.parts.len() as u32).max(c.part);
                fields.property_number(ui, "Mesh part", &mut c.part, 1, 1..=max, (0.05, 0, ""));
            }
            let edge_count = ranges(&input)
                .nth(c.part as usize - 1)
                .map_or(0, |p| p.len(Element::Edge)) as u32;
            let max = edge_count.max(c.edge);
            fields.property_number(ui, "Edge", &mut c.edge, 1, 1..=max, (0.15, 0, ""));
            let field = property(ui, "Viewport");
            let button = ui.place(field, Button::new("Pick Edge"));
            if button
                .on_hover_text("Preview the ring on the input mesh and click an edge. Esc cancels.")
                .clicked()
                && !input.parts.is_empty()
            {
                objects.begin_cut(id, true);
                ui.ctx().request_repaint();
            }
        }),
        _ => unreachable!(),
    }
    if before.is_some_and(|kind| kind != node.kind)
        && objects.editing(id)
        && objects.domain(id) == Element::Face
    {
        objects.select_model_result(graph, id);
    }
    section(ui, "Result", |ui| {
        let node = graph.get(id).unwrap();
        if node.kind.weighted_deform() {
            let wrap = matches!(node.kind, Kind::Shrinkwrap(_));
            let single = node.kind.single_mesh_deform();
            let (result, busy) = graph
                .models
                .preview(|| (graph.evaluate_node(id), graph.models.preview_incomplete()));
            if busy {
                ui.weak("Computing preview…");
                return;
            }
            let mask = graph.modifier_mask(node);
            if let Some(message) = mask
                .as_ref()
                .err()
                .copied()
                .or_else(|| graph.models.error(id, 0))
            {
                Frame::NONE
                    .inner_margin(Margin::symmetric(19, 3))
                    .show(ui, |ui| {
                        ui.colored_label(PINK, message);
                        if !result.parts.is_empty() {
                            ui.weak(if wrap {
                                "The Source mesh is unchanged."
                            } else if matches!(node.kind, Kind::TransferMorphs(_)) {
                                "The destination mesh is unchanged."
                            } else if single {
                                "The input mesh is unchanged."
                            } else {
                                "The Deform mesh is unchanged."
                            });
                        }
                    });
            } else {
                let total = result.counts().0 as usize;
                let (title, bound) = match node.kind {
                    Kind::FixSymmetry(s) => {
                        let Some(info) = graph.models.symmetry_info(id) else {
                            return;
                        };
                        for (title, value) in [
                            ("Closest axis", ["X", "Y", "Z"][info.axis].to_owned()),
                            ("Mirror pairs", info.pairs.to_string()),
                            ("Seam vertices", info.seam.to_string()),
                            ("Part pairs", info.paired_parts.to_string()),
                        ] {
                            let field = property(ui, title);
                            right(ui.painter(), field.right_center(), value, 14., TEXT);
                        }
                        if info.unmatched > 0 {
                            ui.colored_label(
                                PINK,
                                format!(
                                    "Unmatched parts keep their shape. Parts {} · Vertices {}",
                                    info.unmatched, info.unmatched_vertices
                                ),
                            );
                        }
                        if !info.closed && s.preserve_volume && s.dominance.abs() < 1. {
                            ui.weak(
                                "Open mesh. The solver preserves local edge lengths and widths.",
                            );
                        }
                        ("Moved vertices", info.moved)
                    }
                    _ if single => ("Smoothed vertices", graph.models.smoothed_count(id)),
                    Kind::Shrinkwrap(_) => ("Wrapped vertices", graph.models.shrinkwrap_count(id)),
                    Kind::TransferMorphs(_) => ("Moved vertices", graph.models.morph_count(id)),
                    _ => (
                        "Bound vertices",
                        graph.models.cage_bound_count(id).unwrap_or(total),
                    ),
                };
                let field = property(ui, title);
                right(
                    ui.painter(),
                    field.right_center(),
                    bound.to_string(),
                    14.,
                    TEXT,
                );
                if matches!(node.kind, Kind::MeshDeform(_)) && bound < total {
                    let field = property(ui, "Outside cage");
                    right(
                        ui.painter(),
                        field.right_center(),
                        format!("{} fixed", total - bound),
                        14.,
                        if bound == 0 { PINK } else { MUTED },
                    );
                }
                if single {
                    let field = property(ui, "Fixed vertices");
                    right(
                        ui.painter(),
                        field.right_center(),
                        (total - bound).to_string(),
                        14.,
                        TEXT,
                    );
                } else if let Ok(Some(mask)) = mask {
                    let weighted: usize = result
                        .parts
                        .iter()
                        .filter_map(|p| mask.parts.get(&p.key))
                        .map(|part| part.elements.len())
                        .sum();
                    let field = property(ui, "Weighted vertices");
                    right(
                        ui.painter(),
                        field.right_center(),
                        weighted.to_string(),
                        14.,
                        TEXT,
                    );
                }
            }
            return;
        }
        if input.parts.is_empty() {
            ui.colored_label(MUTED, "Connect a mesh to the green input.");
            return;
        }
        if matches!(node.kind, Kind::Subdivision(s) if s.method == Method::CatmullClark && s.levels > 0)
        {
            for (slot, label) in [(1, "Vertex Crease"), (2, "Edge Crease")] {
                match graph.subdivision_crease(node, slot) {
                    Ok(Some(a)) => {
                        let field = property(ui, label);
                        right(
                            ui.painter(),
                            field.right_center(),
                            format!("{} weighted", a.count()),
                            14.,
                            TEXT,
                        );
                        if !a.parts.is_empty()
                            && !input.parts.iter().any(|p| a.parts.contains_key(&p.key))
                        {
                            ui.colored_label(
                                PINK,
                                "The crease weights no longer match the input geometry.",
                            );
                        }
                    }
                    Err(message) => {
                        ui.colored_label(PINK, format!("{label} · {message}"));
                    }
                    Ok(None) => {}
                }
            }
        }
        let mask = match graph.modifier_mask(node) {
            Ok(m) => m,
            Err(message) => {
                ui.colored_label(PINK, message);
                return;
            }
        };
        if !masked
            && let Kind::LoopCut(c) = node.kind
            && c.part as usize > input.parts.len()
        {
            ui.colored_label(PINK, "Choose a mesh part that exists on the input.");
            return;
        }
        if let Some(attribute) = mask.as_deref() {
            if !input
                .parts
                .iter()
                .any(|r| attribute.parts.contains_key(&r.key))
            {
                ui.colored_label(PINK, "The mask no longer matches the input geometry.");
                return;
            }
            let field = property(ui, &format!("{} mask", attribute.domain.name()));
            right(
                ui.painter(),
                field.right_center(),
                format!("{} selected", attribute.count()),
                14.,
                TEXT,
            );
        }
        let mut vertices = 0;
        let mut edges = 0;
        let mut faces = 0;
        let mut input_faces = 0;
        let mut input_vertices = 0;
        // Cross-part modifiers can replace several input parts with one output.
        let result = graph.models.preview(|| graph.evaluate_node(id));
        for (index, r) in ranges(&input).enumerate() {
            input_faces += r.len(Element::Face);
            input_vertices += r.len(Element::Vertex);
            if !matches!(node.kind, Kind::ApplySubset(_))
                && mask
                    .as_deref()
                    .is_some_and(|a| !a.parts.contains_key(&r.part.key))
            {
                continue;
            }
            if let Some(message) = graph.models.error(id, index) {
                ui.colored_label(PINK, message);
                ui.weak("This part keeps its input geometry.");
                return;
            }
            if matches!(node.kind, Kind::GridFill(_))
                && let Some((width, height)) = graph.models.grid_size(id, index)
            {
                let field = property(ui, "Grid size");
                right(
                    ui.painter(),
                    field.right_center(),
                    format!("{width} × {height} quads"),
                    14.,
                    TEXT,
                );
            }
        }
        for r in ranges(&result) {
            vertices += r.len(Element::Vertex);
            edges += r.len(Element::Edge);
            faces += r.len(Element::Face);
        }
        let conversion = match node.kind {
            Kind::TriangulateFaces(_) => {
                Some(("Diagonals added", faces.saturating_sub(input_faces)))
            }
            Kind::TrisToQuads(_) => Some(("Quads created", input_faces.saturating_sub(faces))),
            Kind::PokeFaces(_) => Some(("Centers added", vertices.saturating_sub(input_vertices))),
            _ => None,
        };
        for (label, count) in conversion.into_iter().chain([
            ("Vertices", vertices),
            ("Edges", edges),
            ("Faces", faces),
        ]) {
            let field = property(ui, label);
            right(
                ui.painter(),
                field.right_center(),
                count.to_string(),
                14.,
                TEXT,
            );
        }
    });
}
