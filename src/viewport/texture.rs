//! A viewport links to a local PNG or UDIM set. The link and interpretation are
//! persisted. Decoded pixels, pending reads and isolation are session state.
use super::*;
use renderer::{
    texture::{Image, Map, TextureMap, tile_number},
    workbench::{Colors, Lighting},
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

#[derive(Clone)]
struct Load {
    path: PathBuf,
    result: Arc<OnceLock<Result<Arc<Image>, String>>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preview {
    path: Option<PathBuf>,
    tile: u32,
    tiled: bool,
    map: Map,
    #[serde(skip)]
    image: Option<Arc<Image>>,
    #[serde(skip)]
    pending: Option<Load>,
    #[serde(skip)]
    error: Option<String>,
    #[serde(skip)]
    pub solo: Option<NodeId>,
    #[serde(skip)]
    pub frame: bool,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            path: None,
            tile: 1001,
            tiled: false,
            map: Map::Color,
            image: None,
            pending: None,
            error: None,
            solo: None,
            frame: false,
        }
    }
}

impl PartialEq for Preview {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.tile == other.tile
            && self.tiled == other.tiled
            && self.map == other.map
    }
}

impl Preview {
    pub fn valid(&self) -> bool {
        (1001..=9999).contains(&self.tile)
    }

