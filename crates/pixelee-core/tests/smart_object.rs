// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object layer kind and transform maths (O02). Expected values are
//! worked from SO-2 in docs/migration/import-own.md and the decisions in
//! the O02 task record. Expected images are built here pixel by pixel,
//! independently of the rotate module.

use pixelee_core::smart_object::{
    FrameTransform, Quality, Rendered, SmartObject, TimelineMapping, Transform, render_transformed,
    snap_affine, transformed_bounds,
};
use pixelee_core::{Depth, Image, Layer, LayerFlag, Rect, Sprite};

/// A `w`×`h` RGBA image whose pixels all differ, with an optional
/// transparent margin column on the right.
fn source(w: u16, h: u16) -> Image {
    let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
    for y in 0..h {
        for x in 0..w {
            let pixel = [(x * 7 + 1) as u8, (y * 11 + 2) as u8, (x + y) as u8, 255];
            image.set_pixel(x, y, &pixel);
        }
    }
    image
}

/// An image from a pixel function.
fn build(w: u16, h: u16, pixel: impl Fn(u16, u16) -> Vec<u8>) -> Image {
    let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
    for y in 0..h {
        for x in 0..w {
            image.set_pixel(x, y, &pixel(x, y));
        }
    }
    image
}

fn at(image: &Image, x: u16, y: u16) -> Vec<u8> {
    image.pixel(x, y).unwrap().to_vec()
}

fn mirror(image: &Image, h: bool, v: bool) -> Image {
    let (w, ht) = (image.width(), image.height());
    build(w, ht, |x, y| {
        let sx = if h { w - 1 - x } else { x };
        let sy = if v { ht - 1 - y } else { y };
        at(image, sx, sy)
    })
}

fn nearest(image: &Image, w: u16, h: u16) -> Image {
    let (sw, sh) = (u32::from(image.width()), u32::from(image.height()));
    build(w, h, |x, y| {
        at(
            image,
            (u32::from(x) * sw / u32::from(w)) as u16,
            (u32::from(y) * sh / u32::from(h)) as u16,
        )
    })
}

/// `image` turned clockwise by `quarters` quarter turns.
fn turned(image: &Image, quarters: u8) -> Image {
    let (w, h) = (image.width(), image.height());
    match quarters % 4 {
        0 => image.clone(),
        1 => build(h, w, |x, y| at(image, y, h - 1 - x)),
        2 => build(w, h, |x, y| at(image, w - 1 - x, h - 1 - y)),
        _ => build(h, w, |x, y| at(image, w - 1 - y, x)),
    }
}

fn transform(position: (f64, f64), scale: (f64, f64), angle: f64) -> Transform {
    Transform {
        frame: FrameTransform {
            position,
            scale,
            angle,
            ..FrameTransform::default()
        },
        ..Transform::default()
    }
}

