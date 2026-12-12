// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/commands/cmd_canvas_size.cpp`, `cmd_sprite_size.cpp`,
//! `cmd_rotate.cpp`, `cmd_flip.cpp`, `cmd_crop.cpp`,
//! `cmd_duplicate_sprite.cpp`, `cmd_new_sprite_from_selection.cpp`,
//! `cmd_sprite_properties.cpp`, `src/app/document_api.cpp`
//! (`cropSprite`, `trimSprite`), `src/app/document.cpp` (`duplicate`),
//! `src/app/util/new_image_from_mask.cpp`, `src/doc/primitives.cpp`
//! (`rotate_image`) and `src/doc/algorithm/resize_image.cpp`.

use pixelee_codecs::Project;
use pixelee_core::resize::ResizeMethod;
use pixelee_core::rotate::{Flip, Turn};
use pixelee_core::{
    Cel, CelData, Depth, Image, LayerFlag, LayerId, Mask, PaletteEntry, PixelRatio, Rect, Rgba,
    Selection, Sprite, SpriteGrid, Tag, TagDirection,
};
use pixelee_editor::commands::sprite::{
    SpriteCommand, duplicate_sprite, new_sprite_from_selection,
};
use pixelee_editor::{Document, Region, Session};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const GRAY: Rgba = [9, 9, 9, 255];

fn rgba(width: u16, pixels: &[Rgba]) -> Image {
    let height = (pixels.len() / usize::from(width)) as u16;
    Image::from_bytes(width, height, Depth::Rgba, pixels.concat()).unwrap()
}

fn pixels(image: &Image) -> Vec<Rgba> {
    image
        .to_bytes()
        .chunks_exact(4)
        .map(|pixel| pixel.try_into().unwrap())
        .collect()
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// An RGBA sprite with `frames` frames and `layers` empty image layers.
fn make(width: u16, height: u16, frames: usize, layers: usize) -> (Sprite, Vec<LayerId>) {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    let ids = (0..layers)
        .map(|_| sprite.add_image_layer().unwrap())
        .collect();
    (sprite, ids)
}

fn put(sprite: &mut Sprite, frame: u16, layer: LayerId, image: Image, x: i16, y: i16) {
    let mut cel = Cel::image(image);
    cel.x = x;
    cel.y = y;
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn set_background(sprite: &mut Sprite, layer: LayerId) {
    sprite
        .edit_layer(layer, |layer| {
            layer.set_flag(LayerFlag::Background, true);
            layer.set_flag(LayerFlag::LockMovement, true);
        })
        .unwrap();
}

fn select(sprite: &mut Sprite, mask: Mask, visible: bool) {
    sprite.set_selection(Selection { mask, visible });
}

fn position(session: &Session, frame: u16, layer: LayerId) -> (i16, i16) {
    let cel = session.sprite().cel(frame, layer).unwrap();
    (cel.x, cel.y)
}

fn image(session: &Session, frame: u16, layer: LayerId) -> Vec<Rgba> {
    pixels(session.sprite().image(frame, layer).unwrap())
}

fn size(session: &Session) -> (u16, u16) {
    (session.sprite().width, session.sprite().height)
}

fn mask(session: &Session) -> &Mask {
    &session.sprite().selection().mask
}

/// Runs `command` and checks that it is one undo step that redo repeats.
fn run_once(session: &mut Session, command: SpriteCommand) {
    let before = session.sprite().clone();
    let edit = session.edit_sprite(command).unwrap().unwrap();
    assert_eq!(edit.region, Region::Document);
    let after = session.sprite().clone();
    assert_eq!(session.undo().unwrap().region, Region::Document);
    assert_eq!(*session.sprite(), before);
    assert!(session.undo().is_none());
    session.redo().unwrap();
    assert_eq!(*session.sprite(), after);
}

#[test]
fn canvas_size_moves_cels_and_fills_background_borders() {
    let (mut sprite, ids) = make(2, 2, 1, 2);
    set_background(&mut sprite, ids[0]);
    put(
        &mut sprite,
        0,
        ids[0],
        rgba(2, &[RED, GREEN, BLUE, WHITE]),
        0,
        0,
    );
    put(&mut sprite, 0, ids[1], rgba(1, &[BLUE]), 1, 0);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 1, 1)), true);
    let mut session = Session::new(Project::new(sprite));

    // Bounds (x1, y1, x2, y2) = (-1, 0, 2, 3), so the crop is (-1, 0, 3, 3).
    run_once(
        &mut session,
        SpriteCommand::CanvasSize {
            left: 1,
            top: 0,
            right: 0,
            bottom: 1,
            background: [9, 9, 9, 0],
        },
    );
    assert_eq!(size(&session), (3, 3));
    assert_eq!(position(&session, 0, ids[0]), (0, 0));
    assert_eq!(
        image(&session, 0, ids[0]),
        [GRAY, RED, GREEN, GRAY, BLUE, WHITE, GRAY, GRAY, GRAY]
    );
    assert_eq!(position(&session, 0, ids[1]), (2, 0));
    assert_eq!(mask(&session).bounds(), Some(rect(1, 0, 1, 1)));
}

