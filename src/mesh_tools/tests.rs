use super::*;
use crate::modeling::process::BooleanOp;
use crate::{geometry::Primitive, graph::Part};
use glam::{Mat4, Vec3};
use smallvec::smallvec;

fn boolean_pair(offset: f32, scale: [f32; 3]) -> (Graph, NodeId, NodeId, NodeId) {
    let (mut g, base) = cube();
    let second = g.add(Kind::Source(Primitive::CUBE), None);
    let cutter = g.add(
        Kind::Transform(crate::graph::Transform {
            translation: [offset, 0., 0.],
            scale,
            ..Default::default()
        }),
        Some(second),
    );
    let id = g.add_from_selection(
        Kind::Process(Process::Boolean(BooleanOp::Difference)),
        &[base, cutter],
    );
    assert_eq!(g.get(id).unwrap().inputs, [Some(base), Some(cutter)]);
    assert!(!g.get(base).unwrap().visible && !g.get(cutter).unwrap().visible);
    g.validate().unwrap();
    (g, base, cutter, id)
}

fn volume(g: &Graph, id: NodeId) -> f64 {
    let scene = g.evaluate_node(id);
    assert_eq!(g.models.error(id, 0), None);
    let o = obj(&scene);
    assert!(!o.has_open_edges());
    o.topology
        .faces
        .iter()
        .map(|f| {
            assert_eq!(f.len(), 3);
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(o.positions[f[i] as usize]).as_dvec3());
            a.dot(b.cross(c)) / 6.
        })
        .sum()
}

#[test]
fn boolean_coplanar_cubes_update_both_operands_and_round_trip() {
    let (mut g, base, cutter, id) = boolean_pair(1., [-1., 1., 1.]);
    for (op, expected) in [
        (BooleanOp::Difference, 4.),
        (BooleanOp::Union, 12.),
        (BooleanOp::Intersection, 4.),
    ] {
        g.get_mut(id).unwrap().kind = Kind::Process(Process::Boolean(op));
        assert!((volume(&g, id) - expected).abs() < 1e-6);
        let a = obj(&g.evaluate_node(id));
        assert!(Arc::ptr_eq(&a, &obj(&g.evaluate_node(id))));
    }
    let Kind::Transform(t) = &mut g.get_mut(cutter).unwrap().kind else {
        unreachable!()
    };
    t.translation[0] = 0.5;
    assert!((volume(&g, id) - 6.).abs() < 1e-6);
    g.get_mut(base).unwrap().kind = Kind::Source(Primitive::Cube { size: 4. });
    let g: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    g.validate().unwrap();
    assert!((volume(&g, id) - 8.).abs() < 1e-6);
}

#[test]
fn boolean_curved_cutter_conserves_volume_and_bypass_skips_the_cut() {
    let (mut g, base) = cube();
    let tube = g.add(
        Kind::Source(Primitive::Tube(crate::geometry::Tube {
            segments: 32,
            sides: 12,
            ..crate::geometry::Tube::TORUS
        })),
        None,
    );
    let cutter = g.add(
        Kind::Transform(crate::graph::Transform {
            translation: [0.2, 0.1, -0.05],
            rotation: [13., 27., 42.],
            ..Default::default()
        }),
        Some(tube),
    );
    let id = g.add_from_selection(
        Kind::Process(Process::Boolean(BooleanOp::Difference)),
        &[base, cutter],
    );
    let outside = volume(&g, id);
    assert!(outside > 0. && outside < 8.);
    g.get_mut(id).unwrap().kind = Kind::Process(Process::Boolean(BooleanOp::Intersection));
    assert!((volume(&g, id) + outside - 8.).abs() < 1e-5);
    g.get_mut(id).unwrap().muted = true;
    let scene = g.evaluate_node(id);
    assert_eq!(scene.parts.len(), 1);
    assert_eq!(scene.parts[0].shape, Primitive::CUBE);
}

