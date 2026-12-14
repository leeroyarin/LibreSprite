// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{
    CelData, CelRange, Depth, Image, InkType, Layer, LayerId, Mask, Rect, Rgba, Sprite, SpriteGrid,
    TILESET_FLAG_MATCH_DIAG, TILESET_FLAG_MATCH_X, TILESET_FLAG_MATCH_Y, TileEntry, Tileset,
};
use pixelee_editor::commands::layer::LayerCommand;
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::commands::transform::Flip;
use pixelee_editor::tools::{
    Brush, Contour, FillReference, InkOptions, PaintBucket, Picker, ShapeTool, tilemap,
};
use pixelee_editor::{Button, Document, Session, TilePixelMode, TilemapMode};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn tile_document(width: u16, height: u16, grid: SpriteGrid) -> (Document, LayerId, usize) {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    sprite.set_grid(grid);
    sprite.append_frame(100).unwrap();
    let tileset = Tileset::new(0, "tiles", grid.width(), grid.height(), Depth::Rgba).unwrap();
    let tileset_index = sprite.add_tileset(tileset).unwrap();
    let layer = sprite
        .add_layer(Layer::tilemap("map", tileset_index as u32), 0)
        .unwrap();

    // Tile 1: [RED, GREEN / BLUE, WHITE]
    let mut tile1 = Image::blank(grid.width(), grid.height(), Depth::Rgba, 0).unwrap();
    tile1.set_pixel(0, 0, &RED);
    if grid.width() > 1 {
        tile1.set_pixel(1, 0, &GREEN);
    }
    if grid.height() > 1 {
        tile1.set_pixel(0, 1, &BLUE);
    }
    if grid.width() > 1 && grid.height() > 1 {
        tile1.set_pixel(1, 1, &WHITE);
    }
    sprite
        .edit_tileset(tileset_index, |ts| ts.push_tile(tile1))
        .unwrap()
        .unwrap();

    // Tile 2: solid GREEN
    let mut tile2 = Image::blank(grid.width(), grid.height(), Depth::Rgba, 0).unwrap();
    for y in 0..grid.height() {
        for x in 0..grid.width() {
            tile2.set_pixel(x, y, &GREEN);
        }
    }
    sprite
        .edit_tileset(tileset_index, |ts| ts.push_tile(tile2))
        .unwrap()
        .unwrap();

    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    (document, layer, tileset_index)
}

#[test]
fn convert_layer_to_tilemap_uses_grid() {
    let mut sprite = Sprite::empty(8, 4, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.set_grid(SpriteGrid::new(0, 0, 2, 2));
    let layer = sprite.add_image_layer().unwrap();
    // Place identical 2x2 patterns at (0, 0) and (4, 2) and a different one at (2, 0).
    sprite
        .paint_native(
            0,
            layer,
            &[
                ((0, 0), RED),
                ((1, 0), GREEN),
                ((0, 1), BLUE),
                ((1, 1), WHITE),
                ((4, 2), RED),
                ((5, 2), GREEN),
                ((4, 3), BLUE),
                ((5, 3), WHITE),
                ((2, 0), WHITE),
                ((3, 0), RED),
            ],
        )
        .unwrap();

    let expected = sprite.render(0, None, false).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);

    document
        .edit_layer(LayerCommand::ToTilemap { layer, grid: None })
        .unwrap()
        .expect("converting image layer marks an edit");
    assert!(document.session().dirty());
    assert!(document.sprite().layer(layer).unwrap().is_tilemap());

    let tileset = document
        .sprite()
        .layer_tileset(document.sprite().layer(layer).unwrap())
        .unwrap();
    assert_eq!((tileset.tile_width(), tileset.tile_height()), (2, 2));
    // Empty tile + 2 distinct patterns = 3 tiles total.
    assert_eq!(tileset.tiles().len(), 3);

    let map = document.sprite().tilemap(0, layer).unwrap();
    assert_eq!(map.get(0, 0), map.get(2, 1));
    assert_ne!(map.get(0, 0), Some(TileEntry::EMPTY));
    assert_ne!(map.get(0, 0), map.get(1, 0));
    assert_eq!(map.get(0, 1), Some(TileEntry::EMPTY));
    assert_eq!(
        document.sprite().render(0, None, false).unwrap().to_bytes(),
        expected.to_bytes()
    );

    assert!(document.undo().is_some());
    assert!(!document.sprite().layer(layer).unwrap().is_tilemap());
    assert!(document.redo().is_some());
    assert!(document.sprite().layer(layer).unwrap().is_tilemap());
}

