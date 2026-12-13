// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerFlag, Rgba, Sprite, SpriteGrid, TileEntry, Tilemap,
    Tileset,
};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn put_rect(image: &mut Image, x0: u16, y0: u16, pixels: &[[u8; 4]], width: u16) {
    for (index, pixel) in pixels.iter().enumerate() {
        let x = x0 + (index as u16) % width;
        let y = y0 + (index as u16) / width;
        image.set_pixel(x, y, pixel);
    }
}

fn tilemap_sprite(grid: SpriteGrid, depth: Depth) -> (Sprite, pixelee_core::LayerId, usize) {
    let mut sprite = Sprite::empty(8, 8, depth).unwrap();
    sprite.set_grid(grid);
    sprite.append_frame(100).unwrap();
    let tileset = Tileset::new(0, "tiles", grid.width(), grid.height(), depth).unwrap();
    let tileset_index = sprite.add_tileset(tileset).unwrap();
    let layer = sprite
        .add_layer(Layer::tilemap("map", tileset_index as u32), 0)
        .unwrap();
    (sprite, layer, tileset_index)
}

#[test]
fn convert_to_tilemap_uses_current_grid_and_reuses_identical_tiles() {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.set_grid(SpriteGrid::new(2, 1, 2, 2));
    let layer = sprite.add_image_layer().unwrap();

    // Two identical 2x2 blocks at (2, 1) and (6, 3), one distinct block at (4, 1),
    // and empty areas in between.
    let mut img0 = Image::blank(6, 4, Depth::Rgba, 0).unwrap();
    let block_a = [RED, GREEN, BLUE, WHITE];
    let block_b = [GREEN, RED, WHITE, BLUE];
    put_rect(&mut img0, 0, 0, &block_a, 2);
    put_rect(&mut img0, 2, 0, &block_b, 2);
    put_rect(&mut img0, 4, 2, &block_a, 2);
    let mut cel0 = Cel::image(img0);
    cel0.x = 2;
    cel0.y = 1;
    sprite.set_cel(0, layer, cel0).unwrap();

    // Frame 1 overlaps grid edges at (3, 1): spans tiles (0, 0) and (1, 0).
    let mut img1 = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    put_rect(&mut img1, 0, 0, &[RED, CLEAR, CLEAR, BLUE], 2);
    let mut cel1 = Cel::image(img1);
    cel1.x = 3;
    cel1.y = 1;
    sprite.set_cel(1, layer, cel1).unwrap();

    let expected0 = sprite.render(0, None, false).unwrap();
    let expected1 = sprite.render(1, None, false).unwrap();

    let tileset_index = sprite.convert_to_tilemap(layer).unwrap();
    let info = sprite.layer(layer).unwrap();
    assert!(info.is_tilemap());
    assert_eq!(info.tileset(), Some(tileset_index as u32));

    let tileset = sprite.layer_tileset(info).unwrap();
    assert_eq!((tileset.tile_width(), tileset.tile_height()), (2, 2));
    // Tile 0 empty + block_a + block_b + 2 partial tiles from frame 1 = 5 tiles total.
    assert_eq!(tileset.tiles().len(), 5);

    let map0 = sprite.tilemap(0, layer).unwrap();
    assert_eq!((map0.width(), map0.height()), (3, 2));
    let cel0_after = sprite.cel(0, layer).unwrap();
    assert_eq!((cel0_after.x, cel0_after.y), (2, 1));
    assert_eq!(map0.get(0, 0), map0.get(2, 1));
    assert_ne!(map0.get(0, 0), Some(TileEntry::EMPTY));
    assert_ne!(map0.get(1, 0), Some(TileEntry::EMPTY));
    assert_ne!(map0.get(0, 0), map0.get(1, 0));
    assert_eq!(map0.get(1, 1), Some(TileEntry::EMPTY));

    let map1 = sprite.tilemap(1, layer).unwrap();
    let cel1_after = sprite.cel(1, layer).unwrap();
    assert_eq!((cel1_after.x, cel1_after.y), (2, 1));
    assert_eq!((map1.width(), map1.height()), (2, 1));

    assert_eq!(
        sprite.render(0, None, false).unwrap().to_bytes(),
        expected0.to_bytes()
    );
    assert_eq!(
        sprite.render(1, None, false).unwrap().to_bytes(),
        expected1.to_bytes()
    );
}

