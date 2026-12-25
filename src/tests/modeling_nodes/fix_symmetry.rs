use super::{
    surface::{close, positions},
    *,
};
use crate::{
    modeling::{FixSymmetry, SymmetryAxis},
    tests::filters::attribute,
};
use std::path::Path;

#[test]
fn fix_symmetry_matches_known_panel_widths() {
    // Alternate the offsets so the center and tilt of the X plane stay
    // fixed. Each side gives an independent target half-width. The neutral
    // reference averages them before the solver's edge-length refinement.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("panel.obj");
    let panel = |dominance: Option<f32>| {
        let mut obj = String::new();
        let widths = [1., 1.125, 1.125, 1., 0.625];
        let shifts = [0.0625, -0.0625, -0.0625, 0.0625, 0.];
        for (row, (width, shift)) in widths.into_iter().zip(shifts).enumerate() {
            let z = if row == 4 { 0.5 } else { 0. };
            let x = |side: f32| match dominance {
                None => side * width + shift,
                Some(d) => side * (width + shift * d),
            };
            obj.push_str(&format!(
                "v {} {row} {z}\nv 0 {row} {}\nv {} {row} {z}\n",
                x(-1.),
                z + 0.25,
                x(1.)
            ));
        }
        for row in 0..4 {
            for a in [3 * row + 1, 3 * row + 2] {
                obj.push_str(&format!("f {a} {} {} {}\n", a + 1, a + 4, a + 3));
            }
        }
        obj
    };
    std::fs::write(&path, panel(None)).unwrap();
    for d in [0, 1, -1] {
        std::fs::write(
            path.with_file_name(format!("panel_wrap_{d}.obj")),
            panel(Some(d as f32)),
        )
        .unwrap();
    }
    compare_references(&path, false, 0.001);
}

// Supply a base OBJ and adjacent <stem>_wrap_{0,1,-1}.obj references.
#[test]
#[ignore = "requires external OBJ comparison files"]
fn compare_fix_symmetry_references() {
    let path = std::env::var_os("UV3D_SYMMETRY_OBJ")
        .expect("Set UV3D_SYMMETRY_OBJ to the base OBJ beside the three _wrap_ reference files.");
    compare_references(
        Path::new(&path),
        std::env::var_os("UV3D_G9_REGIONS").is_some(),
        0.01,
    );
}

