// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/commands/cmd_change_pixel_format.cpp`,
//! `src/app/cmd/set_pixel_format.cpp`,
//! `src/app/commands/cmd_color_quantization.cpp`, `src/app/cmd/set_palette.cpp`
//! and `src/render/quantization.cpp`.

use pixelee_codecs::Project;
use pixelee_core::quantize::Dithering;
use pixelee_core::{Cel, Depth, Image, LayerId, PaletteEntry, Rgba, Sprite};
use pixelee_editor::commands::color_mode::PaletteTarget;
use pixelee_editor::{Document, Region};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn palette(colors: &[Rgba]) -> Vec<PaletteEntry> {
    colors
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
        .collect()
}

fn colors(entries: &[PaletteEntry]) -> Vec<Rgba> {
    entries.iter().map(|entry| entry.color).collect()
}

/// An RGBA sprite with one transparent layer holding `frames`, one image of
/// 2x2 pixels per frame.
fn open(frames: &[[Rgba; 4]]) -> (Document, LayerId) {
    let mut sprite = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    for (index, pixels) in frames.iter().enumerate() {
        sprite.append_frame(100).unwrap();
        let image = Image::from_bytes(2, 2, Depth::Rgba, pixels.concat()).unwrap();
        sprite
            .set_cel(index as u16, layer, Cel::image(image))
            .unwrap();
    }
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    (document, layer)
}

#[test]
fn color_mode_change_is_one_undo_step() {
    let (mut document, layer) = open(&[[BLACK, RED, CLEAR, BLUE]]);
    let mut sprite = document.sprite().clone();
    sprite
        .palettes
        .insert(0, palette(&[BLACK, WHITE, RED, BLUE]));
    document.replace_sprite(sprite).unwrap();
    let before = document.sprite().clone();

    let edit = document
        .set_color_mode(Depth::Indexed, Dithering::Ordered)
        .unwrap()
        .expect("the color mode changes");
    assert_eq!(edit.region, Region::Document);
    let sprite = document.sprite();
    assert_eq!(sprite.depth, Depth::Indexed);
    // The transparent index 0 is never picked on transparent layers, so black
    // maps to the nearest other entry, blue (116281 against red 864900).
    assert_eq!(sprite.image(0, layer).unwrap().to_bytes(), [3, 2, 0, 3]);
    let converted = sprite.clone();

    // Changing to the same mode does nothing.
    let revision = document.session().revision();
    assert!(
        document
            .set_color_mode(Depth::Indexed, Dithering::None)
            .unwrap()
            .is_none()
    );
    assert_eq!(document.session().revision(), revision);

    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &before);
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &converted);

    // Back to RGBA through the session: the palette colors, and index 0 is
    // transparent on this layer.
    document
        .session_mut()
        .set_color_mode(Depth::Rgba, Dithering::None)
        .unwrap()
        .expect("the color mode changes");
    assert_eq!(
        document.sprite().image(0, layer).unwrap().to_bytes(),
        [BLUE, RED, CLEAR, BLUE].concat()
    );
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &converted);
}

#[test]
fn a_failed_color_mode_change_leaves_no_step() {
    let (mut document, _) = open(&[[RED; 4]]);
    let before = document.sprite().clone();
    let revision = document.session().revision();
    assert!(
        document
            .set_color_mode(Depth::Indexed, Dithering::None)
            .is_err()
    );
    assert_eq!(document.sprite(), &before);
    assert_eq!(document.session().revision(), revision);
    assert!(document.undo().is_none());
}

#[test]
fn palette_from_sprite_replaces_the_palette_of_the_current_frame() {
    let (mut document, _) = open(&[[BLACK, RED, BLACK, CLEAR], [BLUE, CLEAR, CLEAR, CLEAR]]);
    let mut sprite = document.sprite().clone();
    sprite.palettes.insert(0, palette(&[WHITE]));
    sprite.palettes.insert(1, palette(&[WHITE, WHITE]));
    document.replace_sprite(sprite).unwrap();
    document.set_frame(1);
    let before = document.sprite().clone();

    // Black twice, red and blue from both frames; the transparent index 0
    // stays black and the median cut gives red and (0, 0, 82).
    let edit = document
        .palette_from_sprite(PaletteTarget::New(3), false)
        .unwrap()
        .expect("the palette changes");
    assert_eq!(edit.region, Region::Document);
    let sprite = document.sprite();
    assert_eq!(colors(sprite.palette(1)), [BLACK, RED, [0, 0, 82, 255]]);
    assert_eq!(colors(sprite.palette(0)), [WHITE]);

    // The same palette again is no change.
    assert!(
        document
            .palette_from_sprite(PaletteTarget::New(3), false)
            .unwrap()
            .is_none()
    );

    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &before);

    // Frame 0 uses the palette at frame 0. Zero colors means one, and a
    // one-entry palette has no transparent entry, so it is the mean of every
    // sample: 255 * (31 / 4) / 31 = 57 for red and blue.
    document.set_frame(0);
    document
        .palette_from_sprite(PaletteTarget::New(0), false)
        .unwrap()
        .expect("the palette changes");
    assert_eq!(colors(document.sprite().palette(0)), [[57, 0, 57, 255]]);
    assert_eq!(colors(document.sprite().palette(1)), [WHITE, WHITE]);
}

#[test]
fn palette_from_sprite_fills_picked_entries() {
    let (mut document, _) = open(&[[BLACK, RED, BLACK, BLUE]]);
    let mut sprite = document.sprite().clone();
    sprite.palettes.insert(0, palette(&[WHITE; 4]));
    document.replace_sprite(sprite).unwrap();

    // Two picks: one entry for the transparent index and one median-cut box
    // over every sample, 255 * (31 / 4) / 31 = 57 for red and blue.
    document
        .palette_from_sprite(
            PaletteTarget::Entries(vec![false, true, true, false]),
            false,
        )
        .unwrap()
        .expect("the palette changes");
    assert_eq!(
        colors(document.sprite().palette(0)),
        [WHITE, BLACK, [57, 0, 57, 255], WHITE]
    );

    // No picks is no change, and picks past the palette are refused.
    let before = document.sprite().clone();
    assert!(
        document
            .palette_from_sprite(PaletteTarget::Entries(vec![false; 4]), false)
            .unwrap()
            .is_none()
    );
    assert!(
        document
            .palette_from_sprite(PaletteTarget::Entries(vec![true; 5]), false)
            .is_err()
    );
    assert_eq!(document.sprite(), &before);
}
