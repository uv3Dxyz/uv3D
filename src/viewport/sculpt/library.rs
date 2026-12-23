use super::*;
use serde::{Deserialize, Serialize};
use std::path::Path;
mod gallery;

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StrokeMethod {
    #[default]
    Freehand,
    Line,
    DragDot,
    Anchored,
}
impl StrokeMethod {
    pub const ALL: [Self; 4] = [Self::Freehand, Self::Line, Self::DragDot, Self::Anchored];
    pub fn name(self) -> &'static str {
        match self {
            Self::Freehand => "Freehand",
            Self::Line => "Line",
            Self::DragDot => "Drag Dot",
            Self::Anchored => "Anchored",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tip {
    pub mask_mode: masking::MaskMode,
    pub mask_mix: masking::MaskMix,
    pub feather: f32,
    pub method: StrokeMethod,
    pub spacing: f32,
    pub stabilize: f32,
    pub angle: f32,
    pub scale: f32,
    pub height: f32,
    pub hardness: f32,
    pub normal_fade: f32,
    pub protect_rim: bool,
    pub stiffness: f32,
    pub front_only: bool,
    pub invert: bool,
    pub tile: bool,
    pub rake: bool,
    pub pressure_radius: bool,
    pub pressure_strength: bool,
    pub color: [u8; 3],
    pub group: u16,
    pub axis: usize,
}

impl Default for Tip {
    fn default() -> Self {
        Self {
            method: StrokeMethod::Freehand,
            mask_mode: Default::default(),
            mask_mix: Default::default(),
            feather: 0.,
            spacing: 0.,
            stabilize: 0.,
            angle: 0.,
            scale: 1.,
            height: 0.25,
            hardness: 0.,
            normal_fade: 0.,
            protect_rim: false,
            stiffness: 0.6,
            front_only: false,
            invert: false,
            tile: false,
            rake: false,
            pressure_radius: false,
            pressure_strength: false,
            color: [219, 88, 60],
            group: 1,
            axis: 0,
        }
    }
}

impl Brush {
    pub fn valid(&self) -> bool {
        let t = self.tip;
        self.weight.is_finite()
            && (0.0..=1.).contains(&self.strength)
            && (2.0..=300.).contains(&self.radius)
            && (0.0..=1e9).contains(&self.project_distance)
            && self.falloff.valid()
            && (0.0..=200.).contains(&t.spacing)
            && (0.0..=150.).contains(&t.stabilize)
            && (0.0..=250.).contains(&t.feather)
            && (-180.0..=180.).contains(&t.angle)
            && (0.05..=10.).contains(&t.scale)
            && (0.0..=2.).contains(&t.height)
            && (0.0..=0.99).contains(&t.hardness)
            && (0.0..=1.).contains(&t.normal_fade)
            && (0.0..=1.).contains(&t.stiffness)
            && t.axis < 3
            && t.group > 0
    }

    pub(super) fn pressure(mut self, pressure: f32) -> Self {
        if self.tip.pressure_strength
            || matches!(
                self.kind,
                BrushKind::PaintSoftPressure | BrushKind::PaintSoft
            )
        {
            self.strength *= pressure;
        }
        if self.tip.pressure_radius
            || matches!(
                self.kind,
                BrushKind::PaintHardPressure | BrushKind::PaintSoftPressure
            )
        {
            self.radius = (self.radius * pressure).max(2.);
        }
        self
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Alpha {
    name: String,
    side: u32,
    pixels: Arc<[u8]>,
}
impl PartialEq for Alpha {
    fn eq(&self, rhs: &Self) -> bool {
        self.name == rhs.name
            && self.side == rhs.side
            && (Arc::ptr_eq(&self.pixels, &rhs.pixels) || self.pixels == rhs.pixels)
    }
}
impl Alpha {
    fn preview(&self, ui: &mut Ui) {
        let key = ui.scope_id().with("tip preview");
        let last = ui.data(|d| d.get_temp::<(std::sync::Weak<[u8]>, TextureHandle)>(key));
        let texture = if let Some((weak, image)) = last
            && std::sync::Weak::ptr_eq(&weak, &Arc::downgrade(&self.pixels))
        {
            image
        } else {
            let image = ColorImage::from_gray([self.side as usize; 2], &self.pixels);
            let texture = ui
                .ctx()
                .load_texture("Brush tip", image, TextureOptions::LINEAR);
            ui.data_mut(|d| d.insert_temp(key, (Arc::downgrade(&self.pixels), texture.clone())));
            texture
        };
        ui.image((texture.id(), vec2(48., 48.)))
            .on_hover_text(&self.name);
    }

    fn read(path: &Path) -> Result<Self, String> {
        let mut reader = image::ImageReader::open(path).map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let img = reader.decode().map_err(|e| e.to_string())?;
        let side = img.width().max(img.height()).clamp(2, 1024);
        let pixels = img
            .resize_exact(side, side, image::imageops::FilterType::Triangle)
            .to_luma_alpha8()
            .pixels()
            .map(|p| ((p[0] as u16 * p[1] as u16 + 127) / 255) as u8)
            .collect();
        Ok(Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            side,
            pixels,
        })
    }
    fn valid(&self) -> bool {
        (2..=1024).contains(&self.side) && self.pixels.len() == (self.side * self.side) as usize
    }
    pub(super) fn sampler(&self, tip: Tip, direction: Vec2) -> impl Fn(Vec2) -> f32 + '_ {
        let angle = tip.angle.to_radians() + if tip.rake { direction.angle() } else { 0. };
        let (s, c) = angle.sin_cos();
        move |pos: Vec2| {
            let uv = vec2(c * pos.x + s * pos.y, -s * pos.x + c * pos.y) * (0.5 / tip.scale)
                + Vec2::splat(0.5);
            let coord = |v: f32| if tip.tile { v.rem_euclid(1.) } else { v };
            let (x, y) = (coord(uv.x), coord(uv.y));
            if !(0.0..=1.).contains(&x) || !(0.0..=1.).contains(&y) {
                return 0.;
            }
            let edge = (self.side - 1) as usize;
            let (x, y) = (x * edge as f32, y * edge as f32);
            let (i, j) = ((x as usize).min(edge - 1), (y as usize).min(edge - 1));
            let row = |r: usize| {
                let at = r * self.side as usize + i;
                lerp(
                    self.pixels[at] as f32..=self.pixels[at + 1] as f32,
                    x - i as f32,
                )
            };
            lerp(row(j)..=row(j + 1), y - j as f32) / 255.
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Preset {
    name: String,
    brush: Brush,
    alpha: Option<Alpha>,
}
impl Preset {
    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.len() <= 256
            && self.brush.valid()
            && self.alpha.as_ref().is_none_or(Alpha::valid)
    }
    fn load(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        if file.metadata().map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024 {
            return Err("Brush file is larger than 8 MB.".into());
        }
        let asset: Self =
            serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
        if !asset.valid() {
            return Err("Invalid brush settings or texture.".into());
        }
        Ok(asset)
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        crate::files::write_file(path, |out| serde_json::to_writer(out, self))
    }
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    favorites: BTreeSet<String>,
    #[serde(default)]
    pub filter: masking::Filter,
    presets: Vec<Preset>,
    pub(super) textures: BTreeMap<NodeId, Alpha>,
}

impl Library {
    pub fn retain(&mut self, brushes: &BTreeMap<NodeId, Brush>) {
        self.textures.retain(|id, _| brushes.contains_key(id));
    }
    pub fn valid(&self) -> bool {
        self.filter.valid()
            && self.presets.iter().all(Preset::valid)
            && self.textures.values().all(Alpha::valid)
    }
    fn apply(&mut self, id: NodeId, brush: &mut Brush, preset: &Preset) {
        *brush = preset.brush;
        if let Some(alpha) = &preset.alpha {
            self.textures.insert(id, alpha.clone());
        } else {
            self.textures.remove(&id);
        }
    }
    fn add(&mut self, mut preset: Preset) -> String {
        let base = preset.name.clone();
        let mut suffix = 2;
        while self.presets.iter().any(|p| p.name == preset.name) {
            preset.name = format!("{} {suffix}", base.chars().take(55).collect::<String>());
            suffix += 1;
        }
        let name = preset.name.clone();
        self.presets.push(preset);
        name
    }
    pub fn ui(&mut self, ui: &mut Ui, id: NodeId, brush: &mut Brush) {
        let key = Id::unique(("sculpt preset", id));
        let (mut selected, mut name, mut error) = ui.data_mut(|d| {
            d.get_temp::<(String, String, String)>(key)
                .unwrap_or_default()
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Load PNG tip").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Brush alpha", &["png"])
                    .pick_file()
            {
                match Alpha::read(&path) {
                    Ok(alpha) => {
                        self.textures.insert(id, alpha);
                        error.clear();
                    }
                    Err(e) => error = e,
                }
            }
            if let Some(alpha) = self.textures.get(&id) {
                alpha.preview(ui);
                if ui.button("Remove tip").clicked() {
                    self.textures.remove(&id);
                }
            }
            if ui.button("Reset brush").clicked() {
                *brush = Brush {
                    kind: brush.kind,
                    ..Default::default()
                };
                self.textures.remove(&id);
                name.clear();
                selected.clear();
            }
        });
        if !self.presets.is_empty() {
            ui.label("Project brushes");
            ScrollArea::vertical()
                .id_salt("presets")
                .max_height(120.)
                .show(ui, |ui| {
                    for i in 0..self.presets.len() {
                        let preset = &self.presets[i];
                        if ui
                            .selectable_label(preset.name == selected, &preset.name)
                            .on_hover_text(preset.brush.kind.name())
                            .clicked()
                        {
                            let chosen = preset.clone();
                            self.apply(id, brush, &chosen);
                            name = chosen.name;
                            selected.clone_from(&name);
                        }
                    }
                });
        }
        ui.add(
            TextEdit::singleline(&mut name)
                .char_limit(60)
                .hint_text("Brush name")
                .desired_width(f32::INFINITY),
        );
        let current = Preset {
            name: if name.trim().is_empty() {
                brush.kind.name().to_owned()
            } else {
                name.trim().to_owned()
            },
            brush: *brush,
            alpha: self.textures.get(&id).cloned(),
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("Save as new").clicked() {
                name = self.add(current.clone());
                selected.clone_from(&name);
            }
            if let Some(i) = self.presets.iter().position(|p| p.name == selected) {
                let unique = current.name == selected
                    || !self.presets.iter().any(|p| p.name == current.name);
                if ui
                    .add_enabled(unique, Button::new("Update"))
                    .on_hover_text("Save changes and rename the selected brush")
                    .clicked()
                {
                    if self.favorites.remove(&format!("asset:{selected}")) {
                        self.favorites.insert(format!("asset:{}", current.name));
                    }
                    self.presets[i] = current.clone();
                    selected.clone_from(&current.name);
                    name.clone_from(&selected);
                }
                if ui.button("Delete").clicked() {
                    self.favorites.remove(&format!("asset:{selected}"));
                    self.presets.remove(i);
                    name.clear();
                    selected.clear();
                }
            }
            if ui.button("Import").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("uv3D Brush", &["uvbrush"])
                    .pick_file()
            {
                match Preset::load(&path) {
                    Ok(asset) => {
                        self.apply(id, brush, &asset);
                        name = self.add(asset);
                        selected.clone_from(&name);
                        error.clear();
                    }
                    Err(e) => error = e,
                }
            }
            if ui.button("Export").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("uv3D Brush", &["uvbrush"])
                    .set_file_name("Brush.uvbrush")
                    .save_file()
            {
                error = current.save(&path).err().unwrap_or_default();
            }
        });
        if !error.is_empty() {
            ui.colored_label(PINK, &error);
        }
        ui.data_mut(|d| d.insert_temp(key, (selected, name, error)));
    }
}

#[test]
fn custom_asset_embeds_alpha_validates_dimensions_and_respects_pressure() {
    let dir = tempfile::tempdir().unwrap();
    let tip_path = dir.path().join("alpha.png");
    image::GrayAlphaImage::from_raw(2, 2, vec![255, 255, 255, 0, 0, 255, 255, 255])
        .unwrap()
        .save(&tip_path)
        .unwrap();
    let alpha = Alpha::read(&tip_path).unwrap();
    let tip = Tip {
        pressure_strength: true,
        pressure_radius: true,
        ..Default::default()
    };
    assert_eq!(alpha.sampler(tip, Vec2::X)(vec2(-1., -1.)), 1.);
    assert_eq!(alpha.sampler(tip, Vec2::X)(vec2(1., -1.)), 0.);
    assert_eq!(alpha.sampler(tip, Vec2::X)(Vec2::ZERO), 0.5);
    assert_eq!(
        alpha.sampler(Tip { angle: 90., ..tip }, Vec2::X)(vec2(1., -1.)),
        1.
    );
    let brush = Brush {
        tip,
        ..Default::default()
    };
    assert_eq!(brush.pressure(0.5).radius, brush.radius * 0.5);
    assert_eq!(brush.pressure(0.25).strength, 0.25);
    let mut preset = Preset {
        name: "Chisel".to_string(),
        brush,
        alpha: Some(alpha),
    };
    let path = dir.path().join("chisel.uvbrush");
    preset.save(&path).unwrap();
    assert!(preset == Preset::load(&path).unwrap());
    preset.alpha.as_mut().unwrap().side = 100;
    preset.save(&path).unwrap();
    assert!(Preset::load(&path).is_err());
}