fn render(image: &Image, transform: &Transform) -> Rendered {
    render_transformed(image, transform, Quality::RotSprite, 0)
        .unwrap()
        .unwrap()
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn placed(rendered: &Rendered) -> Rect {
    rect(
        rendered.x,
        rendered.y,
        rendered.image.width(),
        rendered.image.height(),
    )
}

#[test]
fn smart_object_kind_has_expected_defaults() {
    let data = SmartObject::new("art/walk.aseprite");
    let layer = Layer::smart_object("Walk", data.clone());
    assert!(layer.is_smart_object());
    assert!(!layer.is_group());
    assert!(layer.flags().contains(LayerFlag::SmartObject));
    assert!(layer.visible() && layer.editable());
    assert_eq!(LayerFlag::SmartObject as u16, 0x80);
    let so = layer.smart_object_data().unwrap();
    assert_eq!(so, &data);
    assert_eq!(so.filepath(), "art/walk.aseprite");
    let t = so.transform();
    assert_eq!(t.frame.position, (0.0, 0.0));
    assert_eq!(t.frame.scale, (1.0, 1.0));
    assert_eq!(t.frame.angle, 0.0);
    assert!(!t.frame.flip_h && !t.frame.flip_v);
    assert_eq!(t.pivot, (0.5, 0.5));
    assert_eq!(so.mapping(), TimelineMapping::Loop);
    assert!(so.frame_overrides().is_empty());
    assert_eq!(so.frame_transform(4), t);
    assert_eq!(so.animation_states(), "");
    assert!(!so.had_cels());

    // An ordinary image layer is not one, and the kind survives the sprite.
    assert!(!Layer::image("Plain").is_smart_object());
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let id = sprite.add_layer(layer, 0).unwrap();
    let stored = sprite.layer(id).unwrap();
    assert_eq!(stored.smart_object_data(), Some(&data));
}

#[test]
fn smart_object_affine_values_snap_near_integers() {
    for (value, snapped) in [
        (0.0, 0.0),
        (5e-10, 0.0),
        (-5e-10, 0.0),
        (1.0 + 5e-10, 1.0),
        (-3.0 - 9e-10, -3.0),
        (41.999_999_999_5, 42.0),
        (1e-8, 1e-8),
        (1.0 + 2e-9, 1.0 + 2e-9),
        (-2.5, -2.5),
    ] {
        let result = snap_affine(value);
        assert_eq!(result, snapped, "{value}");
        if snapped == 0.0 {
            assert!(result.is_sign_positive(), "{value} snaps to +0");
        }
    }

    // Stored values are snapped; non-finite ones are refused.
    let mut so = SmartObject::new("a.aseprite");
    let mut t = transform((3.000_000_000_2, -0.000_000_000_4), (2.0, 0.5), 90.0);
    t.pivot = (0.5, 1.0 - 1e-10);
    so.set_transform(t).unwrap();
    assert_eq!(so.transform().frame.position, (3.0, 0.0));
    assert_eq!(so.transform().pivot, (0.5, 1.0));
    let kept = so.transform();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            so.set_transform(transform((bad, 0.0), (1.0, 1.0), 0.0))
                .is_err()
        );
        let mut pivot = Transform::default();
        pivot.pivot.1 = bad;
        assert!(so.set_transform(pivot).is_err());
        let frame = FrameTransform {
            angle: bad,
            ..FrameTransform::default()
        };
        assert!(so.set_frame_override(0, Some(frame)).is_err());
    }
    assert_eq!(so.transform(), kept);
    assert!(so.frame_overrides().is_empty());
}

#[test]
fn smart_object_identity_uses_exact_pixels() {
    // A transparent margin and a half-transparent pixel must come through.
    let mut image = source(4, 3);
    image.set_pixel(3, 0, &[0, 0, 0, 0]);
    image.set_pixel(3, 1, &[0, 0, 0, 0]);
    image.set_pixel(1, 1, &[200, 100, 50, 128]);
    for (position, corner) in [
        ((2.7, -1.2), (2, -2)),
        ((-0.5, 0.0), (-1, 0)),
        ((5.0, 5.0), (5, 5)),
    ] {
        let t = transform(position, (1.0, 1.0), 0.0);
        let rendered = render(&image, &t);
        assert_eq!(rendered.image, image);
        assert_eq!((rendered.x, rendered.y), corner);
        assert_eq!(
            transformed_bounds(4, 3, &t).unwrap(),
            Some(placed(&rendered))
        );
    }
}

#[test]
fn smart_object_flips_use_signed_scale_xor() {
    let image = source(3, 2);
    for flip_h in [false, true] {
        for flip_v in [false, true] {
            for sx in [1.0, -1.0] {
                for sy in [1.0, -1.0] {
                    let mut t = transform((1.0, 1.0), (sx, sy), 0.0);
                    t.frame.flip_h = flip_h;
                    t.frame.flip_v = flip_v;
                    let rendered = render(&image, &t);
                    let expected = mirror(&image, flip_h ^ (sx < 0.0), flip_v ^ (sy < 0.0));
                    let case = format!("flip {flip_h} {flip_v} scale {sx} {sy}");
                    assert_eq!(rendered.image, expected, "{case}");
                    assert_eq!((rendered.x, rendered.y), (1, 1), "{case}");
                }
            }
        }
    }
}

