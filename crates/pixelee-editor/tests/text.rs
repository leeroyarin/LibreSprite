// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/commands/cmd_paste_text.cpp`, `render_text` in
//! `src/app/util/freetype_utils.cpp`, `src/ft/face.h` and
//! `Editor::pasteImage`, with the metrics of `data/fonts/font.ttf` (Noto
//! Sans: 1000 units per em, `hhea` ascender 1069, descender -293, no line
//! gap, no `kern` table). Glyph pixels are not compared with FreeType.

use pixelee_codecs::Project;
use pixelee_core::{Depth, Image, LayerId, PaletteEntry, Rect, Rgba, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::text::{TextOptions, render_text};

const RED: Rgba = [255, 0, 0, 255];

fn font() -> Vec<u8> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/fonts/font.ttf");
    std::fs::read(path).expect("the repository font")
}

fn options(text: &str, size: u16, antialias: bool, color: Rgba) -> TextOptions {
    TextOptions {
        text: text.to_owned(),
        size,
        antialias,
        color,
    }
}

fn render(text: &str, size: u16, antialias: bool) -> Image {
    render_text(&font(), &options(text, size, antialias, RED)).unwrap()
}

fn pixel(image: &Image, x: u16, y: u16) -> Rgba {
    image.pixel(x, y).unwrap().try_into().unwrap()
}

fn pixels(image: &Image) -> Vec<Rgba> {
    (0..image.height())
        .flat_map(|y| (0..image.width()).map(move |x| (x, y)))
        .map(|(x, y)| pixel(image, x, y))
        .collect()
}

fn size(image: &Image) -> (u16, u16) {
    (image.width(), image.height())
}

#[test]
fn the_image_follows_the_font_metrics() {
    // At 100 pixels per em the baseline is at int(136.2) - 1 + int(-29.3)
    // = 106. "H" spans x 9.7 to 64.3 and y 0 to 71.4 with an advance of
    // 74.1, so its rectangle starts at floor(9.7) = 9 and 106 - ceil(71.4)
    // = 34, and is round(74.1) = 74 wide and 72 high.
    assert_eq!(size(&render("H", 100, true)), (74, 72));
    assert_eq!(size(&render("HH", 100, true)), (148, 72));
    // "." spans y -1.4 to 12.1, so its rectangle at x 74 + 7 is 27 wide
    // and 15 high from y 106 - 13 = 93, reaching 108.
    assert_eq!(size(&render("H.", 100, true)), (99, 74));
    // At 50 pixels per em: x 4.85 to 32.15, advance round(37.05) = 37,
    // and ceil(35.7) = 36 rows.
    assert_eq!(size(&render("H", 50, false)), (37, 36));
    // "g" at 10 pixels per em spans y -2.4 to 5.46: 6 + 3 rows.
    assert_eq!(size(&render("g", 10, true)), (6, 9));
}

#[test]
fn spaces_and_overhangs_do_not_widen_the_image() {
    // Glyphs without pixels add nothing to the bounds, so leading and
    // trailing spaces are trimmed.
    assert_eq!(render(" H ", 100, true), render("H", 100, true));
    // "_" spans x -0.2 to 44.6, but the image is as wide as its advance,
    // round(44.4) = 44, and the overhang is cut off.
    assert_eq!(size(&render("_", 100, true)), (44, 7));
}

#[test]
fn empty_text_and_unreadable_fonts_fail() {
    let font = font();
    for text in ["", " ", "   "] {
        let result = render_text(&font, &options(text, 12, true, RED));
        assert!(result.is_err(), "{text:?} should have no text");
    }
    let result = render_text(b"not a font", &options("H", 12, true, RED));
    assert!(result.is_err());
    let truncated = &font[..100];
    assert!(render_text(truncated, &options("H", 12, true, RED)).is_err());
}

#[test]
fn antialias_off_gives_only_opaque_or_transparent_pixels() {
    let image = render("Hello, world", 24, false);
    let colors = pixels(&image);
    assert!(colors.iter().all(|&c| c == RED || c[3] == 0));
    assert!(colors.contains(&RED));
    // Images start cleared to transparent black.
    assert!(colors.iter().all(|&c| c == RED || c == [0; 4]));
}

#[test]
fn antialias_on_gives_partial_alpha() {
    let smooth = render("H", 100, true);
    let sharp = render("H", 100, false);
    assert_eq!(size(&smooth), size(&sharp));
    let colors = pixels(&smooth);
    assert!(colors.iter().all(|c| c[..3] == RED[..3] || c[3] == 0));
    assert!(colors.iter().any(|c| (1..255).contains(&c[3])));
    // Column 0 is x 9 to 10, and the stem starts at x 9.7: about 30% is
    // covered. Monochrome misses its center.
    let edge = pixel(&smooth, 0, 10)[3];
    assert!((60..=90).contains(&edge), "edge alpha {edge}");
    assert_eq!(pixel(&sharp, 0, 10), [0; 4]);
    // Row 0 is y 71 to 72 and the glyph ends at 71.4.
    assert!((1..255).contains(&pixel(&smooth, 5, 0)[3]));
    assert_eq!(pixel(&sharp, 5, 0), [0; 4]);
    // Inside the left stem and on the crossbar both are opaque; between
    // the stems above the crossbar both are clear.
    for image in [&smooth, &sharp] {
        assert_eq!(pixel(image, 2, 10), RED);
        assert_eq!(pixel(image, 37, 34), RED);
        assert_eq!(pixel(image, 37, 10), [0; 4]);
    }
}