#[test]
fn boolean_empty_results_and_nested_shells() {
    let (g, _, _, id) = boolean_pair(0., [0.5; 3]);
    assert!((volume(&g, id) - 7.).abs() < 1e-6);
    for (x, op) in [
        (0., BooleanOp::Difference),
        (4., BooleanOp::Intersection),
        (2., BooleanOp::Intersection),
    ] {
        let (mut g, base, _, id) = boolean_pair(x, [1.; 3]);
        g.get_mut(id).unwrap().kind = Kind::Process(Process::Boolean(op));
        assert!(obj(&g.evaluate_node(id)).positions.is_empty());
        assert_eq!(g.models.error(id, 0), None);
        let union = g.add_from_selection(
            Kind::Process(Process::Boolean(BooleanOp::Union)),
            &[base, id],
        );
        assert!((volume(&g, union) - 8.).abs() < 1e-6);
    }
}

#[test]
fn boolean_bad_input_displays_error_preserves_first_mesh_and_recovers() {
    let (mut g, base) = cube();
    let id = g.add(
        Kind::Process(Process::Boolean(BooleanOp::Difference)),
        Some(base),
    );
    let triangle = ObjMesh::generated(
        vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]],
        vec![smallvec![0, 1, 2]],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let b = g.add(Kind::Source(Primitive::Obj(Some(triangle.into()))), None);
    for i in 0..2 {
        assert_eq!(g.evaluate_node(id).parts[0].shape, Primitive::CUBE);
        assert!(g.models.error(id, 0).unwrap().contains("Mesh B"));
        if i == 0 {
            g.connect(b, id, 1);
        }
    }
    g.get_mut(b).unwrap().kind = Kind::Source(Primitive::Cube { size: 1. });
    assert!((volume(&g, id) - 7.).abs() < 1e-6);
}

fn cube() -> (Graph, NodeId) {
    let mut g = Graph::empty();
    let id = g.add(Kind::Source(Primitive::CUBE), None);
    (g, id)
}
fn obj(scene: &Scene) -> Arc<ObjMesh> {
    let Primitive::Obj(Some(o)) = &scene.parts[0].shape else {
        panic!("expected polygon mesh")
    };
    o.clone()
}
pub(super) fn textured() -> Scene {
    let (mut g, base) = cube();
    let id = g.add(
        Kind::Process(Process::Unwrap {
            angle: 52.,
            size: 256,
            padding: 2,
            distortion: 4.,
            retain: false,
        }),
        Some(base),
    );
    mesh(&g, id).unwrap()
}

#[test]
fn completed_bake_opens_on_destination_without_modifying_graph() {
    let mut studio = Studio::default();
    let target = studio
        .graph
        .add(Kind::Source(textured().parts[0].shape.clone()), None);
    studio.graph.get_mut(target).unwrap().visible = false;
    studio.selected = vec![3, target];
    let original = studio.graph.clone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("baked color.png");
    studio.mesh_tools.bake.map = renderer::texture::Map::Color;
    studio.mesh_tools.bake.size = 64;
    let settings = studio.mesh_tools.bake;
    let message = settings
        .write(
            &path,
            &studio.graph.evaluate_node(target),
            None,
            &bake::Progress::default(),
        )
        .unwrap();
    studio.finish_mesh(Output::Baked(message, path.clone(), target, settings));
    let ctx = Context::default();
    let mut frame = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
                events,
                ..Default::default()
            },
            |ui| {
                studio.mesh_tools_ui(ui);
            },
        );
        output.textures_delta.clear();
        output.shapes.into_iter().find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.text() == "Preview on mesh" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
    };
    frame(vec![]);
    frame(vec![]);
    let pos = frame(vec![]).unwrap();
    frame(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    assert!(
        studio.mesh_tools.notice.is_none(),
        "completion window still open at {pos:?}"
    );
    assert_eq!(studio.selected, vec![target]);
    assert!(studio.graph == original);
    let json = serde_json::to_value(&studio.camera).unwrap();
    assert_eq!(json["workbench"]["colors"], "Texture");
    assert_eq!(json["workbench"]["lighting"], "Flat");
    assert_eq!(json["texture"]["path"], path.to_str().unwrap());
    assert_eq!(json["texture"]["tile"], 1001);
    assert_eq!(json["texture"]["map"], "Color");
    assert!(studio.mesh_tools.baked.is_none());
}

