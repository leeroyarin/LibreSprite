// SPDX-License-Identifier: GPL-2.0-only

//! Fill and Stroke, New Layer via Copy and Cut, and Paste Special (P27).

use pixelee_codecs::Project;
use pixelee_core::{Brush, BrushType, Depth, Image, LayerId, PaletteEntry, Rect, Rgba, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::clipboard::{
    Clipboard, ClipboardContent, ClipboardImage, MemoryClipboard, PasteTarget,
};
use pixelee_editor::commands::select::SelectCommand;

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const GREEN: Rgba = [0, 255, 0, 255];

fn filled(width: u16, height: u16, color: Rgba) -> Sprite {
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    for y in 0..height {
        for x in 0..width {
            assert!(image.set_pixel(x, y, &color));
        }
    }
    Sprite::from_image(image).unwrap()
}

fn open(sprite: Sprite) -> Document {
    Document::new(Project::new(sprite))
}

/// The pixel of `layer` at a canvas point in frame 0.
fn at(sprite: &Sprite, layer: LayerId, x: i32, y: i32) -> Rgba {
    let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
        return CLEAR;
    };
    let (u, v) = (x - i32::from(cel.x), y - i32::from(cel.y));
    u16::try_from(u)
        .ok()
        .zip(u16::try_from(v).ok())
        .and_then(|(u, v)| image.pixel(u, v))
        .map_or(CLEAR, |pixel| pixel.try_into().unwrap())
}

