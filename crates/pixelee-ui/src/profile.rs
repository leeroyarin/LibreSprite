// SPDX-License-Identifier: GPL-2.0-only

use crate::{
    Result,
    prefs::{NewSpriteProfile, Preferences, Theme},
};
use egui::{Key, Modifiers};
use pixelee_editor::tools::{Dynamics, DynamicsSource, Threshold};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

mod legacy;

const LEGACY_LIMIT: u64 = 8 * 1024 * 1024;

pub struct Profile {
    pub path: PathBuf,
    pub(crate) preferences: Preferences,
    pub shortcuts: Vec<Shortcut>,
    pub(crate) pointer_shortcuts: Vec<PointerShortcut>,
    pub(crate) bindings: crate::prefs::Bindings,
    pub(crate) legacy: legacy::Ini,
    /// Each freehand brush tool's dynamics, by tool ID.
    pub(crate) tool_dynamics: Value,
    /// Whether a dynamics change applies to every freehand brush tool.
    pub(crate) same_dynamics: bool,
    /// The session recorder's preferences, settings.json's `session_recorder`.
    pub(crate) session_recorder: Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PointerAction {
    QuickTool(crate::prefs::QuickTool),
    Modifier(crate::prefs::ActionModifier),
    WheelZoom,
    WheelHorizontal,
    WheelVertical,
    Drag(crate::prefs::DragValue, egui::Vec2),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PointerShortcut {
    pub(crate) action: PointerAction,
    pub(crate) modifiers: Modifiers,
    pub(crate) key: Option<Key>,
}

impl PointerShortcut {
    pub(crate) fn matches(self, input: &egui::InputState, modifiers: Modifiers) -> bool {
        // Space panning also works while another modifier is held.
        if self == DEFAULT_HAND_SHORTCUT {
            return input.key_down(Key::Space);
        }
        let modifiers_match = if matches!(self.action, PointerAction::Modifier(_)) {
            (!self.modifiers.ctrl || modifiers.ctrl)
                && (!self.modifiers.mac_cmd || modifiers.mac_cmd)
                && (!self.modifiers.alt || modifiers.alt)
                && (!self.modifiers.shift || modifiers.shift)
        } else {
            modifiers.matches_exact(self.modifiers)
        };
        modifiers_match && self.key.is_none_or(|key| input.key_down(key))
    }
}

pub struct Shortcut {
    pub action: String,
    pub modifiers: Modifiers,
    pub key: Key,
    pub removed: bool,
    pub context: ShortcutContext,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShortcutContext {
    Any,
    Normal,
    Selection,
}

impl ShortcutContext {
    pub(crate) fn applies(self, selecting: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Normal => !selecting,
            Self::Selection => selecting,
        }
    }
}

impl Profile {
    pub fn load() -> Result<Option<Self>> {
        let Some((path, legacy)) = paths() else {
            return Ok(None);
        };
        Self::load_at(path, &legacy).map(Some)
    }

    pub(crate) fn load_at(path: PathBuf, legacy: &Path) -> Result<Self> {
        let config_path = path.join("settings.json");
        let (mut settings, fresh): (Value, bool) = match read(&config_path) {
            Ok(bytes) => (serde_json::from_slice(&bytes)?, false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (json!({}), true),
            Err(error) => return Err(error.into()),
        };
        let archive = legacy::archive_path(&path);
        let importing = settings["libresprite_profile_imported"] != true && legacy.is_dir();
        if fresh || importing {
            fs::create_dir_all(&path)?;
        }
        if importing {
            legacy::import(legacy, &path, &archive)?;
        }
        let legacy = legacy::Ini::load(&archive.join("libresprite.ini"))?;
        if fresh {
            let mut prefs = Preferences::default();
            legacy.apply_preferences(&mut prefs);
            if legacy.skin_path(&archive).is_some() {
                prefs.theme = Theme::LibreSprite;
            }
            merge_preferences(&mut settings, prefs);
        }
        if importing {
            legacy.import_recent(&path)?;
            settings["libresprite_profile_imported"] = json!(true);
        }
        if fresh || importing {
            write(&path, &settings)?;
        }
        let read_dimension = |name: &str| {
            settings[name]
                .as_u64()
                .and_then(|value| u16::try_from(value).ok())
                .filter(|value| (1..=2048).contains(value))
                .unwrap_or(32)
        };
        let (shortcuts, pointer_shortcuts) = read_shortcuts(&path.join("user.aseprite-keys"))?;
        Ok(Self {
            tool_dynamics: settings["tool_dynamics"].clone(),
            session_recorder: settings["session_recorder"].clone(),
            same_dynamics: settings["dynamics_same_in_all_tools"]
                .as_bool()
                .unwrap_or(true),
            bindings: bindings_from_settings(&settings)?,
            shortcuts,
            pointer_shortcuts,
            path,
            legacy,
            preferences: Preferences {
                theme: Theme::from_name(settings["theme"].as_str()),
                dimensions: (read_dimension("width"), read_dimension("height")),
                new_sprite_profile: NewSpriteProfile::from_key(
                    settings["new_sprite_color_profile"].as_str(),
                ),
                zoom: settings["zoom"]
                    .as_f64()
                    .filter(|value| {
                        (f64::from(crate::view::MIN_ZOOM)..=f64::from(crate::view::MAX_ZOOM))
                            .contains(value)
                    })
                    .unwrap_or(8.0) as f32,
                onion: settings["onion"].as_bool().unwrap_or(false),
                range_transforms: settings["range_transforms"].as_bool().unwrap_or(true),
                timeline: crate::timeline::DisplayOptions {
                    thumbnails: crate::timeline::ThumbnailSize::from_label(
                        settings["timeline_thumbnail_size"]
                            .as_str()
                            .unwrap_or_default(),
                    ),
                    overlay: settings["timeline_thumbnail_overlay"]
                        .as_bool()
                        .unwrap_or(false),
                    first_number: settings["timeline_first_frame"]
                        .as_u64()
                        .and_then(|number| u16::try_from(number).ok())
                        .unwrap_or(1),
                },
                playback: crate::timeline::PlaybackOptions {
                    once: settings["playback_once"].as_bool().unwrap_or(false),
                    all: settings["playback_all"].as_bool().unwrap_or(false),
                    rewind: settings["playback_rewind"].as_bool().unwrap_or(false),
                    subtags: settings["playback_subtags"].as_bool().unwrap_or(false),
                },
                recovery: pixelee_editor::recovery::RecoveryConfig {
                    enabled: settings["data_recovery"].as_bool().unwrap_or(true),
                    period_seconds: settings["data_recovery_period"].as_u64().unwrap_or(120),
                    keep_edited_sprite_data: settings["keep_edited_sprite_data"]
                        .as_bool()
                        .unwrap_or(true),
                    keep_edited_days: settings["keep_edited_sprite_data_for"]
                        .as_u64()
                        .and_then(|v| u16::try_from(v).ok())
                        .unwrap_or(7),
                    keep_closed_in_memory: settings["keep_closed_sprite_on_memory"]
                        .as_bool()
                        .unwrap_or(true),
                    keep_closed_minutes: settings["keep_closed_sprite_on_memory_for"]
                        .as_u64()
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or(15),
                },
            },
        })
    }

    pub(crate) fn skin_path(&self) -> Option<PathBuf> {
        self.legacy.skin_path(&legacy::archive_path(&self.path))
    }

    pub(crate) fn font_path(&self) -> Option<PathBuf> {
        self.legacy.font_path(&legacy::archive_path(&self.path))
    }

    pub(crate) fn skin_colors(&self) -> Result<std::collections::HashMap<String, egui::Color32>> {
        match self.skin_path() {
            Some(path) => legacy::read_skin_colors(&path),
            None => Ok(Default::default()),
        }
    }

    pub(crate) fn document_settings(&self, path: &Path) -> io::Result<legacy::Ini> {
        legacy::Ini::document(&self.path, path)
    }

    pub fn save_view(&self, zoom: f32, onion: bool) -> Result<()> {
        if (self.preferences.zoom, self.preferences.onion) == (zoom, onion) {
            return Ok(());
        }
        self.save_preferences(
            Preferences {
                zoom,
                onion,
                ..self.preferences
            },
            &self.bindings,
        )
    }

    /// Gives `tool` its saved dynamics, or the defaults when none were saved.
    pub(crate) fn apply_dynamics(&self, tool: &mut dyn pixelee_editor::Tool) {
        let saved = &self.tool_dynamics[tool.id()];
        if let Some(target) = tool.settings().dynamics {
            *target = dynamics_from_json(saved);
        }
    }

    /// Saves the dynamics of every tool that has them.
    pub(crate) fn save_dynamics(
        &self,
        tools: &mut [Box<dyn pixelee_editor::Tool>],
        same: bool,
    ) -> Result<()> {
        let mut saved = serde_json::Map::new();
        for tool in tools {
            let id = tool.id();
            if let Some(dynamics) = tool.settings().dynamics {
                saved.insert(id.to_owned(), dynamics_to_json(dynamics));
            }
        }
        let mut settings: Value = serde_json::from_slice(&read(&self.path.join("settings.json"))?)?;
        settings["tool_dynamics"] = Value::Object(saved);
        settings["dynamics_same_in_all_tools"] = json!(same);
        write(&self.path, &settings)
    }

    pub(crate) fn save_recorder(&self, prefs: pixelee_recorder::RecorderPrefs) -> Result<()> {
        let mut settings: Value = serde_json::from_slice(&read(&self.path.join("settings.json"))?)?;
        settings["session_recorder"] = crate::recorder::prefs_to_json(prefs);
        write(&self.path, &settings)
    }

    pub(crate) fn save_preferences(
        &self,
        prefs: Preferences,
        bindings: &crate::prefs::Bindings,
    ) -> Result<()> {
        let mut settings: Value = serde_json::from_slice(&read(&self.path.join("settings.json"))?)?;
        merge_preferences(&mut settings, prefs);
        settings["command_shortcuts"] = serde_json::to_value(bindings)?;
        write(&self.path, &settings)
    }
}

fn source_key(source: DynamicsSource) -> &'static str {
    match source {
        DynamicsSource::Off => "off",
        DynamicsSource::Pressure => "pressure",
        DynamicsSource::Velocity => "velocity",
    }
}

fn dynamics_to_json(dynamics: &Dynamics) -> Value {
    let threshold = |threshold: Threshold| json!([threshold.low(), threshold.high()]);
    json!({
        "stabilizer": dynamics.stabilizer(),
        "stabilizer_distance": dynamics.stabilizer_distance(),
        "size": source_key(dynamics.size()),
        "angle": source_key(dynamics.angle()),
        "gradient": source_key(dynamics.gradient()),
        "pressure_threshold": threshold(dynamics.pressure_threshold()),
        "velocity_threshold": threshold(dynamics.velocity_threshold()),
        "min_size": dynamics.min_size(),
        "min_angle": dynamics.min_angle(),
    })
}

/// Reads saved dynamics; missing or unreadable values keep their defaults.
fn dynamics_from_json(value: &Value) -> Dynamics {
    let mut dynamics = Dynamics::default();
    let source = |key: &str, default: DynamicsSource| match value[key].as_str() {
        Some("off") => DynamicsSource::Off,
        Some("pressure") => DynamicsSource::Pressure,
        Some("velocity") => DynamicsSource::Velocity,
        _ => default,
    };
    let threshold =
        |key: &str, default: Threshold| match (value[key][0].as_f64(), value[key][1].as_f64()) {
            (Some(low), Some(high)) => Threshold::new(low as f32, high as f32),
            _ => default,
        };
    if let Some(on) = value["stabilizer"].as_bool() {
        dynamics.set_stabilizer(on);
    }
    if let Some(distance) = value["stabilizer_distance"].as_u64() {
        dynamics.set_stabilizer_distance(u16::try_from(distance).unwrap_or(u16::MAX));
    }
    dynamics.set_size(source("size", dynamics.size()));
    dynamics.set_angle(source("angle", dynamics.angle()));
    dynamics.set_gradient(source("gradient", dynamics.gradient()));
    dynamics.set_pressure_threshold(threshold(
        "pressure_threshold",
        dynamics.pressure_threshold(),
    ));
    dynamics.set_velocity_threshold(threshold(
        "velocity_threshold",
        dynamics.velocity_threshold(),
    ));
    if let Some(size) = value["min_size"].as_u64() {
        dynamics.set_min_size(u16::try_from(size).unwrap_or(u16::MAX));
    }
    if let Some(angle) = value["min_angle"].as_i64() {
        dynamics.set_min_angle(angle.clamp(-360, 360) as i32);
    }
    dynamics
}

/// Exports v1-compatible pointer overrides and preserves existing XML records.
pub(crate) fn export_key_file(
    profile: Option<&Profile>,
    destination: &Path,
    bindings: &crate::prefs::Bindings,
) -> Result<usize> {
    let original = if let Some(profile) = profile {
        let source = profile.path.join("user.aseprite-keys");
        if crate::files::same_path(&source, destination) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a different file from the active profile",
            )
            .into());
        }
        match read(&source) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        }
    } else {
        Vec::new()
    };
    let (bytes, omitted) = key_file_export(&original, bindings)?;
    pixelee_codecs::atomic_write(destination, |file| Ok(file.write_all(&bytes)?))?;
    Ok(omitted)
}

