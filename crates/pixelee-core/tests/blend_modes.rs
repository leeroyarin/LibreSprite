// SPDX-License-Identifier: GPL-2.0-only
//! Blend modes, opacity and alpha compositing, tested through `Sprite::render`.
//! Expected values for the separable modes are worked out by hand from the
//! standard formulas with 8-bit rounding: multiply(a, b) = (a * b + 127) / 255.

use pixelee_core::{BlendMode, Cel, Depth, Image, Layer, LayerFlag, LayerId, Rgba, Sprite};

const NORMAL: BlendMode = BlendMode::Normal;
const MULTIPLY: BlendMode = BlendMode::Multiply;
const SCREEN: BlendMode = BlendMode::Screen;
const OVERLAY: BlendMode = BlendMode::Overlay;
const DARKEN: BlendMode = BlendMode::Darken;
const LIGHTEN: BlendMode = BlendMode::Lighten;
const COLOR_DODGE: BlendMode = BlendMode::ColorDodge;
const COLOR_BURN: BlendMode = BlendMode::ColorBurn;
const HARD_LIGHT: BlendMode = BlendMode::HardLight;
const SOFT_LIGHT: BlendMode = BlendMode::SoftLight;
const DIFFERENCE: BlendMode = BlendMode::Difference;
const EXCLUSION: BlendMode = BlendMode::Exclusion;
const HUE: BlendMode = BlendMode::Hue;
const SATURATION: BlendMode = BlendMode::Saturation;
const COLOR: BlendMode = BlendMode::Color;
const LUMINOSITY: BlendMode = BlendMode::Luminosity;

const ALL_MODES: [BlendMode; 16] = [
    NORMAL,
    MULTIPLY,
    SCREEN,
    OVERLAY,
    DARKEN,
    LIGHTEN,
    COLOR_DODGE,
    COLOR_BURN,
    HARD_LIGHT,
    SOFT_LIGHT,
    DIFFERENCE,
    EXCLUSION,
    HUE,
    SATURATION,
    COLOR,
    LUMINOSITY,
];

fn pixel(color: Rgba) -> Image {
    Image::from_bytes(1, 1, Depth::Rgba, color.to_vec()).unwrap()
}

/// A 1×1 sprite with `bottom` on the first layer and `top` on a second layer using `mode`.
fn stack(bottom: Rgba, top: Rgba, mode: BlendMode) -> Sprite {
    let mut sprite = Sprite::from_image(pixel(bottom)).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    sprite
        .edit_layer(layer, |layer| layer.set_blend(mode))
        .unwrap();
    sprite.set_cel(0, layer, Cel::image(pixel(top))).unwrap();
    sprite
}

