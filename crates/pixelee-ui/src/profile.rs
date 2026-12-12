// SPDX-License-Identifier: GPL-2.0-only

use crate::{
    Result,
    prefs::{Preferences, Theme},
};
use egui::{Key, Modifiers};
use serde_json::{Value, json};
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const LEGACY_LIMIT: u64 = 8 * 1024 * 1024;

pub struct Profile {
    pub path: PathBuf,
    pub(crate) preferences: Preferences,
    pub shortcuts: Vec<Shortcut>,
    pub(crate) bindings: crate::prefs::Bindings,
}

pub struct Shortcut {
    pub action: String,
    pub modifiers: Modifiers,
    pub key: Key,
    pub removed: bool,
}

impl Profile {
    pub fn load() -> Result<Option<Self>> {
        let Some((path, legacy)) = paths() else {
            return Ok(None);
        };
        Self::load_at(path, &legacy).map(Some)
    }

    fn load_at(path: PathBuf, legacy: &Path) -> Result<Self> {
        let config_path = path.join("settings.json");
        let settings = match read(&config_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&path)?;
                let mut prefs = Preferences::default();
                if legacy.is_dir() {
                    for (directory, extensions) in [
                        ("palettes", &["ase", "aseprite", "gpl", "pal", "png"][..]),
                        ("scripts", &["js"][..]),
                    ] {
                        copy_directory(
                            &legacy.join(directory),
                            &path.join(directory),
                            extensions,
                            0,
                        )?;
                    }
                    copy_if_missing(
                        &legacy.join("user.aseprite-keys"),
                        &path.join("user.aseprite-keys"),
                    )?;
                    prefs = legacy_preferences(&legacy.join("libresprite.ini"));
                }
                let mut value = json!({});
                merge_preferences(&mut value, prefs);
                write(&path, &value)?;
                value
            }
            Err(error) => return Err(error.into()),
        };
        let read_dimension = |name: &str| {
            settings[name]
                .as_u64()
                .and_then(|value| u16::try_from(value).ok())
                .filter(|value| (1..=2048).contains(value))
                .unwrap_or(32)
        };
        Ok(Self {
            bindings: bindings_from_settings(&settings)?,
            shortcuts: read_shortcuts(&path.join("user.aseprite-keys"))?,
            path,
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
            },
        })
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
}

fn write(path: &Path, value: &Value) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    pixelee_codecs::atomic_write(&path.join("settings.json"), |file| {
        Ok(file.write_all(&bytes)?)
    })?;
    Ok(())
}

fn paths() -> Option<(PathBuf, PathBuf)> {
    if cfg!(target_os = "windows") {
        let root = env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)?;
        Some((root.join("Pixelee Studio"), root.join("LibreSprite")))
    } else if cfg!(target_os = "macos") {
        let root = home()?.join("Library").join("Application Support");
        Some((root.join("Pixelee Studio"), root.join("LibreSprite")))
    } else {
        let root = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home().map(|path| path.join(".config")))?;
        Some((root.join("pixelee-studio"), root.join("libresprite")))
    }
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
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

fn copy_if_missing(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(source) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || metadata.len() > LEGACY_LIMIT {
        return Ok(());
    }
    let bytes = read(source)?;
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error),
    };
    if let Err(error) = file.write_all(&bytes) {
        drop(file);
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(())
}

fn copy_directory(
    source: &Path,
    destination: &Path,
    extensions: &[&str],
    depth: usize,
) -> io::Result<()> {
    if depth > 10 {
        return Ok(());
    }
    let metadata = match fs::symlink_metadata(source) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_directory(&entry.path(), &destination, extensions, depth + 1)?;
        } else if entry
            .path()
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| extensions.contains(&ext))
        {
            copy_if_missing(&entry.path(), &destination)?;
        }
    }
    Ok(())
}

fn legacy_preferences(path: &Path) -> Preferences {
    let text = read(path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let mut prefs = Preferences::default();
    let mut section = "";
    let mut legacy_onion = None;
    let mut onion = None;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        {
            section = name.trim();
        } else if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            if section == "new_file"
                && let Ok(value) = value.parse::<u16>()
                && (1..=2048).contains(&value)
            {
                match key {
                    "width" => prefs.dimensions.0 = value,
                    "height" => prefs.dimensions.1 = value,
                    _ => {}
                }
            }
            let enabled = match value.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Some(true),
                "false" | "no" | "off" | "0" => Some(false),
                _ => None,
            };
            match (section, key) {
                ("onionskin", "active") => onion = enabled,
                ("Onionskin", "Enabled") => legacy_onion = enabled,
                _ => {}
            }
        }
    }
    prefs.onion = onion.or(legacy_onion).unwrap_or(prefs.onion);
    prefs
}

fn read_shortcuts(path: &Path) -> Result<Vec<Shortcut>> {
    use quick_xml::{Reader, events::Event};
    let bytes = match read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut xml = Reader::from_reader(bytes.as_slice());
    let mut shortcuts = Vec::new();
    loop {
        match xml.read_event()? {
            Event::Start(element) | Event::Empty(element) if element.name().as_ref() == "key" => {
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
                if get("context")?.is_some_and(|name| name != "Normal") {
                    continue;
                }
                let action = get("command")?.or(get("tool")?);
                let platform = if cfg!(target_os = "windows") {
                    "win"
                } else if cfg!(target_os = "macos") {
                    "mac"
                } else {
                    "linux"
                };
                let shortcut = get(platform)?.or(get("shortcut")?);
                if let (Some(action), Some(shortcut)) = (action, shortcut)
                    && let Some((modifiers, key)) = parse_shortcut(&shortcut)
                {
                    shortcuts.push(Shortcut {
                        action,
                        modifiers,
                        key,
                        removed: get("removed")?.as_deref() == Some("true"),
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(shortcuts)
}

pub(crate) fn parse_shortcut(text: &str) -> Option<(Modifiers, Key)> {
    let mut parts = text.split('+').map(str::trim).peekable();
    let mut modifiers = Modifiers::NONE;
    while let Some(part) = parts.next() {
        if let Some(key) = Key::from_name(part)
            && parts.peek().is_none()
        {
            return Some((modifiers, key));
        }
        let flag = match part {
            "Ctrl" | "Control" => Modifiers::CTRL,
            "Cmd" | "Command" => Modifiers::MAC_CMD,
            "Alt" | "Option" => Modifiers::ALT,
            "Shift" => Modifiers::SHIFT,
            _ => return None,
        };
        modifiers = modifiers.plus(flag);
    }
    None
}

#[cfg(test)]
#[test]
fn preferences_round_trip_without_losing_unrelated_profile_data() {
    let path = tempfile::tempdir().unwrap();
    let profile = Profile {
        path: path.path().to_owned(),
        preferences: Preferences::default(),
        shortcuts: Vec::new(),
        bindings: Default::default(),
    };
    write(path.path(), &json!({"future_setting": ["retained"]})).unwrap();
    let prefs = Preferences {
        dimensions: (96, 72),
        zoom: 4.0,
        onion: true,
        range_transforms: false,
        theme: Theme::Light,
    };
    let bindings = crate::prefs::Bindings::from([
        ("Undo".into(), Some("Ctrl+Z".into())),
        ("Redo".into(), None),
    ]);
    profile.save_preferences(prefs, &bindings).unwrap();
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
