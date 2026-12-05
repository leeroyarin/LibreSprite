// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked from LibreSprite's `src/doc/mask.cpp` and
//! `src/app/commands/cmd_modify_selection.cpp` by hand.

use pixelee_core::{BrushType, Depth, Image, Mask, Modification, Rect, SelectionMode};

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// Rows of `#` and `.` over `width` by `height` pixels from (0, 0).
fn grid(mask: &Mask, width: i32, height: i32) -> Vec<String> {
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| if mask.contains(x, y) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

fn from_rows(rows: &[&str]) -> Mask {
    let mut spans = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, cell) in row.chars().enumerate() {
            if cell == '#' {
                spans.push((x as i32, y as i32, x as i32));
            }
        }
    }
    Mask::from_spans(&spans)
}

#[test]
fn rectangles_select_their_pixels() {
    let mask = Mask::from_rect(rect(1, 2, 3, 2));
    assert_eq!(mask.bounds(), Some(rect(1, 2, 3, 2)));
    assert!(mask.contains(1, 2) && mask.contains(3, 3));
    assert!(!mask.contains(0, 2) && !mask.contains(4, 3) && !mask.contains(1, 4));
    assert!(Mask::from_rect(rect(5, 5, 0, 3)).is_empty());
    assert_eq!(Mask::default().bounds(), None);
    assert!(!Mask::default().contains(0, 0));
}

#[test]
fn masks_shrink_to_their_pixels_and_compare_by_pixels() {
    // Spans in any order and with repeats give the same mask.
    let a = Mask::from_spans(&[(2, 1, 4), (3, 2, 3), (4, 1, 2)]);
    let b = Mask::from_spans(&[(3, 2, 3), (2, 1, 4)]);
    assert_eq!(a, b);
    assert_eq!(a.bounds(), Some(rect(2, 1, 3, 2)));
    assert_eq!(a.spans(), [(2, 1, 4), (3, 2, 3)]);
    // A mask wider than one bitmap word keeps every pixel.
    let wide = Mask::from_spans(&[(-5, 0, 70), (64, 1, 64)]);
    assert_eq!(wide.bounds(), Some(rect(-5, 0, 76, 2)));
    assert_eq!(wide.spans(), [(-5, 0, 70), (64, 1, 64)]);
}

#[test]
fn union_subtract_and_intersect_combine_pixels() {
    let a = Mask::from_rect(rect(0, 0, 3, 3));
    let b = Mask::from_rect(rect(2, 2, 3, 3));
    assert_eq!(
        grid(&a.union(&b), 5, 5),
        ["###..", "###..", "#####", "..###", "..###"]
    );
    assert_eq!(
        grid(&a.subtract(&b), 5, 5),
        ["###..", "###..", "##...", ".....", "....."]
    );
    assert_eq!(a.intersect(&b), Mask::from_rect(rect(2, 2, 1, 1)));
    assert_eq!(a.subtract(&a), Mask::default(), "nothing left is empty");
    assert_eq!(a.combine(&b, SelectionMode::Replace), b);
    assert_eq!(a.combine(&b, SelectionMode::Add), a.union(&b));
    assert_eq!(a.combine(&b, SelectionMode::Subtract), a.subtract(&b));
    assert_eq!(Mask::default().union(&b), b);
}

#[test]
fn inverting_selects_the_rest_of_the_canvas() {
    let canvas = rect(0, 0, 4, 3);
    let mask = from_rows(&["....", ".##.", "...."]);
    assert_eq!(grid(&mask.invert(canvas), 4, 3), ["####", "#..#", "####"]);
    assert_eq!(Mask::default().invert(canvas), Mask::from_rect(canvas));
    // Pixels outside the canvas do not become part of the inverse.
    let outside = Mask::from_rect(rect(-2, -2, 3, 3));
    assert_eq!(
        grid(&outside.invert(canvas), 4, 3),
        [".###", "####", "####"]
    );
    assert_eq!(outside.invert(canvas).bounds(), Some(canvas));
}

#[test]
fn clipping_and_moving_keep_the_pixels() {
    let mut mask = from_rows(&["#..", ".#.", "..#"]);
    assert_eq!(
        mask.intersect_rect(rect(1, 0, 5, 5)),
        from_rows(&["...", ".#.", "..#"])
    );
    mask.offset(2, -1);
    assert_eq!(mask.bounds(), Some(rect(2, -1, 3, 3)));
    assert!(mask.contains(2, -1) && mask.contains(4, 1) && !mask.contains(0, 0));
}

#[test]
fn by_color_compares_every_channel_including_alpha() {
    let mut image = Image::blank(4, 1, Depth::Rgba, 0).unwrap();
    image.set_pixel(0, 0, &[100, 100, 100, 255]);
    image.set_pixel(1, 0, &[104, 96, 100, 255]);
    image.set_pixel(2, 0, &[100, 100, 100, 250]);
    image.set_pixel(3, 0, &[105, 100, 100, 255]);
    let mask = Mask::by_color(&image, &[100, 100, 100, 255], 4);
    assert_eq!(grid(&mask, 4, 1), ["##.."]);
    let exact = Mask::by_color(&image, &[100, 100, 100, 255], 0);
    assert_eq!(grid(&exact, 4, 1), ["#..."]);
    // Transparent pixels match only transparent colors, not any color.
    let clear = Mask::by_color(
        &Image::blank(2, 1, Depth::Rgba, 0).unwrap(),
        &[9, 9, 9, 0],
        0,
    );
    assert!(clear.is_empty());
}

