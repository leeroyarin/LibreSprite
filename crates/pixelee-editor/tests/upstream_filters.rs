// SPDX-License-Identifier: GPL-2.0-only

//! Clean-room tests for the Outline, Hue/Saturation and Brightness/Contrast
//! filters. Expected values follow Aseprite's public scripting reference
//! and the formulas in `docs/migration/coverage/upstream-filters.md`; the
//! color values were worked with Python's `colorsys` module.

use pixelee_codecs::Project;
use pixelee_core::{
    Depth, Image, LayerFlag, LayerId, Mask, PaletteEntry, Rect, Rgba, Selection, Sprite, TiledMode,
};
use pixelee_editor::filters::{
    BrightnessContrast, CelTarget, Channels, ColorModel, Filter, FilterSource, FilterTarget,
    HueSaturation, Outline, OutlineMatrix, OutlinePlace,
};
use pixelee_editor::{Region, Session};

const RGB: Channels = Channels::RED
    .union(Channels::GREEN)
    .union(Channels::BLUE)
    .union(Channels::GRAY);
const RGBA: Channels = RGB.union(Channels::ALPHA);

/// Clear, black, white, red and cyan, so index 0 is transparent.
const PALETTE: [Rgba; 5] = [
    [0, 0, 0, 0],
    [0, 0, 0, 255],
    [255, 255, 255, 255],
    [255, 0, 0, 255],
    [0, 255, 255, 255],
];

const CLEAR: Rgba = [0, 0, 0, 0];
const SHAPE: Rgba = [10, 20, 30, 255];
const RED: Rgba = [255, 0, 0, 255];

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn palette() -> Vec<PaletteEntry> {
    PALETTE
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
        .collect()
}

fn pixels(image: &Image) -> Vec<Vec<u8>> {
    (0..image.height())
        .flat_map(|y| (0..image.width()).map(move |x| (x, y)))
        .map(|(x, y)| image.pixel(x, y).unwrap().to_vec())
        .collect()
}

/// Filters a whole image and returns its pixels.
fn run(filter: &Filter, image: &Image, channels: Channels) -> Vec<Vec<u8>> {
    let palette = palette();
    let mut source = FilterSource::new(image, &palette);
    if image.depth() == Depth::Indexed {
        source.mask_index = Some(0);
    }
    let area = rect(0, 0, image.width(), image.height());
    let mut result = image.clone();
    let count = image.depth().channels();
    for ((x, y), pixel) in filter.apply(&source, channels, area, None) {
        result.set_pixel(x, y, &pixel[..count]);
    }
    pixels(&result)
}

/// A `width` x `height` RGBA image with `color` at `points` and
/// `background` elsewhere.
fn shape(width: u16, height: u16, background: Rgba, color: Rgba, points: &[(u16, u16)]) -> Image {
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    for y in 0..height {
        for x in 0..width {
            let value = if points.contains(&(x, y)) {
                color
            } else {
                background
            };
            image.set_pixel(x, y, &value);
        }
    }
    image
}

/// The points of `pixels` (from [`run`]) equal to `color`.
fn painted(pixels: &[Vec<u8>], width: u16, color: &[u8]) -> Vec<(u16, u16)> {
    pixels
        .iter()
        .enumerate()
        .filter(|(_, pixel)| pixel.as_slice() == color)
        .map(|(index, _)| (index as u16 % width, index as u16 / width))
        .collect()
}

fn outline(place: OutlinePlace, matrix: OutlineMatrix) -> Outline {
    Outline {
        color: RED,
        background: CLEAR,
        place,
        matrix,
        tiled: TiledMode::default(),
    }
}

fn target(channels: Channels, cels: CelTarget) -> FilterTarget {
    FilterTarget { channels, cels }
}

