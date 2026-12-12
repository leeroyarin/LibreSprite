//! RotSprite with the aseprite2 changes (O03): sub-pixel corners, adaptive
//! scaling, reused scratch buffers and block-centre downsampling.

use pixelee_core::rotate::{
    Bitmap, rotsprite_bitmap, rotsprite_bitmap_subpixel, rotsprite_image, rotsprite_image_subpixel,
    scale_image,
};
use pixelee_core::{Depth, Image, Rect, Rgba};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const SENTINEL: Rgba = [1, 2, 3, 255];

fn rgba(width: u16, pixels: &[Rgba]) -> Image {
    let height = (pixels.len() / usize::from(width)) as u16;
    Image::from_bytes(width, height, Depth::Rgba, pixels.concat()).unwrap()
}

fn filled(width: u16, height: u16, color: Rgba) -> Image {
    rgba(
        width,
        &vec![color; usize::from(width) * usize::from(height)],
    )
}

fn pixels(image: &Image) -> Vec<Rgba> {
    image
        .to_bytes()
        .chunks(4)
        .map(|pixel| pixel.try_into().unwrap())
        .collect()
}

fn at(image: &Image, x: u16, y: u16) -> Rgba {
    image.pixel(x, y).unwrap().try_into().unwrap()
}

/// A source with distinct colours and a few runs, so Scale2x has work.
fn sample(width: u16, height: u16) -> Image {
    let colors = [RED, GREEN, BLUE, WHITE];
    let pixels: Vec<Rgba> = (0..u32::from(width) * u32::from(height))
        .map(|index| colors[((index * 7 + index / 3) % 4) as usize])
        .collect();
    rgba(width, &pixels)
}

/// The corners of a `w` by `h` box turned `degrees` clockwise about
/// (`cx`, `cy`), in top-left, top-right, bottom-right, bottom-left order.
fn turned(w: f64, h: f64, cx: f64, cy: f64, degrees: f64) -> [(f64, f64); 4] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(dx, dy)| {
        let (dx, dy) = (dx / 2.0, dy / 2.0);
        (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
    })
}

fn render(size: (u16, u16), src: &Image, corners: [(f64, f64); 4]) -> Image {
    let mut dst = filled(size.0, size.1, CLEAR);
    rotsprite_image_subpixel(&mut dst, src, None, corners, 0, 0).unwrap();
    dst
}

#[test]
fn rotsprite_integer_entry_matches_fractional_entry() {
    let src = sample(5, 4);
    let cases = [
        [(0, 0), (5, 0), (5, 4), (0, 4)],
        [(1, 2), (9, 2), (9, 8), (1, 8)],
        [(4, 0), (8, 4), (4, 8), (0, 4)],
        [(10, 1), (10, 6), (2, 6), (2, 1)],
        [(3, 3), (3, 3), (3, 3), (3, 3)],
    ];
    for corners in cases {
        let mut whole = filled(12, 10, SENTINEL);
        let mut fractional = whole.clone();
        rotsprite_image(&mut whole, &src, None, corners, 0, 0).unwrap();
        let as_f64 = corners.map(|(x, y)| (f64::from(x), f64::from(y)));
        rotsprite_image_subpixel(&mut fractional, &src, None, as_f64, 0, 0).unwrap();
        assert_eq!(pixels(&whole), pixels(&fractional), "{corners:?}");
    }
    let mut mask_src = Bitmap::new(3, 2);
    for (x, y) in [(0, 0), (1, 0), (2, 0), (1, 1)] {
        mask_src.set(x, y, true);
    }
    let mut whole = Bitmap::new(8, 8);
    let mut fractional = Bitmap::new(8, 8);
    rotsprite_bitmap(&mut whole, &mask_src, [(1, 1), (7, 1), (7, 5), (1, 5)]).unwrap();
    rotsprite_bitmap_subpixel(
        &mut fractional,
        &mask_src,
        [(1.0, 1.0), (7.0, 1.0), (7.0, 5.0), (1.0, 5.0)],
    )
    .unwrap();
    assert_eq!(whole, fractional);
    assert!(whole.get(1, 1), "the mask is drawn");
}

