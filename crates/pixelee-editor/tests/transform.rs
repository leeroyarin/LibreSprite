// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/transformation.cpp`, `src/app/ui/editor/pixels_movement.cpp`,
//! `moving_pixels_state.cpp`, `moving_cel_state.cpp`, `standby_state.cpp`,
//! `src/app/commands/cmd_flip.cpp`, `cmd_rotate.cpp`, `cmd_move_mask.cpp`
//! and the algorithms in `src/doc/algorithm/`.

use std::f64::consts::{FRAC_PI_2, PI};

use pixelee_codecs::Project;
use pixelee_core::{Depth, LayerFlag, LayerId, Mask, Rect, Rgba, Sprite};
use pixelee_editor::commands::clipboard::{Clipboard, ClipboardContent, MemoryClipboard};
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::commands::transform::{
    Anchor, Flip, Handle, RotationAlgorithm, Transformation, Turn,
};
use pixelee_editor::tools::{Marquee, MoveTool};
use pixelee_editor::{Document, Modifiers, Tool, tools};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];

/// A document with one transparent layer holding `pixels` in frame 0.
fn open(width: u16, height: u16, pixels: &[((u16, u16), Rgba)]) -> (Document, LayerId) {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    sprite.paint_native(0, layer, pixels).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    (document, layer)
}

/// The 2x2 square red, green / blue, white with its top left at (`x`, `y`).
fn square(x: u16, y: u16) -> Vec<((u16, u16), Rgba)> {
    vec![
        ((x, y), RED),
        ((x + 1, y), GREEN),
        ((x, y + 1), BLUE),
        ((x + 1, y + 1), WHITE),
    ]
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn pixel(document: &Document, layer: LayerId, x: u16, y: u16) -> Rgba {
    let sprite = document.sprite();
    let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
        return CLEAR;
    };
    let u = u16::try_from(i32::from(x) - i32::from(cel.x));
    let v = u16::try_from(i32::from(y) - i32::from(cel.y));
    match (u, v) {
        (Ok(u), Ok(v)) => image.pixel(u, v).map_or(CLEAR, |p| p.try_into().unwrap()),
        _ => CLEAR,
    }
}

fn row(document: &Document, layer: LayerId, y: u16) -> Vec<Rgba> {
    (0..document.sprite().width)
        .map(|x| pixel(document, layer, x, y))
        .collect()
}

fn gesture(document: &mut Document, tool: &mut dyn Tool, from: (u16, u16), to: &[(u16, u16)]) {
    document.press(tool, from, RED).unwrap();
    for &point in to {
        document.drag(tool, point, RED).unwrap();
    }
    document.release(tool, RED).unwrap();
}

#[test]
fn transformations_turn_corners_with_fixed_point_math() {
    let transformation = Transformation::new(rect(0, 0, 2, 2));
    assert_eq!(transformation.pivot, (1.0, 1.0));
    assert_eq!(
        transformation.corners(),
        [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]
    );
    // One pixel wider and taller, like LibreSprite's transformedBounds.
    assert_eq!(transformation.transformed_bounds(), rect(0, 0, 3, 3));
    let turned = Transformation {
        angle: -FRAC_PI_2,
        ..transformation
    };
    assert_eq!(
        turned.corners(),
        [(2.0, 0.0), (2.0, 2.0), (0.0, 2.0), (0.0, 0.0)]
    );
    // Moving the pivot keeps the corners.
    let mut moved = turned;
    moved.displace_pivot_to((0.0, 0.0));
    assert_eq!(moved.corners(), turned.corners());
    assert_eq!(moved.pivot, (0.0, 0.0));
}

#[test]
fn a_selection_tool_press_inside_the_selection_moves_its_pixels() {
    let (mut document, layer) = open(4, 4, &[((1, 1), RED), ((2, 1), GREEN)]);
    document.set_selection(Some(rect(1, 1, 2, 1)));
    let mut marquee = Marquee::rectangle();
    gesture(&mut document, &mut marquee, (1, 1), &[(2, 2)]);
    assert!(
        document.moving_pixels(),
        "the pixels float after the release"
    );
    assert_eq!(row(&document, layer, 1), [CLEAR; 4]);
    assert_eq!(row(&document, layer, 2), [CLEAR, CLEAR, RED, GREEN]);
    assert_eq!(document.selection(), Some(rect(2, 2, 2, 1)));
    // Dropping records the whole movement as one undo step.
    assert!(document.drop_pixels());
    assert!(!document.moving_pixels());
    assert!(document.session().dirty());
    assert!(document.undo().is_some());
    assert_eq!(row(&document, layer, 1), [CLEAR, RED, GREEN, CLEAR]);
    assert_eq!(row(&document, layer, 2), [CLEAR; 4]);
    assert_eq!(document.selection(), Some(rect(1, 1, 2, 1)));
    assert!(document.redo().is_some());
    assert_eq!(row(&document, layer, 2), [CLEAR, CLEAR, RED, GREEN]);
}

