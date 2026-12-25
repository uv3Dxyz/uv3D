//! A project embeds the editable graph and workspace. Runtime caches, in-flight
//! tools, the undo stack and the destination path belong to the current session.
mod assets;
mod recent;
mod recovery;
mod versions;

use crate::keymap::Action as Shortcut;
use crate::{
    Graph, Layouts, Studio, Viewport, Workspace, files,
    nodes::SnapGrid,
    ui::{MINT, PINK},
    viewport::SavedTools,
};
use eframe::egui::*;
use recent::Recent;
pub(crate) fn settings_dir() -> Option<PathBuf> {
    Recent::settings_dir()
}
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const FORMAT: &str = "uv3d.project";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Project<T> {
    format: String,
    version: u32,
    studio: T,
}

#[derive(Default)]
pub struct ProjectSession {
    assets: assets::Browser,
    versions: versions::History,
    pub path: Option<PathBuf>,
    saved: Graph,
    camera: Viewport,
    layout: (Workspace, Option<f32>, Option<f32>),
    layouts: Layouts,
    grid: SnapGrid,
    node_views: Vec<(u32, (Vec2, f32))>,
    tools: SavedTools,
    recent: Recent,
    recovery: recovery::Recovery,
    recovered: bool,
    pub pending: Option<ProjectAction>,
    prompt_error: Option<String>,
    pub closing: bool,
    title: String,
    message: Option<(String, Color32, f64)>,
}

fn is_uv(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("uv"))
}

impl ProjectSession {
    pub fn desktop() -> Self {
        Self {
            recent: Recent::desktop(),
            ..Self::default()
        }
    }

    pub fn recent_menu(&mut self, ui: &mut Ui) -> Option<ProjectAction> {
        self.recent.menu(ui)
    }

    pub fn feedback(&self, ui: &Ui) -> Option<(&str, Color32)> {
        let (text, color, until) = self.message.as_ref()?;
        (ui.input(|i| i.time) < *until).then_some((text, *color))
    }

    fn name(&self) -> &str {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled.uv")
    }

    fn dialog(&self, title: &str) -> FileDialog {
        let mut dialog = FileDialog::new().set_title(title);
        if let Some(dir) = self.path.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(dir);
        }
        dialog
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ProjectAction {
    New,
    Quit,
    Open,
    OpenPath(PathBuf),
    Recover(PathBuf),
    Revision(PathBuf, usize),
    Incremental,
    Save,
    SaveAs,
}

impl ProjectAction {
    pub fn startup(argument: std::ffi::OsString) -> Option<Self> {
        let path = PathBuf::from(argument);
        let ext = path.extension()?;
        (ext.eq_ignore_ascii_case("uv") || ext.eq_ignore_ascii_case("uv3d"))
            .then_some(Self::OpenPath(path))
    }

    pub fn shortcut(ui: &Ui) -> Option<Self> {
        if !ui.is_enabled() || Popup::is_any_open(ui.ctx()) {
            return None;
        }
        if ui.input(|i| i.pointer.any_down()) {
            return None;
        }
        let typing = ui.ctx().text_edit_focused();
        [
            (Shortcut::NewProject, Self::New),
            (Shortcut::OpenProject, Self::Open),
            (Shortcut::Save, Self::Save),
            (Shortcut::SaveAs, Self::SaveAs),
        ]
        .into_iter()
        .find_map(|(shortcut, action)| {
            // Saving commits an in-progress rename. Keep normal typing and
            // clipboard shortcuts in the text field after a custom rebind.
            if typing && !shortcut.default_pressed(ui.ctx()) {
                return None;
            }
            shortcut.take(ui.ctx()).then_some(action)
        })
    }
}

impl Studio {
    // An automatic fit depends on the window size and is not a user edit.
    fn node_views(&self) -> impl Iterator<Item = (u32, (Vec2, f32))> {
        std::iter::once((0, &self.editor))
            .chain(self.extra_editors.iter().map(|(&slot, e)| (slot, e)))
            .filter_map(|(slot, e)| e.navigation().map(|view| (slot, view)))
    }

    fn validate_project(&self) -> Result<(), &'static str> {
        self.graph.validate()?;
        self.camera.validate()?;
        self.editor.validate()?;
        self.layouts.validate(&self.extra_editors)?;
        self.objects.validate(&self.graph)?;
        if self.selected.iter().any(|&id| self.graph.get(id).is_none()) {
            return Err("Selection refers to a missing node.");
        }
        let mut selected = ahash::HashSet::default();
        if self.selected.iter().any(|&id| !selected.insert(id)) {
            return Err("The same node is selected more than once.");
        }
        if self.sidebar_width.is_some_and(|v| !v.is_finite())
            || self.editor_fraction.is_some_and(|v| !v.is_finite())
        {
            return Err("Invalid panel dimensions.");
        }
        Ok(())
    }