#[test]
fn processing_nodes_round_trip_keep_input_and_use_matching_cache() {
    for mut process in Process::ALL {
        let (mut g, id) = cube();
        let other = g.add(Kind::Source(Primitive::CUBE), None);
        if let Process::Voxel { resolution, .. } = &mut process {
            *resolution = 24;
        }
        let inputs = process.inputs();
        let label = process.name();
        let n = g.add_from_selection(Kind::Process(process), &[id, other][..inputs]);
        g.validate().unwrap_or_else(|e| panic!("{label} · {e}"));
        let scene = mesh(&g, n).unwrap_or_else(|e| panic!("{label} · {e}"));
        assert_eq!(scene.parts.len(), 1);
        assert_eq!(scene.parts[0].owner, n);
        assert_eq!(g.evaluate_node(id).parts[0].shape, Primitive::CUBE);
        if let Primitive::Obj(Some(o)) = &scene.parts[0].shape {
            assert!(Arc::ptr_eq(o, &obj(&g.evaluate_node(n))));
            o.validate().unwrap();
        }
        let bytes = serde_json::to_vec(&g).unwrap();
        let loaded: Graph = serde_json::from_slice(&bytes).unwrap();
        loaded.validate().unwrap();
        assert_eq!(g, loaded);
    }
}

#[test]
fn cache_invalidates_then_freezes_and_bypasses_missing_upstream() {
    let (mut g, base) = cube();
    let id = g.add(Kind::Process(Process::Cache { frozen: None }), Some(base));
    let a = obj(&g.evaluate_node(id));
    g.get_mut(base).unwrap().kind = Kind::Source(Primitive::Cube { size: 5. });
    let b = obj(&g.evaluate_node(id));
    assert_ne!(a.positions, b.positions);
    g.get_mut(id).unwrap().kind = Kind::Process(Process::Cache {
        frozen: crate::modeling::process::Frozen::from_part(&g.evaluate_node(id).parts[0]),
    });
    g.remove(&[base]);
    let restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(obj(&restored.evaluate_node(id)), b);
}

#[test]
fn cached_analysis_and_registration_keep_live_shader_edits() {
    let (mut g, base) = cube();
    let material = g.add(Kind::Material(Default::default()), Some(base));
    let analysis = g.add(Kind::Process(Process::Analysis), Some(material));
    let reference = g.add(Kind::Source(Primitive::CUBE), None);
    let registration = g.add_from_selection(
        Kind::Process(Process::Register {
            iterations: 3,
            trim: 1.,
            distance: 0.,
            center: false,
        }),
        &[analysis, reference],
    );
    assert!(mesh(&g, registration).unwrap().parts[0].shader.is_none());
    let shader = crate::material::tests::traced_surface();
    g.get_mut(material).unwrap().shader = Some(shader.clone());
    for id in [analysis, registration] {
        let part = &mesh(&g, id).unwrap().parts[0];
        assert!(
            part.shader
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &shader))
        );
    }
    g.get_mut(material).unwrap().shader = None;
    assert!(mesh(&g, registration).unwrap().parts[0].shader.is_none());
}

#[test]
fn analysis_distinguishes_loose_edges_from_isolated_vertices() {
    let raw = ObjMesh::generated(
        vec![[0.; 3], [1.; 3], [2.; 3]],
        vec![],
        vec![[0, 1]],
        vec![],
        vec![],
    )
    .unwrap();
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::Obj(Some(raw.into()))), None);
    let analysis = g.add(Kind::Process(Process::Analysis), Some(base));
    let scene = mesh(&g, analysis).unwrap();
    let colors = &scene.parts[0].paint;
    assert_eq!(colors.get(0)[3], 0);
    assert_eq!(colors.get(1)[3], 0);
    assert_ne!(colors.get(2)[3], 0);
}

