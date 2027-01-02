// SPDX-License-Identifier: GPL-2.0-only

//! The view of one face panel: the wheel always zooms at the mouse, and the face is fitted
//! only until the user zooms.

use egui::{Pos2, Rect, Vec2};

use crate::view::{ViewState, ZOOM_SCALES, closest_zoom_index, zoom_value};

/// Precise wheel units per zoom step.
pub const PRECISE_UNITS_PER_STEP: f64 = 4.0;

/// One wheel event over a panel. A positive `dy` points away from the user.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    pub dx: f32,
    pub dy: f32,
    /// A high-resolution delta from a touchpad or a free-spinning wheel.
    pub precise: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What a wheel event did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelOutcome {
    /// The zoom changed to this value, keeping the point under the mouse.
    Zoomed(f32),
    /// The face scrolled horizontally by this many screen pixels.
    Scrolled(f32),
    /// Alt+wheel: the host steps the colour by this much.
    Color(i32),
    /// Taken without effect, such as a partial precise step.
    Swallowed,
}

/// What a viewport resize did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resized {
    /// The face was fitted to the new viewport.
    Fitted,
    /// The face was centred again with its zoom kept.
    Centered,
    /// Nothing: same size, or a panel is busy.
    Unchanged,
}

/// Zoom and scroll of one face panel.
#[derive(Clone, Debug, Default)]
pub struct PanelView {
    pub view: ViewState,
    accum: f64,
    user_zoomed: bool,
    viewport: Option<[f32; 2]>,
}

impl PanelView {
    /// Whether the user zoomed, which turns auto-fit off.
    pub fn user_zoomed(&self) -> bool {
        self.user_zoomed
    }

    /// Handles a wheel event. `anchor` is the mouse relative to the viewport centre.
    pub fn wheel(&mut self, wheel: Wheel, anchor: Vec2) -> WheelOutcome {
        if wheel.alt {
            let along = if wheel.dy != 0.0 { wheel.dy } else { wheel.dx };
            return match along.partial_cmp(&0.0) {
                Some(std::cmp::Ordering::Greater) => WheelOutcome::Color(1),
                Some(std::cmp::Ordering::Less) => WheelOutcome::Color(-1),
                _ => WheelOutcome::Swallowed,
            };
        }
        if wheel.shift || wheel.dx != 0.0 {
            let dx = if wheel.dx != 0.0 { wheel.dx } else { wheel.dy };
            self.view.scroll_by(dx, 0.0);
            return WheelOutcome::Scrolled(dx);
        }
        let step = if wheel.precise {
            self.accum += f64::from(wheel.dy) / PRECISE_UNITS_PER_STEP;
            if self.accum.abs() < 1.0 {
                return WheelOutcome::Swallowed;
            }
            let step = self.accum.trunc();
            self.accum -= step;
            step as i64
        } else if wheel.dy > 0.0 {
            1
        } else if wheel.dy < 0.0 {
            -1
        } else {
            return WheelOutcome::Swallowed;
        };
        let last = ZOOM_SCALES.len() as i64 - 1;
        let index = (closest_zoom_index(self.view.zoom) as i64 + step).clamp(0, last);
        self.view.zoom_around(
            zoom_value(ZOOM_SCALES[index as usize]),
            [anchor.x, anchor.y],
        );
        self.user_zoomed = true;
        WheelOutcome::Zoomed(self.view.zoom)
    }

    /// Follows a viewport resize. The face is fitted while the user has not zoomed, and
    /// otherwise centred with its zoom kept. Nothing happens while a panel is busy, so a Move
    /// or a stroke keeps its view.
    pub fn resize(&mut self, viewport: Vec2, face: (u16, u16), busy: bool) -> Resized {
        let size = [viewport.x, viewport.y];
        if busy || self.viewport == Some(size) {
            return Resized::Unchanged;
        }
        self.viewport = Some(size);
        if self.user_zoomed {
            self.view.scroll_center();
            Resized::Centered
        } else {
            self.view
                .fit_to_viewport(face.0, face.1, viewport.x, viewport.y);
            Resized::Fitted
        }
    }

    /// Centres the face again without changing the zoom, as after a splitter drag.
    pub fn recenter(&mut self, busy: bool) -> bool {
        if busy {
            return false;
        }
        self.view.scroll_center();
        true
    }

    /// Fits the face again and turns auto-fit back on, as after a focus switch.
    pub fn refit(&mut self, viewport: Vec2, face: (u16, u16)) {
        self.viewport = Some([viewport.x, viewport.y]);
        self.user_zoomed = false;
        self.view
            .fit_to_viewport(face.0, face.1, viewport.x, viewport.y);
    }

    /// Where the face is drawn inside `viewport`.
    pub fn face_rect(&self, viewport: Rect, face: (u16, u16)) -> Rect {
        let size = Vec2::new(f32::from(face.0), f32::from(face.1)) * self.view.zoom;
        let center = viewport.center() + Vec2::new(self.view.scroll[0], self.view.scroll[1]);
        Rect::from_center_size(center, size)
    }
}

/// Strips that cover `viewport` outside `face`, so neighbouring faces never show: above,
/// below, left and right. Empty strips are left out.
pub fn cover_strips(viewport: Rect, face: Rect) -> Vec<Rect> {
    let top = face.top().clamp(viewport.top(), viewport.bottom());
    let bottom = face.bottom().clamp(viewport.top(), viewport.bottom());
    let left = face.left().clamp(viewport.left(), viewport.right());
    let right = face.right().clamp(viewport.left(), viewport.right());
    [
        Rect::from_min_max(viewport.min, Pos2::new(viewport.right(), top)),
        Rect::from_min_max(Pos2::new(viewport.left(), bottom), viewport.max),
        Rect::from_min_max(Pos2::new(viewport.left(), top), Pos2::new(left, bottom)),
        Rect::from_min_max(Pos2::new(right, top), Pos2::new(viewport.right(), bottom)),
    ]
    .into_iter()
    .filter(|strip| strip.width() > 0.0 && strip.height() > 0.0)
    .collect()
}
