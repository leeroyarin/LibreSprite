// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{ExportOptions, png_codec, save_frame_with_options};
use pixelee_core::{Depth, MAX_IMAGE_DIMENSION, PaletteEntry, PixelRatio, Sprite};

#[test]
fn export_applies_pixel_ratio_when_asked() {
    let dir = tempfile::tempdir().unwrap();

    // 2:1 RGBA sprite with a reference layer (which must stay excluded when scaling export).
    let mut sprite = Sprite::blank(3, 2, Depth::Rgba).unwrap();
    sprite.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
    let base = sprite.layers()[0].id();
    sprite
        .paint_native(
            0,
            base,
            &[((0, 0), [255, 0, 0, 255]), ((2, 1), [0, 255, 0, 255])],
        )
        .unwrap();
    let guide = sprite.add_reference_layer().unwrap();
    sprite
        .init_reference_pixels(0, guide, &[((1, 0), [0, 0, 255, 255])])
        .unwrap();

    // Without Apply pixel ratio: keeps sprite dimensions 3x2.
    let raw_path = dir.path().join("raw.png");
    let raw_sprite = sprite.export_sprite_with_pixel_ratio(0, false).unwrap();
    save_frame_with_options(&raw_sprite, 0, &raw_path, &ExportOptions::None).unwrap();
    let raw_img = png_codec::decode(&std::fs::read(&raw_path).unwrap())
        .unwrap()
        .render(0, None, false)
        .unwrap();
    assert_eq!((raw_img.width(), raw_img.height()), (3, 2));
    assert_eq!(raw_img.pixel(0, 0), Some([255, 0, 0, 255].as_slice()));
    assert_eq!(raw_img.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));

    // With Apply pixel ratio: scales to 6x2 via nearest-neighbor.
    let scaled_path = dir.path().join("scaled_2_1.png");
    let scaled_sprite = sprite.export_sprite_with_pixel_ratio(0, true).unwrap();
    assert_eq!(scaled_sprite.pixel_ratio(), PixelRatio::SQUARE);
    save_frame_with_options(&scaled_sprite, 0, &scaled_path, &ExportOptions::None).unwrap();
    let scaled_img = png_codec::decode(&std::fs::read(&scaled_path).unwrap())
        .unwrap()
        .render(0, None, false)
        .unwrap();
    assert_eq!((scaled_img.width(), scaled_img.height()), (6, 2));
    assert_eq!(scaled_img.pixel(0, 0), Some([255, 0, 0, 255].as_slice()));
    assert_eq!(scaled_img.pixel(1, 0), Some([255, 0, 0, 255].as_slice()));
    assert_eq!(scaled_img.pixel(2, 0), Some([0, 0, 0, 0].as_slice()));
    assert_eq!(scaled_img.pixel(4, 1), Some([0, 255, 0, 255].as_slice()));
    assert_eq!(scaled_img.pixel(5, 1), Some([0, 255, 0, 255].as_slice()));

    // 1:2 Indexed sprite preserves palette indices and doubles height.
    let mut idx = Sprite::blank(2, 2, Depth::Indexed).unwrap();
    idx.set_pixel_ratio(PixelRatio::new(1, 2).unwrap());
    idx.set_palette(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [10, 20, 30, 255],
                name: None,
            },
        ],
    );
    let idx_layer = idx.layers()[0].id();
    idx.paint_native(0, idx_layer, &[((1, 0), [1, 0, 0, 0])])
        .unwrap();
    let idx_scaled = idx.export_sprite_with_pixel_ratio(0, true).unwrap();
    assert_eq!(idx_scaled.depth, Depth::Indexed);
    assert_eq!((idx_scaled.width, idx_scaled.height), (2, 4));
    let idx_path = dir.path().join("idx_1_2.png");
    save_frame_with_options(&idx_scaled, 0, &idx_path, &ExportOptions::None).unwrap();
    let idx_decoded = png_codec::decode(&std::fs::read(&idx_path).unwrap()).unwrap();
    assert_eq!((idx_decoded.width, idx_decoded.height), (2, 4));
    let idx_rendered = idx_decoded.render(0, None, false).unwrap();
    assert_eq!(idx_rendered.pixel(1, 0), Some([10, 20, 30, 255].as_slice()));
    assert_eq!(idx_rendered.pixel(1, 1), Some([10, 20, 30, 255].as_slice()));
    assert_eq!(idx_rendered.pixel(1, 2), Some([0, 0, 0, 0].as_slice()));

    // Overflow past MAX_IMAGE_DIMENSION returns an error cleanly instead of panicking.
    let mut huge = Sprite::blank(MAX_IMAGE_DIMENSION, 1, Depth::Rgba).unwrap();
    huge.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
    assert!(huge.export_sprite_with_pixel_ratio(0, true).is_err());

    // 2:1 Grayscale sprite preserves Depth::Grayscale on PNG export.
    let mut gray = Sprite::blank(2, 1, Depth::Grayscale).unwrap();
    gray.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
    let glayer = gray.layers()[0].id();
    gray.paint_native(0, glayer, &[((0, 0), [120, 200, 0, 0])])
        .unwrap();
    let gray_scaled = gray.export_sprite_with_pixel_ratio(0, true).unwrap();
    assert_eq!(gray_scaled.depth, Depth::Grayscale);
    assert_eq!((gray_scaled.width, gray_scaled.height), (4, 1));
    let gray_path = dir.path().join("gray_2_1.png");
    save_frame_with_options(&gray_scaled, 0, &gray_path, &ExportOptions::None).unwrap();
    let gray_decoded = png_codec::decode(&std::fs::read(&gray_path).unwrap()).unwrap();
    assert_eq!(gray_decoded.depth, Depth::Grayscale);
    assert_eq!((gray_decoded.width, gray_decoded.height), (4, 1));
    let gray_rendered = gray_decoded.render(0, None, false).unwrap();
    assert_eq!(
        gray_rendered.pixel(0, 0),
        Some([120, 120, 120, 200].as_slice())
    );
    assert_eq!(
        gray_rendered.pixel(1, 0),
        Some([120, 120, 120, 200].as_slice())
    );

    // Indexed sprite with an isolated group opacity (< 255) renders group opacity accurately.
    let mut idx_group = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    idx_group.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
    idx_group.group_opacity_valid = true;
    idx_group.set_palette(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [255, 0, 0, 255],
                name: None,
            },
        ],
    );
    let grp = idx_group
        .add_layer(pixelee_core::Layer::group("G"), 0)
        .unwrap();
    idx_group.edit_layer(grp, |l| l.set_opacity(128)).unwrap();
    let child = idx_group
        .add_layer(pixelee_core::Layer::image("C"), 1)
        .unwrap();
    idx_group
        .paint_native(0, child, &[((0, 0), [1, 0, 0, 0])])
        .unwrap();
    let grp_scaled = idx_group.export_sprite_with_pixel_ratio(0, true).unwrap();
    assert_eq!((grp_scaled.width, grp_scaled.height), (2, 1));
    let grp_rendered = grp_scaled.render(0, None, false).unwrap();
    assert_eq!(grp_rendered.pixel(0, 0), Some([255, 0, 0, 128].as_slice()));
    assert_eq!(grp_rendered.pixel(1, 0), Some([255, 0, 0, 128].as_slice()));
}
