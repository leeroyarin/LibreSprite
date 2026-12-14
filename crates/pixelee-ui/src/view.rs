// SPDX-License-Identifier: GPL-2.0-only

//! Portable view state for zoom, scroll, grids, tiling, preview, and tabs.

use std::ops::RangeInclusive;

pub const MIN_ZOOM: f32 = 1.0 / 64.0;
pub const MAX_ZOOM: f32 = 64.0;
pub const PIXEL_GRID_MIN_ZOOM: f32 = 4.0;
const MAX_VISIBLE_TILES_PER_AXIS: i32 = 64;

/// Discrete fractional zoom ladder matching LibreSprite's `render::Zoom`.
pub const ZOOM_SCALES: [(u16, u16); 25] = [
    (1, 64),
    (1, 48),
    (1, 32),
    (1, 24),
    (1, 16),
    (1, 12),
    (1, 8),
    (1, 6),
    (1, 5),
    (1, 4),
    (1, 3),
    (1, 2),
    (1, 1),
    (2, 1),
    (3, 1),
    (4, 1),
    (5, 1),
    (6, 1),
    (8, 1),
    (12, 1),
    (16, 1),
    (24, 1),
    (32, 1),
    (48, 1),
    (64, 1),
];

pub fn zoom_value((num, den): (u16, u16)) -> f32 {
    f32::from(num) / f32::from(den)
}

pub fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// Returns the index in `ZOOM_SCALES` closest to `scale`, matching LibreSprite's midpoint test.
pub fn closest_zoom_index(scale: f32) -> usize {
    let scale = clamp_zoom(scale);
    for i in 1..ZOOM_SCALES.len() - 1 {
        let min = zoom_value(ZOOM_SCALES[i - 1]);
        let mid = zoom_value(ZOOM_SCALES[i]);
        let max = zoom_value(ZOOM_SCALES[i + 1]);
        if scale >= (min + mid) * 0.5 && scale <= (mid + max) * 0.5 {
            return i;
        }
    }
    if scale < 1.0 {
        0
    } else {
        ZOOM_SCALES.len() - 1
    }
}

pub fn step_zoom_in(current: f32) -> f32 {
    let idx = closest_zoom_index(current);
    let current_step = zoom_value(ZOOM_SCALES[idx]);
    let next = if current < current_step - 1e-4 {
        idx
    } else {
        (idx + 1).min(ZOOM_SCALES.len() - 1)
    };
    zoom_value(ZOOM_SCALES[next])
}

pub fn step_zoom_out(current: f32) -> f32 {
    let idx = closest_zoom_index(current);
    let current_step = zoom_value(ZOOM_SCALES[idx]);
    let prev = if current > current_step + 1e-4 {
        idx
    } else {
        idx.saturating_sub(1)
    };
    zoom_value(ZOOM_SCALES[prev])
}

pub fn fit_zoom(sprite_w: u16, sprite_h: u16, viewport_w: f32, viewport_h: f32) -> f32 {
    fit_zoom_with_ratio(sprite_w, sprite_h, [1, 1], viewport_w, viewport_h)
}

pub fn fit_zoom_with_ratio(
    sprite_w: u16,
    sprite_h: u16,
    pixel_ratio: [u8; 2],
    viewport_w: f32,
    viewport_h: f32,
) -> f32 {
    if sprite_w == 0 || sprite_h == 0 || viewport_w <= 0.0 || viewport_h <= 0.0 {
        return 1.0;
    }
    let rw = f32::from(pixel_ratio[0].max(1));
    let rh = f32::from(pixel_ratio[1].max(1));
    let sx = viewport_w / (f32::from(sprite_w) * rw);
    let sy = viewport_h / (f32::from(sprite_h) * rh);
    clamp_zoom(sx.min(sy))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSettings {
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
}

impl Default for GridSettings {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 16,
            height: 16,
        }
    }
}

