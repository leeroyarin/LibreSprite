// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{BlendMode, Cel, Depth, Image, Layer, PaletteEntry, Rgba, Sprite};
use pixelee_versions::{
    DIFF_ADDED, DIFF_MODIFIED, DIFF_REMOVED, DiffCounts, diff_images, diff_sprites, flatten_frame,
};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const OLIVE: Rgba = [100, 150, 50, 255];

/// An RGBA image with the given rows of pixels.
fn image(rows: &[&[Rgba]]) -> Image {
    let mut image = Image::blank(rows[0].len() as u16, rows.len() as u16, Depth::Rgba, 0).unwrap();
    for (y, row) in rows.iter().enumerate() {
        for (x, pixel) in row.iter().enumerate() {
            image.set_pixel(x as u16, y as u16, pixel);
        }
    }
    image
}

fn pixel(image: &Image, x: u16, y: u16) -> Rgba {
    image.pixel(x, y).unwrap().try_into().unwrap()
}

fn one(was: Rgba, now: Rgba) -> (Rgba, DiffCounts) {
    let (diff, counts) = diff_images(&image(&[&[was]]), &image(&[&[now]])).unwrap();
    (pixel(&diff, 0, 0), counts)
}

fn counts(changed: u64, added: u64, removed: u64, modified: u64, total: u64) -> DiffCounts {
    DiffCounts {
        changed,
        added,
        removed,
        modified,
        total,
    }
}

/// A one-layer RGBA sprite whose frames hold the given images.
fn sprite(frames: &[Image]) -> Sprite {
    let (w, h) = (frames[0].width(), frames[0].height());
    let mut sprite = Sprite::empty(w, h, Depth::Rgba).unwrap();
    let layer = sprite.add_layer(Layer::image("Layer"), 0).unwrap();
    for (frame, image) in frames.iter().enumerate() {
        sprite.append_frame(100).unwrap();
        sprite
            .set_cel(frame as u16, layer, Cel::image(image.clone()))
            .unwrap();
    }
    sprite
}

fn filled(w: u16, h: u16, color: Rgba) -> Image {
    let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&color);
    image
}

#[test]
fn version_diff_both_transparent_is_unchanged() {
    // Fully transparent pixels count as transparent whatever their color channels hold.
    for (was, now) in [
        (CLEAR, CLEAR),
        ([10, 20, 30, 0], CLEAR),
        ([10, 20, 30, 0], [90, 80, 70, 0]),
    ] {
        assert_eq!(
            one(was, now),
            (CLEAR, counts(0, 0, 0, 0, 1)),
            "{was:?} {now:?}"
        );
    }
}

#[test]
fn version_diff_identical_is_dimmed_gray() {
    // Opaque: (100 + 300 + 50) / 4 = 112, alpha 255 × 90 / 256 = 89.
    assert_eq!(
        one(OLIVE, OLIVE),
        ([112, 112, 112, 89], counts(0, 0, 0, 0, 1))
    );
    // Half transparent: alpha 128 × 90 / 256 = 45; the gray rounds down, 255 / 4 = 63.
    let half = [255, 0, 0, 128];
    assert_eq!(one(half, half), ([63, 63, 63, 45], counts(0, 0, 0, 0, 1)));
    // The faintest visible pixel stays counted as unchanged and becomes transparent.
    let faint = [255, 255, 255, 1];
    assert_eq!(
        one(faint, faint),
        ([255, 255, 255, 0], counts(0, 0, 0, 0, 1))
    );
}

#[test]
fn version_diff_added_pixel() {
    assert_eq!(one(CLEAR, RED), (DIFF_ADDED, counts(1, 1, 0, 0, 1)));
    assert_eq!(DIFF_ADDED, [16, 245, 150, 255]);
    // A transparent pixel with color channels set is still transparent.
    assert_eq!(
        one([9, 9, 9, 0], [0, 0, 0, 1]),
        (DIFF_ADDED, counts(1, 1, 0, 0, 1))
    );
}

