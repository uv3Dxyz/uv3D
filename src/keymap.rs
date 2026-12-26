//! Application preferences. A project can neither replace the keymap nor install shortcuts.
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};
mod editor;
pub(crate) mod search;
pub(crate) use editor::{open, show, startup};
#[cfg(test)]
mod tests;

// Bit sets describe where shortcuts can run together, independently of how
// the preferences list groups them. A shared key across disjoint editors is fine.
const OBJECT: u16 = 1;
const EDIT: u16 = 2;
const SCULPT: u16 = 4;
const PAINT: u16 = 8;
const NODES: u16 = 16;
const MATERIAL: u16 = 32;
const TIME: u16 = 64;
const GRAPH: u16 = 128;
const PROPS: u16 = 256;
const UV: u16 = 512;
const PAIRS: u16 = 1024;
const RETOPO: u16 = 2048;
const VIEW: u16 = OBJECT | EDIT | SCULPT | PAINT;
const KEYS: u16 = TIME | GRAPH;
const MAIN: u16 = VIEW | NODES | MATERIAL | KEYS | PROPS | UV | PAIRS;
const SELECTION: u16 = NODES | MATERIAL | VIEW;
const NODE_OPS: u16 = NODES | MATERIAL | OBJECT | PROPS | UV | PAIRS;

const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Chord {
    key: Key,
    mods: u8,
}

impl Chord {
    fn new(key: Key, mods: Modifiers) -> Self {
        Self {
            key,
            mods: (u8::from(mods.command || mods.ctrl) * CTRL)
                | (u8::from(mods.shift) * SHIFT)
                | (u8::from(mods.alt) * ALT),
        }
    }

    fn from_event(event: &Event, repeat_ok: bool) -> Option<Self> {
        let key = match event {
            Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } if repeat_ok || !repeat => {
                return Some(Self::new(*key, *modifiers));
            }
            // Native window backends translate these before egui sees a key press.
            Event::Copy => Key::C,
            Event::Cut => Key::X,
            Event::Paste(_) => Key::V,
            _ => return None,
        };
        Some(Self { key, mods: CTRL })
    }

    fn label(self) -> String {
        let mut s = String::new();
        for (bit, text) in [(CTRL, "Ctrl+"), (SHIFT, "Shift+"), (ALT, "Alt+")] {
            if self.mods & bit != 0 {
                s.push_str(text);
            }
        }
        s.push_str(self.key.name());
        s
    }
}

impl Serialize for Chord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.label())
    }
}
impl<'de> Deserialize<'de> for Chord {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        let mut parts = name.rsplit('+');
        let Some(key) = parts.next().and_then(Key::from_name) else {
            return Err(serde::de::Error::custom("Unknown key"));
        };
        let mut mods = 0;
        for part in parts {
            let bit = match part {
                "Ctrl" => CTRL,
                "Shift" => SHIFT,
                "Alt" => ALT,
                _ => return Err(serde::de::Error::custom("Unknown modifier")),
            };
            if mods & bit != 0 {
                return Err(serde::de::Error::custom("Duplicate modifier"));
            }
            mods |= bit;
        }
        Ok(Self { key, mods })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    chord: Chord,
    enabled: bool,
}
impl Binding {
    const fn new(key: Key, mods: u8) -> Self {
        Self {
            chord: Chord { key, mods },
            enabled: true,
        }
    }
}

