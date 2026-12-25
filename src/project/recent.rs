use super::ProjectAction;
use crate::files;
use eframe::egui::*;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const LIMIT: usize = 10;

#[derive(Default)]
pub(super) struct Recent {
    pub(super) path: Option<PathBuf>,
    entries: Vec<PathBuf>,
}

impl Recent {
    pub(crate) fn settings_dir() -> Option<PathBuf> {
        let dir = if cfg!(windows) {
            env::var_os("APPDATA")
                .or_else(|| env::var_os("LOCALAPPDATA"))
                .map(PathBuf::from)
        } else {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        };
        dir.map(|d| d.join("uv3D"))
    }

    pub fn desktop() -> Self {
        Self::settings_dir()
            .map(|d| Self::read(d.join("recent.json")))
            .unwrap_or_default()
    }

    fn read(path: PathBuf) -> Self {
        let mut entries: Vec<PathBuf> = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        entries.truncate(LIMIT);
        Self {
            path: Some(path),
            entries,
        }
    }

    fn persist(&self) {
        let Some(path) = &self.path else { return };
        // Failure to store the menu must never invalidate a successful save.
        let result = fs::create_dir_all(path.parent().unwrap())
            .map_err(|e| e.to_string())
            .and_then(|_| files::write_file(path, |w| serde_json::to_writer(w, &self.entries)));
        if let Err(error) = result {
            eprintln!("Could not update recent projects. {error}");
        }
    }

    pub fn remember(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.entries.retain(|p| {
            p != &path && !(cfg!(windows) && p.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
        });
        self.entries.insert(0, path);
        self.entries.truncate(LIMIT);
        self.persist();
    }

    pub fn menu(&mut self, ui: &mut Ui) -> Option<ProjectAction> {
        let mut action = None;
        ui.menu_button("Open Recent", |ui| {
            if self.entries.is_empty() {
                ui.weak("No recent projects");
                return;
            }
            ui.set_max_width(360.);
            for path in &self.entries {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let duplicate = self
                    .entries
                    .iter()
                    .any(|other| other != path && other.file_name() == path.file_name());
                let label = if duplicate {
                    path.display().to_string()
                } else {
                    name.into_owned()
                };
                if ui
                    .add(Button::new(label).truncate())
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    action = Some(ProjectAction::OpenPath(path.clone()));
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .button("Clear Recent")
                .on_hover_text("Remove entries from this menu and keep the project files")
                .clicked()
            {
                self.entries.clear();
                self.persist();
                ui.close();
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn most_recent_first_limited_deduplicated_and_persistent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings/recent.json");
        let mut recent = Recent::read(file.clone());
        for i in 0..12 {
            recent.remember(&dir.path().join(format!("item {i}.uv")));
        }
        let older = dir.path().join("item 5.uv");
        recent.remember(&older);
        let reopened = Recent::read(file);
        assert_eq!(reopened.entries.len(), LIMIT);
        assert_eq!(reopened.entries[0], older);
        assert!(reopened.entries[1].ends_with("item 11.uv"));
        assert_eq!(reopened.entries.iter().filter(|p| **p == older).count(), 1);
    }
}
