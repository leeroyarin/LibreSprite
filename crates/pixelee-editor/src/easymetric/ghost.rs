// SPDX-License-Identifier: GPL-2.0-only

//! Ghost hints: rows and columns a face is missing for content drawn in a perpendicular face.

use pixelee_core::{CelData, Depth, Rect, Rgba, Sprite};
use pixelee_model3d::{Face, FaceAxis, UvCoord};

use super::lookup::object_layers;
use super::objects::DRAWN_ALPHA;
use super::sheets::object_rects;

/// Ghost hints are shown when a studio opens.
pub const GHOST_DEFAULT_ON: bool = true;
/// Alpha of a ghost band, drawn in the colour of the face that asks for it.
pub const GHOST_BAND_ALPHA: u8 = 56;

/// Which columns and rows of each face hold content: the object's Base sheet, or its Texture
/// when it has no Base. A pixel is content when its alpha is above [`DRAWN_ALPHA`], or, in an
/// Indexed sprite, when it is not the transparent index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Occupancy {
    pub cols: [Vec<bool>; 6],
    pub rows: [Vec<bool>; 6],
}

impl Occupancy {
    fn along(&self, face: Face, coord: UvCoord) -> &[bool] {
        match coord {
            UvCoord::U => &self.cols[face.index()],
            UvCoord::V => &self.rows[face.index()],
        }
    }
}

/// The content of each face of the object `key`, each read on its own frame. `None` when the
/// object has neither Base nor Texture.
pub fn face_occupancy(sprite: &Sprite, key: &str, frames: [u16; 6]) -> Option<Occupancy> {
    let layers = object_layers(sprite, key);
    let layer = layers.base.or(layers.texture)?;
    let rects = object_rects(sprite, key);
    let mut occupancy = Occupancy::default();
    for face in Face::ALL {
        let rect = rects[face.index()];
        let mut cols = vec![false; usize::from(rect.w)];
        let mut rows = vec![false; usize::from(rect.h)];
        if let Some(cel) = sprite.cel(frames[face.index()], layer)
            && let CelData::Pixels(image) = &cel.data
        {
            for v in 0..i32::from(rect.h) {
                for u in 0..i32::from(rect.w) {
                    let x = rect.x + u - i32::from(cel.x);
                    let y = rect.y + v - i32::from(cel.y);
                    let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                        continue;
                    };
                    let content = image.pixel(x, y).is_some_and(|p| match image.depth() {
                        Depth::Rgba => p[3] > DRAWN_ALPHA,
                        Depth::Grayscale => p[1] > DRAWN_ALPHA,
                        Depth::Indexed => p[0] != sprite.transparent,
                    });
                    if content {
                        cols[u as usize] = true;
                        rows[v as usize] = true;
                    }
                }
            }
        }
        occupancy.cols[face.index()] = cols;
        occupancy.rows[face.index()] = rows;
    }
    Some(occupancy)
}

/// A panel's grid: `count_v` cells across (split by vertical lines `spacing_v` pixels wide) and
/// `count_h` cells down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceGrid {
    pub on: bool,
    pub count_h: i32,
    pub spacing_h: i32,
    pub count_v: i32,
    pub spacing_v: i32,
}

impl Default for FaceGrid {
    fn default() -> Self {
        Self {
            on: false,
            count_h: 4,
            spacing_h: 2,
            count_v: 4,
            spacing_v: 2,
        }
    }
}

/// The cells of `count` grid cells with `spacing`-pixel lines over `size` pixels, as half-open
/// ranges. Each line ends a cell, so its gap belongs to the next cell and the last cell runs to
/// `size`. `None` when the grid does not fit or has fewer than two cells.
pub fn grid_cells(size: u32, count: i32, spacing: i32) -> Option<Vec<(u32, u32)>> {
    if count < 2 || spacing < 0 {
        return None;
    }
    let cell = (size as f32 - (count - 1) as f32 * spacing as f32) / count as f32;
    if cell <= 0.0 {
        return None;
    }
    let mut edges = vec![0];
    edges.extend((0..count - 1).map(|i| {
        let line = (i + 1) as f32 * cell + i as f32 * spacing as f32;
        // Lines lie inside the face, so they round to 0..=size.
        line.round() as u32
    }));
    edges.push(size);
    Some(
        edges
            .windows(2)
            .filter(|pair| pair[1] > pair[0])
            .map(|pair| (pair[0], pair[1]))
            .collect(),
    )
}

