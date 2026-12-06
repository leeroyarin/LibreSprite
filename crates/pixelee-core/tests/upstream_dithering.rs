// SPDX-License-Identifier: GPL-2.0-only

//! Clean-room tests for the dithering choices of color mode conversion (P23).
//! Expected values are worked by hand from the formulas recorded in
//! `docs/migration/coverage/upstream-dithering.md`. LibreSprite's own
//! ordered dithering is the "old" algorithm.

use pixelee_core::convert::IndexedPalette;
use pixelee_core::quantize::{
    ColorModeOptions, Dithering, DitheringAlgorithm, DitheringMatrix, DitheringOptions,
    FitCriteria, ToGray, bayer_matrix, convert_pixel_format, convert_pixel_format_with,
};
use pixelee_core::{Cel, Depth, Image, Layer, PaletteEntry, Rgba, Sprite};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
/// Index 0 is the transparent index, 1 is black and 2 is white.
const MASKED: [Rgba; 3] = [BLACK, BLACK, WHITE];

fn palette(colors: &[Rgba]) -> Vec<PaletteEntry> {
    colors
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
        .collect()
}

fn rgba(width: u16, pixels: &[Rgba]) -> Image {
    let height = (pixels.len() / usize::from(width)) as u16;
    Image::from_bytes(width, height, Depth::Rgba, pixels.concat()).unwrap()
}

fn gray(value: u8) -> Rgba {
    [value, value, value, 255]
}

/// Converts `image` to indexed with `colors`, whose index 0 is the
/// transparent index of a transparent layer.
fn to_indexed(image: &Image, colors: &[Rgba], options: &ColorModeOptions) -> Vec<u8> {
    let entries = palette(colors);
    let source = IndexedPalette {
        palette: &entries,
        transparent: 0,
        background: false,
    };
    convert_pixel_format_with(image, source, Depth::Indexed, options, Some(0), 0)
        .unwrap()
        .to_bytes()
}

fn dithering(algorithm: DitheringAlgorithm, matrix: &str, factor: u8) -> ColorModeOptions {
    ColorModeOptions::new().with_dithering(
        DitheringOptions::new(algorithm)
            .with_matrix(DitheringMatrix::named(matrix).unwrap())
            .with_factor(factor)
            .unwrap(),
    )
}

/// White (2) where the matrix value at `(x, y)` passes `white`, else black
/// (1), over a `width` by `height` image.
fn pattern(
    width: usize,
    height: usize,
    value: impl Fn(usize, usize) -> u16,
    white: impl Fn(u16) -> bool,
) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| if white(value(x, y)) { 2 } else { 1 })
        .collect()
}

fn bayer(size: usize) -> impl Fn(usize, usize) -> u16 {
    move |x, y| match size {
        2 => bayer_matrix::<2>()[x % 2][y % 2],
        4 => bayer_matrix::<4>()[x % 4][y % 4],
        _ => bayer_matrix::<8>()[x % 8][y % 8],
    }
}