#[test]
fn smart_object_scale_only_uses_nearest_top_left() {
    let image = source(3, 2);
    // Size rounds per axis; the pivot does not move the corner.
    for pivot in [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0)] {
        let mut t = transform((1.5, -0.5), (2.0, 1.5), 0.0);
        t.pivot = pivot;
        let rendered = render(&image, &t);
        assert_eq!(placed(&rendered), rect(1, -1, 6, 3), "pivot {pivot:?}");
        assert_eq!(rendered.image, nearest(&image, 6, 3));
    }
    // A negative scale flips first, then scales by its size.
    let rendered = render(&image, &transform((0.0, 0.0), (-2.0, 1.0), 0.0));
    assert_eq!(rendered.image, nearest(&mirror(&image, true, false), 6, 2));
    // Zero and tiny scales keep one pixel.
    for scale in [(0.0_f64, 0.0_f64), (0.1, 0.2), (0.0, 3.0)] {
        let rendered = render(&image, &transform((2.0, 2.0), scale, 0.0));
        let w = (3.0_f64 * scale.0).round().max(1.0) as u16;
        let h = (2.0_f64 * scale.1).round().max(1.0) as u16;
        assert_eq!(placed(&rendered), rect(2, 2, w, h), "{scale:?}");
        assert_eq!(rendered.image, nearest(&image, w, h));
    }
}

#[test]
fn smart_object_right_angles_match_exact_rotation() {
    let image = source(3, 2);
    // (angle, quarters, corner with a centred pivot at (10, 10))
    for (angle, quarters, corner) in [
        (90.0, 1, (10, 9)),
        (180.0, 2, (10, 10)),
        (270.0, 3, (10, 9)),
        (-90.0, 3, (10, 9)),
        (450.0, 1, (10, 9)),
    ] {
        let rendered = render(&image, &transform((10.0, 10.0), (1.0, 1.0), angle));
        assert_eq!(rendered.image, turned(&image, quarters), "{angle}");
        assert_eq!((rendered.x, rendered.y), corner, "{angle}");
    }
    // The pivot at the top-left corner turns the source around it.
    let mut t = transform((10.0, 10.0), (1.0, 1.0), 90.0);
    t.pivot = (0.0, 0.0);
    assert_eq!(placed(&render(&image, &t)), rect(8, 10, 2, 3));
    // Scaled: nearest scale to 6×4, then the exact turn, with no border.
    let rendered = render(&image, &transform((10.0, 10.0), (2.0, 2.0), 90.0));
    assert_eq!(rendered.image, turned(&nearest(&image, 6, 4), 1));
    assert_eq!(placed(&rendered), rect(9, 8, 4, 6));
    let rendered = render(&image, &transform((0.0, 0.0), (1.5, -1.0), 180.0));
    assert_eq!(
        rendered.image,
        turned(&nearest(&mirror(&image, false, true), 5, 2), 2)
    );
}

#[test]
fn smart_object_near_zero_angles_keep_top_left_placement() {
    let image = source(16, 16);
    let scaled = nearest(&image, 32, 32);
    // Within the right-angle tolerance of a multiple of 360 the scaled
    // object stays anchored at its top-left corner.
    for angle in [0.0, 0.0005, -0.0005, 359.9995, 360.0, -360.0004] {
        let rendered = render(&image, &transform((20.0, 20.0), (2.0, 2.0), angle));
        assert_eq!(placed(&rendered), rect(20, 20, 32, 32), "{angle}");
        assert_eq!(rendered.image, scaled, "{angle}");
    }
    // Just past it, the arbitrary-angle branch anchors at the pivot, as in
    // aseprite2 (open question 17).
    for angle in [0.002, -0.002, 359.998] {
        let bounds = placed(&render(&image, &transform((20.0, 20.0), (2.0, 2.0), angle)));
        assert_eq!((bounds.x, bounds.y), (11, 11), "{angle}");
    }
    // Near the other right angles the exact turn is used.
    for (angle, quarters) in [
        (89.9995, 1),
        (90.0005, 1),
        (179.9995, 2),
        (180.0009, 2),
        (269.9991, 3),
        (-90.0005, 3),
    ] {
        let rendered = render(&image, &transform((20.0, 20.0), (1.0, 1.0), angle));
        assert_eq!(rendered.image, turned(&image, quarters), "{angle}");
        assert_eq!(placed(&rendered), rect(20, 20, 16, 16), "{angle}");
    }
    for angle in [89.998, 90.002, 180.002, 270.002] {
        let rendered = render(&image, &transform((20.0, 20.0), (1.0, 1.0), angle));
        assert_ne!(placed(&rendered), rect(20, 20, 16, 16), "{angle}");
    }
}