#[test]
fn convert_to_tilemap_preserves_links_and_other_depths() {
    for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
        let mut sprite = Sprite::empty(6, 4, depth).unwrap();
        sprite.append_frame(100).unwrap();
        sprite.append_frame(100).unwrap();
        let layer = sprite.add_image_layer().unwrap();

        let mut img = Image::blank(2, 2, depth, 0).unwrap();
        let pixel: &[u8] = match depth {
            Depth::Rgba => &[10, 20, 30, 255],
            Depth::Grayscale => &[200, 255],
            Depth::Indexed => &[3],
        };
        img.set_pixel(1, 0, pixel);
        let mut cel0 = Cel::image(img);
        cel0.x = 1;
        cel0.y = 1;
        sprite.set_cel(0, layer, cel0).unwrap();

        let mut link_cel = sprite.cel(0, layer).unwrap().clone();
        link_cel.data = CelData::Link(0);
        sprite.set_cel(1, layer, link_cel).unwrap();

        let expected = sprite.render(1, None, false).unwrap();
        let grid = SpriteGrid::new(0, 0, 2, 2);
        sprite.convert_to_tilemap_with_grid(layer, grid).unwrap();

        assert!(matches!(
            sprite.cel(1, layer).map(|c| &c.data),
            Some(CelData::Link(0))
        ));
        let cel0_after = sprite.cel(0, layer).unwrap();
        let cel1_after = sprite.cel(1, layer).unwrap();
        assert_eq!((cel0_after.x, cel0_after.y), (0, 0));
        assert_eq!((cel1_after.x, cel1_after.y), (0, 0));
        assert_eq!(
            sprite.render(1, None, false).unwrap().to_bytes(),
            expected.to_bytes()
        );
    }
}

#[test]
fn convert_to_tilemap_rejects_invalid_targets_without_mutating() {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let bg = sprite.add_image_layer().unwrap();
    sprite
        .edit_layer(bg, |info| info.set_flag(LayerFlag::Background, true))
        .unwrap();
    let group = sprite.add_layer(Layer::group("group"), 0).unwrap();
    let locked = sprite.add_image_layer().unwrap();
    sprite
        .edit_layer(locked, |info| info.set_flag(LayerFlag::Editable, false))
        .unwrap();
    let img = sprite.add_image_layer().unwrap();

    assert!(
        sprite
            .convert_to_tilemap_with_grid(img, SpriteGrid::new(0, 0, 0, 2))
            .is_err()
    );
    assert!(sprite.convert_to_tilemap(bg).is_err());
    assert!(sprite.convert_to_tilemap(group).is_err());
    assert!(sprite.convert_to_tilemap(locked).is_err());
    assert_eq!(sprite.tilesets().len(), 0);
    assert!(!sprite.layer(img).unwrap().is_tilemap());

    sprite.convert_to_tilemap(img).unwrap();
    assert!(sprite.convert_to_tilemap(img).is_err());
}

