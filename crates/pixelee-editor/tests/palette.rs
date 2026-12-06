// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's `doc/palette.cpp`
//! (`resize`, `makeGradient`, `findExactMatch`, `findBestfit`, `remap`),
//! `doc/remap.cpp`, `doc/sort_palette.cpp`, `gfx/hsv.cpp`, `gfx/rgb.cpp`,
//! `app/ui/palette_view.cpp` (`clearSelection`, `dropColors`),
//! `app/ui/color_bar.cpp` (`onRemapButtonClick`, `onPaletteViewPasteColors`,
//! `onReverseColors`, `onSortBy`, `onGradient`) and
//! `app/commands/cmd_palette_editor.cpp`, `cmd_palette_size.cpp`,
//! `cmd_add_color.cpp` and `cmd_change_color.cpp`.

use pixelee_codecs::Project;
use pixelee_core::{Cel, CelData, Depth, Image, PaletteEntry, Rgba, Sprite};
use pixelee_editor::commands::palette::{
    ColorChannel, ColorModel, IndexStep, MAX_PALETTE_SIZE, PaletteCommand, PaletteSort,
    palette_remap, remap_is_for_8bit, step_color_index,
};
use pixelee_editor::{Document, Region};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const A: Rgba = [10, 0, 0, 255];
const B: Rgba = [20, 0, 0, 255];
const C: Rgba = [30, 0, 0, 255];
const D: Rgba = [40, 0, 0, 255];
const E: Rgba = [50, 0, 0, 255];
const X: Rgba = [0, 10, 0, 255];
const Y: Rgba = [0, 20, 0, 255];
const Z: Rgba = [0, 30, 0, 255];

fn entries(colors: &[Rgba]) -> Vec<PaletteEntry> {
    colors
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
        .collect()
}

/// A one-row indexed sprite with one layer and frame.
fn indexed(palette: &[Rgba], pixels: &[u8]) -> Document {
    let width = pixels.len() as u16;
    let mut sprite = Sprite::empty(width, 1, Depth::Indexed).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    sprite.palettes.insert(0, entries(palette));
    let image = Image::from_bytes(width, 1, Depth::Indexed, pixels.to_vec()).unwrap();
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    document
}

fn colors(document: &Document) -> Vec<Rgba> {
    document
        .sprite()
        .palette(document.frame())
        .iter()
        .map(|entry| entry.color)
        .collect()
}

fn pixels(document: &Document, frame: u16) -> Vec<u8> {
    let sprite = document.sprite();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.image(frame, layer).unwrap().to_bytes()
}

/// Runs `command` on a palette and returns the new colors, checking that
/// the edit is one undo step.
fn edited(palette: &[Rgba], command: PaletteCommand) -> Vec<Rgba> {
    let mut document = indexed(palette, &[0]);
    let edit = document.edit_palette(command).unwrap().expect("a change");
    assert_eq!(edit.region, Region::Document);
    let result = colors(&document);
    document.undo().unwrap();
    assert_eq!(colors(&document), palette);
    assert!(document.undo().is_none());
    result
}

fn unchanged(palette: &[Rgba], command: PaletteCommand) {
    let mut document = indexed(palette, &[0]);
    let revision = document.session().revision();
    assert_eq!(document.edit_palette(command).unwrap(), None);
    assert_eq!(document.session().revision(), revision);
    assert!(document.undo().is_none());
}