#[test]
fn repair_welds_duplicates_discards_isolated_and_fills_a_hole() {
    let points = vec![
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0., 0., 0.],
        [5.; 3],
    ];
    let faces = vec![
        smallvec![0, 1, 2],
        smallvec![0, 1, 3],
        smallvec![1, 3, 2],
        smallvec![4, 1, 2],
    ];
    let raw = ObjMesh::generated(points, faces, vec![], vec![], vec![]).unwrap();
    let mut g = Graph::empty();
    let id = g.add(Kind::Source(Primitive::Obj(Some(raw.into()))), None);
    let analysis = g.add(Kind::Process(Process::Analysis), Some(id));
    let input = mesh(&g, analysis).unwrap();
    assert_ne!(input.parts[0].paint.get(5)[3], 0);
    let repair = g.add(
        Kind::Process(Process::Repair {
            weld: 0.,
            fill: 3,
            winding: true,
        }),
        Some(analysis),
    );
    let result = obj(&mesh(&g, repair).unwrap());
    assert_eq!(result.positions.len(), 4);
    assert_eq!(result.topology.faces.len(), 4);
    assert_eq!(result.topology.edges.len(), 6);
}

#[test]
fn voxel_outputs_outward_quads_and_decimate_reduces_triangle_count() {
    let (mut g, base) = cube();
    let id = g.add(
        Kind::Process(Process::Voxel {
            resolution: 20,
            smooth: 2,
            solid: true,
        }),
        Some(base),
    );
    let raw = obj(&mesh(&g, id).unwrap());
    assert!(raw.topology.faces.len() > 1000);
    assert!(raw.topology.faces.iter().all(|f| {
        let p = |i: usize| Vec3::from(raw.positions[f[i] as usize]);
        f.len() == 4 && (p(1) - p(0)).cross(p(2) - p(0)).dot(p(0)) > 0.
    }));
    let id = g.add(
        Kind::Process(Process::Decimate {
            ratio: 0.25,
            error: 0.1,
            border: false,
        }),
        Some(id),
    );
    let simple = obj(&mesh(&g, id).unwrap());
    assert!(simple.topology.triangles < raw.topology.triangles / 2);
    assert!(simple.topology.faces.iter().all(|f| f.len() == 3));
}

#[test]
fn multires_coarse_edits_propagate_without_erasing_fine_layers() {
    let (mut g, base) = cube();
    let fine = subdivide(&mut g, base).unwrap();
    let coarse = levels(&g, fine).0.unwrap();
    assert_eq!(levels(&g, coarse).1, Some(fine));
    let before = mesh(&g, fine).unwrap();
    let key = before.parts[0].key.clone();
    assert_eq!(before.parts[0].shape.counts().0, 26);
    let Kind::Sculpt(s) = &mut g.get_mut(fine).unwrap().kind else {
        unreachable!()
    };
    s.accumulate(&key, &mut [(0, Vec3::Z)]);
    let base_key = g.evaluate_node(coarse).parts[0].key.clone();
    let Kind::Sculpt(s) = &mut g.get_mut(coarse).unwrap().kind else {
        unreachable!()
    };
    s.accumulate(&base_key, &mut [(0, Vec3::X)]);
    let after = mesh(&g, fine).unwrap();
    assert_ne!(obj(&after).positions, obj(&before).positions);
    assert!(!after.parts[0].deformations.is_empty());
    g.validate().unwrap();
}

