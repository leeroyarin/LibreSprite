// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/tools/active_tool.cpp`, `src/app/tools/inks.h`,
//! `src/app/tools/ink_processing.h`, `src/doc/blend_funcs.cpp` and the tool
//! definitions in `data/gui.xml`.

use pixelee_codecs::Project;
use pixelee_core::{
    Brush as Shape, BrushType, Depth, Image, InkType, LayerFlag, PaletteEntry, Rgba, Sprite,
};
use pixelee_editor::tools::{self, Brush, InkOptions, PaintBucket, Replace, ShapeTool, Spray};
use pixelee_editor::{Button, Document, Tool};

const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const BLACK: Rgba = [0, 0, 0, 255];

fn sprite(width: u16, height: u16) -> Sprite {
    Sprite::from_image(Image::blank(width, height, Depth::Rgba, 0).unwrap()).unwrap()
}

fn document(width: u16, height: u16) -> Document {
    Document::new(Project::new(sprite(width, height)))
}

/// A document whose pixels are `colors`, row by row, `width` wide.
fn filled(width: u16, colors: &[Rgba]) -> Document {
    let height = colors.len() as u16 / width;
    let mut document = document(width, height);
    for (index, &color) in colors.iter().enumerate() {
        let point = (index as u16 % width, index as u16 / width);
        paint(&mut document, &mut Brush::pencil(), &[point], color);
    }
    document
}

fn pixel(document: &Document, x: u16, y: u16) -> Rgba {
    let sprite = document.sprite();
    let layer = document.layer().unwrap();
    let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
        return [0; 4];
    };
    let (u, v) = (x as i32 - i32::from(cel.x), y as i32 - i32::from(cel.y));
    match (u16::try_from(u), u16::try_from(v)) {
        (Ok(u), Ok(v)) => image
            .pixel(u, v)
            .map_or([0; 4], |pixel| pixel.try_into().unwrap()),
        _ => [0; 4],
    }
}

fn paint(document: &mut Document, tool: &mut dyn Tool, points: &[(u16, u16)], color: Rgba) {
    document.press(tool, points[0], color).unwrap();
    for &point in &points[1..] {
        document.drag(tool, point, color).unwrap();
    }
    document.release(tool, color).unwrap();
}

fn options(ink: InkType, opacity: u8) -> InkOptions {
    InkOptions { ink, opacity }
}

fn pencil(ink: InkType, opacity: u8) -> Brush {
    let mut pencil = Brush::pencil();
    pencil.set_ink(options(ink, opacity));
    pencil
}

#[test]
fn the_simple_ink_copies_opaque_colors_and_blends_others() {
    let mut document = filled(4, &[RED; 4]);
    // The simple ink has no opacity, so an opaque color is copied.
    paint(
        &mut document,
        &mut pencil(InkType::Simple, 128),
        &[(0, 0)],
        BLUE,
    );
    assert_eq!(pixel(&document, 0, 0), BLUE);
    // A translucent color blends at full opacity.
    let mut simple = pencil(InkType::Simple, 255);
    paint(&mut document, &mut simple, &[(1, 0)], [0, 0, 255, 128]);
    assert_eq!(pixel(&document, 1, 0), [127, 0, 128, 255]);
    // A fully transparent color is copied, which clears the pixel.
    paint(&mut document, &mut simple, &[(2, 0)], [9, 9, 9, 0]);
    assert_eq!(pixel(&document, 2, 0)[3], 0);
    assert_eq!(Brush::pencil().ink(), options(InkType::Simple, 255));
}

#[test]
fn opacity_applies_to_alpha_compositing_and_lock_alpha_only() {
    let mut document = filled(4, &[BLUE, BLUE, [100, 50, 200, 100], RED]);
    let mut alpha = pencil(InkType::AlphaCompositing, 128);
    paint(&mut document, &mut alpha, &[(0, 0)], RED);
    assert_eq!(pixel(&document, 0, 0), [128, 0, 127, 255]);
    // The copy ink writes the color, alpha included, whatever the opacity.
    let mut copy = pencil(InkType::CopyColor, 128);
    paint(&mut document, &mut copy, &[(1, 0)], [0, 255, 0, 100]);
    assert_eq!(pixel(&document, 1, 0), [0, 255, 0, 100]);
    // Lock alpha blends the color and keeps the pixel's alpha.
    let mut lock = pencil(InkType::LockAlpha, 255);
    paint(&mut document, &mut lock, &[(2, 0)], [200, 100, 0, 128]);
    assert_eq!(pixel(&document, 2, 0), [171, 85, 57, 100]);
    // An opaque color at full opacity is copied by alpha compositing too.
    paint(
        &mut document,
        &mut pencil(InkType::AlphaCompositing, 255),
        &[(3, 0)],
        GREEN,
    );
    assert_eq!(pixel(&document, 3, 0), GREEN);
}

