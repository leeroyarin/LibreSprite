// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's `src/filters/`
//! (`invert_color_filter.cpp`, `replace_color_filter.cpp`,
//! `convolution_matrix_filter.cpp`, `color_curve.cpp`,
//! `color_curve_filter.cpp`, `median_filter.cpp`, `neighboring_pixels.h`),
//! `FilterManagerImpl` in `src/app/commands/filters/filter_manager_impl.cpp`,
//! `ConvolutionMatrixStock::reloadStock` and `data/convmatr.def`.

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, Depth, Image, LayerFlag, LayerId, Mask, PaletteEntry, Rect, Rgba, Selection,
    Sprite, TiledMode,
};
use pixelee_editor::filters::{
    CelTarget, Channels, ColorCurve, ConvolutionMatrix, Despeckle, Filter, FilterSource,
    FilterTarget, ReplaceColor, filter_preview,
};
use pixelee_editor::{Document, Region, Session};

const RGB: Channels = Channels::RED
    .union(Channels::GREEN)
    .union(Channels::BLUE)
    .union(Channels::GRAY);

/// Clear, black, white, red and cyan, so index 0 is transparent.
const PALETTE: [Rgba; 5] = [
    [0, 0, 0, 0],
    [0, 0, 0, 255],
    [255, 255, 255, 255],
    [255, 0, 0, 255],
    [0, 255, 255, 255],
];

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn image(width: u16, height: u16, depth: Depth, pixels: &[&[u8]]) -> Image {
    let bytes = pixels.concat();
    Image::from_bytes(width, height, depth, bytes).unwrap()
}