fn compare_references(path: &Path, check_regions: bool, relative_tolerance: f64) {
    let stem = path.file_stem().unwrap().to_string_lossy();
    let load = |g: &mut Graph, p: &Path| {
        let id = g.add(Kind::Source(Primitive::Obj(None)), None);
        g.load_obj(id, p)
            .unwrap_or_else(|e| panic!("Failed to load {}. {e}", p.display()));
        id
    };
    let mut g = Graph::empty();
    let base = load(&mut g, path);
    let id = fix(&mut g, base, SymmetryAxis::Auto);
    let original = positions(&g, base);
    let mesh = MeshCache::default().update(&g.evaluate_node(base), None);
    let min = original.iter().copied().reduce(Vec3::min).unwrap();
    let max = original.iter().copied().reduce(Vec3::max).unwrap();
    let extent = min.distance(max) as f64;
    for dominance in [0, 1, -1] {
        let reference = load(
            &mut g,
            &path.with_file_name(format!("{stem}_wrap_{dominance}.obj")),
        );
        let expected = positions(&g, reference);
        settings(&mut g, id).dominance = dominance as f32;
        let start = std::time::Instant::now();
        let actual = checked(&g, id);
        let elapsed = start.elapsed();
        assert_eq!(expected.len(), actual.len());
        let target = MeshCache::default().update(&g.evaluate_node(reference), None);
        assert!(
            mesh.faces.iter().eq(target.faces.iter()),
            "Reference polygon boundaries or vertex order changed at dominance {dominance}"
        );
        let info = g.models.symmetry_info(id).unwrap();
        assert_eq!(info.pairs * 2 + info.seam, actual.len());
        let axis = [Vec3::X, Vec3::Y, Vec3::Z][info.axis];
        let key = |p: Vec3| p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() });
        let indices: std::collections::HashMap<_, _> = expected
            .iter()
            .enumerate()
            .map(|(i, &p)| (key(p), i))
            .collect();
        let mut gap = 0_f32;
        for (i, &v) in expected.iter().enumerate() {
            let j = indices[&key(v.reflect(axis))];
            gap = gap.max(actual[i].reflect(axis).distance(actual[j]));
        }
        let n = actual.len() as f64;
        let rms = (actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.distance_squared(*b) as f64)
            .sum::<f64>()
            / n)
            .sqrt();
        let strain = |p: &[Vec3]| {
            let edges = mesh.edges.as_chunks::<2>().0;
            edges
                .iter()
                .map(|&[a, b]| {
                    let (i, j) = (a as usize, b as usize);
                    (p[i].distance(p[j]) / original[i].distance(original[j]) - 1.).abs() as f64
                })
                .sum::<f64>()
                / edges.len() as f64
        };
        eprintln!(
            "Dominance {dominance}: {elapsed:?}, RMS {rms:.7}, max mirror gap {gap:.7}, strain {:.6} vs reference {:.6}. {info:?}",
            strain(&actual),
            strain(&expected),
        );
        // Compare identical vertex sets across all three poses. The
        // optional G9 references are Y-up and use metres.
        if check_regions {
            let neutral = load(&mut g, &path.with_file_name(format!("{stem}_wrap_0.obj")));
            let mut sum = [0.; 3];
            let mut count = [0; 3];
            for (i, p) in positions(&g, neutral).iter().enumerate() {
                let region = match p.x.abs() {
                    x if x >= 0.5 => 2,
                    x if x >= 0.24 => 1,
                    x if x >= 0.115 && p.y > 1.19 => 0,
                    _ => continue,
                };
                sum[region] += actual[i].distance_squared(expected[i]) as f64;
                count[region] += 1;
            }
            let errors: [f64; 3] =
                std::array::from_fn(|i| (sum[i] / count[i] as f64).sqrt() * 1000.);
            eprintln!("Shoulder, arm and hand RMS in mm {errors:.2?}");
            let limits = match dominance {
                0 => [4., 4.8, 7.5],
                1 => [11.5, 13., 9.2],
                _ => [4., 6.4, 12.2],
            };
            let whole_mesh = match dominance {
                0 => 4.5,
                1 => 9.8,
                _ => 8.0,
            };
            assert!(rms * 1000. < whole_mesh);
            assert!(errors.iter().zip(limits).all(|(&v, bound)| v < bound));
        }
        assert!(rms < extent * relative_tolerance);
        assert!((gap as f64) < extent * 1e-5);
        if dominance == 0 && info.axis == 0 {
            // Repeat on the same body with detached facial geometry added.
            // Its presence must not change any vertex of the body.
            let mut g = Graph::empty();
            let base = load(&mut g, path);
            let (obj, mates) = detached_parts("");
            let parts = imported(&mut g, &obj);
            let height = max.y - min.y;
            let placed = g.add_transform(
                parts,
                Transform {
                    translation: [0., min.y + 0.86 * height, 0.03 * height],
                    scale: [0.06 * height; 3],
                    ..Default::default()
                },
                None,
            );
            let joined = g.add_from_selection(Kind::JoinMesh, &[base, placed]);
            let assembled = fix(&mut g, joined, SymmetryAxis::Auto);
            let result = checked(&g, assembled);
            assert_eq!(result.len(), actual.len() + positions(&g, parts).len());
            let (body, extra) = result.split_at(actual.len());
            assert_eq!(body, actual);
            for (i, j) in mates {
                close(extra[i].reflect(axis), extra[j]);
            }
            let paired = g.models.symmetry_info(assembled).unwrap();
            assert_eq!(paired.paired_parts, 4);
            assert_eq!(paired.unmatched, 1);
        }
    }
}

