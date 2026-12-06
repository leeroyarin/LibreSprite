// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/commands/cmd_new_brush.cpp`, `cmd_discard_brush.cpp`,
//! `cmd_change_brush.cpp`, `src/app/util/new_image_from_mask.cpp`,
//! `src/app/app_brushes.cpp`, `src/doc/brush.cpp` (`setImage`,
//! `setImageColor`), `src/doc/compressed_image.cpp`,
//! `src/app/tools/point_shapes.h` (`BrushPointShape`) and
//! `src/app/tools/ink_processing.h` (`BrushInkProcessing`).

use pixelee_codecs::Project;
use pixelee_core::brush::{BrushPattern, ImageColor, Span};
use pixelee_core::{
    Brush as Shape, BrushType, Depth, Image, InkPaint, InkType, LayerFlag, LayerId, Mask,
    PaletteEntry, Rect, Rgba, Sprite, TiledMode,
};
use pixelee_editor::commands::brush::{
    BrushChange, BrushSlots, brush_from_mask, change_brush, discard_brush, selects_pencil,
};
use pixelee_editor::tools::{Brush, InkOptions, Marquee};
use pixelee_editor::Document;

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// An RGBA sprite with one layer holding `pixels` in frame 0; the cel covers
/// only the painted pixels.
fn rgba(width: u16, height: u16, pixels: &[((u16, u16), Rgba)]) -> (Document, LayerId) {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    if !pixels.is_empty() {
        sprite.paint_native(0, layer, pixels).unwrap();
    }
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    (document, layer)
}

/// An indexed sprite with transparent index 0 and the given row of indices.
fn indexed(row: &[u8], palette: &[Rgba], height: u16) -> Sprite {
    let width = row.len() as u16;
    let mut bytes = vec![0; usize::from(width) * usize::from(height)];
    bytes[..row.len()].copy_from_slice(row);
    let image = Image::from_bytes(width, height, Depth::Indexed, bytes).unwrap();
    let mut sprite = Sprite::from_image(image).unwrap();
    sprite.palettes.insert(
        0,
        palette
            .iter()
            .map(|&color| PaletteEntry { color, name: None })
            .collect(),
    );
    sprite
}