#[test]
fn smart_object_arbitrary_angles_match_bounds() {
    // 45 degrees on 2×2 around its centre: corners at 1 ± √2.
    let image = source(2, 2);
    let t = transform((0.0, 0.0), (1.0, 1.0), 45.0);
    for quality in [Quality::Fast, Quality::RotSprite] {
        let rendered = render_transformed(&image, &t, quality, 0).unwrap().unwrap();
        assert_eq!(placed(&rendered), rect(-1, -1, 4, 4), "{quality:?}");
    }

    // A custom pivot, negative scale and fractional position: the hull of
    // the corners worked here.
    let image = source(5, 3);
    let mut t = transform((5.5, 3.25), (1.5, -2.0), 30.0);
    t.pivot = (0.25, 0.75);
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let (px, py) = (0.25 * 5.0, 0.75 * 3.0);
    let corners = [(0.0, 0.0), (5.0, 0.0), (5.0, 3.0), (0.0, 3.0)].map(|(x, y)| {
        let (dx, dy) = ((x - px) * 1.5, (y - py) * 2.0);
        (
            5.5 + px + dx * cos - dy * sin,
            3.25 + py + dx * sin + dy * cos,
        )
    });
    let left = corners.iter().map(|c| c.0).fold(f64::MAX, f64::min).floor();
    let top = corners.iter().map(|c| c.1).fold(f64::MAX, f64::min).floor();
    let right = corners.iter().map(|c| c.0).fold(f64::MIN, f64::max).ceil();
    let bottom = corners.iter().map(|c| c.1).fold(f64::MIN, f64::max).ceil();
    let hull = rect(
        left as i32,
        top as i32,
        (right - left) as u16,
        (bottom - top) as u16,
    );
    for quality in [Quality::Fast, Quality::RotSprite] {
        let rendered = render_transformed(&image, &t, quality, 0).unwrap().unwrap();
        assert_eq!(placed(&rendered), hull, "{quality:?}");
        assert!(
            (0..rendered.image.height()).any(|y| (0..rendered.image.width()).any(|x| at(
                &rendered.image,
                x,
                y
            )[3] != 0)),
            "{quality:?} draws pixels"
        );
    }
    assert_eq!(transformed_bounds(5, 3, &t).unwrap(), Some(hull));

    // A flipped object at the same angle covers the same hull.
    let mut flipped = t;
    flipped.frame.flip_h = true;
    assert_eq!(transformed_bounds(5, 3, &flipped).unwrap(), Some(hull));
    assert_ne!(render(&image, &flipped).image, render(&image, &t).image);
}

#[test]
fn smart_object_quality_fallback_keeps_valid_pixels() {
    // The injected RotSprite failure is a unit test in smart_object.rs.
    let image = source(4, 4);
    let t = transform((2.0, 2.0), (0.0, 0.0), 45.0);
    for quality in [Quality::Fast, Quality::RotSprite] {
        let rendered = render_transformed(&image, &t, quality, 0).unwrap().unwrap();
        assert!(rendered.image.width() >= 1 && rendered.image.height() >= 1);
        assert_eq!(
            transformed_bounds(4, 4, &t).unwrap(),
            Some(placed(&rendered))
        );
    }
    // An empty image cannot be built, so an empty source shows in the
    // bounds only.
    assert!(Image::blank(0, 0, Depth::Rgba, 0).is_err());
    assert_eq!(transformed_bounds(0, 4, &t).unwrap(), None);
    assert_eq!(
        transformed_bounds(4, 0, &Transform::default()).unwrap(),
        None
    );
}