/// The second layer, which `stack` adds.
fn top(sprite: &Sprite) -> LayerId {
    sprite.layer_id_at(1).unwrap()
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

fn rendered(sprite: &Sprite) -> Rgba {
    let image = sprite.render(0, None, false).unwrap();
    image.pixel(0, 0).unwrap().try_into().unwrap()
}

fn blend(bottom: [u8; 3], top: [u8; 3], mode: BlendMode) -> [u8; 3] {
    let [r, g, b, a] = rendered(&stack(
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
fn normal_mode_replaces_the_color_when_both_are_opaque() {
    assert_eq!(blend(gray(200), gray(100), NORMAL), gray(100));
}

#[test]
fn separable_modes_match_hand_computed_values() {
    // Bottom 200 and top 100 on every channel.
    let cases = [
        (MULTIPLY, 78),     // (200*100+127)/255
        (SCREEN, 222),      // 200+100-78
        (OVERLAY, 188),     // bottom >= 128: screen(100, 2*200-255)
        (DARKEN, 100),      //
        (LIGHTEN, 200),     //
        (COLOR_DODGE, 255), // bottom + top >= 255 saturates
        (COLOR_BURN, 115),  // 255 - (55*255+50)/100
        (HARD_LIGHT, 157),  // top < 128: multiply(200, 200)
        (SOFT_LIGHT, 191),  // b - (1-2s)*b*(1-b), rounded
        (DIFFERENCE, 100),  //
        (EXCLUSION, 144),   // 200+100-2*78
    ];
    for (mode, expected) in cases {
        assert_eq!(
            blend(gray(200), gray(100), mode),
            gray(expected),
            "mode {mode:?}"
        );
    }
}

#[test]
fn color_dodge_branches() {
    assert_eq!(
        blend(gray(0), gray(200), COLOR_DODGE),
        gray(0),
        "black bottom stays black"
    );
    assert_eq!(
        blend(gray(50), gray(100), COLOR_DODGE),
        gray(82),
        "(50*255+77)/155"
    );
}

#[test]
fn color_burn_branches() {
    assert_eq!(
        blend(gray(255), gray(10), COLOR_BURN),
        gray(255),
        "white bottom stays white"
    );
    assert_eq!(
        blend(gray(100), gray(100), COLOR_BURN),
        gray(0),
        "sum <= 255 burns to black"
    );
}

#[test]
fn overlay_and_hard_light_take_the_dark_branch() {
    // Overlay with bottom < 128 multiplies: 2*top*bottom.
    assert_eq!(blend(gray(100), gray(200), OVERLAY), gray(157));
    // Hard light with top >= 128 screens: screen(100, 2*200-255).
    assert_eq!(blend(gray(100), gray(200), HARD_LIGHT), gray(188));
}

#[test]
fn modes_act_on_each_channel_separately() {
    assert_eq!(blend([200, 0, 255], [100, 255, 0], DARKEN), [100, 0, 0]);
    assert_eq!(
        blend([200, 0, 255], [100, 255, 0], LIGHTEN),
        [200, 255, 255]
    );
}

fn luma([r, g, b]: [u8; 3]) -> f64 {
    0.3 * f64::from(r) + 0.59 * f64::from(g) + 0.11 * f64::from(b)
}

fn saturation(color: [u8; 3]) -> u8 {
    color.iter().max().unwrap() - color.iter().min().unwrap()
}

#[test]
fn hsl_modes_with_a_gray_source_give_gray_at_the_right_brightness() {
    let bottom = [200, 100, 40]; // luma 123.4
    for mode in [HUE, SATURATION, COLOR] {
        let result = blend(bottom, gray(90), mode);
        if mode == SATURATION {
            assert_eq!(
                result,
                gray(123),
                "zero saturation keeps the bottom brightness"
            );
        } else {
            assert_eq!(
                result,
                gray(123),
                "mode {mode:?} keeps the bottom brightness"
            );
        }
    }
    assert_eq!(
        blend(gray(90), bottom, LUMINOSITY),
        gray(123),
        "takes the top brightness"
    );
}

#[test]
fn luminosity_keeps_the_bottom_color_with_the_top_brightness() {
    let bottom = [200, 100, 40];
    let result = blend(bottom, gray(60), LUMINOSITY);
    assert!((luma(result) - 60.0).abs() <= 1.0, "{result:?}");
    assert!(
        result[0] > result[1] && result[1] > result[2],
        "keeps the hue order {result:?}"
    );
}

#[test]
fn color_keeps_the_bottom_brightness_with_the_top_hue_and_saturation() {
    let bottom = gray(128);
    let top = [40, 80, 220];
    let result = blend(bottom, top, COLOR);
    assert!((luma(result) - 128.0).abs() <= 1.0, "{result:?}");
    assert!(
        result[2] > result[1] && result[1] > result[0],
        "takes the top hue {result:?}"
    );
}

#[test]
fn hue_and_saturation_keep_the_bottom_brightness() {
    let bottom = [200, 100, 40];
    let top = [30, 60, 200];
    for mode in [HUE, SATURATION] {
        let result = blend(bottom, top, mode);
        assert!(
            (luma(result) - luma(bottom)).abs() <= 1.5,
            "mode {mode:?}: {result:?}"
        );
    }
    let hue = blend(bottom, top, HUE);
    assert!(hue[2] > hue[0], "hue comes from the top {hue:?}");
    let saturated = blend(bottom, top, SATURATION);
    assert!(
        saturated[0] > saturated[2],
        "hue stays from the bottom {saturated:?}"
    );
    assert!(
        saturation(saturated).abs_diff(saturation(top)) <= 3,
        "{saturated:?}"
    );
}

#[test]
fn transparent_source_pixels_leave_the_bottom_unchanged_in_every_mode() {
    for mode in ALL_MODES {
        let sprite = stack([10, 20, 30, 255], [200, 100, 0, 0], mode);
        assert_eq!(rendered(&sprite), [10, 20, 30, 255], "mode {mode:?}");
    }
}

#[test]
fn half_transparent_source_mixes_with_an_opaque_bottom() {
    let sprite = stack([0, 0, 0, 255], [255, 255, 255, 128], NORMAL);
    assert_eq!(rendered(&sprite), [128, 128, 128, 255]);
}

#[test]
fn source_over_a_transparent_bottom_keeps_its_color_and_alpha() {
    let sprite = stack([0, 0, 0, 0], [255, 10, 20, 100], NORMAL);
    assert_eq!(rendered(&sprite), [255, 10, 20, 100]);
}

#[test]
fn two_half_transparent_layers_accumulate_alpha() {
    // out alpha = 128 + 128 - multiply(128, 128) = 192
    let sprite = stack([255, 0, 0, 128], [0, 0, 255, 128], NORMAL);
    let [_, _, _, alpha] = rendered(&sprite);
    assert_eq!(alpha, 192);
}

#[test]
fn layer_and_cel_opacity_multiply() {
    let mut sprite = stack([0, 0, 0, 255], [255, 255, 255, 255], NORMAL);
    set_layer_opacity(&mut sprite, 128);
    set_cel_opacity(&mut sprite, 128);
    // Combined opacity (128*128+127)/255 = 64, so 255*64/255 = 64.
    assert_eq!(rendered(&sprite), [64, 64, 64, 255]);
}

#[test]
fn zero_opacity_hides_the_layer() {
    let mut sprite = stack([1, 2, 3, 255], [255, 255, 255, 255], MULTIPLY);
    set_layer_opacity(&mut sprite, 0);
    assert_eq!(rendered(&sprite), [1, 2, 3, 255]);
    let mut sprite = stack([1, 2, 3, 255], [255, 255, 255, 255], NORMAL);
    set_cel_opacity(&mut sprite, 0);
    assert_eq!(rendered(&sprite), [1, 2, 3, 255]);
}

#[test]
fn layer_opacity_is_ignored_when_the_file_marks_it_invalid() {
    let mut sprite = stack([0, 0, 0, 255], [255, 255, 255, 255], NORMAL);
    set_layer_opacity(&mut sprite, 0);
    sprite.layer_opacity_valid = false;
    assert_eq!(rendered(&sprite), [255, 255, 255, 255]);
    let layer = sprite.layer(top(&sprite)).unwrap();
    assert_eq!(sprite.effective_layer_opacity(layer), 255);
}

#[test]
fn background_layers_ignore_blend_mode_and_layer_opacity() {
    let mut sprite = stack([200, 200, 200, 255], [100, 100, 100, 255], MULTIPLY);
    let id = top(&sprite);
    sprite
        .edit_layer(id, |layer| {
            layer.set_flag(LayerFlag::Background, true);
            layer.set_opacity(10);
        })
        .unwrap();
    let layer = sprite.layer(id).unwrap();
    assert!(layer.background());
    assert_eq!(sprite.effective_layer_opacity(layer), 255);
    assert_eq!(rendered(&sprite), [100, 100, 100, 255]);
}

#[test]
fn a_new_image_layer_uses_normal_mode_full_opacity_and_is_visible_and_editable() {
    let layer = Layer::image("Ink");
    assert_eq!(layer.name(), "Ink");
    assert_eq!((layer.blend(), layer.opacity()), (NORMAL, 255));
    assert!(layer.visible());
    assert!(layer.editable());
    assert!(!layer.background() && !layer.is_group());
}

#[test]
fn layer_group_opacity_and_blend() {
    let mut sprite = Sprite::from_image(pixel([200, 100, 50, 255])).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    sprite
        .edit_layer(group, |layer| {
            layer.set_blend(MULTIPLY);
            layer.set_opacity(128);
        })
        .unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    sprite
        .set_cel(0, child, Cel::image(pixel([128, 255, 255, 255])))
        .unwrap();

    // With header flag 2 (group_opacity_valid = true), group blend Multiply + opacity 128 apply:
    // Child inside isolated group is [128, 255, 255, 255]; Multiply against [200, 100, 50, 255]
    // gives [100, 100, 50], blended over bg at alpha 128 -> [150, 100, 50, 255].
    assert!(sprite.group_opacity_valid);
    assert_eq!(
        sprite.effective_layer_opacity(sprite.layer(group).unwrap()),
        128
    );
    assert_eq!(
        sprite.effective_layer_blend(sprite.layer(group).unwrap()),
        MULTIPLY
    );
    assert_eq!(rendered(&sprite), [150, 100, 50, 255]);

    // Without header flag 2 (group_opacity_valid = false), group opacity & blend are ignored
    // (pass-through: opacity 255, Normal), while non-group layer opacity still respects layer_opacity_valid.
    sprite.group_opacity_valid = false;
    assert_eq!(
        sprite.effective_layer_opacity(sprite.layer(group).unwrap()),
        255
    );
    assert_eq!(
        sprite.effective_layer_blend(sprite.layer(group).unwrap()),
        NORMAL
    );
    assert_eq!(rendered(&sprite), [128, 255, 255, 255]);

    // A non-group layer still uses layer_opacity_valid independently of group_opacity_valid.
    sprite
        .edit_layer(child, |layer| layer.set_opacity(128))
        .unwrap();
    assert_eq!(
        sprite.effective_layer_opacity(sprite.layer(child).unwrap()),
        128
    );
    assert_ne!(rendered(&sprite), [128, 255, 255, 255]);
}

#[test]
fn layer_group_composition_mode() {
    // 1. Pass-through group (opacity 255, Normal): child Multiply blends directly against bg below.
    let mut pass = Sprite::from_image(pixel([200, 100, 50, 255])).unwrap();
    pass.add_layer(Layer::group("Pass"), 0).unwrap();
    let pass_child = pass.add_layer(Layer::image("Mul"), 1).unwrap();
    pass.edit_layer(pass_child, |l| l.set_blend(MULTIPLY))
        .unwrap();
    pass.set_cel(0, pass_child, Cel::image(pixel([128, 255, 255, 255])))
        .unwrap();
    assert_eq!(rendered(&pass), [100, 100, 50, 255]);

    // 2. Isolated group (opacity 128 < 255, Normal): child Multiply composites onto empty transparent
    // group scratch buffer first (black [0,0,0,0] backdrop -> [0,0,0,255], NOT multiplied with bg),
    // then group blends onto bg [200, 100, 50, 255] at alpha 128 -> [100, 50, 25, 255].
    let mut iso = Sprite::from_image(pixel([200, 100, 50, 255])).unwrap();
    let iso_g = iso.add_layer(Layer::group("Iso"), 0).unwrap();
    iso.edit_layer(iso_g, |l| l.set_opacity(128)).unwrap();
    let iso_child = iso.add_layer(Layer::image("Mul"), 1).unwrap();
    iso.edit_layer(iso_child, |l| l.set_blend(MULTIPLY))
        .unwrap();
    iso.set_cel(0, iso_child, Cel::image(pixel([128, 255, 255, 255])))
        .unwrap();
    assert_eq!(rendered(&iso), [100, 50, 25, 255]);

    // 2b. Two opaque children inside an isolated opacity-128 group: top child completely covers
    // bottom child inside the group buffer before group opacity applies over bg (zero red bleed).
    let mut occlude = Sprite::from_image(pixel([0, 0, 200, 255])).unwrap();
    let og = occlude.add_layer(Layer::group("IsoOcclude"), 0).unwrap();
    occlude.edit_layer(og, |l| l.set_opacity(128)).unwrap();
    let oa = occlude.add_layer(Layer::image("Red"), 1).unwrap();
    occlude
        .set_cel(0, oa, Cel::image(pixel([200, 0, 0, 255])))
        .unwrap();
    let ob = occlude.add_layer(Layer::image("Green"), 1).unwrap();
    occlude
        .set_cel(0, ob, Cel::image(pixel([0, 200, 0, 255])))
        .unwrap();
    assert_eq!(rendered(&occlude), [0, 100, 100, 255]);

    // 3. Isolated group with two children + non-Normal group blend: inner Multiply mixes child_b
    // onto child_a inside the group buffer ([100, 100, 50, 255]), then group Screen blends onto
    // root bg ([128, 0, 0, 255]): screen(128, 100) = 128+100-50 = 178.
    let mut two = Sprite::from_image(pixel([128, 0, 0, 255])).unwrap();
    let g = two.add_layer(Layer::group("IsoScreen"), 0).unwrap();
    two.edit_layer(g, |l| l.set_blend(SCREEN)).unwrap();
    let ca = two.add_layer(Layer::image("Base"), 1).unwrap();
    two.set_cel(0, ca, Cel::image(pixel([200, 100, 50, 255])))
        .unwrap();
    // Nested pass-through group inside isolated group still shares IsoScreen's buffer.
    two.add_layer(Layer::group("InnerPass"), 1).unwrap();
    let cb = two.add_layer(Layer::image("Mul"), 2).unwrap();
    two.edit_layer(cb, |l| l.set_blend(MULTIPLY)).unwrap();
    two.set_cel(0, cb, Cel::image(pixel([128, 255, 255, 255])))
        .unwrap();
    assert_eq!(rendered(&two), [178, 100, 50, 255]);

    // Selecting only child cb renders cb in isolation without ca or group Screen
    // (Multiply over transparent [0, 0, 0, 0] gives [0, 0, 0, 255]).
    assert_eq!(
        two.render(0, Some(cb), false).unwrap().pixel(0, 0).unwrap(),
        &[0, 0, 0, 255]
    );
    // Selecting the group renders the group subtree into an empty canvas ([100, 100, 50, 255]).
    assert_eq!(
        two.render(0, Some(g), false).unwrap().pixel(0, 0).unwrap(),
        &[100, 100, 50, 255]
    );
}