#[test]
fn color_mode_conversion_dithering_options() {
    let flat = rgba(8, &[gray(64); 64]);

    // None: gray 64 is closest to black everywhere.
    let none = to_indexed(&flat, &MASKED, &ColorModeOptions::new());
    assert_eq!(none, vec![1; 64]);

    // Ordered: gray 64 mixes black and white with a white share of
    // t = 64 / 255. A pixel is white where (value + 0.5) / (max + 1) < t,
    // that is value < t * (max + 1) - 0.5: values 0..=15 of 64, 0..=3 of 16
    // and 0 of 4, so a quarter of the pixels with each matrix.
    for (name, size, below) in [("bayer8x8", 8, 16), ("bayer4x4", 4, 4), ("bayer2x2", 2, 1)] {
        let result = to_indexed(
            &flat,
            &MASKED,
            &dithering(DitheringAlgorithm::Ordered, name, 100),
        );
        assert_eq!(
            result,
            pattern(8, 8, bayer(size), |value| value < below),
            "{name}"
        );
        assert_eq!(
            result.iter().filter(|&&index| index == 2).count(),
            16,
            "{name}"
        );
    }
    // Half strength halves the share: values below 0.1255 * 64 - 0.5 = 7.53.
    let half = to_indexed(
        &flat,
        &MASKED,
        &dithering(DitheringAlgorithm::Ordered, "bayer8x8", 50),
    );
    assert_eq!(half, pattern(8, 8, bayer(8), |value| value < 8));

    // Old is LibreSprite's ordered dithering. Gray 64 is nearest to black,
    // the mirrored color 128 to white, and 64 * d / max =
    // 64 * (64² * 99) / (255² * 99) = 4. With the 8x8 matrix a pixel is
    // white where 4 > value; other matrices scale their value to 0..64.
    let old = to_indexed(
        &flat,
        &MASKED,
        &dithering(DitheringAlgorithm::Old, "bayer8x8", 100),
    );
    assert_eq!(old, pattern(8, 8, bayer(8), |value| value < 4));
    let entries = palette(&MASKED);
    let libresprite = convert_pixel_format(
        &flat,
        IndexedPalette {
            palette: &entries,
            transparent: 0,
            background: false,
        },
        Depth::Indexed,
        Dithering::Ordered,
        Some(0),
        0,
    )
    .unwrap();
    assert_eq!(old, libresprite.to_bytes());
    for (name, size) in [("bayer4x4", 4), ("bayer2x2", 2)] {
        let result = to_indexed(
            &flat,
            &MASKED,
            &dithering(DitheringAlgorithm::Old, name, 100),
        );
        assert_eq!(
            result,
            pattern(8, 8, bayer(size), |value| value == 0),
            "{name}"
        );
    }
    // At half strength 4 * 50 * 64 > value * 6400 holds for values 0 and 1.
    let half = to_indexed(
        &flat,
        &MASKED,
        &dithering(DitheringAlgorithm::Old, "bayer8x8", 50),
    );
    assert_eq!(half, pattern(8, 8, bayer(8), |value| value < 2));

    // A custom matrix, as an extension would provide: one row 0, 1, 2. Gray
    // 64 is white where (value + 0.5) / 3 < 64 / 255, so only at value 0.
    let lines = DitheringMatrix::new(3, 1, vec![0, 1, 2]).unwrap();
    let options = ColorModeOptions::new().with_dithering(
        DitheringOptions::new(DitheringAlgorithm::Ordered).with_matrix(lines.clone()),
    );
    let result = to_indexed(&flat, &MASKED, &options);
    assert_eq!(
        result,
        pattern(8, 8, |x, _| [0, 1, 2][x % 3], |value| value == 0)
    );
    // Old scales 0, 1, 2 to 0, 21 and 42 out of 64, so only 0 is below 4.
    let options = ColorModeOptions::new()
        .with_dithering(DitheringOptions::new(DitheringAlgorithm::Old).with_matrix(lines));
    assert_eq!(to_indexed(&flat, &MASKED, &options), result);

    // Floyd-Steinberg on a 2x2 image of gray 100, worked by hand with errors
    // rounded half up in 1/1600 steps:
    // (0, 0) 100 -> black, error 100: (1, 0) gets 7/16, (0, 1) 5/16, (1, 1) 1/16.
    // (1, 0) 100 + 44 = 144 -> white, error -111: (0, 1) 3/16, (1, 1) 5/16.
    // (0, 1) 100 + 10 = 110 -> black, error 110: (1, 1) 7/16.
    // (1, 1) 100 + 20 = 120 -> black.
    let square = rgba(2, &[gray(100); 4]);
    let diffused = to_indexed(
        &square,
        &MASKED,
        &dithering(DitheringAlgorithm::ErrorDiffusion, "bayer8x8", 100),
    );
    assert_eq!(diffused, [1, 2, 1, 1]);
    // At half strength: 122 black, 122 black, 127 black, then 150 white.
    let half = to_indexed(
        &square,
        &MASKED,
        &dithering(DitheringAlgorithm::ErrorDiffusion, "bayer8x8", 50),
    );
    assert_eq!(half, [1, 1, 1, 2]);
    // The matrix does not change error diffusion.
    assert_eq!(
        to_indexed(
            &square,
            &MASKED,
            &dithering(DitheringAlgorithm::ErrorDiffusion, "bayer2x2", 100)
        ),
        diffused
    );

    // A factor of 0 is no dithering for every algorithm.
    let gradient = rgba(16, &(0..64).map(|i| gray(i * 4)).collect::<Vec<_>>());
    let plain = to_indexed(&gradient, &MASKED, &ColorModeOptions::new());
    for algorithm in DitheringAlgorithm::ALL {
        let options = dithering(algorithm, "bayer4x4", 0);
        assert_eq!(
            to_indexed(&gradient, &MASKED, &options),
            plain,
            "{algorithm:?}"
        );
    }

    // Results are deterministic, and the dithered ones differ from none.
    for algorithm in [
        DitheringAlgorithm::Ordered,
        DitheringAlgorithm::Old,
        DitheringAlgorithm::ErrorDiffusion,
    ] {
        let options = dithering(algorithm, "bayer4x4", 100);
        let first = to_indexed(&gradient, &MASKED, &options);
        assert_eq!(
            to_indexed(&gradient, &MASKED, &options),
            first,
            "{algorithm:?}"
        );
        assert_ne!(first, plain, "{algorithm:?}");
    }

    // The new algorithms leave transparent pixels at the transparent index
    // and never pick it for colors.
    let holes = rgba(2, &[CLEAR, gray(64), gray(200), CLEAR]);
    for algorithm in [
        DitheringAlgorithm::Ordered,
        DitheringAlgorithm::ErrorDiffusion,
    ] {
        let result = to_indexed(&holes, &MASKED, &dithering(algorithm, "bayer2x2", 100));
        assert_eq!(result[0], 0, "{algorithm:?}");
        assert_eq!(result[3], 0, "{algorithm:?}");
        assert!(
            result[1..3].iter().all(|&index| index != 0),
            "{algorithm:?}"
        );
    }

    // Dithering only applies to RGBA sources; grayscale converts plainly.
    let entries = palette(&MASKED);
    let source = IndexedPalette {
        palette: &entries,
        transparent: 0,
        background: false,
    };
    let grayscale = Image::from_bytes(2, 1, Depth::Grayscale, vec![64, 255, 64, 255]).unwrap();
    let converted = convert_pixel_format_with(
        &grayscale,
        source,
        Depth::Indexed,
        &dithering(DitheringAlgorithm::ErrorDiffusion, "bayer8x8", 100),
        Some(0),
        0,
    )
    .unwrap();
    assert_eq!(converted.to_bytes(), [1, 1]);
}

