// SPDX-License-Identifier: GPL-2.0-only

//! Brush dynamics and the stabilizer of the freehand brush tools.

use crate::Position;
use pixelee_core::Rgba;

/// What the pointer reports besides its position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sensor {
    /// Pen pressure from 0 to 1, or `None` for a mouse.
    pub pressure: Option<f32>,
    /// Pointer speed from 0 to 1 as [`VelocityMeter`] measures it, or `None`
    /// when it is unknown.
    pub velocity: Option<f32>,
}

/// Which sensor drives a dynamics row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DynamicsSource {
    #[default]
    Off,
    Pressure,
    Velocity,
}

/// How much sensor input a row needs: input at or below `low` gives the
/// minimum, input at or above `high` gives the maximum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Threshold {
    low: f32,
    high: f32,
}

impl Default for Threshold {
    fn default() -> Self {
        Self {
            low: 0.0,
            high: 1.0,
        }
    }
}

impl Threshold {
    /// Both ends are clamped to 0..=1 and put in order.
    pub fn new(low: f32, high: f32) -> Self {
        let clamp = |value: f32| {
            if value.is_nan() {
                0.0
            } else {
                value.clamp(0.0, 1.0)
            }
        };
        let (low, high) = (clamp(low), clamp(high));
        Self {
            low: low.min(high),
            high: low.max(high),
        }
    }

    pub fn low(self) -> f32 {
        self.low
    }

    pub fn high(self) -> f32 {
        self.high
    }

    /// Where `input` falls between the ends, from 0 to 1. Equal ends act as
    /// a switch.
    pub fn apply(self, input: f32) -> f32 {
        if input >= self.high {
            1.0
        } else if input <= self.low {
            0.0
        } else {
            (input - self.low) / (self.high - self.low)
        }
    }
}

/// The stabilizer distance range, in sprite pixels.
pub const STABILIZER_DISTANCE: std::ops::RangeInclusive<u16> = 1..=64;
/// The minimum angle range, in degrees.
pub const MIN_ANGLE: std::ops::RangeInclusive<i32> = -180..=180;

/// The dynamics settings of a freehand brush tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dynamics {
    stabilizer: bool,
    stabilizer_distance: u16,
    size: DynamicsSource,
    angle: DynamicsSource,
    gradient: DynamicsSource,
    pressure_threshold: Threshold,
    velocity_threshold: Threshold,
    min_size: u16,
    min_angle: i32,
}

impl Default for Dynamics {
    fn default() -> Self {
        Self {
            stabilizer: false,
            stabilizer_distance: 8,
            size: DynamicsSource::Off,
            angle: DynamicsSource::Off,
            gradient: DynamicsSource::Off,
            pressure_threshold: Threshold::default(),
            velocity_threshold: Threshold::default(),
            min_size: 1,
            min_angle: 0,
        }
    }
}

impl Dynamics {
    pub fn stabilizer(&self) -> bool {
        self.stabilizer
    }

    pub fn set_stabilizer(&mut self, on: bool) {
        self.stabilizer = on;
    }

    pub fn stabilizer_distance(&self) -> u16 {
        self.stabilizer_distance
    }

    /// Clamped to [`STABILIZER_DISTANCE`].
    pub fn set_stabilizer_distance(&mut self, distance: u16) {
        self.stabilizer_distance =
            distance.clamp(*STABILIZER_DISTANCE.start(), *STABILIZER_DISTANCE.end());
    }

    pub fn size(&self) -> DynamicsSource {
        self.size
    }

    pub fn set_size(&mut self, source: DynamicsSource) {
        self.size = source;
    }

    pub fn angle(&self) -> DynamicsSource {
        self.angle
    }

    pub fn set_angle(&mut self, source: DynamicsSource) {
        self.angle = source;
    }

    pub fn gradient(&self) -> DynamicsSource {
        self.gradient
    }

    pub fn set_gradient(&mut self, source: DynamicsSource) {
        self.gradient = source;
    }

    pub fn pressure_threshold(&self) -> Threshold {
        self.pressure_threshold
    }

    pub fn set_pressure_threshold(&mut self, threshold: Threshold) {
        self.pressure_threshold = threshold;
    }

    pub fn velocity_threshold(&self) -> Threshold {
        self.velocity_threshold
    }

    pub fn set_velocity_threshold(&mut self, threshold: Threshold) {
        self.velocity_threshold = threshold;
    }

    pub fn min_size(&self) -> u16 {
        self.min_size
    }

    /// Clamped to the brush size range.
    pub fn set_min_size(&mut self, size: u16) {
        self.min_size = size.clamp(pixelee_core::brush::MIN_SIZE, pixelee_core::brush::MAX_SIZE);
    }

