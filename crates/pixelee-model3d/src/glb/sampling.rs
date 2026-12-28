// SPDX-License-Identifier: GPL-2.0-only

//! Picks the clip times a bake renders and how long each output frame lasts.

use super::issue::{self, Result, require};

/// Longest output timeline, in milliseconds.
pub const MAX_DURATION: i64 = 2_400_000;
/// Most frames one bake may hold.
pub const MAX_FRAMES: usize = 256;
/// Most bytes the frames of one bake may hold together.
pub const MAX_BAKE_BYTES: usize = 128 * 1024 * 1024;

/// Which part of a clip to bake. Times are in clip milliseconds; `speed` scales playback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub start: f64,
    pub end: f64,
    pub speed: f64,
    pub fps: i32,
    /// 0 picks the count from `fps`.
    pub export_frames: i32,
    pub looping: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 1000.0,
            speed: 1.0,
            fps: 12,
            export_frames: 0,
            looping: true,
        }
    }
}

/// One output frame: when it starts on the output timeline, the clip time it shows, and its duration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub time: f64,
    pub clip_time: f64,
    pub duration: i32,
}

impl Timing {
    /// The output timeline length in milliseconds, or 0 when the range or speed is unusable.
    pub fn duration(&self) -> i32 {
        if self.speed.is_nan()
            || self.speed <= 0.0
            || self.end.is_nan()
            || self.start.is_nan()
            || self.end <= self.start
        {
            return 0;
        }
        let total = ((self.end - self.start) / self.speed).round();
        if total.is_nan() {
            return 0;
        }
        (total as i64).clamp(1, MAX_DURATION) as i32
    }

    /// The frames to render at `width × height`.
    pub fn samples(&self, width: u32, height: u32) -> Result<Vec<Sample>> {
        let total = self.duration();
        require(
            total > 0 && (1..=60).contains(&self.fps) && (0..=256).contains(&self.export_frames),
            issue::TIMING,
        )?;
        let total = f64::from(total);
        let count = if self.export_frames > 0 {
            self.export_frames as usize
        } else {
            ((total * f64::from(self.fps) / 1000.0).ceil() as usize).max(1)
        };
        let fits = count <= MAX_FRAMES
            && (8..=512).contains(&width)
            && (8..=512).contains(&height)
            && count * width as usize * height as usize * 4 <= MAX_BAKE_BYTES;
        require(fits, issue::BAKE_SIZE)?;
        let include_end = self.export_frames > 0 && !self.looping && count > 1;
        let n = count as f64;
        Ok((0..count)
            .map(|i| {
                let i = i as f64;
                let time = if include_end {
                    i * total / (n - 1.0)
                } else {
                    i * total / n
                };
                let next = (i + 1.0) * total / n;
                Sample {
                    time,
                    clip_time: self.start + time * self.speed,
                    duration: ((next.round() - time.round()) as i32).max(1),
                }
            })
            .collect())
    }
}