#[test]
fn layer_projection_transforms_displacements_and_preserves_layer_controls_and_paint() {
    let (g, id) = cube();
    let src = mesh(&g, id).unwrap();
    let key = &src.parts[0].key;
    let mut s = Sculpt::default();
    s.accumulate(key, &mut [(0, Vec3::X)]);
    s.add(false);
    s.accumulate(key, &mut [(1, Vec3::Y)]);
    s.edit(1, |l| {
        l.locked = true;
        l.visible = false;
        l.name = "Pores".into();
        l.strength = 0.25;
    });
    let paint = s.surface_mut(key);
    paint.mask.set(0, 0.75);
    paint.colors.set(1, [123, 45, 67, 255]);
    paint.sets.set(0, 42);
    let (out, hits) = Sculpt::project(&src, Some(&s), &src, 0.01).unwrap();
    assert_eq!(hits, 8);
    assert_eq!(s, out);
    let mut target = mesh(&g, id).unwrap();
    target.parts[0].model = Mat4::from_translation(Vec3::splat(50.));
    assert!(Sculpt::project(&src, None, &target, 0.1).is_err());
    let (out, hits) = Sculpt::project(&src, None, &target, 0.).unwrap();
    assert_eq!(out.count(), hits);
}

#[test]
fn registration_fits_a_translated_mesh_and_preserves_keys() {
    let (mut g, base) = cube();
    let mut other = obj(&textured()).as_ref().clone();
    for p in &mut other.positions {
        p[0] += 3.;
    }
    let reference = g.add(Kind::Source(Primitive::Obj(Some(other.into()))), None);
    let id = g.add_from_selection(
        Kind::Process(Process::Register {
            iterations: 10,
            trim: 0.8,
            distance: 0.1,
            center: true,
        }),
        &[base, reference],
    );
    let part = mesh(&g, id).unwrap().parts.remove(0);
    assert_eq!(part.key.source, base);
    assert!(
        part.model
            .transform_point3(Vec3::ZERO)
            .distance(Vec3::X * 3.)
            < 1e-5
    );
}

#[test]
fn decimation_preserves_corner_seams_and_vertex_colors() {
    let scene = textured();
    let mut graph = Graph::empty();
    let id = graph.add(Kind::Source(scene.parts[0].shape.clone()), None);
    let key = graph.evaluate_node(id).parts[0].key.clone();
    let mut sculpt = Sculpt::default();
    sculpt.surface_mut(&key).colors = PaintField::from_values(&[[34, 52, 61, 255]; 8]);
    let id = graph.add(Kind::Sculpt(sculpt), Some(id));
    let id = graph.add(
        Kind::Process(Process::Decimate {
            ratio: 0.6,
            error: 0.1,
            border: false,
        }),
        Some(id),
    );
    let out = mesh(&graph, id).unwrap();
    let o = obj(&out);
    assert!(o.uv.len() > o.positions.len());
    assert_eq!(o.uv_faces.len(), o.topology.faces.len());
    assert_eq!(out.parts[0].paint.get(0), [34, 52, 61, 255]);
}

#[test]
fn atlas_and_binary_formats_preserve_surface_uvs_and_colors() {
    let mut scene = textured();
    let src = obj(&scene);
    assert_eq!(src.topology.faces.len(), 6);
    assert!(src.uv_faces.iter().flatten().all(Option::is_some));
    assert!(src.uv.iter().flatten().all(|x| (0.0..=1.).contains(x)));
    scene.parts[0].paint = PaintField::from_values(&[[34, 52, 61, 255]; 8]);
    let dir = tempfile::tempdir().unwrap();
    for ext in ["ply", "glb"] {
        let path = dir.path().join(format!("geometry.{ext}"));
        exchange::save(&path, &scene.parts, ext).unwrap();
        let Output::Mesh(o, colors, _) = exchange::load(&path).unwrap() else {
            panic!()
        };
        assert_eq!(o.topology.triangles, 12);
        assert!(!o.uv.is_empty());
        assert!(o.positions.iter().all(|p| src.positions.contains(p)));
        assert_eq!(colors, vec![[34, 52, 61, 255]; o.positions.len()]);
        if ext == "ply" {
            assert_eq!(o.topology.faces.len(), 6);
        }
    }
}