fn value(document: &Document, (x, y): (u16, u16)) -> Vec<u8> {
    let sprite = document.sprite();
    let layer = document.layer().unwrap();
    let clear = vec![0; sprite.depth.channels()];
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

fn pixels(image: &Image) -> Vec<Vec<u8>> {
    (0..image.height())
        .flat_map(|y| (0..image.width()).map(move |x| (x, y)))
        .map(|(x, y)| image.pixel(x, y).unwrap().to_vec())
        .collect()
}

fn select(document: &mut Document, mask: Mask) {
    document
        .select(pixelee_editor::commands::select::SelectCommand::Set(mask))
        .unwrap();
}

fn stroke(document: &mut Document, tool: &mut Brush, points: &[(u16, u16)]) {
    document.press(tool, points[0], BLUE).unwrap();
    for &point in &points[1..] {
        document.drag(tool, point, BLUE).unwrap();
    }
    document.release(tool, BLUE).unwrap();
}

fn span(x: i32, y: i32, w: i32) -> Span {
    Span { x, y, w }
}

#[test]
fn new_brush_takes_the_selected_pixels_of_the_cel() {
    let (mut document, _) = rgba(
        6,
        4,
        &[
            ((1, 1), RED),
            ((2, 1), GREEN),
            ((1, 2), BLUE),
            ((2, 2), RED),
        ],
    );
    // (0, 1) lies outside the cel and (2, 2) outside the mask.
    select(&mut document, Mask::from_spans(&[(0, 1, 2), (1, 2, 1)]));
    let mut slots = BrushSlots::default();
    let new = document.new_brush(&mut slots).unwrap().unwrap();
    let brush = &new.brush;
    assert_eq!(brush.kind(), BrushType::Image);
    assert_eq!((brush.size(), brush.angle()), (1, 0));
    assert_eq!(
        pixels(brush.image().unwrap()),
        [CLEAR, RED, GREEN, CLEAR, BLUE, CLEAR].map(|c| c.to_vec())
    );
    // The center is (w/2, h/2), and the shape leaves out the mask color.
    assert_eq!(brush.bounds(), rect(-1, -1, 3, 2));
    assert_eq!(brush.spans(), [span(1, 0, 2), span(1, 1, 1)]);
    assert!(!brush.contains(0, 0) && brush.contains(2, 0) && !brush.contains(2, 1));
    assert_eq!(brush.pattern_origin(), (0, 1));
    assert_eq!(brush.pattern(), BrushPattern::AlignedToSource);
    // The brush goes to slot 1 and the selection is hidden as an undo step.
    assert_eq!(new.slot, 1);
    assert_eq!(slots.get(1), Some(brush));
    assert!(new.edit.is_some());
    assert!(document.mask().is_none());
    document.undo();
    assert!(document.mask().is_some());
    // Without a shown selection the frontend asks for a rectangle.
    document.set_selection(None);
    assert!(document.new_brush(&mut slots).unwrap().is_none());
}

#[test]
fn indexed_background_pixels_of_the_transparent_index_are_left_out() {
    let mut sprite = indexed(&[1, 0, 2], &[BLACK, RED, GREEN], 1);
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(layer, |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    let brush = brush_from_mask(&sprite, 0, Some(layer), &Mask::from_rect(rect(0, 0, 3, 1)))
        .unwrap()
        .unwrap();
    assert_eq!(pixels(brush.image().unwrap()), [vec![1], vec![0], vec![2]]);
    // Index 0 is the sprite's transparent color, so the shape skips it even
    // though it is opaque black on the background layer.
    assert_eq!(brush.spans(), [span(0, 0, 1), span(2, 0, 1)]);
    // An empty mask makes no brush; a layer without a cel makes a blank one.
    assert!(
        brush_from_mask(&sprite, 0, Some(layer), &Mask::default())
            .unwrap()
            .is_none()
    );
    let blank = brush_from_mask(&sprite, 0, None, &Mask::from_rect(rect(0, 0, 2, 1)))
        .unwrap()
        .unwrap();
    assert!(blank.spans().is_empty());
}

#[test]
fn a_dragged_rectangle_makes_a_brush_and_can_clear_the_cel() {
    let (mut document, _) = rgba(4, 1, &[((0, 0), RED), ((1, 0), GREEN), ((2, 0), BLUE)]);
    select(&mut document, Mask::from_rect(rect(3, 0, 1, 1)));
    let mut slots = BrushSlots::default();
    let new = document
        .new_brush_from_rect(rect(1, 0, 2, 1), Some(BLACK), &mut slots)
        .unwrap()
        .unwrap();
    assert_eq!(
        pixels(new.brush.image().unwrap()),
        [GREEN.to_vec(), BLUE.to_vec()]
    );
    assert_eq!(new.brush.pattern_origin(), (1, 0));
    // The secondary button clears to transparent on a normal layer, and the
    // selection stays.
    assert!(new.edit.is_some());
    assert_eq!(value(&document, (1, 0)), CLEAR);
    assert_eq!(value(&document, (2, 0)), CLEAR);
    assert_eq!(value(&document, (0, 0)), RED);
    assert!(document.mask().is_some());
    document.undo();
    assert_eq!(value(&document, (1, 0)), GREEN);
    // The primary button leaves the cel alone.
    let new = document
        .new_brush_from_rect(rect(0, 0, 1, 1), None, &mut slots)
        .unwrap()
        .unwrap();
    assert!(new.edit.is_none());
    assert_eq!(new.slot, 1);
}

#[test]
fn discard_restores_the_tool_brush() {
    let mut pencil = Brush::pencil();
    pencil.set_shape(Shape::new(BrushType::Circle, 3, 0));
    let image = Image::from_bytes(1, 1, Depth::Rgba, RED.to_vec()).unwrap();
    pencil.set_image_brush(Some(Shape::from_image(image, 0)));
    assert!(pencil.image_brush().is_some());
    assert!(discard_brush(&mut pencil));
    assert!(pencil.image_brush().is_none());
    assert_eq!(pencil.shape(), &Shape::new(BrushType::Circle, 3, 0));
    // Without a custom brush the command is disabled.
    assert!(!discard_brush(&mut pencil));
    // The pencil paints its own circle again.
    let (mut document, _) = rgba(5, 3, &[]);
    stroke(&mut document, &mut pencil, &[(2, 1)]);
    assert_eq!(value(&document, (1, 1)), BLUE);
    assert_eq!(value(&document, (2, 0)), BLUE);
    assert_eq!(value(&document, (1, 0)), CLEAR);
}

#[test]
fn change_brush_steps_size_and_angle_within_limits() {
    let mut pencil = Brush::pencil();
    let mut slots = BrushSlots::default();
    let step = |pencil: &mut Brush, slots: &mut BrushSlots, change| {
        let changed = change_brush(pencil, slots, change);
        let shape = pencil.shape();
        (changed, shape.kind(), shape.size(), shape.angle())
    };
    let circle = BrushType::Circle;
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::DecrementSize),
        (false, circle, 1, 0)
    );
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::IncrementSize),
        (true, circle, 2, 0)
    );
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::DecrementAngle),
        (false, circle, 2, 0)
    );
    pencil.set_shape(Shape::new(BrushType::Square, 256, 180));
    let square = BrushType::Square;
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::IncrementSize),
        (false, square, 256, 180)
    );
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::IncrementAngle),
        (false, square, 256, 180)
    );
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::DecrementAngle),
        (true, square, 256, 179)
    );
    // Steps change the tool's settings and keep a custom brush in use.
    let image = Shape::from_image(
        Image::from_bytes(1, 1, Depth::Rgba, RED.to_vec()).unwrap(),
        0,
    );
    pencil.set_image_brush(Some(image.clone()));
    assert_eq!(
        step(&mut pencil, &mut slots, BrushChange::DecrementSize),
        (true, square, 255, 179)
    );
    assert_eq!(pencil.image_brush(), Some(&image));
}