struct ExportRecord {
    shortcut: PointerShortcut,
    removed: bool,
}

type KeyParam = (&'static str, &'static str);
const COMMAND_PARAMS: &[(&str, &str, KeyParam)] = &[
    ("Timeline", "Timeline", ("switch", "true")),
    ("PaletteEditor", "PaletteEditor", ("switch", "true")),
    ("AddColor", "AddColor", ("source", "fg")),
    ("TiledModeNone", "TiledMode", ("axis", "none")),
    ("TiledMode", "TiledMode", ("axis", "both")),
    ("TiledModeX", "TiledMode", ("axis", "x")),
    ("TiledModeY", "TiledMode", ("axis", "y")),
    ("ZoomIn", "Zoom", ("action", "in")),
    ("ZoomOut", "Zoom", ("action", "out")),
    ("Zoom100", "Zoom", ("percentage", "100")),
];

enum KeyTarget {
    Command(&'static str),
    Tool(&'static str),
}

struct KeyboardExport {
    target: KeyTarget,
    param: Option<KeyParam>,
    shortcut: String,
    context: ShortcutContext,
    removed: bool,
}

impl KeyboardExport {
    fn group(&self) -> &'static str {
        match self.target {
            KeyTarget::Command(_) => "commands",
            KeyTarget::Tool(_) => "tools",
        }
    }

    fn write(&self, writer: &mut quick_xml::Writer<Vec<u8>>) -> io::Result<()> {
        use quick_xml::events::{BytesEnd, BytesStart, Event};
        let mut key = BytesStart::new("key");
        key.push_attribute(match self.target {
            KeyTarget::Command(id) => ("command", id),
            KeyTarget::Tool(id) => ("tool", id),
        });
        key.push_attribute(("shortcut", self.shortcut.as_str()));
        match self.context {
            ShortcutContext::Any => {}
            ShortcutContext::Normal => key.push_attribute(("context", "Normal")),
            ShortcutContext::Selection => key.push_attribute(("context", "Selection")),
        }
        if self.removed {
            key.push_attribute(("removed", "true"));
        }
        if let Some((name, value)) = self.param {
            writer.write_event(Event::Start(key))?;
            let mut param = BytesStart::new("param");
            param.push_attribute(("name", name));
            param.push_attribute(("value", value));
            writer.write_event(Event::Empty(param))?;
            writer.write_event(Event::End(BytesEnd::new("key")))
        } else {
            writer.write_event(Event::Empty(key))
        }
    }
}

fn legacy_key_name(key: Key) -> Option<&'static str> {
    use Key::*;
    match key {
        ArrowUp => Some("Up"),
        ArrowDown => Some("Down"),
        ArrowLeft => Some("Left"),
        ArrowRight => Some("Right"),
        PageUp => Some("PgUp"),
        PageDown => Some("PgDn"),
        Escape | Tab | Backspace | Enter | Space | Insert | Delete | Home | End | F1 | F2 | F3
        | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 => Some(key.name()),
        _ => {
            let name = key.symbol_or_name();
            (name.len() == 1
                && (name.as_bytes()[0].is_ascii_alphanumeric() || "~-=+[];'\\,./*".contains(name)))
            .then_some(name)
        }
    }
}

