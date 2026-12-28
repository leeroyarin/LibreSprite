// SPDX-License-Identifier: GPL-2.0-only

//! When screenshots are taken.

use crate::event::ShotReason;

/// A screenshot is taken this long after its trigger, so the UI has repainted.
pub const SHOT_DELAY_MS: u64 = 150;
/// At most one screenshot per this many milliseconds, unless forced.
pub const SHOT_MIN_GAP_MS: u64 = 500;
/// Drag samples are written at most this often.
pub const DRAG_EVERY_MS: u64 = 60;

/// The pending screenshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShotSchedule {
    due: Option<(u64, ShotReason)>,
    last: Option<u64>,
}

impl ShotSchedule {
    /// Asks for a screenshot at `now` + [`SHOT_DELAY_MS`], and no sooner than
    /// [`SHOT_MIN_GAP_MS`] after the last one unless `force`. An earlier or forced request
    /// replaces a pending one; a later one leaves it.
    pub fn request(&mut self, now: u64, reason: ShotReason, force: bool) {
        let mut due = now + SHOT_DELAY_MS;
        if !force && let Some(last) = self.last {
            due = due.max(last + SHOT_MIN_GAP_MS);
        }
        if force || self.due.is_none_or(|(pending, _)| due < pending) {
            self.due = Some((due, reason));
        }
    }

    /// The reason of the screenshot due at `now`, which is then taken.
    pub fn take(&mut self, now: u64) -> Option<ShotReason> {
        let (due, reason) = self.due?;
        if now < due {
            return None;
        }
        self.due = None;
        self.last = Some(now);
        Some(reason)
    }

    /// When the pending screenshot is due.
    pub fn due(&self) -> Option<u64> {
        self.due.map(|(due, _)| due)
    }

    pub fn clear(&mut self) {
        self.due = None;
    }
}
