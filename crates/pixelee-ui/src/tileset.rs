// SPDX-License-Identifier: GPL-2.0-only

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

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
    Copy(Vec<u32>),
    Paste,
    Export,
}

#[derive(Default)]
pub(crate) struct Panel {
    key: Option<(usize, usize, u16, u64)>,
    thumbs: HashMap<usize, TextureHandle>,
    pub(crate) clipboard: Option<pixelee_editor::commands::tileset::TileClipboard>,
    selection: Option<BTreeSet<u32>>,
    anchor: Option<u32>,
}

impl Panel {
    pub(crate) fn show(&mut self, ui: &mut Ui, doc_id: usize, doc: &Document) -> Option<Action> {
        let (index, tileset) = doc.active_tileset()?;
        self.sync(doc_id, index, doc);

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
                    let ids = self.copy_ids(doc, tileset);
                    if ui
                        .add_enabled_ui(!ids.is_empty(), |ui| {
                            icon_button(
                                ui,
                                "⧉",
                                "Copy tiles",
                                "Copy selected tiles and their metadata",
                            )
                            .clicked()
                        })
                        .inner
                    {
                        action = Some(Action::Copy(ids));
                    }
                    if ui
                        .add_enabled_ui(self.clipboard.is_some(), |ui| {
                            icon_button(
                                ui,
                                "⇥",
                                "Paste tiles",
                                "Append the copied tiles to this tileset as one edit",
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

    fn sync(&mut self, doc_id: usize, index: usize, doc: &Document) {
        let key = (doc_id, index, doc.frame(), doc.session().revision());
        if self.key != Some(key) {
            self.key = Some(key);
            self.selection = None;
            self.anchor = None;
            self.thumbs.clear();
        } else if self.thumbs.len() > 192 {
            self.thumbs.clear();
        }
    }

    pub(crate) fn select_pasted(&mut self, doc_id: usize, doc: &Document, ids: Range<u32>) {
        if let Some((index, _)) = doc.active_tileset() {
            self.sync(doc_id, index, doc);
            self.anchor = Some(ids.start);
            self.selection = Some(ids.collect());
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_ids(&self) -> Option<&BTreeSet<u32>> {
        self.selection.as_ref()
    }

    fn copy_ids(&self, doc: &Document, tileset: &Tileset) -> Vec<u32> {
        match &self.selection {
            Some(ids) => ids
                .iter()
                .copied()
                .filter(|&id| copyable(tileset, id))
                .collect(),
            None => {
                let id = doc.foreground_tile().id();
                copyable(tileset, id).then_some(id).into_iter().collect()
            }
        }
    }

    fn select(&mut self, id: u32, foreground: u32, modifiers: egui::Modifiers) {
        if modifiers.shift {
            let Some(anchor) = self
                .anchor
                .or((foreground != 0).then_some(foreground))
                .or((id != 0).then_some(id))
            else {
                self.selection = Some(BTreeSet::new());
                return;
            };
            self.anchor = Some(anchor);
            let start = id.min(anchor).max(1);
            let end = id.max(anchor);
            self.selection = Some((start..=end).collect());
        } else if modifiers.command || modifiers.ctrl {
            let selection = self.selection.get_or_insert_with(|| {
                (foreground != 0)
                    .then_some(foreground)
                    .into_iter()
                    .collect()
            });
            if !selection.remove(&id) && id != 0 {
                selection.insert(id);
            }
            self.anchor = (id != 0).then_some(id);
        } else {
            self.anchor = (id != 0).then_some(id);
            self.selection = Some(self.anchor.into_iter().collect());
        }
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
                        let selected = self.selection.as_ref().is_some_and(|ids| ids.contains(&id));
                        let response = ui.add(button.selected(selected || fg || bg).min_size(Vec2::splat(CELL)))
                            .on_hover_text(format!("{name}{usage}. Click for foreground, right-click for background. Shift-click selects a range. Ctrl-click or Command-click toggles a tile."));
                        if response.secondary_clicked() {
                            *action = Some(Action::Pick(TileEntry::new(id, false, false, false), true));
                        } else if response.clicked() {
                            let modifiers = ui.input(|input| input.modifiers);
                            self.select(id, doc.foreground_tile().id(), modifiers);
                            if !modifiers.shift && !modifiers.command && !modifiers.ctrl {
                                *action = Some(Action::Pick(TileEntry::new(id, false, false, false), false));
                            }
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

fn copyable(tileset: &Tileset, id: u32) -> bool {
    id > 0
        && tileset
            .tile(id as usize)
            .is_some_and(|tile| tile.image().is_some())
}

fn pixel_mode(mode: TilePixelMode) -> &'static str {
    match mode {
        TilePixelMode::Auto => "Auto",
        TilePixelMode::Manual => "Manual",
        TilePixelMode::Stack => "Stack",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    #[test]
    fn range_then_toggle_keeps_only_the_requested_tile_ids() {
        let mut panel = Panel::default();
        panel.select(2, 1, Modifiers::NONE);
        panel.select(5, 2, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::from([2, 3, 4, 5])));
        panel.select(3, 2, Modifiers::CTRL);
        assert_eq!(panel.selection, Some(BTreeSet::from([2, 4, 5])));
        panel.select(0, 2, Modifiers::NONE);
        assert_eq!(panel.selection, Some(BTreeSet::new()));
    }

    #[test]
    fn shift_selection_handles_empty_foreground_and_empty_tile() {
        let mut panel = Panel::default();
        panel.select(0, 0, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::new()));
        assert_eq!(panel.anchor, None);

        panel.select(4, 0, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::from([4])));
        assert_eq!(panel.anchor, Some(4));

        panel.select(0, 0, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::from([1, 2, 3, 4])));

        // Without an anchor, Shift starts from the foreground tile.
        let mut panel = Panel::default();
        panel.select(5, 3, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::from([3, 4, 5])));
        assert_eq!(panel.anchor, Some(3));
        panel.select(1, 0, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::from([1, 2, 3])));
    }

    #[test]
    fn toggle_starts_from_the_foreground_and_never_adds_the_empty_tile() {
        let mut panel = Panel::default();
        panel.select(4, 2, Modifiers::CTRL);
        assert_eq!(panel.selection, Some(BTreeSet::from([2, 4])));
        assert_eq!(panel.anchor, Some(4));
        panel.select(0, 2, Modifiers::COMMAND);
        assert_eq!(panel.selection, Some(BTreeSet::from([2, 4])));
        assert_eq!(panel.anchor, None);
        panel.select(6, 2, Modifiers::SHIFT);
        assert_eq!(panel.selection, Some(BTreeSet::from([2, 3, 4, 5, 6])));

        let mut panel = Panel::default();
        panel.select(3, 0, Modifiers::CTRL);
        assert_eq!(panel.selection, Some(BTreeSet::from([3])));
    }

    #[test]
    fn copy_ids_and_select_pasted_sync_with_document_revisions() {
        use pixelee_codecs::Project;
        use pixelee_core::{Depth, Image, Layer, Sprite};

        let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        let mut tileset = Tileset::new(0, "Tiles", 2, 2, Depth::Rgba).unwrap();
        for _ in 0..3 {
            let img = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
            tileset.push_tile(img).unwrap();
        }
        let index = sprite.add_tileset(tileset).unwrap();
        sprite
            .add_layer(Layer::tilemap("Map", index as u32), 0)
            .unwrap();
        let mut doc = Document::new(Project::new(sprite));
        doc.set_foreground_tile(TileEntry::new(2, false, false, false));

        let mut panel = Panel::default();
        assert_eq!(
            panel.copy_ids(&doc, doc.active_tileset().unwrap().1),
            vec![2]
        );

        doc.set_foreground_tile(TileEntry::new(0, false, false, false));
        assert_eq!(
            panel.copy_ids(&doc, doc.active_tileset().unwrap().1),
            Vec::<u32>::new()
        );
        doc.set_foreground_tile(TileEntry::new(9, false, false, false));
        assert_eq!(
            panel.copy_ids(&doc, doc.active_tileset().unwrap().1),
            Vec::<u32>::new()
        );

        panel.select_pasted(1, &doc, 2..6);
        assert_eq!(
            panel.copy_ids(&doc, doc.active_tileset().unwrap().1),
            vec![2, 3],
            "missing tiles are skipped"
        );
        panel.select_pasted(1, &doc, 2..4);
        assert_eq!(
            panel.copy_ids(&doc, doc.active_tileset().unwrap().1),
            vec![2, 3]
        );
        panel.select(1, 0, Modifiers::SHIFT);
        assert_eq!(
            panel.selection,
            Some(BTreeSet::from([1, 2])),
            "Shift extends from the paste"
        );
        panel.select_pasted(1, &doc, 2..4);
        panel.sync(1, index, &doc);
        assert_eq!(panel.selection, Some(BTreeSet::from([2, 3])));

        panel.sync(2, index, &doc);
        assert_eq!(panel.selection, None);
        assert_eq!(panel.anchor, None);
    }
}
