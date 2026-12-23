//! Known correspondences let us measure sliding and distortion, not just
//! the (often very small) distance to the nearest target triangle.
use super::*;

struct Sample {
    mesh: Mesh,
    points: Vec<Vec3>,
}

impl Sample {
    fn new(points: Vec<Vec3>, faces: Vec<Vec<u32>>) -> Self {
        let obj = ObjMesh::generated(
            points.iter().map(|p| p.to_array()).collect(),
            faces.into_iter().map(Into::into).collect(),
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let mesh = Mesh::join(&[Primitive::Obj(Some(Arc::new(obj)))]);
        Self { mesh, points }
    }

    fn grid(w: u32, h: u32, f: impl Fn(f32, f32) -> Vec3) -> Self {
        let mut points = Vec::new();
        let mut faces = Vec::new();
        for j in 0..=h {
            for i in 0..=w {
                let v = points.len() as u32;
                points.push(f(
                    2. * i as f32 / w as f32 - 1.,
                    2. * j as f32 / h as f32 - 1.,
                ));
                if i < w && j < h {
                    faces.push(vec![v, v + 1, v + w + 2, v + w + 1]);
                }
            }
        }
        Self::new(points, faces)
    }

    fn fit(&self, fixed: &Sample, pairs: &[(u32, u32)], settings: SoftAlignment) -> Vec<Vec3> {
        let picks = PointPairs {
            points: [
                pairs.iter().map(|p| Anchor::vertex(p.0)).collect(),
                pairs.iter().map(|p| Anchor::vertex(p.1)).collect(),
            ],
            ..Default::default()
        };
        let pairs = Correspondences::Picks(picks);
        let points = pairs.resolve(&self.points, &fixed.points).unwrap();
        let delta = settings
            .fit(
                (&self.mesh, &self.points),
                Some(&Index::new((&fixed.mesh, fixed.points.clone()))),
                &pairs,
                &points,
            )
            .unwrap();
        self.points.iter().zip(delta).map(|(&p, d)| p + d).collect()
    }
}

fn rms(a: &[Vec3], b: &[Vec3]) -> f32 {
    (a.iter()
        .zip(b)
        .map(|(x, y)| x.distance_squared(*y))
        .sum::<f32>()
        / a.len() as f32)
        .sqrt()
}

#[test]
fn contradictory_pairs_cannot_invert_a_flat_template_with_fold_protection() {
    let source = Sample::grid(12, 12, |x, y| Vec3::new(x, y, 0.));
    let pins = [(0, 0), (12, 12), (156, 156), (168, 168), (83, 85), (85, 83)];
    let settings = SoftAlignment {
        levels: 1,
        surface: 0.,
        landmarks: 1000.,
        ..Default::default()
    };
    let p = source.fit(&source, &pins, settings);
    for tri in source.mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| p[i as usize]);
        assert!((b - a).cross(c - a).z > 0.);
    }
    let free = source.fit(
        &source,
        &pins,
        SoftAlignment {
            prevent_folds: false,
            ..settings
        },
    );
    assert!(free[83].x > free[85].x);
}

#[test]
fn landmark_only_fit_leaves_unconnected_shells_in_place() {
    let points = vec![
        Vec3::ZERO,
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::X + Vec3::Z,
        Vec3::Y + Vec3::Z,
    ];
    let faces = vec![vec![0, 1, 2], vec![3, 4, 5]];
    let source = Sample::new(points.clone(), faces.clone());
    let fixed = Sample::new(points.iter().map(|p| *p + Vec3::X).collect(), faces);
    let p = source.fit(
        &fixed,
        &[(0, 0), (1, 1), (2, 2)],
        SoftAlignment {
            surface: 0.,
            ..Default::default()
        },
    );
    assert!(rms(&p[..3], &fixed.points[..3]) < 1e-5);
    assert_eq!(p[3..], points[3..]);
}

#[test]
fn closed_ellipsoid_keeps_facing_and_recovers_volume() {
    let shell = |n: u32, scale: Vec3| {
        let mut p = vec![Vec3::NEG_Y * scale, Vec3::Y * scale];
        let mut faces = Vec::new();
        let k = |i: u32, j: u32| 2 + i * n + j % n;
        for i in 0..n / 2 - 1 {
            let t = std::f32::consts::TAU * (i + 1) as f32 / n as f32;
            for j in 0..n {
                let a = std::f32::consts::TAU * j as f32 / n as f32;
                p.push(scale * Vec3::new(t.sin() * a.cos(), -t.cos(), t.sin() * a.sin()));
                if i == 0 {
                    faces.push(vec![0, k(i, j), k(i, j + 1)]);
                }
                if i == n / 2 - 2 {
                    faces.push(vec![1, k(i, j + 1), k(i, j)]);
                } else {
                    faces.push(vec![k(i, j), k(i + 1, j), k(i + 1, j + 1), k(i, j + 1)]);
                }
            }
        }
        Sample::new(p, faces)
    };
    let source = shell(40, Vec3::ONE);
    let fixed = shell(54, Vec3::new(0.82, 1.22, 1.08));
    let p = source.fit(&fixed, &[], Default::default());
    let mut volume = 0.;
    for tri in source.mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| p[i as usize]);
        let area = a.dot((b - a).cross(c - a));
        assert!(area > 0.);
        volume += area / 6.;
    }
    let expected = 4. * std::f32::consts::PI / 3. * 0.82 * 1.22 * 1.08;
    let ratio = volume / expected;
    eprintln!("Ellipsoid: volume ratio {ratio:.6}");
    assert!((1. - ratio).abs() < 0.025);
}

