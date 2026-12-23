use super::*;
use crate::{
    graph::PaintField,
    renderer::MatCap,
    viewport::{
        BrushKind,
        masking::{Filter, MaskMix, MaskMode, Operation},
    },
};

fn mask(h: &Harness) -> Vec<f32> {
    h.studio
        .objects
        .sculpt_preview()
        .vertices
        .iter()
        .map(|v| -1. - v.weight)
        .collect()
}

#[test]
fn region_masks_are_reversible_and_only_change_weights() {
    for mode in [
        MaskMode::Box,
        MaskMode::Lasso,
        MaskMode::Linear,
        MaskMode::Radial,
    ] {
        let (mut h, input, id) = setup();
        let base = positions(&h.studio.graph, input);
        let b = h.studio.objects.brushes.get_mut(&id).unwrap();
        b.kind = BrushKind::Mask;
        b.tip.mask_mode = mode;
        b.tip.mask_mix = MaskMix::Replace;
        b.tip.feather = 19.;
        let c = h.rect("orbit").center();
        let a = c - vec2(56., 46.);
        let z = c + vec2(56., 46.);
        let paint = |h: &mut Harness| {
            h.pointer_button(PointerButton::Primary, a, true);
            if mode == MaskMode::Lasso {
                for p in [pos2(a.x, z.y), z, pos2(z.x, a.y)] {
                    h.frame(vec![Event::PointerMoved(p)]);
                }
            }
            h.pointer_button(
                PointerButton::Primary,
                if mode == MaskMode::Lasso { a } else { z },
                false,
            );
            h.frame(vec![]);
        };
        h.pointer_button(PointerButton::Primary, a, true);
        h.frame(vec![Event::PointerMoved(z)]);
        h.key(Key::Escape, Modifiers::NONE);
        h.pointer_button(PointerButton::Primary, z, false);
        assert!(mask(&h).iter().all(|w| *w == 0.));
        paint(&mut h);
        let weights = mask(&h);
        assert!(weights.contains(&0.), "{mode:?}");
        assert!(weights.iter().any(|w| *w > 0. && *w < 1.), "{mode:?}");
        assert_eq!(base, positions(&h.studio.graph, id));
        h.frame(vec![Event::ModifiersChanged(Modifiers::CTRL)]);
        paint(&mut h);
        h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        assert!(weights.iter().sum::<f32>() > mask(&h).iter().sum::<f32>());
        h.key(Key::Z, Modifiers::COMMAND);
        h.frame(vec![]);
        assert_eq!(mask(&h), weights);
    }
}

#[test]
fn mask_filters_follow_the_edge_graph_and_distinguish_convexity() {
    use Operation::*;
    let (h, input, _) = setup();
    let scene = h.studio.graph.evaluate_node(input);
    let mesh = MeshCache::default().update(&scene, None);
    let r = viewport::ranges(&scene).next().unwrap();
    let n = mesh.vertices.len();
    let mut dot = PaintField::default();
    dot.set(0, 1.);
    let filter = |op, field: &PaintField<f32>| Filter::default().evaluate(op, &mesh, r, field);
    let grown = filter(Grow, &dot);
    assert!(grown.dense(n).iter().sum::<f32>() > 1.);
    assert_eq!(filter(Shrink, &grown).dense(n), dot.dense(n));
    let soft = filter(Soften, &dot);
    assert!((0.01..0.5).contains(&soft.get(0)));
    assert!(filter(Sharpen, &soft).get(0) < soft.get(0));
    assert!(filter(Boundary, &dot).empty());
    assert!(filter(Cavity, &dot).empty());
    assert_eq!(filter(Curvature, &dot), filter(Ridges, &dot));
    assert!(!filter(Ridges, &dot).empty());
}

#[test]
fn matcap_picker_and_overlay_menu_have_independent_hit_areas() {
    let (mut h, input, id) = setup();
    assert!(h.studio.graph.connect(input, id, 1));
    h.size = vec2(1440., 920.);
    h.frame(vec![]);
    h.frame(vec![]);
    let area = h.rect("orbit");
    let sphere = area.right_top() - vec2(110., 20.);
    let enabled = h.studio.objects.overlays.enabled;
    h.click(sphere);
    assert!(Popup::is_any_open(&h.ctx));
    h.click(h.label("Show reference"));
    assert!(h.studio.objects.sculpt_display.show);
    h.click(h.label("Surface deviation"));
    assert!(h.studio.objects.sculpt_display.deviation);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.objects.overlays.enabled, enabled);
    h.click(area.left_top() + vec2(420. + 316., -20.));
    assert_ne!(h.studio.objects.overlays.enabled, enabled);
    assert!(!Popup::is_any_open(&h.ctx));
}