#[test]
fn paint_tiles_writes_all_flips_grows_cel_and_unlinks_frames() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut sprite, layer, tileset_index) = tilemap_sprite(grid, Depth::Rgba);
    sprite.append_frame(100).unwrap();

    // Non-symmetric 2x2 tile so every flip produces a distinct pixel layout:
    // [R, G]
    // [B, CLEAR]
    let mut tile_img = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    put_rect(&mut tile_img, 0, 0, &[RED, GREEN, BLUE, CLEAR], 2);
    sprite
        .edit_tileset(tileset_index, |ts| ts.push_tile(tile_img))
        .unwrap()
        .unwrap();

    // Paint initial tile in canvas cell [4..6, 2..4) so growing left/top/right/bottom is exercised.
    assert!(
        sprite
            .paint_tiles(0, layer, &[(4, 2)], TileEntry::new(1, false, false, false))
            .unwrap()
    );
    // Painting another canvas point inside the same tile cell is a no-op.
    assert!(
        !sprite
            .paint_tiles(0, layer, &[(5, 3)], TileEntry::new(1, false, false, false))
            .unwrap()
    );

    // Link frame 1 to frame 0, then paint frame 1 -> unlinks cleanly without altering frame 0.
    let mut link = sprite.cel(0, layer).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, layer, link).unwrap();
    assert!(
        sprite
            .paint_tiles(1, layer, &[(0, 0)], TileEntry::new(1, true, false, false))
            .unwrap()
    );
    assert!(matches!(
        sprite.cel(1, layer).map(|c| &c.data),
        Some(CelData::Tilemap(_))
    ));
    let map0 = sprite.tilemap(0, layer).unwrap();
    assert_eq!(
        (map0.width(), map0.height()),
        (1, 1),
        "frame 0 stayed linked-independent"
    );

    // Verify all 8 flip combinations produce distinct pixel arrangements matching Tilemap::pixel.
    let combos = [
        (false, false, false, [RED, GREEN, BLUE, CLEAR]),
        (true, false, false, [GREEN, RED, CLEAR, BLUE]),
        (false, true, false, [BLUE, CLEAR, RED, GREEN]),
        (true, true, false, [CLEAR, BLUE, GREEN, RED]),
        (false, false, true, [RED, BLUE, GREEN, CLEAR]),
        (true, false, true, [BLUE, RED, CLEAR, GREEN]),
        (false, true, true, [GREEN, CLEAR, RED, BLUE]),
        (true, true, true, [CLEAR, GREEN, BLUE, RED]),
    ];
    for (fx, fy, fd, expected) in combos {
        let entry = TileEntry::new(1, fx, fy, fd);
        sprite.paint_tiles(0, layer, &[(2, 0)], entry).unwrap();
        let actual = [
            sprite.tilemap_pixel(0, layer, 2, 0).unwrap(),
            sprite.tilemap_pixel(0, layer, 3, 0).unwrap(),
            sprite.tilemap_pixel(0, layer, 2, 1).unwrap(),
            sprite.tilemap_pixel(0, layer, 3, 1).unwrap(),
        ];
        assert_eq!(
            actual,
            [&expected[0], &expected[1], &expected[2], &expected[3]]
        );
    }

    // Reject missing tile ID and non-tilemap targets.
    assert!(
        sprite
            .paint_tiles(0, layer, &[(0, 0)], TileEntry::new(9, false, false, false))
            .is_err()
    );
    let image_layer = sprite.add_image_layer().unwrap();
    assert!(
        sprite
            .paint_tiles(
                0,
                image_layer,
                &[(0, 0)],
                TileEntry::new(1, false, false, false)
            )
            .is_err()
    );
}

#[test]
fn tilemap_grow_shifts_existing_entries() {
    let e1 = TileEntry::new(1, false, false, false);
    let e2 = TileEntry::new(2, true, false, false);
    let mut map = Tilemap::new(2, 1, vec![e1, e2]).unwrap();
    map.grow(1, 2, 4, 4).unwrap();
    assert_eq!((map.width(), map.height()), (4, 4));
    assert_eq!(map.get(1, 2), Some(e1));
    assert_eq!(map.get(2, 2), Some(e2));
    assert_eq!(map.get(0, 0), Some(TileEntry::EMPTY));
}