#[test]
fn whole_sprite_conversion_uses_the_dithering_options() {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    let layer = sprite.add_layer(Layer::image("Layer"), 0).unwrap();
    sprite.append_frame(100).unwrap();
    sprite
        .set_cel(0, layer, Cel::image(rgba(8, &[gray(64); 64])))
        .unwrap();
    sprite.palettes.insert(0, palette(&MASKED));
    let options = dithering(DitheringAlgorithm::Ordered, "bayer2x2", 100);
    assert!(
        sprite
            .set_color_mode_with(Depth::Indexed, &options)
            .unwrap()
    );
    assert_eq!(sprite.depth, Depth::Indexed);
    assert_eq!(
        sprite.image(0, layer).unwrap().to_bytes(),
        pattern(8, 8, bayer(2), |value| value == 0)
    );
    // The same mode is no change.
    assert!(
        !sprite
            .set_color_mode_with(Depth::Indexed, &options)
            .unwrap()
    );
}

#[test]
fn dithering_option_values_are_validated() {
    assert_eq!(
        DitheringMatrix::default(),
        DitheringMatrix::named("bayer8x8").unwrap()
    );
    for (name, size) in [("bayer8x8", 8), ("bayer4x4", 4), ("bayer2x2", 2)] {
        let matrix = DitheringMatrix::named(name).unwrap();
        assert_eq!((matrix.width(), matrix.height()), (size, size));
        assert_eq!(usize::from(matrix.max()), size * size - 1);
        // Repeated over the image, in LibreSprite's order.
        assert_eq!(matrix.value(size + 1, 0), bayer(size)(1, 0));
        assert_eq!(matrix.value(0, 1), bayer(size)(0, 1));
    }
    assert_eq!(DitheringMatrix::named("bayer3x3"), None);
    assert!(DitheringMatrix::bayer(16).is_ok());
    assert!(DitheringMatrix::bayer(3).is_err());
    assert!(DitheringMatrix::bayer(512).is_err());
    assert!(DitheringMatrix::new(0, 1, vec![]).is_err());
    assert!(DitheringMatrix::new(2, 2, vec![0, 1, 2]).is_err());
    assert!(DitheringMatrix::new(257, 1, vec![0; 257]).is_err());

    let options = DitheringOptions::new(DitheringAlgorithm::Old);
    assert_eq!(options.factor(), 100);
    assert_eq!(options.matrix(), &DitheringMatrix::default());
    assert!(options.clone().with_factor(100).is_ok());
    assert!(options.with_factor(101).is_err());
    assert_eq!(
        DitheringOptions::from(Dithering::Ordered),
        DitheringOptions::new(DitheringAlgorithm::Old)
    );
    assert_eq!(
        DitheringOptions::from(Dithering::None).algorithm(),
        DitheringAlgorithm::None
    );

    for (name, algorithm) in [
        ("none", DitheringAlgorithm::None),
        ("ordered", DitheringAlgorithm::Ordered),
        ("old", DitheringAlgorithm::Old),
        ("error-diffusion", DitheringAlgorithm::ErrorDiffusion),
    ] {
        assert_eq!(DitheringAlgorithm::from_name(name), Some(algorithm));
        assert_eq!(algorithm.name(), name);
    }
    assert_eq!(DitheringAlgorithm::from_name("floyd"), None);
    for criteria in FitCriteria::ALL {
        assert_eq!(FitCriteria::from_name(criteria.name()), Some(criteria));
    }
    assert_eq!(FitCriteria::from_name("lab"), None);
    for method in ToGray::ALL {
        assert_eq!(ToGray::from_name(method.name()), Some(method));
    }
    assert_eq!(ToGray::from_name("average"), None);
}