#[test]
fn outline_filter_options() {
    use OutlinePlace::{Inside, Outside};
    let dot = shape(5, 5, CLEAR, SHAPE, &[(2, 2)]);
    let cases = [
        (OutlineMatrix::CIRCLE, vec![(2, 1), (1, 2), (3, 2), (2, 3)]),
        (
            OutlineMatrix::SQUARE,
            vec![
                (1, 1),
                (2, 1),
                (3, 1),
                (1, 2),
                (3, 2),
                (1, 3),
                (2, 3),
                (3, 3),
            ],
        ),
        (OutlineMatrix::HORIZONTAL, vec![(1, 2), (3, 2)]),
        (OutlineMatrix::VERTICAL, vec![(2, 1), (2, 3)]),
        (OutlineMatrix::NONE, vec![]),
        // A pixel is outlined when its bottom-right neighbor is the shape.
        (OutlineMatrix::NONE.with(1, 1, true), vec![(1, 1)]),
    ];
    for (matrix, expected) in cases {
        let result = run(&Filter::Outline(outline(Outside, matrix)), &dot, RGBA);
        assert_eq!(painted(&result, 5, &RED), expected, "{matrix:?}");
        assert_eq!(result[12], SHAPE, "{matrix:?}");
    }

    // A 3x3 block missing its bottom-right corner: the center touches the
    // background only diagonally.
    let block: Vec<_> = (1..4)
        .flat_map(|y| (1..4).map(move |x| (x, y)))
        .filter(|&point| point != (3, 3))
        .collect();
    let image = shape(5, 5, CLEAR, SHAPE, &block);
    let ring: Vec<_> = block.iter().copied().filter(|&p| p != (2, 2)).collect();
    let mut with_center = block.clone();
    with_center.sort_by_key(|&(x, y)| (y, x));
    for (matrix, expected) in [
        (OutlineMatrix::CIRCLE, ring.clone()),
        (OutlineMatrix::SQUARE, with_center),
    ] {
        let result = run(&Filter::Outline(outline(Inside, matrix)), &image, RGBA);
        assert_eq!(painted(&result, 5, &RED), expected, "{matrix:?}");
        assert_eq!(painted(&result, 5, &CLEAR).len(), 25 - block.len());
    }

    // An opaque background color matches exactly; a clear one matches any
    // pixel with zero alpha.
    let white = [255, 255, 255, 255];
    let image = shape(3, 1, white, SHAPE, &[(1, 0)]);
    let mut filter = outline(Outside, OutlineMatrix::CIRCLE);
    filter.background = white;
    assert_eq!(
        run(&Filter::Outline(filter), &image, RGBA),
        [RED.to_vec(), SHAPE.to_vec(), RED.to_vec()]
    );
    let image = shape(3, 1, [5, 5, 5, 0], SHAPE, &[(1, 0)]);
    let result = run(
        &Filter::Outline(outline(Outside, OutlineMatrix::CIRCLE)),
        &image,
        RGBA,
    );
    assert_eq!(result, [RED.to_vec(), SHAPE.to_vec(), RED.to_vec()]);
    // When the background is the shape's color the roles swap.
    filter.background = SHAPE;
    let image = shape(3, 1, white, SHAPE, &[(1, 0)]);
    assert_eq!(
        run(&Filter::Outline(filter), &image, RGBA),
        [white.to_vec(), RED.to_vec(), white.to_vec()]
    );
}

#[test]
fn outline_edges_repeat_or_wrap() {
    // The shape sits on the left edge. Without tiling the edge repeats, so
    // the right edge is not outlined and the inside outline skips the
    // canvas edge.
    let image = shape(4, 1, CLEAR, SHAPE, &[(0, 0), (1, 0)]);
    let mut filter = outline(OutlinePlace::Outside, OutlineMatrix::HORIZONTAL);
    assert_eq!(
        painted(&run(&Filter::Outline(filter), &image, RGBA), 4, &RED),
        [(2, 0)]
    );
    filter.tiled = TiledMode { x: true, y: false };
    assert_eq!(
        painted(&run(&Filter::Outline(filter), &image, RGBA), 4, &RED),
        [(2, 0), (3, 0)]
    );
    filter.place = OutlinePlace::Inside;
    filter.tiled = TiledMode::default();
    assert_eq!(
        painted(&run(&Filter::Outline(filter), &image, RGBA), 4, &RED),
        [(1, 0)]
    );
    filter.tiled = TiledMode { x: true, y: false };
    assert_eq!(
        painted(&run(&Filter::Outline(filter), &image, RGBA), 4, &RED),
        [(0, 0), (1, 0)]
    );

    // Tiled Y wraps the vertical neighbors.
    let column = {
        let mut image = Image::blank(1, 3, Depth::Rgba, 0).unwrap();
        image.set_pixel(0, 0, &SHAPE);
        image
    };
    let mut filter = outline(OutlinePlace::Outside, OutlineMatrix::VERTICAL);
    assert_eq!(
        painted(&run(&Filter::Outline(filter), &column, RGBA), 1, &RED),
        [(0, 1)]
    );
    filter.tiled = TiledMode { x: false, y: true };
    assert_eq!(
        painted(&run(&Filter::Outline(filter), &column, RGBA), 1, &RED),
        [(0, 1), (0, 2)]
    );
}