#[test]
fn smart_object_reported_bounds_match_every_render_branch() {
    let mut transforms = vec![
        Transform::default(),
        transform((0.3, -7.9), (1.0, 1.0), 0.0),
        transform((1.0, 1.0), (-1.0, 1.0), 0.0),
        transform((1.0, 1.0), (3.0, 0.5), 0.0),
        transform((-2.5, 4.5), (-2.0, -0.25), 0.0),
        transform((4.0, 4.0), (1.0, 1.0), 90.0),
        transform((4.0, 4.0), (2.0, 3.0), 270.0),
        transform((4.5, 4.5), (-1.0, 2.0), 180.0),
        transform((3.0, 2.0), (1.0, 1.0), 17.0),
        transform((3.0, 2.0), (2.5, -0.5), -123.4),
    ];
    let mut pivoted = transform((0.0, 0.0), (1.0, 1.0), 200.0);
    pivoted.pivot = (0.0, 1.0);
    transforms.push(pivoted);
    let mut flipped = transform((1.0, 1.0), (1.0, 1.0), 90.0);
    flipped.frame.flip_v = true;
    transforms.push(flipped);
    for (w, h) in [(1, 1), (3, 2), (2, 7), (64, 1)] {
        let image = source(w, h);
        for t in &transforms {
            for quality in [Quality::Fast, Quality::RotSprite] {
                let rendered = render_transformed(&image, t, quality, 0).unwrap().unwrap();
                assert_eq!(
                    transformed_bounds(w, h, t).unwrap(),
                    Some(placed(&rendered)),
                    "{w}×{h} {t:?} {quality:?}"
                );
            }
        }
    }
    // A scale past the image size limit fails in both.
    let huge = transform((0.0, 0.0), (5000.0, 1.0), 0.0);
    assert!(transformed_bounds(64, 1, &huge).is_err());
    assert!(render_transformed(&source(64, 1), &huge, Quality::Fast, 0).is_err());
}

#[test]
fn smart_object_frame_override_falls_back_to_layer_transform() {
    let mut so = SmartObject::new("a.aseprite");
    let mut layer = transform((4.0, 5.0), (2.0, 2.0), 30.0);
    layer.pivot = (0.0, 1.0);
    so.set_transform(layer).unwrap();
    let frame = FrameTransform {
        position: (-1.0, 2.0),
        scale: (0.5, -1.0),
        angle: 90.0,
        flip_h: true,
        flip_v: false,
    };
    so.set_frame_override(2, Some(frame)).unwrap();
    assert_eq!(so.frame_override(2), Some(frame));
    assert_eq!(
        so.frame_transform(2),
        Transform {
            frame,
            pivot: (0.0, 1.0)
        }
    );
    for other in [0, 1, 3] {
        assert_eq!(so.frame_transform(other), so.transform(), "frame {other}");
    }
    // The override has no pivot of its own: it follows the layer.
    layer.pivot = (0.25, 0.25);
    so.set_transform(layer).unwrap();
    assert_eq!(so.frame_transform(2).pivot, (0.25, 0.25));
    assert_eq!(so.frame_transform(2).frame, frame);
    so.set_frame_override(2, None).unwrap();
    assert_eq!(so.frame_transform(2), so.transform());
    assert!(so.frame_overrides().is_empty());
}

#[test]
fn smart_object_transform_reset_restores_pixels() {
    let image = source(7, 5);
    let mut so = SmartObject::new("a.aseprite");
    let start = render(&image, &so.transform());
    let mut seed = 0x2545_f491_u32;
    let mut next = |range: f64| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (f64::from(seed >> 8) / f64::from(1u32 << 24) - 0.5) * range
    };
    for _ in 0..12 {
        let mut t = transform(
            (next(20.0), next(20.0)),
            (next(6.0), next(6.0)),
            next(720.0),
        );
        t.frame.flip_h = next(1.0) > 0.0;
        t.frame.flip_v = next(1.0) > 0.0;
        t.pivot = (next(1.0) + 0.5, next(1.0) + 0.5);
        so.set_transform(t).unwrap();
        let rendered = render(&image, &so.transform());
        assert_eq!(
            transformed_bounds(7, 5, &so.transform()).unwrap(),
            Some(placed(&rendered))
        );
    }
    so.set_transform(Transform::default()).unwrap();
    assert_eq!(render(&image, &so.transform()), start);
    assert_eq!(placed(&start), rect(0, 0, 7, 5));
    assert_eq!(start.image, image);
}