impl GridSettings {
    pub fn new(x: i32, y: i32, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width: width.max(1),
            height: height.max(1),
        }
    }

    pub fn snap_point(self, px: i32, py: i32) -> (i32, i32) {
        (
            snap_coord(px, self.x, i32::from(self.width.max(1))),
            snap_coord(py, self.y, i32::from(self.height.max(1))),
        )
    }
}

fn snap_coord(value: i32, origin: i32, step: i32) -> i32 {
    let offset = value - origin;
    let rem = offset.rem_euclid(step);
    let base = origin + offset.div_euclid(step) * step;
    if rem > step / 2 { base + step } else { base }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TiledAxis {
    #[default]
    None,
    X,
    Y,
    Both,
}

impl TiledAxis {
    pub fn has_x(self) -> bool {
        matches!(self, Self::X | Self::Both)
    }

    pub fn has_y(self) -> bool {
        matches!(self, Self::Y | Self::Both)
    }

    pub fn toggled(self, target: Self) -> Self {
        if self == target { Self::None } else { target }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::X => "X Axis",
            Self::Y => "Y Axis",
            Self::Both => "Both Axes",
        }
    }
}

/// Per-tab view configuration and viewport navigation state.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    pub zoom: f32,
    pub scroll: [f32; 2],
    pub show_grid: bool,
    pub show_pixel_grid: bool,
    pub snap_to_grid: bool,
    pub grid: GridSettings,
    pub tiled: TiledAxis,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            zoom: 8.0,
            scroll: [0.0, 0.0],
            show_grid: false,
            show_pixel_grid: false,
            snap_to_grid: false,
            grid: GridSettings::default(),
            tiled: TiledAxis::None,
        }
    }
}

impl ViewState {
    pub fn with_zoom(zoom: f32) -> Self {
        Self {
            zoom: clamp_zoom(zoom),
            ..Self::default()
        }
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = clamp_zoom(zoom);
    }

    pub fn zoom_in(&mut self) {
        self.zoom = step_zoom_in(self.zoom);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = step_zoom_out(self.zoom);
    }

    /// Adjusts zoom while keeping `anchor_from_center` over the same sprite coordinate.
    pub fn zoom_around(&mut self, next_zoom: f32, anchor_from_center: [f32; 2]) {
        let old_zoom = self.zoom.max(MIN_ZOOM);
        let next_zoom = clamp_zoom(next_zoom);
        let ratio = next_zoom / old_zoom;
        self.scroll[0] = anchor_from_center[0] - (anchor_from_center[0] - self.scroll[0]) * ratio;
        self.scroll[1] = anchor_from_center[1] - (anchor_from_center[1] - self.scroll[1]) * ratio;
        self.zoom = next_zoom;
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() {
            self.scroll[0] += dx;
        }
        if dy.is_finite() {
            self.scroll[1] += dy;
        }
    }

    pub fn scroll_center(&mut self) {
        self.scroll = [0.0, 0.0];
    }

    pub fn fit_to_viewport(
        &mut self,
        sprite_w: u16,
        sprite_h: u16,
        viewport_w: f32,
        viewport_h: f32,
    ) {
        self.fit_to_viewport_with_ratio(sprite_w, sprite_h, [1, 1], viewport_w, viewport_h);
    }

    pub fn fit_to_viewport_with_ratio(
        &mut self,
        sprite_w: u16,
        sprite_h: u16,
        pixel_ratio: [u8; 2],
        viewport_w: f32,
        viewport_h: f32,
    ) {
        self.zoom = fit_zoom_with_ratio(sprite_w, sprite_h, pixel_ratio, viewport_w, viewport_h);
        self.scroll = [0.0, 0.0];
    }

    /// Screen pixels per sprite pixel on `[x, y]` for `pixel_ratio`.
    pub fn pixel_scale(&self, pixel_ratio: [u8; 2]) -> [f32; 2] {
        [
            self.zoom * f32::from(pixel_ratio[0].max(1)),
            self.zoom * f32::from(pixel_ratio[1].max(1)),
        ]
    }