#[test]
fn paint_tile_pixels_manual_edits_shared_tile_and_respects_flips() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut sprite, layer, tileset_index) = tilemap_sprite(grid, Depth::Rgba);

    let tile_img = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    sprite
        .edit_tileset(tileset_index, |ts| ts.push_tile(tile_img))
        .unwrap()
        .unwrap();

    // Place tile 1 unflipped at [0..2, 0..2) and diagonal-flipped at [2..4, 0..2).
    sprite
        .paint_tiles(0, layer, &[(0, 0)], TileEntry::new(1, false, false, false))
        .unwrap();
    sprite
        .paint_tiles(0, layer, &[(2, 0)], TileEntry::new(1, false, false, true))
        .unwrap();

    let count_before = sprite.tilesets()[tileset_index].tiles().len();
    // Edit top-right pixel of the diagonal-flipped instance at canvas (3, 0):
    // tile coords (u=1, v=0) under flip_d -> tile pixel (x=0, y=1).
    assert!(
        sprite
            .paint_tile_pixels_manual(0, layer, &[((3, 0), RED)])
            .unwrap()
    );
    assert_eq!(sprite.tilesets()[tileset_index].tiles().len(), count_before);

    // Tile pixel (0, 1) is now RED on the unflipped instance at canvas (0, 1),
    // and at canvas (3, 0) on the diagonal-flipped instance.
    assert_eq!(sprite.tilemap_pixel(0, layer, 0, 1), Some(RED.as_slice()));
    assert_eq!(sprite.tilemap_pixel(0, layer, 3, 0), Some(RED.as_slice()));

    // Painting over empty tile 0 or outside the tilemap skips safely without creating tiles.
    assert!(
        !sprite
            .paint_tile_pixels_manual(0, layer, &[((0, 2), GREEN), ((6, 6), GREEN)])
            .unwrap()
    );
    assert_eq!(sprite.tilesets()[tileset_index].tiles().len(), count_before);
}

#[test]
fn convert_to_tilemap_rejects_locked_group_and_reference_and_normalizes_empty_flips() {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();

    let mut locked_group = Layer::group("locked_group");
    locked_group.set_flag(LayerFlag::Editable, false);
    let ids = sprite
        .insert_layer_tree_after(vec![(locked_group, 0), (Layer::image("child"), 1)], None)
        .unwrap();
    let child = ids[1];
    assert!(sprite.convert_to_tilemap(child).is_err());

    let mut reference = Layer::image("ref");
    reference.set_flag(LayerFlag::Reference, true);
    let ref_id = sprite.add_layer(reference, 0).unwrap();
    assert!(sprite.convert_to_tilemap(ref_id).is_err());

    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut tm_sprite, tm_layer, _) = tilemap_sprite(grid, Depth::Rgba);
    assert!(
        !tm_sprite
            .paint_tiles(0, tm_layer, &[(0, 0)], TileEntry::new(0, true, true, false))
            .unwrap()
    );
    assert!(tm_sprite.cel(0, tm_layer).is_none());
}

#[test]
fn cel_range_includes_tilemap_cels_and_deduplicates_links() {
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let (mut sprite, layer, tileset_index) = tilemap_sprite(grid, Depth::Rgba);
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let tile_img = Image::blank(2, 2, Depth::Rgba, 255).unwrap();
    sprite
        .edit_tileset(tileset_index, |ts| ts.push_tile(tile_img))
        .unwrap()
        .unwrap();
    sprite
        .paint_tiles(0, layer, &[(0, 0)], TileEntry::new(1, false, false, false))
        .unwrap();
    let mut link = sprite.cel(0, layer).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, layer, link).unwrap();
    sprite
        .paint_tiles(2, layer, &[(2, 0)], TileEntry::new(1, false, false, false))
        .unwrap();

    let range = pixelee_core::CelRange::of_cels([layer], [0, 1, 2]);
    assert_eq!(
        range.cels_for(&sprite, pixelee_core::CelTarget::Move),
        [
            pixelee_core::CelRef { layer, frame: 0 },
            pixelee_core::CelRef { layer, frame: 2 },
        ]
    );
    assert_eq!(
        range.cels_for(&sprite, pixelee_core::CelTarget::Pixels),
        [
            pixelee_core::CelRef { layer, frame: 0 },
            pixelee_core::CelRef { layer, frame: 2 },
        ]
    );
    assert_eq!(
        range.primary(&sprite, None, 0, pixelee_core::CelTarget::Move),
        Some(pixelee_core::CelRef { layer, frame: 0 })
    );
}