#[test]
fn a_stroke_does_not_build_up_over_itself() {
    let mut document = document(3, 1);
    let mut alpha = pencil(InkType::AlphaCompositing, 128);
    paint(
        &mut document,
        &mut alpha,
        &[(0, 0), (2, 0), (0, 0), (2, 0)],
        RED,
    );
    for x in 0..3 {
        assert_eq!(pixel(&document, x, 0), [255, 0, 0, 128]);
    }
    // A second stroke blends over the first: 128 + 128 - 64.
    paint(&mut document, &mut alpha, &[(0, 0)], RED);
    assert_eq!(pixel(&document, 0, 0), [255, 0, 0, 192]);
    assert!(document.undo().is_some());
    assert_eq!(pixel(&document, 0, 0), [255, 0, 0, 128]);
}

#[test]
fn the_secondary_button_paints_the_background_color() {
    let mut document = document(2, 1);
    document.set_background_color(BLUE);
    document.set_button(Button::Secondary);
    paint(&mut document, &mut Brush::pencil(), &[(0, 0)], RED);
    assert_eq!(pixel(&document, 0, 0), BLUE);
    document.set_button(Button::Primary);
    paint(&mut document, &mut Brush::pencil(), &[(1, 0)], RED);
    assert_eq!(pixel(&document, 1, 0), RED);
}

#[test]
fn the_eraser_clears_transparent_layers() {
    let mut document = filled(2, &[RED, RED]);
    paint(&mut document, &mut Brush::eraser(), &[(0, 0)], GREEN);
    assert_eq!(pixel(&document, 0, 0), [0; 4]);
    // Below full opacity the eraser merges toward transparent.
    let mut eraser = Brush::eraser();
    eraser.set_ink(options(InkType::Simple, 128));
    paint(&mut document, &mut eraser, &[(1, 0)], GREEN);
    assert_eq!(pixel(&document, 1, 0), [255, 0, 0, 127]);
}