#[test]
fn palette_size_pads_with_black_and_keeps_one_entry() {
    assert_eq!(
        edited(&[RED, GREEN, BLUE], PaletteCommand::Resize(5)),
        [RED, GREEN, BLUE, BLACK, BLACK]
    );
    assert_eq!(
        edited(&[RED, GREEN, BLUE], PaletteCommand::Resize(0)),
        [RED]
    );
    unchanged(&[RED, GREEN, BLUE], PaletteCommand::Resize(3));
    unchanged(&[RED], PaletteCommand::Resize(0));

    let grown = edited(&[RED], PaletteCommand::Resize(256));
    assert_eq!(grown.len(), 256);
    assert_eq!(grown[255], BLACK);
    let shrunk = edited(&grown, PaletteCommand::Resize(1));
    assert_eq!(shrunk, [RED]);

    let mut document = indexed(&[RED], &[0]);
    assert!(
        document
            .edit_palette(PaletteCommand::Resize(MAX_PALETTE_SIZE + 1))
            .is_err()
    );
    assert_eq!(colors(&document), [RED]);
    assert!(document.undo().is_none());
}

#[test]
fn set_add_and_entry_colors() {
    assert_eq!(
        edited(&[RED], PaletteCommand::Set(entries(&[GREEN, BLUE]))),
        [GREEN, BLUE]
    );
    unchanged(&[RED, GREEN], PaletteCommand::Set(entries(&[RED, GREEN])));
    let mut document = indexed(&[RED], &[0]);
    assert!(document.edit_palette(PaletteCommand::Set(vec![])).is_err());

    // Add Color appends only colors that the palette lacks.
    assert_eq!(edited(&[RED], PaletteCommand::Add(GREEN)), [RED, GREEN]);
    unchanged(&[RED, GREEN], PaletteCommand::Add(GREEN));

    assert_eq!(
        edited(
            &[RED, GREEN, BLUE],
            PaletteCommand::SetEntries {
                picks: vec![0, 2, 2],
                color: WHITE,
            }
        ),
        [WHITE, GREEN, WHITE]
    );
    let mut document = indexed(&[RED], &[0]);
    let bad = PaletteCommand::SetEntries {
        picks: vec![1],
        color: WHITE,
    };
    assert!(document.edit_palette(bad).is_err());

    // Names stay with their entries.
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    sprite.palettes.insert(
        0,
        vec![PaletteEntry {
            color: RED,
            name: Some("Ruby".into()),
        }],
    );
    let mut document = Document::new(Project::new(sprite));
    let edit = document
        .edit_palette(PaletteCommand::SetEntries {
            picks: vec![0],
            color: BLUE,
        })
        .unwrap()
        .unwrap();
    assert_eq!(edit.region, Region::Metadata);
    assert_eq!(
        document.sprite().palette(0),
        [PaletteEntry {
            color: BLUE,
            name: Some("Ruby".into()),
        }]
    );
}

#[test]
fn sprites_without_a_palette_get_one_at_frame_zero() {
    let mut document = Document::new(Project::new(Sprite::blank(2, 2, Depth::Rgba).unwrap()));
    let edit = document
        .edit_palette(PaletteCommand::Add(RED))
        .unwrap()
        .unwrap();
    assert_eq!(edit.region, Region::Metadata);
    assert_eq!(document.sprite().palettes.keys().collect::<Vec<_>>(), [&0]);
    assert_eq!(colors(&document), [RED]);
    document.undo().unwrap();
    assert!(document.sprite().palettes.is_empty());
}

#[test]
fn edits_change_the_palette_shown_at_the_frame() {
    let mut document = indexed(&[RED], &[0]);
    for _ in 0..3 {
        document.add_frame().unwrap();
    }
    let mut sprite = document.sprite().clone();
    sprite.palettes.insert(2, entries(&[GREEN]));
    document.session_mut().replace_sprite(sprite).unwrap();

    document.set_frame(3);
    document
        .edit_palette(PaletteCommand::Add(BLUE))
        .unwrap()
        .unwrap();
    let sprite = document.sprite();
    assert_eq!(sprite.palette_frame(3), 2);
    assert_eq!(sprite.palettes[&2], entries(&[GREEN, BLUE]));
    assert_eq!(sprite.palettes[&0], entries(&[RED]));
}