const PANEL: &str = "v -1 -1 0.3\nv 1 -1 0.3\nv 0 -1 -0.2\nv -0.54 2 0.8\nv 0 1.7 -0.3\nv 0.54 2 0.8\nf 1 3 5 4\nf 3 2 6 5\n";
const ASYM: &str = "v -1 -1 0.3\nv 1.4 -0.8 0.5\nv 0.1 -1 -0.2\nv -0.54 2 0.8\nv 0 1.7 -0.3\nv 0.54 2 0.8\nf 1 3 5 4\nf 3 2 6 5\n";

fn fix(g: &mut Graph, id: NodeId, axis: SymmetryAxis) -> NodeId {
    g.add(
        Kind::FixSymmetry(FixSymmetry {
            axis,
            ..Default::default()
        }),
        Some(id),
    )
}

fn settings(g: &mut Graph, id: NodeId) -> &mut FixSymmetry {
    let Kind::FixSymmetry(ref mut s) = g.get_mut(id).unwrap().kind else {
        panic!()
    };
    s
}
fn checked(g: &Graph, id: NodeId) -> Vec<Vec3> {
    let p = positions(g, id);
    assert_eq!(g.models.error(id, 0), None);
    p
}

fn grid(g: &mut Graph, width: u32, height: u32, point: impl Fn(u32, u32) -> Vec3) -> NodeId {
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for j in 0..=height {
        for i in 0..=width {
            let a = positions.len() as u32;
            positions.push(point(i, j).to_array());
            if i < width && j < height {
                faces.push(vec![a, a + 1, a + width + 2, a + width + 1].into());
            }
        }
    }
    let obj = crate::obj::ObjMesh::generated(positions, faces, vec![], vec![], vec![]).unwrap();
    g.add(Kind::Source(Primitive::Obj(Some(Arc::new(obj)))), None)
}

#[test]
fn width_is_recovered_when_a_twisted_end_crosses_the_plane() {
    let mut g = Graph::empty();
    let source = grid(&mut g, 2, 16, |i, j| {
        let x = i as f32 - 1.;
        let angle = j.saturating_sub(8) as f32 * 0.24;
        Vec3::new(x * angle.cos(), j as f32 * 0.5, x * angle.sin())
    });
    let id = fix(&mut g, source, SymmetryAxis::X);
    let p = checked(&g, id);
    for row in p.as_chunks::<3>().0 {
        close(row[0].reflect(Vec3::X), row[2]);
        assert!(row[2].x > 0.93 && row[2].x < 1.08, "{:?}", row);
        assert_eq!(row[1].x, 0.);
    }
}

#[test]
fn auto_on_curved_asymmetric_topology_chooses_the_plane_independent_of_vertex_order() {
    let mut g = Graph::empty();
    let source = imported(&mut g, ASYM);
    let transform = g.add_transform(
        source,
        Transform {
            translation: [-7., 3., 1.],
            rotation: [9., 78., 30.],
            ..Default::default()
        },
        None,
    );
    let id = fix(&mut g, transform, SymmetryAxis::Auto);
    let p = checked(&g, id);
    assert_eq!(g.models.symmetry_info(id).unwrap().axis, 2);
    for (a, b) in [(0, 1), (3, 5)] {
        close(p[a].reflect(Vec3::Z), p[b]);
    }
    for i in [2, 4] {
        assert!(p[i].z.abs() < 1e-5);
    }
}