#[test]
fn canvas_size_keeps_at_least_one_pixel() {
    let (mut sprite, ids) = make(2, 2, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(1, &[RED]), 1, 0);
    let mut session = Session::new(Project::new(sprite));
    // x1 = 5 and x2 = 2, so x2 becomes x1 + 1.
    session
        .edit_sprite(SpriteCommand::CanvasSize {
            left: -5,
            top: 0,
            right: 0,
            bottom: 0,
            background: BLACK,
        })
        .unwrap()
        .unwrap();
    assert_eq!(size(&session), (1, 2));
    assert_eq!(position(&session, 0, ids[0]), (-4, 0));
}

#[test]
fn sprite_size_scales_positions_images_and_the_shown_mask() {
    let (mut sprite, ids) = make(2, 2, 2, 1);
    put(&mut sprite, 0, ids[0], rgba(2, &[RED, CLEAR]), 1, 1);
    let mut link = sprite.cel(0, ids[0]).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, ids[0], link).unwrap();
    select(&mut sprite, Mask::from_rect(rect(0, 0, 1, 1)), true);
    let mut session = Session::new(Project::new(sprite));

    run_once(
        &mut session,
        SpriteCommand::Resize {
            width: 4,
            height: 4,
            method: ResizeMethod::NearestNeighbor,
        },
    );
    assert_eq!(size(&session), (4, 4));
    // scale_x(x) = x * 4 / 2; the image becomes 4x2.
    assert_eq!(position(&session, 0, ids[0]), (2, 2));
    assert_eq!(position(&session, 1, ids[0]), (2, 2));
    // The transparent pixel takes red from its neighbor before resizing.
    let fixed = [255, 0, 0, 0];
    assert_eq!(
        image(&session, 0, ids[0]),
        [RED, RED, fixed, fixed].repeat(2)
    );
    let linked = session.sprite().cel(1, ids[0]).unwrap();
    assert_eq!(linked.data, CelData::Link(0));
    // The bordered 3x3 mask becomes 6x6 at (scale_x(-1), scale_y(-1)) =
    // (-2, -2) with its middle pixel at (2..4, 2..4).
    assert_eq!(mask(&session).bounds(), Some(rect(0, 0, 2, 2)));
    assert_eq!(mask(&session).spans(), [(0, 0, 1), (0, 1, 1)]);
}

#[test]
fn bilinear_sprite_size_mixes_pixels_and_clears_the_mask() {
    let (mut sprite, ids) = make(2, 1, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(2, &[BLACK, WHITE]), 0, 0);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 1, 1)), true);
    let mut session = Session::new(Project::new(sprite));
    run_once(
        &mut session,
        SpriteCommand::Resize {
            width: 3,
            height: 1,
            method: ResizeMethod::Bilinear,
        },
    );
    assert_eq!(
        image(&session, 0, ids[0]),
        [BLACK, [127, 127, 127, 255], WHITE]
    );
    // LibreSprite's bilinear resize writes zeros to bitmaps.
    assert!(mask(&session).is_empty());
    assert!(session.sprite().selection().active().is_none());
}

