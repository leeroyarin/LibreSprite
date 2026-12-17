// SPDX-License-Identifier: GPL-2.0-only

//! Per-panel grid lines drawn over the preview's Diffuse map.

use pixelee_core::Rgba;

/// Grid line pixels in the Diffuse map.
pub const GRID_LINE: Rgba = [240, 240, 240, 255];

/// One face panel's grid: `count` cells per axis with `spacing` pixels between them.
/// Horizontal lines run down the face height, vertical ones across its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PanelGrid {
    pub on: bool,
    pub count_h: i32,
    pub spacing_h: i32,
    pub count_v: i32,
    pub spacing_v: i32,
}

impl Default for PanelGrid {
    /// Off, with 4 cells and spacing 2 on both axes.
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

/// The line positions in face pixels for one axis: cell = (size − (count − 1) × spacing) ÷
/// count, a line after each cell but the last. `None` when the numbers do not fit (cell 0 or
/// less, a count below 1 or a negative spacing).
pub fn grid_lines(face_size: u32, count: i32, spacing: i32) -> Option<Vec<f32>> {
    if count < 1 || spacing < 0 {
        return None;
    }
    let cell = (face_size as f32 - (count - 1) as f32 * spacing as f32) / count as f32;
    if cell <= 0.0 {
        return None;
    }
    Some(
        (0..count - 1)
            .map(|i| (i + 1) as f32 * cell + i as f32 * spacing as f32)
            .collect(),
    )
}

/// Whether face pixel `u` is on a line: its centre is within half a pixel of it, so a
/// half-integer line lights one pixel and an integer line two.
pub fn on_grid_line(u: i64, line: f32) -> bool {
    ((u as f32 + 0.5) - line).abs() <= 0.5
}
