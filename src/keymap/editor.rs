use super::*;
use crate::ui::{BAR, MINT, MUTED, PINK, PURPLE, TEXT};
use std::path::PathBuf;

#[derive(Clone, Default)]
struct Editor {
    draft: Keymap,
    group: Option<&'static str>,
    search: String,
    modified: bool,
    capture: Option<(Action, usize)>,
    message: Option<Result<String, String>>,
}

#[derive(Clone)]
struct Storage(Option<PathBuf>);

fn id() -> Id {
    Id::unique("keymap preferences")
}

pub(crate) fn startup(ctx: &Context) {
    let path = crate::project::settings_dir().map(|dir| dir.join("keymap-v1.json"));
    initialize(ctx, path);
}

fn initialize(ctx: &Context, path: Option<PathBuf>) {
    if let Some(p) = &path
        && p.exists()
    {
        match Keymap::read(p) {
            Ok(map) => map.install(ctx),
            Err(error) => {
                let editor = Editor {
                    message: Some(Err(format!(
                        "Using defaults. Could not load keymap. {error}"
                    ))),
                    ..Default::default()
                };
                ctx.data_mut(|d| d.insert_temp(id(), editor));
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(id(), Storage(path)));
}

pub(crate) fn open(ctx: &Context) {
    show_actions(ctx, None);
}

fn show_actions(ctx: &Context, action: Option<Action>) {
    let editor = Editor {
        draft: (*Keymap::current(ctx)).clone(),
        group: action.map(Action::group),
        search: action.map_or_else(String::new, |a| a.name().into()),
        ..Default::default()
    };
    ctx.data_mut(|d| d.insert_temp(id(), editor));
    ctx.request_repaint();
}

impl Action {
    pub(crate) fn menu(self, ui: &mut Ui, button: Button<'_>, enabled: bool) -> bool {
        let response = ui
            .add_enabled(enabled, button.shortcut_text(self.hint(ui.ctx())))
            .on_hover_text("Right-click to edit this shortcut");
        if response.secondary_clicked() {
            show_actions(ui.ctx(), Some(self));
            ui.close();
        }
        response.clicked()
    }
}

// Show before drawing the rest of the app. A modal captures pointer events,
// and consumed keyboard events must never reach viewport or editor commands.
pub(crate) fn show(ctx: &Context) -> bool {
    let Some(mut editor) = ctx.data_mut(|d| d.remove_temp::<Editor>(id())) else {
        return false;
    };
    let capturing = editor.capture.is_some();
    if capturing {
        if ctx.input(|i| !i.focused || i.key_pressed(Key::Escape)) {
            editor.capture = None;
        } else if let Some(chord) =
            ctx.input(|i| i.events.iter().find_map(|e| Chord::from_event(e, false)))
        {
            editor.record(chord);
        }
        ctx.input_mut(|i| i.events.retain(|e| !keyboard_event(e)));
    }
    let window = id().with("window");
    let modal = Modal::new(window)
        .area(Modal::default_area(window).fade_in(false))
        .frame(
            Frame::popup(&ctx.global_style())
                .fill(crate::ui::PANEL)
                .inner_margin(16),
        )
        .show(ctx, |ui| editor.contents(ui));
    let escape = !capturing && ctx.input(|i| i.key_pressed(Key::Escape));
    if !modal.inner && !escape {
        ctx.data_mut(|d| d.insert_temp(id(), editor));
    } else {
        ctx.request_repaint();
    }
    ctx.input_mut(|i| i.events.retain(|e| !keyboard_event(e)));
    true
}

pub(super) fn keyboard_event(e: &Event) -> bool {
    matches!(
        e,
        Event::Key { .. }
            | Event::Text(_)
            | Event::Copy
            | Event::Cut
            | Event::Paste(_)
            | Event::Ime(_)
    )
}

impl Editor {
    fn record(&mut self, chord: Chord) {
        let Some((action, index)) = self.capture.take() else {
            return;
        };
        let mut entries = self.draft.get(action).to_vec();
        let binding = Binding {
            chord,
            enabled: true,
        };
        if entries
            .iter()
            .enumerate()
            .any(|(i, b)| i != index && b.chord == chord)
        {
            self.message = Some(Err(format!("{} already has this shortcut.", action.name())));
            return;
        }
        if index == entries.len() {
            entries.push(binding);
        } else {
            entries[index] = binding;
        }
        self.draft.set(action, entries);
        self.message = None;
    }

    fn save(&self, ctx: &Context) -> Result<(), String> {
        self.draft.validate()?;
        // Only the desktop startup hook enables writing user settings.
        if let Some(Storage(path)) = ctx.data(|d| d.get_temp::<Storage>(id())) {
            let path = path.ok_or("Cannot find the preferences directory.")?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            self.draft.write(&path)?;
        }
        self.draft.clone().install(ctx);
        Ok(())
    }

    fn transfer(&mut self, import: bool) {
        let dialog = rfd::FileDialog::new().add_filter("uv3D keymap", &["json"]);
        if import {
            if let Some(path) = dialog.pick_file() {
                self.message = Some(Keymap::read(&path).map(|map| {
                    self.draft = map;
                    self.group = None;
                    self.modified = true;
                    self.search.clear();
                    "Imported keymap. Save to apply it.".into()
                }));
            }
        } else if let Some(path) = dialog.set_file_name("uv3d-keymap.json").save_file() {
            self.message = Some(self.draft.write(&path).map(|()| "Exported keymap.".into()));
        }
    }

    fn contents(&mut self, ui: &mut Ui) -> bool {
        let size = ui.ctx().content_rect().size();
        let width = (size.x - 68.).clamp(580., 830.);
        let height = (size.y - 245.).clamp(160., 472.);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 7.;
        let capturing = self.capture.is_some();
        let mut close = false;
        ui.add_enabled_ui(!capturing, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Keymap");
                ui.weak(format!("{} actions", Action::ALL.len()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Export…").clicked() {
                        self.transfer(false);
                    }
                    if ui.button("Import…").clicked() {
                        self.transfer(true);
                    }
                    if ui.button("Restore Defaults").clicked() {
                        self.draft = Keymap::default();
                        self.message = Some(Ok("Defaults restored. Save to apply them.".into()));
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.search)
                        .hint_text("Search by action or shortcut")
                        .desired_width(width - 248.),
                );
                ui.checkbox(&mut self.modified, "Modified only");
                if ui.button("Clear filters").clicked() {
                    self.modified = false;
                    self.group = None;
                    self.search.clear();
                }
            });
            let query = self.search.trim().to_lowercase().replace(' ', "");
            let visible: Vec<_> = Action::ALL
                .iter()
                .copied()
                .filter(|&action| {
                    (!self.modified || self.draft.0.contains_key(&action))
                        && (query.is_empty()
                            || format!(
                                "{} {} {}",
                                action.group(),
                                action.name(),
                                self.draft
                                    .get(action)
                                    .iter()
                                    .map(|b| b.chord.label())
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            )
                            .to_lowercase()
                            .replace(' ', "")
                            .contains(&query))
                })
                .collect();
            ui.horizontal_top(|ui| {
                ui.set_height(height);
                ui.allocate_ui_with_layout(
                    vec2(158., height),
                    Layout::top_down_justified(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 3.;
                        ScrollArea::vertical()
                            .id_salt("groups")
                            .max_height(height)
                            .show(ui, |ui| {
                                ui.selectable_value(&mut self.group, None, "All Actions");
                                ui.separator();
                                let mut groups =
                                    Action::ALL.iter().map(|a| a.group()).collect::<Vec<_>>();
                                groups.dedup();
                                for group in groups {
                                    ui.selectable_value(&mut self.group, Some(group), group);
                                }
                            });
                    },
                );
                let (line, _) = ui.allocate_exact_size(vec2(1., height), Sense::hover());
                ui.painter().rect_filled(line, 0, crate::ui::LINE);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ScrollArea::vertical()
                            .id_salt(("actions", self.group))
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut last = None;
                                for action in visible {
                                    let group = action.group();
                                    if self.group.is_some_and(|g| g != group) {
                                        continue;
                                    }
                                    if last != Some(group) {
                                        ui.label(RichText::new(group).strong().color(PURPLE));
                                        last = Some(group);
                                    }
                                    ui.push_id(action as usize, |ui| self.row(ui, action));
                                }
                                if last.is_none() {
                                    ui.weak("No matching shortcuts. Try clearing filters.");
                                }
                            });
                    },
                );
            });
        });
        ui.separator();
        if let Some((action, _)) = self.capture {
            ui.horizontal(|ui| {
                ui.colored_label(MINT, format!("Press a shortcut for {}…", action.name()));
                if ui.button("Cancel  (Esc)").clicked() {
                    self.capture = None;
                }
            });
            ui.weak("Hold Ctrl, Shift or Alt while pressing a key to include modifiers.");
        } else {
            let validation = self.draft.validate();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        validation.is_ok(),
                        Button::new(RichText::new("Save Keymap").color(BAR)).fill(PURPLE),
                    )
                    .clicked()
                {
                    match self.save(ui.ctx()) {
                        Ok(()) => close = true,
                        Err(e) => self.message = Some(Err(e)),
                    }
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                ui.weak(format!("{} modified", self.draft.0.len()));
            });
            if let Err(e) = validation {
                ui.colored_label(PINK, e);
            } else if let Some(result) = &self.message {
                match result {
                    Ok(s) => ui.colored_label(MINT, s),
                    Err(e) => ui.colored_label(PINK, e),
                };
            } else {
                ui.weak("Click a shortcut to change it. Use + for an alternate binding. Settings apply to all projects.");
            }
        }
        close
    }

    fn row(&mut self, ui: &mut Ui, action: Action) {
        let changed = self.draft.0.contains_key(&action);
        let mut entries = self.draft.get(action).to_vec();
        let mut remove = None;
        let mut reset = false;
        let count = entries.len();
        for index in 0..count.max(1) {
            let binding = entries.get_mut(index);
            let conflicts = binding
                .as_ref()
                .filter(|b| b.enabled)
                .map(|b| self.draft.conflicts(action, b.chord))
                .unwrap_or_default();
            ui.horizontal(|ui| {
                let name = if index == 0 {
                    action.name()
                } else {
                    "Alternate"
                };
                let color = if index != 0 {
                    MUTED
                } else if changed {
                    MINT
                } else {
                    TEXT
                };
                let width = (ui.available_width() - 332.).max(130.);
                ui.allocate_ui_with_layout(
                    vec2(width, 24.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_width(width);
                        ui.add(Label::new(RichText::new(name).color(color)).truncate())
                    },
                )
                .inner
                .on_hover_text(format!(
                    "{}  ·  Default  {}",
                    action.name(),
                    Keymap::default().label(action)
                ));
                if let Some(b) = binding {
                    ui.checkbox(&mut b.enabled, "")
                        .on_hover_text("Enable shortcut");
                    let text = if self.capture == Some((action, index)) {
                        "Press a key…".into()
                    } else {
                        b.chord.label()
                    };
                    let color = if !conflicts.is_empty() {
                        PINK
                    } else if b.enabled {
                        TEXT
                    } else {
                        MUTED
                    };
                    if ui
                        .add_sized([162., 24.], Button::new(RichText::new(text).color(color)))
                        .clicked()
                    {
                        self.capture = Some((action, index));
                    }
                    if ui
                        .small_button("−")
                        .on_hover_text("Remove shortcut")
                        .clicked()
                    {
                        remove = Some(index);
                    }
                } else if ui
                    .add_sized([184., 24.], Button::new("Assign shortcut"))
                    .clicked()
                {
                    self.capture = Some((action, 0));
                }
                if index == 0 {
                    if count > 0
                        && ui
                            .small_button("+")
                            .on_hover_text("Add alternate shortcut")
                            .clicked()
                    {
                        self.capture = Some((action, count));
                    }
                    if ui
                        .add_enabled(changed, Button::new("Reset").small())
                        .clicked()
                    {
                        reset = true;
                    }
                }
            });
            if !conflicts.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        PINK,
                        format!(
                            "Also assigned to {}",
                            conflicts
                                .iter()
                                .map(|a| a.name())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                    if ui
                        .button("Reassign here")
                        .on_hover_text("Disable this shortcut on the conflicting actions")
                        .clicked()
                    {
                        for other in conflicts {
                            let mut existing = self.draft.get(other).to_vec();
                            for b in &mut existing {
                                if b.chord == entries[index].chord {
                                    b.enabled = false;
                                }
                            }
                            self.draft.set(other, existing);
                        }
                    }
                });
            }
        }
        if let Some(i) = remove {
            entries.remove(i);
        }
        if reset {
            self.draft.0.remove(&action);
        } else if entries != self.draft.get(action) {
            self.draft.set(action, entries);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_saved_preferences_survive_restart_and_broken_files_do_not_replace_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("uv3D/keymap-v1.json");
        let ctx = Context::default();
        initialize(&ctx, Some(path.clone()));
        let mut editor = Editor::default();
        editor
            .draft
            .set(Action::Play, vec![Binding::new(Key::F4, SHIFT)]);
        editor.save(&ctx).unwrap();
        let reopened = Context::default();
        initialize(&reopened, Some(path.clone()));
        assert_eq!(Action::Play.hint(&reopened), "Shift+F4");
        std::fs::write(&path, "broken").unwrap();
        let fallback = Context::default();
        initialize(&fallback, Some(path.clone()));
        assert_eq!(Action::Play.hint(&fallback), "Space");
        assert!(fallback.data(|d| {
            d.get_temp::<Editor>(id())
                .unwrap()
                .message
                .unwrap()
                .is_err()
        }));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "broken");
    }
}
