// SPDX-License-Identifier: GPL-2.0-only
//! `Image` behaviour. Images store pixels in 32 x 32 tiles, so the property
//! tests compare every operation with a plain row-major buffer on sizes and
//! offsets that cross tile edges.

use pixelee_core::{Depth, Error, Image, MAX_IMAGE_BYTES, MAX_IMAGE_DIMENSION, Rect};

const DEPTHS: [Depth; 3] = [Depth::Indexed, Depth::Grayscale, Depth::Rgba];

/// A small deterministic generator, so failures reproduce from the seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn range(&mut self, low: i32, high: i32) -> i32 {
        low + self.below((high - low + 1) as u64) as i32
    }

    fn size(&mut self) -> u16 {
        1 + self.below(90) as u16
    }

    fn depth(&mut self) -> Depth {
        DEPTHS[self.below(3) as usize]
    }

    /// Bytes where about half the pixels are zero, so some tiles stay empty.
    fn bytes(&mut self, len: usize, channels: usize) -> Vec<u8> {
        let mut bytes = vec![0; len];
        for pixel in bytes.chunks_exact_mut(channels) {
            if self.below(2) == 0 {
                pixel.iter_mut().for_each(|byte| *byte = self.next() as u8);
            }
        }
        bytes
    }
}

/// The reference model: a row-major buffer.
#[derive(Clone, Debug, PartialEq)]
struct Plain {
    width: usize,
    height: usize,
    channels: usize,
    bytes: Vec<u8>,
}

impl Plain {
    fn of(image: &Image) -> Self {
        Self {
            width: image.width().into(),
            height: image.height().into(),
            channels: image.depth().channels(),
            bytes: image.to_bytes(),
        }
    }

    fn pixel(&self, x: usize, y: usize) -> &[u8] {
        let start = (y * self.width + x) * self.channels;
        &self.bytes[start..start + self.channels]
    }

    fn pixel_mut(&mut self, x: usize, y: usize) -> &mut [u8] {
        let start = (y * self.width + x) * self.channels;
        &mut self.bytes[start..start + self.channels]
    }
}

fn random_image(random: &mut Random, depth: Depth) -> (Image, Vec<u8>) {
    let (width, height) = (random.size(), random.size());
    let len = usize::from(width) * usize::from(height) * depth.channels();
    let bytes = random.bytes(len, depth.channels());
    let image = Image::from_bytes(width, height, depth, bytes.clone()).unwrap();
    (image, bytes)
}

fn is_invalid(result: Result<Image, Error>) -> bool {
    matches!(result, Err(Error::Invalid(_)))
}

fn is_too_large(result: Result<Image, Error>) -> bool {
    matches!(result, Err(Error::ImageTooLarge))
}

#[test]
fn depth_channels_match_the_bits_per_pixel() {
    assert_eq!(Depth::Indexed.channels(), 1);
    assert_eq!(Depth::Grayscale.channels(), 2);
    assert_eq!(Depth::Rgba.channels(), 4);
}

#[test]
fn dimensions_are_validated_before_any_pixels_exist() {
    assert!(is_invalid(Image::blank(0, 4, Depth::Rgba, 0)));
    assert!(is_invalid(Image::blank(4, 0, Depth::Rgba, 0)));
    assert!(is_too_large(Image::blank(
        MAX_IMAGE_DIMENSION + 1,
        1,
        Depth::Indexed,
        0
    )));
    assert!(is_too_large(Image::blank(
        1,
        MAX_IMAGE_DIMENSION + 1,
        Depth::Indexed,
        0
    )));
    // The byte limit is inclusive: 16,384 x 2,048 RGBA is exactly 128 MiB.
    let rows = (MAX_IMAGE_BYTES / (usize::from(MAX_IMAGE_DIMENSION) * 4)) as u16;
    let largest = Image::blank(MAX_IMAGE_DIMENSION, rows, Depth::Rgba, 7).unwrap();
    assert_eq!(largest.byte_len(), MAX_IMAGE_BYTES);
    assert_eq!(
        largest.pixel(MAX_IMAGE_DIMENSION - 1, rows - 1),
        Some(&[7; 4][..])
    );
    assert!(is_too_large(Image::blank(
        MAX_IMAGE_DIMENSION,
        rows + 1,
        Depth::Rgba,
        0
    )));
    // The same size fits at a smaller depth.
    assert!(Image::blank(MAX_IMAGE_DIMENSION, rows + 1, Depth::Grayscale, 0).is_ok());
}