#[test]
fn outline_matrix_toggles_and_codes() {
    let matrix = OutlineMatrix::NONE
        .with(0, -1, true)
        .with(-1, 1, true)
        .with(0, 1, true);
    assert_eq!(matrix, OutlineMatrix::from_code(128 | 4 | 2));
    assert_eq!(matrix.code(), 134);
    assert!(matrix.contains(-1, 1) && !matrix.contains(1, 1));
    assert_eq!(matrix.with(-1, 1, false).code(), 130);
    // The center and cells outside the grid are ignored.
    assert_eq!(OutlineMatrix::from_code(16), OutlineMatrix::NONE);
    assert_eq!(OutlineMatrix::NONE.with(0, 0, true), OutlineMatrix::NONE);
    assert_eq!(OutlineMatrix::NONE.with(2, 0, true), OutlineMatrix::NONE);
    assert!(!OutlineMatrix::SQUARE.contains(0, 0));
    assert_eq!(OutlineMatrix::CIRCLE.code(), 128 | 32 | 8 | 2);
    assert_eq!(OutlineMatrix::SQUARE.code(), 511 - 16);
    assert_eq!(OutlineMatrix::HORIZONTAL.code(), 32 | 8);
    assert_eq!(OutlineMatrix::VERTICAL.code(), 128 | 2);
    assert_eq!(OutlineMatrix::default(), OutlineMatrix::CIRCLE);
    for code in 0..512 {
        assert_eq!(OutlineMatrix::from_code(code).code(), code & !16);
    }
}

#[test]
fn outline_channels_and_color_modes() {
    // Untargeted channels keep their source value.
    let image = shape(2, 1, [1, 2, 3, 0], SHAPE, &[(0, 0)]);
    let filter = Filter::Outline(outline(OutlinePlace::Outside, OutlineMatrix::CIRCLE));
    assert_eq!(run(&filter, &image, Channels::RED)[1], [255, 2, 3, 0]);
    assert_eq!(
        run(&filter, &image, Channels::RED | Channels::ALPHA)[1],
        [255, 2, 3, 255]
    );

    // Grayscale: gray and alpha.
    let gray = Image::from_bytes(2, 1, Depth::Grayscale, vec![90, 255, 0, 0]).unwrap();
    let mut white = outline(OutlinePlace::Outside, OutlineMatrix::CIRCLE);
    white.color = [200, 255, 0, 0];
    let filter = Filter::Outline(white);
    assert_eq!(run(&filter, &gray, RGBA)[1], [200, 255]);
    assert_eq!(run(&filter, &gray, Channels::GRAY)[1], [200, 0]);

    // Indexed: the index channel writes the outline index; otherwise the
    // palette color goes through the RgbMap, which never picks index 0.
    let indexed = Image::from_bytes(3, 1, Depth::Indexed, vec![2, 0, 0]).unwrap();
    let mut red = outline(OutlinePlace::Outside, OutlineMatrix::CIRCLE);
    red.color = [3, 0, 0, 0];
    let filter = Filter::Outline(red);
    assert_eq!(
        run(&filter, &indexed, Channels::INDEX),
        [vec![2], vec![3], vec![0]]
    );
    assert_eq!(run(&filter, &indexed, RGBA), [vec![2], vec![3], vec![0]]);
    // Only red and alpha from red over clear black: red.
    assert_eq!(
        run(&filter, &indexed, Channels::RED | Channels::ALPHA)[1],
        [3]
    );
    // Only green from red over clear black stays clear, and clear colors
    // map to the mask index.
    assert_eq!(run(&filter, &indexed, Channels::GREEN)[1], [0]);
    // Inside on indexed, with the index background.
    red.place = OutlinePlace::Inside;
    assert_eq!(
        run(&Filter::Outline(red), &indexed, Channels::INDEX),
        [vec![3], vec![0], vec![0]]
    );
}