#[test]
fn version_diff_removed_pixel() {
    assert_eq!(one(RED, CLEAR), (DIFF_REMOVED, counts(1, 0, 1, 0, 1)));
    assert_eq!(DIFF_REMOVED, [255, 60, 90, 255]);
    assert_eq!(
        one([0, 0, 0, 1], [9, 9, 9, 0]),
        (DIFF_REMOVED, counts(1, 0, 1, 0, 1))
    );
}

#[test]
fn version_diff_modified_pixel() {
    assert_eq!(DIFF_MODIFIED, [255, 190, 20, 255]);
    // A color change, a single channel off by one, and an alpha-only change.
    for (was, now) in [
        (RED, BLUE),
        (OLIVE, [100, 151, 50, 255]),
        (RED, [255, 0, 0, 128]),
    ] {
        assert_eq!(
            one(was, now),
            (DIFF_MODIFIED, counts(1, 0, 0, 1, 1)),
            "{was:?} {now:?}"
        );
    }
}

#[test]
fn version_diff_counts_are_consistent() {
    // Row by row: unchanged, added, removed, modified, both transparent, modified.
    let was = image(&[&[OLIVE, CLEAR, RED], &[RED, CLEAR, BLUE]]);
    let now = image(&[&[OLIVE, BLUE, CLEAR], &[BLUE, CLEAR, RED]]);
    let (diff, found) = diff_images(&was, &now).unwrap();
    assert_eq!(found, counts(4, 1, 1, 2, 6));
    assert_eq!(found.changed, found.added + found.removed + found.modified);
    let expected = [
        [[112, 112, 112, 89], DIFF_ADDED, DIFF_REMOVED],
        [DIFF_MODIFIED, CLEAR, DIFF_MODIFIED],
    ];
    for (y, row) in expected.iter().enumerate() {
        for (x, color) in row.iter().enumerate() {
            assert_eq!(pixel(&diff, x as u16, y as u16), *color, "{x},{y}");
        }
    }
    // Swapping the sides swaps added and removed.
    let (_, swapped) = diff_images(&now, &was).unwrap();
    assert_eq!(swapped, counts(4, 1, 1, 2, 6));
    // Non-RGBA images are refused.
    let indexed = Image::blank(3, 2, Depth::Indexed, 0).unwrap();
    assert!(diff_images(&indexed, &now).is_err());
    assert!(diff_images(&was, &indexed).is_err());
}

#[test]
fn version_diff_different_sizes_use_union_area() {
    // The version is 2 × 3, the current document 3 × 2: the area is 3 × 3.
    let was = image(&[&[RED, RED], &[RED, CLEAR], &[RED, CLEAR]]);
    let now = image(&[&[RED, RED, BLUE], &[RED, CLEAR, CLEAR]]);
    let (diff, found) = diff_images(&was, &now).unwrap();
    assert_eq!((diff.width(), diff.height()), (3, 3));
    // (2, 0) is outside the version: added. (0, 2) is outside the current document: removed.
    // (2, 1), (1, 2) and (2, 2) are outside one or both and transparent: nothing.
    assert_eq!(found, counts(2, 1, 1, 0, 9));
    assert_eq!(pixel(&diff, 2, 0), DIFF_ADDED);
    assert_eq!(pixel(&diff, 0, 2), DIFF_REMOVED);
    for (x, y) in [(2, 1), (1, 2), (2, 2), (1, 1)] {
        assert_eq!(pixel(&diff, x, y), CLEAR, "{x},{y}");
    }

    // A grown canvas reports the new area as added.
    let version = sprite(&[filled(2, 2, RED)]);
    let current = sprite(&[filled(4, 3, RED)]);
    let result = diff_sprites(&version, &current, 0).unwrap();
    assert_eq!((result.width, result.height), (4, 3));
    assert_eq!(result.counts, counts(8, 8, 0, 0, 12));
    assert_eq!((result.version.width(), result.version.height()), (2, 2));
    assert_eq!((result.current.width(), result.current.height()), (4, 3));
    // A shrunk one reports it as removed.
    let result = diff_sprites(&current, &version, 0).unwrap();
    assert_eq!(result.counts, counts(8, 0, 8, 0, 12));
}