#[test]
fn by_color_compares_indices_and_gray_values() {
    let mut indexed = Image::blank(5, 1, Depth::Indexed, 0).unwrap();
    for x in 0..5 {
        indexed.set_pixel(x, 0, &[x as u8]);
    }
    assert_eq!(grid(&Mask::by_color(&indexed, &[1], 1), 5, 1), ["###.."]);
    assert_eq!(grid(&Mask::by_color(&indexed, &[4], 0), 5, 1), ["....#"]);
    let mut gray = Image::blank(3, 1, Depth::Grayscale, 0).unwrap();
    gray.set_pixel(0, 0, &[50, 255]);
    gray.set_pixel(1, 0, &[52, 255]);
    gray.set_pixel(2, 0, &[50, 200]);
    assert_eq!(grid(&Mask::by_color(&gray, &[50, 255], 2), 3, 1), ["##."]);
}

#[test]
fn modify_expands_contracts_and_borders_with_the_brush() {
    let canvas = rect(0, 0, 7, 7);
    let dot = Mask::from_rect(rect(3, 3, 1, 1));
    assert_eq!(
        dot.modify(Modification::Expand, 1, BrushType::Square, canvas),
        Mask::from_rect(rect(2, 2, 3, 3))
    );
    // A one-pixel circle is the four neighbours.
    assert_eq!(
        grid(
            &dot.modify(Modification::Expand, 1, BrushType::Circle, canvas),
            7,
            7
        ),
        [
            ".......", ".......", "...#...", "..###..", "...#...", ".......", ".......",
        ]
    );
    // A two-pixel circle is a 5x5 square without its corners.
    assert_eq!(
        grid(
            &dot.modify(Modification::Expand, 2, BrushType::Circle, canvas),
            7,
            7
        ),
        [
            ".......", "..###..", ".#####.", ".#####.", ".#####.", "..###..", ".......",
        ]
    );
    let square = Mask::from_rect(rect(1, 1, 5, 5));
    assert_eq!(
        square.modify(Modification::Contract, 1, BrushType::Square, canvas),
        Mask::from_rect(rect(2, 2, 3, 3))
    );
    assert_eq!(
        grid(
            &square.modify(Modification::Border, 1, BrushType::Square, canvas),
            7,
            7
        ),
        [
            ".......", ".#####.", ".#...#.", ".#...#.", ".#...#.", ".#####.", ".......",
        ]
    );
    // Contracting a single pixel leaves nothing.
    assert!(
        dot.modify(Modification::Contract, 1, BrushType::Circle, canvas)
            .is_empty()
    );
}

#[test]
fn modify_clips_to_the_canvas_and_limits_the_radius() {
    let canvas = rect(0, 0, 3, 3);
    let corner = Mask::from_rect(rect(0, 0, 1, 1));
    assert_eq!(
        corner.modify(Modification::Expand, 1, BrushType::Square, canvas),
        Mask::from_rect(rect(0, 0, 2, 2))
    );
    // A radius of 0 counts as 1, as in LibreSprite's dialog.
    assert_eq!(
        corner.modify(Modification::Expand, 0, BrushType::Square, canvas),
        corner.modify(Modification::Expand, 1, BrushType::Square, canvas)
    );
    assert!(
        Mask::default()
            .modify(Modification::Expand, 3, BrushType::Square, canvas)
            .is_empty()
    );
}

/// Masks made of random runs across several bitmap words, with their
/// pixels as a plain set.
fn random_masks() -> Vec<(Mask, std::collections::BTreeSet<(i32, i32)>)> {
    let mut seed = 0x9e37_79b9_u32;
    let mut next = move |limit: i32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % limit as u32) as i32
    };
    (0..40)
        .map(|_| {
            let mut spans = Vec::new();
            let mut pixels = std::collections::BTreeSet::new();
            for _ in 0..next(12) {
                let (x1, y) = (next(260) - 70, next(9) - 2);
                let x2 = x1 + next(150);
                spans.push((x1, y, x2));
                pixels.extend((x1..=x2).map(|x| (x, y)));
            }
            (Mask::from_spans(&spans), pixels)
        })
        .collect()
}

#[test]
fn word_operations_match_a_pixel_set() {
    use std::collections::BTreeSet;
    let pixels_of = |mask: &Mask| -> BTreeSet<(i32, i32)> {
        mask.spans()
            .into_iter()
            .flat_map(|(x1, y, x2)| (x1..=x2).map(move |x| (x, y)))
            .collect()
    };
    let masks = random_masks();
    let clip = rect(-10, 0, 140, 5);
    let clip_set: BTreeSet<_> = (0..5)
        .flat_map(|y| (-10..130).map(move |x| (x, y)))
        .collect();
    for pair in masks.windows(2) {
        let ((a, a_set), (b, b_set)) = (&pair[0], &pair[1]);
        assert_eq!(&pixels_of(a), a_set);
        for &(x, y) in a_set.iter().take(20) {
            assert!(a.contains(x, y));
        }
        assert_eq!(pixels_of(&a.union(b)), a_set | b_set);
        assert_eq!(pixels_of(&a.subtract(b)), a_set - b_set);
        assert_eq!(pixels_of(&a.intersect(b)), a_set & b_set);
        assert_eq!(pixels_of(&a.intersect_rect(clip)), a_set & &clip_set);
        assert_eq!(pixels_of(&a.invert(clip)), &clip_set - a_set);
        // Shrinking makes equal pixel sets equal masks.
        assert_eq!(a.union(b), b.union(a));
    }
}