#[test]
fn remove_closes_the_gap_and_keeps_one_entry() {
    assert_eq!(
        edited(&[A, B, C, D, E], PaletteCommand::Remove(vec![1, 3])),
        [A, C, E]
    );
    // Removing every entry keeps the first one, as `clearSelection` does.
    assert_eq!(edited(&[A, B], PaletteCommand::Remove(vec![0, 1])), [A]);
    unchanged(&[A], PaletteCommand::Remove(vec![0]));
    assert_eq!(
        edited(&[A, B, C], PaletteCommand::Remove(vec![0, 1, 2])),
        [A]
    );
    unchanged(&[A, B], PaletteCommand::Remove(vec![]));
}

#[test]
fn drag_and_drop_moves_and_copies_entries() {
    let palette = [A, B, C, D, E];
    let moved = |picks: Vec<usize>, before| PaletteCommand::Move { picks, before };
    let copied = |picks: Vec<usize>, before| PaletteCommand::Copy { picks, before };

    // `create_remap_to_move_picks` gives [2, 0, 3, 1, 4].
    assert_eq!(edited(&palette, moved(vec![1, 3], 0)), [B, D, A, C, E]);
    // [2, 0, 1, 3, 4].
    assert_eq!(edited(&palette, moved(vec![0], 3)), [B, C, A, D, E]);
    // A drop past the end grows the palette first.
    assert_eq!(
        edited(&[A, B, C], moved(vec![0], 5)),
        [B, C, BLACK, BLACK, A]
    );
    unchanged(&palette, moved(vec![1], 1));
    unchanged(&palette, moved(vec![], 0));

    assert_eq!(
        edited(&[A, B, C, D], copied(vec![0, 2], 4)),
        [A, B, C, D, A, C]
    );
    // `create_remap_to_expand_palette(6, 2, 1)` gives [0, 3, 4, 5].
    assert_eq!(
        edited(&[A, B, C, D], copied(vec![0, 2], 1)),
        [A, A, C, B, C, D]
    );
    assert_eq!(edited(&[A], copied(vec![0], 2)), [A, BLACK, A]);

    let mut document = indexed(&palette, &[0]);
    assert!(document.edit_palette(moved(vec![5], 0)).is_err());
}

#[test]
fn paste_writes_over_the_targets_and_appends() {
    let paste = |copied: &[Rgba], targets: Vec<usize>| PaletteCommand::Paste {
        entries: entries(copied),
        targets,
    };
    assert_eq!(
        edited(&[A, B, C, D], paste(&[X, Y, Z], vec![1])),
        [A, X, Y, Z]
    );
    assert_eq!(
        edited(&[A, B, C, D], paste(&[X, Y], vec![3])),
        [A, B, C, X, Y]
    );
    assert_eq!(
        edited(&[A, B, C, D], paste(&[X, Y, Z], vec![0, 2])),
        [X, B, Y, Z]
    );
    unchanged(&[A, B], paste(&[X], vec![]));
    unchanged(&[A, B], paste(&[], vec![0]));
}