#[test]
fn indexed_glb_points_preserve_the_selected_positions_and_colors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("points.glb");
    let points = vec![[0.; 3], [1., 0., 0.], [2.; 3], [0., 1., 0.]];
    let colors = [
        [5, 0, 0, 255],
        [6, 0, 0, 255],
        [7, 0, 0, 255],
        [8, 0, 0, 255],
    ];
    let raw = ObjMesh::generated(
        points.clone(),
        vec![smallvec![3, 0, 1]],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let mut part = Part::new(
        1,
        1,
        vec![],
        Primitive::Obj(Some(raw.into())),
        Default::default(),
    );
    part.paint = PaintField::from_values(&colors);
    exchange::save(&path, &[part], "glb").unwrap();
    // Reuse a three-index triangle as an indexed POINTS primitive. Changing
    // the mode digit leaves the binary chunk and offsets intact.
    let mut bytes = std::fs::read(&path).unwrap();
    let token = br#""mode":4"#;
    let index = bytes.windows(token.len()).position(|w| w == token).unwrap() + token.len() - 1;
    bytes[index] = b'0';
    std::fs::write(&path, &bytes).unwrap();
    let Output::Mesh(o, result, _) = exchange::load(&path).unwrap() else {
        panic!()
    };
    assert!(o.topology.faces.is_empty());
    assert_eq!(o.positions, [3, 0, 1].map(|i| points[i]));
    assert_eq!(result, [3, 0, 1].map(|i| colors[i]));
    let last = bytes.len() - 4;
    bytes[last..].copy_from_slice(&4u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    assert!(exchange::load(&path).is_err());
}

#[test]
fn mirrored_mesh_exports_keep_winding_and_corner_uvs_per_part() {
    let raw = ObjMesh::generated(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        vec![smallvec![0, 1, 2]],
        vec![],
        vec![[0., 0.], [1., 0.], [0., 1.]],
        vec![smallvec![Some(0), Some(1), Some(2)]],
    )
    .unwrap();
    let mut g = Graph::empty();
    let base = g.add(Kind::Source(Primitive::Obj(Some(raw.into()))), None);
    g.add(
        Kind::Source(g.evaluate_node(base).parts[0].shape.clone()),
        None,
    );
    let mut scene = g.evaluate();
    assert_eq!(scene.parts.len(), 2);
    scene.parts[1].model = Mat4::from_scale(Vec3::new(-1., 1., 1.));
    let dir = tempfile::tempdir().unwrap();
    for ext in ["ply", "glb"] {
        let path = dir.path().join(format!("mirrored.{ext}"));
        exchange::save(&path, &scene.parts, ext).unwrap();
        let Output::Mesh(o, _, _) = exchange::load(&path).unwrap() else {
            panic!()
        };
        assert_eq!(o.topology.faces.len(), 2);
        for (face, ring) in o.topology.faces.iter().zip(&o.uv_faces) {
            let p = |i: usize| Vec3::from(o.positions[face[i] as usize]);
            assert!((p(1) - p(0)).cross(p(2) - p(0)).z > 0., "{ext}");
            for (i, uv) in ring.iter().enumerate() {
                assert_eq!(o.uv[uv.unwrap() as usize], [p(i).x.abs(), p(i).y], "{ext}");
            }
        }
    }
}

#[test]
fn ascii_ply_supports_unordered_fields_and_rejects_bad_indices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scan.ply");
    let file = "ply\nformat ascii 1.0\nelement vertex 3\nproperty float z\nproperty float x\nproperty float y\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n0 1 0\n0 0 1\n3 0 1 2\n";
    std::fs::write(&path, file).unwrap();
    let Output::Mesh(o, _, _) = exchange::load(&path).unwrap() else {
        panic!()
    };
    assert_eq!(o.positions[1], [1., 0., 0.]);
    std::fs::write(&path, file.replace("3 0 1 2", "3 0 8 2")).unwrap();
    assert!(exchange::load(&path).is_err());
}

#[test]
fn retopology_surface_ray_selects_nearest_visible_triangle() {
    let p = Part::new(1, 1, vec![], Primitive::CUBE, Default::default());
    let s = surface_map::Surface::new(&[p]).unwrap();
    let (_, t) = s.ray(Vec3::Y * 3., -Vec3::Y, 10.).unwrap();
    assert!((t - 2.).abs() < 1e-5);
}