fn palette() -> Vec<PaletteEntry> {
    PALETTE
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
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

fn pixels(image: &Image) -> Vec<Vec<u8>> {
    (0..image.height())
        .flat_map(|y| (0..image.width()).map(move |x| (x, y)))
        .map(|(x, y)| image.pixel(x, y).unwrap().to_vec())
        .collect()
}

fn matrix(name: &str) -> ConvolutionMatrix {
    ConvolutionMatrix::stock()
        .into_iter()
        .find(|matrix| matrix.name() == name)
        .unwrap()
}

fn convolution(name: &str, tiled: TiledMode) -> Filter {
    Filter::ConvolutionMatrix {
        matrix: matrix(name),
        tiled,
    }
}

fn curve(points: &[(i32, i32)]) -> ColorCurve {
    let mut curve = ColorCurve::new();
    for &(x, y) in points {
        curve.add_point(x, y);
    }
    curve
}

// Stock matrices

#[test]
fn stock_matrices_follow_convmatr_def() {
    let stock = ConvolutionMatrix::stock();
    assert_eq!(stock.len(), 39);
    assert_eq!(stock[0].name(), "brightness");
    assert_eq!(stock[38].name(), "outline-transparent-layer-(square)");

    let brightness = matrix("brightness");
    assert_eq!((brightness.width(), brightness.height()), (1, 1));
    assert_eq!(brightness.values(), &[256]);
    assert_eq!((brightness.div(), brightness.bias()), (256, 8));
    assert_eq!(brightness.default_channels(), RGB);

    // A negative sum makes the divisor positive with a bias of 255.
    let negative = matrix("negative");
    assert_eq!(negative.values(), &[-256]);
    assert_eq!((negative.div(), negative.bias()), (256, 255));

    let blur = matrix("blur-3x3");
    assert_eq!(
        blur.values(),
        &[256, 512, 256, 512, 1024, 512, 256, 512, 256]
    );
    assert_eq!((blur.div(), blur.bias()), (4096, 0));
    assert_eq!(blur.center(), (1, 1));
    assert_eq!(blur.default_channels(), RGB | Channels::ALPHA);

    // A zero sum divides by the precision with a bias of 128.
    let rock = matrix("misc-rock");
    assert_eq!((rock.div(), rock.bias()), (256, 128));
    let marmolize = matrix("misc-marmolize");
    assert_eq!((marmolize.div(), marmolize.bias()), (512, 128));
    assert_eq!(matrix("sharpen-7x7").div(), 16 * 256);
    assert_eq!(matrix("blur-5x3-left").center(), (0, 1));

    // Alpha alone does not add the gray channel.
    let outline = matrix("outline-transparent-layer-(cross)");
    assert_eq!(outline.default_channels(), Channels::ALPHA);
    assert_eq!(outline.value(1, 0), Some(255 * 256));
    assert_eq!((outline.div(), outline.bias()), (256, 0));
}

#[test]
fn stock_reader_stops_at_the_first_malformed_matrix() {
    let text = "# comment\r\none 1 1 0 0 { 0.5 } auto +3 rg # tail\r\n\
                bad 0 1 0 0 { 1 } auto auto r\nlater 1 1 0 0 { 1 } auto auto r\n";
    let stock = ConvolutionMatrix::parse_stock(text);
    assert_eq!(stock.len(), 1);
    assert_eq!(stock[0].name(), "one");
    assert_eq!(stock[0].values(), &[128]);
    assert_eq!((stock[0].div(), stock[0].bias()), (128, 3));
    assert_eq!(
        stock[0].default_channels(),
        Channels::RED | Channels::GREEN | Channels::GRAY
    );
    assert!(ConvolutionMatrix::new("x", (2, 2), (2, 0), vec![0; 4], 1, 0, RGB).is_err());
    assert!(ConvolutionMatrix::new("x", (33, 1), (0, 0), vec![0; 33], 1, 0, RGB).is_err());
    assert!(ConvolutionMatrix::new("x", (2, 1), (0, 0), vec![0; 3], 1, 0, RGB).is_err());
}

// Invert color

#[test]
fn invert_flips_the_targeted_channels() {
    let rgba = image(1, 1, Depth::Rgba, &[&[10, 20, 30, 200]]);
    let filter = Filter::InvertColor;
    assert_eq!(filter.default_channels(), RGB);
    assert_eq!(run(&filter, &rgba, RGB), [vec![245, 235, 225, 200]]);
    assert_eq!(
        run(&filter, &rgba, RGB | Channels::ALPHA),
        [vec![245, 235, 225, 55]]
    );
    assert_eq!(run(&filter, &rgba, Channels::RED), [vec![245, 20, 30, 200]]);

    let gray = image(1, 1, Depth::Grayscale, &[&[100, 255]]);
    assert_eq!(run(&filter, &gray, RGB), [vec![155, 255]]);
    assert_eq!(
        run(&filter, &gray, Channels::GRAY | Channels::ALPHA),
        [vec![155, 0]]
    );
}

#[test]
fn invert_maps_indexed_colors_through_the_palette() {
    let indexed = image(3, 1, Depth::Indexed, &[&[3, 1, 0]]);
    // Red becomes cyan and black becomes white; the transparent entry has
    // no alpha, so it maps back to the mask index.
    assert_eq!(
        run(&Filter::InvertColor, &indexed, RGB),
        [vec![4], vec![2], vec![0]]
    );
    assert_eq!(
        run(&Filter::InvertColor, &indexed, Channels::INDEX),
        [vec![252], vec![254], vec![255]]
    );
}

// Replace color

#[test]
fn replace_color_matches_within_the_tolerance() {
    let rgba = image(
        3,
        1,
        Depth::Rgba,
        &[&[255, 0, 0, 255], &[250, 0, 0, 255], &[255, 77, 0, 255]],
    );
    let mut replace = ReplaceColor {
        from: [255, 0, 0, 255],
        to: [0, 0, 255, 255],
        tolerance: 0,
    };
    let all = RGB | Channels::ALPHA;
    assert_eq!(
        Filter::ReplaceColor(replace).default_channels(),
        all | Channels::INDEX
    );
    assert_eq!(
        run(&Filter::ReplaceColor(replace), &rgba, all),
        [
            vec![0, 0, 255, 255],
            vec![250, 0, 0, 255],
            vec![255, 77, 0, 255]
        ]
    );
    replace.tolerance = 5;
    assert_eq!(
        run(&Filter::ReplaceColor(replace), &rgba, all),
        [
            vec![0, 0, 255, 255],
            vec![0, 0, 255, 255],
            vec![255, 77, 0, 255]
        ]
    );
    // Untargeted channels always match and keep their value.
    assert_eq!(
        run(&Filter::ReplaceColor(replace), &rgba, Channels::RED),
        [vec![0, 0, 0, 255], vec![0, 0, 0, 255], vec![0, 77, 0, 255]]
    );

    let gray = image(2, 1, Depth::Grayscale, &[&[95, 255], &[80, 255]]);
    let replace = ReplaceColor {
        from: [100, 255, 0, 0],
        to: [200, 255, 0, 0],
        tolerance: 10,
    };
    assert_eq!(
        run(&Filter::ReplaceColor(replace), &gray, all),
        [vec![200, 255], vec![80, 255]]
    );
}

#[test]
fn replace_color_on_indexed_images() {
    let indexed = image(3, 1, Depth::Indexed, &[&[2, 1, 3]]);
    let replace = Filter::ReplaceColor(ReplaceColor {
        from: [3, 0, 0, 0],
        to: [4, 0, 0, 0],
        tolerance: 1,
    });
    // Index distance: |2 - 3| <= 1, |1 - 3| > 1.
    assert_eq!(
        run(&replace, &indexed, Channels::INDEX),
        [vec![4], vec![1], vec![4]]
    );
    // Palette colors: only red is within one of red.
    assert_eq!(run(&replace, &indexed, RGB), [vec![2], vec![1], vec![4]]);
}

// Convolution matrix

#[test]
fn convolution_brightness_and_negative() {
    let rgba = image(2, 1, Depth::Rgba, &[&[10, 20, 30, 200], &[250, 0, 0, 255]]);
    let brightness = convolution("brightness", TiledMode::default());
    assert_eq!(
        run(&brightness, &rgba, RGB),
        [vec![18, 28, 38, 200], vec![255, 8, 8, 255]]
    );
    let gray = image(1, 1, Depth::Grayscale, &[&[100, 255]]);
    let negative = convolution("negative", TiledMode::default());
    assert_eq!(run(&negative, &gray, RGB), [vec![155, 255]]);
}

#[test]
fn convolution_blur_repeats_or_wraps_the_edges() {
    let black = [0, 0, 0, 255];
    let white = [255, 255, 255, 255];
    let red = [255, 0, 0, 255];
    let row = image(3, 1, Depth::Rgba, &[&black, &white, &red]);
    let all = RGB | Channels::ALPHA;
    // Each column of blur-3x3 weighs 4, 8 and 4 of 16; the one row repeats.
    // Left: black, black, white. Middle: black, white, red. Right: white,
    // red, red.
    assert_eq!(
        run(&convolution("blur-3x3", TiledMode::default()), &row, all),
        [
            vec![63, 63, 63, 255],
            vec![191, 127, 127, 255],
            vec![255, 63, 63, 255],
        ]
    );
    // Tiled in X, the left pixel reads red, black, white.
    let tiled = TiledMode { x: true, y: false };
    assert_eq!(
        run(&convolution("blur-3x3", tiled), &row, all)[0],
        [127, 63, 63, 255]
    );
}

#[test]
fn convolution_drops_transparent_neighbors_from_the_divisor() {
    let row = image(2, 1, Depth::Rgba, &[&[0, 0, 0, 255], &[255, 255, 255, 0]]);
    let all = RGB | Channels::ALPHA;
    // Left: weights 12 of black and 4 of the transparent pixel, so the
    // divisor is 3072 and only black adds: alpha 255 * 3072 / 3072.
    assert_eq!(
        run(&convolution("blur-3x3", TiledMode::default()), &row, all)[0],
        [0, 0, 0, 255]
    );
}

#[test]
fn convolution_reads_neighbors_like_get_neighboring_pixels() {
    // A 7x1 window reading only its fifth pixel, on a 3-pixel row. Left of
    // the canvas the read column lags, so x = 1 reads x = 0 instead of x = 2.
    let mut values = vec![0; 7];
    values[4] = 256;
    let matrix =
        ConvolutionMatrix::new("probe", (7, 1), (3, 0), values, 256, 0, Channels::RED).unwrap();
    let filter = Filter::ConvolutionMatrix {
        matrix,
        tiled: TiledMode::default(),
    };
    let row = image(
        3,
        1,
        Depth::Rgba,
        &[&[0, 0, 0, 255], &[200, 0, 0, 255], &[100, 0, 0, 255]],
    );
    let red: Vec<u8> = run(&filter, &row, Channels::RED)
        .iter()
        .map(|pixel| pixel[0])
        .collect();
    assert_eq!(red, [0, 0, 200]);
}

#[test]
fn convolution_on_indexed_images() {
    let indexed = image(2, 1, Depth::Indexed, &[&[2, 0]]);
    let brightness = convolution("brightness", TiledMode::default());
    // Index 2 becomes 2 * 256 / 256 + 8. Index 0 is clear, so its factor
    // leaves the divisor at 0 and the pixel stays.
    assert_eq!(
        run(&brightness, &indexed, Channels::INDEX),
        [vec![10], vec![0]]
    );
    let red = image(1, 1, Depth::Indexed, &[&[3]]);
    let negative = convolution("negative", TiledMode::default());
    assert_eq!(run(&negative, &red, RGB), [vec![4]]);
}

// Color curve

#[test]
fn color_curve_values_interpolate_linearly() {
    assert_eq!(ColorCurve::new().values(0, 2), [0, 0, 0]);
    assert_eq!(curve(&[(7, 40)]).values(0, 1), [40, 40]);
    let two = curve(&[(20, 100), (10, 50)]);
    assert_eq!(two.points(), &[(10, 50), (20, 100)]);
    let values = two.values(0, 30);
    assert_eq!((values[5], values[15], values[25]), (50, 75, 100));
    let mut removed = two.clone();
    removed.remove_point(10, 50);
    assert_eq!(removed.points(), &[(20, 100)]);
    assert_eq!(
        ColorCurve::identity().values(0, 255),
        (0..=255).collect::<Vec<_>>()
    );
}

#[test]
fn color_curve_maps_the_targeted_channels() {
    // 64 * 100 / 128 = 50; 64 + 191 * 72 / 127 = 172.
    let filter = Filter::ColorCurve(curve(&[(0, 0), (128, 64), (255, 255)]));
    assert_eq!(filter.default_channels(), RGB | Channels::ALPHA);
    let rgba = image(1, 1, Depth::Rgba, &[&[100, 200, 128, 200]]);
    assert_eq!(run(&filter, &rgba, RGB), [vec![50, 172, 64, 200]]);
    assert_eq!(
        run(&filter, &rgba, RGB | Channels::ALPHA),
        [vec![50, 172, 64, 172]]
    );
    let gray = image(1, 1, Depth::Grayscale, &[&[100, 255]]);
    assert_eq!(run(&filter, &gray, RGB), [vec![50, 255]]);

    // Values outside 0..=255 are clamped.
    let steep = Filter::ColorCurve(curve(&[(0, -10), (255, 300)]));
    assert_eq!(
        run(&steep, &rgba, Channels::RED | Channels::GREEN),
        [vec![111, 233, 128, 200]]
    );
}

#[test]
fn color_curve_on_indexed_images_stays_in_the_palette() {
    let indexed = image(1, 1, Depth::Indexed, &[&[3]]);
    let half = Filter::ColorCurve(curve(&[(0, 0), (255, 127)]));
    assert_eq!(run(&half, &indexed, Channels::INDEX), [vec![1]]);
    let flat = Filter::ColorCurve(curve(&[(0, 200)]));
    assert_eq!(run(&flat, &indexed, Channels::INDEX), [vec![4]]);
    let inverse = Filter::ColorCurve(curve(&[(0, 255), (255, 0)]));
    assert_eq!(run(&inverse, &indexed, RGB), [vec![4]]);
}

// Despeckle

#[test]
fn despeckle_takes_the_median() {
    let black: &[u8] = &[0, 0, 0, 255];
    let white: &[u8] = &[255, 255, 255, 255];
    let mut cells = vec![black; 9];
    cells[4] = white;
    let rgba = image(3, 3, Depth::Rgba, &cells);
    let filter = Filter::Despeckle(Despeckle::default());
    assert_eq!(filter.default_channels(), RGB);
    assert_eq!(run(&filter, &rgba, RGB), vec![black.to_vec(); 9]);

    let gray = image(
        3,
        1,
        Depth::Grayscale,
        &[&[10, 255], &[90, 255], &[20, 255]],
    );
    let wide = Filter::Despeckle(Despeckle::new(3, 1, TiledMode::default()).unwrap());
    // Left: 10, 10, 90; middle: 10, 90, 20; right: 90, 20, 20.
    assert_eq!(
        run(&wide, &gray, RGB),
        [vec![10, 255], vec![20, 255], vec![20, 255]]
    );
    assert!(Despeckle::new(0, 3, TiledMode::default()).is_err());
    assert!(Despeckle::new(3, 10_000, TiledMode::default()).is_err());
}

#[test]
fn despeckle_wraps_tiled_edges() {
    let column = image(
        1,
        3,
        Depth::Rgba,
        &[&[255, 255, 255, 255], &[0, 0, 0, 255], &[0, 0, 0, 255]],
    );
    let size = |tiled| Filter::Despeckle(Despeckle::new(1, 3, tiled).unwrap());
    // The top repeats: white, white, black.
    assert_eq!(
        run(&size(TiledMode::default()), &column, RGB)[0],
        [255, 255, 255, 255]
    );
    // Tiled in Y it reads the bottom: black, white, black.
    let tiled = TiledMode { x: false, y: true };
    assert_eq!(run(&size(tiled), &column, RGB)[0], [0, 0, 0, 255]);
}

#[test]
fn despeckle_on_indexed_images() {
    let indexed = image(3, 1, Depth::Indexed, &[&[1, 4, 1]]);
    let wide = Filter::Despeckle(Despeckle::new(3, 1, TiledMode::default()).unwrap());
    assert_eq!(run(&wide, &indexed, Channels::INDEX)[1], [1]);
    let red = image(3, 1, Depth::Indexed, &[&[1, 3, 1]]);
    assert_eq!(run(&wide, &red, RGB)[1], [1]);
}

// Session commands

const GRAY_PIXEL: Rgba = [10, 20, 30, 255];

/// A sprite whose layers, from the bottom, hold `width` x 1 pixels of
/// `color` in each of `frames` frames.
fn sprite(width: u16, frames: u16, layers: usize, color: Rgba) -> (Sprite, Vec<LayerId>) {
    let mut sprite = Sprite::empty(width, 1, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    let points: Vec<_> = (0..width).map(|x| ((x, 0), color)).collect();
    let ids = (0..layers)
        .map(|_| {
            let id = sprite.add_image_layer().unwrap();
            for frame in 0..frames {
                sprite.paint_native(frame, id, &points).unwrap();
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

fn target(channels: Channels, cels: CelTarget) -> FilterTarget {
    FilterTarget { channels, cels }
}

const INVERTED: [u8; 4] = [245, 235, 225, 255];

#[test]
fn filters_follow_the_selection_and_undo_in_one_step() {
    let (mut sprite, ids) = sprite(4, 1, 1, GRAY_PIXEL);
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect(1, 0, 2, 1)),
        visible: true,
    });
    let mut session = Session::new(Project::new(sprite));
    let edit = session
        .apply_filter(
            0,
            ids[0],
            &Filter::InvertColor,
            target(RGB, CelTarget::Current),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        edit.region,
        Region::Frame {
            frame: 0,
            area: rect(1, 0, 2, 1)
        }
    );
    let row: Vec<_> = (0..4)
        .map(|x| value(session.sprite(), 0, ids[0], x))
        .collect();
    assert_eq!(row, [GRAY_PIXEL, INVERTED, INVERTED, GRAY_PIXEL]);
    assert!(session.dirty());

    session.undo().unwrap();
    assert_eq!(value(session.sprite(), 0, ids[0], 1), GRAY_PIXEL);
    assert!(session.undo().is_none());
    session.redo().unwrap();
    assert_eq!(value(session.sprite(), 0, ids[0], 2), INVERTED);
}

#[test]
fn hidden_selections_do_not_limit_filters() {
    let (mut sprite, ids) = sprite(2, 1, 1, GRAY_PIXEL);
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect(0, 0, 1, 1)),
        visible: false,
    });
    let mut session = Session::new(Project::new(sprite));
    session
        .apply_filter(
            0,
            ids[0],
            &Filter::InvertColor,
            target(RGB, CelTarget::Current),
        )
        .unwrap()
        .unwrap();
    assert_eq!(value(session.sprite(), 0, ids[0], 1), INVERTED);
}