#[test]
fn rotsprite_sprite_size_turns_the_mask_into_its_bordered_bounds() {
    let (mut sprite, ids) = make(2, 2, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(1, &[RED]), 0, 0);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 1, 1)), true);
    let mut session = Session::new(Project::new(sprite));
    session
        .edit_sprite(SpriteCommand::Resize {
            width: 4,
            height: 4,
            method: ResizeMethod::RotSprite,
        })
        .unwrap()
        .unwrap();
    assert_eq!(image(&session, 0, ids[0]), [RED; 4]);
    assert_eq!(mask(&session).bounds(), Some(rect(-2, -2, 6, 6)));
}

#[test]
fn sprite_size_leaves_a_hidden_mask_alone() {
    let (mut sprite, ids) = make(2, 2, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(1, &[RED]), 0, 0);
    select(&mut sprite, Mask::from_rect(rect(1, 1, 1, 1)), false);
    let mut session = Session::new(Project::new(sprite));
    session
        .edit_sprite(SpriteCommand::Resize {
            width: 4,
            height: 4,
            method: ResizeMethod::NearestNeighbor,
        })
        .unwrap();
    assert_eq!(mask(&session).bounds(), Some(rect(1, 1, 1, 1)));
    assert!(
        session
            .edit_sprite(SpriteCommand::Resize {
                width: 0,
                height: 4,
                method: ResizeMethod::NearestNeighbor,
            })
            .is_err()
    );
}

/// A 3x2 sprite with [RED, GREEN] at (1, 0) and a shown 2x1 mask at (0, 0).
fn rotation_session() -> (Session, LayerId) {
    let (mut sprite, ids) = make(3, 2, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(2, &[RED, GREEN]), 1, 0);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 2, 1)), true);
    (Session::new(Project::new(sprite)), ids[0])
}

#[test]
fn rotating_turns_cels_the_mask_and_the_canvas() {
    // Canvas pixel (X, Y) goes to (H - 1 - Y, X): red (1, 0) to (1, 1).
    let (mut session, layer) = rotation_session();
    run_once(&mut session, SpriteCommand::Rotate(Turn::Clockwise));
    assert_eq!(size(&session), (2, 3));
    assert_eq!(position(&session, 0, layer), (1, 1));
    assert_eq!(image(&session, 0, layer), [RED, GREEN]);
    assert_eq!(session.sprite().image(0, layer).unwrap().width(), 1);
    assert_eq!(mask(&session).bounds(), Some(rect(1, 0, 1, 2)));

    // (X, Y) goes to (Y, W - 1 - X): red (1, 0) to (0, 1), green to (0, 0).
    let (mut session, layer) = rotation_session();
    session
        .edit_sprite(SpriteCommand::Rotate(Turn::Counterclockwise))
        .unwrap();
    assert_eq!(size(&session), (2, 3));
    assert_eq!(position(&session, 0, layer), (0, 0));
    assert_eq!(image(&session, 0, layer), [GREEN, RED]);
    assert_eq!(mask(&session).bounds(), Some(rect(0, 1, 1, 2)));

    // (X, Y) goes to (W - 1 - X, H - 1 - Y).
    let (mut session, layer) = rotation_session();
    session
        .edit_sprite(SpriteCommand::Rotate(Turn::Half))
        .unwrap();
    assert_eq!(size(&session), (3, 2));
    assert_eq!(position(&session, 0, layer), (0, 1));
    assert_eq!(image(&session, 0, layer), [GREEN, RED]);
    assert_eq!(mask(&session).bounds(), Some(rect(1, 1, 2, 1)));
}

#[test]
fn rotating_leaves_a_hidden_mask_alone() {
    let (mut session, _) = rotation_session();
    let mut sprite = session.sprite().clone();
    select(&mut sprite, Mask::from_rect(rect(0, 0, 2, 1)), false);
    session.replace_sprite(sprite).unwrap();
    session
        .edit_sprite(SpriteCommand::Rotate(Turn::Clockwise))
        .unwrap();
    assert_eq!(mask(&session).bounds(), Some(rect(0, 0, 2, 1)));
    assert!(!session.sprite().selection().visible);
}