#[test]
fn the_eraser_paints_the_background_color_on_background_layers() {
    let mut sprite = sprite(2, 1);
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(layer, |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    let mut document = Document::new(Project::new(sprite));
    paint(&mut document, &mut Brush::pencil(), &[(0, 0), (1, 0)], RED);
    document.set_background_color([0, 255, 0, 10]);
    paint(&mut document, &mut Brush::eraser(), &[(0, 0)], BLUE);
    // The background color is made opaque.
    assert_eq!(pixel(&document, 0, 0), GREEN);
    let mut eraser = Brush::eraser();
    eraser.set_ink(options(InkType::Simple, 128));
    paint(&mut document, &mut eraser, &[(1, 0)], BLUE);
    assert_eq!(pixel(&document, 1, 0), [127, 128, 0, 255]);
}

#[test]
fn the_eraser_secondary_button_replaces_foreground_with_background() {
    let mut document = filled(3, &[RED, BLUE, GREEN]);
    document.set_background_color(BLUE);
    document.set_button(Button::Secondary);
    let mut eraser = Brush::eraser();
    assert_eq!(eraser.replace(), Replace::ForegroundWithBackground);
    paint(&mut document, &mut eraser, &[(0, 0), (2, 0)], RED);
    assert_eq!(
        [0, 1, 2].map(|x| pixel(&document, x, 0)),
        [BLUE, BLUE, GREEN]
    );
}

#[test]
fn the_eraser_can_replace_background_with_foreground() {
    let mut document = filled(3, &[RED, BLUE, GREEN]);
    document.set_background_color(BLUE);
    document.set_button(Button::Secondary);
    let mut eraser = Brush::eraser();
    eraser.set_replace(Replace::BackgroundWithForeground);
    paint(&mut document, &mut eraser, &[(0, 0), (2, 0)], RED);
    assert_eq!([0, 1, 2].map(|x| pixel(&document, x, 0)), [RED, RED, GREEN]);
    // Below full opacity the replacement merges.
    let mut document = filled(1, &[BLUE]);
    document.set_background_color(BLUE);
    document.set_button(Button::Secondary);
    eraser.set_ink(options(InkType::Simple, 128));
    paint(&mut document, &mut eraser, &[(0, 0)], RED);
    assert_eq!(pixel(&document, 0, 0), [128, 0, 127, 255]);
}

#[test]
fn blur_and_jumble_are_effect_tools() {
    let ids: Vec<_> = tools::all().iter().map(|tool| tool.id()).collect();
    assert_eq!(&ids[ids.len() - 3..], ["polygon", "blur", "jumble"]);
    for (tool, id) in [(Brush::blur(), "blur"), (Brush::jumble(), "jumble")] {
        assert_eq!((tool.id(), tool.key()), (id, 'r'));
        assert_eq!(tool.shape(), &Shape::new(BrushType::Circle, 16, 0));
    }
}

#[test]
fn the_blur_tool_averages_the_pixels_at_the_gesture_start() {
    let clear = [0; 4];
    let mut document = filled(
        3,
        &[
            clear,
            clear,
            clear,
            clear,
            [90, 90, 90, 255],
            clear,
            clear,
            clear,
            [0, 180, 30, 255],
        ],
    );
    let mut blur = Brush::blur();
    blur.set_shape(Shape::default());
    // The second pass over (1, 1) reads the gesture start again.
    paint(&mut document, &mut blur, &[(1, 1), (0, 0), (1, 1)], RED);
    assert_eq!(pixel(&document, 1, 1), [81, 99, 84, 255]);
    assert_eq!(pixel(&document, 0, 0), [90, 90, 90, 28]);
}

#[test]
fn the_jumble_tool_moves_pixels_against_the_pointer() {
    // Moving right reads pixels to the left; the canvas edge clamps them to
    // the first column.
    let left = [10, 20, 30, 255];
    let other = [200, 200, 200, 255];
    let mut document = filled(8, &[left, other, other, other, other, other, other, other]);
    let mut jumble = Brush::jumble();
    jumble.set_shape(Shape::new(BrushType::Square, 3, 0));
    paint(&mut document, &mut jumble, &[(2, 0), (6, 0)], RED);
    // Speed (4, 0) shifts reads one pixel left, plus a random -1 to 1.
    for x in 0..8 {
        let value = pixel(&document, x, 0);
        assert!(value == left || value == other, "{value:?} at {x}");
    }
    assert_eq!(pixel(&document, 0, 0), left);
    // A uniform canvas does not change.
    let mut document = filled(4, &[other; 4]);
    let feedback = document.press(&mut jumble, (1, 0), RED).unwrap();
    assert!(feedback.edits.is_empty());
}

#[test]
fn the_shading_ink_steps_along_the_shade() {
    let mut sprite = sprite(3, 1);
    let entries = [BLACK, RED, GREEN, BLUE];
    sprite.palettes.insert(
        0,
        entries
            .iter()
            .map(|&color| PaletteEntry { color, name: None })
            .collect(),
    );
    let mut document = Document::new(Project::new(sprite));
    for (x, color) in [(0, RED), (1, GREEN), (2, [1, 2, 3, 255])] {
        paint(&mut document, &mut Brush::pencil(), &[(x, 0)], color);
    }
    let mut shading = pencil(InkType::Shading, 255);
    // Without a shade the primary button steps back through the palette,
    // once per stroke however often it passes.
    paint(&mut document, &mut shading, &[(0, 0), (2, 0), (0, 0)], BLUE);
    assert_eq!(
        [0, 1, 2].map(|x| pixel(&document, x, 0)),
        [BLACK, RED, [1, 2, 3, 255]]
    );
    // The secondary button steps forward through the shade.
    document.set_shade(vec![0, 3, 1]);
    document.set_button(Button::Secondary);
    paint(&mut document, &mut shading, &[(0, 0), (1, 0)], BLUE);
    assert_eq!([0, 1].map(|x| pixel(&document, x, 0)), [BLUE, RED]);
}

#[test]
fn shapes_and_the_bucket_paint_with_their_ink() {
    let mut document = filled(3, &[BLUE; 3]);
    let mut line = ShapeTool::line();
    line.set_ink(options(InkType::AlphaCompositing, 128));
    // The preview is redrawn from the gesture start, so moving back and
    // forth blends once.
    paint(&mut document, &mut line, &[(0, 0), (2, 0), (1, 0)], RED);
    assert_eq!(
        [0, 1, 2].map(|x| pixel(&document, x, 0)),
        [[128, 0, 127, 255], [128, 0, 127, 255], BLUE]
    );
    let mut document = filled(3, &[BLUE; 3]);
    let mut bucket = PaintBucket::default();
    bucket.set_ink(options(InkType::AlphaCompositing, 128));
    paint(&mut document, &mut bucket, &[(0, 0)], RED);
    assert_eq!(pixel(&document, 2, 0), [128, 0, 127, 255]);
}

#[test]
fn the_spray_builds_up_over_itself() {
    // The spray reads each step's result, like LibreSprite's overlap policy.
    let mut document = document(1, 1);
    let mut spray = Spray::default();
    spray.set_shape(Shape::new(BrushType::Circle, 16, 0));
    spray.set_width(4);
    spray.set_ink(options(InkType::AlphaCompositing, 128));
    paint(&mut document, &mut spray, &[(0, 0), (0, 0), (0, 0)], RED);
    assert!(
        pixel(&document, 0, 0)[3] > 128,
        "{:?}",
        pixel(&document, 0, 0)
    );
}