#[test]
fn version_diff_clamps_frame_per_sprite() {
    let version = sprite(&[filled(2, 1, RED), filled(2, 1, OLIVE), filled(2, 1, BLUE)]);
    let current = sprite(&[
        filled(2, 1, RED),
        filled(2, 1, OLIVE),
        filled(2, 1, OLIVE),
        filled(2, 1, OLIVE),
        filled(2, 1, OLIVE),
        filled(2, 1, BLUE),
    ]);
    // Frame 5: the version's last frame (2, blue) against the current frame 5 (blue).
    let result = diff_sprites(&version, &current, 5).unwrap();
    assert_eq!(
        (
            result.version_frame,
            result.current_frame,
            result.compared_frame
        ),
        (2, 5, 5)
    );
    assert_eq!((result.version_frames, result.current_frames), (3, 6));
    assert_eq!(result.counts, counts(0, 0, 0, 0, 2));
    // Frame 3: the version's last frame (blue) against olive.
    let result = diff_sprites(&version, &current, 3).unwrap();
    assert_eq!((result.version_frame, result.current_frame), (2, 3));
    assert_eq!(result.counts.modified, 2);
    // Frame 1 exists in both.
    let result = diff_sprites(&version, &current, 1).unwrap();
    assert_eq!((result.version_frame, result.current_frame), (1, 1));
    assert_eq!(result.counts.changed, 0);
    // Far past both, the reported frame is still the one asked for.
    let result = diff_sprites(&current, &version, 1000).unwrap();
    assert_eq!(
        (
            result.version_frame,
            result.current_frame,
            result.compared_frame
        ),
        (5, 2, 1000)
    );
    assert_eq!(result.counts.changed, 0);
    // The renders are the compared frames.
    assert_eq!(pixel(&result.version, 0, 0), BLUE);
    assert_eq!(pixel(&result.current, 0, 0), BLUE);
    // A sprite without frames counts as one frame.
    let empty = Sprite::empty(2, 1, Depth::Rgba).unwrap();
    assert_eq!(flatten_frame(&empty, 0).map(|i| i.width()).ok(), Some(2));
    let result = diff_sprites(&empty, &version, 2).unwrap();
    assert_eq!((result.version_frames, result.version_frame), (1, 0));
    assert_eq!(result.counts, counts(2, 2, 0, 0, 2));
}

#[test]
fn version_diff_compares_flattened_visible_result() {
    let base = sprite(&[filled(2, 1, RED)]);
    let mut version = base.clone();
    let hidden = version.add_layer(Layer::image("Hidden"), 0).unwrap();
    version
        .set_cel(0, hidden, Cel::image(filled(2, 1, BLUE)))
        .unwrap();
    version
        .edit_layer(hidden, |layer| layer.set_visible(false))
        .unwrap();
    // A change on a hidden layer is no change.
    let mut current = version.clone();
    current
        .set_cel(0, hidden, Cel::image(filled(2, 1, OLIVE)))
        .unwrap();
    assert_eq!(
        diff_sprites(&version, &current, 0).unwrap().counts.changed,
        0
    );
    // Showing it is.
    current
        .edit_layer(hidden, |layer| layer.set_visible(true))
        .unwrap();
    let result = diff_sprites(&version, &current, 0).unwrap();
    assert_eq!(result.counts, counts(2, 0, 0, 2, 2));
    assert_eq!(pixel(&result.current, 0, 0), OLIVE);
    // Opacity and blend modes reach the compared colors.
    let mut faded = current.clone();
    faded
        .edit_layer(hidden, |layer| layer.set_opacity(0))
        .unwrap();
    assert_eq!(diff_sprites(&base, &faded, 0).unwrap().counts.changed, 0);
    let mut blended = current.clone();
    blended
        .edit_layer(hidden, |layer| layer.set_blend(BlendMode::Multiply))
        .unwrap();
    let result = diff_sprites(&current, &blended, 0).unwrap();
    assert_eq!(result.counts.modified, 2);
    assert_eq!(pixel(&result.current, 0, 0), [100, 0, 0, 255]);
}