    pub(crate) fn write_project_copy(&self, path: &Path) -> Result<(), String> {
        self.validate_project()?;
        let file = Project {
            format: FORMAT.into(),
            version: VERSION,
            studio: self,
        };
        // Avoid adding multiple indented lines per painted element.
        files::write_file(path, |w| serde_json::to_writer(w, &file))
    }

    pub fn save_project(&mut self, path: &Path) -> Result<(), String> {
        if self.project.path.as_deref() == Some(path) && self.project.versions.enabled() {
            self.save_revision(path, false)?;
        } else {
            self.write_project_copy(path)?;
            self.project.versions = Default::default();
        }
        self.saved_at(path);
        Ok(())
    }

    fn saved_at(&mut self, path: &Path) {
        self.project.path = Some(path.to_owned());
        self.project.recovered = false;
        self.mark_saved();
        self.project.recent.remember(path);
    }

    pub(crate) fn read_project(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        if bytes.starts_with(versions::MAGIC) {
            return versions::decode(&bytes, None);
        }
        let file: Project<Studio> =
            serde_json::from_slice(&bytes).map_err(|e| format!("Invalid uv3D project. {e}"))?;
        if file.format != FORMAT || file.version != VERSION {
            return Err("Unsupported project format or version.".into());
        }
        let mut loaded = file.studio;
        loaded.validate_project()?;
        loaded.graph.normalize_after_load();
        loaded.objects.retain(&loaded.graph);
        Ok(loaded)
    }

    pub fn load_project(&mut self, path: &Path) -> Result<(), String> {
        let loaded = Self::read_project(path)?;
        self.replace_project(loaded, Some(path));
        Ok(())
    }

    fn replace_project(&mut self, mut loaded: Studio, path: Option<&Path>) {
        loaded.performance.inherit(&self.performance);
        loaded.project.recent = std::mem::take(&mut self.project.recent);
        if let Some(path) = path {
            loaded.project.path = Some(path.to_owned());
            loaded.project.recent.remember(path);
        }
        loaded.mark_saved();
        loaded.history.add_undo(&loaded.graph);
        loaded.gpu = std::mem::take(&mut self.gpu);
        *self = loaded;
    }

    fn save_dialog(&mut self, save_as: bool) -> Result<bool, String> {
        let path = self.project.path.as_deref();
        let path = if !save_as && let Some(path) = path.filter(|p| is_uv(p)) {
            path.to_owned()
        } else {
            // An older .uv3d file stays in place until the user chooses the new destination.
            let name = Path::new(self.project.name()).with_extension("uv");
            let Some(chosen) = self
                .project
                .dialog("Save Project As")
                .add_filter("uv3D project", &["uv"])
                .set_file_name(name.to_string_lossy())
                .save_file()
            else {
                return Ok(false);
            };
            let target = if is_uv(&chosen) {
                chosen.clone()
            } else {
                chosen.with_extension("uv")
            };
            // The native picker only checks the literal name the user entered.
            if target != chosen
                && target.exists()
                && MessageDialog::new()
                    .set_title("Replace project?")
                    .set_description(format!("{} already exists. Replace it?", target.display()))
                    .set_buttons(MessageButtons::YesNo)
                    .set_level(MessageLevel::Warning)
                    .show()
                    != MessageDialogResult::Yes
            {
                return Ok(false);
            }
            target
        };
        self.save_project(&path)?;
        Ok(true)
    }

    fn mark_saved(&mut self) {
        self.project.saved.clone_from(&self.graph);
        self.project.camera.clone_from(&self.camera);
        self.project.layout = (self.workspace, self.sidebar_width, self.editor_fraction);
        self.project.layouts.clone_from(&self.layouts);
        self.project.grid = self.editor.grid;
        self.project.node_views = self.node_views().collect();
        self.project.tools = SavedTools::capture(&self.objects);
    }

    pub fn dirty(&self) -> bool {
        self.project.recovered
            || self.project.saved != self.graph
            || self.project.camera != self.camera
            || self.project.layout != (self.workspace, self.sidebar_width, self.editor_fraction)
            || self.project.layouts != self.layouts
            || self.project.grid != self.editor.grid
            || !self
                .node_views()
                .eq(self.project.node_views.iter().copied())
            || !self.project.tools.matches(&self.objects)
    }