#[test]
fn flipping_mirrors_cels_and_the_hidden_mask() {
    let (mut sprite, ids) = make(4, 2, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(2, &[RED, GREEN]), 0, 1);
    // Row 0 covers x 0..=1 and row 1 covers x 0.
    select(
        &mut sprite,
        Mask::from_spans(&[(0, 0, 1), (0, 1, 0)]),
        false,
    );
    let mut session = Session::new(Project::new(sprite));

    // Canvas x goes to 3 - x: red (0, 1) to (3, 1), green to (2, 1).
    run_once(&mut session, SpriteCommand::Flip(Flip::Horizontal));
    assert_eq!(size(&session), (4, 2));
    assert_eq!(position(&session, 0, ids[0]), (2, 1));
    assert_eq!(image(&session, 0, ids[0]), [GREEN, RED]);
    assert_eq!(mask(&session).spans(), [(2, 0, 3), (3, 1, 3)]);
    assert!(!session.sprite().selection().visible);

    // Canvas y goes to 1 - y.
    session
        .edit_sprite(SpriteCommand::Flip(Flip::Vertical))
        .unwrap();
    assert_eq!(position(&session, 0, ids[0]), (2, 0));
    assert_eq!(mask(&session).spans(), [(3, 0, 3), (2, 1, 3)]);
}

#[test]
fn crop_uses_the_shown_selection_bounds() {
    let (mut sprite, ids) = make(4, 4, 1, 2);
    set_background(&mut sprite, ids[0]);
    let grid: Vec<Rgba> = (0..16u8)
        .map(|index| [index % 4 * 10, index / 4 * 10, 0, 255])
        .collect();
    put(&mut sprite, 0, ids[0], rgba(4, &grid), 0, 0);
    put(&mut sprite, 0, ids[1], rgba(1, &[BLUE]), 2, 2);
    let mut session = Session::new(Project::new(sprite.clone()));

    // Without a shown selection there is nothing to crop to.
    let background = BLACK;
    assert!(
        session
            .edit_sprite(SpriteCommand::Crop {
                area: None,
                background
            })
            .is_err()
    );
    assert_eq!(session.revision(), 0);

    select(&mut sprite, Mask::from_spans(&[(1, 1, 2), (2, 2, 2)]), true);
    let mut session = Session::new(Project::new(sprite));
    run_once(
        &mut session,
        SpriteCommand::Crop {
            area: None,
            background,
        },
    );
    assert_eq!(size(&session), (2, 2));
    assert_eq!(
        image(&session, 0, ids[0]),
        [
            [10, 10, 0, 255],
            [20, 10, 0, 255],
            [10, 20, 0, 255],
            [20, 20, 0, 255]
        ]
    );
    assert_eq!(position(&session, 0, ids[1]), (1, 1));
    assert_eq!(mask(&session).spans(), [(0, 0, 1), (1, 1, 1)]);
}

#[test]
fn trim_crops_to_the_content_of_every_frame() {
    let (mut sprite, ids) = make(5, 4, 2, 1);
    put(&mut sprite, 0, ids[0], rgba(1, &[RED]), 1, 1);
    put(&mut sprite, 1, ids[0], rgba(1, &[GREEN]), 3, 2);
    let mut session = Session::new(Project::new(sprite));
    // Frame bounds (1, 1, 1, 1) and (3, 2, 1, 1) join to (1, 1, 3, 2).
    run_once(&mut session, SpriteCommand::Trim { background: BLACK });
    assert_eq!(size(&session), (3, 2));
    assert_eq!(position(&session, 0, ids[0]), (0, 0));
    assert_eq!(position(&session, 1, ids[0]), (2, 1));

    let (sprite, _) = make(5, 4, 1, 1);
    let mut session = Session::new(Project::new(sprite));
    assert!(
        session
            .edit_sprite(SpriteCommand::Trim { background: BLACK })
            .unwrap()
            .is_none()
    );
}

#[test]
fn trim_compares_with_the_top_left_pixel() {
    let (mut sprite, ids) = make(4, 3, 1, 1);
    set_background(&mut sprite, ids[0]);
    let mut pixels = vec![WHITE; 12];
    pixels[6] = RED;
    put(&mut sprite, 0, ids[0], rgba(4, &pixels), 0, 0);
    let mut session = Session::new(Project::new(sprite));
    session
        .edit_sprite(SpriteCommand::Trim { background: BLACK })
        .unwrap()
        .unwrap();
    assert_eq!(size(&session), (1, 1));
    assert_eq!(image(&session, 0, ids[0]), [RED]);
}