#[test]
fn pixel_buffers_must_match_the_size_exactly() {
    for depth in DEPTHS {
        let len = 3 * 2 * depth.channels();
        assert!(Image::from_bytes(3, 2, depth, vec![1; len]).is_ok());
        assert!(is_invalid(Image::from_bytes(3, 2, depth, vec![1; len - 1])));
        assert!(is_invalid(Image::from_bytes(3, 2, depth, vec![1; len + 1])));
        let mut image = Image::blank(3, 2, depth, 9).unwrap();
        assert!(image.replace_bytes(&vec![1; len + 1]).is_err());
        assert_eq!(image, Image::blank(3, 2, depth, 9).unwrap(), "unchanged");
    }
}

#[test]
fn blank_images_report_their_fill_in_every_channel() {
    for depth in DEPTHS {
        let image = Image::blank(40, 33, depth, 5).unwrap();
        assert_eq!(
            (image.width(), image.height(), image.depth()),
            (40, 33, depth)
        );
        assert_eq!(image.byte_len(), 40 * 33 * depth.channels());
        assert_eq!(image.to_bytes(), vec![5; image.byte_len()]);
        assert_eq!(image.pixel(39, 32), Some(&vec![5; depth.channels()][..]));
    }
}

#[test]
fn pixel_access_outside_the_image_does_nothing() {
    let mut image = Image::blank(4, 3, Depth::Rgba, 0).unwrap();
    assert_eq!(image.pixel(4, 0), None);
    assert_eq!(image.pixel(0, 3), None);
    assert!(!image.set_pixel(4, 0, &[1, 2, 3, 4]));
    assert!(!image.set_pixel(0, 3, &[1, 2, 3, 4]));
    assert_eq!(image, Image::blank(4, 3, Depth::Rgba, 0).unwrap());
}

#[test]
fn set_pixel_reports_whether_the_pixel_changed() {
    let mut image = Image::blank(4, 3, Depth::Grayscale, 0).unwrap();
    assert!(!image.set_pixel(1, 1, &[1, 2, 3]), "wrong channel count");
    assert!(!image.set_pixel(1, 1, &[0, 0]), "same value");
    assert!(image.set_pixel(1, 1, &[10, 255]));
    assert!(!image.set_pixel(1, 1, &[10, 255]), "same value again");
    assert_eq!(image.pixel(1, 1), Some(&[10, 255][..]));
    assert_eq!(image.pixel(0, 1), Some(&[0, 0][..]));
}

#[test]
fn fill_pixel_sets_every_pixel_for_uniform_and_mixed_values() {
    for pixel in [[9u8, 9, 9, 9], [1, 2, 3, 4]] {
        let mut image = Image::from_bytes(35, 34, Depth::Rgba, vec![200; 35 * 34 * 4]).unwrap();
        image.fill_pixel(&pixel);
        let expected: Vec<u8> = pixel.iter().copied().cycle().take(35 * 34 * 4).collect();
        assert_eq!(image.to_bytes(), expected);
    }
}

#[test]
#[should_panic]
fn fill_pixel_rejects_a_pixel_of_the_wrong_depth() {
    Image::blank(2, 2, Depth::Rgba, 0)
        .unwrap()
        .fill_pixel(&[1, 2]);
}

#[test]
fn bytes_round_trip_through_tiles() {
    let mut random = Random(0x5eed_0001);
    for _ in 0..200 {
        let depth = random.depth();
        let (image, bytes) = random_image(&mut random, depth);
        assert_eq!(image.to_bytes(), bytes);
        let plain = Plain::of(&image);
        for _ in 0..20 {
            let x = random.below(plain.width as u64) as usize;
            let y = random.below(plain.height as u64) as usize;
            assert_eq!(image.pixel(x as u16, y as u16), Some(plain.pixel(x, y)));
        }
    }
}

#[test]
fn replace_bytes_overwrites_all_earlier_pixels() {
    let mut random = Random(0x5eed_0002);
    for _ in 0..50 {
        let depth = random.depth();
        let (mut image, _) = random_image(&mut random, depth);
        let bytes = random.bytes(image.byte_len(), depth.channels());
        image.replace_bytes(&bytes).unwrap();
        assert_eq!(image.to_bytes(), bytes);
    }
}

#[test]
fn set_pixel_sequences_match_the_reference_model() {
    let mut random = Random(0x5eed_0003);
    for _ in 0..100 {
        let depth = random.depth();
        let (mut image, _) = random_image(&mut random, depth);
        let mut plain = Plain::of(&image);
        for _ in 0..200 {
            let x = random.below(plain.width as u64 + 2) as usize;
            let y = random.below(plain.height as u64 + 2) as usize;
            let value: Vec<u8> = (0..plain.channels).map(|_| random.below(3) as u8).collect();
            let inside = x < plain.width && y < plain.height;
            let expected = inside && plain.pixel(x, y) != value;
            assert_eq!(image.set_pixel(x as u16, y as u16, &value), expected);
            if inside {
                plain.pixel_mut(x, y).copy_from_slice(&value);
            }
        }
        assert_eq!(Plain::of(&image), plain);
    }
}

