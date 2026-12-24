//! Numeric fields share a gesture within one properties panel or popup.
use super::{PURPLE, pressed_once};
use eframe::egui::*;
use std::ops::RangeInclusive;

fn targeted(ui: &Ui, rect: Rect) -> bool {
    ui.is_enabled()
        && ui.rect_contains_pointer(rect)
        && !ui.ctx().egui_wants_keyboard_input()
        && (!Popup::is_any_open(ui.ctx()) || ui.layer_id().order == Order::Foreground)
        && !ui.input(|i| i.pointer.any_down())
}

// egui-winit delivers native clipboard shortcuts as Copy and Paste events.
// Never grab these events from a focused text editor.
pub fn clipboard(ui: &Ui, rect: Rect, copy: impl FnOnce() -> String) -> Option<String> {
    if !targeted(ui, rect) {
        return None;
    }
    let event = ui.input_mut(|input| {
        let i = input
            .events
            .iter()
            .position(|e| matches!(e, Event::Copy | Event::Paste(_)))?;
        Some(input.events.remove(i))
    });
    match event {
        Some(Event::Copy) => {
            ui.ctx().copy_text(copy());
            None
        }
        Some(Event::Paste(text)) => {
            ui.ctx().request_repaint();
            Some(text)
        }
        _ => None,
    }
}

pub fn choice_shortcuts<T: Copy>(
    ui: &Ui,
    rect: Rect,
    value: &mut T,
    choices: &[T],
    name: impl Fn(T) -> &'static str,
) {
    if reset_requested(ui, rect) {
        *value = choices[0];
    }
    if let Some(text) = clipboard(ui, rect, || name(*value).to_owned())
        && let Some(choice) = choices
            .iter()
            .find(|&&c| name(c).eq_ignore_ascii_case(text.trim()))
    {
        *value = *choice;
    }
}

pub fn toggle_shortcuts(ui: &Ui, rect: Rect, value: &mut bool, default: bool) {
    if reset_requested(ui, rect) {
        *value = default;
    }
    if let Some(text) = clipboard(ui, rect, || value.to_string()) {
        match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => *value = true,
            "0" | "false" => *value = false,
            _ => {}
        }
    }
}

pub fn numeric_shortcuts<T: emath::Numeric + std::fmt::Display>(
    ui: &Ui,
    rect: Rect,
    value: &mut T,
    default: T,
    range: RangeInclusive<T>,
) {
    if reset_requested(ui, rect) {
        *value = default;
    }
    if let Some(text) = clipboard(ui, rect, || value.to_string())
        && let Some(n) = super::evaluate_number(&text)
    {
        let n = if T::INTEGRAL { n.round() } else { n };
        *value = T::from_f64(n.clamp(range.start().to_f64(), range.end().to_f64()));
    }
}

pub fn reset_requested(ui: &Ui, rect: Rect) -> bool {
    if !targeted(ui, rect) {
        return false;
    }
    let reset = ui.input_mut(|i| {
        !i.pointer.any_down()
            && pressed_once(i, Key::Backspace, Modifiers::NONE)
            && i.consume_key(Modifiers::NONE, Key::Backspace)
    });
    if reset {
        ui.ctx().request_repaint();
    }
    reset
}

#[derive(Clone, Default)]
enum Phase {
    #[default]
    Pending,
    Selecting,
    Adjusting(f64),
    Typing(String),
    Set(f64),
    Cancel,
}

#[derive(Clone, Default)]
struct Drag {
    last_pass: u64,
    start: Pos2,
    last: Pos2,
    phase: Phase,
    // Snapshot the crossed fields before changing any of them. A fast sweep
    // can cross several rows between consecutive pointer events.
    selected: Vec<(Id, f64)>,
}

impl Drag {
    fn update(&mut self, ui: &Ui) -> bool {
        // Discard an unfinished edit if its popup closed or the active node changed.
        if ui.ctx().cumulative_pass_nr() != self.last_pass + 1 {
            return false;
        }
        let (pos, released, cancel, shift) = ui.input(|i| {
            (
                i.pointer.interact_pos().unwrap_or(self.last),
                i.pointer.primary_released(),
                i.key_pressed(Key::Escape) || i.pointer.secondary_pressed() || !i.focused,
                i.modifiers.shift,
            )
        });
        if cancel || matches!(self.phase, Phase::Cancel) {
            self.phase = Phase::Cancel;
            return true;
        }
        if matches!(self.phase, Phase::Typing(_)) {
            return true;
        }
        if !released && !ui.input(|i| i.pointer.primary_down()) {
            return false;
        }
        let delta = pos - self.last;
        let dx = f64::from(delta.x) * if shift { 0.1 } else { 1. };
        match &mut self.phase {
            Phase::Pending => {
                let d = pos - self.start;
                if d.length() >= 3. {
                    if d.x.abs() > d.y.abs() {
                        return false; // Ordinary horizontal DragValue interaction.
                    }
                    self.phase = Phase::Selecting;
                }
            }
            Phase::Selecting
                if self.selected.len() > 1
                    && delta.x.abs() > delta.y.abs()
                    && delta.x.abs() >= 5. =>
            {
                self.phase = Phase::Adjusting(dx);
            }
            Phase::Adjusting(total) => *total += dx,
            _ => {}
        }
        if matches!(self.phase, Phase::Selecting) {
            // Accumulate small sideways steps before locking the selection.
            if delta.y.abs() >= delta.x.abs() {
                self.last.x = pos.x;
            }
            self.last.y = pos.y;
            self.selected.clear();
        } else {
            self.last = pos;
        }
        true
    }

