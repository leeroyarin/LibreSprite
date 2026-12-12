// SPDX-License-Identifier: GPL-2.0-only

//! A Smart Object's fields as the property maps aseprite2 stores in files.

use super::{FrameTransform, SmartObject, SourceStamp, TimelineMapping, Transform};
use crate::fixmath::fixtof;
use crate::{PropertyMap, PropertyValue};

/// The property extension that holds a Smart Object's fields.
pub const PROPERTIES_EXTENSION: &str = "smart_object";
/// The property extension that holds per-frame transform overrides.
pub const OVERRIDES_EXTENSION: &str = "smart_object_frame_transforms";

impl SmartObject {
    /// The fields as the `smart_object` map. `relative_path` is written
    /// only when set and `had_cels` only when true. Besides aseprite2's
    /// whole seconds, the nanoseconds and size of the stamp are kept.
    pub fn to_properties(&self) -> PropertyMap {
        let frame = self.transform.frame;
        let (pivot_x, pivot_y) = self.transform.pivot;
        let size = |value: u32| PropertyValue::I32(i32::try_from(value).unwrap_or(i32::MAX));
        let mut map = PropertyMap::new();
        let mut put = |key: &str, value| {
            map.insert(key.to_owned(), value);
        };
        put("filepath", PropertyValue::String(self.filepath.clone()));
        if !self.relative_path.is_empty() {
            put(
                "relative_path",
                PropertyValue::String(self.relative_path.clone()),
            );
        }
        put("pos_x", PropertyValue::F64(frame.position.0));
        put("pos_y", PropertyValue::F64(frame.position.1));
        put("scale_x", PropertyValue::F64(frame.scale.0));
        put("scale_y", PropertyValue::F64(frame.scale.1));
        put("angle", PropertyValue::F64(frame.angle));
        put("flip_h", PropertyValue::Bool(frame.flip_h));
        put("flip_v", PropertyValue::Bool(frame.flip_v));
        put("pivot_x", PropertyValue::F64(pivot_x));
        put("pivot_y", PropertyValue::F64(pivot_y));
        put(
            "timeline_mapping",
            PropertyValue::String(mapping_name(self.mapping).to_owned()),
        );
        put(
            "animation_states",
            PropertyValue::String(self.animation_states.clone()),
        );
        put("src_w", size(self.source_size.0));
        put("src_h", size(self.source_size.1));
        put("last_modified", PropertyValue::I64(self.stamp.seconds));
        put("last_modified_nanos", PropertyValue::U32(self.stamp.nanos));
        put("file_size", PropertyValue::U64(self.stamp.length));
        if self.had_cels {
            put("had_cels", PropertyValue::Bool(true));
        }
        map
    }

    /// The frame overrides as the `smart_object_frame_transforms` map, keyed
    /// by the 0-based host frame, or `None` without overrides.
    pub fn overrides_to_properties(&self) -> Option<PropertyMap> {
        if self.overrides.is_empty() {
            return None;
        }
        let flag = |on: bool| PropertyValue::F64(if on { 1.0 } else { 0.0 });
        Some(
            self.overrides
                .iter()
                .map(|(frame, transform)| {
                    let values = vec![
                        PropertyValue::F64(transform.position.0),
                        PropertyValue::F64(transform.position.1),
                        PropertyValue::F64(transform.scale.0),
                        PropertyValue::F64(transform.scale.1),
                        PropertyValue::F64(transform.angle),
                        flag(transform.flip_h),
                        flag(transform.flip_v),
                    ];
                    (frame.to_string(), PropertyValue::Vector(values))
                })
                .collect(),
        )
    }

    /// A Smart Object read from its maps. A missing or malformed field keeps
    /// its default without affecting the others, and a malformed override
    /// is skipped.
    pub fn from_properties(object: Option<&PropertyMap>, overrides: Option<&PropertyMap>) -> Self {
        let empty = PropertyMap::new();
        let map = object.unwrap_or(&empty);
        let float = |key: &str| map.get(key).and_then(as_f64);
        let int = |key: &str| map.get(key).and_then(as_i64);
        let flag = |key: &str| map.get(key).and_then(as_bool);
        let text = |key: &str| match map.get(key) {
            Some(PropertyValue::String(value)) => Some(value.clone()),
            _ => None,
        };
        let mut result = Self::new(text("filepath").unwrap_or_default());
        result.relative_path = text("relative_path").unwrap_or_default();
        let default = Transform::default();
        let frame = FrameTransform {
            position: (
                float("pos_x").unwrap_or(default.frame.position.0),
                float("pos_y").unwrap_or(default.frame.position.1),
            ),
            scale: (
                float("scale_x").unwrap_or(default.frame.scale.0),
                float("scale_y").unwrap_or(default.frame.scale.1),
            ),
            angle: float("angle").unwrap_or(default.frame.angle),
            flip_h: flag("flip_h").unwrap_or(false),
            flip_v: flag("flip_v").unwrap_or(false),
        };
        let pivot = (
            float("pivot_x").unwrap_or(default.pivot.0),
            float("pivot_y").unwrap_or(default.pivot.1),
        );
        // Every value is finite here, so this cannot fail.
        let _ = result.set_transform(Transform { frame, pivot });
        result.mapping = match map.get("timeline_mapping") {
            Some(PropertyValue::String(name)) => mapping_from_name(name),
            Some(value) => as_i64(value).and_then(mapping_from_code),
            None => None,
        }
        .unwrap_or_default();
        result.animation_states = text("animation_states").unwrap_or_default();
        let size = |key: &str| {
            int(key)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0)
        };
        result.source_size = (size("src_w"), size("src_h"));
        result.stamp = SourceStamp {
            seconds: int("last_modified").unwrap_or(0),
            nanos: int("last_modified_nanos")
                .and_then(|value| u32::try_from(value).ok())
                .filter(|&nanos| nanos < 1_000_000_000)
                .unwrap_or(0),
            length: int("file_size")
                .and_then(|value| u64::try_from(value).ok())
                .unwrap_or(0),
        };
        result.had_cels = flag("had_cels").unwrap_or(false);
        for (key, value) in overrides.into_iter().flatten() {
            if let (Some(frame), Some(transform)) = (frame_key(key), frame_override(value)) {
                let _ = result.set_frame_override(frame, Some(transform));
            }
        }
        result
    }
}