    pub fn project_action(&mut self, action: ProjectAction, ctx: &Context) {
        if self.project.pending.is_some() {
            return;
        }
        if !matches!(
            action,
            ProjectAction::Save | ProjectAction::SaveAs | ProjectAction::Incremental
        ) && self.dirty()
        {
            Popup::close_all(ctx);
            self.project.pending = Some(action);
            self.project.message = None;
            ctx.request_repaint();
            return;
        }
        self.perform(action, ctx);
    }

    fn perform(&mut self, action: ProjectAction, ctx: &Context) {
        let result = match action {
            ProjectAction::New => {
                self.replace_project(
                    Studio {
                        graph: Graph::empty(),
                        ..Studio::default()
                    },
                    None,
                );
                ctx.request_repaint();
                return;
            }
            ProjectAction::Quit => {
                self.project.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            ProjectAction::Open => {
                let Some(path) = self
                    .project
                    .dialog("Open Project")
                    .add_filter("uv3D projects", &["uv", "uv3d"])
                    .pick_file()
                else {
                    return;
                };
                self.load_project(&path).map(|_| "Opened")
            }
            ProjectAction::OpenPath(path) => self.load_project(&path).map(|_| "Opened"),
            ProjectAction::Recover(path) => self.recover_copy(&path).map(|_| "Recovered"),
            ProjectAction::Revision(path, number) => {
                self.restore_revision(&path, number).map(|_| "Restored")
            }
            ProjectAction::Incremental => match self.start_history() {
                Ok(false) => return,
                Ok(true) => Ok("Saved"),
                Err(e) => Err(e),
            },
            ProjectAction::Save | ProjectAction::SaveAs => {
                match self.save_dialog(action == ProjectAction::SaveAs) {
                    Ok(false) => return,
                    Ok(true) => Ok("Saved"),
                    Err(error) => Err(error),
                }
            }
        };
        let (text, color, duration) = match result {
            Ok(_) if self.project.versions.interrupted() => (
                "Recovered the last complete revision. Use Save As to save to a new file.".into(),
                PINK,
                12.,
            ),
            Ok(verb) => (format!("{verb} {}", self.project.name()), MINT, 3.),
            Err(error) => (format!("Project error  ·  {error}"), PINK, 10.),
        };
        self.project.message = Some((text, color, ctx.input(|i| i.time) + duration));
        ctx.request_repaint_after(Duration::from_secs_f64(duration));
        ctx.request_repaint();
    }

    pub fn save_prompt(&mut self, ctx: &Context) {
        let Some(action) = &self.project.pending else {
            return;
        };
        let reason = match action {
            ProjectAction::New => "creating a new project",
            ProjectAction::Quit => "quitting uv3D",
            _ => "opening another project",
        };
        enum Decision {
            Save,
            Discard,
            Cancel,
        }
        let mut decision = None;
        let modal = Modal::new(Id::unique("save changes"))
            .frame(
                Frame::popup(&ctx.global_style())
                    .inner_margin(20.)
                    .corner_radius(10.),
            )
            .show(ctx, |ui| {
                ui.set_width(360.);
                ui.heading("Save changes?");
                ui.add_space(4.);
                ui.label(format!(
                    "Save changes to {} before {reason}?",
                    self.project.name()
                ));
                if let Some(error) = &self.project.prompt_error {
                    ui.colored_label(PINK, error);
                }
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized([108., 30.], Button::new("Don't Save"))
                        .clicked()
                    {
                        decision = Some(Decision::Discard);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized([84., 30.], Button::new("Save").fill(crate::ui::ACTIVE))
                            .clicked()
                        {
                            decision = Some(Decision::Save);
                        }
                        if ui.add_sized([84., 30.], Button::new("Cancel")).clicked() {
                            decision = Some(Decision::Cancel);
                        }
                    });
                });
            });
        if modal.should_close() {
            decision = Some(Decision::Cancel);
        }
        let Some(decision) = decision else { return };
        self.project.prompt_error = None;
        if matches!(decision, Decision::Save) {
            match self.save_dialog(false) {
                Ok(true) => (),
                Ok(false) => return,
                Err(error) => {
                    self.project.prompt_error = Some(format!("Could not save. {error}"));
                    return;
                }
            }
        }
        let action = self.project.pending.take().unwrap();
        if !matches!(decision, Decision::Cancel) {
            self.perform(action, ctx);
        }
        ctx.request_repaint();
    }

    pub fn update_project_title(&mut self, ctx: &Context) {
        let mark = if self.dirty() { "*" } else { "" };
        let title = format!("{mark}{} – uv3D", self.project.name());
        if self.project.title != title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.project.title = title;
        }
    }
}
