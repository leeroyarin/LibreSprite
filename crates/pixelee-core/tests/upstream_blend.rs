// SPDX-License-Identifier: GPL-2.0-only
//! Addition, Subtract and Divide (task P07), tested through `Sprite::render`.
//! Expected values come from the standard formulas, not from upstream output:
//! Addition = min(b + s, 255), Subtract = max(b - s, 0), and
//! Divide = (b * 255 + s / 2) / s clamped to 255, with b = 0 giving 0 and
//! s = 0 giving 255. Opacity uses multiply(a, b) = (a * b + 127) / 255 and
//! the existing interpolation b + (r - b) * alpha / out_alpha.
//! See docs/migration/coverage/upstream-blend.md.

use pixelee_core::{BlendMode, Cel, Depth, Image, LayerFlag, LayerId, PaletteEntry, Rgba, Sprite};

const ADDITION: BlendMode = BlendMode::Addition;
const SUBTRACT: BlendMode = BlendMode::Subtract;
const DIVIDE: BlendMode = BlendMode::Divide;
const NEW_MODES: [BlendMode; 3] = [ADDITION, SUBTRACT, DIVIDE];

fn image(depth: Depth, pixel: &[u8]) -> Image {
    Image::from_bytes(1, 1, depth, pixel.to_vec()).unwrap()
}

/// A 1×1 sprite with `bottom` on the first layer and `top` on a second layer using `mode`.
fn stack(depth: Depth, bottom: &[u8], top: &[u8], mode: BlendMode) -> Sprite {
    let mut sprite = Sprite::from_image(image(depth, bottom)).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    sprite
        .edit_layer(layer, |layer| layer.set_blend(mode))
        .unwrap();
    sprite
        .set_cel(0, layer, Cel::image(image(depth, top)))
        .unwrap();
    sprite
}

fn rgba_stack(bottom: Rgba, top: Rgba, mode: BlendMode) -> Sprite {
    stack(Depth::Rgba, &bottom, &top, mode)
}

fn top(sprite: &Sprite) -> LayerId {
    sprite.layer_id_at(1).unwrap()
}

fn rendered(sprite: &Sprite) -> Rgba {
    let image = sprite.render(0, None, false).unwrap();
    image.pixel(0, 0).unwrap().try_into().unwrap()
}

fn blend(bottom: [u8; 3], top: [u8; 3], mode: BlendMode) -> [u8; 3] {
    let [r, g, b, a] = rendered(&rgba_stack(
        [bottom[0], bottom[1], bottom[2], 255],
        [top[0], top[1], top[2], 255],
        mode,
    ));
    assert_eq!(a, 255, "opaque layers stay opaque");
    [r, g, b]
}

fn gray(value: u8) -> [u8; 3] {
    [value; 3]
}

#[test]
fn blend_addition_subtract_divide_values() {
    // (bottom, top, expected) on every channel.
    let cases = [
        (ADDITION, 100, 50, 150),
        (ADDITION, 200, 100, 255), // 300 clamps to 255
        (ADDITION, 255, 255, 255),
        (ADDITION, 0, 0, 0),
        (SUBTRACT, 200, 100, 100),
        (SUBTRACT, 50, 100, 0), // -50 clamps to 0
        (SUBTRACT, 100, 100, 0),
        (SUBTRACT, 255, 0, 255),
        (DIVIDE, 100, 200, 128), // (25500+100)/200
        (DIVIDE, 60, 200, 77),   // (15300+100)/200
        (DIVIDE, 1, 255, 1),     // (255+127)/255
        (DIVIDE, 200, 100, 255), // ratio above 1 clamps to 255
        (DIVIDE, 128, 128, 255), // equal values give white
        (DIVIDE, 0, 50, 0),      // black bottom stays black
        (DIVIDE, 100, 0, 255),   // division by zero gives white
        (DIVIDE, 0, 0, 0),       // 0 / 0 keeps black
    ];
    for (mode, bottom, top, expected) in cases {
        assert_eq!(
            blend(gray(bottom), gray(top), mode),
            gray(expected),
            "{mode:?}: bottom {bottom}, top {top}"
        );
    }
    // Each channel is blended on its own.
    assert_eq!(
        blend([10, 200, 255], [20, 100, 0], ADDITION),
        [30, 255, 255]
    );
    assert_eq!(blend([10, 200, 255], [20, 100, 0], SUBTRACT), [0, 100, 255]);
    assert_eq!(blend([10, 200, 0], [20, 100, 0], DIVIDE), [128, 255, 0]);
}

#[test]
fn blend_new_modes_have_names() {
    assert_eq!(ADDITION.name(), "addition");
    assert_eq!(SUBTRACT.name(), "subtract");
    assert_eq!(DIVIDE.name(), "divide");
}

fn set_layer_opacity(sprite: &mut Sprite, opacity: u8) {
    let layer = top(sprite);
    sprite
        .edit_layer(layer, |layer| layer.set_opacity(opacity))
        .unwrap();
}

fn set_cel_opacity(sprite: &mut Sprite, opacity: u8) {
    let layer = top(sprite);
    let mut cel = sprite.cel(0, layer).unwrap().clone();
    cel.opacity = opacity;
    sprite.set_cel(0, layer, cel).unwrap();
}