#[test]
fn equality_follows_the_pixels_not_how_they_were_written() {
    let mut random = Random(0x5eed_0004);
    for _ in 0..100 {
        let depth = random.depth();
        let (image, bytes) = random_image(&mut random, depth);
        let channels = depth.channels();
        let mut painted = Image::blank(image.width(), image.height(), depth, 0).unwrap();
        for (index, pixel) in bytes.chunks_exact(channels).enumerate() {
            let x = (index % usize::from(image.width())) as u16;
            let y = (index / usize::from(image.width())) as u16;
            painted.set_pixel(x, y, pixel);
        }
        assert_eq!(painted, image);
        // A uniformly filled image equals one written byte by byte.
        let mut filled = image.clone();
        filled.fill_pixel(&vec![3; channels]);
        let written =
            Image::from_bytes(image.width(), image.height(), depth, vec![3; bytes.len()]).unwrap();
        assert_eq!(filled, written);
        assert_eq!(
            filled,
            Image::blank(image.width(), image.height(), depth, 3).unwrap()
        );
        // Any one changed pixel breaks equality.
        let x = random.below(image.width().into()) as u16;
        let y = random.below(image.height().into()) as u16;
        let mut changed = image.clone();
        let mut pixel = changed.pixel(x, y).unwrap().to_vec();
        pixel[0] = pixel[0].wrapping_add(1);
        changed.set_pixel(x, y, &pixel);
        assert_ne!(changed, image);
    }
}

#[test]
fn images_of_different_shape_or_depth_are_not_equal() {
    let base = Image::blank(4, 4, Depth::Indexed, 0).unwrap();
    assert_ne!(base, Image::blank(4, 5, Depth::Indexed, 0).unwrap());
    assert_ne!(base, Image::blank(5, 4, Depth::Indexed, 0).unwrap());
    let gray = Image::blank(2, 4, Depth::Grayscale, 0).unwrap();
    assert_eq!(gray.byte_len(), base.byte_len());
    assert_ne!(base, gray);
}

#[test]
fn clones_are_independent() {
    let mut random = Random(0x5eed_0005);
    for _ in 0..50 {
        let depth = random.depth();
        let (original, bytes) = random_image(&mut random, depth);
        let mut copy = original.clone();
        let x = random.below(copy.width().into()) as u16;
        let y = random.below(copy.height().into()) as u16;
        let mut pixel = copy.pixel(x, y).unwrap().to_vec();
        pixel[0] = pixel[0].wrapping_add(1);
        assert!(copy.set_pixel(x, y, &pixel));
        copy.fill_pixel(&vec![1; depth.channels()]);
        assert_eq!(original.to_bytes(), bytes);
    }
}

#[test]
fn blit_matches_the_reference_model_at_any_offset() {
    let mut random = Random(0x5eed_0006);
    for _ in 0..300 {
        let depth = random.depth();
        let (mut target, _) = random_image(&mut random, depth);
        let (source, _) = random_image(&mut random, depth);
        let x = random.range(
            -i32::from(source.width()) - 2,
            i32::from(target.width()) + 2,
        );
        let y = random.range(
            -i32::from(source.height()) - 2,
            i32::from(target.height()) + 2,
        );
        let mut expected = Plain::of(&target);
        let input = Plain::of(&source);
        for row in 0..input.height {
            for column in 0..input.width {
                let (tx, ty) = (x + column as i32, y + row as i32);
                if (0..expected.width as i32).contains(&tx)
                    && (0..expected.height as i32).contains(&ty)
                {
                    expected
                        .pixel_mut(tx as usize, ty as usize)
                        .copy_from_slice(input.pixel(column, row));
                }
            }
        }
        target.blit(&source, x, y).unwrap();
        assert_eq!(Plain::of(&target), expected, "offset ({x}, {y})");
    }
}

#[test]
fn blit_handles_extreme_offsets() {
    let source = Image::blank(3, 3, Depth::Indexed, 1).unwrap();
    for (x, y) in [(i32::MAX, 0), (0, i32::MAX), (i32::MIN, 0), (0, i32::MIN)] {
        let mut target = Image::blank(4, 4, Depth::Indexed, 0).unwrap();
        target.blit(&source, x, y).unwrap();
        assert_eq!(target, Image::blank(4, 4, Depth::Indexed, 0).unwrap());
    }
}