#[test]
fn the_color_alpha_scales_the_glyph_alpha() {
    let font = font();
    let color = [10, 20, 30, 128];
    let sharp = render_text(&font, &options("H", 40, false, color)).unwrap();
    let colors = pixels(&sharp);
    assert!(colors.iter().all(|&c| c == color || c == [0; 4]));
    assert!(colors.contains(&color));
    let smooth = render_text(&font, &options("H", 40, true, color)).unwrap();
    assert!(pixels(&smooth).iter().all(|c| c[3] <= 128));
}

#[test]
fn sizes_are_clamped_like_libresprite() {
    assert_eq!(render("H", 0, true), render("H", 1, true));
    // At 1 pixel per em the baseline is 0 and "H" fills one pixel.
    assert_eq!(size(&render("H", 1, true)), (1, 1));
    assert_eq!(render("i", 5000, false), render("i", 999, false));
    let larger = size(&render("H", 60, true));
    let smaller = size(&render("H", 30, true));
    assert!(larger.0 > smaller.0 && larger.1 > smaller.1);
}

#[test]
fn missing_characters_draw_the_missing_glyph() {
    let missing = render("\u{E000}", 40, true);
    assert_eq!(missing, render("\u{E001}", 40, true));
    assert!(pixels(&missing).iter().any(|c| c[3] > 0));
}

fn open(sprite: Sprite) -> (Document, LayerId) {
    let layer = sprite.layer_id_at(0).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    (document, layer)
}

/// A layer's value at a canvas point, in the sprite format.
fn value(document: &Document, layer: LayerId, (x, y): (u16, u16)) -> Vec<u8> {
    let sprite = document.sprite();
    let clear = match sprite.depth {
        Depth::Indexed => vec![sprite.transparent],
        depth => vec![0; depth.channels()],
    };
    let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
        return clear;
    };
    let u = u16::try_from(i32::from(x) - i32::from(cel.x));
    let v = u16::try_from(i32::from(y) - i32::from(cel.y));
    match (u, v) {
        (Ok(u), Ok(v)) => image.pixel(u, v).map_or(clear, <[u8]>::to_vec),
        _ => clear,
    }
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn paste_text_is_one_undo_step_in_the_middle_of_the_view() {
    let (mut document, layer) = open(Sprite::blank(200, 150, Depth::Rgba).unwrap());
    let revision = document.session().revision();
    document
        .paste_text(&font(), &options("H", 100, false, RED))
        .unwrap()
        .unwrap();
    // The 74 by 72 image goes to 100 - 37 = 63 and 75 - 36 = 39, and
    // becomes the selection.
    assert_eq!(document.selection(), Some(rect(63, 39, 74, 72)));
    assert_eq!(value(&document, layer, (63 + 2, 39 + 10)), RED);
    assert_eq!(value(&document, layer, (63 + 37, 39 + 10)), [0; 4]);
    assert!(document.session().revision() > revision);
    document.undo().unwrap();
    assert_eq!(value(&document, layer, (65, 49)), [0; 4]);
    assert_eq!(document.mask(), None);
    assert!(document.undo().is_none());

    // The view places the text.
    document.set_view(Some(rect(0, 0, 100, 100)));
    document
        .paste_text(&font(), &options("H", 100, false, RED))
        .unwrap()
        .unwrap();
    assert_eq!(document.selection(), Some(rect(13, 14, 74, 72)));
}

#[test]
fn failed_text_changes_nothing() {
    let (mut document, layer) = open(Sprite::blank(20, 20, Depth::Rgba).unwrap());
    let revision = document.session().revision();
    assert!(
        document
            .paste_text(b"bad", &options("H", 10, true, RED))
            .is_err()
    );
    assert!(
        document
            .paste_text(&font(), &options(" ", 10, true, RED))
            .is_err()
    );
    assert_eq!(document.session().revision(), revision);
    assert!(document.undo().is_none());
    assert_eq!(value(&document, layer, (10, 10)), [0; 4]);
}

#[test]
fn text_takes_the_indexed_format() {
    let mut sprite = Sprite::blank(200, 150, Depth::Indexed).unwrap();
    let palette = [[0, 0, 0, 255], [255, 255, 255, 255], RED];
    sprite.palettes.insert(
        0,
        palette
            .iter()
            .map(|&color| PaletteEntry { color, name: None })
            .collect(),
    );
    let (mut document, layer) = open(sprite);
    document
        .paste_text(&font(), &options("H", 100, false, RED))
        .unwrap()
        .unwrap();
    // Red maps to index 2; clear pixels become the transparent index 0
    // and are not dropped.
    assert_eq!(value(&document, layer, (65, 49)), [2]);
    assert_eq!(value(&document, layer, (100, 49)), [0]);
    for y in 39..39 + 72 {
        for x in 63..63 + 74 {
            let index = value(&document, layer, (x, y))[0];
            assert!(index == 0 || index == 2);
        }
    }
}

#[test]
fn text_takes_the_grayscale_format() {
    let (mut document, layer) = open(Sprite::blank(200, 150, Depth::Grayscale).unwrap());
    document
        .paste_text(&font(), &options("H", 100, true, [255, 255, 255, 255]))
        .unwrap()
        .unwrap();
    assert_eq!(value(&document, layer, (65, 49)), [255, 255]);
    let edge = value(&document, layer, (63, 49));
    assert_eq!(edge[0], 255);
    assert!((1..255).contains(&edge[1]));
}
