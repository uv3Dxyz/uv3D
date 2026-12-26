use super::*;

// A flat field gives an analytic reference for neutral filters and transforms.
// Test other effects by their known values or relationships between outputs.
pub(super) fn check_entry(id: &str, values: &BTreeMap<usize, Signal>, g: &Graph) {
    let source = Vec4::new(0.25, 0.5, 0.25, 1.);
    let uv = Vec2::new(3.5 / 8., 3.5 / 6.);
    let at = |i: usize| values[&i].pixel(uv);
    let same = |want: Vec4| {
        assert!(
            at(0).abs_diff_eq(want, 1e-4),
            "{id} expected {want:?}, got {:?}",
            at(0)
        )
    };
    match id {
        "CompositorNodeBlankImage"
        | "CompositorNodeSwitchView"
        | "CompositorNodeBrightContrast"
        | "CompositorNodeColorBalance"
        | "CompositorNodeColorCorrection"
        | "CompositorNodeExposure"
        | "ShaderNodeGamma"
        | "CompositorNodeHueCorrect"
        | "CompositorNodeHueSat"
        | "CompositorNodeCurveRGB"
        | "CompositorNodeBilateralblur"
        | "CompositorNodeBlur"
        | "CompositorNodeBokehBlur"
        | "CompositorNodeDefocus"
        | "CompositorNodeDBlur"
        | "CompositorNodeVecBlur"
        | "CompositorNodePremulKey"
        | "CompositorNodeConvertColorSpace"
        | "CompositorNodeZcombine"
        | "CompositorNodeSetAlpha"
        | "CompositorNodeKuwahara"
        | "CompositorNodePixelate"
        | "CompositorNodeGroup:Bloom"
        | "CompositorNodeGroup:Chromatic Aberration"
        | "CompositorNodeGroup:Tune Image"
        | "CompositorNodeGroup:Unsharp Mask"
        | "CompositorNodeGroup:Vignette"
        | "CompositorNodeAntiAliasing"
        | "CompositorNodeConvolve"
        | "CompositorNodeDenoise"
        | "CompositorNodeDespeckle"
        | "CompositorNodeFilter"
        | "CompositorNodeGlare"
        | "CompositorNodeInpaint"
        | "NodeGroupInput"
        | "CompositorNodeColorMatte"
        | "CompositorNodeDiffMatte"
        | "CompositorNodeDistanceMatte"
        | "NodeReroute"
        | "CompositorNodeOutputFile"
        | "NodeGroupOutput"
        | "CompositorNodeViewer"
        | "CompositorNodeRLayers"
        | "CompositorNodePlaneTrackDeform"
        | "CompositorNodeStabilize"
        | "CompositorNodeCornerPin"
        | "CompositorNodeCrop"
        | "CompositorNodeDisplace"
        | "CompositorNodeFlip"
        | "CompositorNodeLensdist"
        | "CompositorNodeMovieDistortion"
        | "CompositorNodeRotate"
        | "CompositorNodeScale"
        | "CompositorNodeTransform"
        | "CompositorNodeTranslate"
        | "NodeImplicitConversion" => same(source),
        "CompositorNodeTonemap" => {
            same((source.truncate() / (source.truncate() + 0.4288_f32.powf(0.7))).extend(1.))
        }
        "NodeCombineBundle" => {
            let Signal::Bundle(items) = &values[&0] else {
                panic!("{id}")
            };
            assert_eq!(items["Image"].pixel(uv), source);
            assert_eq!(items["Mask"].pixel(uv), gray(0.));
        }
        "NodeGetBundleItem" => {
            assert!(matches!(&values[&0],Signal::Bundle(b) if b.is_empty()));
            assert_eq!(at(2), gray(0.));
        }
        "NodeSeparateBundle" => {
            same(gray(0.));
            assert_eq!(at(1), gray(0.))
        }
        "NodeStoreBundleItem" => {
            assert!(matches!(&values[&0],Signal::Bundle(b) if b.contains_key("")))
        }
        "CompositorNodeAlphaOver"
        | "ShaderNodeClamp"
        | "ShaderNodeFloatCurve"
        | "ShaderNodeMapRange"
        | "ShaderNodeMath"
        | "FunctionNodeMatrixDeterminant"
        | "GeometryNodeWarning"
        | "FunctionNodeRotationToQuaternion"
        | "FunctionNodeMatchString"
        | "CompositorNodeDoubleEdgeMask" => same(gray(1.)),
        "ShaderNodeBlackbody" => assert!(at(0).min_element() > 0.85 && at(0).max_element() <= 1.01),
        "ShaderNodeValToRGB" | "ShaderNodeMix:RGBA" | "CompositorNodeRGB" => same(gray(0.5)),
        "CompositorNodeCombineColor"
        | "FunctionNodeInputBool"
        | "FunctionNodeInputInt"
        | "FunctionNodeInputIntVector"
        | "ShaderNodeValue"
        | "FunctionNodeInputVector"
        | "CompositorNodeGroup:Combine Cylindrical"
        | "CompositorNodeGroup:Combine Spherical"
        | "CompositorNodeGroup:Separate Cylindrical"
        | "CompositorNodeGroup:Separate Spherical"
        | "CompositorNodeDilateErode"
        | "CompositorNodeBoxMask"
        | "CompositorNodeEllipseMask"
        | "CompositorNodeIDMask"
        | "FunctionNodeBitMath"
        | "FunctionNodeBooleanMath"
        | "FunctionNodeCompare"
        | "FunctionNodeFloatToInt"
        | "FunctionNodeIntegerMath"
        | "ShaderNodeMix:FLOAT"
        | "FunctionNodeProjectPoint"
        | "FunctionNodeTransformDirection"
        | "FunctionNodeTransformPoint"
        | "NodeEnableOutput"
        | "FunctionNodeRotateVector"
        | "FunctionNodeRotationToEuler"
        | "GeometryNodeIsViewport"
        | "CompositorNodeTime"
        | "FunctionNodeFindInString"
        | "FunctionNodeStringLength"
        | "FunctionNodeStringToValue"
        | "CompositorNodeTrackPos"
        | "CompositorNodeNormalize"
        | "CompositorNodeRelativeToPixel"
        | "ShaderNodeMapRange:VECTOR"
        | "ShaderNodeMix:VECTOR"
        | "ShaderNodeRadialTiling"
        | "ShaderNodeSeparateXYZ"
        | "ShaderNodeVectorCurve"
        | "ShaderNodeVectorMath"
        | "ShaderNodeVectorRotate" => same(gray(0.)),
        "CompositorNodeConvertToDisplay" => same(Vec4::new(0.5370987, 0.735357, 0.5370987, 1.)),
        "CompositorNodeInvert" | "CompositorNodeGroup" => same(Vec4::new(0.75, 0.5, 0.75, 1.)),
        "CompositorNodeRGBToBW" => same(gray(0.4288)),
        "CompositorNodeSeparateColor" => {
            for i in 0..4 {
                assert_eq!(at(i), gray(source[i]))
            }
        }
        "GeometryNodeInputFont"
        | "FunctionNodeInputMenu"
        | "GeometryNodeInputObject"
        | "FunctionNodeInputString"
        | "GeometryNodeInputActiveCamera"
        | "FunctionNodeFormatString"
        | "FunctionNodeReplaceString"
        | "FunctionNodeReverseString"
        | "FunctionNodeSetStringCase"
        | "FunctionNodeSliceString"
        | "FunctionNodeTrimString" => {
            assert!(matches!(&values[&0],Text(t) if t.is_empty()), "{id}")
        }
        "CompositorNodeNormal" => same(Vec3::Z.extend(1.)),
        "FunctionNodeInputRotation"
        | "FunctionNodeAlignRotationToVector"
        | "FunctionNodeAxesToRotation"
        | "FunctionNodeAxisAngleToRotation"
        | "FunctionNodeEulerToRotation"
        | "FunctionNodeInvertRotation"
        | "ShaderNodeMix:ROTATION"
        | "FunctionNodeQuaternionToRotation"
        | "FunctionNodeRotateRotation" => assert!(
            matches!(&values[&0],Rotation(q) if q.abs_diff_eq(Quat::IDENTITY,1e-5)),
            "{id}"
        ),
        "CompositorNodePosterize" => same(Vec4::new(2. / 7., 4. / 7., 2. / 7., 1.)),
        "CompositorNodeGroup:3D to Screen Space" => {
            same(Vec4::new(0.5, 0.5, 0., 1.));
            assert!((at(1).x - 9.4).abs() < 1e-4);
        }
        "CompositorNodeGroup:Film Grain" | "CompositorNodeGroup:Sensor Noise" => {
            assert_eq!(at(0).w, 1.);
            assert_ne!(at(0), values[&0].pixel(Vec2::ZERO))
        }
        "CompositorNodeGroup:Project with Depth" => same(Vec4::new(0., 0., -1., 1.)),
        "CompositorNodeGroup:Retime" => same(gray(g.timeline.frame as f32)),
        "CompositorNodeGroup:Screen to 3D Space" => {
            same(Vec3::from(Camera::default().transform.translation).extend(1.))
        }
        "CompositorNodeGroup:Sepia" => same((Vec3::new(1.35, 1.05, 0.75) * 0.4288).extend(1.)),
        "CompositorNodeGroup:Split Toning" => {
            let v = at(0);
            assert!(v.x > v.z && v.y < source.y && v.w == 1.);
        }
        "CompositorNodeGroup:Transform and Project" => {
            same(Vec4::new(0.5, 0.5, 0., 1.));
            assert_eq!(at(1).x, 0.);
        }
        "CompositorNodeMaskToSDF" => assert!(at(0).x < 0. && at(0).x >= -10.),
        "CompositorNodeBokehImage" => {
            same(Vec4::ONE);
            assert_eq!(values[&0].pixel(Vec2::ZERO), Vec4::ZERO);
        }
        "CompositorNodeImage" | "CompositorNodeMovieClip" => {
            same(Vec4::new(0.21586, 0.051269, 0.014444, 1.));
            assert_eq!(at(1), gray(1.));
        }
        "CompositorNodeImageCoordinates" => {
            assert!(at(1).abs_diff_eq(Vec4::new(3.5 / 8., 1. - 3.5 / 6., 0., 1.), 1e-6));
            assert_eq!(at(2), Vec4::new(3., 2., 0., 1.));
        }
        "CompositorNodeImageInfo" => {
            same(Vec4::new(8., 6., 0., 1.));
            assert_eq!(at(4), Vec4::ONE);
        }
        "GeometryNodeImportText" => assert_eq!(values[&0].text(), "uv3D"),
        "CompositorNodeMask" => same(gray(0.083603)),
        "CompositorNodeSequencerStripInfo" => {
            same(gray(g.timeline.start as f32));
            assert_eq!(at(1), gray(g.timeline.end as f32));
            assert_eq!(at(4), Vec4::ONE);
        }
        "CompositorNodeStringToImage" => assert!(
            matches!(&values[&0],Signal::Image(img) if img.pixels().any(|c|c[0]>0.) && img.pixels().any(|c|c[0]==0.))
        ),
        "CompositorNodeChannelMatte" => same(source.truncate().extend(0.75)),
        "CompositorNodeChromaMatte" | "CompositorNodeKeying" => {
            assert!((at(0).w - at(1).x).abs() < 1e-6 && (0.0..=1.0).contains(&at(1).x))
        }
        "CompositorNodeColorSpill" => same(gray(0.25)),
        "CompositorNodeKeyingScreen" => same(Vec3::Y.extend(1.)),
        "CompositorNodeLumaMatte" => same(source.truncate().extend(0.4288)),
        "CompositorNodeCryptomatteV2" | "CompositorNodeCryptomatte" => {
            same(source.truncate().extend(0.));
            assert_eq!(at(1), gray(0.));
        }
        "FunctionNodeHashValue" => assert!(at(0).x.fract() == 0. && at(0).x == at(0).z),
        "FunctionNodeCombineMatrix"
        | "FunctionNodeCombineTransform"
        | "FunctionNodeInvertMatrix"
        | "FunctionNodeMatrixSVD"
        | "FunctionNodeMatrixMultiply"
        | "FunctionNodeTransposeMatrix"
        | "GeometryNodeBoneInfo" => {
            assert!(matches!(values[&0],Matrix(m) if m==Mat4::IDENTITY), "{id}")
        }
        "FunctionNodeSeparateMatrix" => {
            for i in 0..16 {
                assert_eq!(at(i), gray(f32::from(i % 5 == 0)));
            }
        }
        "FunctionNodeSeparateTransform" => {
            same(gray(0.));
            assert!(matches!(values[&1],Rotation(q) if q==Quat::IDENTITY));
            assert_eq!(at(2), Vec4::ONE);
        }
        "FunctionNodeRotationToAxisAngle" => {
            assert_eq!(at(1).x, 0.);
            assert!((at(0).truncate().length() - 1.).abs() < 1e-5);
        }
        "GeometryNodeCameraInfo" => {
            assert!(matches!(values[&0],Matrix(m) if m.determinant()!=0.));
            assert!(at(4).x > 0. && at(4).x < at(5).x);
        }
        "GeometryNodeObjectInfo" => {
            assert!(matches!(values[&0],Matrix(m) if m.w_axis==at(1)));
            assert!(at(3).abs_diff_eq(Vec4::ONE, 1e-6));
        }
        "CompositorNodeSceneTime" => {
            same(gray(g.timeline.frame as f32 / g.timeline.fps as f32));
            assert_eq!(at(1).x, g.timeline.frame as f32);
        }
        "FunctionNodeInputSpecialCharacters" => {
            assert_eq!(values[&0].text(), "\n");
            assert_eq!(values[&1].text(), "\t");
        }
        "FunctionNodeValueToString" => assert_eq!(values[&0].text(), "0"),
        "ShaderNodeTexBrick" => {
            assert!((0.0..=1.).contains(&at(1).x));
            assert_eq!(at(0).w, 1.);
        }
        "ShaderNodeTexChecker" => {
            assert!(matches!(at(1).x, 0. | 1.));
            same(gray(if at(1).x == 0. { 0.8 } else { 0.2 }));
        }
        "ShaderNodeTexGabor" => assert!((0.0..=1.).contains(&at(1).x) && at(2).x >= 0.),
        "ShaderNodeTexGradient" => {
            same(gray(3.5 / 8.));
            assert_eq!(at(0), at(1));
        }
        "ShaderNodeTexMagic" => assert!((luma(at(0)) - at(1).x).abs() < 1e-6),
        "ShaderNodeTexNoise" | "ShaderNodeTexWhiteNoise" => {
            assert!((0.0..=1.).contains(&at(0).x));
            assert_eq!(at(0).x, at(1).x);
            assert_ne!(at(0), values[&0].pixel(Vec2::ZERO));
        }
        "ShaderNodeTexVoronoi" => {
            let pos = at(2).truncate().truncate();
            assert!((at(0).x - 5. * pos.distance(Vec2::new(uv.x, 1. - uv.y))).abs() < 1e-5);
            assert!(at(4).x > 0.);
        }
        "ShaderNodeTexWave" => {
            assert!((0.0..=1.).contains(&at(1).x));
            assert_eq!(at(0), at(1))
        }
        "CompositorNodeMapUV" => same(source * 0.25),
        "GeometryNodeIndexSwitch"
        | "GeometryNodeMenuSwitch"
        | "CompositorNodeSplit"
        | "GeometryNodeSwitch"
        | "CompositorNodeSwitch" => same(gray(0.8)),
        "CompositorNodeLevels" => {
            same(gray(1. / 3.));
            assert!(at(1).x.abs() < 1e-5);
            assert_eq!(at(2), at(3));
        }
        "FunctionNodeRandomValue" => assert!((0.0..1.).contains(&at(0).x)),
        "ShaderNodeCombineXYZ" | "FunctionNodeGetVectorComponent" => same(gray(0.)),
        _ => panic!("Missing reference check for {id}"),
    }
}
// Change one selectable mode at a time. Images contain gradients here so that
// the second pass also exercises nonuniform inputs and spatial sampling.
pub(super) fn check_modes(
    g: &Graph,
    n: &Node,
    c: &Compositor,
    spec: &Spec,
    source: NodeId,
) -> usize {
    let mut cases = 0;
    let stop = false.into();
    let input = super::example();
    for (fields, setting) in [(&spec.settings, true), (&spec.inputs, false)] {
        for field in fields {
            let other_bool = field.value.as_bool().map(|b| Value::from(!b));
            for value in field
                .options
                .iter()
                .map(|s| Value::from(s.as_str()))
                .chain(other_bool)
            {
                if value == field.value
                    || matches!(field.key.as_str(), "from_color_space" | "to_color_space")
                        && !supports_color_space(value.as_str().unwrap())
                {
                    continue;
                }
                let mut changed = c.clone();
                let p = changed.catalog.as_mut().unwrap();
                let map = if setting {
                    &mut p.settings
                } else {
                    &mut p.inputs
                };
                map.insert(field.key.clone(), value.clone());
                assert!(changed.valid(), "{} {} {:?}", spec.id, field.key, value);
                let mut frame = Frame::new(g, &[source, n.id], [8, 6], &stop);
                frame.insert(source, input.clone());
                frame.index_pass = Some(input.clone());
                frame
                    .requested
                    .insert(n.id, (0..spec.outputs.len().max(1)).collect());
                frame
                    .evaluate(g, n, &changed)
                    .unwrap_or_else(|e| panic!("{} {} {value}: {e}", spec.id, field.key));
                cases += 1;
                for signal in frame.values[&n.id].values() {
                    match signal {
                        Signal::Image(img) => assert!(
                            img.as_raw().iter().all(|v| v.is_finite()),
                            "{} {} {value}",
                            spec.id,
                            field.key
                        ),
                        Matrix(m) => assert!(m.is_finite()),
                        Rotation(q) => assert!(q.is_finite()),
                        _ => assert!(
                            signal.pixel(Vec2::ZERO).is_finite(),
                            "{} {} {value}",
                            spec.id,
                            field.key
                        ),
                    }
                }
            }
        }
    }
    cases
}