#[test]
fn custom_slots_lock_and_put_their_brush_in_use() {
    let mut pencil = Brush::pencil();
    let mut slots = BrushSlots::default();
    let image = Shape::from_image(
        Image::from_bytes(1, 1, Depth::Rgba, RED.to_vec()).unwrap(),
        0,
    );
    assert_eq!(slots.add(image.clone()), 1);
    // An unlocked slot is reused by the next brush.
    assert_eq!(slots.add(image.clone()), 1);
    assert!(change_brush(
        &mut pencil,
        &mut slots,
        BrushChange::Custom(1)
    ));
    assert_eq!(pencil.image_brush(), Some(&image));
    assert!(slots.is_locked(1));
    let line = Shape::new(BrushType::Line, 5, 45);
    assert_eq!(slots.add(line.clone()), 2);
    // A generated brush becomes the tool's brush and drops the custom one.
    assert!(change_brush(
        &mut pencil,
        &mut slots,
        BrushChange::Custom(2)
    ));
    assert_eq!(pencil.shape(), &line);
    assert!(pencil.image_brush().is_none());
    assert!(!change_brush(
        &mut pencil,
        &mut slots,
        BrushChange::Custom(5)
    ));
    assert!(!change_brush(
        &mut pencil,
        &mut slots,
        BrushChange::Custom(0)
    ));
    // Removing the last slots drops the empty ones at the end.
    slots.unlock(2);
    slots.remove(2);
    assert_eq!(slots.len(), 1);
    slots.remove_all();
    assert!(slots.is_empty());
    // LibreSprite's command parameters and names.
    assert_eq!(
        BrushChange::from_params("increment-size", None),
        Some(BrushChange::IncrementSize)
    );
    assert_eq!(
        BrushChange::from_params("custom", Some("3")),
        Some(BrushChange::Custom(3))
    );
    assert_eq!(BrushChange::from_params("bigger", None), None);
    assert_eq!(
        BrushChange::Custom(3).friendly_name(),
        "Brush: Custom Brush #3"
    );
    assert_eq!(
        BrushChange::DecrementAngle.friendly_name(),
        "Brush: Decrement Angle"
    );
    // New Brush switches selection tools to the pencil.
    assert!(selects_pencil(&Marquee::rectangle()));
    assert!(!selects_pencil(&Brush::eraser()));
}

/// A document whose top-left pixels are red and green, with a pencil
/// holding the brush made from them.
fn red_green(pattern: BrushPattern) -> (Document, Brush) {
    let (mut document, _) = rgba(6, 3, &[((0, 0), RED), ((1, 0), GREEN)]);
    select(&mut document, Mask::from_rect(rect(0, 0, 2, 1)));
    let mut brush = document
        .new_brush(&mut BrushSlots::default())
        .unwrap()
        .unwrap()
        .brush;
    // A 2 by 1 brush reaches one pixel left of its center.
    assert_eq!(brush.bounds(), rect(-1, 0, 2, 1));
    brush.set_pattern(pattern);
    let mut pencil = Brush::pencil();
    pencil.set_image_brush(Some(brush));
    (document, pencil)
}