#[test]
#[ignore = "release symmetry detection timing on a 90k vertex mesh"]
fn benchmark_fix_symmetry() {
    let mut g = Graph::empty();
    let source = grid(&mut g, 300, 300, |i, j| {
        let x = i as f32 / 150. - 1.;
        let y = j as f32 / 150. - 1.;
        Vec3::new(
            x + 0.02 * y * y,
            y,
            -0.5 * x * x + 0.3 * y * y * y + 0.02 * x * y,
        )
    });
    let id = fix(&mut g, source, SymmetryAxis::Auto);
    let start = std::time::Instant::now();
    let p = checked(&g, id);
    let solve = start.elapsed();
    assert_eq!(g.models.symmetry_info(id).unwrap().axis, 0);
    let start = std::time::Instant::now();
    for _ in 0..50 {
        std::hint::black_box(g.evaluate_node(id));
    }
    eprintln!(
        "Fix Symmetry, {} vertices, full {solve:?}, cached {:?}",
        p.len(),
        start.elapsed() / 50
    );
    for row in p.as_chunks::<301>().0 {
        for i in 0..=150 {
            close(row[i].reflect(Vec3::X), row[300 - i]);
        }
    }
}

#[test]
fn tilted_translated_plane_can_be_kept_or_aligned_and_reacts_to_transforms() {
    let mut g = Graph::empty();
    let source = imported(&mut g, PANEL);
    let pose = Transform {
        rotation: [21., -18., 68.],
        translation: [3., -4., 5.],
        ..Default::default()
    };
    let transformed = g.add_transform(source, pose, None);
    let before = positions(&g, transformed);
    let id = fix(&mut g, transformed, SymmetryAxis::Auto);
    let p = checked(&g, id);
    assert_eq!(g.models.symmetry_info(id).unwrap().axis, 1);
    for (a, b) in [(0, 1), (3, 5)] {
        close(p[a].reflect(Vec3::Y), p[b]);
        assert!((p[a].distance(p[b]) - before[a].distance(before[b])).abs() < 1e-5);
    }
    for i in [2, 4] {
        assert!(p[i].y.abs() < 1e-5);
    }
    settings(&mut g, id).align = false;
    for (p, q) in checked(&g, id).into_iter().zip(&before) {
        close(p, *q);
    }
    let Kind::Transform(t) = &mut g.get_mut(transformed).unwrap().kind else {
        panic!()
    };
    t.rotation = [0., 0., 0.];
    settings(&mut g, id).align = true;
    let after = checked(&g, id);
    assert_eq!(g.models.symmetry_info(id).unwrap().axis, 0);
    close(after[0], Vec3::new(-1., -5., 5.3));
    g.validate().unwrap();
}

#[test]
fn dominance_copies_either_side_and_projects_the_seam_without_reordering() {
    let mut g = Graph::empty();
    let source = imported(&mut g, ASYM);
    let original = positions(&g, source);
    let id = fix(&mut g, source, SymmetryAxis::X);
    settings(&mut g, id).preserve_volume = false;
    let p = checked(&g, id);
    close(p[0], Vec3::new(-1.2, -0.9, 0.4));
    close(p[1], p[0].reflect(Vec3::X));
    close(p[2], Vec3::new(0., -1., -0.2));
    assert_eq!(counts(&g, source), counts(&g, id));
    let input = g.evaluate_node(source);
    let output = g.evaluate_node(id);
    assert_eq!(input.parts[0].key, output.parts[0].key);
    assert_eq!(input.parts[0].shape, output.parts[0].shape);
    assert!(Arc::ptr_eq(
        &output.parts[0].deformations[0].positions,
        &g.evaluate_node(id).parts[0].deformations[0].positions
    ));
    settings(&mut g, id).preserve_volume = true;
    for (w, kept, other) in [(-1., 0, 1), (1., 1, 0)] {
        settings(&mut g, id).dominance = w;
        let p = checked(&g, id);
        close(p[kept], original[kept]);
        close(p[other], original[kept].reflect(Vec3::X));
    }
    settings(&mut g, id).offset = 0.25;
    let p = checked(&g, id);
    close(p[0], Vec3::new(-0.9, -0.8, 0.5));
    close(p[2], Vec3::new(0.25, -1., -0.2));
    assert_eq!(positions(&g, source), original);
    let restored: Graph = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    restored.validate().unwrap();
    assert_eq!(checked(&restored, id), p);
}