fn command_exports(
    bindings: &crate::prefs::Bindings,
    imported: &[Shortcut],
) -> (Vec<KeyboardExport>, usize) {
    let mut records = Vec::new();
    let mut represented = 0;
    let empty = crate::prefs::Bindings::default();
    for spec in crate::command::COMMANDS {
        let id = spec.legacy_id;
        let global = bindings.get(id);
        let selection = bindings.get(&crate::prefs::selection_binding_id(id));
        if global.is_none() && selection.is_none() {
            continue;
        }
        // These commands have matching IDs and semantics in LibreSprite.
        let extra_defaults: &[&str] = match id {
            "NewFile" | "OpenFile" | "SaveFile" | "SaveFileAs" | "CloseFile" | "ShowGrid"
            | "ShowPixelGrid" | "SnapToGrid" | "ShowExtras" | "GridSettings"
            | "SelectionAsGrid" | "ZoomOut" | "Zoom100" | "SpriteSize" | "ChangePixelFormat"
            | "LayerProperties" | "TogglePreview" | "FullscreenPreview" | "Timeline"
            | "PaletteEditor" | "TiledModeNone" | "TiledMode" | "TiledModeX" | "TiledModeY"
            | "SwitchColors" => &[],
            "AddColor" | "AdvancedMode" | "AlternateTimeline" | "AlternateToolbar"
            | "AlternateTouchbar" | "DuplicateView" | "Home" | "LayerVisibility"
            | "LoadPalette" | "OpenInFolder" | "OpenWithApp" | "SavePalette"
            | "ShowBrushPreview" | "ShowLayerEdges" | "ShowSelectionEdges" | "ToggleFullscreen"
            | "ToggleTouchbar" => &[],
            "Options" if cfg!(target_os = "macos") => &["Cmd+,", "Cmd+Shift+O"],
            "Options" => &["Ctrl+K", "Ctrl+Shift+O"],
            "CanvasSize" => &["C"],
            "SpriteProperties" => &["Primary+P"],
            "ImportSpriteSheet" => &["Primary+Alt+I"],
            "ExportSpriteSheet" => &["Primary+Alt+E"],
            "SaveFileCopyAs" => &["Primary+Alt+Shift+S"],
            "RepeatLastExport" => &["Primary+Shift+X"],
            "CloseAllFiles" => &["Primary+Shift+W"],
            "DeselectMask" => &["Primary+D"],
            "NewLayer" => &["Primary+Shift+N"],
            "NewFrame" => &["Alt+N"],
            "PlayAnimation" => &["Enter"],
            "ScrollCenter" => &["Shift+C"],
            "GotoPreviousTab" => &["Ctrl+Shift+Tab", "Ctrl+PgUp"],
            "GotoNextTab" => &["Ctrl+Tab", "Ctrl+PgDn"],
            "GotoNextLayer" | "GotoPreviousLayer" => &[],
            "Undo" => &["Primary+U"],
            "Redo" => &["Primary+R"],
            "Cut" => &["Shift+Delete"],
            "Copy" => &["Primary+Insert"],
            "Paste" => &["Shift+Insert"],
            "ZoomIn" => &["Primary+Shift+="],
            _ => continue,
        };
        let parse = |binding: &Option<String>| match binding {
            None => Some(None),
            Some(text) => {
                let (modifiers, key) = parse_shortcut(text)?;
                legacy_key_name(key)?;
                Some(Some((modifiers, key)))
            }
        };
        let global_chord = global.and_then(parse);
        let selection_chord = selection.and_then(parse);
        if (global.is_some() && global_chord.is_none())
            || (global_chord.is_none() && selection_chord.is_none())
        {
            continue;
        }
        let (command, param) = COMMAND_PARAMS
            .iter()
            .find(|&&(action, _, _)| action == id)
            .map_or((id, None), |&(_, command, param)| (command, Some(param)));
        let mut active: Vec<_> = imported
            .iter()
            .filter(|s| s.action == id && !s.removed)
            .map(|s| (s.context, (s.modifiers, s.key)))
            .collect();
        let primary = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let native_normal = match id {
            "GotoNextLayer" => Some(Key::ArrowUp),
            "GotoPreviousLayer" => Some(Key::ArrowDown),
            _ => None,
        };
        let defaults = crate::prefs::shortcut_labels(spec, &empty, false)
            .into_iter()
            .chain(
                extra_defaults
                    .iter()
                    .map(|text| text.replace("Primary", primary)),
            )
            .filter_map(|text| parse_shortcut(&text))
            .map(|chord| (ShortcutContext::Any, chord))
            .chain(native_normal.map(|key| (ShortcutContext::Normal, (Modifiers::NONE, key))));
        for entry in defaults {
            if !active.contains(&entry)
                && !imported.iter().any(|s| {
                    s.action == id && s.removed && (s.context, (s.modifiers, s.key)) == entry
                })
            {
                active.push(entry);
            }
        }
        let global_context = if selection_chord.is_some() {
            ShortcutContext::Normal
        } else {
            ShortcutContext::Any
        };
        let affected = |context| global_chord.is_some() || context != ShortcutContext::Normal;
        // Leave imported shortcuts in place if their chord cannot be written in v1.
        if active
            .iter()
            .any(|&(context, (_, key))| affected(context) && legacy_key_name(key).is_none())
        {
            continue;
        }
        let mut write = |context, (modifiers, key), removed| {
            let shortcut = crate::prefs::format_binding(modifiers, legacy_key_name(key).unwrap());
            // LibreSprite treats an absent axis as none, but stores both parameter forms separately.
            if removed && id == "TiledModeNone" {
                records.push(KeyboardExport {
                    target: KeyTarget::Command(command),
                    param: None,
                    shortcut: shortcut.clone(),
                    context,
                    removed,
                });
            }
            records.push(KeyboardExport {
                target: KeyTarget::Command(command),
                param,
                shortcut,
                context,
                removed,
            });
        };
        for &(context, chord) in &active {
            if affected(context)
                && !(context == global_context && global_chord == Some(Some(chord)))
            {
                write(context, chord, true);
            }
        }
        // Legacy removals apply to the exact context. Move the global fallback to Normal
        // so it stops firing while the selection override is active.
        if global_chord.is_none() {
            for &(context, chord) in &active {
                if context == ShortcutContext::Any
                    && !imported.iter().any(|shortcut| {
                        shortcut.action == id
                            && !shortcut.removed
                            && shortcut.context == ShortcutContext::Normal
                            && (shortcut.modifiers, shortcut.key) == chord
                    })
                {
                    write(ShortcutContext::Normal, chord, false);
                }
            }
        }
        if let Some(Some(chord)) = global_chord {
            write(global_context, chord, false);
        }
        if let Some(Some(chord)) = selection_chord {
            write(ShortcutContext::Selection, chord, false);
        }
        represented += usize::from(global_chord.is_some()) + usize::from(selection_chord.is_some());
    }
    (records, represented)
}

fn export_tool_bindings(
    bindings: &crate::prefs::Bindings,
    imported: &[Shortcut],
    records: &mut Vec<KeyboardExport>,
) -> usize {
    let mut represented = 0;
    for tool in pixelee_editor::tools::all() {
        let id = tool.id();
        let Some(binding) = bindings.get(id) else {
            continue;
        };
        let native_default = match id {
            "rectangular_marquee" => "M",
            "elliptical_marquee" => "Shift+M",
            "lasso" => "Q",
            "polygonal_lasso" => "Shift+Q",
            "magic_wand" => "W",
            "pencil" => "B",
            "spray" => "Shift+B",
            "eraser" => "E",
            "eyedropper" => "I",
            "move" => "V",
            "paint_bucket" => "G",
            "line" => "L",
            "curve" => "Shift+L",
            "rectangle" | "filled_rectangle" => "U",
            "ellipse" | "filled_ellipse" => "Shift+U",
            "contour" => "D",
            "slice" => "Shift+C",
            "polygon" => "Shift+D",
            "blur" | "jumble" => "R",
            _ => continue,
        };
        let desired = binding.as_deref().and_then(parse_shortcut);
        if binding.is_some() && desired.and_then(|(_, key)| legacy_key_name(key)).is_none() {
            continue;
        }
        let native = parse_shortcut(native_default);
        let local = parse_shortcut(&tool.key().to_ascii_uppercase().to_string());
        let mut active: Vec<_> = imported
            .iter()
            .filter(|s| s.action == id && !s.removed && s.context == ShortcutContext::Any)
            .map(|s| (s.modifiers, s.key))
            .collect();
        let active_in_profile = |(modifiers, key)| {
            !imported.iter().any(|s| {
                s.action == id
                    && s.context == ShortcutContext::Any
                    && s.removed
                    && s.modifiers == modifiers
                    && s.key == key
            })
        };
        // Avoid re-adding an active shared default, since LibreSprite resolves additions
        // by removing the same chord from other tools in that context.
        let already_active = desired.is_some_and(|chord| active.contains(&chord))
            || (desired == native && desired == local && desired.is_some_and(active_in_profile));
        for chord in native
            .into_iter()
            .chain(local)
            .filter(|chord| active_in_profile(*chord))
        {
            if !active.contains(&chord) {
                active.push(chord);
            }
        }
        if active
            .iter()
            .any(|&(_, key)| legacy_key_name(key).is_none())
        {
            continue;
        }
        let mut write = |(modifiers, key), removed| {
            records.push(KeyboardExport {
                target: KeyTarget::Tool(id),
                param: None,
                shortcut: crate::prefs::format_binding(modifiers, legacy_key_name(key).unwrap()),
                context: ShortcutContext::Any,
                removed,
            });
        };
        for chord in active {
            if Some(chord) != desired {
                write(chord, true);
            }
        }
        if let Some(chord) = desired
            && !already_active
        {
            write(chord, false);
        }
        represented += 1;
    }
    represented
}

impl ExportRecord {
    fn group(&self) -> &'static str {
        match self.shortcut.action {
            PointerAction::QuickTool(_) => "quicktools",
            PointerAction::Modifier(_) => "actions",
            PointerAction::Drag(..) => "drag",
            _ => "wheel",
        }
    }

    fn write(&self, writer: &mut quick_xml::Writer<Vec<u8>>) -> io::Result<()> {
        use crate::prefs::DragValue;
        use quick_xml::events::{BytesStart, Event};
        let (attribute, action) = match self.shortcut.action {
            PointerAction::QuickTool(tool) => ("tool", tool.tool_id()),
            PointerAction::Modifier(action) => ("action", action.details().0),
            PointerAction::Drag(DragValue::BrushSize, _) => ("action", "BrushSize"),
            PointerAction::Drag(DragValue::BrushAngle, _) => ("action", "BrushAngle"),
            PointerAction::Drag(DragValue::Zoom, _) | PointerAction::WheelZoom => {
                ("action", "Zoom")
            }
            PointerAction::WheelHorizontal => ("action", "HScroll"),
            PointerAction::WheelVertical => ("action", "VScroll"),
        };
        let mut key = BytesStart::new("key");
        key.push_attribute((attribute, action));
        let held = crate::prefs::format_binding(
            self.shortcut.modifiers,
            self.shortcut
                .key
                .map_or("", |key| legacy_key_name(key).unwrap_or_else(|| key.name())),
        );
        let held = if self.shortcut.key.is_none() {
            held.trim_end_matches('+')
        } else {
            held.as_str()
        };
        key.push_attribute(("shortcut", held));
        let vector;
        if let PointerAction::Drag(_, motion) = self.shortcut.action {
            vector = format!("{},{}", motion.x, motion.y);
            key.push_attribute(("vector", vector.as_str()));
        }
        if self.removed {
            key.push_attribute(("removed", "true"));
        }
        writer.write_event(Event::Empty(key))
    }
}