#[test]
fn legacy_settings_and_inconsistent_scan_normals() {
    let legacy:SoftAlignment=serde_json::from_str(r#"{"iterations":8,"smooth_start":10,"smooth_end":0.2,"surface":1,"landmarks":100,"distance":0,"strength":1}"#).unwrap();
    assert_eq!(legacy, SoftAlignment::default());
    let source = Sample::grid(12, 12, |x, y| Vec3::new(x, y, 0.));
    let fixed = Sample::grid(9, 9, |x, y| Vec3::new(-x, y, 0.1));
    let settings = SoftAlignment {
        normal_angle: 180.,
        ..legacy
    };
    let p = source.fit(&fixed, &[], settings);
    assert!(p.iter().all(|v| (v.z - 0.1).abs() < 1e-4));
    let limited = source.fit(
        &fixed,
        &[],
        SoftAlignment {
            distance: 0.03,
            ..settings
        },
    );
    assert_eq!(limited, source.points);
    assert!(
        !SoftAlignment {
            normal_angle: 181.,
            ..settings
        }
        .valid()
    );
    assert!(
        !SoftAlignment {
            levels: 0,
            ..settings
        }
        .valid()
    );
}

#[test]
fn broad_landmarks_capture_a_large_pose_change() {
    let template = |x: f32, y: f32| Vec3::new(x, y, -0.25 * x * x - 0.18 * y * y);
    let source = Sample::grid(24, 24, template);
    let pose = Quat::from_rotation_y(1.95) * Quat::from_rotation_z(0.35);
    let fixed = Sample::grid(24, 24, |x, y| {
        Vec3::new(0.7, -0.5, 0.2)
            + pose * (template(x, y) * 1.12 + Vec3::Z * (0.06 * (1. - x * x) * (1. - y * y)))
    });
    let pins = [0, 24, 600, 624, 312].map(|i| (i, i));
    let p = source.fit(&fixed, &pins, Default::default());
    let error = rms(&p, &fixed.points);
    eprintln!("Large pose: RMS {error:.6}");
    assert!(error < 0.025);
}

#[test]
fn incomplete_scan_does_not_drag_the_template_into_the_cut() {
    let source = Sample::grid(36, 36, |x, y| Vec3::new(x, y, 0.));
    let fixed = Sample::grid(19, 24, |x, y| Vec3::new(x * 0.68, y, 0.12));
    let p = source.fit(&fixed, &[], Default::default());
    let expected: Vec<_> = source.points.iter().map(|&v| v + Vec3::Z * 0.12).collect();
    let error = rms(&p, &expected);
    eprintln!("Cropped surface: RMS {error:.6}");
    assert!(error < 0.003);
}

fn curved_patch(size: u32) -> (Sample, Sample) {
    // Two different tessellations. The second surface has a narrow ridge,
    // a pair of concave regions, and a broad change of curvature.
    let shape = |x: f32, y: f32| -0.22 * x * x - 0.09 * y * y;
    let base = Sample::grid(size, size, |x, y| Vec3::new(x, y, shape(x, y)));
    let fixed = Sample::grid(size + 7, size + 5, |x, y| {
        let ridge = 0.19 * (-55. * x * x - 5. * (y + 0.12).powi(2)).exp();
        let sockets = 0.085 * (-38. * (x.abs() - 0.35).powi(2) - 38. * (y - 0.27).powi(2)).exp();
        Vec3::new(x, y, shape(x, y) * 1.23 + 0.06 + ridge - sockets)
    });
    (base, fixed)
}

#[test]
fn curved_detail_survives_different_tessellation() {
    let (source, fixed) = curved_patch(48);
    let p = source.fit(&fixed, &[], Default::default());
    let surface = Surface::new((&fixed.mesh, fixed.points.as_slice()));
    let mut max = 0_f32;
    let mut sum = 0.;
    for &v in &p {
        let gap = v.distance(surface.nearest(v).unwrap().1);
        sum += gap * gap;
        max = max.max(gap);
    }
    let error = (sum / p.len() as f32).sqrt();
    let min_ratio = source
        .mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|i| p[i as usize]);
            (b - a).cross(c - a).z * 24. * 24.
        })
        .fold(1., f32::min);
    eprintln!(
        "Curved surface: RMS {error:.6}, max {max:.6}, minimum projected area ratio {min_ratio:.4}"
    );
    assert!(min_ratio > 0.15 && error < 0.00002 && max < 0.0002);
}