#[test]
fn draw_tiles_mode_writes_ids() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, _) = tile_document(8, 6, grid);
    document.set_tilemap_mode(TilemapMode::Tiles);

    let mut pencil = Brush::pencil();
    for (col, (fx, fy, fd)) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
    ]
    .into_iter()
    .enumerate()
    {
        let fg = TileEntry::new(1, fx, fy, fd);
        document.set_foreground_tile(fg);
        let x = (col as u16) * 2;
        document.press(&mut pencil, (x, 0), RED).unwrap();
        document.release(&mut pencil, RED).unwrap();

        let cel = document.sprite().cel(0, layer).unwrap();
        let map = document.sprite().tilemap(0, layer).unwrap();
        let gx = ((i32::from(x) - i32::from(cel.x)) / 2) as u16;
        let gy = ((0 - i32::from(cel.y)) / 2) as u16;
        assert_eq!(map.get(gx, gy), Some(fg));
    }

    // Secondary button writes background tile (including flip_d).
    let bg = TileEntry::new(2, true, false, true);
    document.set_background_tile(bg);
    document.set_button(Button::Secondary);
    document.press(&mut pencil, (2, 2), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    document.set_button(Button::Primary);

    // Remaining flip_d combinations via primary foreground tile.
    for (col, (fx, fy, fd)) in [
        (false, false, true),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let fg = TileEntry::new(1, fx, fy, fd);
        document.set_foreground_tile(fg);
        let x = (col as u16) * 2;
        document.press(&mut pencil, (x, 4), RED).unwrap();
        document.release(&mut pencil, RED).unwrap();
    }

    let cel = document.sprite().cel(0, layer).unwrap();
    let map = document.sprite().tilemap(0, layer).unwrap();
    let entry_at = |px: i32, py: i32| {
        let gx = ((px - i32::from(cel.x)) / 2) as u16;
        let gy = ((py - i32::from(cel.y)) / 2) as u16;
        map.get(gx, gy)
    };
    assert_eq!(entry_at(2, 2), Some(bg));
    assert_eq!(entry_at(0, 4), Some(TileEntry::new(1, false, false, true)));
    assert_eq!(entry_at(2, 4), Some(TileEntry::new(1, true, false, true)));
    assert_eq!(entry_at(4, 4), Some(TileEntry::new(1, false, true, true)));
    assert_eq!(entry_at(6, 4), Some(TileEntry::new(1, true, true, true)));

    // Eraser clears tile entry back to TileEntry::EMPTY and undo restores it.
    let mut eraser = Brush::eraser();
    document.press(&mut eraser, (2, 2), RED).unwrap();
    document.release(&mut eraser, RED).unwrap();
    let cel = document.sprite().cel(0, layer).unwrap();
    let map = document.sprite().tilemap(0, layer).unwrap();
    let gx = ((2 - i32::from(cel.x)) / 2) as u16;
    let gy = ((2 - i32::from(cel.y)) / 2) as u16;
    assert_eq!(map.get(gx, gy), Some(TileEntry::EMPTY));

    assert!(document.undo().is_some());
    let cel = document.sprite().cel(0, layer).unwrap();
    let map = document.sprite().tilemap(0, layer).unwrap();
    let gx = ((2 - i32::from(cel.x)) / 2) as u16;
    let gy = ((2 - i32::from(cel.y)) / 2) as u16;
    assert_eq!(map.get(gx, gy), Some(bg));
}