fn key_file_export(original: &[u8], bindings: &crate::prefs::Bindings) -> Result<(Vec<u8>, usize)> {
    use crate::prefs::{ActionModifier, DragValue, QuickTool};
    let (commands, imported) = parse_legacy_shortcuts(original)?;
    let mut records = Vec::new();
    let mut represented = 0;
    let mut replace = |matches: fn(PointerAction, PointerAction) -> bool,
                       action: PointerAction,
                       shortcut: Option<PointerShortcut>,
                       default: Option<PointerShortcut>| {
        for old in imported.iter().copied().chain(default) {
            if matches(old.action, action)
                && Some(old) != shortcut
                && !records
                    .iter()
                    .any(|record: &ExportRecord| record.removed && record.shortcut == old)
            {
                records.push(ExportRecord {
                    shortcut: old,
                    removed: true,
                });
            }
        }
        if let Some(shortcut) = shortcut
            && !imported.contains(&shortcut)
        {
            records.push(ExportRecord {
                shortcut,
                removed: false,
            });
        }
    };
    let exact = |left, right| left == right;
    let same_drag = |left, right| matches!((left, right), (PointerAction::Drag(a, _), PointerAction::Drag(b, _)) if a == b);
    for (target, action) in [
        (DragValue::BrushSize, "BrushSize"),
        (DragValue::BrushAngle, "BrushAngle"),
        (DragValue::Zoom, "Zoom"),
    ] {
        let Some(binding) = bindings.get(target.id()) else {
            continue;
        };
        let shortcut = if let Some(binding) = binding {
            let Some((held, axis)) = binding.rsplit_once('+') else {
                continue;
            };
            let vector = match axis {
                "Horizontal" => "4,0",
                "Vertical" => "0,-4",
                _ => continue,
            };
            let Some(shortcut) = pointer_shortcut("drag", action, held, Some(vector)) else {
                continue;
            };
            Some(shortcut)
        } else {
            None
        };
        let default = (target == DragValue::BrushSize)
            .then(|| pointer_shortcut("drag", action, "Ctrl+Alt", Some("4,0")))
            .flatten();
        replace(
            same_drag,
            PointerAction::Drag(target, egui::Vec2::ZERO),
            shortcut,
            default,
        );
        represented += 1;
    }
    for tool in QuickTool::OPTIONS {
        let Some(binding) = bindings.get(tool.binding_id()) else {
            continue;
        };
        let shortcut = binding
            .as_deref()
            .and_then(|text| quick_tool_shortcut(tool, text));
        if binding.is_none() || shortcut.is_some() {
            replace(
                exact,
                PointerAction::QuickTool(tool),
                shortcut,
                quick_tool_shortcut(tool, tool.legacy_default()),
            );
            represented += 1;
        }
    }
    for action in ActionModifier::ALL {
        let (_, _, default) = action.details();
        let Some(binding) = bindings.get(action.binding_id()) else {
            continue;
        };
        let shortcut = binding
            .as_deref()
            .and_then(|text| action_modifier_shortcut(action, text));
        if binding.is_none() || shortcut.is_some() {
            replace(
                exact,
                PointerAction::Modifier(action),
                shortcut,
                action_modifier_shortcut(action, default),
            );
            represented += 1;
        }
    }
    // The v1 wheel record represents both directions with one held chord.
    if let (Some(Some(up)), Some(Some(down))) = (bindings.get("ZoomIn"), bindings.get("ZoomOut"))
        && let (Some(up), Some(down)) =
            (up.strip_suffix("Wheel Up"), down.strip_suffix("Wheel Down"))
        && up == down
        && let Some(shortcut) = pointer_shortcut("wheel", "Zoom", up.trim_end_matches('+'), None)
    {
        replace(exact, PointerAction::WheelZoom, Some(shortcut), None);
        represented += 2;
    }
    let fallback = br#"<keyboard version="1"></keyboard>"#;
    let input = if original.is_empty() {
        fallback
    } else {
        original
    };
    let (mut keyboard, keyboard_count) = command_exports(bindings, &commands);
    let tool_count = export_tool_bindings(bindings, &commands, &mut keyboard);
    Ok((
        write_key_file(input, &records, &keyboard)?,
        bindings.len() - represented - keyboard_count - tool_count,
    ))
}

fn write_key_file(
    input: &[u8],
    records: &[ExportRecord],
    keyboard: &[KeyboardExport],
) -> Result<Vec<u8>> {
    use quick_xml::{
        Reader, Writer,
        events::{BytesEnd, BytesStart, Event},
    };
    let mut xml = Reader::from_reader(input);
    xml.config_mut().expand_empty_elements = true;
    let mut writer = Writer::new(Vec::new());
    let mut depth = 0;
    let mut written = Vec::new();
    let mut root = false;
    let groups = [
        "commands",
        "tools",
        "quicktools",
        "actions",
        "wheel",
        "drag",
    ];
    let write_records = |group, writer: &mut Writer<Vec<u8>>| -> io::Result<()> {
        for record in keyboard.iter().filter(|record| record.group() == group) {
            record.write(writer)?;
        }
        for record in records.iter().filter(|record| record.group() == group) {
            record.write(writer)?;
        }
        Ok(())
    };
    loop {
        let event = xml.read_event()?;
        match &event {
            Event::Start(element) => {
                if depth == 0 {
                    if root
                        || element.name().as_ref() != "keyboard"
                        || element
                            .try_get_attribute("version")?
                            .is_none_or(|v| v.value.as_ref() != "1")
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Expected a version 1 keyboard key file",
                        )
                        .into());
                    }
                    root = true;
                }
                depth += 1;
            }
            Event::End(element) => {
                if depth == 2 {
                    for group in groups {
                        if element.name().as_ref() == group && !written.contains(&group) {
                            write_records(group, &mut writer)?;
                            written.push(group);
                        }
                    }
                } else if depth == 1 {
                    for group in groups {
                        if !written.contains(&group)
                            && (keyboard.iter().any(|record| record.group() == group)
                                || records.iter().any(|record| record.group() == group))
                        {
                            writer.write_event(Event::Start(BytesStart::new(group)))?;
                            write_records(group, &mut writer)?;
                            writer.write_event(Event::End(BytesEnd::new(group)))?;
                        }
                    }
                }
                depth -= 1;
            }
            Event::Eof => break,
            _ => {}
        }
        writer.write_event(event)?;
    }
    if !root || depth != 0 {
        return Err(
            io::Error::new(io::ErrorKind::InvalidData, "Incomplete keyboard key file").into(),
        );
    }
    Ok(writer.into_inner())
}

fn bindings_from_settings(settings: &Value) -> Result<crate::prefs::Bindings> {
    match settings.get("command_shortcuts") {
        Some(value) => Ok(serde_json::from_value(value.clone())?),
        None => Ok(Default::default()),
    }
}

#[cfg(test)]
#[test]
fn missing_and_unknown_new_sprite_profiles_keep_sprites_untagged() {
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join("legacy");
    for settings in [
        json!({}),
        json!({"new_sprite_color_profile": "future-space"}),
    ] {
        write(root.path(), &settings).unwrap();
        let profile = Profile::load_at(root.path().to_owned(), &legacy).unwrap();
        assert_eq!(
            profile.preferences.new_sprite_profile,
            NewSpriteProfile::Unspecified
        );
    }
}

fn merge_preferences(settings: &mut Value, prefs: Preferences) {
    if !settings.is_object() {
        *settings = json!({});
    }
    settings["width"] = json!(prefs.dimensions.0);
    settings["height"] = json!(prefs.dimensions.1);
    settings["new_sprite_color_profile"] = json!(prefs.new_sprite_profile.key());
    settings["zoom"] = json!(prefs.zoom);
    settings["onion"] = json!(prefs.onion);
    settings["range_transforms"] = json!(prefs.range_transforms);
    settings["theme"] = json!(prefs.theme.name());
    settings["timeline_thumbnail_size"] = json!(prefs.timeline.thumbnails.label());
    settings["timeline_thumbnail_overlay"] = json!(prefs.timeline.overlay);
    settings["timeline_first_frame"] = json!(prefs.timeline.first_number);
    settings["playback_once"] = json!(prefs.playback.once);
    settings["playback_all"] = json!(prefs.playback.all);
    settings["playback_rewind"] = json!(prefs.playback.rewind);
    settings["playback_subtags"] = json!(prefs.playback.subtags);
    settings["data_recovery"] = json!(prefs.recovery.enabled);
    settings["data_recovery_period"] = json!(prefs.recovery.period_seconds);
    settings["keep_edited_sprite_data"] = json!(prefs.recovery.keep_edited_sprite_data);
    settings["keep_edited_sprite_data_for"] = json!(prefs.recovery.keep_edited_days);
    settings["keep_closed_sprite_on_memory"] = json!(prefs.recovery.keep_closed_in_memory);
    settings["keep_closed_sprite_on_memory_for"] = json!(prefs.recovery.keep_closed_minutes);
}

fn write(path: &Path, value: &Value) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    pixelee_codecs::atomic_write(&path.join("settings.json"), |file| {
        Ok(file.write_all(&bytes)?)
    })?;
    Ok(())
}

fn paths() -> Option<(PathBuf, PathBuf)> {
    crate::user_dir::profile_dirs()
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(LEGACY_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LEGACY_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "profile file is too large",
        ));
    }
    Ok(bytes)
}

