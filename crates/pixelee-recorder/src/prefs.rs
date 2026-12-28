// SPDX-License-Identifier: GPL-2.0-only

//! The recorder's preferences, section `[session_recorder]`.

/// The default size limit of the `usage` folder, in MiB.
pub const DEFAULT_MAX_SIZE_MB: i32 = 1000;
/// The smallest size limit that takes effect, in MiB.
pub const MIN_SIZE_MB: i32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecorderPrefs {
    pub enabled: bool,
    pub screenshots: bool,
    pub max_size_mb: i32,
}

impl Default for RecorderPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            screenshots: true,
            max_size_mb: DEFAULT_MAX_SIZE_MB,
        }
    }
}

impl RecorderPrefs {
    /// The size limit in bytes: `max_size_mb`, at least [`MIN_SIZE_MB`], in MiB.
    pub fn limit_bytes(&self) -> u64 {
        u64::from(self.max_size_mb.max(MIN_SIZE_MB).unsigned_abs()) * 1024 * 1024
    }
}