#[test]
fn draw_pixels_manual_edits_shared_tile() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, tileset_index) = tile_document(8, 4, grid);

    // Place two instances of tile 1 at (0, 0) and (4, 0) with Draw Tiles first.
    document.set_tilemap_mode(TilemapMode::Tiles);
    document.set_foreground_tile(TileEntry::new(1, false, false, false));
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (0, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    document.press(&mut pencil, (4, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();

    // Switch to Draw Pixels (Manual): editing (1, 1) edits tile 1 in-place without creating tiles.
    document.set_tilemap_mode(TilemapMode::Pixels);
    document.set_tile_pixel_mode(TilePixelMode::Manual);
    let tile_count_before = document.sprite().tilesets()[tileset_index].tiles().len();

    document.press(&mut pencil, (1, 1), GREEN).unwrap();
    document.release(&mut pencil, GREEN).unwrap();

    assert_eq!(
        document.sprite().tilesets()[tileset_index].tiles().len(),
        tile_count_before
    );
    assert_eq!(
        document.sprite().tilemap_pixel(0, layer, 1, 1),
        Some(GREEN.as_slice())
    );
    // Shared second use of tile 1 at (4, 0) reflects the edit at (5, 1) immediately.
    assert_eq!(
        document.sprite().tilemap_pixel(0, layer, 5, 1),
        Some(GREEN.as_slice())
    );

    // Undo restores the original shared tile pixel (WHITE) on both instances.
    assert!(document.undo().is_some());
    assert_eq!(
        document.sprite().tilemap_pixel(0, layer, 1, 1),
        Some(WHITE.as_slice())
    );
    assert_eq!(
        document.sprite().tilemap_pixel(0, layer, 5, 1),
        Some(WHITE.as_slice())
    );
}

#[test]
fn draw_tiles_respects_selection_preview_fill_picker_and_move_range() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, _) = tile_document(8, 8, grid);
    document.set_tilemap_mode(TilemapMode::Tiles);
    document.set_foreground_tile(TileEntry::new(1, false, false, false));

    // Selection clips tile writes to cells overlapping rect(2, 2, 4, 2) -> tiles (1,1) and (2,1).
    document
        .select(SelectCommand::Set(Mask::from_rect(rect(2, 2, 4, 2))))
        .unwrap();
    let mut line = ShapeTool::line();
    document.press(&mut line, (0, 2), RED).unwrap();
    document.drag(&mut line, (6, 2), RED).unwrap();
    document.release(&mut line, RED).unwrap();

    let tile_at = |doc: &Document, px: i32, py: i32| {
        let cel = doc.sprite().cel(0, layer).unwrap();
        let map = doc.sprite().tilemap(0, layer).unwrap();
        let gx = usize::try_from((px - i32::from(cel.x)) / 2).ok();
        let gy = usize::try_from((py - i32::from(cel.y)) / 2).ok();
        match (gx, gy) {
            (Some(gx), Some(gy)) => map.get(gx as u16, gy as u16).unwrap_or(TileEntry::EMPTY),
            _ => TileEntry::EMPTY,
        }
    };
    assert_eq!(tile_at(&document, 0, 2), TileEntry::EMPTY);
    assert_eq!(
        tile_at(&document, 2, 2),
        TileEntry::new(1, false, false, false)
    );
    assert_eq!(
        tile_at(&document, 4, 2),
        TileEntry::new(1, false, false, false)
    );
    assert_eq!(tile_at(&document, 6, 2), TileEntry::EMPTY);

    // Clear selection, preview rectangle drag restores intermediate tile cells cleanly.
    document.select(SelectCommand::Deselect).unwrap();
    let mut rect_tool = ShapeTool::rectangle();
    document.set_foreground_tile(TileEntry::new(2, false, false, false));
    document.press(&mut rect_tool, (0, 0), RED).unwrap();
    document.drag(&mut rect_tool, (4, 4), RED).unwrap();
    document.drag(&mut rect_tool, (2, 0), RED).unwrap();
    document.release(&mut rect_tool, RED).unwrap();
    assert_eq!(
        document
            .sprite()
            .tilemap_pixel(0, layer, 4, 4)
            .unwrap_or(&CLEAR),
        &CLEAR
    );

    // Flood fill in Draw Tiles replaces contiguous EMPTY cells in the bottom half with tile 1,
    // stopped by the existing tile 1/2 entries.
    document.set_foreground_tile(TileEntry::new(1, true, false, false));
    let mut bucket = PaintBucket::default();
    document.press(&mut bucket, (0, 6), RED).unwrap();
    document.release(&mut bucket, RED).unwrap();
    assert_eq!(
        tile_at(&document, 0, 6),
        TileEntry::new(1, true, false, false)
    );
    // pick_tile helper matches tile at clicked canvas coordinate.
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (0, 6)),
        Some(TileEntry::new(1, true, false, false))
    );
    // Still works via Picker color sampling on tilemap too.
    let mut picker = Picker;
    let picked = document.press(&mut picker, (0, 0), RED).unwrap();
    assert_eq!(picked.picked, Some(GREEN));

    // Manual pixel PaintBucket uses Source::Tilemap pixels to flood-fill inside tile 2 (solid GREEN).
    document.set_tilemap_mode(TilemapMode::Pixels);
    document.set_tile_pixel_mode(TilePixelMode::Manual);
    document.press(&mut bucket, (0, 0), BLUE).unwrap();
    document.release(&mut bucket, BLUE).unwrap();
    assert_eq!(
        document.sprite().tilemap_pixel(0, layer, 1, 1),
        Some(BLUE.as_slice())
    );

    // Moving a cel range containing a tilemap layer shifts its cel position cleanly.
    let mut session = Session::new(Project::new(document.sprite().clone()));
    let range = CelRange::of_cels([layer], [0]);
    let before = session.sprite().cel(0, layer).map(|c| (c.x, c.y)).unwrap();
    session
        .move_range(&range, Some(layer), 0, 2, 2, None)
        .unwrap();
    let after = session.sprite().cel(0, layer).map(|c| (c.x, c.y)).unwrap();
    assert_eq!(after, (before.0 + 2, before.1 + 2));
}

