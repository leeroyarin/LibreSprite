// SPDX-License-Identifier: GPL-2.0-only

use std::collections::HashMap;

use egui::{Button, ColorImage, TextureHandle, TextureOptions, Ui, Vec2};
use pixelee_core::convert::to_rgba;
use pixelee_core::{TileEntry, Tileset};
use pixelee_editor::commands::tileset::tile_palette;
use pixelee_editor::{Document, TilePixelMode, TilemapMode};

use crate::dialogs::icon_button;

pub(crate) enum Action {
    Mode(TilemapMode),
    Pixels(TilePixelMode),
    Pick(TileEntry, bool),
    Copy,
    Paste,
    Export,
}

#[derive(Default)]
pub(crate) struct Panel {
    key: Option<(usize, usize, u16, u64)>,
    thumbs: HashMap<usize, TextureHandle>,
    pub(crate) clipboard: Option<pixelee_editor::commands::tileset::CopiedTile>,
}

impl Panel {
    pub(crate) fn show(&mut self, ui: &mut Ui, doc_id: usize, doc: &Document) -> Option<Action> {
        let (index, tileset) = doc.active_tileset()?;
        let key = (doc_id, index, doc.frame(), doc.session().revision());
        if self.key != Some(key) || self.thumbs.len() > 192 {
            self.key = Some(key);
            self.thumbs.clear();
        }

        let mut action = None;
        ui.collapsing("Tileset", |ui| {
            ui.add_enabled_ui(!doc.gesture_open(), |ui| {
                if !tileset.name().is_empty() {
                    ui.label(tileset.name());
                }
                ui.horizontal(|ui| {
                    for (mode, label) in [
                        (TilemapMode::Tiles, "Draw Tiles"),
                        (TilemapMode::Pixels, "Draw Pixels"),
                    ] {
                        if ui
                            .selectable_label(doc.tilemap_mode() == mode, label)
                            .clicked()
                        {
                            action = Some(Action::Mode(mode));
                        }
                    }
                });
                if doc.tilemap_mode() == TilemapMode::Pixels {
                    let mut mode = doc.tile_pixel_mode();
                    egui::ComboBox::from_id_salt("tile-pixel-mode")
                        .selected_text(pixel_mode(mode))
                        .show_ui(ui, |ui| {
                            for value in [
                                TilePixelMode::Manual,
                                TilePixelMode::Auto,
                                TilePixelMode::Stack,
                            ] {
                                ui.selectable_value(&mut mode, value, pixel_mode(value));
                            }
                        });
                    if mode != doc.tile_pixel_mode() {
                        action = Some(Action::Pixels(mode));
                    }
                }

                self.grid(ui, doc, tileset, &mut action);
                ui.horizontal(|ui| {
                    let foreground = doc.foreground_tile().id();
                    let can_copy = foreground > 0
                        && tileset
                            .tile(foreground as usize)
                            .is_some_and(|tile| tile.image().is_some());
                    if ui
                        .add_enabled_ui(can_copy, |ui| {
                            icon_button(
                                ui,
                                "⧉",
                                "Copy tile",
                                "Copy the foreground tile and its metadata",
                            )
                            .clicked()
                        })
                        .inner
                    {
                        action = Some(Action::Copy);
                    }
                    if ui
                        .add_enabled_ui(self.clipboard.is_some(), |ui| {
                            icon_button(
                                ui,
                                "⇥",
                                "Paste tile",
                                "Append the copied tile to this tileset",
                            )
                            .clicked()
                        })
                        .inner
                    {
                        action = Some(Action::Paste);
                    }
                    if icon_button(
                        ui,
                        "⇧",
                        "Export tileset",
                        "Save the active tileset as a PNG image",
                    )
                    .clicked()
                    {
                        action = Some(Action::Export);
                    }
                });
            });
        });
        action
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        tileset: &Tileset,
        action: &mut Option<Action>,
    ) {
        const CELL: f32 = 28.0;
        let spacing = ui.spacing().item_spacing.x.max(1.0);
        let columns = ((ui.available_width() + spacing) / (CELL + spacing))
            .floor()
            .max(1.0) as usize;
        let rows = tileset.tiles().len().div_ceil(columns);
        egui::ScrollArea::vertical().max_height(120.0).show_rows(ui, CELL, rows, |ui, visible| {
            for row in visible {
                ui.horizontal(|ui| {
                    for index in row * columns..((row + 1) * columns).min(tileset.tiles().len()) {
                        let id = index as u32;
                        let image = self.thumbnail(ui, doc, tileset, index);
                        let button = image.map_or_else(
                            || Button::new(if id == 0 { "∅" } else { "–" }),
                            |texture| Button::image(egui::Image::new((texture.id(), Vec2::splat(20.0)))),
                        );
                        let fg = id == doc.foreground_tile().id();
                        let bg = id == doc.background_tile().id();
                        let name = tileset.display_index(id).map_or_else(|| "Empty tile".to_owned(), |label| format!("Tile {label}"));
                        let usage = match (fg, bg) {
                            (true, true) => " • Foreground and background",
                            (true, false) => " • Foreground",
                            (false, true) => " • Background",
                            (false, false) => "",
                        };
                        let response = ui.add(button.selected(fg || bg).min_size(Vec2::splat(CELL)))
                            .on_hover_text(format!("{name}{usage}. Click for foreground, right-click for background."));
                        if response.clicked() || response.secondary_clicked() {
                            *action = Some(Action::Pick(TileEntry::new(id, false, false, false), response.secondary_clicked()));
                        }
                    }
                });
            }
        });
    }

    fn thumbnail(
        &mut self,
        ui: &Ui,
        doc: &Document,
        tileset: &Tileset,
        index: usize,
    ) -> Option<&TextureHandle> {
        if index == 0 {
            return None;
        }
        if let std::collections::hash_map::Entry::Vacant(entry) = self.thumbs.entry(index) {
            let source = tileset.tile(index)?.image()?;
            let sample = source.resize(20, 20).ok()?;
            let pixels = to_rgba(&sample, tile_palette(doc.sprite(), doc.frame())).ok()?;
            let texture = ui.ctx().load_texture(
                format!("tileset-thumbnail-{index}"),
                ColorImage::from_rgba_unmultiplied([20, 20], &pixels.to_bytes()),
                TextureOptions::NEAREST,
            );
            entry.insert(texture);
        }
        self.thumbs.get(&index)
    }
}

fn pixel_mode(mode: TilePixelMode) -> &'static str {
    match mode {
        TilePixelMode::Auto => "Auto",
        TilePixelMode::Manual => "Manual",
        TilePixelMode::Stack => "Stack",
    }
}