#[test]
fn auto_layer_pick_uses_visible_cel_pixels_and_preserves_ranges() {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let bottom = sprite.add_image_layer().unwrap();
    let top = sprite.add_image_layer().unwrap();
    sprite
        .paint_native(0, bottom, &[((2, 1), RED), ((3, 1), RED)])
        .unwrap();
    sprite
        .paint_native(
            0,
            top,
            &[((2, 1), [0, 255, 0, 127]), ((3, 1), [0, 255, 0, 128])],
        )
        .unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(bottom);
    assert_eq!(document.move_layer_at((2, 1)), Some(bottom));
    assert_eq!(document.move_layer_at((3, 1)), Some(top));
    assert_eq!(document.move_layer_at((7, 7)), None);
    assert_eq!(document.layer(), Some(bottom));

    document.set_range(Some(pixelee_core::CelRange::of_cels([bottom, top], [0])));
    assert_eq!(document.move_layer_at((3, 1)), None);
    document.set_range(Some(pixelee_core::CelRange::of_layers([bottom])));
    assert_eq!(document.move_layer_at((3, 1)), None);
    document.set_range(Some(pixelee_core::CelRange::of_cels([bottom], [0])));
    assert_eq!(document.move_layer_at((3, 1)), Some(top));

    document.set_layer_visible(top, false).unwrap();
    assert_eq!(document.move_layer_at((3, 1)), Some(bottom));
}

#[test]
fn floating_move_snaps_the_selection_origin_and_can_unsnap_mid_drag() {
    let (mut document, layer) = open(16, 16, &square(3, 4));
    document.set_selection(Some(rect(3, 4, 2, 2)));
    document.catch_pixels((4, 5), Handle::Move).unwrap();

    let grid = rect(2, 1, 5, 4);
    document.set_pixel_move_snap(Some(grid));
    document.drag_pixels((9, 8)).unwrap();
    assert_eq!(pixel(&document, layer, 7, 5), RED);
    assert_eq!(pixel(&document, layer, 8, 6), WHITE);
    assert_eq!(pixel(&document, layer, 8, 7), CLEAR);

    document.set_pixel_move_snap(None);
    document.drag_pixels((9, 8)).unwrap();
    assert_eq!(pixel(&document, layer, 7, 5), CLEAR);
    assert_eq!(pixel(&document, layer, 8, 7), RED);

    document.set_pixel_move_snap(Some(grid));
    document.drag_pixels((9, 8)).unwrap();
    document.release_pixels().unwrap();
    assert_eq!(document.selection(), Some(rect(7, 5, 2, 2)));
    assert!(document.drop_pixels());
    assert!(document.undo().is_some());
    assert_eq!(pixel(&document, layer, 3, 4), RED);
    assert_eq!(pixel(&document, layer, 7, 5), CLEAR);
}

#[test]
fn selection_keys_and_presses_outside_do_not_move_pixels() {
    let (mut document, layer) = open(4, 4, &[((1, 1), RED), ((2, 1), GREEN)]);
    document.set_selection(Some(rect(1, 1, 2, 1)));
    let mut marquee = Marquee::rectangle();
    // With the add key a press inside selects, as Editor::isInsideSelection
    // requires no selection key.
    document.set_modifiers(Modifiers {
        add_selection: true,
        ..Modifiers::default()
    });
    gesture(&mut document, &mut marquee, (1, 1), &[(1, 2)]);
    assert!(!document.moving_pixels());
    assert_eq!(row(&document, layer, 1), [CLEAR, RED, GREEN, CLEAR]);
    // A press outside floating pixels drops them and selects.
    document.set_modifiers(Modifiers::default());
    gesture(&mut document, &mut marquee, (2, 1), &[(3, 1)]);
    assert!(document.moving_pixels());
    gesture(&mut document, &mut marquee, (0, 3), &[(1, 3)]);
    assert!(!document.moving_pixels());
    assert_eq!(row(&document, layer, 1), [CLEAR, CLEAR, RED, GREEN]);
    assert_eq!(document.selection(), Some(rect(0, 3, 2, 1)));
    assert!(document.undo().is_some(), "the new selection");
    assert!(document.undo().is_some(), "the movement");
    assert_eq!(row(&document, layer, 1), [CLEAR, RED, GREEN, CLEAR]);
}