/// The points of a `size` square painted `color` on `layer`.
fn painted(document: &Document, layer: LayerId, size: i32, color: Rgba) -> Vec<(i32, i32)> {
    let sprite = document.sprite();
    (0..size)
        .flat_map(|y| (0..size).map(move |x| (x, y)))
        .filter(|&(x, y)| at(sprite, layer, x, y) == color)
        .collect()
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn fill_and_stroke_selection() {
    let mut document = open(Sprite::blank(10, 10, Depth::Rgba).unwrap());
    let layer = document.layer().unwrap();
    let thin = Brush::new(BrushType::Square, 1, 0);
    let thick = Brush::new(BrushType::Square, 3, 0);

    // Without a selection neither command paints.
    assert!(document.fill_selection(RED).unwrap().is_none());
    assert!(document.stroke_selection(RED, &thin).unwrap().is_none());
    assert!(painted(&document, layer, 10, RED).is_empty());

    // Fill paints exactly the selection, as one undo step.
    document.set_selection(Some(rect(2, 2, 6, 6)));
    assert!(document.fill_selection(RED).unwrap().is_some());
    let inside = |(x, y): (i32, i32)| (2..=7).contains(&x) && (2..=7).contains(&y);
    let all: Vec<_> = (0..10).flat_map(|y| (0..10).map(move |x| (x, y))).collect();
    let expected: Vec<_> = all.iter().copied().filter(|&p| inside(p)).collect();
    assert_eq!(painted(&document, layer, 10, RED), expected);
    assert_eq!(document.session().undo_label(), Some("Fill"));
    assert!(document.undo().is_some());
    assert!(painted(&document, layer, 10, RED).is_empty());
    assert!(document.sprite().selection().active().is_some());

    // A 1 pixel stroke paints the inner edge only.
    assert!(document.stroke_selection(RED, &thin).unwrap().is_some());
    let ring = |(x, y): (i32, i32)| inside((x, y)) && (x == 2 || x == 7 || y == 2 || y == 7);
    let expected: Vec<_> = all.iter().copied().filter(|&p| ring(p)).collect();
    assert_eq!(painted(&document, layer, 10, RED), expected);
    assert_eq!(document.session().undo_label(), Some("Stroke"));
    // Stroking again changes nothing and adds no step.
    assert!(document.stroke_selection(RED, &thin).unwrap().is_none());
    assert!(document.undo().is_some());

    // A 3 pixel brush is centred on the edge, so it reaches one pixel
    // outside and one inside.
    assert!(document.stroke_selection(GREEN, &thick).unwrap().is_some());
    let near_ring = |(x, y): (i32, i32)| {
        all.iter()
            .any(|&(rx, ry)| ring((rx, ry)) && (rx - x).abs() <= 1 && (ry - y).abs() <= 1)
    };
    let expected: Vec<_> = all.iter().copied().filter(|&p| near_ring(p)).collect();
    assert!(expected.contains(&(1, 1)) && !expected.contains(&(4, 4)));
    assert_eq!(painted(&document, layer, 10, GREEN), expected);
    assert!(document.undo().is_some());

    // The canvas edge counts as unselected; brush pixels outside it are
    // dropped.
    document.select(SelectCommand::All).unwrap();
    assert!(document.stroke_selection(RED, &thick).unwrap().is_some());
    let border = |(x, y): (i32, i32)| x <= 1 || y <= 1 || x >= 8 || y >= 8;
    let expected: Vec<_> = all.iter().copied().filter(|&p| border(p)).collect();
    assert_eq!(painted(&document, layer, 10, RED), expected);

    // A hidden layer is left alone.
    document.set_layer_visible(layer, false).unwrap();
    assert!(document.fill_selection(BLUE).unwrap().is_none());
    assert!(document.stroke_selection(BLUE, &thin).unwrap().is_none());
}

#[test]
fn fill_keeps_background_layers_opaque() {
    let mut sprite = filled(4, 4, BLUE);
    let layer = sprite.layers()[0].id();
    sprite.convert_to_background(layer, &BLUE).unwrap();
    let mut document = open(sprite);
    document.set_selection(Some(rect(1, 1, 2, 2)));
    assert!(document.fill_selection([255, 0, 0, 128]).unwrap().is_some());
    assert_eq!(at(document.sprite(), layer, 1, 1), RED);
    assert_eq!(at(document.sprite(), layer, 0, 0), BLUE);
}

#[test]
fn new_layer_via_copy_and_cut() {
    let mut document = open(filled(4, 4, BLUE));
    let source = document.layer().unwrap();
    let all: Vec<_> = (0..4).flat_map(|y| (0..4).map(move |x| (x, y))).collect();
    let middle = vec![(1, 1), (2, 1), (1, 2), (2, 2)];

    // Copy with a selection: the new layer sits above the source, takes
    // the selected pixels, and becomes current; the source and selection
    // stay.
    document.set_selection(Some(rect(1, 1, 2, 2)));
    assert!(document.new_layer_via_copy().unwrap().is_some());
    let copy = document.layer().unwrap();
    let sprite = document.sprite();
    assert_ne!(copy, source);
    assert_eq!(sprite.layers().len(), 2);
    assert_eq!(sprite.layers()[1].id(), copy);
    assert_eq!(sprite.layers()[1].name(), "Layer 2");
    assert!(!sprite.layers()[1].background());
    assert_eq!(painted(&document, copy, 4, BLUE), middle);
    assert_eq!(painted(&document, source, 4, BLUE), all);
    assert_eq!(
        document
            .sprite()
            .selection()
            .active()
            .and_then(|m| m.bounds()),
        Some(rect(1, 1, 2, 2))
    );
    assert_eq!(document.session().undo_label(), Some("New Layer via Copy"));
    assert!(document.undo().is_some());
    assert_eq!(document.sprite().layers().len(), 1);

    // Cut moves the selected pixels.
    document.set_layer(source);
    assert!(document.new_layer_via_cut().unwrap().is_some());
    let cut = document.layer().unwrap();
    assert_eq!(painted(&document, cut, 4, BLUE), middle);
    let rest: Vec<_> = all
        .iter()
        .copied()
        .filter(|p| !middle.contains(p))
        .collect();
    assert_eq!(painted(&document, source, 4, BLUE), rest);
    assert_eq!(document.session().undo_label(), Some("New Layer via Cut"));
    assert!(document.undo().is_some());
    assert_eq!(painted(&document, source, 4, BLUE), all);

    // Without a selection the whole cel is taken.
    document.set_layer(source);
    document.set_selection(None);
    assert!(document.new_layer_via_cut().unwrap().is_some());
    assert_eq!(painted(&document, document.layer().unwrap(), 4, BLUE), all);
    assert!(painted(&document, source, 4, BLUE).is_empty());
    assert!(document.undo().is_some());

    // A hidden layer gives nothing to copy.
    document.set_layer(source);
    document.set_layer_visible(source, false).unwrap();
    assert!(document.new_layer_via_copy().unwrap().is_none());
    assert_eq!(document.sprite().layers().len(), 1);
}

#[test]
fn new_layer_via_copy_sits_above_its_source_and_skips_transparent_pixels() {
    // One blue pixel at (1, 1) on a 4 by 4 cel of transparent gray, under
    // a second layer.
    let mut image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&[9, 9, 9, 0]);
    assert!(image.set_pixel(1, 1, &BLUE));
    let mut sprite = Sprite::from_image(image).unwrap();
    let source = sprite.layers()[0].id();
    let top = sprite.add_image_layer().unwrap();
    let mut document = open(sprite);
    document.set_layer(source);
    assert!(document.new_layer_via_copy().unwrap().is_some());
    let copy = document.layer().unwrap();
    let order: Vec<LayerId> = document.sprite().layers().iter().map(|l| l.id()).collect();
    assert_eq!(order, [source, copy, top]);
    // Only the opaque pixel is copied, so the new cel holds just it.
    let sprite = document.sprite();
    let cel = sprite.cel(0, copy).unwrap();
    let image = sprite.image(0, copy).unwrap();
    assert_eq!((cel.x, cel.y, image.width(), image.height()), (1, 1, 1, 1));
}