fn read_shortcuts(path: &Path) -> Result<(Vec<Shortcut>, Vec<PointerShortcut>)> {
    match read(path) {
        Ok(bytes) => parse_legacy_shortcuts(&bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => parse_legacy_shortcuts(&[]),
        Err(error) => Err(error.into()),
    }
}

fn parse_legacy_shortcuts(bytes: &[u8]) -> Result<(Vec<Shortcut>, Vec<PointerShortcut>)> {
    use quick_xml::{Reader, events::Event};
    let mut xml = Reader::from_reader(bytes);
    xml.config_mut().expand_empty_elements = true;
    let platform = if cfg!(target_os = "windows") {
        "win"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let mut stack: Vec<String> = Vec::new();
    let mut shortcuts: Vec<Shortcut> = Vec::new();
    let mut pointer_shortcuts = vec![DEFAULT_HAND_SHORTCUT];
    pointer_shortcuts.extend(
        crate::prefs::ActionModifier::ALL
            .into_iter()
            .filter_map(|action| action_modifier_shortcut(action, action.details().2)),
    );
    let mut pending = None;
    let mut params = Vec::new();
    loop {
        match xml.read_event()? {
            Event::Start(element) => {
                let get = |name| -> Result<Option<String>> {
                    element
                        .try_get_attribute(name)?
                        .map(|attribute| {
                            attribute
                                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .map(|value| value.into_owned())
                                .map_err(Into::into)
                        })
                        .transpose()
                };
                let name = element.name();
                match (stack.last().map(String::as_str), name.as_ref()) {
                    (Some("commands" | "tools"), "key") => {
                        let field = if stack.last().is_some_and(|name| name == "commands") {
                            "command"
                        } else {
                            "tool"
                        };
                        let context = match get("context")?.as_deref() {
                            None => Some(ShortcutContext::Any),
                            Some("Normal") => Some(ShortcutContext::Normal),
                            Some("Selection") => Some(ShortcutContext::Selection),
                            _ => None,
                        };
                        if let (Some(action), Some(context), Some(text)) =
                            (get(field)?, context, get(platform)?.or(get("shortcut")?))
                            && let Some((modifiers, key)) = parse_shortcut(&text)
                        {
                            pending = Some(Shortcut {
                                action,
                                modifiers,
                                key,
                                removed: get("removed")?.as_deref() == Some("true"),
                                context,
                            });
                        }
                    }
                    (Some(group @ ("wheel" | "drag" | "quicktools" | "actions")), "key") => {
                        let field = if group == "quicktools" {
                            "tool"
                        } else {
                            "action"
                        };
                        if let (Some(action), Some(text)) =
                            (get(field)?, get(platform)?.or(get("shortcut")?))
                            && let Some(shortcut) =
                                pointer_shortcut(group, &action, &text, get("vector")?.as_deref())
                        {
                            pointer_shortcuts.retain(|current| *current != shortcut);
                            if get("removed")?.as_deref() != Some("true") {
                                pointer_shortcuts.push(shortcut);
                            }
                        }
                    }
                    (Some("key"), "param") if pending.is_some() => {
                        params.push((
                            get("name")?.unwrap_or_default(),
                            get("value")?.unwrap_or_default(),
                        ));
                    }
                    _ => {}
                }
                stack.push(name.as_ref().to_owned());
            }
            Event::End(element) => {
                if element.name().as_ref() == "key" {
                    if let Some(mut shortcut) = pending.take()
                        && let Some(action) = command_with_params(&shortcut.action, &params)
                    {
                        shortcut.action = action.to_owned();
                        shortcuts.retain(|old| {
                            old.action != shortcut.action
                                || old.context != shortcut.context
                                || old.modifiers != shortcut.modifiers
                                || old.key != shortcut.key
                        });
                        shortcuts.push(shortcut);
                    }
                    params.clear();
                }
                stack.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((shortcuts, pointer_shortcuts))
}

fn pointer_shortcut(
    group: &str,
    action: &str,
    text: &str,
    vector: Option<&str>,
) -> Option<PointerShortcut> {
    use crate::prefs::DragValue;
    let action = match (group, action) {
        ("actions", id) => {
            let action = crate::prefs::ActionModifier::ALL
                .into_iter()
                .find(|action| action.details().0 == id)?;
            return action_modifier_shortcut(action, text);
        }
        ("quicktools", id) => {
            let tool = crate::prefs::QuickTool::OPTIONS
                .into_iter()
                .find(|tool| tool.tool_id() == id)?;
            return quick_tool_shortcut(tool, text);
        }
        ("wheel", "Zoom") => PointerAction::WheelZoom,
        ("wheel", "HScroll") => PointerAction::WheelHorizontal,
        ("wheel", "VScroll") => PointerAction::WheelVertical,
        ("drag", "BrushSize" | "BrushAngle" | "Zoom") => {
            let (x, y) = vector?.split_once(',')?;
            let vector = egui::vec2(x.trim().parse().ok()?, y.trim().parse().ok()?);
            if !vector.length_sq().is_finite() || vector.length_sq() < 1.0 {
                return None;
            }
            let target = match action {
                "BrushSize" => DragValue::BrushSize,
                "BrushAngle" => DragValue::BrushAngle,
                _ => DragValue::Zoom,
            };
            PointerAction::Drag(target, vector)
        }
        _ => return None,
    };
    held_key(action, text)
}

pub(crate) fn quick_tool_shortcut(
    tool: crate::prefs::QuickTool,
    text: &str,
) -> Option<PointerShortcut> {
    if text.trim().is_empty() {
        return None;
    }
    held_key(PointerAction::QuickTool(tool), text)
}

pub(crate) const DEFAULT_HAND_SHORTCUT: PointerShortcut = PointerShortcut {
    action: PointerAction::QuickTool(crate::prefs::QuickTool::Hand),
    modifiers: Modifiers::NONE,
    key: Some(Key::Space),
};

pub(crate) fn action_modifier_shortcut(
    action: crate::prefs::ActionModifier,
    text: &str,
) -> Option<PointerShortcut> {
    if text.trim().is_empty() {
        return None;
    }
    let shortcut = held_key(PointerAction::Modifier(action), text)?;
    if action.mouse_button().is_some() && shortcut.key.and_then(legacy_key_name).is_none() {
        return None;
    }
    Some(shortcut)
}

fn held_key(action: PointerAction, text: &str) -> Option<PointerShortcut> {
    let (modifiers, key) = if let Some(modifiers) = parse_modifiers(text.trim()) {
        (modifiers, None)
    } else {
        let (modifiers, key) = parse_shortcut(text)?;
        (modifiers, Some(key))
    };
    Some(PointerShortcut {
        action,
        modifiers,
        key,
    })
}

fn command_with_params<'a>(action: &'a str, params: &[(String, String)]) -> Option<&'a str> {
    if params.is_empty() {
        return match action {
            "TiledMode" => Some("TiledModeNone"),
            "Timeline" | "PaletteEditor" | "AddColor" => None,
            _ => Some(action),
        };
    }
    let [(name, value)] = params else { return None };
    COMMAND_PARAMS
        .iter()
        .find(|&&(_, command, param)| command == action && param == (name, value))
        .map(|&(id, _, _)| id)
}

pub(crate) fn parse_shortcut(text: &str) -> Option<(Modifiers, Key)> {
    let text = text.trim();
    let (prefix, key) = if text == "+" {
        ("", "+")
    } else if let Some(prefix) = text.strip_suffix("++") {
        (prefix, "+")
    } else {
        text.rsplit_once('+').unwrap_or(("", text))
    };
    let name = key.trim();
    let key = match name.to_ascii_lowercase().as_str() {
        "ins" => Key::Insert,
        "del" => Key::Delete,
        "pgup" | "page up" => Key::PageUp,
        "pgdn" | "page down" => Key::PageDown,
        _ => Key::from_name(name).or_else(|| Key::from_name(&name.to_ascii_uppercase()))?,
    };
    Some((parse_modifiers(prefix)?, key))
}

fn parse_modifiers(prefix: &str) -> Option<Modifiers> {
    let mut modifiers = Modifiers::NONE;
    for part in prefix.split('+').filter(|part| !part.is_empty()) {
        let flag = match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Modifiers::CTRL,
            "cmd" | "command" => Modifiers::MAC_CMD,
            "alt" | "option" => Modifiers::ALT,
            "shift" => Modifiers::SHIFT,
            _ => return None,
        };
        modifiers = modifiers.plus(flag);
    }
    Some(modifiers)
}

#[cfg(test)]
#[test]
fn preferences_round_trip_without_losing_unrelated_profile_data() {
    let path = tempfile::tempdir().unwrap();
    let profile = Profile {
        path: path.path().to_owned(),
        preferences: Preferences::default(),
        shortcuts: Vec::new(),
        pointer_shortcuts: Vec::new(),
        bindings: Default::default(),
        legacy: Default::default(),
        tool_dynamics: Value::Null,
        same_dynamics: true,
        session_recorder: Value::Null,
    };
    write(path.path(), &json!({"future_setting": ["retained"]})).unwrap();
    let prefs = Preferences {
        dimensions: (96, 72),
        new_sprite_profile: NewSpriteProfile::LinearSrgb,
        zoom: 4.0,
        onion: true,
        range_transforms: false,
        theme: Theme::Light,
        timeline: crate::timeline::DisplayOptions {
            thumbnails: crate::timeline::ThumbnailSize::Large,
            overlay: true,
            first_number: 12,
        },
        playback: crate::timeline::PlaybackOptions {
            once: true,
            all: true,
            rewind: true,
            subtags: true,
        },
        recovery: pixelee_editor::recovery::RecoveryConfig {
            enabled: false,
            period_seconds: 300,
            keep_edited_sprite_data: false,
            keep_edited_days: 3,
            keep_closed_in_memory: false,
            keep_closed_minutes: 30,
        },
    };
    let bindings = crate::prefs::Bindings::from([
        ("Undo".into(), Some("Ctrl+Z".into())),
        ("Redo".into(), None),
    ]);
    profile.save_preferences(prefs, &bindings).unwrap();
    let legacy = tempfile::tempdir().unwrap();
    let loaded = Profile::load_at(path.path().to_owned(), legacy.path()).unwrap();
    assert_eq!(
        loaded.preferences.new_sprite_profile,
        NewSpriteProfile::LinearSrgb
    );
    assert!(loaded.preferences.timeline == prefs.timeline);
    assert!(loaded.preferences.playback == prefs.playback);
    assert_eq!(loaded.preferences.recovery, prefs.recovery);
    let settings: Value =
        serde_json::from_slice(&read(&path.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["width"], 96);
    assert_eq!(settings["height"], 72);
    assert_eq!(settings["new_sprite_color_profile"], "linear-srgb");
    assert_eq!(settings["zoom"], 4.0);
    assert_eq!(settings["onion"], true);
    assert_eq!(Theme::from_name(settings["theme"].as_str()), Theme::Light);
    assert_eq!(settings["future_setting"], json!(["retained"]));
    assert_eq!(bindings_from_settings(&settings).unwrap(), bindings);
    assert!(bindings_from_settings(&json!({})).unwrap().is_empty());
    let reopened = Profile::load_at(path.path().to_owned(), &path.path().join("legacy")).unwrap();
    assert_eq!(reopened.bindings, bindings);
    assert_eq!(reopened.preferences.dimensions, prefs.dimensions);
    assert_eq!(reopened.preferences.theme, prefs.theme);
    assert!(!reopened.preferences.range_transforms);
}

#[cfg(test)]
#[test]
fn first_launch_imports_existing_profile_and_keeps_later_edits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("pixelee");
    let legacy = root.path().join("libresprite");
    fs::create_dir_all(legacy.join("palettes")).unwrap();
    fs::create_dir_all(legacy.join("scripts")).unwrap();
    fs::write(legacy.join("palettes/colors.gpl"), "GIMP Palette").unwrap();
    fs::write(legacy.join("scripts/example.js"), "// script").unwrap();
    fs::write(
        legacy.join("libresprite.ini"),
        "\u{feff}[new_file]\nwidth=96\nheight=0\n[Onionskin]\nEnabled=true\n[onionskin]\nactive=false",
    ).unwrap();
    fs::write(
        legacy.join("user.aseprite-keys"),
        r#"<keyboard><commands><key command="Undo" shortcut="Ctrl+U" win="Ctrl+Z" mac="Cmd+Z" linux="Ctrl+Z" /></commands></keyboard>"#,
    ).unwrap();

    let profile = Profile::load_at(path.clone(), &legacy).unwrap();
    assert_eq!(profile.preferences.dimensions, (96, 32));
    assert!(!profile.preferences.onion);
    assert_eq!(profile.shortcuts[0].key, Key::Z);
    assert!(path.join("palettes/colors.gpl").is_file());
    assert!(path.join("scripts/example.js").is_file());
    fs::write(legacy.join("libresprite.ini"), "[new_file]\nwidth=64").unwrap();
    assert_eq!(
        Profile::load_at(path, &legacy)
            .unwrap()
            .preferences
            .dimensions,
        (96, 32)
    );
}

#[cfg(test)]
#[test]
fn upgrade_archives_legacy_assets_without_replacing_native_settings_or_recents() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("pixelee");
    let legacy = root.path().join("libresprite");
    fs::create_dir(&path).unwrap();
    fs::create_dir_all(legacy.join("skins/example")).unwrap();
    fs::create_dir_all(legacy.join("files")).unwrap();
    fs::write(legacy.join("skins/example/skin.xml"), "<skin/>").unwrap();
    fs::write(legacy.join("files/document.ini"), "[site]\nframe=3").unwrap();
    fs::write(legacy.join("user.aseprite-brushes"), "<brushes/>").unwrap();
    let sprite = root.path().join("recent.ase");
    fs::write(&sprite, []).unwrap();
    let ini = format!(
        "[new_file]\nwidth=96\n[tool.pencil]\nopacity=100\n[RecentFiles]\nFilename00={}",
        sprite.display(),
    );
    fs::write(legacy.join("libresprite.ini"), &ini).unwrap();
    fs::write(path.join("recent-files.json"), "[]").unwrap();
    let saved = json!({"width": 111, "theme": "Dark", "unknown": ["keep"]});
    write(&path, &saved).unwrap();

    let profile = Profile::load_at(path.clone(), &legacy).unwrap();
    assert_eq!(profile.preferences.dimensions.0, 111);
    assert_eq!(profile.preferences.theme, Theme::Dark);
    let archive = path.join("legacy-libresprite");
    assert_eq!(
        fs::read_to_string(archive.join("libresprite.ini")).unwrap(),
        ini
    );
    assert!(archive.join("skins/example/skin.xml").is_file());
    assert!(archive.join("files/document.ini").is_file());
    assert!(archive.join("user.aseprite-brushes").is_file());
    assert_eq!(
        fs::read_to_string(path.join("recent-files.json")).unwrap(),
        "[]"
    );
    let upgraded: Value =
        serde_json::from_slice(&fs::read(path.join("settings.json")).unwrap()).unwrap();
    assert_eq!(upgraded["unknown"], saved["unknown"]);
    assert_eq!(upgraded["libresprite_profile_imported"], true);
    fs::write(legacy.join("libresprite.ini"), "").unwrap();
    Profile::load_at(path, &legacy).unwrap();
    assert_eq!(
        fs::read_to_string(archive.join("libresprite.ini")).unwrap(),
        ini
    );
}

#[cfg(test)]
#[test]
fn imported_shortcuts_keep_context_and_exact_command_parameters() {
    let xml = br#"<keyboard>
        <commands>
          <key command="TiledMode" context="Selection" shortcut="alt+t"><param name="axis" value="x" /></key>
          <key command="Zoom" shortcut="Ctrl++"><param name="action" value="in" /></key>
          <key command="Zoom" shortcut="Ctrl+5"><param name="percentage" value="1600" /></key>
          <key command="Undo" shortcut="Ctrl+Z" context="Normal" removed="true" />
        </commands>
        <tools><key tool="eraser" shortcut="e" /></tools>
        <quicktools><key tool="eraser" shortcut="x" /></quicktools>
        <actions><key action="AddSelection" shortcut="Shift" /></actions>
      </keyboard>"#;
    let (keys, _) = parse_legacy_shortcuts(xml).unwrap();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[0].action, "TiledModeX");
    assert!(keys[0].context.applies(true));
    assert!(!keys[0].context.applies(false));
    assert_eq!(keys[1].action, "ZoomIn");
    assert_eq!(keys[1].key, Key::Plus);
    assert!(keys[2].removed);
    assert!(keys[2].context.applies(false));
    assert!(!keys[2].context.applies(true));
    assert_eq!(keys[3].key, Key::E);
    assert_eq!(keys[3].action, "eraser");
}