#[test]
fn blit_rejects_mismatched_depths_without_changes() {
    let mut target = Image::blank(4, 4, Depth::Rgba, 2).unwrap();
    let source = Image::blank(2, 2, Depth::Grayscale, 9).unwrap();
    assert!(matches!(target.blit(&source, 0, 0), Err(Error::Invalid(_))));
    assert_eq!(target, Image::blank(4, 4, Depth::Rgba, 2).unwrap());
}

#[test]
fn crop_matches_the_reference_model_and_fills_outside_pixels() {
    let mut random = Random(0x5eed_0007);
    for _ in 0..200 {
        let depth = random.depth();
        let (image, _) = random_image(&mut random, depth);
        let plain = Plain::of(&image);
        let bounds = Rect {
            x: random.range(-40, i32::from(image.width()) + 5),
            y: random.range(-40, i32::from(image.height()) + 5),
            w: random.size(),
            h: random.size(),
        };
        let fill = random.next() as u8;
        let cropped = image.crop(bounds, fill).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (bounds.w, bounds.h));
        for row in 0..bounds.h {
            for column in 0..bounds.w {
                let (sx, sy) = (bounds.x + i32::from(column), bounds.y + i32::from(row));
                let inside =
                    (0..plain.width as i32).contains(&sx) && (0..plain.height as i32).contains(&sy);
                let expected = if inside {
                    plain.pixel(sx as usize, sy as usize).to_vec()
                } else {
                    vec![fill; plain.channels]
                };
                assert_eq!(cropped.pixel(column, row).unwrap(), &expected[..]);
            }
        }
    }
}

#[test]
fn crop_rejects_empty_bounds() {
    let image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    assert!(
        image
            .crop(
                Rect {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 2
                },
                0
            )
            .is_err()
    );
}

#[test]
fn resize_samples_the_nearest_lower_source_pixel() {
    let mut random = Random(0x5eed_0008);
    for _ in 0..100 {
        let depth = random.depth();
        let (image, _) = random_image(&mut random, depth);
        let plain = Plain::of(&image);
        let (width, height) = (random.size(), random.size());
        let resized = image.resize(width, height).unwrap();
        assert_eq!(
            (resized.width(), resized.height(), resized.depth()),
            (width, height, depth)
        );
        for y in 0..usize::from(height) {
            for x in 0..usize::from(width) {
                let source = plain.pixel(
                    x * plain.width / usize::from(width),
                    y * plain.height / usize::from(height),
                );
                assert_eq!(resized.pixel(x as u16, y as u16).unwrap(), source);
            }
        }
    }
}

#[test]
fn resize_to_the_same_size_is_a_copy_and_rejects_empty_sizes() {
    let mut random = Random(0x5eed_0009);
    let (image, _) = random_image(&mut random, Depth::Rgba);
    assert_eq!(image.resize(image.width(), image.height()).unwrap(), image);
    assert!(image.resize(0, 3).is_err());
}

#[test]
fn bounds_where_finds_the_smallest_rectangle_around_kept_pixels() {
    let mut random = Random(0x5eed_000a);
    for _ in 0..200 {
        let depth = random.depth();
        let (width, height) = (random.size(), random.size());
        let mut image = Image::blank(width, height, depth, 0).unwrap();
        let marks = random.below(4);
        let mut expected: Option<(u16, u16, u16, u16)> = None;
        for _ in 0..marks {
            let x = random.below(width.into()) as u16;
            let y = random.below(height.into()) as u16;
            image.set_pixel(x, y, &vec![1; depth.channels()]);
            expected = Some(expected.map_or((x, y, x, y), |(l, t, r, b)| {
                (l.min(x), t.min(y), r.max(x), b.max(y))
            }));
        }
        let found = image.bounds_where(|pixel| pixel[0] != 0);
        let expected = expected.map(|(l, t, r, b)| Rect {
            x: l.into(),
            y: t.into(),
            w: r - l + 1,
            h: b - t + 1,
        });
        assert_eq!(found, expected);
    }
}

#[test]
fn bounds_where_sees_the_whole_pixel() {
    let mut image = Image::blank(3, 3, Depth::Rgba, 0).unwrap();
    image.set_pixel(2, 1, &[0, 0, 0, 255]);
    let opaque = image.bounds_where(|pixel| pixel[3] != 0);
    assert_eq!(
        opaque,
        Some(Rect {
            x: 2,
            y: 1,
            w: 1,
            h: 1
        })
    );
    assert_eq!(image.bounds_where(|pixel| pixel[0] != 0), None);
}