#[test]
fn background_layers_keep_their_alpha() {
    let (mut sprite, ids) = sprite(1, 1, 1, [10, 20, 30, 200]);
    sprite
        .edit_layer(ids[0], |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    let mut session = Session::new(Project::new(sprite));
    session
        .apply_filter(
            0,
            ids[0],
            &Filter::InvertColor,
            target(RGB | Channels::ALPHA, CelTarget::Current),
        )
        .unwrap()
        .unwrap();
    assert_eq!(value(session.sprite(), 0, ids[0], 0), [245, 235, 225, 200]);
}

#[test]
fn cel_targets_choose_frames_and_layers() {
    let cases = [
        (CelTarget::Current, [true, false, false, false]),
        (CelTarget::AllFrames, [true, true, false, false]),
        (CelTarget::AllLayers, [true, false, true, false]),
        (CelTarget::AllFramesAllLayers, [true, true, true, true]),
    ];
    for (cels, expected) in cases {
        let (sprite, ids) = sprite(1, 2, 2, GRAY_PIXEL);
        let mut session = Session::new(Project::new(sprite));
        let edit = session
            .apply_filter(0, ids[0], &Filter::InvertColor, target(RGB, cels))
            .unwrap()
            .unwrap();
        let changed = [(0, ids[0]), (1, ids[0]), (0, ids[1]), (1, ids[1])]
            .map(|(frame, layer)| value(session.sprite(), frame, layer, 0) == INVERTED);
        assert_eq!(changed, expected, "{cels:?}");
        let area = rect(0, 0, 1, 1);
        let region = if expected[1] {
            Region::AllFrames { area }
        } else {
            Region::Frame { frame: 0, area }
        };
        assert_eq!(edit.region, region, "{cels:?}");
        session.undo().unwrap();
        assert!(session.undo().is_none());
    }
}

#[test]
fn hidden_and_locked_layers_are_skipped() {
    let (mut sprite, ids) = sprite(1, 1, 3, GRAY_PIXEL);
    sprite
        .edit_layer(ids[1], |layer| layer.set_visible(false))
        .unwrap();
    sprite
        .edit_layer(ids[2], |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    let mut session = Session::new(Project::new(sprite));
    let all = target(RGB, CelTarget::AllLayers);
    session
        .apply_filter(0, ids[0], &Filter::InvertColor, all)
        .unwrap()
        .unwrap();
    let values: Vec<_> = ids
        .iter()
        .map(|&id| value(session.sprite(), 0, id, 0))
        .collect();
    assert_eq!(
        values,
        [INVERTED.to_vec(), GRAY_PIXEL.to_vec(), GRAY_PIXEL.to_vec()]
    );
    let current = target(RGB, CelTarget::Current);
    assert_eq!(
        session
            .apply_filter(0, ids[2], &Filter::InvertColor, current)
            .unwrap(),
        None
    );
}

#[test]
fn linked_cels_are_filtered_once() {
    let (mut sprite, ids) = sprite(1, 2, 1, GRAY_PIXEL);
    let mut link = sprite.cel(0, ids[0]).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, ids[0], link).unwrap();
    let mut session = Session::new(Project::new(sprite));
    let edit = session
        .apply_filter(
            1,
            ids[0],
            &Filter::InvertColor,
            target(RGB, CelTarget::AllFrames),
        )
        .unwrap()
        .unwrap();
    assert_eq!(value(session.sprite(), 0, ids[0], 0), INVERTED);
    assert_eq!(value(session.sprite(), 1, ids[0], 0), INVERTED);
    assert_eq!(
        session.sprite().cel(1, ids[0]).unwrap().data,
        CelData::Link(0)
    );
    assert_eq!(
        edit.region,
        Region::AllFrames {
            area: rect(0, 0, 1, 1)
        }
    );
}

#[test]
fn filters_reach_the_canvas_outside_the_cel() {
    // LibreSprite filters a canvas-sized copy of the cel, so inverting the
    // alpha of the clear pixels around a cel grows it.
    let mut sprite = Sprite::empty(3, 1, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let id = sprite.add_image_layer().unwrap();
    let mut cel = Cel::image(image(1, 1, Depth::Rgba, &[&GRAY_PIXEL]));
    cel.x = 1;
    sprite.set_cel(0, id, cel).unwrap();
    let mut session = Session::new(Project::new(sprite));
    session
        .apply_filter(
            0,
            id,
            &Filter::InvertColor,
            target(RGB | Channels::ALPHA, CelTarget::Current),
        )
        .unwrap()
        .unwrap();
    let row: Vec<_> = (0..3).map(|x| value(session.sprite(), 0, id, x)).collect();
    assert_eq!(
        row,
        [
            vec![255, 255, 255, 255],
            vec![245, 235, 225, 0],
            vec![255, 255, 255, 255],
        ]
    );
}

#[test]
fn previews_run_on_a_region_without_editing() {
    let (mut sprite, ids) = sprite(4, 1, 1, GRAY_PIXEL);
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect(1, 0, 3, 1)),
        visible: true,
    });
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(ids[0]);
    let revision = document.session().revision();
    let preview = document.filter_preview(&Filter::InvertColor, RGB, rect(0, 0, 2, 1));
    assert_eq!(preview, [((1, 0), INVERTED)]);
    let blur = convolution("blur-3x3", TiledMode::default());
    assert_eq!(
        filter_preview(document.sprite(), 0, ids[0], &blur, RGB, rect(3, 0, 1, 1)),
        []
    );
    assert_eq!(document.session().revision(), revision);

    // The command gives the same pixels for the whole selection.
    document
        .apply_filter(&Filter::InvertColor, target(RGB, CelTarget::Current))
        .unwrap()
        .unwrap();
    let row: Vec<_> = (0..4)
        .map(|x| value(document.sprite(), 0, ids[0], x))
        .collect();
    assert_eq!(row, [GRAY_PIXEL, INVERTED, INVERTED, INVERTED]);
    document.undo().unwrap();
    assert_eq!(value(document.sprite(), 0, ids[0], 1), GRAY_PIXEL);
}