    /// Rendered canvas dimensions in screen pixels for `pixel_ratio`.
    pub fn sprite_display_size(
        &self,
        sprite_w: u16,
        sprite_h: u16,
        pixel_ratio: [u8; 2],
    ) -> [f32; 2] {
        let [sx, sy] = self.pixel_scale(pixel_ratio);
        [f32::from(sprite_w) * sx, f32::from(sprite_h) * sy]
    }

    /// Maps a screen coordinate (relative to `rect_min`) to integer sprite pixel coordinates,
    /// snapping to the sprite-pixel grid when `self.snap_to_grid` is active.
    pub fn screen_to_sprite_with_ratio(
        &self,
        sprite_w: u16,
        sprite_h: u16,
        pixel_ratio: [u8; 2],
        rect_min: [f32; 2],
        screen: [f32; 2],
    ) -> (i32, i32) {
        let [sx, sy] = self.pixel_scale(pixel_ratio);
        let raw_x = ((screen[0] - rect_min[0]) / sx).floor() as i32;
        let raw_y = ((screen[1] - rect_min[1]) / sy).floor() as i32;
        let clamped_x = raw_x.clamp(0, i32::from(sprite_w.max(1) - 1));
        let clamped_y = raw_y.clamp(0, i32::from(sprite_h.max(1) - 1));
        if self.snap_to_grid {
            let (gx, gy) = self.grid.snap_point(clamped_x, clamped_y);
            (
                gx.clamp(0, i32::from(sprite_w.max(1) - 1)),
                gy.clamp(0, i32::from(sprite_h.max(1) - 1)),
            )
        } else {
            (clamped_x, clamped_y)
        }
    }

    pub fn set_grid(&mut self, x: i32, y: i32, width: u16, height: u16) {
        self.grid = GridSettings::new(x, y, width, height);
        self.show_grid = true;
    }

    pub fn set_grid_from_selection(&mut self, x: i32, y: i32, width: u16, height: u16) {
        self.set_grid(x, y, width, height);
    }

    pub fn toggle_tiled(&mut self, axis: TiledAxis) {
        self.tiled = self.tiled.toggled(axis);
    }