#[test]
fn gallery_favorites_and_shading_persist_in_the_project() {
    let (mut h, _, id) = setup();
    h.frame(vec![Event::PointerMoved(h.rect("orbit").center())]);
    h.key(Key::B, Modifiers::NONE);
    h.frame(vec![]);
    let at = h.label("Crease");
    h.drag(PointerButton::Secondary, at, at);
    h.click(h.label("Favorites"));
    h.click(h.label("Crease"));
    assert_eq!(h.studio.objects.brushes[&id].kind, BrushKind::Crease);
    let library = h.studio.objects.library.clone();
    assert!(library != Default::default());
    let display = &mut h.studio.objects.sculpt_display;
    display.matcap = MatCap::Copper;
    display.flip = true;
    display.opacity = 0.27;
    display.xray = true;
    let settings = *display;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("favorites.uv");
    h.studio.save_project(&path).unwrap();
    h.studio.objects.library = Default::default();
    h.studio.objects.sculpt_display = Default::default();
    h.studio.load_project(&path).unwrap();
    assert!(h.studio.objects.library == library);
    assert!(h.studio.objects.sculpt_display == settings);
}

#[test]
fn signed_deviation_updates_during_strokes_and_restores_on_cancel() {
    let (mut h, input, id) = setup();
    let g = &mut h.studio.graph;
    assert!(g.connect(input, id, 1));
    let d = &mut h.studio.objects.sculpt_display;
    d.show = true;
    d.matcap = MatCap::Clay;
    d.deviation = true;
    h.frame(vec![]);
    let read = |h: &Harness| {
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .map(|v| f32::from_bits(v.selected))
            .collect::<Vec<_>>()
    };
    let original = read(&h);
    assert!(original.iter().all(|&d| d.abs() < 1e-5));
    let center = h.rect("orbit").center();
    h.pointer_button(PointerButton::Primary, center, true);
    let preview = read(&h);
    assert!(preview.iter().any(|&d| d > 0.001));
    h.key(Key::Escape, Modifiers::NONE);
    h.pointer_button(PointerButton::Primary, center, false);
    assert_eq!(original, read(&h));
    h.click(center);
    assert_eq!(preview, read(&h));
    let after = positions(&h.studio.graph, id);
    h.studio.objects.sculpt_display = Default::default();
    h.frame(vec![]);
    assert_eq!(after, positions(&h.studio.graph, id));
    h.studio.objects.sculpt_display.deviation = true;
    h.frame(vec![]);
    assert_eq!(preview, read(&h));
}

#[test]
fn async_heat_map_matches_full_recalculation_after_drag_and_cancel() {
    let (mut h, input, id) = setup();
    let Kind::Subdivision(sub) = &mut h.studio.graph.get_mut(input).unwrap().kind else {
        panic!()
    };
    sub.levels = 5;
    assert!(h.studio.graph.connect(input, id, 1));
    let b = h.studio.objects.brushes.get_mut(&id).unwrap();
    b.radius = 160.;
    b.strength = 0.25;
    b.tip.method = viewport::StrokeMethod::DragDot;
    h.studio.objects.sculpt_display.deviation = true;
    h.frame(vec![]);
    let read = |h: &Harness| {
        h.studio
            .objects
            .sculpt_preview()
            .vertices
            .iter()
            .map(|v| v.selected)
            .collect::<Vec<_>>()
    };
    let before = read(&h);
    let center = h.rect("orbit").center();
    for cancel in [true, false] {
        h.pointer_button(PointerButton::Primary, center, true);
        for i in 1..=4 {
            h.frame(vec![Event::PointerMoved(center + vec2(i as f32 * 11., 0.))]);
        }
        if cancel {
            h.key(Key::Escape, Modifiers::NONE);
        }
        h.pointer_button(PointerButton::Primary, center + vec2(44., 0.), false);
        h.frame(vec![]);
        if cancel {
            assert_eq!(before, read(&h));
        }
    }
    let result = read(&h);
    assert!(result.iter().filter(|&&d| f32::from_bits(d) > 1e-4).count() > 512);
    h.studio.objects.sculpt_display.deviation = false;
    h.frame(vec![]);
    h.studio.objects.sculpt_display.deviation = true;
    h.frame(vec![]);
    assert_eq!(result, read(&h));
}

#[test]
fn hardness_and_grazing_fade_control_the_actual_footprint() {
    let change = |kind, hardness, normal_fade| {
        let (mut h, input, id) = setup();
        let b = h.studio.objects.brushes.get_mut(&id).unwrap();
        b.kind = kind;
        b.radius = 110.;
        b.tip.hardness = hardness;
        b.tip.normal_fade = normal_fade;
        let center = h.rect("orbit").center();
        h.drag(PointerButton::Primary, center, center + vec2(7., 3.));
        if kind == BrushKind::Mask {
            return mask(&h).iter().sum::<f32>();
        }
        positions(&h.studio.graph, input)
            .into_iter()
            .zip(positions(&h.studio.graph, id))
            .map(|(a, b)| a.distance(b))
            .sum()
    };
    for kind in [BrushKind::Draw, BrushKind::Grab, BrushKind::Mask] {
        let normal = change(kind, 0., 0.);
        assert!(normal > 0.);
        assert!(change(kind, 0.6, 0.) > normal);
        assert!(change(kind, 0., 1.) < normal);
    }
}