#[test]
fn reverse_and_sort_move_the_picked_entries() {
    assert_eq!(
        edited(&[A, B, C, D, E], PaletteCommand::Reverse(vec![1, 2, 4])),
        [A, E, C, D, B]
    );
    // Fewer than two picks reverse everything.
    assert_eq!(
        edited(&[A, B, C, D, E], PaletteCommand::Reverse(vec![2])),
        [E, D, C, B, A]
    );

    let sort = |picks: Vec<usize>, by, ascending| PaletteCommand::Sort {
        picks,
        by,
        ascending,
    };
    // Luma: white 255, red 54, green 182, blue 18, black 0.
    let palette = [WHITE, RED, GREEN, BLUE, BLACK];
    assert_eq!(
        edited(&palette, sort(vec![], PaletteSort::Luma, true)),
        [BLACK, BLUE, RED, GREEN, WHITE]
    );
    assert_eq!(
        edited(&palette, sort(vec![], PaletteSort::Luma, false)),
        [WHITE, GREEN, RED, BLUE, BLACK]
    );
    // Hue: green 120, blue 240 and the rest 0; equal keys keep their order.
    let palette = [GREEN, WHITE, RED, BLUE, BLACK];
    assert_eq!(
        edited(&palette, sort(vec![], PaletteSort::Hue, true)),
        [WHITE, RED, BLACK, GREEN, BLUE]
    );
    assert_eq!(
        edited(&palette, sort(vec![], PaletteSort::Hue, false)),
        [BLUE, GREEN, WHITE, RED, BLACK]
    );
    // Only the picked entries move.
    let palette = [WHITE, RED, GREEN, BLUE, BLACK];
    assert_eq!(
        edited(&palette, sort(vec![1, 2, 3], PaletteSort::Red, true)),
        [WHITE, GREEN, BLUE, RED, BLACK]
    );
    unchanged(&palette, sort(vec![1, 2, 3], PaletteSort::Red, false));
    // Lightness and saturation.
    let grays = [[200, 100, 0, 255], [10, 10, 10, 255], [255, 255, 0, 255]];
    assert_eq!(
        edited(&grays, sort(vec![], PaletteSort::Lightness, true)),
        [grays[1], grays[0], grays[2]]
    );
    assert_eq!(
        edited(&grays, sort(vec![], PaletteSort::Saturation, true)),
        [grays[1], grays[0], grays[2]]
    );
}

#[test]
fn gradient_ramps_an_unbroken_range() {
    let start = [0, 0, 0, 0];
    let end = [255, 100, 10, 255];
    assert_eq!(
        edited(
            &[start, RED, RED, RED, end],
            PaletteCommand::Gradient(vec![0, 1, 2, 3, 4])
        ),
        [
            start,
            [63, 25, 2, 63],
            [127, 50, 5, 127],
            [191, 75, 7, 191],
            end
        ]
    );
    // Division truncates toward zero on the way down.
    assert_eq!(
        edited(
            &[end, RED, RED, RED, start],
            PaletteCommand::Gradient(vec![0, 1, 2, 3, 4])
        ),
        [
            end,
            [192, 75, 8, 192],
            [128, 50, 5, 128],
            [64, 25, 3, 64],
            start
        ]
    );
    unchanged(&[start, RED, end], PaletteCommand::Gradient(vec![0, 2]));
    unchanged(&[start, RED, end], PaletteCommand::Gradient(vec![1, 2]));
}

#[test]
fn palette_editor_channels() {
    let set = |model, channel, value| PaletteCommand::SetChannel {
        picks: vec![0, 1],
        model,
        channel,
        value,
    };
    assert_eq!(
        edited(
            &[RED, BLUE],
            set(ColorModel::Rgb, ColorChannel::Green, 77.0)
        ),
        [[255, 77, 0, 255], [0, 77, 255, 255]]
    );
    assert_eq!(
        edited(&[RED, BLUE], set(ColorModel::Hsv, ColorChannel::Hue, 120.0)),
        [GREEN, GREEN]
    );
    assert_eq!(
        edited(
            &[RED, BLUE],
            set(ColorModel::Hsv, ColorChannel::Saturation, 50.0)
        ),
        [[255, 128, 128, 255], [128, 128, 255, 255]]
    );
    assert_eq!(
        edited(
            &[RED, BLUE],
            set(ColorModel::Hsv, ColorChannel::Value, 50.0)
        ),
        [[128, 0, 0, 255], [0, 0, 128, 255]]
    );
    assert_eq!(
        edited(&[RED, BLUE], set(ColorModel::Rgb, ColorChannel::Alpha, 7.0)),
        [[255, 0, 0, 7], [0, 0, 255, 7]]
    );
    let mut document = indexed(&[RED], &[0]);
    assert!(
        document
            .edit_palette(set(ColorModel::Rgb, ColorChannel::Hue, 1.0))
            .is_err()
    );

    let shift = |model, deltas| PaletteCommand::ShiftChannels {
        picks: vec![0],
        model,
        deltas,
    };
    assert_eq!(
        edited(
            &[[250, 5, 0, 100]],
            shift(ColorModel::Rgb, [10, -10, 300, -300])
        ),
        [[255, 0, 255, 0]]
    );
    assert_eq!(
        edited(&[RED], shift(ColorModel::Hsv, [240, 0, 0, 0])),
        [BLUE]
    );
    // -60 degrees wraps to 300.
    assert_eq!(
        edited(&[RED], shift(ColorModel::Hsv, [-60, 0, 0, 0])),
        [[255, 0, 255, 255]]
    );
    assert_eq!(
        edited(&[RED], shift(ColorModel::Hsv, [0, -50, -50, -55])),
        [[128, 64, 64, 200]]
    );
}