fn row(document: &Document, y: u16) -> Vec<Vec<u8>> {
    (2..6).map(|x| value(document, (x, y))).collect()
}

#[test]
fn image_brushes_paint_their_colors_in_rgba() {
    let [r, g, c] = [RED, GREEN, CLEAR].map(|color| color.to_vec());
    // Aligned to the source, colors follow the canvas position.
    let (mut document, mut pencil) = red_green(BrushPattern::AlignedToSource);
    stroke(&mut document, &mut pencil, &[(4, 2), (5, 2)]);
    assert_eq!(
        row(&document, 2),
        [c.clone(), g.clone(), r.clone(), g.clone()]
    );
    // Aligned to the destination, the first stamp's corner starts the pattern.
    let (mut document, mut pencil) = red_green(BrushPattern::AlignedToDestination);
    stroke(&mut document, &mut pencil, &[(4, 2), (5, 2)]);
    assert_eq!(
        row(&document, 2),
        [c.clone(), r.clone(), g.clone(), r.clone()]
    );
    assert_eq!(pencil.image_brush().unwrap().pattern_origin(), (3, 2));
    // In paint brush mode every stamp starts it, and later stamps win.
    let (mut document, mut pencil) = red_green(BrushPattern::PaintBrush);
    stroke(&mut document, &mut pencil, &[(4, 2), (5, 2)]);
    assert_eq!(
        row(&document, 2),
        [c.clone(), r.clone(), r.clone(), g.clone()]
    );
    assert_eq!(pencil.image_brush().unwrap().pattern_origin(), (4, 2));
    // The tool opacity applies even with the simple ink.
    let (mut document, mut pencil) = red_green(BrushPattern::PaintBrush);
    pencil.set_ink(InkOptions {
        ink: InkType::Simple,
        opacity: 128,
    });
    stroke(&mut document, &mut pencil, &[(3, 1)]);
    assert_eq!(value(&document, (2, 1)), [255, 0, 0, 128]);
    assert_eq!(value(&document, (3, 1)), [0, 255, 0, 128]);
}

#[test]
fn other_tools_use_only_the_image_shape() {
    let row_of = |colors: &[Rgba]| -> Vec<((u16, u16), Rgba)> {
        colors
            .iter()
            .enumerate()
            .map(|(x, &color)| ((x as u16, 0), color))
            .collect()
    };
    let (mut document, _) = rgba(5, 1, &row_of(&[RED; 5]));
    let image = Image::from_bytes(3, 1, Depth::Rgba, [RED, CLEAR, GREEN].concat()).unwrap();
    let mut eraser = Brush::eraser();
    eraser.set_image_brush(Some(Shape::from_image(image, 0)));
    stroke(&mut document, &mut eraser, &[(2, 0)]);
    let values: Vec<_> = (0..5).map(|x| value(&document, (x, 0))).collect();
    let [r, c] = [RED, CLEAR].map(|color| color.to_vec());
    assert_eq!(values, [r.clone(), c.clone(), r.clone(), c, r]);
}

#[test]
fn image_brushes_paint_exact_indices_in_indexed_sprites() {
    // Entry 3 repeats entry 1, so only an exact index copy keeps it.
    let sprite = indexed(&[1, 3, 0, 0], &[CLEAR, RED, GREEN, RED], 2);
    let mut document = Document::new(Project::new(sprite));
    select(&mut document, Mask::from_rect(rect(0, 0, 2, 1)));
    let mut brush = document
        .new_brush(&mut BrushSlots::default())
        .unwrap()
        .unwrap()
        .brush;
    assert_eq!(pixels(brush.image().unwrap()), [vec![1], vec![3]]);
    let mut pencil = Brush::pencil();
    pencil.set_image_brush(Some(brush.clone()));
    stroke(&mut document, &mut pencil, &[(1, 1)]);
    assert_eq!([0, 1].map(|x| value(&document, (x, 1))), [vec![1], vec![3]]);
    brush.set_pattern(BrushPattern::PaintBrush);
    pencil.set_image_brush(Some(brush));
    stroke(&mut document, &mut pencil, &[(3, 0)]);
    assert_eq!([2, 3].map(|x| value(&document, (x, 0))), [vec![1], vec![3]]);
}