    fn load(&mut self, path: PathBuf, tiled: bool, ctx: &Context) {
        let load = Load {
            path,
            result: Arc::new(OnceLock::new()),
        };
        let request = load.clone();
        let wake = ctx.clone();
        self.error = None;
        match std::thread::Builder::new()
            .name("Workbench image".into())
            .spawn(move || {
                let result = if tiled {
                    Image::udim(&request.path)
                } else {
                    Image::load(&request.path)
                };
                let _ = request.result.set(result);
                wake.request_repaint();
            }) {
            Ok(_) => self.pending = Some(load),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Some(load) = &self.pending {
            if let Some(result) = load.result.get() {
                match result {
                    Ok(image) => {
                        self.tiled = !image.tiles.is_empty();
                        self.image = Some(image.clone());
                        self.path = Some(load.path.clone());
                    }
                    Err(e) => self.error = Some(format!("Could not load PNG · {e}")),
                }
                self.pending = None;
            }
        } else if self.image.is_none()
            && self.error.is_none()
            && let Some(path) = self.path.clone()
        {
            self.load(path, self.tiled, ctx);
        }
    }

    pub fn current(&self) -> Option<TextureMap> {
        Some(TextureMap {
            image: self.image.clone()?,
            map: self.map,
            tile: self.tile,
        })
    }

    pub fn controls(&mut self, ui: &mut Ui) {
        if let Some(path) = &self.path {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            ui.add(Label::new(name.as_ref()).truncate())
                .on_hover_text(path.display().to_string());
        }
        let busy = self.pending.is_some();
        ui.horizontal_wrapped(|ui| {
            for (label, tiled, hint) in [
                ("Open PNG…", false, "Place one PNG on a chosen tile"),
                (
                    "Open UDIM…",
                    true,
                    "Choose any numbered PNG to load matching tiles in its folder",
                ),
            ] {
                if ui
                    .add_enabled(!busy, Button::new(label))
                    .on_hover_text(hint)
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("PNG", &["png"])
                        .pick_file()
                {
                    self.load(path, tiled, ui.ctx());
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy && self.path.is_some(), Button::new("Reload"))
                .clicked()
                && let Some(path) = self.path.clone()
            {
                self.load(path, self.tiled, ui.ctx());
            }
            if ui.button("Clear").clicked() {
                *self = Self::default();
            }
        });
        if busy {
            ui.weak("Loading texture…");
        }
        if let Some(e) = &self.error {
            ui.colored_label(PINK, e);
            if self.image.is_some() {
                ui.weak("Still showing the previous image.");
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.tiled {
                if let Some(image) = &self.image {
                    let units = if image.tiles.len() == 1 {
                        "UDIM tile"
                    } else {
                        "UDIM tiles"
                    };
                    ui.label(format!("{} {units}", image.tiles.len()))
                        .on_hover_text(
                            image
                                .tiles
                                .iter()
                                .map(u32::to_string)
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                }
            } else {
                ui.add(
                    DragValue::new(&mut self.tile)
                        .range(1001..=9999)
                        .prefix("Tile  "),
                );
            }
            if let Some(image) = &self.image {
                let (w, h) = image.dimensions();
                let tag = if image.resized { " · resized" } else { "" };
                ui.weak(format!("{w} × {h}{tag}"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (map, name) in [
                (Map::Color, "Color"),
                (Map::Normal, "Normal"),
                (Map::Occlusion, "AO"),
                (Map::Displacement, "Height"),
            ] {
                ui.selectable_value(&mut self.map, map, name);
            }
        });
        ui.weak(match self.map {
            Map::Normal => "Studio applies tangent normals. Flat shows the RGB map.",
            Map::Displacement => "Height is shown as grayscale. Geometry stays unchanged.",
            Map::Occlusion => "Studio multiplies the material by AO. Flat shows the map.",
            Map::Color => "Use Flat to inspect the image without lighting.",
        });
        if self.solo.is_some() && ui.button("Show full scene").clicked() {
            self.solo = None;
        }
    }

    pub fn status(&self) -> Option<&str> {
        if self.pending.is_some() {
            Some("Loading texture…")
        } else if self.error.is_some() {
            Some("PNG unavailable · Open Workbench to reload")
        } else if self.image.is_none() {
            Some("Choose a PNG in Workbench → Texture")
        } else {
            None
        }
    }
}

impl Viewport {
    pub(crate) fn linked_texture(&self) -> Option<&PathBuf> {
        self.texture.path.as_ref()
    }
    pub(crate) fn relink_texture(&mut self, links: &std::collections::BTreeMap<PathBuf, PathBuf>) {
        if let Some(new) = self.texture.path.as_ref().and_then(|path| links.get(path)) {
            self.texture.path = Some(new.clone());
            self.texture.pending = None;
            self.texture.image = None;
            self.texture.error = None;
            self.cycles = Default::default();
        }
    }

    pub(crate) fn preview_bake(&mut self, path: PathBuf, target: NodeId, tile: u32, map: Map) {
        self.texture = Preview {
            tiled: tile_number(&path) == Some(tile),
            path: Some(path),
            tile,
            map,
            solo: Some(target),
            frame: true,
            ..Default::default()
        };
        self.workbench.colors = Colors::Texture;
        self.workbench.engine = renderer::workbench::Engine::Workbench;
        self.workbench.lighting = match map {
            Map::Normal => Lighting::Studio,
            _ => Lighting::Flat,
        };
    }

    pub(super) fn texture_enabled(&self) -> bool {
        self.workbench.colors == Colors::Texture
            && (self.workbench.engine == renderer::workbench::Engine::Eevee
                || self.workbench.lighting != Lighting::Wireframe)
    }
}

#[test]
fn linked_png_survives_reopen_and_failed_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("baked height.png");
    image::ImageBuffer::from_pixel(17, 7, image::Luma([32768u16]))
        .save(&path)
        .unwrap();
    let ctx = Context::default();
    let mut view = Viewport::default();
    view.preview_bake(path.clone(), 42, 1012, Map::Displacement);
    let saved = serde_json::to_value(&view).unwrap();
    let mut reopened: Viewport = serde_json::from_value(saved.clone()).unwrap();
    assert!(reopened.texture.solo.is_none() && !reopened.texture.frame);
    let preview = &mut reopened.texture;
    let finish = |p: &mut Preview| {
        let _ = p.pending.as_ref().unwrap().result.wait();
        p.poll(&ctx);
    };
    preview.poll(&ctx);
    finish(preview);
    let map = preview.current().unwrap();
    assert_eq!(map.map, Map::Displacement);
    assert_eq!(map.tile, 1012);
    assert_eq!(map.image.dimensions(), (17, 7));
    std::fs::write(&path, b"invalid image").unwrap();
    preview.load(path, false, &ctx);
    finish(preview);
    assert!(preview.error.is_some());
    assert!(Arc::ptr_eq(&map.image, &preview.current().unwrap().image));
    assert_eq!(serde_json::to_value(&reopened).unwrap(), saved);
    reopened.texture.tile = 1000;
    assert!(reopened.validate().is_err());
}

#[test]
fn tiled_bake_reopens_and_rescans_sparse_sets() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, w| {
        let path = dir.path().join(name);
        image::RgbaImage::new(w, 8).save(&path).unwrap();
        path
    };
    let seed = make("skin_1002.color.png", 16);
    make("skin_1001.color.png", 8);
    make("skin_1011.normal.png", 8);
    make("skin_01001.color.png", 8);
    make("skin_1000.color.png", 8);
    make("skin_9999.color.PNG", 8);
    let mut view = Viewport::default();
    view.preview_bake(seed.clone(), 42, 1002, Map::Color);
    let saved = serde_json::to_value(&view).unwrap();
    assert_eq!(saved["texture"]["tiled"], true);
    let mut view: Viewport = serde_json::from_value(saved).unwrap();
    let ctx = Context::default();
    view.texture.poll(&ctx);
    let _ = view.texture.pending.as_ref().unwrap().result.wait();
    view.texture.poll(&ctx);
    let map = view.texture.current().unwrap();
    assert_eq!(map.image.tiles, [1001, 1002, 9999]);
    assert_eq!(map.image.dimensions(), (16, 8));
    assert!(map.image.resized);
    std::fs::remove_file(&seed).unwrap();
    make("skin_1023.color.png", 8);
    let new = Image::udim(&seed).unwrap();
    assert_eq!(new.tiles, [1001, 1023, 9999]);
    assert!(!new.resized);
    assert!(Image::udim(&dir.path().join("single.png")).is_err());
}