    // The topmost selected row processes text before the other rows, even
    // for a bottom-to-top sweep. Empty or invalid input preserves all values.
    fn editor(&mut self, ui: &mut Ui, rect: Rect, id: Id) -> Option<Response> {
        let Phase::Typing(text) = &mut self.phase else {
            return None;
        };
        let response = ui.place(
            rect,
            TextEdit::singleline(text)
                .id(id)
                .hint_text(format!("Set {} values", self.selected.len()))
                .align(Align2::CENTER_CENTER)
                .clip_text(true),
        );
        if !response.has_focus() {
            self.phase = super::evaluate_number(text).map_or(Phase::Cancel, Phase::Set);
            ui.ctx().request_repaint();
        }
        Some(response)
    }
}

pub struct Parameters {
    pub(crate) keys: crate::timeline::Buttons,
    id: Id,
    drag: Option<Drag>,
}

impl Parameters {
    pub fn begin(ui: &Ui) -> Self {
        let id = ui.make_persistent_id("numeric selection");
        let mut drag = ui.data_mut(|d| d.remove_temp::<Drag>(id));
        if !ui.is_enabled() || drag.as_mut().is_some_and(|d| !d.update(ui)) {
            drag = None;
        }
        Self {
            id,
            drag,
            keys: Default::default(),
        }
    }

    pub fn finish(self, ui: &Ui) {
        let Some(mut drag) = self.drag else { return };
        let entry = self.id.with("entry");
        // Include the row underneath the release event before opening the editor.
        if matches!(drag.phase, Phase::Selecting)
            && drag.selected.len() > 1
            && ui.input(|i| i.pointer.primary_released())
        {
            drag.phase = Phase::Typing(String::new());
            ui.memory_mut(|m| m.request_focus(entry));
            ui.ctx().request_repaint();
        }
        if !matches!(drag.phase, Phase::Set(_))
            && (ui.input(|i| i.pointer.primary_down())
                || (matches!(drag.phase, Phase::Typing(_)) && ui.memory(|m| m.has_focus(entry))))
        {
            drag.last_pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(self.id, drag));
        }
    }

    pub fn number<T: emath::Numeric + std::fmt::Display>(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        value: &mut T,
        default: T,
        range: RangeInclusive<T>,
        format: (f64, usize, &str),
    ) -> Response {
        let (speed, decimals, unit) = format;
        let id = ui.next_auto_id();
        let mut row = rect;
        row.set_left(ui.max_rect().left());
        if self.drag.is_none() {
            numeric_shortcuts(ui, row, value, default, range.clone());
        }
        let before = *value;
        let mut group_value = None;
        let mut selected = false;
        let mut editor = None;
        if let Some(drag) = &mut self.drag {
            if matches!(drag.phase, Phase::Selecting)
                && ui.is_rect_visible(row)
                && row
                    .intersect(ui.clip_rect())
                    .intersects(Rect::from_two_pos(drag.start, drag.last))
            {
                drag.selected.push((id, before.to_f64()));
            }
            if let Some(&(_, initial)) = drag.selected.iter().find(|(i, _)| *i == id) {
                selected = !matches!(drag.phase, Phase::Cancel);
                if id == drag.selected[0].0 {
                    editor = drag.editor(ui, rect, self.id.with("entry"));
                }
                let adjusted = match drag.phase {
                    Phase::Set(v) => Some(v),
                    Phase::Adjusting(dx) if dx != 0. => {
                        Some(emath::round_to_decimals(initial + dx * speed, decimals))
                    }
                    _ => None,
                };
                group_value = Some(adjusted.map_or(T::from_f64(initial), |v| {
                    let v = if T::INTEGRAL { v.round() } else { v };
                    T::from_f64(v.clamp(range.start().to_f64(), range.end().to_f64()))
                }));
            }
        }
        if let Some(new) = group_value {
            *value = new;
        }
        // Keep egui's normal click-to-type, arrow keys and horizontal drag.
        // Its built-in vertical drag must never modify the sweep's first row.
        let mut displayed = *value;
        let res = editor.unwrap_or_else(|| {
            ui.place(
                rect,
                DragValue::new(&mut displayed)
                    .custom_parser(super::evaluate_number)
                    .speed(speed)
                    .fixed_decimals(decimals)
                    .range(range)
                    .suffix(unit)
                    .clip_text(true)
                    .update_while_editing(false),
            )
        });
        let label_rect = Rect::from_min_max(row.min, rect.left_bottom());
        let label = ui.interact(label_rect, id.with("label drag"), Sense::drag());
        if self.drag.is_none()
            && (res.is_pointer_button_down_on() || label.is_pointer_button_down_on())
            && !res.has_focus()
            && ui.input(|i| i.pointer.primary_pressed())
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = Some(Drag {
                start,
                last: start,
                ..Default::default()
            });
        }
        if group_value.is_none() && displayed.to_f64().is_finite() {
            *value = displayed;
        }
        if selected {
            ui.painter()
                .rect_filled(rect, 4, PURPLE.gamma_multiply(0.13));
            ui.painter()
                .rect_stroke(rect, 4, Stroke::new(1.5, PURPLE), StrokeKind::Inside);
            if ui.input(|i| i.pointer.primary_down()) {
                ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }
        res.on_hover_text("Click to type a number or expression. Drag sideways to adjust.\nDrag vertically to edit multiple fields.\nCtrl+C copies, Ctrl+V pastes, Backspace resets.")
    }
}