#[test]
fn the_brush_ink_converts_colors_like_libresprite() {
    let ink = |brush: &Shape| InkPaint {
        ink: brush.ink().unwrap(),
        primary: BLACK,
        secondary: BLACK,
        opacity: 255,
        tiled: TiledMode::default(),
    };
    let rgba_brush = Shape::from_image(
        Image::from_bytes(1, 1, Depth::Rgba, vec![30, 60, 90, 255]).unwrap(),
        0,
    );
    // Grayscale takes r + g + b / 3, without the parentheses.
    let gray = Sprite::blank(1, 1, Depth::Grayscale).unwrap();
    let layer = gray.layer_id_at(0).unwrap();
    assert_eq!(
        gray.ink_pixels(0, layer, &[(0, 0)], &ink(&rgba_brush)),
        [((0, 0), [120, 255, 0, 0])]
    );
    // Indexed sprites take the best fit that is not index 0, so black
    // becomes red here.
    let black = Shape::from_image(
        Image::from_bytes(1, 1, Depth::Rgba, BLACK.to_vec()).unwrap(),
        0,
    );
    let sprite = indexed(&[0], &[BLACK, RED, GREEN], 1);
    let layer = sprite.layer_id_at(0).unwrap();
    assert_eq!(
        sprite.ink_pixels(0, layer, &[(0, 0)], &ink(&black)),
        [((0, 0), [1, 0, 0, 0])]
    );
    // RGBA sprites read indexed brushes through the palette.
    let index = Shape::from_image(Image::from_bytes(1, 1, Depth::Indexed, vec![2]).unwrap(), 0);
    let mut rgba_sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    rgba_sprite.palettes = sprite.palettes.clone();
    let layer = rgba_sprite.layer_id_at(0).unwrap();
    assert_eq!(
        rgba_sprite.ink_pixels(0, layer, &[(0, 0)], &ink(&index)),
        [((0, 0), GREEN)]
    );
}

#[test]
fn image_colors_replace_the_brush_colors() {
    let make = |colors: &[Rgba]| {
        let image = Image::from_bytes(colors.len() as u16, 1, Depth::Rgba, colors.concat());
        Shape::from_image(image.unwrap(), 0)
    };
    let colors = |brush: &Shape| pixels(brush.image().unwrap());
    // Opaque brushes: the first color is the background, the next one the
    // main color.
    let mut brush = make(&[RED, GREEN, RED]);
    brush.set_image_color(ImageColor::Main, BLUE);
    assert_eq!(colors(&brush), [RED, BLUE, RED].map(|c| c.to_vec()));
    // Each change starts from the original pixels and keeps the other color.
    brush.set_image_color(ImageColor::Background, [9, 9, 9, 0]);
    assert_eq!(
        colors(&brush),
        [[9, 9, 9, 255], BLUE, [9, 9, 9, 255]].map(|c| c.to_vec())
    );
    // With transparency, every pixel takes the main color and keeps its
    // alpha, so a transparent pixel joins the shape.
    let mut brush = make(&[RED, CLEAR]);
    assert_eq!(brush.spans(), [span(0, 0, 1)]);
    brush.set_image_color(ImageColor::Main, BLUE);
    assert_eq!(colors(&brush), [BLUE.to_vec(), vec![0, 0, 255, 0]]);
    assert_eq!(brush.spans(), [span(0, 0, 2)]);
    // Indexed brushes keep their mask color.
    let image = Image::from_bytes(3, 1, Depth::Indexed, vec![1, 0, 2]).unwrap();
    let mut brush = Shape::from_image(image, 0);
    brush.set_image_color(ImageColor::Main, [5, 0, 0, 0]);
    assert_eq!(colors(&brush), [vec![5], vec![0], vec![5]]);
    // Generated brushes have no image to change.
    let mut circle = Shape::new(BrushType::Circle, 3, 0);
    circle.set_image_color(ImageColor::Main, BLUE);
    assert_eq!(circle, Shape::new(BrushType::Circle, 3, 0));
    assert!(circle.ink().is_none());
    // Without an image, the image type gives an empty mask beyond size 1.
    assert!(Shape::new(BrushType::Image, 3, 0).spans().is_empty());
    assert_eq!(Shape::new(BrushType::Image, 1, 0).spans(), [span(0, 0, 1)]);
}

#[test]
fn the_selection_limits_image_brushes() {
    let (mut document, mut pencil) = red_green(BrushPattern::PaintBrush);
    select(&mut document, Mask::from_rect(rect(3, 1, 1, 1)));
    stroke(&mut document, &mut pencil, &[(3, 1)]);
    assert_eq!(value(&document, (2, 1)), CLEAR);
    assert_eq!(value(&document, (3, 1)), GREEN);
}