#[test]
fn sparse_influence_blends_the_complete_solution_and_strength_zero_bypasses() {
    let mut g = Graph::empty();
    let source = imported(&mut g, ASYM);
    let before = positions(&g, source);
    let mask = attribute(&mut g, source, Element::Vertex, &[(0, 0.5)]);
    let id = fix(&mut g, mask, SymmetryAxis::X);
    let node = g.get(id).unwrap();
    assert_eq!(node.inputs, [Some(source), Some(mask)]);
    assert_eq!(node.input_label(node.links().last().unwrap()), "Influence");
    settings(&mut g, id).dominance = 1.;
    settings(&mut g, id).strength = 0.5;
    let p = checked(&g, id);
    close(p[0], before[0].lerp(before[1].reflect(Vec3::X), 0.25));
    assert_eq!(p[1..], before[1..]);
    settings(&mut g, id).strength = 0.;
    assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    assert_eq!(positions(&g, id), before);
    g.validate().unwrap();
}

#[test]
fn volume_preservation_corrects_a_twisted_shell() {
    let mut g = Graph::empty();
    let source = g.add(Kind::Source(Primitive::CUBE), None);
    let top = attribute(
        &mut g,
        source,
        Element::Vertex,
        &[(4, 1.), (5, 1.), (6, 1.), (7, 1.)],
    );
    let twist = g.add(
        Kind::Transform(Transform {
            rotation: [0., 0., 38.],
            ..Default::default()
        }),
        Some(top),
    );
    let id = fix(&mut g, twist, SymmetryAxis::X);
    let indices = MeshCache::default()
        .update(&g.evaluate_node(twist), None)
        .indices
        .clone();
    let volume = |p: &[Vec3]| {
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|i| p[i as usize]);
                a.dot(b.cross(c)) / 6.
            })
            .sum::<f32>()
            .abs()
    };
    let before = positions(&g, twist);
    settings(&mut g, id).preserve_volume = false;
    let linear = checked(&g, id);
    settings(&mut g, id).preserve_volume = true;
    let p = checked(&g, id);
    assert!((volume(&linear) - volume(&before)).abs() > 0.01);
    assert!((volume(&p) - volume(&before)).abs() < 1e-4);
    for i in [0, 2, 4, 6] {
        close(p[i].reflect(Vec3::X), p[i + 1]);
    }
}

fn detached_parts(base: &str) -> (String, Vec<(usize, usize)>) {
    let mut obj = base.to_owned();
    // Paired octahedra with different vertex order and a small translation.
    let mut next = base.lines().filter(|line| line.starts_with("v ")).count() + 1;
    let mut mates = Vec::new();
    for (x, y, z, scale) in [
        (0.36, 1.22, 0.12, 0.17),
        (0.14, 0.35, 0.2, 0.08),
        (0.33, 0.33, 0.18, 0.07),
    ] {
        for (side, order) in [(1., [0, 1, 2, 3, 4, 5]), (-1., [3, 1, 4, 5, 0, 2])] {
            let mut ids = [0; 6];
            for k in order {
                let v = [
                    Vec3::X,
                    Vec3::Y,
                    Vec3::NEG_X,
                    Vec3::NEG_Y,
                    Vec3::Z,
                    Vec3::NEG_Z,
                ][k] * scale;
                let shift = if side > 0. { 0. } else { 0.025 };
                obj.push_str(&format!(
                    "v {} {} {}\n",
                    side * (x + v.x) + shift,
                    y + v.y + shift,
                    z + v.z
                ));
                ids[k] = next;
                next += 1;
            }
            if side < 0. {
                for (i, &other) in ids.iter().enumerate() {
                    mates.push((next - 13 + i, other - 1));
                }
            }
            for i in 0..4 {
                let (a, b) = (ids[i], ids[(i + 1) % 4]);
                let (a, b) = if side > 0. { (a, b) } else { (b, a) };
                obj.push_str(&format!("f {a} {b} {}\nf {b} {a} {}\n", ids[4], ids[5]));
            }
        }
    }
    let lash = next - 1;
    for side in [1., -1.] {
        let shift = if side > 0. { 0. } else { 0.04 };
        for (x, y) in [(0.2, 1.5), (0.52, 1.5), (0.48, 1.6), (0.18, 1.6)] {
            obj.push_str(&format!("v {} {} 0.3\n", side * x, y + shift));
        }
        obj.push_str(&format!(
            "f {} {} {} {}\n",
            next,
            next + 1,
            next + 2,
            next + 3
        ));
        next += 4;
    }
    for i in 0..4 {
        mates.push((lash + i, lash + 4 + i));
    }
    // A separate centered jaw, followed by a single unmatched triangle.
    obj.push_str("v -0.3 0.1 0.1\nv 0.4 0.1 0.1\nv 0.3 0.2 0.15\nv -0.3 0.2 0.15\n");
    obj.push_str(&format!(
        "f {} {} {} {}\n",
        next,
        next + 1,
        next + 2,
        next + 3
    ));
    mates.extend([(next, next - 1), (next + 1, next + 2)]);
    obj.push_str("v 0.3 0 0\nv 0.5 0 0\nv 0.4 0.1 0\n");
    obj.push_str(&format!("f {} {} {}\n", next + 4, next + 5, next + 6));
    (obj, mates)
}

