// SPDX-License-Identifier: GPL-2.0-only

//! Flood fill, ported from LibreSprite's `doc::algorithm::floodfill`
//! (`src/doc/algorithm/floodfill.cpp`).

use crate::Depth;

/// Whether two native pixels match within a tolerance, as LibreSprite's
/// flood fill compares them. Fully transparent RGBA and grayscale pixels
/// always match each other; indexed pixels compare their indices.
pub fn pixels_match(depth: Depth, a: &[u8], b: &[u8], tolerance: u8) -> bool {
    let close = |x: u8, y: u8| x.abs_diff(y) <= tolerance;
    match depth {
        Depth::Rgba => {
            if a[3] == 0 && b[3] == 0 {
                return true;
            }
            a[..4].iter().zip(&b[..4]).all(|(x, y)| close(*x, *y))
        }
        Depth::Grayscale => {
            if a[1] == 0 && b[1] == 0 {
                return true;
            }
            close(a[0], b[0]) && close(a[1], b[1])
        }
        Depth::Indexed => close(a[0], b[0]),
    }
}

/// Which neighbours of a filled pixel a contiguous fill spreads to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connectivity {
    /// The pixels above, below, left and right, as LibreSprite fills.
    #[default]
    Four,
    /// Those and the four diagonal pixels.
    Eight,
}

/// Fills from `(x, y)` inside a `width` by `height` area, calling
/// `hline(x1, y, x2)` once for each filled run.
///
/// `matches(x, y)` says whether a pixel belongs to the fill, usually by
/// comparing it with the start pixel. A contiguous fill covers the
/// 4-connected matching area around the start; otherwise every matching
/// pixel is filled. A start outside the area fills nothing.
pub fn flood_fill(
    width: u16,
    height: u16,
    start: (i32, i32),
    contiguous: bool,
    matches: impl FnMut(i32, i32) -> bool,
    hline: impl FnMut(i32, i32, i32),
) {
    flood_fill_connected(
        width,
        height,
        start,
        contiguous,
        Connectivity::Four,
        matches,
        hline,
    );
}

/// [`flood_fill`] with a choice of `connectivity` for a contiguous fill.
pub fn flood_fill_connected(
    width: u16,
    height: u16,
    (x, y): (i32, i32),
    contiguous: bool,
    connectivity: Connectivity,
    mut matches: impl FnMut(i32, i32) -> bool,
    mut hline: impl FnMut(i32, i32, i32),
) {
    let (width, height) = (i32::from(width), i32::from(height));
    if !(0..width).contains(&x) || !(0..height).contains(&y) {
        return;
    }
    if !contiguous {
        for row in 0..height {
            let mut column = 0;
            while column < width {
                if matches(column, row) {
                    let start = column;
                    while column + 1 < width && matches(column + 1, row) {
                        column += 1;
                    }
                    hline(start, row, column);
                }
                column += 1;
            }
        }
        return;
    }

    let mut filled = vec![false; (width * height) as usize];
    let mut seeds = vec![(x, y)];
    while let Some((x, y)) = seeds.pop() {
        let index = |x: i32| (y * width + x) as usize;
        if filled[index(x)] || !matches(x, y) {
            continue;
        }
        let mut left = x;
        while left > 0 && !filled[index(left - 1)] && matches(left - 1, y) {
            left -= 1;
        }
        let mut right = x;
        while right + 1 < width && !filled[index(right + 1)] && matches(right + 1, y) {
            right += 1;
        }
        filled[index(left)..=index(right)].fill(true);
        hline(left, y, right);
        // Diagonal neighbours reach one pixel past each end of the run.
        let (first, last) = match connectivity {
            Connectivity::Four => (left, right),
            Connectivity::Eight => ((left - 1).max(0), (right + 1).min(width - 1)),
        };
        for row in [y - 1, y + 1] {
            if !(0..height).contains(&row) {
                continue;
            }
            for column in first..=last {
                if !filled[(row * width + column) as usize] {
                    seeds.push((column, row));
                }
            }
        }
    }
}