#[test]
fn the_copy_key_leaves_the_pixels_behind() {
    let (mut document, layer) = open(4, 4, &[((1, 1), RED), ((2, 1), GREEN)]);
    document.set_selection(Some(rect(1, 1, 2, 1)));
    document.set_modifiers(Modifiers {
        copy_selection: true,
        ..Modifiers::default()
    });
    let mut marquee = Marquee::rectangle();
    gesture(&mut document, &mut marquee, (1, 1), &[(1, 2)]);
    assert_eq!(row(&document, layer, 1), [CLEAR, RED, GREEN, CLEAR]);
    assert_eq!(row(&document, layer, 2), [CLEAR, RED, GREEN, CLEAR]);
    // Catching floating pixels with the key stamps another copy.
    gesture(&mut document, &mut marquee, (1, 2), &[(1, 3)]);
    assert_eq!(row(&document, layer, 2), [CLEAR, RED, GREEN, CLEAR]);
    assert_eq!(row(&document, layer, 3), [CLEAR, RED, GREEN, CLEAR]);
    document.finish();
    assert!(document.undo().is_some());
    assert_eq!(row(&document, layer, 2), [CLEAR; 4]);
}

#[test]
fn scale_handles_stretch_from_the_opposite_side() {
    let (mut document, layer) = open(4, 1, &[((0, 0), RED), ((1, 0), GREEN)]);
    document.set_selection(Some(rect(0, 0, 2, 1)));
    document
        .catch_pixels((2, 1), Handle::Scale(Anchor::BottomRight))
        .unwrap();
    // dx is 2 over a handle 2 pixels from the pivot, so the width doubles.
    document.drag_pixels((4, 1)).unwrap();
    document.release_pixels().unwrap();
    assert_eq!(row(&document, layer, 0), [RED, RED, GREEN, GREEN]);
    assert_eq!(document.selection(), Some(rect(0, 0, 4, 1)));
    let transformation = document.transformation().unwrap();
    assert_eq!(transformation.bounds.w, 4.0);
}

#[test]
fn rotate_handles_turn_around_the_pivot_and_snap() {
    let (mut document, layer) = open(4, 4, &square(0, 0));
    document.set_selection(Some(rect(0, 0, 2, 2)));
    // From east of the pivot (1, 1) to north of it is a quarter turn
    // counterclockwise.
    document
        .catch_pixels((3, 1), Handle::Rotate(Anchor::Right))
        .unwrap();
    document.drag_pixels((1, -1)).unwrap();
    assert_eq!(document.transformation().unwrap().angle, FRAC_PI_2);
    assert_eq!(row(&document, layer, 0)[..2], [GREEN, WHITE]);
    assert_eq!(row(&document, layer, 1)[..2], [RED, BLUE]);
    // 71.565 degrees snaps to the closest key angle, 63.435.
    document.set_modifiers(Modifiers {
        angle_snap: true,
        ..Modifiers::default()
    });
    document.drag_pixels((2, -2)).unwrap();
    let angle = document.transformation().unwrap().angle;
    assert!((angle - PI * 63.435 / 180.0).abs() < 1e-9, "{angle}");
}

#[test]
fn quarter_turns_keep_pixels_exact_with_either_algorithm() {
    for algorithm in [RotationAlgorithm::Fast, RotationAlgorithm::RotSprite] {
        let (mut document, layer) = open(4, 4, &square(1, 1));
        document.set_rotation_algorithm(algorithm).unwrap();
        document.set_selection(Some(rect(1, 1, 2, 2)));
        document.rotate_selection(Turn::Clockwise).unwrap();
        assert!(document.moving_pixels(), "a turned selection floats");
        assert_eq!(row(&document, layer, 1), [CLEAR, BLUE, RED, CLEAR]);
        assert_eq!(row(&document, layer, 2), [CLEAR, WHITE, GREEN, CLEAR]);
        assert_eq!(document.selection(), Some(rect(1, 1, 2, 2)));
        document.finish();
        assert!(document.undo().is_some());
        assert_eq!(row(&document, layer, 1), [CLEAR, RED, GREEN, CLEAR]);
    }
}

