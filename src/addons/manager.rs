use super::runtime;
use crate::{
    files, project,
    ui::{MINT, MUTED, PINK},
};
use eframe::egui::*;
use std::{collections::BTreeSet, fs, path::PathBuf};

#[derive(Default, Clone)]
struct Manager {
    open: bool,
    known: BTreeSet<PathBuf>,
    startup: BTreeSet<PathBuf>,
    notice: Option<Result<String, String>>,
}

fn id() -> Id {
    Id::unique("native add-ons")
}

fn config() -> Option<PathBuf> {
    project::settings_dir().map(|p| p.join("addons-v1.json"))
}

pub(crate) fn startup(ctx: &Context) {
    let mut m = Manager::default();
    if let Some(path) = config()
        && let Ok(data) = fs::read(path)
    {
        match serde_json::from_slice::<BTreeSet<PathBuf>>(&data) {
            Ok(paths) => {
                for path in paths.into_iter().filter(|p| p.is_absolute()) {
                    let path = path.canonicalize().unwrap_or(path);
                    m.known.insert(path.clone());
                    m.startup.insert(path.clone());
                    if let Err(e) = runtime::load(&path) {
                        m.open = true;
                        m.notice = Some(Err(format!("{} · {e}", path.display())));
                    }
                }
            }
            Err(e) => {
                m.open = true;
                m.notice = Some(Err(format!("Cannot read add-on settings. {e}")));
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(id(), m));
}

pub(crate) fn open(ctx: &Context) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Manager>(id()).open = true);
}

impl Manager {
    fn remember(&mut self, path: &PathBuf, enabled: bool) {
        if enabled {
            self.startup.insert(path.clone());
        } else {
            self.startup.remove(path);
        }
        let result = project::settings_dir()
            .ok_or_else(|| "Missing application settings directory".to_string())
            .and_then(|dir| {
                fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                files::write_file(&dir.join("addons-v1.json"), |w| {
                    serde_json::to_writer(w, &self.startup)
                })
            });
        if let Err(message) = result {
            self.notice = Some(Err(format!("Startup setting was not saved. {message}")));
        }
    }

    fn load(&mut self, path: PathBuf) {
        self.notice = Some(runtime::load(&path).map(|lib| {
            self.known.insert(lib.path.clone());
            format!(
                "Enabled {} · {} nodes",
                lib.manifest.name,
                lib.manifest.nodes.len()
            )
        }));
    }

    fn show(&mut self, ui: &mut Ui) {
        ui.label(
            "Native add-ons run with your account's permissions. Only load libraries you trust.",
        );
        ui.horizontal(|ui| {
            if ui.button("Load library…").clicked() {
                let extension = std::env::consts::DLL_EXTENSION;
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Load a trusted uv3D add-on")
                    .add_filter("Native add-on", &[extension])
                    .pick_file()
                {
                    self.load(path);
                }
            }
            ui.weak("SDK v1");
        });
        if let Some(status) = &self.notice {
            match status {
                Ok(s) => ui.colored_label(MINT, s),
                Err(e) => ui.colored_label(PINK, e),
            };
        }
        let loaded = runtime::enabled();
        self.known.extend(loaded.iter().map(|lib| lib.path.clone()));
        if self.known.is_empty() {
            ui.separator();
            ui.weak("Load a library to register its nodes in the Node Editor's Add menu.");
        }
        for path in self.known.clone() {
            ui.separator();
            ui.push_id(&path, |ui| {
                let mut remember = self.startup.contains(&path);
                if let Some(lib) = loaded.iter().find(|lib| lib.path == path) {
                    let m = &lib.manifest;
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&m.name);
                        ui.weak(format!("v{}  ·  {}", m.version, m.id));
                        if ui.button("Disable").clicked() {
                            runtime::disable(&m.id);
                            if remember {
                                self.remember(&path, false);
                            }
                            self.notice = Some(Ok(format!(
                                "Disabled {}. Its nodes stay in the project.",
                                m.name
                            )));
                            ui.ctx().request_repaint();
                        }
                    });
                    for node in &m.nodes {
                        ui.label(format!("{}  ·  {:?}", node.label, node.kind))
                            .on_hover_text(&node.description);
                    }
                    if ui
                        .checkbox(&mut remember, "Load this library at startup")
                        .changed()
                    {
                        self.remember(&path, remember);
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(if remember {
                            "Unavailable at startup"
                        } else {
                            "Disabled"
                        });
                        if ui.button("Enable").clicked() {
                            self.load(path.clone());
                        }
                        if ui.button("Forget").clicked() {
                            if remember {
                                self.remember(&path, false);
                            }
                            self.known.remove(&path);
                        }
                    });
                }
                ui.colored_label(MUTED, path.to_string_lossy());
            });
        }
    }
}

pub(crate) fn window(ctx: &Context) {
    let mut manager = ctx
        .data_mut(|d| d.remove_temp::<Manager>(id()))
        .unwrap_or_default();
    if manager.open {
        let mut visible = true;
        Window::new("Add-ons")
            .open(&mut visible)
            .default_width(510.)
            .vscroll(true)
            .show(ctx, |ui| manager.show(ui));
        manager.open = visible;
    }
    ctx.data_mut(|d| d.insert_temp(id(), manager));
}