#[test]
fn restore_tiles_shrinks_preview_padding_and_preserves_linked_cel() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, _) = tile_document(8, 8, grid);
    document.set_tilemap_mode(TilemapMode::Tiles);
    document.set_foreground_tile(TileEntry::new(1, false, false, false));

    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (4, 4), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    let mut sprite = document.sprite().clone();
    sprite.append_frame(100).unwrap();
    let mut link = sprite.cel(0, layer).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, layer, link).unwrap();
    document.replace_sprite(sprite).unwrap();

    // Drag rectangle from (4, 4) -> (0, 0) -> (4, 4) on frame 0: must shrink back to 1x1 at (4, 4).
    document.set_foreground_tile(TileEntry::new(2, false, false, false));
    let mut rect_tool = ShapeTool::rectangle();
    document.press(&mut rect_tool, (4, 4), RED).unwrap();
    document.drag(&mut rect_tool, (0, 0), RED).unwrap();
    assert_eq!(
        document
            .sprite()
            .tilemap(0, layer)
            .map(|m| (m.width(), m.height())),
        Some((3, 3))
    );
    document.drag(&mut rect_tool, (4, 4), RED).unwrap();
    document.release(&mut rect_tool, RED).unwrap();
    let cel0 = document.sprite().cel(0, layer).unwrap();
    let map0 = document.sprite().tilemap(0, layer).unwrap();
    assert_eq!((cel0.x, cel0.y, map0.width(), map0.height()), (4, 4, 1, 1));
    assert_eq!(map0.get(0, 0), Some(TileEntry::new(2, false, false, false)));

    // Drag filled rectangle on linked frame 1 from (4, 4) -> (0, 0) -> (4, 4) with tile 2
    // (same as linked frame 0): shrinks back to 1x1 at (4, 4) and restores CelData::Link(0)!
    document.set_frame(1);
    document.set_foreground_tile(TileEntry::new(2, false, false, false));
    let mut filled_rect = ShapeTool::filled_rectangle();
    document.press(&mut filled_rect, (4, 4), RED).unwrap();
    document.drag(&mut filled_rect, (0, 0), RED).unwrap();
    assert_eq!(
        document
            .sprite()
            .tilemap(1, layer)
            .map(|m| (m.width(), m.height())),
        Some((3, 3))
    );
    document.drag(&mut filled_rect, (4, 4), RED).unwrap();
    document.release(&mut filled_rect, RED).unwrap();
    let cel1 = document.sprite().cel(1, layer).unwrap();
    let map1 = document.sprite().tilemap(1, layer).unwrap();
    assert_eq!((cel1.x, cel1.y, map1.width(), map1.height()), (4, 4, 1, 1));
    assert!(matches!(cel1.data, CelData::Link(0)));
}