#[test]
fn floating_pixels_flip_turn_and_move_in_place() {
    let (mut document, layer) = open(4, 2, &[((0, 0), RED), ((1, 0), GREEN)]);
    document.set_selection(Some(rect(0, 0, 2, 1)));
    document.move_selection_content(1, 0, false).unwrap();
    assert!(document.moving_pixels());
    assert_eq!(row(&document, layer, 0), [CLEAR, RED, GREEN, CLEAR]);
    assert_eq!(document.selection(), Some(rect(1, 0, 2, 1)));
    document.flip_selection(Flip::Horizontal).unwrap();
    assert_eq!(row(&document, layer, 0), [CLEAR, GREEN, RED, CLEAR]);
    document.move_selection_content(1, 0, false).unwrap();
    assert_eq!(row(&document, layer, 0), [CLEAR, CLEAR, GREEN, RED]);
    // Undo drops the pixels first, then undoes the whole movement.
    assert!(document.undo().is_some());
    assert!(!document.moving_pixels());
    assert_eq!(row(&document, layer, 0), [RED, GREEN, CLEAR, CLEAR]);
    assert_eq!(document.selection(), Some(rect(0, 0, 2, 1)));
}

#[test]
fn copy_and_cut_take_the_floating_pixels() {
    let (mut document, layer) = open(4, 4, &[((1, 1), RED), ((2, 1), GREEN)]);
    document.set_selection(Some(rect(1, 1, 2, 1)));
    gesture(&mut document, &mut Marquee::rectangle(), (1, 1), &[(2, 2)]);
    let mut clipboard = MemoryClipboard::default();
    assert!(document.copy_to(&mut clipboard).unwrap());
    assert!(document.moving_pixels(), "copying keeps them floating");
    let Some(ClipboardContent::Image(copied)) = clipboard.get() else {
        panic!("expected an image");
    };
    assert_eq!(copied.image.to_bytes(), [RED, GREEN].concat());
    assert_eq!(copied.mask, Some(Mask::from_rect(rect(2, 2, 2, 1))));
    // Cutting copies them and takes them away with the selection, as one
    // step with the lift.
    let mut other = MemoryClipboard::default();
    document.cut_to(&mut other).unwrap();
    assert!(!document.moving_pixels());
    assert!(matches!(other.get(), Some(ClipboardContent::Image(_))));
    assert_eq!(row(&document, layer, 1), [CLEAR; 4]);
    assert_eq!(row(&document, layer, 2), [CLEAR; 4]);
    assert_eq!(document.selection(), None);
    assert!(document.undo().is_some());
    assert_eq!(row(&document, layer, 1), [CLEAR, RED, GREEN, CLEAR]);
    assert_eq!(document.selection(), Some(rect(1, 1, 2, 1)));
}

#[test]
fn the_move_tool_moves_the_cel_and_the_selection() {
    let (mut document, layer) = open(4, 2, &[((0, 0), RED)]);
    document.set_selection(Some(rect(0, 0, 1, 1)));
    let mut tool = MoveTool::default();
    gesture(&mut document, &mut tool, (0, 0), &[(1, 1), (2, 1)]);
    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (2, 1));
    assert_eq!(document.selection(), Some(rect(2, 1, 1, 1)));
    assert!(document.undo().is_some());
    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (0, 0));
    assert_eq!(document.selection(), Some(rect(0, 0, 1, 1)));
    // The lock axis key keeps the longer direction.
    document.set_modifiers(Modifiers {
        lock_axis: true,
        ..Modifiers::default()
    });
    gesture(&mut document, &mut tool, (0, 0), &[(2, 1)]);
    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (2, 0));
    let ids: Vec<_> = tools::all()
        .iter()
        .map(|tool| (tool.id(), tool.key()))
        .collect();
    assert!(ids.contains(&("move", 'v')));
}