#[test]
fn rotsprite_subpixel_corners_use_floor_to_ceil_bounds() {
    let src = filled(4, 4, RED);
    let corners = turned(4.0, 4.0, 6.3, 5.6, 30.0);
    let mut dst = filled(14, 12, SENTINEL);
    rotsprite_image_subpixel(&mut dst, &src, None, corners, 0, 0).unwrap();
    let xs = corners.map(|c| c.0);
    let ys = corners.map(|c| c.1);
    let left = xs.iter().copied().fold(f64::INFINITY, f64::min).floor() as u16;
    let right = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max).ceil() as u16;
    let top = ys.iter().copied().fold(f64::INFINITY, f64::min).floor() as u16;
    let bottom = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max).ceil() as u16;
    for y in 0..12 {
        for x in 0..14 {
            let inside = (left..right).contains(&x) && (top..bottom).contains(&y);
            let pixel = at(&dst, x, y);
            if !inside {
                assert_eq!(pixel, SENTINEL, "({x}, {y}) is outside the hull");
            } else {
                assert!(pixel == SENTINEL || pixel == RED, "({x}, {y}) {pixel:?}");
            }
        }
    }
    assert!(pixels(&dst).contains(&RED));

    // Half a pixel moves the result; it is not truncated to whole pixels.
    let src = sample(6, 6);
    let base = render((16, 16), &src, turned(6.0, 6.0, 8.0, 8.0, 20.0));
    let moved = render((16, 16), &src, turned(6.0, 6.0, 8.5, 8.0, 20.0));
    assert_ne!(pixels(&base), pixels(&moved));
}

#[test]
fn rotsprite_subpixel_edges_cover_pixel_centres() {
    // From x = 0.6 to 2.6 the box covers the centres of columns 1 and 2
    // only, so corners are rounded, not truncated, in the scaled-up space,
    // and the hull reaches the ceiling of the right edge.
    let src = filled(2, 1, RED);
    let dst = render(
        (4, 1),
        &src,
        [(0.6, 0.0), (2.6, 0.0), (2.6, 1.0), (0.6, 1.0)],
    );
    assert_eq!(pixels(&dst), [CLEAR, RED, RED, CLEAR]);
    let src = filled(1, 2, RED);
    let dst = render(
        (1, 4),
        &src,
        [(0.0, 0.6), (1.0, 0.6), (1.0, 2.6), (0.0, 2.6)],
    );
    assert_eq!(pixels(&dst), [CLEAR, RED, RED, CLEAR]);
}

#[test]
fn rotsprite_bitmaps_keep_the_nearest_downsample() {
    // From x = 0.25 to 3 every column centre is covered. Images sample the
    // centre of each block and fill all three columns; bitmaps keep
    // LibreSprite's nearest scale-down, which samples the left edge of the
    // first block and leaves column 0 empty.
    let corners = [(0.25, 0.0), (3.0, 0.0), (3.0, 1.0), (0.25, 1.0)];
    let mut src = Bitmap::new(1, 1);
    src.set(0, 0, true);
    let mut dst = Bitmap::new(3, 1);
    rotsprite_bitmap_subpixel(&mut dst, &src, corners).unwrap();
    assert_eq!(
        [dst.get(0, 0), dst.get(1, 0), dst.get(2, 0)],
        [false, true, true]
    );
    let src = Image::from_bytes(1, 1, Depth::Indexed, vec![4]).unwrap();
    let mut dst = Image::from_bytes(3, 1, Depth::Indexed, vec![0; 3]).unwrap();
    rotsprite_image_subpixel(&mut dst, &src, None, corners, 0, 0).unwrap();
    assert_eq!(dst.to_bytes(), [4, 4, 4]);
}

#[test]
fn rotsprite_rounded_fourth_corner_preserves_a_parallelogram() {
    let src = sample(5, 5);
    let corners = turned(5.0, 5.0, 7.0, 7.0, 25.0);
    let expected = render((14, 14), &src, corners);
    // The bottom-left corner is ignored: it follows from the other three.
    for (dx, dy) in [(0.3, -0.2), (-1.4, 0.0), (0.0, 0.9)] {
        let mut skewed = corners;
        skewed[3] = (corners[3].0 + dx, corners[3].1 + dy);
        // Keep the hull the same, so only the shape could differ.
        let mut dst = filled(14, 14, CLEAR);
        rotsprite_image_subpixel(&mut dst, &src, None, skewed, 0, 0).unwrap();
        let hull = |c: [(f64, f64); 4]| {
            let xs = c.map(|p| p.0);
            let ys = c.map(|p| p.1);
            (
                xs.iter().copied().fold(f64::INFINITY, f64::min).floor(),
                ys.iter().copied().fold(f64::INFINITY, f64::min).floor(),
            )
        };
        if hull(skewed) == hull(corners) {
            assert_eq!(pixels(&dst), pixels(&expected), "skew ({dx}, {dy})");
        }
    }
    let mut skewed = corners;
    skewed[3] = (corners[3].0 + 0.3, corners[3].1 - 0.2);
    let mut dst = filled(14, 14, CLEAR);
    rotsprite_image_subpixel(&mut dst, &src, None, skewed, 0, 0).unwrap();
    assert_eq!(pixels(&dst), pixels(&expected));
}

