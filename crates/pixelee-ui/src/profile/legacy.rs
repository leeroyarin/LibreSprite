// SPDX-License-Identifier: GPL-2.0-only

use super::read;
use crate::{
    Result,
    files::RecentFiles,
    prefs::{Preferences, Theme},
    view::{GridSettings, TiledAxis, ViewState},
};
use pixelee_core::{Brush, BrushType, Depth, FreehandAlgorithm, InkType};
use pixelee_editor::{Tool, ToolInk};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub(super) fn archive_path(profile: &Path) -> PathBuf {
    profile.join("legacy-libresprite")
}

pub(super) fn import(source: &Path, profile: &Path, archive: &Path) -> io::Result<()> {
    fs::create_dir_all(archive)?;
    for name in [
        "libresprite.ini",
        "user.aseprite-keys",
        "user.aseprite-brushes",
    ] {
        copy_if_missing(&source.join(name), &archive.join(name))?;
    }
    for directory in [
        "files",
        "skins",
        "fonts",
        "palettes",
        "scripts",
        "extensions",
        "data",
    ] {
        copy_directory(&source.join(directory), &archive.join(directory), None, 0)?;
    }
    for (directory, extensions) in [
        ("palettes", &["ase", "aseprite", "gpl", "pal", "png"][..]),
        ("scripts", &["js"][..]),
    ] {
        copy_directory(
            &archive.join(directory),
            &profile.join(directory),
            Some(extensions),
            0,
        )?;
    }
    copy_if_missing(
        &archive.join("user.aseprite-keys"),
        &profile.join("user.aseprite-keys"),
    )?;
    let ini = Ini::load(&archive.join("libresprite.ini"))?;
    for (font, target) in [
        (ini.ui_font(), "theme-font"),
        (ini.mini_font(), "theme-mini-font"),
    ] {
        if let Some(font) = font.filter(|font| font.is_absolute() && is_scalable_font(font)) {
            copy_if_missing(font, &archive.join(target))?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Ini {
    sections: HashMap<String, HashMap<String, String>>,
}

impl Ini {
    pub(super) fn load(path: &Path) -> io::Result<Self> {
        match read(path) {
            Ok(bytes) => Ok(Self::parse(&String::from_utf8_lossy(&bytes))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn parse(text: &str) -> Self {
        let mut ini = Self::default();
        let mut section = String::new();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.starts_with([';', '#']) {
                continue;
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                section = name.trim().to_ascii_lowercase();
            } else if let Some((key, value)) = line.split_once('=') {
                ini.sections
                    .entry(section.clone())
                    .or_default()
                    .insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
            }
        }
        ini
    }

    fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections.get(section)?.get(key).map(String::as_str)
    }

    fn boolean(&self, section: &str, key: &str) -> Option<bool> {
        match self.get(section, key)?.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        }
    }

    pub(super) fn skin_path(&self, archive: &Path) -> Option<PathBuf> {
        let name = self
            .get("theme", "selected")
            .or_else(|| self.get("skin", "selected"))?;
        let mut components = Path::new(name).components();
        if !matches!(components.next(), Some(std::path::Component::Normal(_)))
            || components.next().is_some()
        {
            return None;
        }
        [archive.join("data/skins"), archive.join("skins")]
            .into_iter()
            .map(|dir| dir.join(name).join("skin.xml"))
            .find(|file| file.is_file())
    }

    fn ui_font(&self) -> Option<&Path> {
        self.get("theme", "font")
            .or_else(|| self.get("options", "userfont"))
            .map(Path::new)
    }

    fn mini_font(&self) -> Option<&Path> {
        self.get("theme", "mini_font")
            .or_else(|| self.get("options", "userminifont"))
            .map(Path::new)
    }

    pub(super) fn font_path(&self, archive: &Path) -> Option<PathBuf> {
        let absolute = archive.join("theme-font");
        if absolute.is_file() {
            return Some(absolute);
        }
        let name = self.ui_font()?.file_name()?;
        [archive.join("data/fonts"), archive.join("fonts")]
            .into_iter()
            .map(|folder| folder.join(name))
            .find(|file| file.is_file() && is_scalable_font(file))
    }

    pub(super) fn apply_preferences(&self, prefs: &mut Preferences) {
        let dimension = |key| {
            self.get("new_file", key)?
                .parse::<u16>()
                .ok()
                .filter(|value| (1..=2048).contains(value))
        };
        prefs.dimensions.0 = dimension("width").unwrap_or(prefs.dimensions.0);
        prefs.dimensions.1 = dimension("height").unwrap_or(prefs.dimensions.1);
        prefs.onion = self
            .boolean("onionskin", "active")
            .or_else(|| self.boolean("onionskin", "enabled"))
            .unwrap_or(prefs.onion);
        prefs.theme = match self
            .get("theme", "selected")
            .or_else(|| self.get("skin", "selected"))
        {
            Some(name) if name.eq_ignore_ascii_case("dark") => Theme::Dark,
            Some(name) if name.eq_ignore_ascii_case("light") => Theme::Light,
            _ => prefs.theme,
        };
    }

    pub(crate) fn apply_tool(&self, tool: &mut dyn Tool) {
        let section = format!("tool.{}", tool.id());
        let brush_section = format!("{section}.brush");
        let settings = tool.settings();
        if let Some(brush) = settings.brush {
            let kind = match self.get(&brush_section, "type") {
                Some("0") => Some(BrushType::Circle),
                Some("1") => Some(BrushType::Square),
                Some("2") => Some(BrushType::Line),
                _ => None,
            };
            let size = self
                .get(&brush_section, "size")
                .and_then(|value| value.parse().ok());
            let angle = self
                .get(&brush_section, "angle")
                .and_then(|value| value.parse().ok());
            if kind.is_some() || size.is_some() || angle.is_some() {
                *brush = Brush::new(
                    kind.unwrap_or(brush.kind()),
                    size.unwrap_or(brush.size()),
                    angle.unwrap_or(brush.angle()).rem_euclid(360),
                );
            }
        }
        if let Some(freehand) = settings.freehand {
            *freehand = match self.get(&section, "freehand_algorithm") {
                Some("0") => FreehandAlgorithm::Regular,
                Some("1") => FreehandAlgorithm::PixelPerfect,
                Some("2") => FreehandAlgorithm::Dots,
                _ => *freehand,
            };
        }
        let byte = |key| self.get(&section, key)?.parse::<u8>().ok();
        if let Some(tolerance) = settings.tolerance {
            *tolerance = byte("tolerance").unwrap_or(*tolerance);
        }
        match settings.ink {
            Some(ToolInk::Paint(ink)) => {
                ink.opacity = byte("opacity").unwrap_or(ink.opacity);
                let ink_type = if self.boolean("shared", "share_ink") == Some(true) {
                    self.get("shared", "ink")
                } else {
                    self.get(&section, "ink")
                };
                ink.ink = match ink_type {
                    Some("0") => InkType::Simple,
                    Some("1") => InkType::AlphaCompositing,
                    Some("2") => InkType::CopyColor,
                    Some("3") => InkType::LockAlpha,
                    Some("4") => InkType::Shading,
                    _ => ink.ink,
                };
            }
            Some(ToolInk::Effect(opacity)) => *opacity = byte("opacity").unwrap_or(*opacity),
            None => {}
        }
    }

    pub(crate) fn new_sprite_depth(&self) -> Depth {
        match self.get("new_file", "color_mode") {
            Some("1") => Depth::Grayscale,
            Some("2") => Depth::Indexed,
            _ => Depth::Rgba,
        }
    }

    pub(crate) fn apply_view(&self, view: &mut ViewState) {
        view.show_grid = self
            .boolean("show", "grid")
            .or_else(|| self.boolean("grid", "visible"))
            .unwrap_or(view.show_grid);
        view.show_pixel_grid = self
            .boolean("show", "pixel_grid")
            .or_else(|| self.boolean("pixel_grid", "visible"))
            .unwrap_or(view.show_pixel_grid);
        view.snap_to_grid = self
            .boolean("grid", "snap")
            .or_else(|| self.boolean("grid", "snapto"))
            .unwrap_or(view.snap_to_grid);
        if let Some(bounds) = self.get("grid", "bounds").and_then(grid_bounds) {
            view.grid = bounds;
        }
        if let Some(tiled) = self
            .get("tiled", "mode")
            .or_else(|| self.get("tools", "tiled"))
        {
            view.tiled = match tiled {
                "0" => TiledAxis::None,
                "1" => TiledAxis::X,
                "2" => TiledAxis::Y,
                "3" => TiledAxis::Both,
                _ => view.tiled,
            };
        }
    }

    pub(crate) fn apply_onion(&self, onion: &mut crate::timeline::OnionSkin) {
        let number = |key, old_key| {
            self.get("onionskin", key)
                .or_else(|| self.get("onionskin", old_key))?
                .parse::<u8>()
                .ok()
        };
        onion.apply_options(
            number("prev_frames", "prevframes"),
            number("next_frames", "nextframes"),
            number("opacity_base", "opacitybase"),
            number("opacity_step", "opacitystep"),
            match self.get("onionskin", "position") {
                Some("0") => Some(false),
                Some("1") => Some(true),
                _ => None,
            },
        );
    }

    pub(crate) fn frame(&self) -> Option<u16> {
        self.get("site", "frame")?.parse().ok()
    }

    pub(crate) fn document(profile: &Path, document: &Path) -> io::Result<Self> {
        let path = std::path::absolute(document)?;
        let path = path.to_string_lossy();
        let stem = path.strip_prefix(r"\\?\").unwrap_or(&path);
        let name = stem.replace([' ', '/', '\\', ':', '.'], "-");
        Self::load(
            &archive_path(profile)
                .join("files")
                .join(format!("{name}.ini")),
        )
    }

    pub(super) fn import_recent(&self, profile: &Path) -> Result<()> {
        let paths = (0..16)
            .filter_map(|index| self.get("recentfiles", &format!("filename{index:02}")))
            .map(Path::new)
            .filter(|path| path.is_absolute() && path.is_file());
        RecentFiles::import(profile, paths)
    }
}

fn is_scalable_font(path: &Path) -> bool {
    path.extension().and_then(OsStr::to_str).is_some_and(|ext| {
        ["ttf", "otf", "ttc"]
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(ext))
    })
}

pub(super) fn read_skin_colors(path: &Path) -> Result<HashMap<String, egui::Color32>> {
    use quick_xml::{Reader, events::Event};
    let bytes = read(path)?;
    let mut reader = Reader::from_reader(bytes.as_slice());
    let mut colors = HashMap::new();
    loop {
        match reader.read_event()? {
            Event::Start(element) | Event::Empty(element) if element.name().as_ref() == "color" => {
                let id = element.try_get_attribute("id")?;
                let value = element.try_get_attribute("value")?;
                if let (Some(id), Some(value)) = (id, value)
                    && let Ok(hex) = value.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    && let Some(hex) = hex.strip_prefix('#').filter(|hex| hex.len() == 6)
                    && let Ok(rgb) = u32::from_str_radix(hex, 16)
                {
                    let bytes = rgb.to_be_bytes();
                    colors.insert(
                        id.normalized_value(quick_xml::XmlVersion::Implicit1_0)?
                            .into_owned(),
                        egui::Color32::from_rgb(bytes[1], bytes[2], bytes[3]),
                    );
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(colors)
}

fn grid_bounds(value: &str) -> Option<GridSettings> {
    let mut parts = value.split_ascii_whitespace();
    let x = parts.next()?.parse::<i16>().ok()?;
    let y = parts.next()?.parse::<i16>().ok()?;
    let width = parts
        .next()?
        .parse::<u16>()
        .ok()
        .filter(|&value| value > 0)?;
    let height = parts
        .next()?
        .parse::<u16>()
        .ok()
        .filter(|&value| value > 0)?;
    parts
        .next()
        .is_none()
        .then(|| GridSettings::new(x.into(), y.into(), width, height))
}

fn copy_if_missing(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(source) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() {
        return Ok(());
    }
    let mut source = File::open(source)?;
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error),
    };
    if let Err(error) = io::copy(&mut source, &mut file).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(())
}

fn copy_directory(
    source: &Path,
    destination: &Path,
    extensions: Option<&[&str]>,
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
        } else if extensions.is_none_or(|extensions| {
            entry
                .path()
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| {
                    extensions
                        .iter()
                        .any(|allowed| allowed.eq_ignore_ascii_case(ext))
                })
        }) {
            copy_if_missing(&entry.path(), &destination)?;
        }
    }
    Ok(())
}