    /// Returns the `[x, y, w, h]` sprite pixel bounds visible in `[vp_w, vp_h]`.
    pub fn visible_sprite_rect(
        &self,
        sprite_w: u16,
        sprite_h: u16,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Option<(i32, i32, u16, u16)> {
        self.visible_sprite_rect_with_ratio(sprite_w, sprite_h, [1, 1], viewport_w, viewport_h)
    }

    pub fn visible_sprite_rect_with_ratio(
        &self,
        sprite_w: u16,
        sprite_h: u16,
        pixel_ratio: [u8; 2],
        viewport_w: f32,
        viewport_h: f32,
    ) -> Option<(i32, i32, u16, u16)> {
        if sprite_w == 0 || sprite_h == 0 || viewport_w <= 0.0 || viewport_h <= 0.0 {
            return None;
        }
        let [sx, sy] = self.pixel_scale(pixel_ratio);
        let half_vp = [viewport_w * 0.5, viewport_h * 0.5];
        let half_sprite = [
            f32::from(sprite_w) * sx * 0.5,
            f32::from(sprite_h) * sy * 0.5,
        ];
        let min_x = ((-half_vp[0] - self.scroll[0] + half_sprite[0]) / sx)
            .floor()
            .clamp(0.0, f32::from(sprite_w)) as i32;
        let min_y = ((-half_vp[1] - self.scroll[1] + half_sprite[1]) / sy)
            .floor()
            .clamp(0.0, f32::from(sprite_h)) as i32;
        let max_x = ((half_vp[0] - self.scroll[0] + half_sprite[0]) / sx)
            .ceil()
            .clamp(0.0, f32::from(sprite_w)) as i32;
        let max_y = ((half_vp[1] - self.scroll[1] + half_sprite[1]) / sy)
            .ceil()
            .clamp(0.0, f32::from(sprite_h)) as i32;
        let w = u16::try_from((max_x - min_x).max(0)).ok()?;
        let h = u16::try_from((max_y - min_y).max(0)).ok()?;
        (w > 0 && h > 0).then_some((min_x, min_y, w, h))
    }
}

/// Computes grid line coordinates in sprite pixel space within `[min_px, max_px]`.
pub fn grid_line_coords(origin: i32, step: u16, min_px: i32, max_px: i32) -> Vec<i32> {
    if step == 0 || max_px < min_px {
        return Vec::new();
    }
    let step = i32::from(step);
    let first_k = (min_px - origin).div_euclid(step);
    let mut coords = Vec::new();
    let mut value = origin + first_k * step;
    if value < min_px {
        value += step;
    }
    while value <= max_px && coords.len() < 4096 {
        coords.push(value);
        value += step;
    }
    coords
}

/// Computes visible tile index ranges around the primary `(0, 0)` sprite tile.
pub fn visible_tile_ranges(
    tile_w: f32,
    tile_h: f32,
    primary_min: [f32; 2],
    viewport_min: [f32; 2],
    viewport_max: [f32; 2],
    tiled: TiledAxis,
) -> (RangeInclusive<i32>, RangeInclusive<i32>) {
    let axis_range = |enabled: bool, size: f32, origin: f32, vp_min: f32, vp_max: f32| {
        if !enabled || size <= 0.0 || vp_max <= vp_min {
            return 0..=0;
        }
        let start = ((vp_min - origin) / size)
            .floor()
            .clamp(-MAX_VISIBLE_TILES_PER_AXIS as f32, 0.0) as i32;
        let end =
            (((vp_max - origin) / size).ceil() as i32 - 1).clamp(0, MAX_VISIBLE_TILES_PER_AXIS);
        start..=end
    };
    (
        axis_range(
            tiled.has_x(),
            tile_w,
            primary_min[0],
            viewport_min[0],
            viewport_max[0],
        ),
        axis_range(
            tiled.has_y(),
            tile_h,
            primary_min[1],
            viewport_min[1],
            viewport_max[1],
        ),
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewState {
    pub open: bool,
    pub centered: bool,
    pub zoom: f32,
    pub scroll: [f32; 2],
    pub playing: bool,
}

impl Default for PreviewState {
    fn default() -> Self {
        Self {
            open: false,
            centered: true,
            zoom: 1.0,
            scroll: [0.0, 0.0],
            playing: false,
        }
    }
}

impl PreviewState {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn center(&mut self) {
        self.centered = true;
        self.scroll = [0.0, 0.0];
    }

    pub fn zoom_in(&mut self) {
        self.zoom = step_zoom_in(self.zoom);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = step_zoom_out(self.zoom);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FullscreenPreviewState {
    pub active: bool,
    pub zoom: f32,
    pub scroll: [f32; 2],
    /// `None` means checkerboard; `Some(i)` selects palette entry `i`.
    pub bg_index: Option<usize>,
}

impl Default for FullscreenPreviewState {
    fn default() -> Self {
        Self {
            active: false,
            zoom: 4.0,
            scroll: [0.0, 0.0],
            bg_index: None,
        }
    }
}

impl FullscreenPreviewState {
    pub fn open(&mut self, zoom: f32, scroll: [f32; 2]) {
        self.active = true;
        self.zoom = clamp_zoom(zoom);
        self.scroll = scroll;
        self.bg_index = None;
    }

    pub fn close(&mut self) {
        self.active = false;
    }

    pub fn next_bg(&mut self, palette_len: usize) {
        if palette_len == 0 {
            self.bg_index = None;
            return;
        }
        self.bg_index = match self.bg_index {
            None => Some(0),
            Some(index) if index + 1 < palette_len => Some(index + 1),
            Some(index) => Some(index),
        };
    }

    pub fn prev_bg(&mut self) {
        self.bg_index = match self.bg_index {
            None | Some(0) => None,
            Some(index) => Some(index - 1),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_ladder_steps_match_libresprite_fractions() {
        let mut z = 1.0;
        z = step_zoom_in(z);
        assert_eq!(z, 2.0);
        z = step_zoom_in(z);
        assert_eq!(z, 3.0);
        z = step_zoom_out(1.0);
        assert_eq!(z, 0.5);
        z = step_zoom_out(z);
        assert!((z - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(step_zoom_in(MAX_ZOOM), MAX_ZOOM);
        assert_eq!(step_zoom_out(MIN_ZOOM), MIN_ZOOM);
    }

    #[test]
    fn zoom_around_keeps_pointer_sprite_pixel_stationary() {
        let mut view = ViewState::with_zoom(4.0);
        view.scroll = [20.0, -12.0];
        let anchor = [60.0, 28.0];
        let before_sprite_x = (anchor[0] - view.scroll[0]) / view.zoom;
        let before_sprite_y = (anchor[1] - view.scroll[1]) / view.zoom;

        view.zoom_around(8.0, anchor);
        let after_sprite_x = (anchor[0] - view.scroll[0]) / view.zoom;
        let after_sprite_y = (anchor[1] - view.scroll[1]) / view.zoom;

        assert!((before_sprite_x - after_sprite_x).abs() < 1e-5);
        assert!((before_sprite_y - after_sprite_y).abs() < 1e-5);
    }

    #[test]
    fn scroll_center_and_fit_handle_normal_and_degenerate_viewports() {
        let mut view = ViewState::with_zoom(8.0);
        view.scroll_by(42.5, -17.0);
        assert_eq!(view.scroll, [42.5, -17.0]);
        view.scroll_center();
        assert_eq!(view.scroll, [0.0, 0.0]);

        view.fit_to_viewport(32, 16, 320.0, 320.0);
        assert_eq!(view.zoom, 10.0);
        assert_eq!(view.scroll, [0.0, 0.0]);

        assert_eq!(fit_zoom(0, 16, 100.0, 100.0), 1.0);
        assert_eq!(fit_zoom(16, 16, 0.0, 100.0), 1.0);
    }

    #[test]
    fn custom_grid_selection_snap_and_line_generation() {
        let mut view = ViewState::default();
        assert!(!view.show_grid);
        view.set_grid_from_selection(3, 5, 8, 4);
        assert!(view.show_grid);
        assert_eq!(view.grid, GridSettings::new(3, 5, 8, 4));
        // ClosestGridVertex parity with LibreSprite: rem <= step/2 stays at lower grid line,
        // rem > step/2 snaps to next grid line.
        assert_eq!(view.grid.snap_point(6, 7), (3, 5));
        assert_eq!(view.grid.snap_point(7, 7), (3, 5));
        assert_eq!(view.grid.snap_point(8, 8), (11, 9));
        assert_eq!(view.grid.snap_point(10, 8), (11, 9));
        assert_eq!(view.grid.snap_point(11, 9), (11, 9));
        assert_eq!(view.grid.snap_point(-1, 4), (-5, 5));
        assert_eq!(view.grid.snap_point(0, 2), (3, 1));

        assert_eq!(grid_line_coords(3, 8, 0, 20), vec![3, 11, 19]);
        assert_eq!(grid_line_coords(0, 0, 0, 10), Vec::<i32>::new());

        let zero_dim = GridSettings::new(0, 0, 0, 0);
        assert_eq!((zero_dim.width, zero_dim.height), (1, 1));
    }

    #[test]
    fn tiled_ranges_only_expand_enabled_axes_and_cap_bounds() {
        let (rx, ry) = visible_tile_ranges(
            32.0,
            32.0,
            [100.0, 100.0],
            [0.0, 0.0],
            [200.0, 200.0],
            TiledAxis::X,
        );
        assert_eq!(ry, 0..=0);
        assert!(rx.contains(&-4) && rx.contains(&0) && rx.contains(&3));

        let (bx, by) = visible_tile_ranges(
            1.0,
            1.0,
            [0.0, 0.0],
            [-10_000.0, -10_000.0],
            [10_000.0, 10_000.0],
            TiledAxis::Both,
        );
        assert_eq!(*bx.start(), -MAX_VISIBLE_TILES_PER_AXIS);
        assert_eq!(*by.end(), MAX_VISIBLE_TILES_PER_AXIS);
    }

    #[test]
    fn fullscreen_preview_background_cycles_checkerboard_and_palette() {
        let mut fs = FullscreenPreviewState::default();
        fs.open(8.0, [10.0, -5.0]);
        assert!(fs.active);
        assert_eq!(fs.bg_index, None);

        fs.next_bg(3);
        assert_eq!(fs.bg_index, Some(0));
        fs.next_bg(3);
        assert_eq!(fs.bg_index, Some(1));
        fs.next_bg(3);
        assert_eq!(fs.bg_index, Some(2));
        fs.next_bg(3);
        assert_eq!(fs.bg_index, Some(2));

        fs.prev_bg();
        assert_eq!(fs.bg_index, Some(1));
        fs.prev_bg();
        assert_eq!(fs.bg_index, Some(0));
        fs.prev_bg();
        assert_eq!(fs.bg_index, None);
    }

    #[test]
    fn view_draws_non_square_pixels() {
        let mut view = ViewState::with_zoom(4.0);
        // 2:1 doubles screen width while keeping screen height unchanged.
        assert_eq!(view.pixel_scale([2, 1]), [8.0, 4.0]);
        assert_eq!(view.sprite_display_size(10, 6, [2, 1]), [80.0, 24.0]);
        // 1:2 doubles screen height while keeping screen width unchanged.
        assert_eq!(view.pixel_scale([1, 2]), [4.0, 8.0]);
        assert_eq!(view.sprite_display_size(10, 6, [1, 2]), [40.0, 48.0]);
        // Zero ratio bytes fall back to 1:1.
        assert_eq!(view.pixel_scale([0, 0]), [4.0, 4.0]);

        // fit_to_viewport_with_ratio accounts for non-square aspect ratio.
        view.fit_to_viewport_with_ratio(10, 10, [2, 1], 160.0, 160.0);
        assert_eq!(view.zoom, 8.0);
        assert_eq!(view.sprite_display_size(10, 10, [2, 1]), [160.0, 80.0]);

        // visible_sprite_rect_with_ratio maps screen viewport back through scaled axes.
        let scrolled = ViewState::with_zoom(4.0);
        let vis = scrolled
            .visible_sprite_rect_with_ratio(20, 10, [2, 1], 80.0, 40.0)
            .unwrap();
        assert_eq!(vis, (5, 0, 10, 10));
    }

    #[test]
    fn pixel_ratio_options_and_snapping() {
        // Screen pointer mapping divides by pixel_scale([2, 1]) = [8.0, 4.0], so
        // 16 screen pixels horizontally equals 2 sprite pixels.
        let mut view = ViewState::with_zoom(4.0);
        view.set_grid(0, 0, 4, 4);
        view.snap_to_grid = false;
        assert_eq!(
            view.screen_to_sprite_with_ratio(16, 16, [2, 1], [100.0, 50.0], [117.0, 59.0]),
            (2, 2)
        );
        // Snapping operates in sprite pixels (grid step 4 -> 0 vs 4), not screen pixels.
        view.snap_to_grid = true;
        // Screen offset +25px at scale_x=8 -> sprite x=3 (rem 3 > 4/2 => snaps to sprite x=4).
        // Screen offset +7px at scale_y=4 -> sprite y=1 (rem 1 <= 4/2 => snaps to sprite y=0).
        assert_eq!(
            view.screen_to_sprite_with_ratio(16, 16, [2, 1], [100.0, 50.0], [125.0, 57.0]),
            (4, 0)
        );
    }
}
