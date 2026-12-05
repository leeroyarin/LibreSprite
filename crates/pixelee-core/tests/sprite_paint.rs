// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerFlag, PaletteEntry, Sprite, UserData};

#[test]
fn paint_converts_native_pixels_at_all_depths() {
    let color = [255, 0, 0, 170];
    for (depth, expected) in [
        (Depth::Rgba, vec![255, 0, 0, 170]),
        (Depth::Grayscale, vec![54, 170]),
        (Depth::Indexed, vec![1]),
    ] {
        let mut sprite = Sprite::blank(3, 3, depth).unwrap();
        let layer = sprite.layer_id_at(0).unwrap();
        sprite.palettes.insert(
            0,
            vec![
                PaletteEntry { color, name: None },
                PaletteEntry {
                    color: [240, 0, 0, 170],
                    name: None,
                },
                PaletteEntry {
                    color: [0, 255, 0, 255],
                    name: None,
                },
            ],
        );
        assert!(
            sprite
                .paint(0, layer, &[(1, 1), (u16::MAX, 0), (0, 3)], color)
                .unwrap()
        );
        let cel = sprite.cel(0, layer).unwrap();
        assert_eq!((cel.x, cel.y), (1, 1));
        assert_eq!(sprite.image(0, layer).unwrap().to_bytes(), expected);
        assert!(!sprite.paint(0, layer, &[(1, 1)], color).unwrap());
    }
}

#[test]
fn indexed_paint_uses_the_latest_palette_and_the_transparent_index() {
    let mut sprite = Sprite::blank(4, 1, Depth::Indexed).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.transparent = 2;
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let entries = |colors: [[u8; 4]; 3]| {
        colors
            .into_iter()
            .map(|color| PaletteEntry { color, name: None })
            .collect()
    };
    assert!(sprite.paint(0, layer, &[(1, 0)], red).is_err());
    assert!(sprite.cel(0, layer).is_none());
    let next = sprite.append_frame(100).unwrap();
    sprite.palettes.insert(0, entries([red, green, red]));
    sprite.palettes.insert(next, entries([green, red, red]));
    assert!(sprite.paint(0, layer, &[(1, 0)], red).unwrap());
    assert!(sprite.paint(next, layer, &[(1, 0), (3, 0)], red).unwrap());
    let erased = [0, 0, 0, 0];
    assert!(sprite.paint(next, layer, &[(1, 0)], erased).unwrap());
    assert_eq!(sprite.image(0, layer).unwrap().to_bytes(), [0]);
    assert_eq!(sprite.image(next, layer).unwrap().to_bytes(), [2, 2, 1]);
}

