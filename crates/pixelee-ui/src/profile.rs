// SPDX-License-Identifier: GPL-2.0-only

use crate::{
    Result,
    prefs::{Preferences, Theme},
};
use egui::{Key, Modifiers};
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PointerAction {
    Eyedropper,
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
        modifiers.matches_exact(self.modifiers) && self.key.is_none_or(|key| input.key_down(key))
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
            bindings: bindings_from_settings(&settings)?,
            shortcuts,
            pointer_shortcuts,
            path,
            legacy,
            preferences: Preferences {
                theme: Theme::from_name(settings["theme"].as_str()),
                dimensions: (read_dimension("width"), read_dimension("height")),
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

fn bindings_from_settings(settings: &Value) -> Result<crate::prefs::Bindings> {
    match settings.get("command_shortcuts") {
        Some(value) => Ok(serde_json::from_value(value.clone())?),
        None => Ok(Default::default()),
    }
}

fn merge_preferences(settings: &mut Value, prefs: Preferences) {
    if !settings.is_object() {
        *settings = json!({});
    }
    settings["width"] = json!(prefs.dimensions.0);
    settings["height"] = json!(prefs.dimensions.1);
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
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((Vec::new(), Vec::new())),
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
    let mut shortcuts = Vec::new();
    let mut pointer_shortcuts = Vec::new();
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
                    (Some(group @ ("wheel" | "drag" | "quicktools")), "key") => {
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
        ("quicktools", "eyedropper") => PointerAction::Eyedropper,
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
        return Some(action);
    }
    let [(name, value)] = params else { return None };
    match (action, name.as_str(), value.as_str()) {
        ("TiledMode", "axis", "none") => Some("TiledModeNone"),
        ("TiledMode", "axis", "both") => Some("TiledMode"),
        ("TiledMode", "axis", "x") => Some("TiledModeX"),
        ("TiledMode", "axis", "y") => Some("TiledModeY"),
        ("Zoom", "action", "in") => Some("ZoomIn"),
        ("Zoom", "action", "out") => Some("ZoomOut"),
        ("Zoom", "percentage", "100") => Some("Zoom100"),
        _ => None,
    }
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
    let key =
        Key::from_name(key.trim()).or_else(|| Key::from_name(&key.trim().to_ascii_uppercase()))?;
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
    };
    write(path.path(), &json!({"future_setting": ["retained"]})).unwrap();
    let prefs = Preferences {
        dimensions: (96, 72),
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
    assert!(loaded.preferences.timeline == prefs.timeline);
    assert!(loaded.preferences.playback == prefs.playback);
    assert_eq!(loaded.preferences.recovery, prefs.recovery);
    let settings: Value =
        serde_json::from_slice(&read(&path.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["width"], 96);
    assert_eq!(settings["height"], 72);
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
        pointer,
        [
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
                action: PointerAction::Eyedropper,
                modifiers: Modifiers::ALT,
                key: Some(Key::E)
            },
        ]
    );
}
