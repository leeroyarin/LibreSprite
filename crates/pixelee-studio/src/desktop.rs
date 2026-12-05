// SPDX-License-Identifier: GPL-2.0-only

use crate::{APP_ID, NAME, Result};
use eframe::egui::{
    self, Align2, Color32, ColorImage, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use pixelee_codecs::{Project, extension};
use pixelee_core::{Depth, Frame, Image, Rgba, Sprite};
use pixelee_studio::Session;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ACCENT: Color32 = Color32::from_rgb(169, 236, 164);
const MUTED: Color32 = Color32::from_rgb(156, 175, 168);
const CANVAS: Color32 = Color32::from_rgb(17, 25, 23);
const TOOLS: [(Tool, &str); 4] = [
    (Tool::Pencil, "Pencil"),
    (Tool::Eraser, "Eraser"),
    (Tool::Picker, "Eyedropper"),
    (Tool::Select, "Select"),
];
const COLORS: [Rgba; 16] = [
    [23, 32, 40, 255],
    [48, 62, 66, 255],
    [91, 113, 105, 255],
    [239, 238, 224, 255],
    [169, 236, 164, 255],
    [74, 157, 120, 255],
    [50, 100, 92, 255],
    [95, 163, 191, 255],
    [91, 112, 185, 255],
    [115, 84, 149, 255],
    [181, 111, 160, 255],
    [237, 136, 128, 255],
    [195, 87, 91, 255],
    [252, 173, 122, 255],
    [245, 212, 135, 255],
    [178, 131, 89, 255],
];

pub fn run(paths: Vec<PathBuf>) -> Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([750.0, 540.0])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(|creation| {
            apply_theme(&creation.egui_ctx);
            Ok(Box::new(Editor::new(paths)))
        }),
    )
    .map_err(|error| error.to_string().into())
}