#[test]
fn rotsprite_refuses_non_finite_corners() {
    let src = filled(2, 2, RED);
    let mut dst = filled(4, 4, SENTINEL);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let corners = [(0.0, 0.0), (bad, 0.0), (2.0, 2.0), (0.0, 2.0)];
        assert!(rotsprite_image_subpixel(&mut dst, &src, None, corners, 0, 0).is_err());
    }
    assert_eq!(pixels(&dst), vec![SENTINEL; 16]);
}

#[test]
fn rotsprite_scratch_reuse_is_thread_local() {
    let inputs = [
        (
            sample(40, 30),
            (64, 64),
            turned(40.0, 30.0, 32.0, 32.0, 33.0),
        ),
        (sample(5, 4), (10, 10), turned(5.0, 4.0, 5.0, 5.0, 12.0)),
        (sample(9, 13), (24, 24), turned(9.0, 13.0, 12.0, 12.0, 71.5)),
        (
            sample(600, 2),
            (640, 40),
            turned(600.0, 2.0, 320.0, 20.0, 2.0),
        ),
    ];
    // Each input on a fresh thread starts from empty scratch buffers.
    let fresh: Vec<Vec<Rgba>> = inputs
        .iter()
        .map(|(src, size, corners)| {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| pixels(&render(*size, src, *corners)))
                    .join()
                    .unwrap()
            })
        })
        .collect();
    // Successive sizes on one thread reuse the buffers.
    for order in [[0, 1, 2, 3], [3, 1, 0, 2], [1, 1, 0, 0]] {
        for index in order {
            let (src, size, corners) = &inputs[index];
            assert_eq!(
                pixels(&render(*size, src, *corners)),
                fresh[index],
                "input {index}"
            );
        }
    }
    // Parallel renders do not share buffers.
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|worker| {
                let inputs = &inputs;
                let fresh = &fresh;
                scope.spawn(move || {
                    for round in 0..3 {
                        let index = (worker + round) % inputs.len();
                        let (src, size, corners) = &inputs[index];
                        assert_eq!(pixels(&render(*size, src, *corners)), fresh[index]);
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

#[test]
fn rotsprite_indexed_and_bitmap_paths_composite_like_their_rules() {
    // Indexed: the mask index is skipped, other indexes are copied over
    // whatever the destination holds.
    let src = Image::from_bytes(2, 2, Depth::Indexed, vec![0, 3, 4, 5]).unwrap();
    let mut dst = Image::from_bytes(3, 2, Depth::Indexed, vec![9, 9, 9, 9, 9, 9]).unwrap();
    rotsprite_image(&mut dst, &src, None, [(1, 0), (3, 0), (3, 2), (1, 2)], 0, 0).unwrap();
    assert_eq!(dst.to_bytes(), [9, 9, 3, 9, 4, 5]);

    // With a selection mask, unselected source pixels are left out.
    let mut selection = Bitmap::new(2, 2);
    selection.set(1, 1, true);
    let mut dst = Image::from_bytes(2, 2, Depth::Indexed, vec![9; 4]).unwrap();
    rotsprite_image(
        &mut dst,
        &src,
        Some(&selection),
        [(0, 0), (2, 0), (2, 2), (0, 2)],
        0,
        0,
    )
    .unwrap();
    assert_eq!(dst.to_bytes(), [9, 9, 9, 5]);

    // Bitmaps keep LibreSprite's path: set pixels are copied and pixels
    // already set stay set.
    let mut src = Bitmap::new(2, 2);
    src.set(0, 0, true);
    let mut dst = Bitmap::new(3, 2);
    dst.set(2, 1, true);
    rotsprite_bitmap(&mut dst, &src, [(0, 0), (2, 0), (2, 2), (0, 2)]).unwrap();
    assert!(dst.get(0, 0));
    assert!(!dst.get(1, 0) && !dst.get(0, 1) && !dst.get(1, 1));
    assert!(dst.get(2, 1));
}

#[test]
fn rotsprite_span_fill_handles_degenerate_destinations() {
    // A collapsed parallelogram draws nothing.
    let src = sample(3, 3);
    for corners in [
        [(2, 2), (2, 2), (2, 2), (2, 2)],
        [(0, 1), (4, 1), (4, 1), (0, 1)],
        [(1, 0), (1, 0), (1, 4), (1, 4)],
    ] {
        let mut dst = filled(5, 5, SENTINEL);
        rotsprite_image(&mut dst, &src, None, corners, 0, 0).unwrap();
        assert_eq!(pixels(&dst), vec![SENTINEL; 25], "{corners:?}");
    }
    // An empty source draws nothing.
    let mut dst = Bitmap::new(3, 3);
    rotsprite_bitmap(
        &mut dst,
        &Bitmap::new(0, 0),
        [(0, 0), (3, 0), (3, 3), (0, 3)],
    )
    .unwrap();
    assert_eq!(dst, Bitmap::new(3, 3));

    // One destination pixel takes the source's centre pixel.
    let src = rgba(
        3,
        &[
            RED,
            GREEN,
            BLUE,
            WHITE,
            [9, 8, 7, 255],
            RED,
            GREEN,
            BLUE,
            WHITE,
        ],
    );
    let mut dst = filled(1, 1, CLEAR);
    rotsprite_image(&mut dst, &src, None, [(0, 0), (1, 0), (1, 1), (0, 1)], 0, 0).unwrap();
    assert_eq!(pixels(&dst), [[9, 8, 7, 255]]);
    // The nearest scaler handles a one-pixel destination too.
    let mut one = filled(1, 1, CLEAR);
    scale_image(
        &mut one,
        &src,
        Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        },
        Rect {
            x: 0,
            y: 0,
            w: 3,
            h: 3,
        },
        0,
    );
    assert_eq!(pixels(&one), [RED]);

    // Each byte layout composites by its rules: over an empty pixel the
    // source is written as it is, over another pixel it blends, and pixels
    // with no alpha are skipped.
    let half = [255, 0, 0, 128];
    let src = rgba(3, &[half, half, CLEAR]);
    let mut dst = rgba(3, &[CLEAR, GREEN, GREEN]);
    rotsprite_image(&mut dst, &src, None, [(0, 0), (3, 0), (3, 1), (0, 1)], 0, 0).unwrap();
    let blended = at(&dst, 1, 0);
    assert_eq!(at(&dst, 0, 0), half);
    assert!(
        blended[0] > 100 && blended[1] > 100 && blended[3] == 255,
        "{blended:?}"
    );
    assert_eq!(at(&dst, 2, 0), GREEN);

    let src = Image::from_bytes(3, 1, Depth::Grayscale, vec![200, 128, 200, 128, 50, 0]).unwrap();
    let mut dst = Image::from_bytes(3, 1, Depth::Grayscale, vec![0, 0, 10, 255, 10, 255]).unwrap();
    rotsprite_image(&mut dst, &src, None, [(0, 0), (3, 0), (3, 1), (0, 1)], 0, 0).unwrap();
    let bytes = dst.to_bytes();
    assert_eq!(&bytes[..2], [200, 128]);
    assert!(
        bytes[2] > 10 && bytes[2] < 200 && bytes[3] == 255,
        "{bytes:?}"
    );
    assert_eq!(&bytes[4..], [10, 255]);
}

#[test]
fn rotsprite_diagonal_preserves_palette_and_symmetry() {
    const EDGE: Rgba = [20, 40, 200, 255];
    const FILL: Rgba = [240, 200, 40, 255];
    let mut pixels_12 = Vec::new();
    for y in 0..12 {
        for x in 0..12 {
            let edge = x == 0 || y == 0 || x == 11 || y == 11;
            pixels_12.push(if edge { EDGE } else { FILL });
        }
    }
    let src = rgba(12, &pixels_12);
    let dst = render((20, 20), &src, turned(12.0, 12.0, 10.0, 10.0, 45.0));
    let got = pixels(&dst);
    let occupied = got.iter().filter(|p| p[3] != 0).count();
    assert!((120..=170).contains(&occupied), "{occupied} pixels");
    assert!(
        got.iter().all(|p| [CLEAR, EDGE, FILL].contains(p)),
        "palette"
    );
    let mut difference = 0;
    for y in 0..20 {
        for x in 0..20 {
            if at(&dst, x, y) != at(&dst, 19 - x, y) {
                difference += 1;
            }
        }
    }
    assert!(difference <= 32, "symmetry difference {difference}");

    // A larger render takes the adaptive path; no timing is asserted.
    let big = sample(256, 256);
    let start = std::time::Instant::now();
    let out = render((380, 380), &big, turned(256.0, 256.0, 190.0, 190.0, 37.0));
    eprintln!("256x256 at 37 degrees: {:?}", start.elapsed());
    assert!(pixels(&out).iter().any(|p| p[3] != 0));
}