#[test]
fn fit_criteria_choose_the_closest_entry_in_their_space() {
    let colors = [
        BLACK,
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        WHITE,
        [128, 128, 128, 255],
        [255, 255, 0, 255],
        [0, 255, 255, 255],
        [255, 0, 255, 255],
        [128, 0, 0, 255],
        [0, 128, 0, 255],
        [0, 0, 128, 255],
    ];
    let entries = palette(&colors);
    let source = IndexedPalette {
        palette: &entries,
        transparent: 0,
        background: true,
    };
    // Squared distances from (30, 170, 238), worked out separately:
    // RGB: cyan 8414, gray 23468. Linear RGB: blue 0.1828, cyan 0.3788.
    // XYZ: magenta 0.1002, blue 0.1014. Lab: gray 2190.7, cyan 2863.1.
    // LibreSprite's weighted 5-bit distance favours the dark green.
    let image = rgba(2, &[[30, 170, 238, 255], CLEAR]);
    for (criteria, expected) in [
        (FitCriteria::Default, 10),
        (FitCriteria::Rgb, 7),
        (FitCriteria::LinearizedRgb, 3),
        (FitCriteria::CieXyz, 8),
        (FitCriteria::CieLab, 5),
    ] {
        let options = ColorModeOptions::new().with_fit(criteria);
        // Without a mask, as on a background layer.
        let converted =
            convert_pixel_format_with(&image, source, Depth::Indexed, &options, None, 4).unwrap();
        assert_eq!(converted.to_bytes(), [expected, 4], "{criteria:?}");
    }
    // With a mask, the mask entry is never picked: (0, 250, 250) is closest
    // to cyan (7), and without it to gray (5), at 46152 against 62525 for
    // green and blue.
    let options = ColorModeOptions::new().with_fit(FitCriteria::Rgb);
    let converted = convert_pixel_format_with(
        &rgba(1, &[[0, 250, 250, 255]]),
        source,
        Depth::Indexed,
        &options,
        Some(7),
        0,
    )
    .unwrap();
    assert_eq!(converted.to_bytes(), [5]);
    // Criteria also apply to grayscale sources and with dithering.
    let grayscale = Image::from_bytes(1, 1, Depth::Grayscale, vec![120, 255]).unwrap();
    let converted =
        convert_pixel_format_with(&grayscale, source, Depth::Indexed, &options, None, 0).unwrap();
    assert_eq!(converted.to_bytes(), [5]);
    let options = dithering(DitheringAlgorithm::ErrorDiffusion, "bayer8x8", 100)
        .with_fit(FitCriteria::CieLab);
    let converted =
        convert_pixel_format_with(&image, source, Depth::Indexed, &options, None, 4).unwrap();
    assert_eq!(converted.to_bytes(), [5, 4]);
}

#[test]
fn to_gray_methods_use_luma_value_or_lightness() {
    let entries = palette(&[[200, 100, 50, 255], BLACK]);
    let source = IndexedPalette {
        palette: &entries,
        transparent: 1,
        background: false,
    };
    let color = rgba(2, &[[200, 100, 50, 255], [10, 20, 31, 128]]);
    let indexed = Image::from_bytes(2, 1, Depth::Indexed, vec![0, 1]).unwrap();
    // Luma: (200 * 2126 + 100 * 7152 + 50 * 722) / 10000 = 118.
    // HSV value: the largest channel. HSL lightness: (max + min) / 2,
    // rounded half up: (200 + 50) / 2 = 125 and (31 + 10) / 2 = 20.5 -> 21.
    for (method, rgb, from_index) in [
        (ToGray::Luma, [118, 255, 19, 128], [118, 255, 0, 0]),
        (ToGray::Hsv, [200, 255, 31, 128], [200, 255, 0, 0]),
        (ToGray::Hsl, [125, 255, 21, 128], [125, 255, 0, 0]),
    ] {
        let options = ColorModeOptions::new().with_to_gray(method);
        let converted =
            convert_pixel_format_with(&color, source, Depth::Grayscale, &options, None, 0).unwrap();
        assert_eq!(converted.to_bytes(), rgb, "{method:?}");
        // The transparent index stays clear.
        let converted =
            convert_pixel_format_with(&indexed, source, Depth::Grayscale, &options, None, 0)
                .unwrap();
        assert_eq!(converted.to_bytes(), from_index, "{method:?}");
    }
}