#[cfg(test)]
#[test]
fn key_file_schema_imports_pointer_sections_and_removal() {
    let bytes = br#"<keyboard version="1">
      <wheel>
        <key action="Zoom" shortcut="Ctrl"/>
        <key action="Zoom" shortcut="Ctrl" removed="true"/>
        <key action="VScroll" shortcut=""/>
        <key action="HScroll" shortcut="Shift"/>
      </wheel>
      <drag>
        <key action="BrushSize" vector="-8,0" shortcut="Alt"/>
        <key action="Zoom" vector="4,-4" shortcut="Ctrl+Space"/>
        <key action="BrushAngle" vector="0,0" shortcut="Shift"/>
      </drag>
      <quicktools><key tool="eyedropper" shortcut="Alt+E"/></quicktools>
    </keyboard>"#;
    let (keys, pointer) = parse_legacy_shortcuts(bytes).unwrap();
    assert!(keys.is_empty());
    assert_eq!(
        pointer
            .into_iter()
            .filter(|s| !matches!(s.action, PointerAction::Modifier(_)))
            .collect::<Vec<_>>(),
        [
            DEFAULT_HAND_SHORTCUT,
            PointerShortcut {
                action: PointerAction::WheelVertical,
                modifiers: Modifiers::NONE,
                key: None
            },
            PointerShortcut {
                action: PointerAction::WheelHorizontal,
                modifiers: Modifiers::SHIFT,
                key: None
            },
            PointerShortcut {
                action: PointerAction::Drag(
                    crate::prefs::DragValue::BrushSize,
                    egui::vec2(-8.0, 0.0)
                ),
                modifiers: Modifiers::ALT,
                key: None
            },
            PointerShortcut {
                action: PointerAction::Drag(crate::prefs::DragValue::Zoom, egui::vec2(4.0, -4.0)),
                modifiers: Modifiers::CTRL,
                key: Some(Key::Space)
            },
            PointerShortcut {
                action: PointerAction::QuickTool(crate::prefs::QuickTool::Eyedropper),
                modifiers: Modifiers::ALT,
                key: Some(Key::E)
            },
        ]
    );
}

#[cfg(test)]
#[test]
fn key_file_export_round_trips_pointer_overrides_and_preserves_other_records() {
    use crate::prefs::{DragValue, QuickTool};
    let original = br#"<keyboard version="1">
      <commands><key command="SaveFile" shortcut="F7"/></commands>
      <actions><key action="CopySelection" context="TranslatingSelection" shortcut="Ctrl"/></actions>
      <wheel><key action="VScroll" shortcut=""/></wheel>
      <quicktools>
        <key tool="eyedropper" shortcut="Shift+E"/>
        <key tool="move" shortcut="Ctrl" mac="Cmd"/>
      </quicktools>
      <drag><key action="BrushSize" vector="8,0" shortcut="Alt+Shift"/></drag>
    </keyboard>"#;
    let bindings = crate::prefs::Bindings::from([
        (
            DragValue::BrushSize.id().into(),
            Some("Ctrl+Alt+Vertical".into()),
        ),
        (QuickTool::Eyedropper.binding_id().into(), None),
        (QuickTool::Move.binding_id().into(), Some("Shift+V".into())),
        ("ZoomIn".into(), Some("Alt+Wheel Up".into())),
        ("ZoomOut".into(), Some("Alt+Wheel Down".into())),
        ("ShowGrid".into(), Some("Mouse X1".into())),
    ]);
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 1);
    let text = std::str::from_utf8(&xml).unwrap();
    assert!(text.contains("TranslatingSelection"));
    assert_eq!(text.matches("<wheel>").count(), 1);
    let (keys, pointer) = parse_legacy_shortcuts(&xml).unwrap();
    assert_eq!(keys[0].key, Key::F7);
    assert!(
        pointer
            .iter()
            .all(|binding| binding.action != PointerAction::QuickTool(QuickTool::Eyedropper))
    );
    assert!(pointer.contains(&quick_tool_shortcut(QuickTool::Move, "Shift+V").unwrap()));
    assert!(!pointer.contains(
        &quick_tool_shortcut(QuickTool::Move, QuickTool::Move.legacy_default()).unwrap()
    ));
    assert!(pointer.contains(&pointer_shortcut("wheel", "Zoom", "Alt", None).unwrap()));
    assert!(pointer.contains(&pointer_shortcut("wheel", "VScroll", "", None).unwrap()));
    let drags: Vec<_> = pointer
        .iter()
        .filter(|item| matches!(item.action, PointerAction::Drag(..)))
        .collect();
    assert_eq!(
        drags,
        [&pointer_shortcut("drag", "BrushSize", "Ctrl+Alt", Some("0,-4")).unwrap()]
    );
}

