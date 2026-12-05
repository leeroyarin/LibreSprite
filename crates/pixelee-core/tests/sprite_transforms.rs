// SPDX-License-Identifier: GPL-2.0-only
//! `Sprite::scale` and `Sprite::crop`, checked through the rendered frame.
//! A failed transform must leave the sprite unchanged.

use pixelee_core::{Depth, Error, Image, Rect, Sprite};

/// A sprite whose only cel has a distinct opaque color in every pixel.
fn numbered(width: u16, height: u16) -> Sprite {
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    for y in 0..height {
        for x in 0..width {
            image.set_pixel(x, y, &[x as u8, y as u8, 200, 255]);
        }
    }
    Sprite::from_image(image).unwrap()
}

fn render(sprite: &Sprite) -> Image {
    sprite.render(0, None, false).unwrap()
}

fn color(image: &Image, x: u16, y: u16) -> [u8; 4] {
    image.pixel(x, y).unwrap().try_into().unwrap()
}

#[test]
fn scaling_up_repeats_each_pixel() {
    let mut sprite = numbered(3, 2);
    sprite.scale(2.0).unwrap();
    let image = render(&sprite);
    assert_eq!((image.width(), image.height()), (6, 4));
    for y in 0..4 {
        for x in 0..6 {
            assert_eq!(
                color(&image, x, y),
                [(x / 2) as u8, (y / 2) as u8, 200, 255]
            );
        }
    }
}

#[test]
fn scaling_down_rounds_sizes_down_to_at_least_one_pixel() {
    let mut sprite = numbered(5, 3);
    sprite.scale(0.5).unwrap();
    let image = render(&sprite);
    assert_eq!((image.width(), image.height()), (2, 1));
    assert_eq!(color(&image, 0, 0), [0, 0, 200, 255]);
    assert_eq!(color(&image, 1, 0), [2, 0, 200, 255]);

    let mut tiny = numbered(5, 3);
    tiny.scale(0.001).unwrap();
    let image = render(&tiny);
    assert_eq!((image.width(), image.height()), (1, 1));
}

#[test]
fn invalid_scale_factors_are_rejected_without_changes() {
    for factor in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut sprite = numbered(4, 4);
        let result = sprite.scale(factor);
        assert!(matches!(result, Err(Error::Invalid(_))), "factor {factor}");
        assert_eq!(sprite, numbered(4, 4));
    }
}

#[test]
fn scaling_past_the_size_limit_is_rejected_without_changes() {
    let mut sprite = numbered(16, 16);
    assert!(matches!(sprite.scale(2000.0), Err(Error::ImageTooLarge)));
    assert_eq!(sprite, numbered(16, 16));
}

#[test]
fn scaling_a_cel_past_the_coordinate_range_is_rejected_without_changes() {
    let mut sprite = numbered(4, 4);
    // Cropping from far to the left places the cel at x = 30,000.
    sprite
        .crop(Rect {
            x: -30_000,
            y: 0,
            w: 4,
            h: 4,
        })
        .unwrap();
    let before = sprite.clone();
    assert!(matches!(sprite.scale(2.0), Err(Error::Invalid(_))));
    assert_eq!(sprite, before);
}

#[test]
fn cropping_keeps_the_pixels_inside_the_area() {
    let mut sprite = numbered(6, 5);
    sprite
        .crop(Rect {
            x: 2,
            y: 1,
            w: 3,
            h: 2,
        })
        .unwrap();
    let image = render(&sprite);
    assert_eq!((image.width(), image.height()), (3, 2));
    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(color(&image, x, y), [x as u8 + 2, y as u8 + 1, 200, 255]);
        }
    }
}

#[test]
fn cropping_past_the_canvas_leaves_new_space_transparent() {
    let mut sprite = numbered(3, 3);
    sprite
        .crop(Rect {
            x: -1,
            y: -2,
            w: 5,
            h: 6,
        })
        .unwrap();
    let image = render(&sprite);
    assert_eq!((image.width(), image.height()), (5, 6));
    assert_eq!(color(&image, 0, 0), [0; 4]);
    assert_eq!(color(&image, 4, 5), [0; 4]);
    assert_eq!(color(&image, 1, 2), [0, 0, 200, 255]);
    assert_eq!(color(&image, 3, 4), [2, 2, 200, 255]);
}

#[test]
fn cropping_and_restoring_the_area_keeps_every_pixel() {
    let mut sprite = numbered(6, 5);
    let area = Rect {
        x: 3,
        y: 2,
        w: 2,
        h: 2,
    };
    sprite.crop(area).unwrap();
    sprite
        .crop(Rect {
            x: -3,
            y: -2,
            w: 6,
            h: 5,
        })
        .unwrap();
    assert_eq!(render(&sprite), render(&numbered(6, 5)));
}

#[test]
fn invalid_crops_are_rejected_without_changes() {
    let cases = [
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 3,
        },
        Rect {
            x: 0,
            y: 0,
            w: 3,
            h: 0,
        },
        Rect {
            x: 40_000,
            y: 0,
            w: 3,
            h: 3,
        },
        Rect {
            x: 0,
            y: -40_000,
            w: 3,
            h: 3,
        },
        Rect {
            x: i32::MIN,
            y: 0,
            w: 3,
            h: 3,
        },
    ];
    for area in cases {
        let mut sprite = numbered(3, 3);
        assert!(sprite.crop(area).is_err(), "{area:?}");
        assert_eq!(sprite, numbered(3, 3));
    }
}