#[test]
fn eyes_teeth_and_lash_cards_share_a_plane_without_changing_indices() {
    let mut g = Graph::empty();
    let (obj, mates) = detached_parts(PANEL);
    let source = imported(&mut g, &obj);
    let original = positions(&g, source);
    let id = fix(&mut g, source, SymmetryAxis::Auto);
    let p = checked(&g, id);
    let info = g.models.symmetry_info(id).unwrap();
    assert_eq!(info.paired_parts, 4);
    assert_eq!(
        (info.unmatched, info.unmatched_vertices, info.seam),
        (1, 3, 2)
    );
    assert_eq!(counts(&g, source), counts(&g, id));
    for &(i, j) in &mates {
        close(p[i].reflect(Vec3::X), p[j]);
    }
    close(p[6], original[6] - Vec3::new(0.0125, -0.0125, 0.));
    assert_eq!(p[p.len() - 3..], original[original.len() - 3..]);
    settings(&mut g, id).dominance = 1.;
    let p = checked(&g, id);
    for &(i, j) in &mates {
        close(p[i], original[i]);
        close(p[j], p[i].reflect(Vec3::X));
    }
    g.validate().unwrap();
}

#[test]
fn pose_balance_limits_stretch_at_a_bent_joint_and_can_be_disabled() {
    let mut g = Graph::empty();
    let source = grid(&mut g, 24, 4, |i, j| {
        let x = i as f32 - 12.;
        let (s, c) = if x > 7. { 1.4_f32.sin_cos() } else { (0., 1.) };
        let y = j as f32;
        Vec3::new(7. + (x - 7.) * c, y * y * 0.65, (x - 7.) * s)
    });
    let original = positions(&g, source);
    let id = fix(&mut g, source, SymmetryAxis::Auto);
    settings(&mut g, id).dominance = 1.;
    let p = checked(&g, id);
    assert_eq!(g.models.symmetry_info(id).unwrap().axis, 0);
    for row in p.as_chunks::<25>().0 {
        for i in 0..=12 {
            close(row[i].reflect(Vec3::X), row[24 - i]);
        }
        assert!(row[24].z > 0.5 && row[24].z < original[24].z - 0.5);
        for edge in row.windows(2) {
            assert!((edge[0].distance(edge[1]) - 1.).abs() < 0.1);
        }
    }
    settings(&mut g, id).balance_pose = false;
    let direct = checked(&g, id);
    close(direct[24], original[24]);
}