#[test]
fn adaptive_stiffness_protects_short_edges_across_scales() {
    let edges = [[0, 1], [1, 2], [2, 3], [3, 3]];
    for scale in [0.01, 1., 100.] {
        let p = [0., 0.01, 1., 2.].map(|x| Vec3::X * (x * scale));
        let w = solver::edge_weights(&p, &edges, true);
        assert!(w[0] > w[1] && w.iter().all(|v| (0.5..=3.).contains(v)));
        assert_eq!(solver::edge_weights(&p, &edges, false), [1.; 4]);
    }
}

#[test]
#[ignore = "release registration timing on a 90k vertex mesh"]
fn benchmark_soft_alignment() {
    let (source, fixed) = curved_patch(300);
    let start = std::time::Instant::now();
    let p = source.fit(&fixed, &[], Default::default());
    eprintln!(
        "Soft alignment, {} vertices: {:?}",
        p.len(),
        start.elapsed()
    );
    assert!(p.iter().all(|v| v.is_finite()));
}

#[test]
fn sparse_landmarks_move_a_dense_patch_without_folding() {
    let source = Sample::grid(40, 40, |x, y| Vec3::new(x, y, 0.));
    let warp = |x: f32, y: f32| {
        let falloff = (1. - x * x) * (1. - y * y);
        Vec3::new(x + 0.32 * falloff, y - 0.09 * falloff, 0.23 * falloff)
    };
    let fixed = Sample::grid(60, 60, warp);
    let known = Sample::grid(40, 40, warp);
    let mut anchors = Vec::new();
    for j in 0..=4 {
        for i in 0..=4 {
            anchors.push(((j * 41 + i) * 10, (j * 61 + i) * 15));
        }
    }
    let p = source.fit(&fixed, &anchors, Default::default());
    let error = rms(&p, &known.points);
    let landmark = anchors
        .iter()
        .map(|&(i, j)| p[i as usize].distance(fixed.points[j as usize]))
        .fold(0., f32::max);
    let inverted = source
        .mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|tri| {
            let [a, b, c] = tri.map(|i| p[i as usize]);
            (b - a).cross(c - a).z <= 0.
        })
        .count();
    let surface = Surface::new((&fixed.mesh, fixed.points.as_slice()));
    let gap = (p
        .iter()
        .map(|&v| v.distance_squared(surface.nearest(v).unwrap().1))
        .sum::<f32>()
        / p.len() as f32)
        .sqrt();
    eprintln!(
        "Patch: RMS {error:.6}, surface RMS {gap:.6}, worst landmark {landmark:.6}, inverted {inverted}"
    );
    assert_eq!(inverted, 0);
    assert!(error < 0.03 && gap < 0.0005 && landmark < 0.001);
}

#[test]
fn folded_strip_preserves_length_between_landmarks() {
    let source = Sample::grid(48, 6, |x, y| Vec3::new(x, 0.15 * y, 0.));
    let fixed = Sample::grid(48, 6, |x, y| {
        let t = 1.65 * x;
        Vec3::new(t.sin() / 1.65, 0.15 * y, (1. - t.cos()) / 1.65)
    });
    let mut pairs = Vec::new();
    for i in (0..=48).step_by(12) {
        for j in [0, 6] {
            let k = j * 49 + i;
            pairs.push((k, k));
        }
    }
    let p = source.fit(
        &fixed,
        &pairs,
        SoftAlignment {
            surface: 0.,
            ..Default::default()
        },
    );
    let error = rms(&p, &fixed.points);
    let strain = source
        .mesh
        .edges
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[a, b]| {
            let (a, b) = (a as usize, b as usize);
            (p[a].distance(p[b]) / source.points[a].distance(source.points[b]) - 1.).abs()
        })
        .sum::<f32>()
        / (source.mesh.edges.len() / 2) as f32;
    eprintln!("Strip: RMS {error:.6}, mean edge strain {strain:.6}");
    assert!(error < 0.035 && strain < 0.04);
}

#[test]
fn close_opposite_sheet_does_not_capture_the_surface() {
    let source = Sample::grid(16, 16, |x, y| Vec3::new(x, y, 0.));
    let q = |z| {
        [
            Vec3::new(-1., -1., z),
            Vec3::new(1., -1., z),
            Vec3::new(1., 1., z),
            Vec3::new(-1., 1., z),
        ]
    };
    let fixed = Sample::new(
        [q(-0.02), q(0.12)].concat(),
        vec![vec![3, 2, 1, 0], vec![4, 5, 6, 7]],
    );
    let p = source.fit(&fixed, &[], Default::default());
    let error = p.iter().map(|v| (v.z - 0.12).abs()).fold(0., f32::max);
    eprintln!("Opposing sheets: max error {error:.6}");
    assert!(error < 1e-4);
}