#[test]
fn the_move_tool_refuses_cels_that_cannot_move() {
    let (mut document, layer) = open(2, 1, &[((0, 0), RED)]);
    let mut sprite = document.sprite().clone();
    sprite
        .edit_layer(layer, |info| info.set_flag(LayerFlag::Background, true))
        .unwrap();
    document.replace_sprite(sprite).unwrap();
    let mut tool = MoveTool::default();
    let error = document.press(&mut tool, (0, 0), RED).unwrap_err();
    assert_eq!(error.to_string(), "The background layer cannot be moved");
    assert!(
        document
            .drag(&mut tool, (1, 0), RED)
            .unwrap()
            .edits
            .is_empty()
    );
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite().cel(0, layer).unwrap().x, 0);
}

#[test]
fn flip_mirrors_the_selection_or_the_whole_cel() {
    // A rectangular selection inside the cel flips its pixels.
    let (mut document, layer) = open(3, 1, &[((0, 0), RED), ((1, 0), GREEN), ((2, 0), BLUE)]);
    document.set_selection(Some(rect(0, 0, 2, 1)));
    document.flip_selection(Flip::Horizontal).unwrap();
    assert_eq!(row(&document, layer, 0), [GREEN, RED, BLUE]);
    assert_eq!(document.selection(), Some(rect(0, 0, 2, 1)));
    assert!(document.undo().is_some());
    // Other selections swap only selected pixels.
    let ends = Mask::from_spans(&[(0, 0, 0), (2, 0, 2)]);
    document.select(SelectCommand::Set(ends.clone())).unwrap();
    document.flip_selection(Flip::Horizontal).unwrap();
    assert_eq!(row(&document, layer, 0), [BLUE, GREEN, RED]);
    assert_eq!(document.mask(), Some(&ends));
    // Without a selection the cel is mirrored on the canvas.
    let (mut document, layer) = open(4, 1, &[((0, 0), RED), ((1, 0), GREEN)]);
    document.flip_selection(Flip::Horizontal).unwrap();
    assert_eq!(row(&document, layer, 0), [CLEAR, CLEAR, GREEN, RED]);
    assert_eq!(document.sprite().cel(0, layer).unwrap().x, 2);
    // A selection larger than the cel flips on the expanded canvas.
    let (mut document, layer) = open(4, 1, &[((1, 0), RED)]);
    document.set_selection(Some(rect(0, 0, 4, 1)));
    document.flip_selection(Flip::Horizontal).unwrap();
    assert_eq!(row(&document, layer, 0), [CLEAR, CLEAR, RED, CLEAR]);
    let image = document.sprite().image(0, layer).unwrap();
    assert_eq!(image.width(), 1, "the cel is trimmed");
}

#[test]
fn rotate_without_a_selection_turns_the_cel_on_the_canvas() {
    let (mut document, layer) = open(4, 4, &[((0, 0), RED), ((1, 0), GREEN)]);
    document.rotate_selection(Turn::Clockwise).unwrap();
    assert!(!document.moving_pixels());
    // x = height - y - h and y = x, like RotateJob for 90 degrees.
    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (3, 0));
    assert_eq!(pixel(&document, layer, 3, 0), RED);
    assert_eq!(pixel(&document, layer, 3, 1), GREEN);
    assert!(document.undo().is_some());
    document.rotate_selection(Turn::Counterclockwise).unwrap();
    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (0, 2));
    assert_eq!(pixel(&document, layer, 0, 2), GREEN);
    assert_eq!(pixel(&document, layer, 0, 3), RED);
}

#[test]
fn moving_the_selection_or_wrapping_its_content() {
    let (mut document, layer) = open(
        4,
        1,
        &[
            ((0, 0), RED),
            ((1, 0), GREEN),
            ((2, 0), BLUE),
            ((3, 0), WHITE),
        ],
    );
    document.set_selection(Some(rect(0, 0, 3, 1)));
    let was_dirty = document.session().dirty();
    document.move_selection(1, 0).unwrap();
    assert_eq!(document.selection(), Some(rect(1, 0, 3, 1)));
    assert_eq!(
        document.session().dirty(),
        was_dirty,
        "only the selection moved"
    );
    assert!(document.undo().is_some());
    // Wrapping shifts the pixels inside the selection bounds at once.
    document.move_selection_content(1, 0, true).unwrap();
    assert!(!document.moving_pixels());
    assert_eq!(row(&document, layer, 0), [BLUE, RED, GREEN, WHITE]);
    assert!(document.undo().is_some());
    assert_eq!(row(&document, layer, 0), [RED, GREEN, BLUE, WHITE]);
}
