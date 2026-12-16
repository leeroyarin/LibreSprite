// SPDX-License-Identifier: GPL-2.0-only

//! The paint bucket's pixel connectivity and Stop at Grid options (P27).

use pixelee_codecs::Project;
use pixelee_core::floodfill::Connectivity;
use pixelee_core::{Depth, Image, Rgba, Sprite, SpriteGrid};
use pixelee_editor::Document;
use pixelee_editor::tools::PaintBucket;

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const GREEN: Rgba = [0, 255, 0, 255];

/// Red on the diagonal of a 4 by 4 sprite, blue elsewhere.
fn document(grid: SpriteGrid) -> Document {
    let mut image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    for y in 0..4 {
        for x in 0..4 {
            let color = if x == y { RED } else { BLUE };
            assert!(image.set_pixel(x, y, &color));
        }
    }
    let mut sprite = Sprite::from_image(image).unwrap();
    sprite.set_grid(grid);
    Document::new(Project::new(sprite))
}

/// The diagonal pixels the fill turned green.
fn fill(
    grid: SpriteGrid,
    at: (u16, u16),
    contiguous: bool,
    connectivity: Connectivity,
    stop_at_grid: bool,
) -> Vec<u16> {
    let mut document = document(grid);
    let mut bucket = PaintBucket::default();
    bucket.set_contiguous(contiguous);
    bucket.set_connectivity(connectivity);
    bucket.set_stop_at_grid(stop_at_grid);
    document.press(&mut bucket, at, GREEN).unwrap();
    document.release(&mut bucket, GREEN).unwrap();
    let sprite = document.sprite();
    let image = sprite.image(0, document.layer().unwrap()).unwrap();
    for y in 0..4 {
        for x in 0..4 {
            let pixel: Rgba = image.pixel(x, y).unwrap().try_into().unwrap();
            if x != y {
                assert_eq!(pixel, BLUE, "{x},{y} outside the fill");
            }
        }
    }
    (0..4)
        .filter(|&i| image.pixel(i, i).unwrap() == GREEN)
        .collect()
}

#[test]
fn fill_connectivity_options() {
    use Connectivity::{Eight, Four};
    let grid = SpriteGrid::new(0, 0, 2, 2);
    let none = SpriteGrid::NONE;
    assert_eq!(PaintBucket::default().connectivity(), Four);
    assert!(!PaintBucket::default().stop_at_grid());

    // 4- vs 8-connected, contiguous on and off, without the grid stop.
    assert_eq!(fill(grid, (0, 0), true, Four, false), [0]);
    assert_eq!(fill(grid, (0, 0), true, Eight, false), [0, 1, 2, 3]);
    assert_eq!(fill(grid, (0, 0), false, Four, false), [0, 1, 2, 3]);
    assert_eq!(fill(grid, (0, 0), false, Eight, false), [0, 1, 2, 3]);

    // Stop at grid keeps each mode inside the pressed pixel's cell, so an
    // 8-connected fill does not escape across a cell corner.
    assert_eq!(fill(grid, (0, 0), true, Four, true), [0]);
    assert_eq!(fill(grid, (0, 0), true, Eight, true), [0, 1]);
    assert_eq!(fill(grid, (3, 3), true, Eight, true), [2, 3]);
    assert_eq!(fill(grid, (0, 0), false, Four, true), [0, 1]);
    assert_eq!(fill(grid, (0, 0), false, Eight, true), [0, 1]);

    // The grid origin moves the cells; without a grid nothing stops.
    let shifted = SpriteGrid::new(1, 1, 2, 2);
    assert_eq!(fill(shifted, (1, 1), true, Eight, true), [1, 2]);
    assert_eq!(fill(shifted, (0, 0), true, Eight, true), [0]);
    assert_eq!(fill(none, (0, 0), true, Eight, true), [0, 1, 2, 3]);
}

#[test]
fn stop_at_grid_keeps_the_fill_in_one_cell() {
    // Every pixel matches, so only the grid cell bounds the fill, in rows
    // and in columns, with its right and bottom edges outside.
    for contiguous in [true, false] {
        let mut image = Image::blank(6, 6, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&BLUE);
        let mut sprite = Sprite::from_image(image).unwrap();
        sprite.set_grid(SpriteGrid::new(1, 1, 2, 3));
        let mut document = Document::new(Project::new(sprite));
        let mut bucket = PaintBucket::default();
        bucket.set_contiguous(contiguous);
        bucket.set_stop_at_grid(true);
        document.press(&mut bucket, (2, 2), GREEN).unwrap();
        document.release(&mut bucket, GREEN).unwrap();
        let sprite = document.sprite();
        let image = sprite.image(0, document.layer().unwrap()).unwrap();
        let green: Vec<(u16, u16)> = (0..6)
            .flat_map(|y| (0..6).map(move |x| (x, y)))
            .filter(|&(x, y)| image.pixel(x, y).unwrap() == GREEN)
            .collect();
        assert_eq!(green, [(1, 1), (2, 1), (1, 2), (2, 2), (1, 3), (2, 3)]);
    }
}
