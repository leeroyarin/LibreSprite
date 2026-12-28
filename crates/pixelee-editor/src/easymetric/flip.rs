// SPDX-License-Identifier: GPL-2.0-only

//! Flipping one face of an object within its rect on Base, Texture and Depth.

use pixelee_codecs::Result;
use pixelee_core::{Cel, CelData, Image, Rect, Sprite};
use pixelee_model3d::Face;

use super::lookup::object_layers;
use super::sheets::object_rects;

/// Undo label of a horizontal [`crate::Session::flip_surface_face`].
pub const FLIP_H_LABEL: &str = "Flip Easymetric Face Horizontally";
/// Undo label of a vertical [`crate::Session::flip_surface_face`].
pub const FLIP_V_LABEL: &str = "Flip Easymetric Face Vertically";

/// Mirrors `face` of the object `key` within its rect on `frame`, on each of its sheets with a
/// pixel cel there. A cel that does not cover the rect is first grown to the canvas, keeping its
/// pixels in place. A linked cel changes its source frame.
pub(crate) fn flip_face(
    sprite: &mut Sprite,
    key: &str,
    face: Face,
    horizontal: bool,
    frame: u16,
) -> Result<()> {
    let rect = object_rects(sprite, key)[face.index()];
    if rect.w == 0 || rect.h == 0 {
        return Ok(());
    }
    let layers = object_layers(sprite, key);
    for layer in [layers.base, layers.texture, layers.depth]
        .into_iter()
        .flatten()
    {
        let Some(source) = sprite.cel_source_frame(frame, layer) else {
            continue;
        };
        let Some(cel) = sprite.cel(source, layer) else {
            continue;
        };
        let CelData::Pixels(image) = &cel.data else {
            continue;
        };
        let (mut image, mut x, mut y) = (image.clone(), i32::from(cel.x), i32::from(cel.y));
        let covers = rect.x >= x
            && rect.y >= y
            && rect.x + i32::from(rect.w) <= x + i32::from(image.width())
            && rect.y + i32::from(rect.h) <= y + i32::from(image.height());
        if !covers {
            let mut grown = Image::blank(sprite.width, sprite.height, image.depth(), 0)?;
            grown.blit(&image, x, y)?;
            (image, x, y) = (grown, 0, 0);
        }
        mirror(&mut image, rect_in(rect, x, y), horizontal);
        let cel = Cel {
            x: x as i16,
            y: y as i16,
            data: CelData::Pixels(image),
            ..cel.clone()
        };
        sprite.set_cel(source, layer, cel)?;
    }
    Ok(())
}

/// `rect` in the coordinates of an image placed at (`x`, `y`).
fn rect_in(rect: Rect, x: i32, y: i32) -> Rect {
    Rect {
        x: rect.x - x,
        y: rect.y - y,
        ..rect
    }
}

/// Reverses the columns or rows of `rect`, which lies inside `image`.
fn mirror(image: &mut Image, rect: Rect, horizontal: bool) {
    let (w, h) = (i32::from(rect.w), i32::from(rect.h));
    let pairs: Vec<((i32, i32), (i32, i32))> = if horizontal {
        (0..h)
            .flat_map(|v| (0..w / 2).map(move |u| ((u, v), (w - 1 - u, v))))
            .collect()
    } else {
        (0..h / 2)
            .flat_map(|v| (0..w).map(move |u| ((u, v), (u, h - 1 - v))))
            .collect()
    };
    let at = |(u, v): (i32, i32)| ((rect.x + u) as u16, (rect.y + v) as u16);
    for (first, second) in pairs {
        let (a, b) = (at(first), at(second));
        let (Some(pa), Some(pb)) = (image.pixel(a.0, a.1), image.pixel(b.0, b.1)) else {
            continue;
        };
        let (pa, pb) = (pa.to_vec(), pb.to_vec());
        image.set_pixel(a.0, a.1, &pb);
        image.set_pixel(b.0, b.1, &pa);
    }
}