#[test]
fn transparent_color_changes_only_indexed_sprites() {
    let sprite = Sprite::blank(2, 2, Depth::Indexed).unwrap();
    let mut session = Session::new(Project::new(sprite));
    run_once(&mut session, SpriteCommand::TransparentColor(3));
    assert_eq!(session.sprite().transparent, 3);
    assert!(
        session
            .edit_sprite(SpriteCommand::TransparentColor(3))
            .unwrap()
            .is_none()
    );

    let (sprite, _) = make(2, 2, 1, 1);
    let mut session = Session::new(Project::new(sprite));
    assert!(
        session
            .edit_sprite(SpriteCommand::TransparentColor(3))
            .unwrap()
            .is_none()
    );
    assert_eq!(session.sprite().transparent, 0);
}

#[test]
fn duplicating_copies_or_flattens_the_shown_layers() {
    let (mut sprite, ids) = make(2, 1, 2, 2);
    put(&mut sprite, 0, ids[0], rgba(2, &[RED, CLEAR]), 0, 0);
    put(&mut sprite, 0, ids[1], rgba(1, &[GREEN]), 1, 0);
    put(&mut sprite, 1, ids[1], rgba(1, &[GREEN]), 0, 0);
    sprite.set_layer_visible(ids[1], false).unwrap();
    sprite
        .add_tag(Tag::new("Walk", 0, 1, TagDirection::Forward, 0, [1, 2, 3]).unwrap())
        .unwrap();
    sprite.set_frame_duration(1, 40).unwrap();
    select(&mut sprite, Mask::from_rect(rect(0, 0, 1, 1)), true);

    assert_eq!(duplicate_sprite(&sprite, false).unwrap(), sprite);

    let flat = duplicate_sprite(&sprite, true).unwrap();
    assert_eq!(flat.layers().len(), 1);
    let layer = &flat.layers()[0];
    assert_eq!(layer.name(), "Layer");
    assert!(!layer.background());
    // Frame 1 only has a cel on the hidden layer, so it stays empty.
    assert_eq!(pixels(flat.image(0, layer.id()).unwrap()), [RED, CLEAR]);
    assert!(flat.cel(1, layer.id()).is_none());
    assert_eq!(flat.frames()[1].duration(), 40);
    assert_eq!(flat.tags().len(), 1);
    assert_eq!(flat.selection(), sprite.selection());

    set_background(&mut sprite, ids[0]);
    let flat = duplicate_sprite(&sprite, true).unwrap();
    let layer = &flat.layers()[0];
    assert_eq!(layer.name(), "Background");
    assert!(layer.background());
    assert!(layer.flags().contains(LayerFlag::LockMovement));
}

#[test]
fn new_sprite_from_selection_copies_the_selected_cel_pixels() {
    let (mut sprite, ids) = make(4, 4, 1, 1);
    put(
        &mut sprite,
        0,
        ids[0],
        rgba(2, &[RED, GREEN, BLUE, WHITE]),
        1,
        1,
    );
    sprite
        .edit_layer(ids[0], |layer| {
            layer.set_flag(LayerFlag::PreferLinkedCels, true)
        })
        .unwrap();
    assert!(
        new_sprite_from_selection(&sprite, 0, ids[0])
            .unwrap()
            .is_none()
    );

    // Row 1 covers x 1..=2 and row 2 covers x 2..=3; bounds (1, 1, 3, 2).
    select(&mut sprite, Mask::from_spans(&[(1, 1, 2), (2, 2, 3)]), true);
    let created = new_sprite_from_selection(&sprite, 0, ids[0])
        .unwrap()
        .unwrap();
    assert_eq!((created.width, created.height), (3, 2));
    assert_eq!(created.frames().len(), 1);
    let layer = &created.layers()[0];
    assert_eq!(layer.name(), "Layer 1");
    assert_eq!(layer.flags(), sprite.layer(ids[0]).unwrap().flags());
    let cel = created.cel(0, layer.id()).unwrap();
    assert_eq!((cel.x, cel.y), (0, 0));
    assert_eq!(
        pixels(created.image(0, layer.id()).unwrap()),
        [RED, GREEN, CLEAR, CLEAR, WHITE, CLEAR]
    );
    assert!(created.selection().active().is_none());
}

