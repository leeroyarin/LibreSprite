// SPDX-License-Identifier: GPL-2.0-only

//! The recorder's sense of time, given by the frontend.

use std::sync::{Arc, Mutex, PoisonError};

/// A local wall-clock time to the second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    /// `YYYYMMDD-HHMMSS`, a session folder's name.
    pub fn folder_name(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// `HH:MM:SS`, as in each line's `time`.
    pub fn clock_text(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

/// Monotonic milliseconds and the local wall time.
pub trait Clock {
    /// Milliseconds from any fixed start; never decreases.
    fn now_ms(&self) -> u64;
    fn local(&self) -> LocalTime;
}

/// A clock set by hand, for tests and headless runs. Clones share one time.
#[derive(Clone, Debug, Default)]
pub struct ManualClock {
    time: Arc<Mutex<(u64, LocalTime)>>,
}

impl ManualClock {
    pub fn new(ms: u64, local: LocalTime) -> Self {
        Self {
            time: Arc::new(Mutex::new((ms, local))),
        }
    }

    /// Moves the monotonic time on by `ms`.
    pub fn advance(&self, ms: u64) {
        self.lock().0 += ms;
    }

    /// Sets the monotonic time, for testing a clock that misbehaves.
    pub fn set_ms(&self, ms: u64) {
        self.lock().0 = ms;
    }

    pub fn set_local(&self, local: LocalTime) {
        self.lock().1 = local;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, LocalTime)> {
        self.time.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.lock().0
    }

    fn local(&self) -> LocalTime {
        self.lock().1
    }
}
