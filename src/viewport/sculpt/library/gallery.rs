use super::*;
use BrushKind::*;

// Shape previews are shaded height fields. Generate a thumbnail only when
// its tile first becomes visible. They never touch the user's sculpt mesh.
fn thumbnail(brush: Brush, alpha: Option<&Alpha>) -> ColorImage {
    let kind = brush.kind;
    let sampler = alpha.map(|a| a.sampler(brush.tip, Vec2::X));
    let field = |x: f32, y: f32| {
        let mut u = x;
        let mut v = y + 0.20 * (x * 3.0).sin() + 0.09 * x;
        if matches!(kind, Twist | TwistBoundary) {
            let angle = 2.7 * (-1.7 * (x * x + y * y)).exp();
            let (s, c) = angle.sin_cos();
            u = c * x - s * y;
            v = s * x + c * y;
        }
        let tip = vec2(u - u.clamp(-0.88, 0.88), v);
        let width = match kind {
            DrawSharp | CreaseSharp => 0.17,
            Crease | Pinch | RelaxPinch => 0.27,
            ClayStrips | ClayThumb | InflateCloth => 0.56,
            Blob | Clay | Inflate => 0.65,
            SnakeHook | PullTip | ElasticSnake => 0.44 - 0.21 * u,
            PaintHardPressure | PaintSoftPressure => 0.37 + 0.18 * u,
            Boundary | BendBoundary | TwistBoundary => 0.54,
            _ => 0.46,
        };
        let r = if matches!(kind, ClayStrips | PaintSquare | BlendSquare) {
            tip.x.abs().max(tip.y.abs())
        } else {
            tip.length()
        };
        let t = (1. - r / width.max(0.08)).clamp(0., 1.);
        let bell = if t > 0. {
            brush.sculpt_weight(t) / brush.strength.max(1e-8)
        } else {
            0.
        };
        let grain = (u * 12. + v * 3.).sin() * (v * 16.).cos();
        let texture = sampler
            .as_ref()
            .map_or(1., |sample| sample(vec2(u * 0.68, v * 1.35)));
        let height = match kind {
            Draw | Add => 0.28 * bell,
            Subtract => -0.26 * bell,
            DrawSharp => 0.28 * t.powi(2),
            Crease => -0.22 * t + 0.05 * (v * 14.).sin().abs() * bell,
            CreaseSharp => -0.34 * t.powi(2),
            Pinch => 0.25 * t,
            Inflate => 0.43 * bell.sqrt(),
            Blob => 0.58 * (-2.6 * (u * u + v * v)).exp(),
            Clay => 0.33 * bell + 0.014 * grain * bell,
            ClayStrips => 0.25 * (t * 4.).min(1.) + 0.015 * grain * bell,
            ClayThumb => 0.29 * bell * (1. + v),
            Layer => 0.21 * (t * 5.).min(1.),
            ScrapeMultiplane => 0.32 * v.abs().min(0.44) + 0.04 * u,
            Trim => 0.41 * bell.min(0.44),
            Scrape => (0.32 * bell + 0.058 * grain).min(0.20 - 0.09 * u),
            Plateau => 0.36 * bell.min(0.79) + 0.01 * grain * (1. - bell),
            Flatten => 0.21 * bell.min(0.55) + 0.034 * grain * (1. - bell),
            Fill => -0.22 * bell.min(0.5),
            Smooth => 0.044 * grain * (1. - bell) + 0.085 * bell,
            RelaxSurface => 0.16 * (u * 3. + v).cos() + 0.03 * grain * (1. - bell),
            RelaxProject => 0.14 * (u * 3. + y * 4.).sin() + 0.03 * grain * (1. - bell),
            Clone | MirrorClone | CloneProject => {
                let center = if kind == MirrorClone {
                    y + 0.4 * x.abs() - 0.2
                } else {
                    y - 0.24 * x
                };
                let bump = ((x.abs() - 0.66).powi(2) + center * center)
                    .mul_add(-8., 0.)
                    .exp();
                0.46 * bump
                    + if kind == CloneProject {
                        0.14 * (x * 4. + y * 2.).sin()
                    } else {
                        0.012 * grain
                    }
            }
            Project => 0.15 * (x * 4. + y * 2.).sin() + 0.07 * bell,
            SceneProject => 0.16 * (x * 3.).sin() * (y * 4.).cos() + 0.08 * bell,
            MoveProject => 0.15 * (x * 4. - 3. * bell).sin(),
            Erase => 0.07 * grain * (1. - bell),
            EraseDisplacement => 0.12 * (x * 9.).sin() * (1. - bell),
            SmearDisplacement => 0.11 * ((x - 0.49 * bell) * 9.).sin(),
            Nudge => 0.14 * ((x - 0.28 * bell) * 5.).sin(),
            RelaxPinch => 0.11 * (v * (9. + bell * 8.)).sin(),
            RelaxSlide => 0.12 * (v * 8. + u * 2.).sin() * bell,
            Density => 0.13 * (v * 11.).sin() * bell,
            MoveSurface => 0.24 * (u * 2.7 - v * 2. + 1.2 * bell).sin(),
            PushCloth => -0.29 * bell + 0.05 * (u * 10.).sin() * (1. - bell),
            ExpandCloth => 0.15 * (tip.length() * 17.).cos() * bell,
            InflateCloth => 0.39 * bell + 0.036 * (x * 8.).cos() * (y * 6.).sin(),
            PinchCloth => 0.085 * (y.atan2(x) * 8.).cos() + 0.27 * (-2.6 * (x * x + y * y)).exp(),
            FoldsCloth => 0.14 * (v * 15.).sin() * (1. - 0.16 * x * x),
            DragCloth => 0.13 * (u * 6. + v * 8. + 2. * bell).cos(),
            GrabCloth => 0.19 * bell + 0.075 * (u * 8. + v * 4.).sin(),
            GrabPlanarCloth => 0.16 * bell + 0.06 * (v * 8.).cos(),
            GrabRandomCloth => 0.24 * bell + 0.046 * grain,
            StretchCloth => 0.08 * (v * 13. / (1. + 0.33 * x)).sin(),
            BendCloth => 0.3 * v + 0.17 * (u * 3. + v * 4.).sin(),
            BendBoundary => 0.39 * (v - 0.15).max(0.) + 0.1 * bell,
            TwistBoundary => 0.16 * (v * 6.).cos(),
            Grab | Grab2D | GrabSilhouette | ElasticGrab | ElasticSnake | SnakeHook | PullTip
            | Thumb | Twist | Pose | Boundary => {
                let slope = match kind {
                    Grab2D => 0.,
                    GrabSilhouette => -0.34,
                    ElasticGrab => 0.11,
                    ElasticSnake => 0.14,
                    PullTip => -0.16,
                    Thumb => -0.09,
                    Pose => 0.42,
                    _ => 0.24,
                };
                (0.25 + slope * u) * bell
            }
            _ => 0.025 * (x * 4.).sin() + 0.027 * bell,
        };
        let strength = brush.strength * (if brush.tip.invert { -1. } else { 1. });
        (height * texture * strength, texture * bell, t)
    };
    const W: usize = 144;
    const H: usize = 80;
    let mut samples = Vec::with_capacity((W + 1) * (H + 1));
    for j in 0..=H {
        for i in 0..=W {
            samples.push(field(
                (i as f32 - W as f32 * 0.5) / 40.,
                (j as f32 - H as f32 * 0.5) / 40.,
            ));
        }
    }
    let mut pixels = Vec::with_capacity(W * H * 3);
    for j in 0..H {
        for i in 0..W {
            let k = j * (W + 1) + i;
            let (z, w, t) = samples[k];
            let normal = Vec3::new(
                (z - samples[k + 1].0) * 40.,
                (z - samples[k + W + 1].0) * 40.,
                1.,
            )
            .normalize();
            let light = normal.dot(Vec3::new(-0.46, -0.72, 0.52)).max(0.);
            let gloss = normal.dot(Vec3::new(-0.25, -0.42, 0.87)).max(0.).powi(19);
            let mut base = match kind {
                Mask => Vec3::new(0.81, 0.77, 0.96) * (1. - w * 0.87),
                FaceSet => Vec3::new(0.43, 0.49, 0.67)
                    .lerp(Vec3::new(0.32, 0.92, 0.65), f32::from(t > 0.15)),
                k if k.clones()
                    || k.projects()
                    || matches!(k, SceneProject | MirrorClone | MoveSurface | RelaxSurface) =>
                {
                    Vec3::new(0.43, 0.85, 0.81)
                }
                k if k.cloth() => Vec3::new(0.78, 0.66, 0.94),
                k if k.pulls() => Vec3::new(0.49, 0.73, 0.96),
                _ => Vec3::new(0.95, 0.76, 0.61),
            };
            if kind.color() {
                let tint = Vec3::from(brush.tip.color.map(|x| x as f32 / 255.));
                let ink = match kind {
                    PaintHard | PaintSquare | PaintHardPressure | BlendHard => (t * 16.).min(1.),
                    Airbrush => t * t,
                    Blur => t.sqrt() * 0.72,
                    Sharpen => (12. * (t - 0.3)).clamp(0., 1.),
                    PaintBlend => w * 0.68,
                    Smear => w * (0.6 + (i as f32 * 0.21).cos() * 0.32),
                    _ => w,
                };
                base = Vec3::new(0.46, 0.54, 0.76).lerp(tint, ink);
                if matches!(
                    kind,
                    Blur | Sharpen | BlendHard | BlendSoft | BlendSquare | PaintBlend | Smear
                ) {
                    base = base.lerp(Vec3::new(0.27, 0.90, 0.87), ink * i as f32 / W as f32);
                }
            }
            let vignette =
                1. - 0.15 * ((i as f32 / 72. - 1.).powi(2) + (j as f32 / 40. - 1.).powi(2));
            let color = base * (0.30 + 0.62 * light) * vignette + Vec3::splat(0.26 * gloss);
            pixels.extend((color * 255.).to_array().map(|x| x as u8));
        }
    }
    ColorImage::from_rgb([W, H], &pixels)
}