#[test]
fn version_diff_compares_rendered_colors_across_modes() {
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
            color: BLUE,
            name: None,
        },
    ];
    // An indexed sprite: index 0 is transparent, then red and blue.
    let mut indexed = Sprite::blank(3, 1, Depth::Indexed).unwrap();
    indexed.palettes.insert(0, palette);
    let layer = indexed.layers()[0].id();
    let cel = Image::from_bytes(3, 1, Depth::Indexed, vec![1, 2, 0]).unwrap();
    indexed.set_cel(0, layer, Cel::image(cel)).unwrap();
    let rgba = sprite(&[image(&[&[RED, BLUE, CLEAR]])]);
    assert_eq!(diff_sprites(&indexed, &rgba, 0).unwrap().counts.changed, 0);
    assert_eq!(diff_sprites(&rgba, &indexed, 0).unwrap().counts.changed, 0);
    let other = sprite(&[image(&[&[RED, RED, OLIVE]])]);
    let result = diff_sprites(&indexed, &other, 0).unwrap();
    assert_eq!(result.counts, counts(2, 1, 0, 1, 3));
    assert_eq!(pixel(&result.version, 1, 0), BLUE);

    // The transparent index hides its entry even when that entry is opaque, and another
    // transparent index hides another entry.
    let entry = |color| PaletteEntry { color, name: None };
    let mut opaque = indexed.clone();
    opaque.set_palette(0, vec![entry(OLIVE), entry(RED), entry(BLUE)]);
    assert_eq!(diff_sprites(&opaque, &rgba, 0).unwrap().counts.changed, 0);
    opaque.transparent = 2;
    let shown = sprite(&[image(&[&[RED, CLEAR, OLIVE]])]);
    assert_eq!(diff_sprites(&opaque, &shown, 0).unwrap().counts.changed, 0);
    // Each frame uses its own palette: frame 1 shows index 1 in blue.
    let mut animated = indexed.clone();
    animated.append_frame(100).unwrap();
    let cel = Image::from_bytes(3, 1, Depth::Indexed, vec![1, 1, 0]).unwrap();
    animated.set_cel(1, layer, Cel::image(cel)).unwrap();
    animated
        .palettes
        .insert(1, vec![entry(CLEAR), entry(BLUE), entry(RED)]);
    let blue = sprite(&[image(&[&[BLUE, BLUE, CLEAR]])]);
    let result = diff_sprites(&animated, &blue, 1).unwrap();
    assert_eq!(result.version_frame, 1);
    assert_eq!(result.counts.changed, 0);

    // A grayscale sprite compares by its gray: value 200 is (200, 200, 200).
    let mut gray = Sprite::blank(2, 1, Depth::Grayscale).unwrap();
    let layer = gray.layers()[0].id();
    let cel = Image::from_bytes(2, 1, Depth::Grayscale, vec![200, 255, 0, 0]).unwrap();
    gray.set_cel(0, layer, Cel::image(cel)).unwrap();
    let same = sprite(&[image(&[&[[200, 200, 200, 255], CLEAR]])]);
    assert_eq!(diff_sprites(&gray, &same, 0).unwrap().counts.changed, 0);
    let darker = sprite(&[image(&[&[[199, 199, 199, 255], CLEAR]])]);
    assert_eq!(diff_sprites(&gray, &darker, 0).unwrap().counts.modified, 1);
}