#[test]
fn remap_moves_pixels_and_the_transparent_index_in_one_step() {
    let old = [A, B, C, D, E];
    let mut document = indexed(&old, &[0, 1, 2, 3, 4]);
    document
        .edit_palette(PaletteCommand::Move {
            picks: vec![0],
            before: 3,
        })
        .unwrap()
        .unwrap();
    // Editing the palette does not change pixels.
    assert_eq!(colors(&document), [B, C, A, D, E]);
    assert_eq!(pixels(&document, 0), [0, 1, 2, 3, 4]);

    // The mask color A moved to 2, so the remap is [2, 0, 1, 3, 4].
    let edit = document
        .remap_palette_colors(&entries(&old))
        .unwrap()
        .unwrap();
    assert_eq!(edit.region, Region::Document);
    assert_eq!(pixels(&document, 0), [2, 0, 1, 3, 4]);
    assert_eq!(document.sprite().transparent, 2);

    document.undo().unwrap();
    assert_eq!(pixels(&document, 0), [0, 1, 2, 3, 4]);
    assert_eq!(document.sprite().transparent, 0);
    assert_eq!(colors(&document), [B, C, A, D, E]);

    // Nothing to do when the palette did not change.
    let mut document = indexed(&old, &[0, 1, 2, 3, 4]);
    assert_eq!(document.remap_palette_colors(&entries(&old)).unwrap(), None);
}

#[test]
fn remap_uses_the_best_fit_for_removed_colors() {
    let old = [BLACK, RED, GREEN, BLUE];
    let new = [BLACK, RED, BLUE];
    // Green has no exact match; blue is closer than red, and the mask is
    // skipped. Blue moves from 3 to 2.
    assert_eq!(
        palette_remap(&entries(&old), &entries(&new), Some(0), true),
        [0, 1, 2, 2]
    );
    // Without a mask black can be chosen: blue and red are no closer to
    // green, so the first match stays. Indices past the end of the old
    // palette map to 0.
    assert_eq!(
        palette_remap(
            &entries(&[GREEN]),
            &entries(&[BLACK, BLUE, RED]),
            None,
            true
        ),
        [0, 0, 0]
    );
    assert_eq!(
        palette_remap(&entries(&[RED, GREEN]), &entries(&[BLUE, RED]), None, true),
        [1, 0]
    );
    // Transparent colors take the mask.
    assert_eq!(
        palette_remap(
            &entries(&[RED, CLEAR]),
            &entries(&[RED, GREEN]),
            Some(0),
            true
        ),
        [0, 0]
    );

    let mut document = indexed(&old, &[0, 1, 2, 3, 3]);
    document
        .edit_palette(PaletteCommand::Remove(vec![2]))
        .unwrap()
        .unwrap();
    document
        .remap_palette_colors(&entries(&old))
        .unwrap()
        .unwrap();
    assert_eq!(pixels(&document, 0), [0, 1, 2, 2, 2]);
    assert_eq!(document.sprite().transparent, 0);
}

