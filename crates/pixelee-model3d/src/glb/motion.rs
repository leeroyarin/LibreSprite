// SPDX-License-Identifier: GPL-2.0-only

//! Motion keys: position, rotation and scale tracks on the output timeline, and their editing.

use super::issue::{self, Result};
use super::math::Vec3;
use super::render::Settings;

/// Most keys one track may hold.
pub const MAX_KEYS: usize = 256;

/// A track value at a time in whole milliseconds on the output timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionKey {
    pub time: i32,
    pub value: Vec3,
}

/// Position moves the model, rotation holds Euler degrees, and scale uses its x component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Position,
    Rotation,
    Scale,
}

/// The keys around `time` and how far between them it is; `default` when there are none.
pub(crate) fn interval(keys: &[MotionKey], time: f64, default: Vec3) -> (Vec3, Vec3, f32) {
    let next = keys.partition_point(|k| f64::from(k.time) <= time);
    match (next.checked_sub(1).map(|i| keys[i]), keys.get(next)) {
        (None, None) => (default, default, 0.0),
        (None, Some(b)) => (b.value, b.value, 0.0),
        (Some(a), None) => (a.value, a.value, 0.0),
        (Some(a), Some(b)) => {
            let t = (time - f64::from(a.time)) / f64::from(b.time - a.time);
            (a.value, b.value, t as f32)
        }
    }
}

/// The linear blend of an interval.
pub(crate) fn lerp((a, b, t): (Vec3, Vec3, f32)) -> Vec3 {
    [0, 1, 2].map(|k| a[k] * (1.0 - t) + b[k] * t)
}

impl Settings {
    pub fn track(&self, track: Track) -> &[MotionKey] {
        match track {
            Track::Position => &self.position,
            Track::Rotation => &self.rotation,
            Track::Scale => &self.scale,
        }
    }

    pub fn track_mut(&mut self, track: Track) -> &mut Vec<MotionKey> {
        match track {
            Track::Position => &mut self.position,
            Track::Rotation => &mut self.rotation,
            Track::Scale => &mut self.scale,
        }
    }

    /// Sets the key at `time`, replacing the value of a key already there, and returns its
    /// index. Scale keys keep only x.
    pub fn set_key(&mut self, track: Track, time: i32, value: Vec3) -> usize {
        let value = if track == Track::Scale {
            [value[0], 0.0, 0.0]
        } else {
            value
        };
        let keys = self.track_mut(track);
        let at = keys.partition_point(|k| k.time < time);
        match keys.get_mut(at) {
            Some(key) if key.time == time => key.value = value,
            _ => keys.insert(at, MotionKey { time, value }),
        }
        at
    }

    /// Moves key `index` to `time` and returns its new index, or `None` when there is no such
    /// key. Fails when another key holds `time`, leaving the track unchanged.
    pub fn move_key(&mut self, track: Track, index: usize, time: i32) -> Result<Option<usize>> {
        let keys = self.track_mut(track);
        if index >= keys.len() {
            return Ok(None);
        }
        if keys
            .iter()
            .enumerate()
            .any(|(i, k)| i != index && k.time == time)
        {
            return Err(issue::ModelIssue::new(issue::KEY_EXISTS));
        }
        let value = keys.remove(index).value;
        let at = keys.partition_point(|k| k.time < time);
        keys.insert(at, MotionKey { time, value });
        Ok(Some(at))
    }

    pub fn remove_key(&mut self, track: Track, index: usize) -> Option<MotionKey> {
        let keys = self.track_mut(track);
        (index < keys.len()).then(|| keys.remove(index))
    }
}