#[test]
fn new_indexed_sprite_from_selection_keeps_the_palette_and_transparent_index() {
    let mut sprite = Sprite::blank(3, 1, Depth::Indexed).unwrap();
    let layer = sprite.layers()[0].id();
    sprite.transparent = 2;
    let palette: Vec<PaletteEntry> = [BLACK, RED, CLEAR, GREEN]
        .into_iter()
        .map(|color| PaletteEntry { color, name: None })
        .collect();
    sprite.palettes.insert(0, palette.clone());
    set_background(&mut sprite, layer);
    let image = Image::from_bytes(3, 1, Depth::Indexed, vec![1, 3, 1]).unwrap();
    put(&mut sprite, 0, layer, image, 0, 0);
    select(&mut sprite, Mask::from_spans(&[(0, 0, 0), (2, 0, 2)]), true);

    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    let created = document.new_sprite_from_selection().unwrap().unwrap();
    assert_eq!(created.transparent, 2);
    assert_eq!(created.palette(0), palette.as_slice());
    let copy = &created.layers()[0];
    assert_eq!(copy.name(), "Background");
    assert!(copy.background());
    assert_eq!(created.image(0, copy.id()).unwrap().to_bytes(), [1, 2, 1]);
}

#[test]
fn document_sprite_commands_close_the_open_gesture_first() {
    let (mut sprite, ids) = make(2, 2, 1, 1);
    put(&mut sprite, 0, ids[0], rgba(1, &[RED]), 0, 0);
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(ids[0]);
    document.begin_control();
    document.set_frame_duration(150).unwrap();
    document
        .edit_sprite(SpriteCommand::Flip(Flip::Horizontal))
        .unwrap()
        .unwrap();
    assert_eq!(document.sprite().cel(0, ids[0]).unwrap().x, 1);
    // The flip and the duration change are separate undo steps.
    document.undo().unwrap();
    assert_eq!(document.sprite().cel(0, ids[0]).unwrap().x, 0);
    assert_eq!(document.sprite().frames()[0].duration(), 150);
    document.undo().unwrap();
    assert_eq!(document.sprite().frames()[0].duration(), 100);
    assert!(document.undo().is_none());

    let copy = document.duplicate_sprite(false).unwrap();
    assert_eq!(copy, *document.sprite());
}

#[test]
fn sprite_properties_edit_is_undoable() {
    let sprite = Sprite::blank(4, 4, Depth::Indexed).unwrap();
    assert_eq!(sprite.pixel_ratio(), PixelRatio::SQUARE);
    assert_eq!(sprite.grid(), SpriteGrid::new(0, 0, 16, 16));
    let mut session = Session::new(Project::new(sprite));

    let next_ratio = PixelRatio::new(2, 1).unwrap();
    let next_grid = SpriteGrid::new(-3, 5, 24, 12);
    run_once(
        &mut session,
        SpriteCommand::Properties {
            pixel_ratio: next_ratio,
            grid: next_grid,
            transparent: Some(7),
        },
    );
    assert_eq!(session.sprite().pixel_ratio(), next_ratio);
    assert_eq!(session.sprite().grid(), next_grid);
    assert_eq!(session.sprite().transparent, 7);

    // Repeating identical properties produces no undo step.
    assert!(
        session
            .edit_sprite(SpriteCommand::Properties {
                pixel_ratio: next_ratio,
                grid: next_grid,
                transparent: Some(7),
            })
            .unwrap()
            .is_none()
    );

    // Non-indexed sprites ignore transparent index while updating pixel ratio and grid.
    let rgba = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    let mut rgba_session = Session::new(Project::new(rgba));
    run_once(
        &mut rgba_session,
        SpriteCommand::Properties {
            pixel_ratio: PixelRatio::new(1, 2).unwrap(),
            grid: SpriteGrid::NONE,
            transparent: Some(4),
        },
    );
    assert_eq!(
        rgba_session.sprite().pixel_ratio(),
        PixelRatio::new(1, 2).unwrap()
    );
    assert_eq!(rgba_session.sprite().grid(), SpriteGrid::NONE);
    assert_eq!(rgba_session.sprite().transparent, 0);
}