#[test]
fn remaps_reach_every_frame_and_map_linked_cels_once() {
    let mut document = indexed(&[RED, GREEN], &[0, 1]);
    let mut sprite = document.sprite().clone();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let linked = Cel {
        data: CelData::Link(0),
        ..sprite.cel(0, layer).unwrap().clone()
    };
    sprite.set_cel(1, layer, linked).unwrap();
    let image = Image::from_bytes(2, 1, Depth::Indexed, vec![1, 1]).unwrap();
    sprite.set_cel(2, layer, Cel::image(image)).unwrap();
    sprite.transparent = 5;
    document.session_mut().replace_sprite(sprite).unwrap();

    document
        .edit_palette(PaletteCommand::Reverse(vec![]))
        .unwrap()
        .unwrap();
    document
        .remap_palette_colors(&entries(&[RED, GREEN]))
        .unwrap()
        .unwrap();
    assert_eq!(pixels(&document, 0), [1, 0]);
    assert_eq!(pixels(&document, 1), [1, 0]);
    assert_eq!(pixels(&document, 2), [0, 0]);
    // Index 5 is past the end of the remap and stays.
    assert_eq!(document.sprite().transparent, 5);
}

#[test]
fn remaps_and_transparent_indices_need_an_indexed_sprite() {
    let mut document = Document::new(Project::new(Sprite::blank(1, 1, Depth::Rgba).unwrap()));
    assert_eq!(document.set_transparent_index(3).unwrap(), None);
    assert_eq!(
        document.remap_palette_colors(&entries(&[RED])).unwrap(),
        None
    );

    let mut document = indexed(&[RED, GREEN], &[0]);
    let edit = document.set_transparent_index(1).unwrap().unwrap();
    assert_eq!(edit.region, Region::Document);
    assert_eq!(document.sprite().transparent, 1);
    assert_eq!(document.set_transparent_index(1).unwrap(), None);
    document.undo().unwrap();
    assert_eq!(document.sprite().transparent, 0);
}

#[test]
fn eight_bit_remaps() {
    assert!(remap_is_for_8bit(&[1, 0, 2]));
    assert!(!remap_is_for_8bit(&[0, 300]));
    let mut remap: Vec<usize> = (0..300).collect();
    remap[256] = 3;
    assert!(!remap_is_for_8bit(&remap));
}

#[test]
fn large_palettes_move_their_last_entries() {
    let palette: Vec<Rgba> = (0..=255u8).map(|i| [i, 0, 0, 255]).collect();
    let moved = edited(
        &palette,
        PaletteCommand::Move {
            picks: vec![255],
            before: 0,
        },
    );
    assert_eq!(moved[0], [255, 0, 0, 255]);
    assert_eq!(moved[1], [0, 0, 0, 255]);
    assert_eq!(moved[255], [254, 0, 0, 255]);
    let pasted = edited(
        &palette,
        PaletteCommand::Paste {
            entries: entries(&[X, Y]),
            targets: vec![255],
        },
    );
    assert_eq!(pasted.len(), 257);
    assert_eq!(&pasted[255..], [X, Y]);
}

#[test]
fn change_color_steps_through_the_palette() {
    let palette = entries(&[BLACK, RED, GREEN]);
    assert_eq!(step_color_index(&palette, RED, IndexStep::Next), Some(2));
    assert_eq!(
        step_color_index(&palette, RED, IndexStep::Previous),
        Some(0)
    );
    assert_eq!(step_color_index(&palette, GREEN, IndexStep::Next), None);
    assert_eq!(step_color_index(&palette, BLACK, IndexStep::Previous), None);
    // Colors outside the palette start from their best fit, never index 0.
    assert_eq!(
        step_color_index(&palette, [250, 0, 0, 255], IndexStep::Next),
        Some(2)
    );
    assert_eq!(
        step_color_index(&palette, [1, 1, 1, 255], IndexStep::Previous),
        Some(0)
    );
    assert_eq!(step_color_index(&[], RED, IndexStep::Next), None);
}