#[test]
fn tilemap_clear_flip_rotate_and_shift_do_not_error_or_panic() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, _) = tile_document(8, 8, grid);
    document.set_tilemap_mode(TilemapMode::Tiles);
    document.set_foreground_tile(TileEntry::new(1, false, false, false));
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (0, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();

    // Selection extending past cel bounds must not cause clear() or flip_cel() to error/panic.
    document
        .select(SelectCommand::Set(Mask::from_rect(rect(0, 0, 4, 4))))
        .unwrap();
    document.clear().unwrap();
    document
        .select(SelectCommand::Set(Mask::from_rect(rect(0, 0, 4, 4))))
        .unwrap();
    document
        .session_mut()
        .flip_cel(0, layer, Flip::Horizontal, [0; 4])
        .unwrap();

    // Mixed image + tilemap range transforms keep image layers working and skip tilemaps safely.
    let (img_layer, _) = document.session_mut().add_layer().unwrap();
    document.set_layer(img_layer);
    document
        .session_mut()
        .paint(0, img_layer, &[(0, 0)], RED)
        .unwrap();
    let range = CelRange::of_cels([img_layer, layer], [0]);
    document
        .session_mut()
        .flip_range(&range, Flip::Horizontal, [0; 4])
        .unwrap();
    document.session_mut().rotate_range(&range, 90.0).unwrap();
    document.session_mut().shift_range(&range, 1, 0).unwrap();
    document.session_mut().fill_range(&range, GREEN).unwrap();
}

#[test]
fn move_range_and_range_stroke_replay_include_tilemap_cels() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, _) = tile_document(8, 4, grid);
    document.set_tilemap_mode(TilemapMode::Tiles);
    document.set_foreground_tile(TileEntry::new(1, false, false, false));

    let mut sprite = document.sprite().clone();
    sprite.append_frame(100).unwrap();
    sprite
        .paint_tiles(0, layer, &[(0, 0)], TileEntry::new(1, false, false, false))
        .unwrap();
    sprite
        .paint_tiles(1, layer, &[(0, 0)], TileEntry::new(1, false, false, false))
        .unwrap();
    document.replace_sprite(sprite).unwrap();

    // move_range with active=None finds the tilemap cel and moves it cleanly.
    let range = CelRange::of_cels([layer], [0, 1]);
    document
        .session_mut()
        .move_range(&range, None, 0, 2, 0, None)
        .unwrap()
        .expect("move_range moved tilemap cels");
    assert_eq!(document.sprite().cel(0, layer).map(|c| c.x), Some(2));
    assert_eq!(document.sprite().cel(1, layer).map(|c| c.x), Some(2));

    // Range paint stroke in Draw Tiles mode replays onto frame 1 as one undo step.
    document.set_range(Some(range));
    document.set_foreground_tile(TileEntry::new(2, false, false, false));
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (4, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (4, 0)),
        Some(TileEntry::new(2, false, false, false))
    );
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 1, layer, (4, 0)),
        Some(TileEntry::new(2, false, false, false))
    );
    assert!(document.undo().is_some());
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 1, layer, (4, 0)),
        None
    );
}