/// A sprite of `layers` layers and `frames` frames, each cel `width` x 1
/// clear pixels with `SHAPE` at x = 1.
fn layered(width: u16, frames: u16, layers: usize) -> (Sprite, Vec<LayerId>) {
    let mut sprite = Sprite::empty(width, 1, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    let ids = (0..layers)
        .map(|_| {
            let id = sprite.add_image_layer().unwrap();
            for frame in 0..frames {
                sprite.paint_native(frame, id, &[((1, 0), SHAPE)]).unwrap();
            }
            id
        })
        .collect();
    (sprite, ids)
}

fn value(sprite: &Sprite, frame: u16, layer: LayerId, x: u16) -> Vec<u8> {
    let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer)) else {
        return vec![0; 4];
    };
    u16::try_from(i32::from(x) - i32::from(cel.x))
        .ok()
        .and_then(|u| image.pixel(u, 0))
        .map_or(vec![0; 4], <[u8]>::to_vec)
}

#[test]
fn outline_on_several_cels_in_one_step() {
    let filter = Filter::Outline(outline(OutlinePlace::Outside, OutlineMatrix::HORIZONTAL));
    assert_eq!(filter.name(), "Outline");
    assert_eq!(filter.default_channels(), Channels::ALL | Channels::INDEX);
    let (sprite, ids) = layered(3, 2, 2);
    let mut session = Session::new(Project::new(sprite));
    let edit = session
        .apply_filter(
            0,
            ids[0],
            &filter,
            target(RGBA, CelTarget::AllFramesAllLayers),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        edit.region,
        Region::AllFrames {
            area: rect(0, 0, 3, 1)
        }
    );
    for frame in 0..2 {
        for &id in &ids {
            let row: Vec<_> = (0..3)
                .map(|x| value(session.sprite(), frame, id, x))
                .collect();
            assert_eq!(row, [RED.to_vec(), SHAPE.to_vec(), RED.to_vec()]);
        }
    }
    session.undo().unwrap();
    assert!(session.undo().is_none());
    assert_eq!(value(session.sprite(), 1, ids[1], 0), CLEAR);

    // The selection limits the outlined pixels; neighbors outside it still
    // count.
    let (mut sprite, ids) = layered(3, 1, 1);
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect(2, 0, 1, 1)),
        visible: true,
    });
    let mut session = Session::new(Project::new(sprite));
    session
        .apply_filter(0, ids[0], &filter, target(RGBA, CelTarget::Current))
        .unwrap()
        .unwrap();
    let row: Vec<_> = (0..3)
        .map(|x| value(session.sprite(), 0, ids[0], x))
        .collect();
    assert_eq!(row, [CLEAR.to_vec(), SHAPE.to_vec(), RED.to_vec()]);
}