/// Whether `face` is the lower face of a linked column: Down, Back or Left.
pub(crate) fn is_linked_lower(face: Face, linked: [bool; 3]) -> bool {
    face.index() % 2 == 1 && linked[face.index() / 2]
}

/// The marks of [`ghost_hints`]: for each destination face and each source face, the columns
/// and rows the destination is missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GhostHints {
    /// `cols[destination][source]`, one flag per destination column.
    pub cols: [[Vec<bool>; 6]; 6],
    /// `rows[destination][source]`, one flag per destination row.
    pub rows: [[Vec<bool>; 6]; 6],
}

fn indices(flags: impl Iterator<Item = bool>) -> Vec<u32> {
    flags
        .enumerate()
        .filter(|(_, flag)| *flag)
        .map(|(index, _)| index as u32)
        .collect()
}

fn union(marks: &[Vec<bool>; 6], len: usize) -> impl Iterator<Item = bool> + '_ {
    (0..len).map(|i| {
        marks
            .iter()
            .any(|mark| mark.get(i).copied().unwrap_or(false))
    })
}

/// Runs of set flags as (start, length).
fn runs(flags: &[bool]) -> Vec<(u16, u16)> {
    let mut found = Vec::new();
    let mut start = None;
    for (index, &flag) in flags.iter().chain([&false]).enumerate() {
        match (flag, start) {
            (true, None) => start = Some(index),
            (false, Some(first)) => {
                found.push((first as u16, (index - first) as u16));
                start = None;
            }
            _ => {}
        }
    }
    found
}

impl GhostHints {
    /// Whether any face is missing anything.
    pub fn any(&self) -> bool {
        self.cols
            .iter()
            .chain(&self.rows)
            .flatten()
            .flatten()
            .any(|flag| *flag)
    }

    /// The columns of `face` that any source marks, ascending.
    pub fn col_missing(&self, face: Face) -> Vec<u32> {
        let marks = &self.cols[face.index()];
        let len = marks.iter().map(Vec::len).max().unwrap_or(0);
        indices(union(marks, len))
    }

    /// The rows of `face` that any source marks, ascending.
    pub fn row_missing(&self, face: Face) -> Vec<u32> {
        let marks = &self.rows[face.index()];
        let len = marks.iter().map(Vec::len).max().unwrap_or(0);
        indices(union(marks, len))
    }

    /// The bands to draw over `face`, whose rect on the canvas is `rect`: for each source in face
    /// order, a full-height band per run of marked columns and a full-width band per run of
    /// marked rows, in the source face's colour at [`GHOST_BAND_ALPHA`].
    pub fn bands(&self, face: Face, rect: Rect) -> Vec<(Rect, Rgba)> {
        let mut bands = Vec::new();
        if rect.w == 0 || rect.h == 0 {
            return bands;
        }
        for source in Face::ALL {
            let [r, g, b, _] = source.color();
            let color = [r, g, b, GHOST_BAND_ALPHA];
            for (start, len) in runs(&self.cols[face.index()][source.index()]) {
                let band = Rect {
                    x: rect.x + i32::from(start),
                    w: len,
                    ..rect
                };
                bands.push((band, color));
            }
            for (start, len) in runs(&self.rows[face.index()][source.index()]) {
                let band = Rect {
                    y: rect.y + i32::from(start),
                    h: len,
                    ..rect
                };
                bands.push((band, color));
            }
        }
        bands
    }
}