fn mapping_name(mapping: TimelineMapping) -> &'static str {
    match mapping {
        TimelineMapping::Loop => "Loop",
        TimelineMapping::Hold => "Hold",
        TimelineMapping::Fixed => "Fixed",
    }
}

fn mapping_from_name(name: &str) -> Option<TimelineMapping> {
    [
        TimelineMapping::Loop,
        TimelineMapping::Hold,
        TimelineMapping::Fixed,
    ]
    .into_iter()
    .find(|&mapping| mapping_name(mapping) == name)
}

fn mapping_from_code(code: i64) -> Option<TimelineMapping> {
    match code {
        0 => Some(TimelineMapping::Loop),
        1 => Some(TimelineMapping::Hold),
        2 => Some(TimelineMapping::Fixed),
        _ => None,
    }
}

/// A decimal frame number with no sign, spaces or leading zeros.
fn frame_key(key: &str) -> Option<u16> {
    let frame: u16 = key.parse().ok()?;
    (frame.to_string() == key).then_some(frame)
}

/// Seven doubles: x, y, scale x, scale y, angle, flip H, flip V. Storing
/// the override refuses a non-finite value.
fn frame_override(value: &PropertyValue) -> Option<FrameTransform> {
    let PropertyValue::Vector(items) = value else {
        return None;
    };
    let values: Vec<f64> = items
        .iter()
        .map(|item| match item {
            PropertyValue::F64(value) => Some(*value),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let [x, y, scale_x, scale_y, angle, flip_h, flip_v] = values[..] else {
        return None;
    };
    Some(FrameTransform {
        position: (x, y),
        scale: (scale_x, scale_y),
        angle,
        flip_h: flip_h != 0.0,
        flip_v: flip_v != 0.0,
    })
}

/// Any finite number.
fn as_f64(value: &PropertyValue) -> Option<f64> {
    let number = match *value {
        PropertyValue::I8(v) => f64::from(v),
        PropertyValue::U8(v) => f64::from(v),
        PropertyValue::I16(v) => f64::from(v),
        PropertyValue::U16(v) => f64::from(v),
        PropertyValue::I32(v) => f64::from(v),
        PropertyValue::U32(v) => f64::from(v),
        PropertyValue::I64(v) => v as f64,
        PropertyValue::U64(v) => v as f64,
        PropertyValue::Fixed(v) => fixtof(v),
        PropertyValue::F32(v) => f64::from(v),
        PropertyValue::F64(v) => v,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

/// Any integer, or a whole finite number in the i64 range.
fn as_i64(value: &PropertyValue) -> Option<i64> {
    match *value {
        PropertyValue::I8(v) => Some(i64::from(v)),
        PropertyValue::U8(v) => Some(i64::from(v)),
        PropertyValue::I16(v) => Some(i64::from(v)),
        PropertyValue::U16(v) => Some(i64::from(v)),
        PropertyValue::I32(v) => Some(i64::from(v)),
        PropertyValue::U32(v) => Some(i64::from(v)),
        PropertyValue::I64(v) => Some(v),
        PropertyValue::U64(v) => i64::try_from(v).ok(),
        _ => {
            let number = as_f64(value)?;
            let whole = number.fract() == 0.0 && number.abs() < 9.0e18;
            whole.then_some(number as i64)
        }
    }
}

/// A bool, or any integer, where non-zero is true.
fn as_bool(value: &PropertyValue) -> Option<bool> {
    match value {
        PropertyValue::Bool(value) => Some(*value),
        PropertyValue::I8(_)
        | PropertyValue::U8(_)
        | PropertyValue::I16(_)
        | PropertyValue::U16(_)
        | PropertyValue::I32(_)
        | PropertyValue::U32(_)
        | PropertyValue::I64(_)
        | PropertyValue::U64(_) => as_i64(value).map(|value| value != 0),
        _ => None,
    }
}