    pub fn min_angle(&self) -> i32 {
        self.min_angle
    }

    /// Clamped to [`MIN_ANGLE`].
    pub fn set_min_angle(&mut self, angle: i32) {
        self.min_angle = angle.clamp(*MIN_ANGLE.start(), *MIN_ANGLE.end());
    }

    /// Whether any row uses a sensor.
    pub fn uses_sensor(&self) -> bool {
        [self.size, self.angle, self.gradient]
            .iter()
            .any(|source| *source != DynamicsSource::Off)
    }

    /// How far a row is from its minimum (0) to its maximum (1). A row
    /// that is off, or whose sensor has no reading, gives the maximum.
    pub fn level(&self, source: DynamicsSource, sensor: Sensor) -> f32 {
        let reading = match source {
            DynamicsSource::Off => None,
            DynamicsSource::Pressure => sensor
                .pressure
                .map(|value| (value, self.pressure_threshold)),
            DynamicsSource::Velocity => sensor
                .velocity
                .map(|value| (value, self.velocity_threshold)),
        };
        reading.map_or(1.0, |(value, threshold)| threshold.apply(value))
    }

    /// The brush size for `sensor`, from the minimum size to `size`.
    pub fn brush_size(&self, size: u16, sensor: Sensor) -> u16 {
        let level = self.level(self.size, sensor);
        lerp(f32::from(self.min_size), f32::from(size), level).round() as u16
    }

    /// The brush angle for `sensor`, from the minimum angle to `angle`.
    pub fn brush_angle(&self, angle: i32, sensor: Sensor) -> i32 {
        let level = self.level(self.angle, sensor);
        lerp(self.min_angle as f32, angle as f32, level).round() as i32
    }

    /// The paint color for `sensor`, from `low` to `high`.
    pub fn color(&self, low: Rgba, high: Rgba, sensor: Sensor) -> Rgba {
        let level = self.level(self.gradient, sensor);
        std::array::from_fn(|channel| {
            lerp(f32::from(low[channel]), f32::from(high[channel]), level).round() as u8
        })
    }
}

fn lerp(from: f32, to: f32, level: f32) -> f32 {
    from + (to - from) * level
}

/// Keeps the painted point a distance behind the pointer, like a rope.
#[derive(Clone, Debug)]
pub struct Stabilizer {
    distance: f32,
    at: (f32, f32),
    shown: Position,
}

impl Stabilizer {
    /// Starts at `at`.
    pub fn new(distance: u16, at: Position) -> Self {
        Self {
            distance: f32::from(distance),
            at: (at.0 as f32, at.1 as f32),
            shown: at,
        }
    }

    /// The painted point.
    pub fn position(&self) -> Position {
        self.shown
    }

    /// Pulls the painted point towards `pointer` until it is within the
    /// distance. Returns the new painted pixel, or `None` when it stays on
    /// the same pixel.
    pub fn follow(&mut self, pointer: Position) -> Option<Position> {
        let dx = pointer.0 as f32 - self.at.0;
        let dy = pointer.1 as f32 - self.at.1;
        let length = dx.hypot(dy);
        if length <= self.distance {
            return None;
        }
        let pull = (length - self.distance) / length;
        self.at = (self.at.0 + dx * pull, self.at.1 + dy * pull);
        let shown = (self.at.0.round() as i32, self.at.1.round() as i32);
        (shown != self.shown).then(|| {
            self.shown = shown;
            shown
        })
    }
}

/// Measures pointer speed for the velocity sensor.
#[derive(Clone, Debug, Default)]
pub struct VelocityMeter {
    last: Option<((f32, f32), f64)>,
    value: f32,
}

impl VelocityMeter {
    /// Screen points per second that count as full velocity.
    pub const FULL_SPEED: f32 = 1000.0;

    /// Starts a stroke at `at` (screen points) and `time` (seconds). A
    /// stroke starts at no velocity.
    pub fn press(&mut self, at: (f32, f32), time: f64) -> f32 {
        self.last = Some((at, time));
        self.value = 0.0;
        self.value
    }

    /// Adds a sample and returns the velocity from 0 to 1. Each sample moves
    /// the value halfway to its own speed; samples without time passing
    /// keep it.
    pub fn movement(&mut self, at: (f32, f32), time: f64) -> f32 {
        let Some((last, last_time)) = self.last else {
            return self.press(at, time);
        };
        let elapsed = time - last_time;
        if elapsed <= 0.0 {
            return self.value;
        }
        let speed = (at.0 - last.0).hypot(at.1 - last.1) / elapsed as f32;
        let target = (speed / Self::FULL_SPEED).min(1.0);
        self.value += (target - self.value) * 0.5;
        self.last = Some((at, time));
        self.value
    }
}