#[test]
fn blend_new_modes_with_opacity() {
    // (mode, bottom, top, full-opacity result, layer 128, layer and cel 128).
    // Layer 128 mixes with alpha 128: bottom + (result - bottom) * 128 / 255.
    // Layer and cel 128 combine to (128*128+127)/255 = 64, then mix with alpha 64.
    let cases = [
        (ADDITION, 100, 100, 200, 150, 125),
        (SUBTRACT, 200, 100, 100, 150, 175),
        (DIVIDE, 100, 200, 128, 114, 107),
    ];
    for (mode, bottom, top, full, layer, both) in cases {
        let opaque = |value: u8| [value, value, value, 255];
        let mut sprite = rgba_stack(opaque(bottom), opaque(top), mode);
        assert_eq!(rendered(&sprite), opaque(full), "{mode:?} at full opacity");
        set_layer_opacity(&mut sprite, 128);
        assert_eq!(rendered(&sprite), opaque(layer), "{mode:?} layer opacity");
        set_cel_opacity(&mut sprite, 128);
        assert_eq!(rendered(&sprite), opaque(both), "{mode:?} layer and cel");
        set_layer_opacity(&mut sprite, 0);
        assert_eq!(rendered(&sprite), opaque(bottom), "{mode:?} hidden");
    }

    // Cel opacity alone acts like layer opacity.
    let mut sprite = rgba_stack([100, 100, 100, 255], [100, 100, 100, 255], ADDITION);
    set_cel_opacity(&mut sprite, 128);
    assert_eq!(rendered(&sprite), [150, 150, 150, 255]);

    // Source alpha scales the mix the same way.
    let sprite = rgba_stack([200, 200, 200, 255], [100, 100, 100, 128], SUBTRACT);
    assert_eq!(rendered(&sprite), [150, 150, 150, 255]);

    // A transparent source pixel leaves the bottom unchanged.
    for mode in NEW_MODES {
        let sprite = rgba_stack([10, 20, 30, 255], [200, 100, 0, 0], mode);
        assert_eq!(rendered(&sprite), [10, 20, 30, 255], "{mode:?}");
    }

    // Over a transparent bottom the mode is applied against its (black) color,
    // as the existing modes are, and the source alpha is kept.
    let top = [100, 150, 200, 200];
    let cases = [
        (ADDITION, [100, 150, 200, 200]),
        (SUBTRACT, [0, 0, 0, 200]),
        (DIVIDE, [0, 0, 0, 200]),
    ];
    for (mode, expected) in cases {
        let sprite = rgba_stack([0, 0, 0, 0], top, mode);
        assert_eq!(rendered(&sprite), expected, "{mode:?} over transparent");
    }

    // A half-transparent bottom: alpha 128 + 255 - 128 = 255, and the result
    // is the blended color because the source is opaque.
    let sprite = rgba_stack([100, 100, 100, 128], [50, 50, 50, 255], ADDITION);
    assert_eq!(rendered(&sprite), [150, 150, 150, 255]);
}

#[test]
fn blend_new_modes_over_a_background_layer() {
    for (mode, expected) in [(ADDITION, 255), (SUBTRACT, 100), (DIVIDE, 255)] {
        let mut sprite = rgba_stack([200, 200, 200, 255], [100, 100, 100, 255], mode);
        let bottom = sprite.layer_id_at(0).unwrap();
        sprite
            .edit_layer(bottom, |layer| layer.set_flag(LayerFlag::Background, true))
            .unwrap();
        assert_eq!(rendered(&sprite), [expected, expected, expected, 255]);

        // A background layer itself ignores its blend mode.
        let mut sprite = rgba_stack([200, 200, 200, 255], [100, 100, 100, 255], mode);
        let id = top(&sprite);
        sprite
            .edit_layer(id, |layer| layer.set_flag(LayerFlag::Background, true))
            .unwrap();
        assert_eq!(rendered(&sprite), [100, 100, 100, 255], "{mode:?}");
    }
}

#[test]
fn blend_new_modes_in_grayscale_and_indexed_sprites() {
    // Grayscale applies the formula to the value and keeps the alpha.
    let cases = [(ADDITION, 255), (SUBTRACT, 100), (DIVIDE, 255)];
    for (mode, expected) in cases {
        let sprite = stack(Depth::Grayscale, &[200, 255], &[100, 255], mode);
        assert_eq!(rendered(&sprite), [expected, expected, expected, 255]);
    }
    let sprite = stack(Depth::Grayscale, &[100, 255], &[200, 255], DIVIDE);
    assert_eq!(rendered(&sprite), [128, 128, 128, 255]);

    // Indexed pixels are looked up in the palette and blended as RGB.
    let entry = |color| PaletteEntry { color, name: None };
    let palette = vec![
        entry([0, 0, 0, 0]),
        entry([200, 100, 50, 255]),
        entry([100, 200, 0, 255]),
    ];
    let cases = [
        (ADDITION, [255, 255, 50, 255]),
        (SUBTRACT, [100, 0, 50, 255]),
        (DIVIDE, [255, 128, 255, 255]),
    ];
    for (mode, expected) in cases {
        let mut sprite = stack(Depth::Indexed, &[1], &[2], mode);
        sprite.set_palette(0, palette.clone());
        assert_eq!(rendered(&sprite), expected, "{mode:?}");
        // The transparent index leaves the bottom unchanged.
        let layer = top(&sprite);
        sprite
            .set_cel(0, layer, Cel::image(image(Depth::Indexed, &[0])))
            .unwrap();
        assert_eq!(rendered(&sprite), [200, 100, 50, 255], "{mode:?}");
    }
}