#[test]
fn draw_tiles_guards_pixel_mutations_and_manual_blends_without_double_apply() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, tileset_index) = tile_document(8, 4, grid);
    document.set_tilemap_mode(TilemapMode::Tiles);
    document.set_foreground_tile(TileEntry::new(2, false, false, false));
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (0, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    document.press(&mut pencil, (4, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();

    let tile2_before = document.sprite().tilesets()[tileset_index]
        .tile(2)
        .unwrap()
        .image()
        .unwrap()
        .to_bytes();

    // Blur, Jumble, and PaintBucket(AllLayers) in Draw Tiles mode must NOT mutate shared tile 2.
    let mut blur = Brush::blur();
    document.press(&mut blur, (0, 0), RED).unwrap();
    document.release(&mut blur, RED).unwrap();
    let mut bucket = PaintBucket::default();
    bucket.set_reference(FillReference::AllLayers);
    document.press(&mut bucket, (0, 0), RED).unwrap();
    document.release(&mut bucket, RED).unwrap();
    assert_eq!(
        document.sprite().tilesets()[tileset_index]
            .tile(2)
            .unwrap()
            .image()
            .unwrap()
            .to_bytes(),
        tile2_before
    );

    // Contour in Draw Tiles mode paints tile 1.
    document.set_foreground_tile(TileEntry::new(1, false, false, false));
    let mut contour = Contour::default();
    document.press(&mut contour, (2, 0), RED).unwrap();
    document.drag(&mut contour, (2, 2), RED).unwrap();
    document.release(&mut contour, RED).unwrap();
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (2, 0)),
        Some(TileEntry::new(1, false, false, false))
    );

    // Manual Draw Pixels with 50% opacity blends from gesture.before without double-applying
    // when dragging across two instances of tile 2 in one gesture.
    document.set_tilemap_mode(TilemapMode::Pixels);
    document.set_tile_pixel_mode(TilePixelMode::Manual);
    let mut alpha_pencil = Brush::pencil();
    alpha_pencil.set_ink(InkOptions {
        ink: InkType::AlphaCompositing,
        opacity: 128,
    });
    document.press(&mut alpha_pencil, (0, 0), RED).unwrap();
    let after_first = document
        .sprite()
        .tilemap_pixel(0, layer, 0, 0)
        .unwrap()
        .to_vec();
    document.drag(&mut alpha_pencil, (4, 0), RED).unwrap();
    document.release(&mut alpha_pencil, RED).unwrap();
    let after_second = document
        .sprite()
        .tilemap_pixel(0, layer, 0, 0)
        .unwrap()
        .to_vec();
    assert_eq!(after_first, after_second);
    assert_ne!(after_first.as_slice(), &GREEN);
    assert_ne!(after_first.as_slice(), &RED);
}