#[cfg(test)]
#[test]
fn key_file_export_creates_sections_and_checks_version() {
    let bindings = crate::prefs::Bindings::from([(
        crate::prefs::QuickTool::Eyedropper.binding_id().into(),
        Some("Alt".into()),
    )]);
    let (xml, omitted) = key_file_export(&[], &bindings).unwrap();
    assert_eq!(omitted, 0);
    let (_, pointer) = parse_legacy_shortcuts(&xml).unwrap();
    assert_eq!(
        pointer
            .into_iter()
            .filter(|s| !matches!(s.action, PointerAction::Modifier(_)))
            .collect::<Vec<_>>(),
        [
            DEFAULT_HAND_SHORTCUT,
            pointer_shortcut("quicktools", "eyedropper", "Alt", None).unwrap()
        ]
    );
    assert!(key_file_export(br#"<keyboard version="2"/>"#, &bindings).is_err());
    assert!(key_file_export(br#"<keyboard version="1"><wheel>"#, &bindings).is_err());
}

#[cfg(test)]
#[test]
fn key_file_export_replaces_keyboard_commands_and_preserves_other_bindings() {
    let original = br#"<keyboard version="1"><commands>
      <key command="SaveFile" shortcut="F7"/>
      <key command="SaveFile" shortcut="F8" context="Selection"/>
      <key command="Copy" shortcut="Alt+Ins"/>
      <key command="Cut" shortcut="Shift+Del"/>
      <key command="Zoom" shortcut="F9"><param name="action" value="in"/></key>
      <key command="Unknown" shortcut="F10"/>
    </commands></keyboard>"#;
    let bindings = crate::prefs::Bindings::from([
        ("SaveFile".into(), Some("Alt+ArrowUp".into())),
        ("Copy".into(), None),
        ("ZoomIn".into(), Some("Ctrl+PgUp".into())),
        ("NewFile".into(), Some("F24".into())),
    ]);
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 1);
    let text = std::str::from_utf8(&xml).unwrap();
    assert_eq!(text.matches("<commands>").count(), 1);
    assert!(
        text.contains(
            r#"<key command="Zoom" shortcut="Ctrl+PgUp"><param name="action" value="in"/>"#
        )
    );
    let (keys, _) = parse_legacy_shortcuts(&xml).unwrap();
    let key = |action: &str, chord: &str, context: ShortcutContext| {
        let (modifiers, key) = parse_shortcut(chord).unwrap();
        keys.iter()
            .find(|s| {
                s.action == action
                    && s.context == context
                    && s.key == key
                    && s.modifiers == modifiers
            })
            .map(|s| s.removed)
    };
    use ShortcutContext::{Any, Selection};
    let primary = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    assert_eq!(key("SaveFile", &format!("{primary}+S"), Any), Some(true));
    assert_eq!(key("SaveFile", "F7", Any), Some(true));
    assert_eq!(key("SaveFile", "F8", Selection), Some(true));
    assert_eq!(key("SaveFile", "Alt+Up", Any), Some(false));
    assert_eq!(key("Copy", &format!("{primary}+C"), Any), Some(true));
    assert_eq!(key("Copy", &format!("{primary}+Ins"), Any), Some(true));
    assert_eq!(key("Copy", "Alt+Ins", Any), Some(true));
    assert_eq!(key("ZoomIn", "F9", Any), Some(true));
    assert_eq!(key("ZoomIn", "Ctrl+PageUp", Any), Some(false));
    assert_eq!(key("Cut", "Shift+Delete", Any), Some(false));
    assert_eq!(key("Unknown", "F10", Any), Some(false));
    assert!(
        keys.iter()
            .filter(|s| s.action == "Copy")
            .all(|s| s.removed)
    );
}

#[cfg(test)]
#[test]
fn key_file_export_creates_keyboard_group_and_keeps_latest_override() {
    let bindings = crate::prefs::Bindings::from([("SaveFileAs".into(), Some("F7".into()))]);
    let (xml, omitted) = key_file_export(&[], &bindings).unwrap();
    assert_eq!(omitted, 0);
    let (keys, _) = parse_legacy_shortcuts(&xml).unwrap();
    assert!(
        keys.iter()
            .any(|s| s.action == "SaveFileAs" && s.key == Key::F7 && !s.removed)
    );
    let (keys, _) = parse_legacy_shortcuts(
        br#"<keyboard version="1"><commands>
      <key command="SaveFile" shortcut="F7" removed="true"/>
      <key command="SaveFile" shortcut="F7"/>
    </commands></keyboard>"#,
    )
    .unwrap();
    assert_eq!(keys.len(), 1);
    assert!(!keys[0].removed);
}

#[cfg(test)]
#[test]
fn command_export_keeps_legacy_contexts_parameters_and_extra_defaults() {
    use ShortcutContext::{Any, Normal, Selection};
    let original = br#"<keyboard version="1"><commands>
      <key command="GotoNextLayer" shortcut="F4" context="Normal"/>
      <key command="Timeline" shortcut="F5"><param name="switch" value="true"/></key>
      <key command="Timeline" shortcut="F6"><param name="close" value="true"/></key>
      <key command="TiledMode" shortcut="F7"/>
      <key command="TiledMode" shortcut="F8"><param name="axis" value="none"/></key>
      <key command="TiledMode" shortcut="F9"><param name="axis" value="x"/></key>
    </commands></keyboard>"#;
    let bindings = crate::prefs::Bindings::from([
        ("Options".into(), None),
        ("GotoPreviousLayer".into(), None),
        ("GotoNextTab".into(), Some("F2".into())),
        (
            crate::prefs::selection_binding_id("GotoNextLayer"),
            Some("F3".into()),
        ),
        ("Timeline".into(), None),
        ("PaletteEditor".into(), Some("F10".into())),
        ("TiledModeNone".into(), None),
        ("AddColor".into(), Some("F11".into())),
        ("RunScript".into(), Some("F12".into())),
    ]);
    let (bytes, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 1);
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(
        text.contains(r#"<key command="Timeline" shortcut="F6"><param name="close" value="true""#)
    );
    assert!(text.contains(
        r#"<key command="PaletteEditor" shortcut="F10"><param name="switch" value="true"/>"#
    ));
    assert!(text.contains(r#"<key command="TiledMode" shortcut="F7" removed="true"/>"#));
    assert!(text.contains(
        r#"<key command="TiledMode" shortcut="F8" removed="true"><param name="axis" value="none"/>"#
    ));

    let (keys, _) = parse_legacy_shortcuts(&bytes).unwrap();
    let record = |action: &str, chord: &str, context| {
        let (modifiers, key) = parse_shortcut(chord).unwrap();
        keys.iter()
            .find(|s| {
                s.action == action
                    && s.key == key
                    && s.modifiers == modifiers
                    && s.context == context
            })
            .map(|s| s.removed)
    };
    assert_eq!(
        record(
            "Options",
            if cfg!(target_os = "macos") {
                "Cmd+,"
            } else {
                "Ctrl+K"
            },
            Any
        ),
        Some(true)
    );
    assert_eq!(record("GotoPreviousLayer", "Down", Normal), Some(true));
    assert_eq!(record("GotoNextLayer", "Up", Normal), Some(false));
    assert_eq!(record("GotoNextLayer", "F4", Normal), Some(false));
    assert_eq!(record("GotoNextLayer", "F3", Selection), Some(false));
    assert_eq!(record("GotoNextTab", "Ctrl+PgDn", Any), Some(true));
    assert_eq!(record("GotoNextTab", "F2", Any), Some(false));
    assert_eq!(record("Timeline", "Tab", Any), Some(true));
    assert_eq!(record("Timeline", "F5", Any), Some(true));
    assert_eq!(record("Timeline", "F6", Any), None);
    assert!(
        text.contains(
            r#"<key command="AddColor" shortcut="F11"><param name="source" value="fg"/>"#
        )
    );
    assert_eq!(record("AddColor", "F11", Any), Some(false));
    assert_eq!(record("RunScript", "F12", Any), None);
    assert_eq!(record("TiledModeNone", "F7", Any), Some(true));
    assert_eq!(record("TiledModeNone", "F8", Any), Some(true));
    assert_eq!(record("TiledModeX", "F9", Any), Some(false));
}

#[test]
fn selection_key_file_export_preserves_normal_fallbacks() {
    // LibreSprite v1 stores command contexts separately, as in data/gui.xml.
    let original = br#"<keyboard version="1"><commands>
      <key command="SaveFile" shortcut="F7"/>
      <key command="SaveFile" shortcut="F8" context="Selection"/>
      <key command="SaveFile" shortcut="F9" context="Normal"/>
      <key command="Copy" shortcut="F10"/>
      <key command="Copy" shortcut="F11" context="Selection"/>
      <key command="Undo" shortcut="F6"/>
      <key command="Undo" shortcut="F6" removed="true"/>
    </commands></keyboard>"#;
    let selection_id = crate::prefs::selection_binding_id;
    let bindings = crate::prefs::Bindings::from([
        (selection_id("SaveFile"), Some("F12".into())),
        ("Copy".into(), Some("Alt+C".into())),
        (selection_id("Copy"), None),
        (selection_id("Undo"), Some("F7".into())),
        (selection_id("Redo"), Some("Mouse X2".into())),
        (selection_id("Cut"), Some("F10".into())),
        ("Cut".into(), Some("Mouse X1".into())),
    ]);
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 3);
    let (keys, _) = parse_legacy_shortcuts(&xml).unwrap();
    let active = |action: &str, context| {
        keys.iter()
            .filter(|s| s.action == action && s.context == context && !s.removed)
            .map(|s| s.key)
            .collect::<Vec<_>>()
    };
    use ShortcutContext::{Any, Normal, Selection};
    assert!(active("SaveFile", Any).is_empty());
    assert_eq!(active("SaveFile", Normal), [Key::F9, Key::F7, Key::S]);
    assert_eq!(active("SaveFile", Selection), [Key::F12]);
    assert!(active("Copy", Any).is_empty());
    assert_eq!(active("Copy", Normal), [Key::C]);
    assert!(active("Copy", Selection).is_empty());
    assert!(!active("Undo", Normal).contains(&Key::F6));
    assert_eq!(active("Undo", Selection), [Key::F7]);
    assert!(keys.iter().all(|s| s.action != "Redo" && s.action != "Cut"));
    assert!(
        keys.iter().any(|s| {
            s.action == "SaveFile" && s.context == Any && s.key == Key::S && s.removed
        })
    );
}

#[cfg(test)]
#[test]
fn tool_key_file_export_keeps_tools_separate_from_commands_and_quick_tools() {
    let original = br#"<keyboard version="1">
      <commands><key command="SaveFile" shortcut="F8"/></commands>
      <tools>
        <key tool="pencil" shortcut="F9"/>
        <key tool="ellipse" shortcut="Shift+U"/>
        <key tool="filled_ellipse" shortcut="Shift+U"/>
      </tools>
      <quicktools><key tool="eyedropper" shortcut="Alt"/></quicktools>
    </keyboard>"#;
    let bindings = crate::prefs::Bindings::from([
        ("pencil".into(), Some("F10".into())),
        ("ellipse".into(), None),
        ("eyedropper".into(), Some("Ctrl+I".into())),
        ("eraser".into(), Some("Mouse X1".into())),
    ]);
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 1);
    assert_eq!(
        std::str::from_utf8(&xml)
            .unwrap()
            .matches("<tools>")
            .count(),
        1
    );
    let (keys, pointer) = parse_legacy_shortcuts(&xml).unwrap();
    let key = |tool: &str, chord: &str| {
        let (modifiers, key) = parse_shortcut(chord).unwrap();
        keys.iter()
            .find(|s| s.action == tool && s.modifiers == modifiers && s.key == key)
            .map(|s| s.removed)
    };
    assert_eq!(key("pencil", "B"), Some(true));
    assert_eq!(key("pencil", "F9"), Some(true));
    assert_eq!(key("pencil", "F10"), Some(false));
    assert_eq!(key("eyedropper", "I"), Some(true));
    assert_eq!(key("eyedropper", "Ctrl+I"), Some(false));
    assert_eq!(key("ellipse", "Shift+U"), Some(true));
    assert_eq!(key("filled_ellipse", "Shift+U"), Some(false));
    assert_eq!(key("SaveFile", "F8"), Some(false));
    assert_eq!(
        pointer
            .into_iter()
            .filter(|s| !matches!(s.action, PointerAction::Modifier(_)))
            .collect::<Vec<_>>(),
        [
            DEFAULT_HAND_SHORTCUT,
            pointer_shortcut("quicktools", "eyedropper", "Alt", None).unwrap()
        ]
    );

    let bindings = crate::prefs::Bindings::from([("blur".into(), Some("R".into()))]);
    let (xml, omitted) = key_file_export(&[], &bindings).unwrap();
    assert_eq!(omitted, 0);
    assert!(parse_legacy_shortcuts(&xml).unwrap().0.is_empty());

    let bindings = crate::prefs::Bindings::from([("eraser".into(), Some("F2".into()))]);
    let (xml, omitted) = key_file_export(&[], &bindings).unwrap();
    assert_eq!(omitted, 0);
    assert!(std::str::from_utf8(&xml).unwrap().contains(r#"<tools>"#));
}

#[cfg(test)]
#[test]
fn hand_shortcut_export_replaces_or_removes_the_default_space() {
    use crate::prefs::QuickTool::Hand;
    let original = br#"<keyboard version="1">
      <quicktools><key tool="hand" shortcut="F7"/></quicktools>
    </keyboard>"#;
    let mut bindings =
        crate::prefs::Bindings::from([(Hand.binding_id().into(), Some("F6".into()))]);
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 0);
    let hand = |bytes: &[u8]| {
        parse_legacy_shortcuts(bytes)
            .unwrap()
            .1
            .into_iter()
            .filter(|s| s.action == PointerAction::QuickTool(Hand))
            .collect::<Vec<_>>()
    };
    assert_eq!(hand(&xml), [quick_tool_shortcut(Hand, "F6").unwrap()]);
    bindings.insert(Hand.binding_id().into(), None);
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 0);
    assert!(hand(&xml).is_empty());
}

#[cfg(test)]
#[test]
fn action_key_file_replaces_and_disables_recognized_modifiers() {
    use crate::prefs::ActionModifier::{AngleSnap, AutoSelectLayer, LockAxis, SnapToGrid};
    let original = br#"<keyboard version="1"><actions>
        <key action="LockAxis" shortcut="Shift" removed="true"/>
        <key action="LockAxis" shortcut="F7"/>
        <key action="MoveOrigin" shortcut="Space"/>
      <key action="SnapToGrid" shortcut="Alt" removed="true"/>
    </actions></keyboard>"#;
    let mut bindings = crate::prefs::Bindings::from([
        (LockAxis.details().0.into(), Some("Ctrl+F6".into())),
        (AngleSnap.details().0.into(), None),
        (SnapToGrid.binding_id().into(), Some("F6".into())),
        (AutoSelectLayer.binding_id().into(), Some("Alt".into())),
    ]);
    let origin = crate::prefs::ActionModifier::MoveOrigin;
    bindings.insert(origin.binding_id().into(), Some("F8".into()));
    let straight = crate::prefs::ActionModifier::StraightLine;
    bindings.insert(straight.binding_id().into(), Some("Alt".into()));
    let left = crate::prefs::ActionModifier::LeftMouseButton;
    let right = crate::prefs::ActionModifier::RightMouseButton;
    bindings.insert(left.binding_id().into(), Some("Ctrl+ArrowUp".into()));
    bindings.insert(right.binding_id().into(), Some("F8".into()));
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 0);
    let text = std::str::from_utf8(&xml).unwrap();
    assert!(text.contains(r#"action="MoveOrigin" shortcut="Space" removed="true""#));
    assert!(text.contains(r#"action="MoveOrigin" shortcut="F8""#));
    assert!(text.contains(r#"action="StraightLineFromLastPoint" shortcut="Shift" removed="true""#));
    assert_eq!(text.matches("<actions>").count(), 1);
    let actions = |bytes: &[u8], action| {
        parse_legacy_shortcuts(bytes)
            .unwrap()
            .1
            .into_iter()
            .filter(|s| s.action == PointerAction::Modifier(action))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        actions(&xml, LockAxis),
        [action_modifier_shortcut(LockAxis, "Ctrl+F6").unwrap()]
    );
    assert!(actions(&xml, AngleSnap).is_empty());
    assert_eq!(
        actions(&xml, left),
        [action_modifier_shortcut(left, "Ctrl+Up").unwrap()]
    );
    assert_eq!(
        actions(&xml, right),
        [action_modifier_shortcut(right, "F8").unwrap()]
    );
    assert_eq!(
        actions(&xml, straight),
        [action_modifier_shortcut(straight, "Alt").unwrap()]
    );
    assert_eq!(
        actions(&xml, AutoSelectLayer),
        [action_modifier_shortcut(AutoSelectLayer, "Alt").unwrap()]
    );
    assert_ne!(SnapToGrid.binding_id(), SnapToGrid.details().0);
    assert_eq!(
        actions(&xml, SnapToGrid),
        [action_modifier_shortcut(SnapToGrid, "F6").unwrap()]
    );
    bindings.insert(LockAxis.details().0.into(), Some("Mouse X1".into()));
    let (xml, omitted) = key_file_export(original, &bindings).unwrap();
    assert_eq!(omitted, 1);
    assert_eq!(
        actions(&xml, LockAxis),
        [action_modifier_shortcut(LockAxis, "F7").unwrap()]
    );
}

#[cfg(test)]
#[test]
fn dynamics_json_round_trips_and_falls_back_to_defaults() {
    let mut dynamics = Dynamics::default();
    dynamics.set_stabilizer(true);
    dynamics.set_stabilizer_distance(20);
    dynamics.set_size(DynamicsSource::Pressure);
    dynamics.set_angle(DynamicsSource::Velocity);
    dynamics.set_gradient(DynamicsSource::Pressure);
    dynamics.set_pressure_threshold(Threshold::new(0.25, 0.5));
    dynamics.set_velocity_threshold(Threshold::new(0.125, 0.75));
    dynamics.set_min_size(3);
    dynamics.set_min_angle(-45);
    let saved = dynamics_to_json(&dynamics);
    assert_eq!(saved["size"], "pressure");
    assert_eq!(saved["angle"], "velocity");
    assert_eq!(saved["stabilizer_distance"], 20);
    assert_eq!(dynamics_from_json(&saved), dynamics);
    assert_eq!(dynamics_from_json(&json!({})), Dynamics::default());
    let off = dynamics_from_json(&json!({"size": "off", "angle": "tilt"}));
    assert_eq!(
        (off.size(), off.angle()),
        (DynamicsSource::Off, DynamicsSource::Off)
    );

    let odd = dynamics_from_json(&json!({
        "stabilizer": "yes",
        "stabilizer_distance": 100000,
        "min_size": 0,
        "min_angle": -999,
        "pressure_threshold": [0.5, "high"],
        "velocity_threshold": [0.75, 0.25],
    }));
    assert!(!odd.stabilizer());
    assert_eq!(odd.stabilizer_distance(), 64);
    assert_eq!((odd.min_size(), odd.min_angle()), (1, -180));
    assert_eq!(odd.pressure_threshold(), Threshold::default());
    assert_eq!(odd.velocity_threshold(), Threshold::new(0.25, 0.75));
    let large = dynamics_from_json(&json!({"min_size": 70000, "min_angle": 999}));
    assert_eq!((large.min_size(), large.min_angle()), (256, 180));
    // A value past the i32 range is clamped, not wrapped.
    let huge = dynamics_from_json(&json!({"min_angle": 4_294_967_116_i64}));
    assert_eq!(huge.min_angle(), 180);
}