#[test]
fn paint_rejects_locked_group_and_missing_targets_without_changes() {
    let mut sprite = Sprite::blank(3, 3, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let locked = sprite.add_layer(Layer::image("Locked"), 1).unwrap();
    sprite
        .edit_layer(locked, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    let removed = sprite.add_image_layer().unwrap();
    sprite.remove_layer(removed).unwrap();
    let color = [255; 4];
    let before = sprite.clone();
    for (frame, layer) in [(0, group), (0, locked), (0, removed), (1, layer)] {
        assert!(sprite.paint(frame, layer, &[(0, 0)], color).is_err());
    }
    assert!(!sprite.paint(0, layer, &[], color).unwrap());
    assert!(!sprite.paint(0, layer, &[(3, 3)], color).unwrap());
    assert!(!sprite.paint(0, layer, &[(0, 0)], [0; 4]).unwrap());
    assert_eq!(sprite, before);
}

#[test]
fn growing_a_cel_preserves_its_pixels_and_no_op_erase_preserves_bounds() {
    let mut sprite = Sprite::blank(5, 5, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    assert!(sprite.paint(0, layer, &[(4, 4)], red).unwrap());
    assert!(!sprite.paint(0, layer, &[(0, 0)], [0; 4]).unwrap());
    assert!(sprite.paint(0, layer, &[(1, 1)], blue).unwrap());
    let image = sprite.image(0, layer).unwrap();
    assert_eq!((image.width(), image.height()), (4, 4));
    assert_eq!(image.pixel(0, 0), Some(blue.as_slice()));
    assert_eq!(image.pixel(3, 3), Some(red.as_slice()));
    assert_eq!(image.pixel(1, 1), Some([0; 4].as_slice()));
    assert!(sprite.paint(0, layer, &[(4, 4)], [0; 4]).unwrap());
    let image = sprite.image(0, layer).unwrap();
    assert_eq!(image.pixel(0, 0), Some(blue.as_slice()));
    assert_eq!(image.pixel(3, 3), Some([0; 4].as_slice()));
}

#[test]
fn painting_a_link_creates_independent_pixels_and_keeps_cel_metadata() {
    let mut sprite = Sprite::blank(5, 5, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let frame = sprite.append_frame(100).unwrap();
    let white = [255; 4];
    let black = [0, 0, 0, 255];
    assert!(sprite.paint(0, layer, &[(2, 2)], white).unwrap());
    let mut cel = sprite.cel(0, layer).unwrap().clone();
    cel.x = 3;
    cel.y = 3;
    cel.opacity = 123;
    cel.z = -1;
    cel.user_data = UserData {
        text: Some("Link".into()),
        color: None,
    };
    cel.data = CelData::Link(0);
    sprite.set_cel(frame, layer, cel.clone()).unwrap();
    assert!(!sprite.paint(frame, layer, &[(3, 3)], white).unwrap());
    assert_eq!(sprite.cel(frame, layer), Some(&cel));
    assert!(sprite.paint(frame, layer, &[(1, 1)], black).unwrap());
    let edited = sprite.cel(frame, layer).unwrap();
    assert_eq!((edited.x, edited.y), (1, 1));
    assert_eq!(
        (edited.opacity, edited.z, &edited.user_data),
        (123, -1, &cel.user_data)
    );
    assert!(matches!(edited.data, CelData::Pixels(_)));
    let image = sprite.image(frame, layer).unwrap();
    assert_eq!(image.pixel(0, 0), Some(black.as_slice()));
    assert_eq!(image.pixel(2, 2), Some(white.as_slice()));
    assert_eq!(sprite.image(0, layer).unwrap().to_bytes(), white);
}

#[test]
fn indexed_render_clips_cels_and_respects_background_and_selection() {
    let mut sprite =
        Sprite::from_image(Image::from_bytes(3, 1, Depth::Indexed, vec![1, 1, 1]).unwrap())
            .unwrap();
    let bottom = sprite.layer_id_at(0).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let top = sprite.add_layer(Layer::image("Top"), 1).unwrap();
    sprite.add_layer(Layer::image("Empty"), 0).unwrap();
    sprite.transparent = 2;
    let mut cel = Cel::image(Image::from_bytes(3, 1, Depth::Indexed, vec![9, 2, 4]).unwrap());
    cel.x = -1;
    sprite.set_cel(0, top, cel).unwrap();
    assert_eq!(
        sprite.render_indexed(0, None, false).unwrap().to_bytes(),
        [1, 4, 1]
    );
    assert_eq!(
        sprite
            .render_indexed(0, Some(top), false)
            .unwrap()
            .to_bytes(),
        [2, 4, 2]
    );
    sprite
        .edit_layer(top, |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    assert_eq!(
        sprite.render_indexed(0, None, false).unwrap().to_bytes(),
        [2, 4, 1]
    );
    sprite.set_layer_visible(group, false).unwrap();
    assert_eq!(
        sprite.render_indexed(0, None, false).unwrap().to_bytes(),
        [1, 1, 1]
    );
    assert_eq!(
        sprite.render_indexed(0, None, true).unwrap().to_bytes(),
        [2, 4, 1]
    );
    assert_eq!(
        sprite
            .render_indexed(0, Some(bottom), true)
            .unwrap()
            .to_bytes(),
        [1, 1, 1]
    );
    assert!(sprite.render_indexed(1, None, false).is_err());
    assert!(
        Sprite::blank(1, 1, Depth::Rgba)
            .unwrap()
            .render_indexed(0, None, false)
            .is_err()
    );
}