#[test]
fn draw_pixels_auto_and_stack_modes() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut document, layer, tileset_index) = tile_document(8, 4, grid);

    // TilePixelMode defaults to Auto.
    assert_eq!(document.tile_pixel_mode(), TilePixelMode::Auto);

    // Place tile 1 at (0,0) and (2,0), and tile 2 at (4,0).
    document.set_tilemap_mode(TilemapMode::Tiles);
    let mut tile_brush = Brush::pencil();
    document.set_foreground_tile(TileEntry::new(1, false, false, false));
    document.press(&mut tile_brush, (0, 0), RED).unwrap();
    document.release(&mut tile_brush, RED).unwrap();
    document.press(&mut tile_brush, (2, 0), RED).unwrap();
    document.release(&mut tile_brush, RED).unwrap();
    document.set_foreground_tile(TileEntry::new(2, false, false, false));
    document.press(&mut tile_brush, (4, 0), RED).unwrap();
    document.release(&mut tile_brush, RED).unwrap();

    // Auto mode: painting pixels splits shared tile 1 into tile 3 at (0,0), leaving (2,0) on tile 1.
    document.set_tilemap_mode(TilemapMode::Pixels);
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (0, 0), WHITE).unwrap();
    document.release(&mut pencil, WHITE).unwrap();
    assert_eq!(document.sprite().tilesets()[tileset_index].tiles().len(), 4);
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (0, 0)),
        Some(TileEntry::new(3, false, false, false))
    );
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (2, 0)),
        Some(TileEntry::new(1, false, false, false))
    );

    // Auto mode: Eraser on sole-instance tile 3 clears cell pixels until empty and prunes tile 3.
    let mut eraser = Brush::eraser();
    document.press(&mut eraser, (0, 0), CLEAR).unwrap();
    document.drag(&mut eraser, (1, 0), CLEAR).unwrap();
    document.drag(&mut eraser, (0, 1), CLEAR).unwrap();
    document.drag(&mut eraser, (1, 1), CLEAR).unwrap();
    document.release(&mut eraser, CLEAR).unwrap();
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (0, 0)),
        Some(TileEntry::EMPTY)
    );
    assert_eq!(document.sprite().tilesets()[tileset_index].tiles().len(), 3);

    // Undo restores tile 3 and cell (0,0), Redo clears and prunes again.
    assert!(document.undo().is_some());
    assert_eq!(document.sprite().tilesets()[tileset_index].tiles().len(), 4);
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (0, 0)),
        Some(TileEntry::new(3, false, false, false))
    );
    assert!(document.redo().is_some());
    assert_eq!(document.sprite().tilesets()[tileset_index].tiles().len(), 3);
    assert_eq!(
        tilemap::pick_tile(document.sprite(), 0, layer, (0, 0)),
        Some(TileEntry::EMPTY)
    );

    // Enable flip matching on the tileset and draw X-flipped tile 1 into empty cell (0,0).
    let (flip_seed, flip_layer, flip_ts) = tile_document(8, 4, grid);
    let mut flip_sprite = flip_seed.sprite().clone();
    flip_sprite
        .edit_tileset(flip_ts, |ts| {
            ts.set_flags(
                ts.flags() | TILESET_FLAG_MATCH_X | TILESET_FLAG_MATCH_Y | TILESET_FLAG_MATCH_DIAG,
            )
            .unwrap();
        })
        .unwrap();
    let mut flip_doc = Document::new(Project::new(flip_sprite));
    flip_doc.set_layer(flip_layer);
    // Keep tiles 1 and 2 in use at (6, 2) and (6, 0) while drawing into empty cell (0, 0).
    flip_doc.set_tilemap_mode(TilemapMode::Tiles);
    flip_doc.set_foreground_tile(TileEntry::new(1, false, false, false));
    flip_doc.press(&mut tile_brush, (6, 2), RED).unwrap();
    flip_doc.release(&mut tile_brush, RED).unwrap();
    flip_doc.set_foreground_tile(TileEntry::new(2, false, false, false));
    flip_doc.press(&mut tile_brush, (6, 0), RED).unwrap();
    flip_doc.release(&mut tile_brush, RED).unwrap();

    flip_doc.set_tilemap_mode(TilemapMode::Pixels);
    flip_doc.press(&mut pencil, (0, 0), GREEN).unwrap();
    flip_doc.release(&mut pencil, GREEN).unwrap();
    flip_doc.press(&mut pencil, (1, 0), RED).unwrap();
    flip_doc.release(&mut pencil, RED).unwrap();
    flip_doc.press(&mut pencil, (0, 1), WHITE).unwrap();
    flip_doc.release(&mut pencil, WHITE).unwrap();
    flip_doc.press(&mut pencil, (1, 1), BLUE).unwrap();
    flip_doc.release(&mut pencil, BLUE).unwrap();
    // Intermediate cells pruned cleanly, ending on reused X-flipped tile 1.
    assert_eq!(flip_doc.sprite().tilesets()[flip_ts].tiles().len(), 3);
    assert_eq!(
        tilemap::pick_tile(flip_doc.sprite(), 0, flip_layer, (0, 0)),
        Some(TileEntry::new(1, true, false, false))
    );

    // Alpha compositing across two shared instances of tile 2 in Auto mode must not double-apply.
    let mut alpha_pencil = Brush::pencil();
    alpha_pencil.set_ink(InkOptions {
        ink: InkType::AlphaCompositing,
        opacity: 128,
    });
    flip_doc.set_tilemap_mode(TilemapMode::Tiles);
    flip_doc.set_foreground_tile(TileEntry::new(2, false, false, false));
    flip_doc.press(&mut tile_brush, (2, 0), RED).unwrap();
    flip_doc.release(&mut tile_brush, RED).unwrap();
    flip_doc.press(&mut tile_brush, (4, 0), RED).unwrap();
    flip_doc.release(&mut tile_brush, RED).unwrap();
    flip_doc.set_tilemap_mode(TilemapMode::Pixels);
    // Drag across adjacent pixels (3, 0) -> (4, 0) spanning two shared tile 2 instances:
    // both pixels must get identical single-applied alpha blend, and MATCH_X reuses one tile.
    flip_doc.press(&mut alpha_pencil, (3, 0), RED).unwrap();
    let expected_alpha = flip_doc
        .sprite()
        .tilemap_pixel(0, flip_layer, 3, 0)
        .unwrap()
        .to_vec();
    assert_ne!(expected_alpha.as_slice(), &GREEN);
    assert_ne!(expected_alpha.as_slice(), &RED);
    flip_doc.drag(&mut alpha_pencil, (3, 0), RED).unwrap();
    flip_doc.drag(&mut alpha_pencil, (4, 0), RED).unwrap();
    flip_doc.release(&mut alpha_pencil, RED).unwrap();
    assert_eq!(
        flip_doc
            .sprite()
            .tilemap_pixel(0, flip_layer, 3, 0)
            .unwrap(),
        expected_alpha.as_slice()
    );
    assert_eq!(
        flip_doc
            .sprite()
            .tilemap_pixel(0, flip_layer, 4, 0)
            .unwrap(),
        expected_alpha.as_slice()
    );
    // Both cells share new tile 3 (X-flipped on cell 2); tile 2 stays alive at (6, 0) -> len == 4.
    assert_eq!(flip_doc.sprite().tilesets()[flip_ts].tiles().len(), 4);
    assert_eq!(
        tilemap::pick_tile(flip_doc.sprite(), 0, flip_layer, (2, 0)).map(|e| e.id()),
        tilemap::pick_tile(flip_doc.sprite(), 0, flip_layer, (4, 0)).map(|e| e.id())
    );

    // Stack mode: creates new tiles without pruning unused ones, and ShapeTool preview does not
    // leave orphan temporary preview tiles behind after drag + release.
    let (mut stack_doc, stack_layer, stack_ts) = tile_document(8, 4, grid);
    stack_doc.set_tilemap_mode(TilemapMode::Tiles);
    stack_doc.set_foreground_tile(TileEntry::new(2, false, false, false));
    stack_doc.press(&mut tile_brush, (0, 0), RED).unwrap();
    stack_doc.release(&mut tile_brush, RED).unwrap();
    stack_doc.set_tilemap_mode(TilemapMode::Pixels);
    stack_doc.set_tile_pixel_mode(TilePixelMode::Stack);

    // Replace sole instance of tile 2 with a new color: tile 3 added, tile 2 retained.
    stack_doc.press(&mut pencil, (0, 0), BLUE).unwrap();
    stack_doc.release(&mut pencil, BLUE).unwrap();
    assert_eq!(stack_doc.sprite().tilesets()[stack_ts].tiles().len(), 4);
    assert_eq!(
        tilemap::pick_tile(stack_doc.sprite(), 0, stack_layer, (0, 0)),
        Some(TileEntry::new(3, false, false, false))
    );

    // ShapeTool drag preview across multiple cells restores before state without leaving preview tiles.
    let mut line = ShapeTool::line();
    stack_doc.press(&mut line, (2, 0), WHITE).unwrap();
    stack_doc.drag(&mut line, (5, 0), WHITE).unwrap();
    stack_doc.drag(&mut line, (3, 0), WHITE).unwrap();
    stack_doc.release(&mut line, WHITE).unwrap();
    // Line (2,0)-(3,0) creates only 1 new tile ([WHITE, WHITE / CLEAR, CLEAR]) at index 4.
    assert_eq!(stack_doc.sprite().tilesets()[stack_ts].tiles().len(), 5);
    assert_eq!(
        tilemap::pick_tile(stack_doc.sprite(), 0, stack_layer, (2, 0)),
        Some(TileEntry::new(4, false, false, false))
    );
    assert!(matches!(
        tilemap::pick_tile(stack_doc.sprite(), 0, stack_layer, (4, 0)),
        None | Some(TileEntry::EMPTY)
    ));
    assert_eq!(stack_doc.sprite().tilemap_pixel(0, stack_layer, 4, 0), None);

    // Undo / Redo on Stack mode restores exact tileset length and cel.
    assert!(stack_doc.undo().is_some());
    assert_eq!(stack_doc.sprite().tilesets()[stack_ts].tiles().len(), 4);
    assert!(stack_doc.redo().is_some());
    assert_eq!(stack_doc.sprite().tilesets()[stack_ts].tiles().len(), 5);
}