macro_rules! actions {
    ($($id:ident, $group:literal, $scope:expr, $label:literal, [$($key:ident $(+ $modifier:ident)*),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub(crate) enum Action { $($id,)* }
        impl Action {
            const ALL: &'static [Self] = &[$(Self::$id,)*];
            fn group(self) -> &'static str { match self { $(Self::$id => $group,)* } }
            fn scope(self) -> u16 { match self { $(Self::$id => $scope,)* } }
            fn name(self) -> &'static str { match self { $(Self::$id => $label,)* } }
            fn defaults(self) -> &'static [Binding] {
                match self { $(Self::$id => {
                    const KEYS: &[Binding] = &[$(Binding::new(Key::$key, 0 $(| $modifier)*)),*];
                    KEYS
                },)* }
            }
        }
    };
}

actions! {
    NewProject, "Application", MAIN, "New Project", [N+CTRL];
    OpenProject, "Application", MAIN, "Open Project", [O+CTRL];
    Save, "Application", MAIN, "Save", [S+CTRL];
    SaveAs, "Application", MAIN, "Save As", [S+CTRL+SHIFT];
    Undo, "Application", MAIN, "Undo", [Z+CTRL];
    Redo, "Application", MAIN, "Redo", [Y+CTRL, Z+CTRL+SHIFT];
    Help, "Application", MAIN, "Show Controls", [F1];
    CommandSearch, "Application", MAIN, "Command Search", [F3];
    RenderImage, "Application", MAIN, "Render Image", [F12];
    RenderAnimation, "Application", MAIN, "Render Animation", [F12+CTRL];
    RenderViewer, "Application", MAIN, "Render Viewer", [F11];
    CancelRender, "Application", MAIN, "Cancel Render", [];
    Maximize, "Application", MAIN, "Maximize Panel", [Space+CTRL];
    ShowTimeline, "Application", MAIN, "Toggle Timeline", [];
    ShowGraph, "Application", MAIN, "Toggle Graph Editor", [F6+SHIFT];
    ShowDrivers, "Application", MAIN, "Toggle Driver Editor", [F7+SHIFT];
    Profiler, "Application", MAIN, "Performance Profiler", [];
    MissingAssets, "Application", MAIN, "Missing Assets", [];
    Addons, "Application", MAIN, "Manage Add-ons", [];
    Preferences, "Application", MAIN, "Edit Keymap", [];
    ResetCamera, "Application", MAIN, "Reset Camera", [];
    ResetLayout, "Application", MAIN, "Reset Panel Layout", [];
    Play, "Animation", MAIN & !EDIT, "Play or Pause", [Space];
    Reverse, "Animation", MAIN & !EDIT, "Play Backwards", [Space+SHIFT];
    PrevFrame, "Animation", MAIN & !EDIT, "Previous Frame", [ArrowLeft];
    NextFrame, "Animation", MAIN & !EDIT, "Next Frame", [ArrowRight];
    FirstFrame, "Animation", MAIN & !EDIT, "First Frame", [ArrowLeft+SHIFT];
    LastFrame, "Animation", MAIN & !EDIT, "Last Frame", [ArrowRight+SHIFT];
    PrevKey, "Animation", MAIN & !EDIT, "Previous Keyframe", [ArrowDown];
    NextKey, "Animation", MAIN & !EDIT, "Next Keyframe", [ArrowUp];
    InsertKey, "Animation", MAIN & !EDIT, "Insert Keyframe", [I];
    RemoveKey, "Animation", MAIN & !EDIT, "Remove Keyframe", [I+ALT];
    MoveKeys, "Keyframes", KEYS, "Move Keyframes", [G];
    ScaleKeys, "Keyframes", KEYS, "Scale Keyframes", [S];
    SelectKeys, "Keyframes", KEYS, "Select All Keyframes", [A, A+CTRL];
    DeselectKeys, "Keyframes", KEYS, "Deselect Keyframes", [A+ALT];
    DeleteKeys, "Keyframes", KEYS, "Delete Keyframes", [Delete, X];
    CopyKeys, "Keyframes", KEYS, "Copy Keyframes", [C+CTRL];
    PasteKeys, "Keyframes", KEYS, "Paste Keyframes", [V+CTRL];
    FitTimeline, "Timeline", TIME, "Frame Timeline", [Home];
    FitGraph, "Graph Editor", GRAPH, "Frame Curves", [Home, F];
    Interpolation, "Graph Editor", GRAPH, "Interpolation Menu", [T];
    Handles, "Graph Editor", GRAPH, "Handle Type Menu", [V];
    AddNode, "Node Editor", NODES | MATERIAL, "Add Node Search", [Tab];
    FrameNodes, "Node Editor", NODES | MATERIAL, "Frame Nodes", [F];
    SelectNodes, "Node Editor", NODES | MATERIAL, "Select All Nodes", [A, A+CTRL];
    GroupNodes, "Node Editor", NODES, "Group Nodes", [G+CTRL];
    UngroupNodes, "Node Editor", NODES, "Ungroup Nodes", [G+CTRL+ALT];
    FrameSelection, "Node Editor", NODES, "Create Frame", [P+SHIFT];
    CopyNodes, "Node Editor", NODES | MATERIAL, "Copy Nodes", [C+CTRL];
    PasteNodes, "Node Editor", NODES | MATERIAL, "Paste Nodes", [V+CTRL];
    MuteNodes, "Node Editor", NODES, "Mute or Bypass Nodes", [M];
    ArrangeNodes, "Node Editor", NODES | MATERIAL, "Auto Layout", [L+SHIFT];
    PreviewNodes, "Node Editor", NODES, "Toggle Node Previews", [P];
    ProfileNodes, "Node Editor", NODES, "Toggle Evaluation Statistics", [];
    ViewGeometry, "Node Editor", NODES, "Add Geometry Viewer", [];
    NodeTools, "Node Editor", NODES, "Node Tools", [F4];
    Duplicate, "Node Editor", NODE_OPS, "Duplicate Selection", [D+SHIFT];
    Delete, "Node Editor", NODE_OPS, "Delete Selection", [Delete];
    Reset, "Properties", PROPS, "Reset Hovered Property", [Backspace];
    Deselect, "Selection", SELECTION, "Deselect All", [A+ALT];
    Invert, "Selection", SELECTION, "Invert Selection", [I+CTRL];
    ToggleMode, "3D Viewport", VIEW, "Toggle Edit Mode", [Tab];
    ModePie, "3D Viewport", VIEW, "Mode Pie", [Tab+CTRL];
    Snap, "3D Viewport", VIEW, "Toggle Snapping", [Tab+SHIFT];
    Grid, "3D Viewport", VIEW, "Toggle Grid", [G+SHIFT];
    Wire, "3D Viewport", VIEW, "Toggle Wireframe", [W];
    Frame, "3D Viewport", OBJECT, "Frame Selection", [F];
    XRay, "3D Viewport", OBJECT | EDIT, "Toggle X-Ray", [Z+ALT];
    Move, "3D Viewport", OBJECT | EDIT, "Move", [G];
    Rotate, "3D Viewport", OBJECT | EDIT, "Rotate", [R];
    Scale, "3D Viewport", OBJECT | EDIT, "Scale", [S];
    Tweak, "3D Viewport", OBJECT | EDIT, "Tweak", [T];
    Box, "3D Viewport", OBJECT | EDIT, "Select Box", [B];
    Circle, "3D Viewport", OBJECT | EDIT, "Select Circle", [C];
    Lasso, "3D Viewport", OBJECT, "Select Lasso", [L];
    Proportional, "3D Viewport", OBJECT | EDIT, "Proportional Editing", [O];
    CycleFalloff, "3D Viewport", OBJECT | EDIT, "Cycle Falloff", [O+SHIFT];
    LoopCut, "3D Viewport", OBJECT | EDIT, "Loop Cut", [R+CTRL];
    Expose, "Edit Mode", EDIT, "Expose Knots", [K];
    Connected, "Edit Mode", EDIT, "Connected Only", [O+ALT];
    Vertex, "Edit Mode", EDIT | PAINT, "Vertex Select", [Num1];
    Edge, "Edit Mode", EDIT | PAINT, "Edge Select", [Num2];
    Face, "Edit Mode", EDIT | PAINT, "Face Select", [Num3];
    SelectAll, "Edit Mode", EDIT, "Select All", [A];
    AssignAttribute, "Edit Mode", EDIT, "Assign Attribute", [Enter];
    ClearAttribute, "Edit Mode", EDIT, "Clear Attribute", [Delete];
    EditLasso, "Edit Mode", EDIT, "Select Lasso", [L+SHIFT];
    LinkedHover, "Edit Mode", EDIT, "Select Linked Under Cursor", [L];
    Linked, "Edit Mode", EDIT, "Select Linked to Selection", [L+CTRL];
    Hide, "Edit Mode", EDIT, "Hide Selected", [H];
    HideOthers, "Edit Mode", EDIT, "Hide Unselected", [H+SHIFT];
    Reveal, "Edit Mode", EDIT, "Reveal Hidden", [H+ALT];
    Grow, "Edit Mode", EDIT, "Grow Selection", [Plus+CTRL, Plus+CTRL+SHIFT];
    Shrink, "Edit Mode", EDIT, "Shrink Selection", [Minus+CTRL];
    Fill, "Edit Mode", EDIT, "Make Edge or Face", [F];
    Extrude, "Edit Mode", EDIT, "Extrude", [E];
    Inset, "Edit Mode", EDIT, "Inset", [I];
    Bevel, "Edit Mode", EDIT, "Bevel", [B+CTRL];
    Triangulate, "Edit Mode", EDIT, "Triangulate Faces", [T+CTRL];
    Quads, "Edit Mode", EDIT, "Tris to Quads", [J+ALT];
    Faces, "Edit Mode", EDIT, "Face Menu", [F+CTRL];
    Edges, "Edit Mode", EDIT, "Edge Menu", [E+CTRL];
    Dissolve, "Edit Mode", EDIT, "Delete and Dissolve Menu", [X];
    Merge, "Edit Mode", EDIT, "Merge Menu", [M];
    BrushPicker, "Sculpt & Paint", SCULPT, "Sculpt Brush Library", [B];
    Mask, "Sculpt & Paint", SCULPT, "Mask Brush", [M];
    ClearMask, "Sculpt & Paint", SCULPT, "Clear Mask", [M+ALT];
    Radius, "Sculpt & Paint", SCULPT | PAINT, "Adjust Brush Radius", [F];
    Strength, "Sculpt & Paint", SCULPT | PAINT, "Adjust Brush Strength", [F+SHIFT];
    Smaller, "Sculpt & Paint", VIEW, "Smaller Brush or Circle", [OpenBracket];
    Larger, "Sculpt & Paint", VIEW, "Larger Brush or Circle", [CloseBracket];
    PairFrame, "Point Pairs", PAIRS, "Frame Geometry", [F];
    PairDraw, "Point Pairs", PAIRS, "Toggle Sample Drawing", [D];
    RetopoUndo, "Retopology", RETOPO, "Undo Retopology", [Backspace, Z+CTRL];
    UvMove, "UV Editor", UV, "Move UVs", [G];
    UvRotate, "UV Editor", UV, "Rotate UVs", [R];
    UvScale, "UV Editor", UV, "Scale UVs", [S];
    UvSelect, "UV Editor", UV, "Select All UVs", [A];
    UvClear, "UV Editor", UV, "Deselect UVs", [A+ALT];
    UvFrame, "UV Editor", UV, "Frame Selection", [F];
    UvHome, "UV Editor", UV, "Frame All", [Home];
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Keymap(BTreeMap<Action, Vec<Binding>>);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    overrides: BTreeMap<Action, Vec<Binding>>,
}

impl Keymap {
    fn get(&self, action: Action) -> &[Binding] {
        self.0
            .get(&action)
            .map_or_else(|| action.defaults(), Vec::as_slice)
    }

    fn set(&mut self, action: Action, bindings: Vec<Binding>) {
        if action.defaults() == bindings {
            self.0.remove(&action);
        } else {
            self.0.insert(action, bindings);
        }
    }

    fn matches(&self, action: Action, chord: Chord) -> bool {
        self.get(action)
            .iter()
            .any(|b| b.enabled && b.chord == chord)
    }

    fn conflicts(&self, action: Action, chord: Chord) -> Vec<Action> {
        Action::ALL
            .iter()
            .copied()
            .filter(|&a| a != action && a.scope() & action.scope() != 0 && self.matches(a, chord))
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        for &a in Action::ALL {
            let bindings = self.get(a);
            for (index, b) in bindings.iter().enumerate() {
                if matches!(b.chord.key, Key::Escape | Key::Copy | Key::Cut | Key::Paste) {
                    return Err(format!("{} uses a reserved key.", a.name()));
                }
                if !b.enabled {
                    continue;
                }
                if bindings[..index].contains(b) {
                    return Err(format!(
                        "{} is assigned twice to {}.",
                        b.chord.label(),
                        a.name()
                    ));
                }
                if let Some(other) = self.conflicts(a, b.chord).first() {
                    return Err(format!(
                        "{} is assigned to {} and {}.",
                        b.chord.label(),
                        a.name(),
                        other.name()
                    ));
                }
            }
        }
        Ok(())
    }

    fn read(path: &Path) -> Result<Self, String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let file: File = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if file.version != 1 {
            return Err("Unsupported keymap version.".into());
        }
        let mut map = Self::default();
        // Before Command Search, users could assign F3 to any action. Keep
        // these maps usable and let the user bind search via the Edit menu.
        if !file.overrides.contains_key(&Action::CommandSearch)
            && file
                .overrides
                .values()
                .flatten()
                .any(|b| *b == Binding::new(Key::F3, 0))
        {
            map.set(Action::CommandSearch, vec![]);
        }
        for (action, bindings) in file.overrides {
            map.set(action, bindings);
        }
        map.validate()?;
        Ok(map)
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let file = File {
            version: 1,
            overrides: self.0.clone(),
        };
        crate::files::write_file(path, |w| serde_json::to_writer_pretty(w, &file))
    }

    fn install(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(Id::unique("user keymap"), Arc::new(self)));
    }

    pub(crate) fn current(ctx: &Context) -> Arc<Self> {
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Arc<Self>>(Id::unique("user keymap"))
                .clone()
        })
    }

    pub(crate) fn pressed(&self, action: Action, i: &InputState) -> bool {
        i.events.iter().any(|e| self.event(action, e))
    }

    pub(crate) fn event(&self, action: Action, e: &Event) -> bool {
        Chord::from_event(e, false).is_some_and(|c| self.matches(action, c))
    }

    fn label(&self, action: Action) -> String {
        self.get(action)
            .iter()
            .filter(|b| b.enabled)
            .map(|b| b.chord.label())
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

impl Action {
    pub(crate) fn default_pressed(self, ctx: &Context) -> bool {
        ctx.input(|i| Keymap::default().pressed(self, i))
    }

    pub(crate) fn tooltip(self, ctx: &Context, text: &str) -> String {
        let keys = self.hint(ctx);
        if keys.is_empty() {
            text.to_owned()
        } else {
            format!("{text}  ({keys})")
        }
    }

    pub(crate) fn hint(self, ctx: &Context) -> String {
        Keymap::current(ctx).label(self)
    }

    pub(crate) fn pressed(self, ctx: &Context) -> bool {
        let map = Keymap::current(ctx);
        self.invoked(ctx) || ctx.input(|i| map.pressed(self, i))
    }

    pub(crate) fn presses(self, ctx: &Context) -> usize {
        if self.invoked(ctx) {
            return 1;
        }
        let map = Keymap::current(ctx);
        ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| Chord::from_event(e, true))
                .filter(|&c| map.matches(self, c))
                .count()
        })
    }

    // Consume the opening key and its paired text before a search field or
    // modal numeric input can interpret them as typing. Keep later events.
    pub(crate) fn take_key(self, ctx: &Context) -> Option<Key> {
        let map = Keymap::current(ctx);
        ctx.input_mut(|i| {
            let (index, key) = i.events.iter().enumerate().find_map(|(idx, e)| {
                let c = Chord::from_event(e, false)?;
                map.matches(self, c).then_some((idx, c.key))
            })?;
            let physical = matches!(i.events.remove(index), Event::Key { .. });
            if physical
                && matches!(i.events.get(index), Some(Event::Text(s))
                    if s.eq_ignore_ascii_case(key.symbol_or_name()) || (key == Key::Space && s == " "))
            {
                i.events.remove(index);
            }
            Some(key)
        })
    }

    pub(crate) fn take(self, ctx: &Context) -> bool {
        self.take_invocation(ctx) || self.take_key(ctx).is_some()
    }
}