/// The cells of `face` along `coord`: its grid cells when its grid is on and fits with at least
/// two cells, else one cell per pixel.
fn cells(len: usize, grid: &FaceGrid, coord: UvCoord) -> Vec<(u32, u32)> {
    let (count, spacing) = match coord {
        UvCoord::U => (grid.count_v, grid.spacing_v),
        UvCoord::V => (grid.count_h, grid.spacing_h),
    };
    grid.on
        .then(|| grid_cells(len as u32, count, spacing))
        .flatten()
        .unwrap_or_else(|| (0..len as u32).map(|i| (i, i + 1)).collect())
}

fn has_content(flags: &[bool], (a, b): (u32, u32)) -> bool {
    flags[a as usize..b as usize].iter().any(|flag| *flag)
}

/// Ghost hints for the object `key`, each face read on its own frame.
///
/// Content in a column or row of one face asks for content in the matching column or row of
/// every perpendicular face that shows the same model axis; a destination cell with no content
/// at all is marked. Opposite faces are never compared, and the lower face of a linked column
/// (`linked`: Top/Down, Front/Back, Right/Left) neither asks nor is marked. Each source cell asks
/// only for the destination cell at its centre. Empty when the object has no Base or Texture.
pub fn ghost_hints(
    sprite: &Sprite,
    key: &str,
    frames: [u16; 6],
    grids: &[FaceGrid; 6],
    linked: [bool; 3],
) -> GhostHints {
    let mut hints = GhostHints::default();
    let Some(occupancy) = face_occupancy(sprite, key, frames) else {
        return hints;
    };
    for destination in Face::ALL {
        let d = destination.index();
        for source in Face::ALL {
            hints.cols[d][source.index()] = vec![false; occupancy.cols[d].len()];
            hints.rows[d][source.index()] = vec![false; occupancy.rows[d].len()];
        }
    }
    // Face rects are never empty, so every face has columns and rows.
    for source in Face::ALL {
        if is_linked_lower(source, linked) {
            continue;
        }
        for from in source.axes() {
            let source_flags = occupancy.along(source, from.along);
            let source_len = source_flags.len() as u64;
            for cell in cells(source_flags.len(), &grids[source.index()], from.along) {
                if !has_content(source_flags, cell) {
                    continue;
                }
                let centre = u64::from(cell.0 + cell.1);
                for destination in Face::ALL {
                    // A face asking itself finds its own content, so it is not excluded.
                    if destination == source.opposite() || is_linked_lower(destination, linked) {
                        continue;
                    }
                    let Some(to) = destination
                        .axes()
                        .into_iter()
                        .find(|to: &FaceAxis| to.axis == from.axis)
                    else {
                        continue;
                    };
                    let flags = occupancy.along(destination, to.along);
                    let len = flags.len() as u64;
                    // The cell centre's place along the model axis, read backwards when exactly
                    // one of the two faces runs against it.
                    let numerator = if from.flipped == to.flipped {
                        centre
                    } else {
                        2 * source_len - centre
                    };
                    // The numerator is below 2 · source_len, so the index is below len.
                    let index = (numerator * len / (2 * source_len)) as u32;
                    let Some(target) = cells(flags.len(), &grids[destination.index()], to.along)
                        .into_iter()
                        .find(|&(a, b)| (a..b).contains(&index))
                    else {
                        continue;
                    };
                    if has_content(flags, target) {
                        continue;
                    }
                    let marks = match to.along {
                        UvCoord::U => &mut hints.cols[destination.index()][source.index()],
                        UvCoord::V => &mut hints.rows[destination.index()][source.index()],
                    };
                    for flag in &mut marks[target.0 as usize..target.1 as usize] {
                        *flag = true;
                    }
                }
            }
        }
    }
    hints
}

/// The tip shown when ghost hints are turned on or off.
pub fn ghost_toggle_tip(on: bool) -> &'static str {
    if on {
        "Ghost hints ON: faint bands mark where another surface still has no content for a shape you drew."
    } else {
        "Ghost hints OFF"
    }
}

/// The tooltip of the Preview header's Ghost toggle.
pub const GHOST_TOOLTIP: &str = "Ghost hints: faint bands where another surface is missing content for a shape you drew (like onion skin)";