#[test]
fn joined_accessory_follows_its_surface_rigidly() {
    let mut g = Graph::empty();
    let surface = grid(&mut g, 20, 8, |i, j| {
        let x = i as f32 - 10.;
        let z = if i < 10 {
            0.
        } else if i > 10 {
            0.2
        } else {
            0.1
        };
        Vec3::new(x, j as f32, z)
    });
    let accessory = imported(&mut g, "v -8 4 0.1\nv -8.2 4 0.1\nv -8 4.1 0.16\nf 1 2 3\n");
    let joined = g.add_from_selection(Kind::JoinMesh, &[surface, accessory]);
    let before = positions(&g, joined);
    let id = fix(&mut g, joined, SymmetryAxis::X);
    settings(&mut g, id).preserve_volume = false;
    for (dominance, motion) in [(1., 0.2), (0., 0.1), (-1., 0.)] {
        settings(&mut g, id).dominance = dominance;
        let p = checked(&g, id);
        assert_eq!(g.models.symmetry_info(id).unwrap().unmatched, 1);
        for i in p.len() - 3..p.len() {
            close(p[i], before[i] + Vec3::Z * motion);
        }
    }
}

#[test]
fn separate_pieces_can_define_the_plane_without_a_body() {
    let mut g = Graph::empty();
    let src = imported(
        &mut g,
        "v 1 0 0\nv 2 0 0\nv 1 1 0\nv -1 0 0\nv -1 1 0\nv -2 0 0\nf 1 2 3\nf 4 5 6\n",
    );
    let id = fix(&mut g, src, SymmetryAxis::Auto);
    let p = checked(&g, id);
    assert_eq!(g.models.symmetry_info(id).unwrap().paired_parts, 1);
    assert_eq!(p, positions(&g, src));
}

#[test]
fn malformed_accessory_does_not_block_the_main_mesh() {
    let mut g = Graph::empty();
    let main = imported(&mut g, ASYM);
    let extra = imported(
        &mut g,
        "v 10 0 0\nv 16 0 0\nv 10 4 0\nv 10 -4 0\nf 1 2 3\nf 1 2 4\n",
    );
    let joined = g.add_from_selection(Kind::JoinMesh, &[extra, main]);
    let id = fix(&mut g, joined, SymmetryAxis::Auto);
    let alone = fix(&mut g, main, SymmetryAxis::Auto);
    let result = checked(&g, id);
    assert_eq!(g.models.symmetry_info(id).unwrap().unmatched, 1);
    assert_eq!(result[..6], checked(&g, alone));
}

#[test]
fn unmatched_or_nonmanifold_input_is_unchanged_with_a_diagnostic() {
    let mut g = Graph::empty();
    for obj in [
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv -1 0 0\nv -1 1 0\nv -1 -1 0\nv 1 -1 0\nf 1 2 3\nf 1 3 5 4\nf 1 4 6 7 2\n",
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 -1 0\nf 1 2 3\nf 1 2 4\n",
    ] {
        let source = imported(&mut g, obj);
        let id = fix(&mut g, source, SymmetryAxis::Auto);
        assert_eq!(positions(&g, id), positions(&g, source));
        assert!(g.models.error(id, 0).is_some());
        assert!(g.evaluate_node(id).parts[0].deformations.is_empty());
    }
}

#[test]
fn menu_properties_undo_and_reset() {
    let mut h = transforms::cube();
    let mesh = h.studio.selected[0];
    let id = h.add("Fix Symmetry");
    h.frame(vec![]);
    assert_eq!(h.studio.graph.get(id).unwrap().inputs, [Some(mesh), None]);
    h.label("Mirror pairs");
    h.label("Preserve volume");
    h.click(h.label("Positive"));
    assert_eq!(settings(&mut h.studio.graph, id).dominance, 1.);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(settings(&mut h.studio.graph, id).dominance, 0.);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(settings(&mut h.studio.graph, id).dominance, 1.);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(*settings(&mut h.studio.graph, id), FixSymmetry::default());
    h.studio.graph.validate().unwrap();
}