#[test]
fn outline_default_background() {
    let (mut sprite, ids) = layered(3, 1, 2);
    assert_eq!(Outline::default_background(&sprite, 0, ids[1]), CLEAR);
    sprite
        .edit_layer(ids[0], |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    sprite.paint_native(0, ids[0], &[((0, 0), RED)]).unwrap();
    assert_eq!(Outline::default_background(&sprite, 0, ids[0]), RED);
    // A missing cel or frame gives the clear color.
    assert_eq!(Outline::default_background(&sprite, 9, ids[0]), CLEAR);

    let mut indexed = Sprite::blank(2, 1, Depth::Indexed).unwrap();
    indexed.transparent = 4;
    let id = indexed.layer_id_at(0).unwrap();
    assert_eq!(Outline::default_background(&indexed, 0, id), [4, 0, 0, 0]);
}

fn adjust(model: ColorModel, hue: i32, saturation: i32, lightness: i32) -> HueSaturation {
    HueSaturation::new(model, hue, saturation, lightness, 0)
}

/// One RGBA pixel through Hue/Saturation.
fn hue_saturation(settings: HueSaturation, color: Rgba, channels: Channels) -> Vec<u8> {
    let image = shape(1, 1, color, color, &[]);
    run(&Filter::HueSaturation(settings), &image, channels).remove(0)
}

#[test]
fn hue_saturation_filter_options() {
    use ColorModel::{Hsl, Hsv};
    const ROSE: Rgba = [191, 64, 64, 255];
    const DARK_RED: Rgba = [128, 0, 0, 255];
    let cases: [(HueSaturation, Rgba, [u8; 3]); 20] = [
        // Hue turns in both models.
        (adjust(Hsl, 120, 0, 0), RED, [0, 255, 0]),
        (adjust(Hsv, -120, 0, 0), RED, [0, 0, 255]),
        (adjust(Hsl, 180, 0, 0), RED, [0, 255, 255]),
        (adjust(Hsl, 60, 0, 0), ROSE, [191, 191, 64]),
        // Saturation, relative and added.
        (adjust(Hsl, 0, 50, 0), ROSE, [223, 32, 32]),
        (adjust(Hsl, 0, 50, 0).with_addition(true), ROSE, [255, 0, 0]),
        (adjust(Hsl, 0, -50, 0), ROSE, [159, 96, 96]),
        (
            adjust(Hsl, 0, -50, 0).with_addition(true),
            ROSE,
            [128, 128, 128],
        ),
        (adjust(Hsv, 0, 50, 0), ROSE, [191, 32, 32]),
        (adjust(Hsv, 0, 50, 0).with_addition(true), ROSE, [191, 0, 0]),
        (adjust(Hsv, 0, -25, 0), ROSE, [191, 96, 96]),
        (adjust(Hsl, 0, -100, 0), RED, [128, 128, 128]),
        (adjust(Hsv, 0, -100, 0), RED, [255, 255, 255]),
        // Lightness in HSL, value in HSV.
        (adjust(Hsl, 0, 0, 100), DARK_RED, [255, 255, 255]),
        (adjust(Hsv, 0, 0, 100), DARK_RED, [255, 0, 0]),
        (adjust(Hsl, 0, 0, -100), DARK_RED, [0, 0, 0]),
        (adjust(Hsl, 0, 0, 50), ROSE, [223, 160, 160]),
        (adjust(Hsv, 0, 0, 50), ROSE, [223, 75, 75]),
        (
            adjust(Hsl, 0, 0, 50).with_addition(true),
            ROSE,
            [255, 255, 255],
        ),
        (
            adjust(Hsv, 0, 0, -50).with_addition(true),
            ROSE,
            [64, 21, 21],
        ),
    ];
    for (settings, color, [r, g, b]) in cases {
        assert_eq!(
            hue_saturation(settings, color, RGBA),
            [r, g, b, 255],
            "{settings:?} on {color:?}"
        );
    }

    // Zero adjustment changes nothing in either model or mode.
    let colors: Vec<Rgba> = (0..=255u8)
        .step_by(17)
        .flat_map(|r| [[r, 0, 255 - r, 255], [r, r / 2, 200, 128], [r, r, r, 255]])
        .collect();
    let image = {
        let mut image = Image::blank(colors.len() as u16, 1, Depth::Rgba, 0).unwrap();
        for (x, color) in colors.iter().enumerate() {
            image.set_pixel(x as u16, 0, color);
        }
        image
    };
    let palette = palette();
    let source = FilterSource::new(&image, &palette);
    for model in [Hsl, Hsv] {
        for addition in [false, true] {
            let filter = Filter::HueSaturation(
                HueSaturation::new(model, 0, 0, 0, 0).with_addition(addition),
            );
            let area = rect(0, 0, image.width(), 1);
            assert_eq!(filter.apply(&source, RGBA, area, None), []);
        }
    }

    // Alpha moves only when the alpha channel is targeted.
    let alpha = |amount: i32, addition: bool, channels: Channels| {
        let settings = HueSaturation::new(Hsl, 0, 0, 0, amount).with_addition(addition);
        hue_saturation(settings, [10, 20, 30, 200], channels)[3]
    };
    assert_eq!(alpha(-50, false, RGBA), 100);
    assert_eq!(alpha(50, false, RGBA), 227);
    assert_eq!(alpha(50, true, RGBA), 255);
    assert_eq!(alpha(-50, true, RGBA), 73);
    assert_eq!(alpha(100, false, RGBA), 255);
    assert_eq!(alpha(-100, false, RGBA), 0);
    assert_eq!(alpha(-100, false, RGB), 200);

    // Each color channel target.
    let green = adjust(Hsl, 120, 0, 0);
    assert_eq!(hue_saturation(green, RED, Channels::RED), [0, 0, 0, 255]);
    assert_eq!(
        hue_saturation(green, RED, Channels::GREEN),
        [255, 255, 0, 255]
    );
    assert_eq!(hue_saturation(green, RED, Channels::BLUE), RED);
    assert_eq!(hue_saturation(green, RED, Channels::NONE), RED);

    // Clear pixels stay as they are.
    let lighter = HueSaturation::new(Hsl, 90, 50, 50, 100);
    assert_eq!(hue_saturation(lighter, [9, 9, 9, 0], RGBA), [9, 9, 9, 0]);

    // Amounts clamp to their ranges.
    let clamped = HueSaturation::new(Hsv, 500, -500, 101, -101);
    assert_eq!(
        (
            clamped.model(),
            clamped.hue(),
            clamped.saturation(),
            clamped.lightness(),
            clamped.alpha(),
            clamped.addition(),
        ),
        (Hsv, 180, -100, 100, -100, false)
    );
    let filter = Filter::HueSaturation(clamped);
    assert_eq!(filter.name(), "Hue/Saturation");
    assert_eq!(filter.default_channels(), RGB);
}

#[test]
fn hue_saturation_on_grayscale_and_indexed() {
    // Gray values have no hue or saturation; only lightness and alpha move.
    let gray = Image::from_bytes(2, 1, Depth::Grayscale, vec![100, 200, 7, 0]).unwrap();
    let run_gray =
        |settings: HueSaturation, channels| run(&Filter::HueSaturation(settings), &gray, channels);
    let shift = adjust(ColorModel::Hsl, 90, 100, 0);
    assert_eq!(run_gray(shift, RGBA), [vec![100, 200], vec![7, 0]]);
    assert_eq!(
        run_gray(adjust(ColorModel::Hsl, 0, 0, 50), RGBA),
        [vec![178, 200], vec![7, 0]]
    );
    assert_eq!(
        run_gray(adjust(ColorModel::Hsv, 0, 0, -50), RGBA),
        [vec![50, 200], vec![7, 0]]
    );
    assert_eq!(
        run_gray(adjust(ColorModel::Hsl, 0, 0, 50).with_addition(true), RGBA),
        [vec![227, 200], vec![7, 0]]
    );
    let fade = HueSaturation::new(ColorModel::Hsl, 0, 0, 0, -50);
    assert_eq!(run_gray(fade, RGBA), [vec![100, 100], vec![7, 0]]);
    assert_eq!(run_gray(fade, Channels::GRAY), [vec![100, 200], vec![7, 0]]);

    // Indexed pixels change through their palette color and the RgbMap;
    // the index channel has no hue, and clear entries stay.
    let indexed = Image::from_bytes(4, 1, Depth::Indexed, vec![3, 2, 0, 1]).unwrap();
    let cyan = Filter::HueSaturation(adjust(ColorModel::Hsl, 180, 0, 0));
    assert_eq!(
        run(&cyan, &indexed, RGB),
        [vec![4], vec![2], vec![0], vec![1]]
    );
    assert_eq!(
        run(&cyan, &indexed, RGB | Channels::INDEX),
        [vec![4], vec![2], vec![0], vec![1]]
    );
    let white = Filter::HueSaturation(adjust(ColorModel::Hsl, 0, 0, 100));
    assert_eq!(
        run(&white, &indexed, RGB),
        [vec![2], vec![2], vec![0], vec![2]]
    );
}

fn brightness_contrast(brightness: i32, contrast: i32) -> Filter {
    Filter::BrightnessContrast(BrightnessContrast::new(brightness, contrast))
}

#[test]
fn brightness_contrast_filter_options() {
    let probes = [0, 10, 20, 30, 64, 100, 127, 128, 200, 255];
    let cases: [((i32, i32), [u8; 10]); 11] = [
        ((0, 0), probes),
        ((100, 0), [255; 10]),
        ((-100, 0), [0; 10]),
        ((50, 0), [128, 133, 138, 143, 160, 178, 191, 192, 227, 255]),
        ((-50, 0), [0, 5, 10, 15, 32, 50, 64, 64, 100, 128]),
        ((0, 100), [0, 0, 0, 0, 0, 0, 0, 255, 255, 255]),
        ((0, -100), [128; 10]),
        ((0, 50), [0, 0, 0, 0, 0, 61, 126, 129, 255, 255]),
        ((0, -50), [75, 79, 83, 87, 101, 116, 127, 128, 158, 180]),
        ((50, 50), [128, 140, 152, 164, 205, 248, 255, 255, 255, 255]),
        ((-100, 100), [0; 10]),
    ];
    for ((brightness, contrast), expected) in cases {
        let settings = BrightnessContrast::new(brightness, contrast);
        let map = settings.map();
        assert_eq!(
            probes.map(|value| map[usize::from(value)]),
            expected,
            "{settings:?}"
        );
        // The same values through the filter, on each color channel.
        let mut image = Image::blank(probes.len() as u16, 1, Depth::Rgba, 0).unwrap();
        for (x, value) in probes.iter().enumerate() {
            image.set_pixel(x as u16, 0, &[*value, *value, *value, 255]);
        }
        let result = run(&brightness_contrast(brightness, contrast), &image, RGB);
        let expected: Vec<_> = expected.iter().map(|&v| vec![v, v, v, 255]).collect();
        assert_eq!(result, expected, "{settings:?}");
    }

    // Zero changes nothing at all.
    let image = shape(2, 1, [1, 2, 3, 4], SHAPE, &[(1, 0)]);
    let palette = palette();
    let source = FilterSource::new(&image, &palette);
    assert_eq!(
        brightness_contrast(0, 0).apply(&source, RGBA, rect(0, 0, 2, 1), None),
        []
    );

    // Amounts clamp to their ranges.
    let clamped = BrightnessContrast::new(1000, -1000);
    assert_eq!((clamped.brightness(), clamped.contrast()), (100, -100));
    assert_eq!(BrightnessContrast::new(-101, 101).map(), [0; 256]);
    let filter = Filter::BrightnessContrast(clamped);
    assert_eq!(filter.name(), "Brightness/Contrast");
    assert_eq!(filter.default_channels(), RGB);
}

#[test]
fn brightness_contrast_channels_and_color_modes() {
    let image = shape(2, 1, [100, 100, 100, 0], [100, 100, 100, 100], &[(1, 0)]);
    let brighter = brightness_contrast(50, 0);
    // Clear pixels stay; alpha moves only when targeted.
    assert_eq!(
        run(&brighter, &image, Channels::RED),
        [vec![100, 100, 100, 0], vec![178, 100, 100, 100]]
    );
    assert_eq!(run(&brighter, &image, RGBA)[1], [178, 178, 178, 178]);

    let gray = Image::from_bytes(2, 1, Depth::Grayscale, vec![100, 255, 100, 0]).unwrap();
    assert_eq!(run(&brighter, &gray, RGBA), [vec![178, 255], vec![100, 0]]);
    assert_eq!(
        run(&brighter, &gray, Channels::ALPHA),
        [vec![100, 255], vec![100, 0]]
    );

    // Indexed: palette colors through the RgbMap, or index values with the
    // index channel, clamped to the palette.
    let indexed = Image::from_bytes(4, 1, Depth::Indexed, vec![1, 3, 0, 2]).unwrap();
    let white = brightness_contrast(100, 0);
    assert_eq!(
        run(&white, &indexed, RGB),
        [vec![2], vec![2], vec![0], vec![2]]
    );
    assert_eq!(
        run(&white, &indexed, Channels::INDEX),
        [vec![4], vec![4], vec![0], vec![4]]
    );
    assert_eq!(
        run(&brightness_contrast(-100, 0), &indexed, RGB),
        [vec![1], vec![1], vec![0], vec![1]]
    );
}

#[test]
fn color_adjustments_apply_to_cels_in_one_step() {
    for filter in [
        brightness_contrast(-100, 0),
        Filter::HueSaturation(adjust(ColorModel::Hsv, 0, 0, -100)),
    ] {
        let (sprite, ids) = layered(3, 2, 1);
        let mut session = Session::new(Project::new(sprite));
        let edit = session
            .apply_filter(0, ids[0], &filter, target(RGB, CelTarget::AllFrames))
            .unwrap()
            .unwrap();
        // Only the visible pixel changes, so the cel does not grow.
        assert_eq!(
            edit.region,
            Region::AllFrames {
                area: rect(1, 0, 1, 1)
            }
        );
        for frame in 0..2 {
            assert_eq!(value(session.sprite(), frame, ids[0], 1), [0, 0, 0, 255]);
        }
        session.undo().unwrap();
        assert!(session.undo().is_none());
        assert_eq!(value(session.sprite(), 1, ids[0], 1), SHAPE);
    }

    // Background layers keep their alpha.
    let (mut sprite, ids) = layered(3, 1, 1);
    sprite
        .edit_layer(ids[0], |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    let mut session = Session::new(Project::new(sprite));
    let fade = Filter::HueSaturation(HueSaturation::new(ColorModel::Hsl, 0, 0, 0, -100));
    assert_eq!(
        session
            .apply_filter(0, ids[0], &fade, target(RGBA, CelTarget::Current))
            .unwrap(),
        None
    );
}