#[test]
fn indexed_sessions_use_the_frame_palette() {
    let mut sprite = Sprite::blank(2, 1, Depth::Indexed).unwrap();
    sprite.palettes.insert(0, palette());
    let id = sprite.layer_id_at(0).unwrap();
    sprite
        .paint_native(0, id, &[((0, 0), [3, 0, 0, 0]), ((1, 0), [1, 0, 0, 0])])
        .unwrap();
    let mut session = Session::new(Project::new(sprite));
    session
        .apply_filter(0, id, &Filter::InvertColor, target(RGB, CelTarget::Current))
        .unwrap()
        .unwrap();
    let image = session.sprite().image(0, id).unwrap();
    assert_eq!(pixels(image), [vec![4], vec![2]]);
}

#[test]
fn filters_reject_missing_frames_and_report_no_change() {
    let (sprite, ids) = sprite(1, 1, 1, [0, 0, 0, 0]);
    let mut session = Session::new(Project::new(sprite));
    let current = target(RGB, CelTarget::Current);
    assert!(
        session
            .apply_filter(5, ids[0], &Filter::InvertColor, current)
            .is_err()
    );
    let identity = Filter::ColorCurve(ColorCurve::identity());
    assert_eq!(
        session.apply_filter(0, ids[0], &identity, current).unwrap(),
        None
    );
    assert_eq!(session.revision(), 0);
}

#[test]
fn apply_to_image_filters_the_whole_image() {
    let rgba = image(2, 1, Depth::Rgba, &[&[10, 20, 30, 200], &[0, 0, 0, 0]]);
    let inverted = Filter::InvertColor.apply_to_image(&rgba, &[], RGB);
    assert_eq!(
        pixels(&inverted),
        [vec![245, 235, 225, 200], vec![255, 255, 255, 0]]
    );
}