#[test]
fn new_layer_via_cut_on_a_background_layer() {
    let mut sprite = filled(3, 3, BLUE);
    let source = sprite.layers()[0].id();
    sprite.convert_to_background(source, &BLUE).unwrap();
    let mut document = open(sprite);
    document.set_background_color(GREEN);
    document.set_selection(Some(rect(0, 0, 1, 1)));
    assert!(document.new_layer_via_cut().unwrap().is_some());
    let cut = document.layer().unwrap();
    let sprite = document.sprite();
    // The cut pixel takes the background color and the new layer is a
    // transparent layer above the background.
    assert_eq!(at(sprite, source, 0, 0), GREEN);
    assert_eq!(at(sprite, source, 1, 0), BLUE);
    assert_eq!(painted(&document, cut, 3, BLUE), [(0, 0)]);
    assert!(sprite.layers()[0].background());
    assert!(!sprite.layers()[1].background());

    // Copy from a background layer leaves it alone.
    document.set_layer(source);
    assert!(document.new_layer_via_copy().unwrap().is_some());
    assert_eq!(
        painted(&document, document.layer().unwrap(), 3, GREEN),
        [(0, 0)]
    );
    assert_eq!(at(document.sprite(), source, 0, 0), GREEN);
}

#[test]
fn paste_special_targets() {
    let mut document = open(filled(4, 4, BLUE));
    let source = document.layer().unwrap();
    document.set_selection(Some(rect(1, 1, 2, 2)));
    let mut clipboard = MemoryClipboard::default();
    assert!(document.copy_to(&mut clipboard).unwrap());

    // As a new sprite: the copied size, one transparent layer.
    let content = clipboard.get().unwrap();
    let sprite = content.to_sprite().unwrap().unwrap();
    assert_eq!(
        (sprite.width, sprite.height, sprite.depth),
        (2, 2, Depth::Rgba)
    );
    assert_eq!(sprite.layers().len(), 1);
    assert!(!sprite.layers()[0].background());
    let layer = sprite.layers()[0].id();
    assert!((0..2).all(|y| (0..2).all(|x| at(&sprite, layer, x, y) == BLUE)));

    // As a new layer and as a new reference layer.
    document.set_selection(None);
    document
        .paste_from(&mut clipboard, PasteTarget::NewLayer)
        .unwrap()
        .unwrap();
    let pasted = document.layer().unwrap();
    assert_ne!(pasted, source);
    assert!(!document.sprite().layer(pasted).unwrap().is_reference());
    assert_eq!(at(document.sprite(), pasted, 1, 1), BLUE);
    assert_eq!(at(document.sprite(), pasted, 0, 0), CLEAR);
    document
        .paste_from(&mut clipboard, PasteTarget::ReferenceLayer)
        .unwrap()
        .unwrap();
    let reference = document.layer().unwrap();
    assert!(document.sprite().layer(reference).unwrap().is_reference());
    assert_eq!(document.sprite().layers().len(), 3);

    // Indexed images keep their palette and transparent index.
    let palette = vec![
        PaletteEntry {
            color: CLEAR,
            name: None,
        },
        PaletteEntry {
            color: RED,
            name: None,
        },
        PaletteEntry {
            color: GREEN,
            name: None,
        },
    ];
    let indexed = ClipboardContent::Image(ClipboardImage {
        image: Image::blank(3, 1, Depth::Indexed, 2).unwrap(),
        palette: palette.clone(),
        transparent: 1,
        background: false,
        mask: None,
    });
    let sprite = indexed.to_sprite().unwrap().unwrap();
    assert_eq!(sprite.depth, Depth::Indexed);
    assert_eq!(sprite.palette(0), palette.as_slice());
    assert_eq!(sprite.transparent, 1);
    assert_eq!(
        sprite
            .image(0, sprite.layers()[0].id())
            .unwrap()
            .pixel(2, 0),
        Some(&[2][..])
    );

    // Copied cels do not make a sprite.
    document.set_layer(source);
    document.copy_cel_to(&mut clipboard).unwrap();
    assert!(clipboard.get().unwrap().to_sprite().unwrap().is_none());
}
