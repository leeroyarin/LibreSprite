// SPDX-License-Identifier: GPL-2.0-only

use crate::Result;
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
    pub zoom: f32,
    pub onion: bool,
    pub dimensions: (u16, u16),
    pub shortcuts: Vec<Shortcut>,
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
        let config_path = path.join("settings.json");
        let settings = match read(&config_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&path)?;
                let dimensions = if legacy.is_dir() {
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
                    legacy_dimensions(&legacy.join("libresprite.ini"))
                } else {
                    (32, 32)
                };
                let value = json!({ "width": dimensions.0, "height": dimensions.1, "zoom": 8.0, "onion": false });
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
        Ok(Some(Self {
            shortcuts: read_shortcuts(&path.join("user.aseprite-keys"))?,
            path,
            dimensions: (read_dimension("width"), read_dimension("height")),
            zoom: settings["zoom"]
                .as_f64()
                .filter(|value| {
                    (f64::from(crate::view::MIN_ZOOM)..=f64::from(crate::view::MAX_ZOOM))
                        .contains(value)
                })
                .unwrap_or(8.0) as f32,
            onion: settings["onion"].as_bool().unwrap_or(false),
        }))
    }

    pub fn save_view(&self, zoom: f32, onion: bool) -> Result<()> {
        if (self.zoom, self.onion) == (zoom, onion) {
            return Ok(());
        }
        write(
            &self.path,
            &json!({ "width": self.dimensions.0, "height": self.dimensions.1, "zoom": zoom, "onion": onion }),
        )
    }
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

fn legacy_dimensions(path: &Path) -> (u16, u16) {
    let text = read(path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let mut target_section = false;
    let mut size = (32, 32);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            target_section = line == "[new_file]";
        } else if target_section
            && let Some((key, value)) = line.split_once('=')
            && let Ok(value) = value.trim().parse::<u16>()
            && (1..=2048).contains(&value)
        {
            match key.trim() {
                "width" => size.0 = value,
                "height" => size.1 = value,
                _ => {}
            }
        }
    }
    size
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
                if let (Some(action), Some(shortcut)) = (action, get("shortcut")?)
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

fn parse_shortcut(text: &str) -> Option<(Modifiers, Key)> {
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
            "Cmd" | "Command" => Modifiers::COMMAND,
            "Alt" | "Option" => Modifiers::ALT,
            "Shift" => Modifiers::SHIFT,
            _ => return None,
        };
        modifiers = modifiers.plus(flag);
    }
    None
}