fn icon() -> egui::IconData {
    let glyph = [
        "........", ".#####..", ".##..##.", ".##..##.", ".#####..", ".##.....", ".##.....",
        "........",
    ];
    let mut rgba = Vec::new();
    for y in 0..32_usize {
        for x in 0..32_usize {
            let color = if glyph[y / 4].as_bytes()[x / 4] == b'#' {
                [169, 236, 164, 255]
            } else {
                [27, 41, 36, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(28, 39, 35);
    visuals.window_fill = visuals.panel_fill;
    visuals.faint_bg_color = Color32::from_rgb(35, 49, 43);
    visuals.extreme_bg_color = CANVAS;
    visuals.selection.bg_fill = Color32::from_rgb(53, 98, 74);
    visuals.selection.stroke.color = ACCENT;
    visuals.hyperlink_color = ACCENT;
    ctx.set_visuals(visuals);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Pencil,
    Eraser,
    Picker,
    Select,
}

struct Document {
    path: Option<PathBuf>,
    session: Session,
    frame: u16,
    layer: u16,
    selection: Option<(Pixel, Pixel)>,
}

impl Document {
    fn new(project: Project, path: Option<PathBuf>) -> Self {
        let layer = first_layer(&project.sprite);
        let session = Session::new(project);
        Self {
            path,
            session,
            frame: 0,
            layer,
            selection: None,
        }
    }

    fn dirty(&self) -> bool {
        self.session.dirty()
    }

    fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    fn clamp_cursor(&mut self) {
        self.frame = self
            .frame
            .min(self.session.history.sprite.frames.len().saturating_sub(1) as u16);
        if usize::from(self.layer) >= self.session.history.sprite.layers.len() {
            self.layer = first_layer(&self.session.history.sprite);
        }
        self.selection = None;
    }
}

fn first_layer(sprite: &Sprite) -> u16 {
    sprite
        .layers
        .iter()
        .rposition(|layer| !layer.group && layer.visible())
        .unwrap_or(0) as u16
}

type Pixel = (u16, u16);

struct Gesture {
    before: Sprite,
    start: Pixel,
    last: Pixel,
}

struct Editor {
    documents: Vec<Document>,
    profile: Option<crate::profile::Profile>,
    active: usize,
    tool: Tool,
    color: Rgba,
    zoom: f32,
    texture: Option<TextureHandle>,
    onion_texture: Option<TextureHandle>,
    repaint_canvas: bool,
    onion: bool,
    gesture: Option<Gesture>,
    playback: Option<Instant>,
    status: String,
    confirm_close: bool,
    close_approved: bool,
    clipboard: Option<Image>,
    system_clipboard: Option<arboard::Clipboard>,
}

impl Editor {
    fn new(paths: Vec<PathBuf>) -> Self {
        let (profile, profile_error) = match crate::profile::Profile::load() {
            Ok(profile) => (profile, String::new()),
            Err(error) => (
                None,
                format!("Could not import the editor profile. {error}"),
            ),
        };
        let zoom = profile.as_ref().map_or(8.0, |profile| profile.zoom);
        let onion = profile.as_ref().is_some_and(|profile| profile.onion);
        let mut app = Self {
            documents: Vec::new(),
            profile,
            active: 0,
            tool: Tool::Pencil,
            color: COLORS[4],
            zoom,
            texture: None,
            onion_texture: None,
            repaint_canvas: true,
            onion,
            gesture: None,
            playback: None,
            status: profile_error,
            confirm_close: false,
            close_approved: false,
            clipboard: None,
            system_clipboard: arboard::Clipboard::new().ok(),
        };
        for path in paths {
            app.open(path);
        }
        if app.documents.is_empty() {
            app.new_document();
        }
        app
    }

    fn doc(&self) -> &Document {
        &self.documents[self.active]
    }
    fn doc_mut(&mut self) -> &mut Document {
        &mut self.documents[self.active]
    }

    fn activate(&mut self, index: usize) {
        self.finish_gesture();
        self.active = index;
        self.playback = None;
        self.repaint_canvas = true;
    }

    fn new_document(&mut self) {
        let (width, height) = self
            .profile
            .as_ref()
            .map_or((32, 32), |profile| profile.dimensions);
        let mut sprite =
            Sprite::blank(width, height, Depth::Rgba).expect("configured canvas is valid");
        if let Some(profile) = &self.profile
            && let Ok(project) = Project::open(&profile.path.join("palettes").join("default.ase"))
            && !project.sprite.palette(0).is_empty()
        {
            sprite
                .palettes
                .insert(0, project.sprite.palette(0).to_vec());
        }
        self.documents
            .push(Document::new(Project::new(sprite), None));
        self.activate(self.documents.len() - 1);
    }

    fn open(&mut self, path: PathBuf) {
        if let Some(index) = self
            .documents
            .iter()
            .position(|doc| doc.path.as_ref() == Some(&path))
        {
            self.activate(index);
            return;
        }
        match Project::open(&path) {
            Ok(project) => {
                self.documents.push(Document::new(project, Some(path)));
                self.status.clear();
                self.activate(self.documents.len() - 1);
            }
            Err(error) => self.status = format!("Could not open {}. {error}", path.display()),
        }
    }

    fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Sprites and images",
                &[
                    "ase", "aseprite", "png", "gif", "webp", "bmp", "jpg", "jpeg", "ico", "pcx",
                    "qoi", "tga", "fli", "flc", "anim",
                ],
            )
            .pick_file()
        {
            self.open(path);
        }
    }

    fn save(&mut self, choose_path: bool) {
        self.finish_gesture();
        let existing = self
            .doc()
            .path
            .clone()
            .filter(|path| matches!(extension(path).as_str(), "ase" | "aseprite"));
        let destination = if choose_path || existing.is_none() {
            let name = self
                .doc()
                .path
                .as_ref()
                .and_then(|path| path.file_stem())
                .map_or_else(|| "sprite".into(), |name| name.to_string_lossy());
            rfd::FileDialog::new()
                .add_filter("ASE sprite", &["ase", "aseprite"])
                .set_file_name(format!("{name}.ase"))
                .save_file()
                .map(|path| {
                    if path.extension().is_none() {
                        path.with_extension("ase")
                    } else {
                        path
                    }
                })
        } else {
            existing
        };
        let Some(path) = destination else { return };
        if !matches!(extension(&path).as_str(), "ase" | "aseprite") {
            self.status = "Choose an ASE or ASEPRITE filename to save the project.".into();
            return;
        }
        let doc = self.doc_mut();
        match doc.session.save_ase(&path) {
            Ok(()) => {
                doc.path = Some(path);
                self.status = format!("Saved {}", self.doc().name());
            }
            Err(error) => self.status = format!("Could not save {}. {error}", path.display()),
        }
    }

    #[cfg(feature = "scripting")]
    fn run_script(&mut self) {
        self.finish_gesture();
        let mut dialog = rfd::FileDialog::new().add_filter("JavaScript", &["js"]);
        if let Some(profile) = &self.profile {
            dialog = dialog.set_directory(profile.path.join("scripts"));
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        let doc = self.doc_mut();
        let before = doc.session.history.sprite.clone();
        match crate::scripting::run(
            &path,
            doc.path.as_deref(),
            Some(&before),
            Some(doc.layer),
            doc.frame,
            false,
            Default::default(),
        ) {
            Ok(Some(sprite)) => {
                doc.session.history.sprite = sprite;
                doc.session.history.record(before);
                self.repaint_canvas = true;
                self.status = format!(
                    "Ran {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    fn export_png(&mut self) {
        let name = self
            .doc()
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map_or_else(|| "sprite".into(), |name| name.to_string_lossy());
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name(format!("{name}.png"))
            .save_file()
        else {
            return;
        };
        let path = path.with_extension("png");
        let doc = self.doc();
        match pixelee_codecs::save_frame(&doc.session.history.sprite, doc.frame, &path) {
            Ok(()) => self.status = format!("Exported {}", path.display()),
            Err(error) => self.status = format!("Could not export PNG. {error}"),
        }
    }

    fn undo(&mut self, redo: bool) {
        self.finish_gesture();
        let doc = self.doc_mut();
        let changed = if redo {
            doc.session.history.redo()
        } else {
            doc.session.history.undo()
        };
        if changed {
            doc.clamp_cursor();
            self.repaint_canvas = true;
        }
    }

    fn add_layer(&mut self) {
        self.finish_gesture();
        let doc = self.doc_mut();
        let sprites = &mut doc.session.history;
        let before = sprites.sprite.clone();
        match sprites.sprite.add_image_layer() {
            Ok(layer) => {
                sprites.record(before);
                doc.layer = layer;
                self.repaint_canvas = true;
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn add_frame(&mut self) {
        self.finish_gesture();
        let doc = self.doc_mut();
        let index = doc.session.history.sprite.frames.len();
        if index < usize::from(u16::MAX) {
            let before = doc.session.history.sprite.clone();
            doc.session.history.sprite.frames.push(Frame::default());
            doc.session.history.record(before);
            doc.frame = index as u16;
            self.repaint_canvas = true;
        }
    }

    fn copy_selection(&mut self) {
        let doc = self.doc();
        let sprite = &doc.session.history.sprite;
        let image = sprite.render(doc.frame, None, false).and_then(|image| {
            if let Some((from, to)) = doc.selection {
                image.crop(core_rect(from, to), 0)
            } else {
                Ok(image)
            }
        });
        match image {
            Ok(image) => {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(clipboard) = &mut self.system_clipboard {
                    let _ = clipboard.set_image(arboard::ImageData {
                        width: usize::from(image.width()),
                        height: usize::from(image.height()),
                        bytes: std::borrow::Cow::Borrowed(image.bytes()),
                    });
                }
                self.status = format!("Copied {} × {} pixels", image.width(), image.height());
                self.clipboard = Some(image);
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn paste(&mut self) {
        self.finish_gesture();
        let mut image = self.clipboard.clone();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(clipboard) = &mut self.system_clipboard
            && let Ok(content) = clipboard.get_image()
            && let (Ok(w), Ok(h)) = (u16::try_from(content.width), u16::try_from(content.height))
            && let Ok(converted) = Image::from_bytes(w, h, Depth::Rgba, content.bytes.into_owned())
        {
            image = Some(converted);
        }
        let Some(image) = image else { return };
        if self.doc().session.history.sprite.depth != Depth::Rgba {
            self.status = "Pasting RGBA images is available in RGBA documents.".into();
            return;
        }
        self.add_layer();
        let doc = self.doc_mut();
        let frame = usize::from(doc.frame);
        let mut cel = pixelee_core::Cel::image(image);
        if let Some((from, to)) = doc.selection {
            cel.x = from.0.min(to.0) as i16;
            cel.y = from.1.min(to.1) as i16;
        }
        doc.session.history.sprite.frames[frame]
            .cels
            .insert(doc.layer, cel);
        self.repaint_canvas = true;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let key = |action: &str, modifiers, key| {
            let shortcuts = self
                .profile
                .as_ref()
                .map_or(&[][..], |profile| profile.shortcuts.as_slice());
            for shortcut in shortcuts
                .iter()
                .filter(|shortcut| shortcut.action == action && !shortcut.removed)
            {
                if ctx.input_mut(|input| input.consume_key(shortcut.modifiers, shortcut.key)) {
                    return true;
                }
            }
            if shortcuts.iter().any(|shortcut| {
                shortcut.action == action
                    && shortcut.removed
                    && shortcut.key == key
                    && (shortcut.modifiers == modifiers
                        || (modifiers == Modifiers::COMMAND
                            && shortcut.modifiers == Modifiers::CTRL))
            }) {
                return false;
            }
            ctx.input_mut(|input| input.consume_key(modifiers, key))
        };
        let commands = [
            key(
                "SaveFileAs",
                Modifiers::COMMAND.plus(Modifiers::SHIFT),
                Key::S,
            ),
            key("SaveFile", Modifiers::COMMAND, Key::S),
            key("OpenFile", Modifiers::COMMAND, Key::O),
            key("NewFile", Modifiers::COMMAND, Key::N),
            key("Redo", Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z)
                || key("Redo", Modifiers::COMMAND, Key::Y),
            key("Undo", Modifiers::COMMAND, Key::Z),
            key("Copy", Modifiers::COMMAND, Key::C),
            key("Paste", Modifiers::COMMAND, Key::V),
            key("pencil", Modifiers::NONE, Key::B),
            key("eraser", Modifiers::NONE, Key::E),
            key("eyedropper", Modifiers::NONE, Key::I),
            key("rectangular_marquee", Modifiers::NONE, Key::M),
            key("DeselectMask", Modifiers::NONE, Key::Escape),
            key("PlayAnimation", Modifiers::NONE, Key::Space),
        ];
        let [
            save_as,
            save,
            open,
            new,
            redo,
            undo,
            copy,
            paste,
            pencil,
            eraser,
            picker,
            select,
            deselect,
            play,
        ] = commands;
        if save_as {
            self.save(true);
        }
        if save {
            self.save(false);
        }
        if open {
            self.open_dialog();
        }
        if new {
            self.new_document();
        }
        if redo {
            self.undo(true);
        }
        if undo {
            self.undo(false);
        }
        if copy {
            self.copy_selection();
        }
        if paste {
            self.paste();
        }
        if pencil {
            self.tool = Tool::Pencil;
        }
        if eraser {
            self.tool = Tool::Eraser;
        }
        if picker {
            self.tool = Tool::Picker;
        }
        if select {
            self.tool = Tool::Select;
        }
        if deselect {
            self.doc_mut().selection = None;
        }
        if play {
            self.toggle_play();
        }
    }

    fn toggle_play(&mut self) {
        self.finish_gesture();
        self.playback = if self.playback.is_some() {
            None
        } else {
            Some(Instant::now() + frame_delay(self.doc()))
        };
    }

    fn advance(&mut self, ctx: &egui::Context) {
        if let Some(next) = self.playback {
            let now = Instant::now();
            if now >= next {
                let doc = self.doc_mut();
                doc.frame =
                    ((usize::from(doc.frame) + 1) % doc.session.history.sprite.frames.len()) as u16;
                self.repaint_canvas = true;
                self.playback = Some(now + frame_delay(self.doc()));
            }
            if let Some(next) = self.playback {
                ctx.request_repaint_after(next.saturating_duration_since(now));
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(NAME).strong().color(ACCENT).size(19.0));
            ui.separator();
            if ui.button("New").clicked() {
                self.new_document();
            }
            if ui.button("Open…").clicked() {
                self.open_dialog();
            }
            if ui.button("Save").clicked() {
                self.save(false);
            }
            #[cfg(feature = "scripting")]
            if ui.button("Run script…").clicked() {
                self.run_script();
            }
            if ui.button("Export PNG…").clicked() {
                self.export_png();
            }
            ui.separator();
            if ui.button("Undo").clicked() {
                self.undo(false);
            }
            if ui.button("Redo").clicked() {
                self.undo(true);
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::horizontal()
            .id_salt("documents")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for index in 0..self.documents.len() {
                        let doc = &self.documents[index];
                        let label = if doc.dirty() {
                            format!("{} •", doc.name())
                        } else {
                            doc.name()
                        };
                        if ui.selectable_label(self.active == index, label).clicked() {
                            self.activate(index);
                        }
                    }
                });
            });
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tools");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (tool, name) in TOOLS {
                ui.selectable_value(&mut self.tool, tool, name);
            }
        });
        ui.add_space(13.0);
        ui.horizontal(|ui| {
            ui.heading("Palette");
            ui.color_edit_button_srgba_unmultiplied(&mut self.color);
        });
        let doc = self.doc();
        let source = doc.session.history.sprite.palette(doc.frame);
        let colors: Vec<Rgba> = if source.is_empty() {
            COLORS.to_vec()
        } else {
            source.iter().take(256).map(|entry| entry.color).collect()
        };
        egui::ScrollArea::vertical()
            .id_salt("palette")
            .max_height(170.0)
            .show(ui, |ui| {
                for row in colors.chunks(8) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for &color in row {
                            let (rect, response) =
                                ui.allocate_exact_size(Vec2::splat(19.0), Sense::click());
                            ui.painter().rect_filled(rect, 3.0, to_color(color));
                            if self.color == color || response.hovered() {
                                ui.painter().rect_stroke(
                                    rect,
                                    3.0,
                                    Stroke::new(1.5, ACCENT),
                                    StrokeKind::Inside,
                                );
                            }
                            if response.clicked() {
                                self.color = color;
                            }
                        }
                    });
                }
            });
        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.heading("Layers");
            if ui.button("+").on_hover_text("Add layer").clicked() {
                self.add_layer();
            }
        });
        let doc = self.doc_mut();
        let mut changed = false;
        egui::ScrollArea::vertical()
            .id_salt("layers")
            .show(ui, |ui| {
                for index in (0..doc.session.history.sprite.layers.len()).rev() {
                    let item = &doc.session.history.sprite.layers[index];
                    let mut visible = item.visible();
                    let was_visible = visible;
                    let label = item.name.clone();
                    let level = item.level;
                    let group = item.group;
                    ui.horizontal(|ui| {
                        ui.add_space(f32::from(level.min(8)) * 7.0);
                        ui.checkbox(&mut visible, "")
                            .on_hover_text("Layer visibility");
                        let label = if group { format!("▸ {label}") } else { label };
                        if ui
                            .selectable_label(doc.layer == index as u16, label)
                            .clicked()
                        {
                            doc.layer = index as u16;
                        }
                    });
                    if visible != was_visible {
                        let before = doc.session.history.sprite.clone();
                        doc.session.history.sprite.layers[index].set_visible(visible);
                        doc.session.history.record(before);
                        changed = true;
                    }
                }
            });
        self.repaint_canvas |= changed;
    }

    fn timeline(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Timeline");
            let label = if self.playback.is_some() {
                "Pause"
            } else {
                "Play"
            };
            if ui.button(label).clicked() {
                self.toggle_play();
            }
            if ui.button("+ Frame").clicked() {
                self.add_frame();
            }
            if ui.checkbox(&mut self.onion, "Onion skin").changed() {
                self.repaint_canvas = true;
            }
            ui.separator();
            let doc = self.doc();
            let mut ms = doc.session.history.sprite.frames[usize::from(doc.frame)].duration;
            if ui
                .add(
                    egui::DragValue::new(&mut ms)
                        .range(1..=u16::MAX)
                        .suffix(" ms"),
                )
                .changed()
            {
                let doc = self.doc_mut();
                let before = doc.session.history.sprite.clone();
                doc.session.history.sprite.frames[usize::from(doc.frame)].duration = ms;
                doc.session.history.record(before);
            }
        });
        let mut clicked = None;
        egui::ScrollArea::horizontal()
            .id_salt("frames")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let doc = self.doc();
                    for frame in 0..doc.session.history.sprite.frames.len() {
                        if ui
                            .selectable_label(
                                usize::from(doc.frame) == frame,
                                format!("{:02}", frame + 1),
                            )
                            .clicked()
                        {
                            clicked = Some(frame as u16);
                        }
                    }
                });
            });
        if let Some(frame) = clicked {
            self.finish_gesture();
            self.doc_mut().frame = frame;
            self.playback = None;
            self.repaint_canvas = true;
        }
    }

    fn refresh_canvas(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.repaint_canvas) {
            return;
        }
        let doc = self.doc();
        let sprite = &doc.session.history.sprite;
        let size = [sprite.width.into(), sprite.height.into()];
        let current = sprite.render(doc.frame, None, false);
        let previous = if self.onion && doc.frame > 0 {
            sprite.render(doc.frame - 1, None, false).ok()
        } else {
            None
        };
        self.onion_texture = previous.map(|image| {
            ctx.load_texture(
                "onion",
                ColorImage::from_rgba_unmultiplied(size, image.bytes()),
                TextureOptions::NEAREST,
            )
        });
        match current {
            Ok(image) => {
                let pixels = ColorImage::from_rgba_unmultiplied(size, image.bytes());
                if let Some(texture) = &mut self.texture {
                    texture.set(pixels, TextureOptions::NEAREST);
                } else {
                    self.texture =
                        Some(ctx.load_texture("sprite", pixels, TextureOptions::NEAREST));
                }
            }
            Err(error) => {
                self.texture = None;
                self.status = error.to_string();
            }
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        self.refresh_canvas(ui.ctx());
        let viewport_size = ui.available_size();
        ui.horizontal(|ui| {
            let sprite = &self.doc().session.history.sprite;
            ui.label(
                egui::RichText::new(format!("{} × {} px", sprite.width, sprite.height))
                    .color(MUTED),
            );
            ui.add(
                egui::Slider::new(&mut self.zoom, 0.25..=32.0)
                    .logarithmic(true)
                    .suffix("×"),
            );
            if ui.button("Fit").clicked() {
                let sprite = &self.doc().session.history.sprite;
                self.zoom = ((viewport_size.x - 32.0) / f32::from(sprite.width))
                    .min((viewport_size.y - 62.0) / f32::from(sprite.height))
                    .clamp(0.25, 32.0);
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
        });
        let sprite = &self.doc().session.history.sprite;
        let size = Vec2::new(f32::from(sprite.width), f32::from(sprite.height)) * self.zoom;
        let texture = self.texture.as_ref().map(TextureHandle::id);
        let previous = self.onion_texture.as_ref().map(TextureHandle::id);
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let available_size = ui.available_size().max(size + Vec2::splat(32.0));
                let (available, _) = ui.allocate_exact_size(available_size, Sense::hover());
                let rect = Rect::from_center_size(available.center(), size);
                let response =
                    ui.interact(rect, ui.scope_id().with("pixels"), Sense::click_and_drag());
                ui.painter().rect_filled(available, 4.0, CANVAS);
                checkerboard(ui.painter(), rect, (self.zoom * 4.0).clamp(12.0, 28.0));
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                if let Some(previous) = previous {
                    ui.painter()
                        .image(previous, rect, uv, Color32::from_white_alpha(70));
                }
                if let Some(texture) = texture {
                    ui.painter().image(texture, rect, uv, Color32::WHITE);
                }
                ui.painter().rect_stroke(
                    rect.expand(1.0),
                    0.0,
                    Stroke::new(1.0, MUTED),
                    StrokeKind::Outside,
                );

                let pointer = response
                    .interact_pointer_pos()
                    .filter(|&position| rect.contains(position));
                let pixel = pointer.map(|position| {
                    let offset = (position - rect.min) / self.zoom;
                    let sprite = &self.doc().session.history.sprite;
                    (
                        (offset.x as u16).min(sprite.width - 1),
                        (offset.y as u16).min(sprite.height - 1),
                    )
                });
                let pressed = ui.input(|input| input.pointer.primary_down());
                if let Some(pixel) = pixel
                    && (response.is_pointer_button_down_on()
                        || response.clicked()
                        || self.gesture.is_some())
                {
                    self.draw_to(pixel);
                }
                if !pressed {
                    self.finish_gesture();
                }
                if let Some((start, end)) = self.doc().selection {
                    let bounds = core_rect(start, end);
                    let selection = Rect::from_min_size(
                        rect.min + Vec2::new(bounds.x as f32, bounds.y as f32) * self.zoom,
                        Vec2::new(f32::from(bounds.w), f32::from(bounds.h)) * self.zoom,
                    );
                    ui.painter().rect_stroke(
                        selection,
                        0.0,
                        Stroke::new(1.5, ACCENT),
                        StrokeKind::Inside,
                    );
                }
                if let Some(pixel) = pixel
                    && self.zoom >= 4.0
                {
                    let start =
                        rect.min + Vec2::new(f32::from(pixel.0), f32::from(pixel.1)) * self.zoom;
                    ui.painter().rect_stroke(
                        Rect::from_min_size(start, Vec2::splat(self.zoom)),
                        0.0,
                        Stroke::new(1.0, ACCENT),
                        StrokeKind::Inside,
                    );
                }
            });
        if self.repaint_canvas {
            ui.ctx().request_repaint();
        }
    }

    fn draw_to(&mut self, pixel: Pixel) {
        self.playback = None;
        if self.tool == Tool::Picker {
            let doc = self.doc();
            if let Ok(image) = doc.session.history.sprite.render(doc.frame, None, false)
                && let Some(color) = image.pixel(pixel.0, pixel.1)
            {
                self.color.copy_from_slice(color);
            }
            return;
        }
        if self.gesture.is_none() {
            self.gesture = Some(Gesture {
                before: self.doc().session.history.sprite.clone(),
                start: pixel,
                last: pixel,
            });
        }
        let Some(gesture) = &mut self.gesture else {
            return;
        };
        let (start, last) = (gesture.start, gesture.last);
        gesture.last = pixel;
        if self.tool == Tool::Select {
            self.doc_mut().selection = Some((start, pixel));
            return;
        }
        let color = if self.tool == Tool::Eraser {
            [0; 4]
        } else {
            self.color
        };
        let doc = self.doc_mut();
        let mut points = line(last, pixel);
        if let Some((start, end)) = doc.selection {
            let area = core_rect(start, end);
            points.retain(|&(x, y)| {
                (area.x..area.x + i32::from(area.w)).contains(&i32::from(x))
                    && (area.y..area.y + i32::from(area.h)).contains(&i32::from(y))
            });
        }
        match doc
            .session
            .history
            .sprite
            .paint(doc.frame, doc.layer, &points, color)
        {
            Ok(changed) => self.repaint_canvas |= changed,
            Err(error) => self.status = error.to_string(),
        }
    }

    fn finish_gesture(&mut self) {
        if let Some(gesture) = self.gesture.take() {
            self.doc_mut().session.history.record(gesture.before);
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(profile) = &self.profile
            && let Err(error) = profile.save_view(self.zoom, self.onion)
        {
            eprintln!("pixelee-studio: could not save the editor view: {error}");
        }
    }
}