fn texture(ui: &Ui, key: &str, b: Brush, alpha: Option<&Alpha>) -> TextureHandle {
    let id = Id::unique(("sculpt thumbnail", key));
    if let Some((old, tip, image)) =
        ui.data(|d| d.get_temp::<(Brush, Option<Alpha>, TextureHandle)>(id))
        && old == b
        && tip.as_ref() == alpha
    {
        return image;
    }
    let image = ui
        .ctx()
        .load_texture(key, thumbnail(b, alpha), TextureOptions::LINEAR);
    ui.data_mut(|d| d.insert_temp(id, (b, alpha.cloned(), image.clone())));
    image
}

#[test]
fn each_brush_has_a_distinct_shaded_preview() {
    let mut seen = std::collections::HashSet::new();
    for kind in Brush::SCULPT_TOOLS.into_iter().chain(
        Brush::EXTRA
            .iter()
            .flat_map(|(_, tools)| tools.iter().copied()),
    ) {
        let image = thumbnail(
            Brush {
                kind,
                ..Default::default()
            },
            None,
        );
        assert_eq!([image.width(), image.height()], [144, 80]);
        assert!(
            image
                .pixels()
                .iter()
                .any(|&pixel| pixel != image.pixels()[0]),
            "{kind:?}"
        );
        assert!(seen.insert(image.pixels().to_vec()), "{kind:?}");
    }
    assert_eq!(seen.len(), 74);
}
fn star(p: &Painter, center: Pos2, favorite: bool) {
    p.circle_filled(center, 9., Color32::from_black_alpha(165));
    let points: Vec<_> = (0..10)
        .map(|i| {
            center
                + Vec2::angled((i as f32 * 0.2 - 0.5) * std::f32::consts::PI)
                    * if i % 2 == 0 { 6.5 } else { 3. }
        })
        .collect();
    if favorite {
        for i in 0..10 {
            p.add(Shape::convex_polygon(
                vec![center, points[i], points[(i + 1) % 10]],
                Color32::from_rgb(255, 199, 80),
                eframe::egui::Stroke::NONE,
            ));
        }
    } else {
        p.add(Shape::closed_line(points, (1., TEXT)));
    }
}
fn compact(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Library {
    pub(in crate::viewport::sculpt) fn gallery(
        &mut self,
        ui: &mut Ui,
        node: NodeId,
        brush: &mut Brush,
        opening: bool,
    ) {
        let size = ui.ctx().content_rect().size();
        let width = (size.x - 28.).clamp(190., 548.);
        ui.set_width(width);
        let id = ui.scope_id().with("brush gallery");
        let (mut text, mut tab) =
            ui.data(|d| d.get_temp::<(String, String)>(id).unwrap_or_default());
        if opening || tab.is_empty() {
            text.clear();
            tab = "All".into();
        }
        let search = ui.add(
            TextEdit::singleline(&mut text)
                .hint_text("Search brushes or presets…")
                .desired_width(width),
        );
        if opening {
            search.request_focus();
        }
        if search.changed() {
            tab = "All".into();
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(2., 2.);
            ui.spacing_mut().button_padding.x = 4.;
            for category in ["All", "Favorites", "Project", "Common"]
                .into_iter()
                .chain(Brush::EXTRA.iter().map(|(g, _)| *g))
            {
                if ui.selectable_label(tab == category, category).clicked() {
                    tab = category.to_owned();
                }
            }
        });
        let pattern = compact(&text);
        let mut entries = Vec::new();
        let mut add = |category: &str, name: &str, kind: BrushKind, preset: Option<usize>| {
            let key = format!(
                "{}:{name}",
                if preset.is_some() { "asset" } else { "builtin" }
            );
            if tab != "All"
                && tab != category
                && !(tab == "Favorites" && self.favorites.contains(&key))
            {
                return;
            }
            if !pattern.is_empty()
                && ![name, kind.aliases(), kind.name(), category]
                    .iter()
                    .any(|label| compact(label).contains(&pattern))
            {
                return;
            }
            entries.push((kind, preset, name.to_owned(), key));
        };
        for (i, p) in self.presets.iter().enumerate() {
            add("Project", &p.name, p.brush.kind, Some(i));
        }
        for &(group, kinds) in
            std::iter::once(&("Common", &Brush::SCULPT_TOOLS[..])).chain(Brush::EXTRA)
        {
            for &kind in kinds {
                add(group, kind.name(), kind, None);
            }
        }
        if !pattern.is_empty() {
            entries.sort_by_key(|(k, _, name, _)| {
                compact(name) != pattern && compact(k.aliases()) != pattern
            });
        }
        let mut pick = ui.input(|i| i.key_pressed(Key::Enter)).then_some(0);
        ui.separator();
        let count = entries.len();
        let columns = ((width - 12.) / 103.).floor().max(2.) as usize;
        let stride = (width - 12.) / columns as f32;
        ScrollArea::vertical()
            .id_salt((&tab, &pattern))
            .max_height((size.y - 200.).clamp(130., 416.))
            .show(ui, |ui| {
                if count == 0 {
                    ui.weak(match tab.as_str() {
                        "Favorites" => "Click the star on a brush to add it here.",
                        "Project" => "Save a preset under Custom brush to add it here.",
                        _ => "No matching brushes.",
                    });
                }
                for (row, items) in entries.chunks(columns).enumerate() {
                    let (area, _) =
                        ui.allocate_exact_size(vec2(stride * columns as f32, 79.), Sense::hover());
                    if !ui.is_rect_visible(area) {
                        continue;
                    }
                    for (col, (kind, preset, name, key)) in items.iter().enumerate() {
                        let tile = Rect::from_min_size(
                            area.min + vec2(col as f32 * stride, 0.),
                            vec2(stride - 4., 78.),
                        );
                        let response = ui
                            .interact(tile, id.with(key), Sense::click())
                            .on_hover_text(format!(
                                "{name}\n{}\nClick the star or right-click to favorite.",
                                kind.sculpt_hint()
                            ));
                        let (b, alpha) = if let Some(i) = *preset {
                            let p = &self.presets[i];
                            (p.brush, p.alpha.as_ref())
                        } else {
                            (
                                Brush {
                                    kind: *kind,
                                    ..Default::default()
                                },
                                None,
                            )
                        };
                        let active = if preset.is_some() {
                            b == *brush && alpha == self.textures.get(&node)
                        } else {
                            *kind == brush.kind
                        };
                        let image = texture(ui, key, b, alpha);
                        let painter = ui.painter();
                        let bg = if active {
                            Color32::from_rgb(86, 68, 146)
                        } else if response.hovered() {
                            HOVER
                        } else {
                            FIELD
                        };
                        painter.rect_filled(tile, 6., bg);
                        let preview = Rect::from_min_max(
                            tile.min + vec2(3., 3.),
                            tile.right_bottom() - vec2(3., 22.),
                        );
                        painter.image(
                            image.id(),
                            preview,
                            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                            Color32::WHITE,
                        );
                        if active {
                            painter.rect_stroke(tile, 6., (1.5, PURPLE), StrokeKind::Inside);
                        }
                        let center = preview.right_top() + vec2(-11., 11.);
                        let pinned = self.favorites.contains(key);
                        if pinned || response.hovered() {
                            star(painter, center, pinned);
                        }
                        let caption = if preset.is_none() && *kind == Density {
                            "Density"
                        } else {
                            name
                        };
                        node_label(
                            painter,
                            tile.left_bottom() + vec2(5., -12.),
                            caption,
                            13.,
                            tile.width() - 10.,
                        );
                        if response.secondary_clicked()
                            || (response.clicked()
                                && response
                                    .interact_pointer_pos()
                                    .is_some_and(|p| p.distance(center) < 11.))
                        {
                            if !self.favorites.remove(key) {
                                self.favorites.insert(key.clone());
                            }
                        } else if response.clicked() {
                            pick = Some(row * columns + col);
                        }
                    }
                }
            });
        if let Some((kind, preset, ..)) = pick.and_then(|i| entries.get(i)) {
            if let Some(i) = *preset {
                let chosen = self.presets[i].clone();
                self.apply(node, brush, &chosen);
                ui.data_mut(|d| {
                    d.insert_temp(
                        Id::unique(("sculpt preset", node)),
                        (chosen.name.clone(), chosen.name, String::new()),
                    )
                });
            } else {
                brush.kind = *kind;
            }
            ui.close();
        }
        ui.weak(format!(
            "{count} brushes   •   Right-click to favorite   •   Enter to select"
        ));
        ui.data_mut(|d| d.insert_temp(id, (text, tab)));
    }
}
