use super::*;

pub(super) fn camera(g: &Graph, root: NodeId) -> Camera {
    for node in g.get(root).into_iter().chain(g.nodes.iter()) {
        if let Kind::Render(s) = &node.kind {
            if let Some(n) = node.inputs[0].and_then(|id| g.get(id))
                && let Kind::Camera(c) = n.kind
            {
                return c;
            }
            return s.camera;
        }
    }
    Camera::default()
}
fn axis(s: &str) -> Vec3 {
    match s {
        "X" => Vec3::X,
        "Y" => Vec3::Y,
        _ => Vec3::Z,
    }
}
fn inverse(m: Mat4) -> Mat4 {
    if m.determinant().abs() > 1e-12 {
        m.inverse()
    } else {
        Mat4::IDENTITY
    }
}
fn towards(a: Vec3, b: Vec3, pivot: Vec3) -> Quat {
    if pivot == Vec3::ZERO {
        return Quat::from_rotation_arc(a, b);
    }
    let (a, b) = (a - pivot * a.dot(pivot), b - pivot * b.dot(pivot));
    Quat::from_axis_angle(pivot, pivot.dot(a.cross(b)).atan2(a.dot(b)))
}
// One-sided Jacobi rotations orthogonalize the columns of the linear transform.
fn svd(m: Mat4) -> (Mat4, Vec3, Mat4) {
    let mut u = Mat3::from_mat4(m);
    let mut v = Mat3::IDENTITY;
    for _ in 0..12 {
        let mut done = true;
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            let (a, b) = (u.col(i), u.col(j));
            let (aa, bb, ab) = (a.length_squared(), b.length_squared(), a.dot(b));
            if ab.abs() <= 1e-6 * (aa * bb).sqrt() {
                continue;
            }
            done = false;
            let (s, c) = (0.5 * (2. * ab).atan2(bb - aa)).sin_cos();
            for matrix in [&mut u, &mut v] {
                let (x, y) = (matrix.col(i), matrix.col(j));
                *matrix.col_mut(i) = c * x - s * y;
                *matrix.col_mut(j) = s * x + c * y;
            }
        }
        if done {
            break;
        }
    }
    for (i, j) in [(0, 1), (1, 2), (0, 1)] {
        if u.col(i).length_squared() < u.col(j).length_squared() {
            for matrix in [&mut u, &mut v] {
                let x = matrix.col(i);
                *matrix.col_mut(i) = matrix.col(j);
                *matrix.col_mut(j) = x;
            }
        }
    }
    let s = Vec3::from(std::array::from_fn(|i| u.col(i).length()));
    u.x_axis = u.x_axis.try_normalize().unwrap_or(Vec3::X);
    u.y_axis = u
        .y_axis
        .try_normalize()
        .unwrap_or_else(|| u.x_axis.any_orthonormal_vector());
    u.z_axis = u
        .z_axis
        .try_normalize()
        .unwrap_or_else(|| u.x_axis.cross(u.y_axis));
    (Mat4::from_mat3(u), s, Mat4::from_mat3(v))
}
fn project(pos: Vec3, projection: Mat4, depth: bool) -> Vec4 {
    if depth {
        return gray(-pos.z);
    }
    let d = projection * pos.extend(1.);
    ((d.truncate().truncate() * div(0.5, d.w)) + 0.5)
        .extend(0.)
        .extend(1.)
}
fn unproject(uv: Vec2, depth: f32, inv: Mat4, world: Mat4) -> Vec4 {
    let a = inv.project_point3((2. * uv - 1.).extend(0.));
    let b = inv.project_point3((2. * uv - 1.).extend(0.9));
    world
        .transform_point3(a.lerp(b, div(-depth - a.z, b.z - a.z)))
        .extend(1.)
}
impl Args<'_> {
    pub(super) fn space(&self, g: &Graph) -> ResultNode {
        let p = self.first();
        let o = self.out;
        let result = match self.id {
            "FunctionNodeCombineMatrix" => {
                Matrix(Mat4::from_cols_array(&std::array::from_fn(|i| p.f(i))))
            }
            "FunctionNodeCombineTransform" => Matrix(Mat4::from_scale_rotation_translation(
                p.v(2),
                self.rotation(1),
                p.v(0),
            )),
            "FunctionNodeInvertMatrix" => {
                if o == 1 {
                    num(f32::from(self.mat(0).determinant().abs() > 1e-12))
                } else {
                    Matrix(inverse(self.mat(0)))
                }
            }
            "FunctionNodeMatrixDeterminant" => num(self.mat(0).determinant()),
            "FunctionNodeMatrixSVD" => {
                let (u, s, v) = svd(self.mat(0));
                match o {
                    0 => Matrix(u),
                    1 => vec(s),
                    _ => Matrix(v),
                }
            }
            "FunctionNodeMatrixMultiply" => Matrix(self.mat(0) * self.mat(1)),
            "FunctionNodeSeparateMatrix" => num(self.mat(0).to_cols_array()[o]),
            "FunctionNodeSeparateTransform" => {
                let m = self.mat(0);
                let (s, q, t) = m.to_scale_rotation_translation();
                match o {
                    0 => vec(t),
                    1 => Rotation(if q.is_finite() { q } else { Quat::IDENTITY }),
                    _ => vec(s),
                }
            }
            "FunctionNodeTransposeMatrix" => Matrix(self.mat(0).transpose()),
            "FunctionNodeProjectPoint"
            | "FunctionNodeTransformPoint"
            | "FunctionNodeTransformDirection" => {
                return self.map(|p| {
                    let m = self.mat(1);
                    let a = p.v(0);
                    (match self.id {
                        "FunctionNodeProjectPoint" => m.project_point3(a),
                        "FunctionNodeTransformPoint" => m.transform_point3(a),
                        _ => m.transform_vector3(a),
                    })
                    .extend(1.)
                });
            }
            "FunctionNodeAlignRotationToVector" => {
                let q = self.rotation(0);
                let a = q * axis(self.mode("axis"));
                let pivot = if self.mode("pivot_axis") == "AUTO" {
                    Vec3::ZERO
                } else {
                    q * axis(self.mode("pivot_axis"))
                };
                let r = towards(a, p.v(2).try_normalize().unwrap_or(a), pivot);
                Rotation(q.slerp(r * q, p.f(1)))
            }
            "FunctionNodeAxesToRotation" => {
                let a = axis(self.mode("primary_axis"));
                let b = axis(self.mode("secondary_axis"));
                let v = p.v(0).try_normalize().unwrap_or(a);
                let q = towards(a, v, Vec3::ZERO);
                Rotation(towards(q * b, p.v(1), v) * q)
            }
            "FunctionNodeAxisAngleToRotation" => Rotation(Quat::from_axis_angle(
                p.v(0).try_normalize().unwrap_or(Vec3::Z),
                p.f(1),
            )),
            "FunctionNodeEulerToRotation" => Rotation(euler(p.v(0))),
            "FunctionNodeInvertRotation" => Rotation(self.rotation(0).conjugate()),
            "ShaderNodeMix:ROTATION" => Rotation(self.rotation(1).slerp(
                self.rotation(2),
                if self.flag("clamp_factor") {
                    p.f(0).clamp(0., 1.)
                } else {
                    p.f(0)
                },
            )),
            "FunctionNodeQuaternionToRotation" => {
                let q = Quat::from_xyzw(p.f(1), p.f(2), p.f(3), p.f(0));
                Rotation(if q.length_squared() < 1e-12 {
                    Quat::IDENTITY
                } else {
                    q.normalize()
                })
            }
            "FunctionNodeRotateRotation" => {
                let (a, b) = (self.rotation(0), self.rotation(1));
                Rotation(if self.mode("rotation_space") == "LOCAL" {
                    a * b
                } else {
                    b * a
                })
            }
            "FunctionNodeRotateVector" => {
                return self.map(|p| (self.rotation(1) * p.v(0)).extend(1.));
            }
            "FunctionNodeRotationToAxisAngle" => {
                let (a, t) = self.rotation(0).to_axis_angle();
                if o == 0 { vec(a) } else { num(t) }
            }
            "FunctionNodeRotationToEuler" => vec(self.rotation(0).to_euler(EulerRot::XYZ).into()),
            "FunctionNodeRotationToQuaternion" => num(self.rotation(0).to_array()[(o + 3) % 4]),
            "GeometryNodeInputActiveCamera" => {
                let name = g
                    .nodes
                    .iter()
                    .find_map(|n| match n.kind {
                        Kind::Camera(cam) if cam == self.camera => Some(n.name.as_str()),
                        _ => None,
                    })
                    .unwrap_or_default();
                Text(name.into())
            }
            "GeometryNodeIsViewport" => num(0.),
            "GeometryNodeBoneInfo" => {
                let name = if self.text(1).is_empty() {
                    self.text(0)
                } else {
                    self.text(1)
                };
                let bone = g.nodes.iter().find(|n| n.bone() && n.name == name);
                if o == 5 {
                    return Ok(num(f32::from(bone.is_some())));
                }
                let Some(n) = bone else {
                    return Ok(if o < 4 {
                        Matrix(Mat4::IDENTITY)
                    } else {
                        num(0.)
                    });
                };
                let Kind::Bone(t) = n.kind else {
                    unreachable!()
                };
                let world = g.bone_space(Some(n.id), &[]).matrix;
                let local = inverse(g.bone_space(n.inputs[0], &[]).matrix) * world;
                let rest = Mat4::from_rotation_translation(t.pivot_rotation(), t.pivot.into());
                match o {
                    0 => Matrix(world),
                    1 => Matrix(local),
                    2 => Matrix(inverse(rest) * local),
                    3 => Matrix(rest),
                    4 => num(1.),
                    _ => num(0.),
                }
            }
            "GeometryNodeObjectInfo" => {
                let name = self.text(0);
                let m = if name.is_empty() {
                    let t = self.camera.transform;
                    Mat4::from_rotation_translation(t.rotation(), t.translation.into())
                } else {
                    let n = g
                        .nodes
                        .iter()
                        .find(|n| n.name == name)
                        .ok_or_else(|| format!("Unknown uv3D object {name}"))?;
                    match n.kind {
                        Kind::Bone(_) => g.bone_space(Some(n.id), &[]).matrix,
                        Kind::Transform(t) => t.matrix(Quat::IDENTITY, t.pivot.into()),
                        Kind::Camera(cam) => Mat4::from_rotation_translation(
                            cam.transform.rotation(),
                            cam.transform.translation.into(),
                        ),
                        _ => Mat4::IDENTITY,
                    }
                };
                let (s, q, t) = m.to_scale_rotation_translation();
                match o {
                    0 => Matrix(m),
                    1 => vec(t),
                    2 => Rotation(q),
                    3 => vec(s),
                    _ => Text(name.into()),
                }
            }
            "GeometryNodeCameraInfo"
            | "CompositorNodeGroup:3D to Screen Space"
            | "CompositorNodeGroup:Screen to 3D Space" => {
                let name = self.text(match self.id {
                    "GeometryNodeCameraInfo" => 0,
                    "CompositorNodeGroup:3D to Screen Space" => 1,
                    _ => 2,
                });
                let cam = if name.is_empty() {
                    self.camera
                } else {
                    g.nodes
                        .iter()
                        .find_map(|n| {
                            if let Kind::Camera(c) = n.kind
                                && n.name == name
                            {
                                Some(c)
                            } else {
                                None
                            }
                        })
                        .ok_or("Unknown uv3D camera")?
                };
                let t = cam.transform;
                let world = Mat4::from_rotation_translation(t.rotation(), t.translation.into());
                let aspect = self.render_size[0] as f32 / self.render_size[1] as f32;
                let h = cam.height * 0.5;
                let w = h * aspect;
                let fov = cam.fov.to_radians();
                let (near, far) = (0.01, 10000.);
                let projection = if cam.ortho {
                    Mat4::orthographic_rh(-w, w, -h, h, near, far)
                } else {
                    Mat4::perspective_rh(fov, aspect, near, far)
                };
                if self.id == "CompositorNodeGroup:3D to Screen Space" {
                    let view = inverse(world);
                    return self.map(|p| {
                        let v = view.transform_point3(p.v(0));
                        if o == 1 && p.b(2) {
                            gray((-v.z).clamp(near, far))
                        } else {
                            project(v, projection, o == 1)
                        }
                    });
                }
                if self.id == "CompositorNodeGroup:Screen to 3D Space" {
                    let inv = inverse(projection);
                    return self.map(|p| unproject(p.xy(0), p.f(1), inv, world));
                }
                match o {
                    0 => Matrix(projection),
                    1 => num(18. / (aspect * (fov * 0.5).tan())),
                    2 => vec(Vec3::new(36., 36. / aspect, 0.)),
                    3 => vec(Vec3::ZERO),
                    4 => num(near),
                    5 => num(far),
                    6 => num(Vec3::from(t.translation).length()),
                    7 => num(f32::from(cam.ortho)),
                    _ => num(cam.height),
                }
            }
            "CompositorNodeGroup:Project with Depth" => {
                let inv = inverse(self.mat(2));
                return self
                    .map(|p| unproject(p.xy(0), p.f(1).max(p.f(4)).min(p.f(5)), inv, self.mat(3)));
            }
            "CompositorNodeGroup:Transform and Project" => {
                return self
                    .map(|p| project(self.mat(1).transform_point3(p.v(0)), self.mat(2), o == 1));
            }
            "CompositorNodeGroup:Combine Cylindrical" | "CompositorNodeGroup:Combine Spherical" => {
                return self.map(|p| {
                    let (r, t) = (p.f(0), p.f(2));
                    let (r, z) = if self.id.ends_with("Spherical") {
                        (r * t.sin(), r * t.cos())
                    } else {
                        (r, t)
                    };
                    (r * Vec2::from_angle(p.f(1))).extend(z).extend(1.)
                });
            }
            "CompositorNodeGroup:Separate Cylindrical"
            | "CompositorNodeGroup:Separate Spherical" => {
                return self.scalar(|p| {
                    let v = p.v(0);
                    let spherical = self.id.ends_with("Spherical");
                    match o {
                        0 if spherical => v.length(),
                        0 => p.xy(0).length(),
                        1 => v.y.atan2(v.x),
                        _ if spherical => p.xy(0).length().atan2(v.z),
                        _ => v.z,
                    }
                });
            }
            "CompositorNodeSceneTime" => num(self.frame as f32
                / if o == 0 {
                    g.timeline.fps.max(1) as f32
                } else {
                    1.
                }),
            "CompositorNodeTime" => num(self.curve(0, ramp(self.frame as f32, p.f(0), p.f(1)))),
            "CompositorNodeGroup:Retime" => {
                let step = p.f(1).max(1.);
                let f = ((self.frame as f32 * p.f(2) + p.f(0)) / step).floor() * step;
                num(if p.b(3) {
                    f.rem_euclid(p.f(4).max(1.))
                } else {
                    f
                })
            }
            _ => unreachable!(),
        };
        Ok(result)
    }
}