impl eframe::App for Editor {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.close_approved
            && self.documents.iter().any(Document::dirty)
            && ctx.input(|input| input.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        if self.confirm_close {
            egui::Window::new("Unsaved changes")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(&ctx, |ui| {
                    ui.label("Closing Pixelee Studio will discard unsaved edits.");
                    ui.horizontal(|ui| {
                        if ui.button("Keep editing").clicked() {
                            self.confirm_close = false;
                        }
                        if ui.button("Discard and close").clicked() {
                            self.close_approved = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
        } else {
            self.shortcuts(&ctx);
            self.advance(&ctx);
            for file in ctx.input(|input| input.raw.dropped_files.clone()) {
                self.open(file.path().to_path_buf());
            }
        }
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::right("inspector")
            .default_size(235.0)
            .resizable(true)
            .show(ui, |ui| self.inspector(ui));
        egui::Panel::bottom("timeline")
            .default_size(92.0)
            .resizable(true)
            .show(ui, |ui| self.timeline(ui));
        egui::CentralPanel::default().show(ui, |ui| self.canvas(ui));
    }
}

fn frame_delay(doc: &Document) -> Duration {
    Duration::from_millis(u64::from(
        doc.session.history.sprite.frames[usize::from(doc.frame)]
            .duration
            .max(1),
    ))
}

fn to_color([r, g, b, a]: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn core_rect(from: Pixel, to: Pixel) -> pixelee_core::Rect {
    pixelee_core::Rect {
        x: i32::from(from.0.min(to.0)),
        y: i32::from(from.1.min(to.1)),
        w: from.0.abs_diff(to.0) + 1,
        h: from.1.abs_diff(to.1) + 1,
    }
}

fn line(from: Pixel, to: Pixel) -> Vec<Pixel> {
    let (mut x, mut y) = (i32::from(from.0), i32::from(from.1));
    let (finish_x, finish_y) = (i32::from(to.0), i32::from(to.1));
    let dx = (finish_x - x).abs();
    let dy = -(finish_y - y).abs();
    let mut error = dx + dy;
    let mut points = Vec::new();
    loop {
        points.push((x as u16, y as u16));
        if x == finish_x && y == finish_y {
            return points;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += (finish_x - x).signum();
        }
        if doubled <= dx {
            error += dx;
            y += (finish_y - y).signum();
        }
    }
}

fn checkerboard(painter: &egui::Painter, rect: Rect, square: f32) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(53, 65, 60));
    let visible = painter.clip_rect().intersect(rect);
    let start_row = ((visible.top() - rect.top()) / square).floor().max(0.0) as usize;
    let end_row = ((visible.bottom() - rect.top()) / square).ceil().max(0.0) as usize;
    let start_column = ((visible.left() - rect.left()) / square).floor().max(0.0) as usize;
    let end_column = ((visible.right() - rect.left()) / square).ceil().max(0.0) as usize;
    for row in start_row..end_row {
        for column in start_column..end_column {
            if (row + column) % 2 == 1 {
                let min = rect.min + Vec2::new(column as f32, row as f32) * square;
                let tile = Rect::from_min_size(min, Vec2::splat(square)).intersect(rect);
                painter.rect_filled(tile, 0.0, Color32::from_rgb(68, 82, 76));
            }
        }
    }
}
