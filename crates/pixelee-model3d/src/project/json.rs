// SPDX-License-Identifier: GPL-2.0-only

//! The JSON forms aseprite2 writes (json11 compact and its pretty config layout) and the checked
//! field readers shared by scenes and configs.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::glb::issue::{self, ModelIssue, Result};
use crate::glb::math::Vec3;
use crate::glb::{Light, MotionKey};

/// A value to write. Objects keep their keys sorted, as json11 does.
pub enum Out {
    Null,
    Bool(bool),
    Int(i64),
    Num(f32),
    List(Vec<Out>),
    Object(BTreeMap<&'static str, Out>),
}

impl Out {
    pub fn vec(v: Vec3) -> Self {
        Self::List(v.into_iter().map(Self::Num).collect())
    }

    pub fn object<const N: usize>(items: [(&'static str, Out); N]) -> Self {
        Self::Object(items.into_iter().collect())
    }

    fn leaf(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(i) => out.push_str(&i.to_string()),
            // The shortest text that reads back as the same f32.
            Self::Num(n) if n.is_finite() => out.push_str(&n.to_string()),
            Self::Num(_) => out.push_str("null"),
            Self::List(_) | Self::Object(_) => unreachable!(),
        }
    }

    /// json11's dump: `{"a": 1, "b": [1, 2]}`.
    pub fn compact(&self, out: &mut String) {
        match self {
            Self::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    item.compact(out);
                }
                out.push(']');
            }
            Self::Object(items) => {
                out.push('{');
                for (i, (key, item)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&format!("\"{key}\": "));
                    item.compact(out);
                }
                out.push('}');
            }
            _ => self.leaf(out),
        }
    }

    /// Two-space indent, with lists of plain values kept on one line.
    pub fn pretty(&self, out: &mut String, indent: usize) {
        match self {
            Self::Object(items) if items.is_empty() => out.push_str("{}"),
            Self::Object(items) => {
                out.push_str("{\n");
                for (i, (key, item)) in items.iter().enumerate() {
                    out.push_str(&" ".repeat(indent + 2));
                    out.push_str(&format!("\"{key}\": "));
                    item.pretty(out, indent + 2);
                    if i + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&" ".repeat(indent));
                out.push('}');
            }
            Self::List(items) if items.is_empty() => out.push_str("[]"),
            Self::List(items)
                if items
                    .iter()
                    .all(|item| !matches!(item, Self::List(_) | Self::Object(_))) =>
            {
                self.compact(out)
            }
            Self::List(items) => {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    out.push_str(&" ".repeat(indent + 2));
                    item.pretty(out, indent + 2);
                    if i + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&" ".repeat(indent));
                out.push(']');
            }
            _ => self.leaf(out),
        }
    }
}

pub fn invalid() -> ModelIssue {
    ModelIssue::new(issue::PROJECT)
}

/// Parses `source` as a JSON object of at most `limit` bytes.
pub fn parse_object(source: &str, limit: usize) -> Result<Map<String, Value>> {
    if source.len() > limit {
        return Err(invalid());
    }
    match serde_json::from_str(source) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(invalid()),
    }
}

/// A finite number of magnitude at most 1e15, kept as f32.
pub fn number(field: Option<&Value>) -> Result<f32> {
    match field.and_then(Value::as_f64) {
        Some(v) if v.abs() <= 1e15 => Ok(v as f32),
        _ => Err(invalid()),
    }
}

/// A whole number of magnitude at most 1e7.
pub fn integer(field: Option<&Value>) -> Result<i32> {
    let v = number(field)?;
    if v.floor() == v && v.abs() <= 1e7 {
        Ok(v as i32)
    } else {
        Err(invalid())
    }
}

/// An integer that may not be negative.
pub fn unsigned(field: Option<&Value>) -> Result<u32> {
    u32::try_from(integer(field)?).map_err(|_| invalid())
}

pub fn boolean(field: Option<&Value>) -> Result<bool> {
    field.and_then(Value::as_bool).ok_or_else(invalid)
}

fn items(field: Option<&Value>) -> &[Value] {
    field.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

pub fn vec3(field: Option<&Value>) -> Result<Vec3> {
    match items(field) {
        [x, y, z] => Ok([number(Some(x))?, number(Some(y))?, number(Some(z))?]),
        _ => Err(invalid()),
    }
}

pub fn color(field: Option<&Value>) -> Result<[u8; 4]> {
    let items = items(field);
    if items.len() != 4 {
        return Err(invalid());
    }
    let mut out = [0; 4];
    for (channel, item) in out.iter_mut().zip(items) {
        *channel = u8::try_from(integer(Some(item))?).map_err(|_| invalid())?;
    }
    Ok(out)
}

pub fn write_color(c: [u8; 4]) -> Out {
    Out::List(c.into_iter().map(|v| Out::Int(v.into())).collect())
}

pub fn keys(field: Option<&Value>) -> Result<Vec<MotionKey>> {
    let list = field.and_then(Value::as_array).ok_or_else(invalid)?;
    if list.len() > crate::glb::motion::MAX_KEYS {
        return Err(invalid());
    }
    list.iter()
        .map(|key| match items(Some(key)) {
            [time, value] => Ok(MotionKey {
                time: integer(Some(time))?,
                value: vec3(Some(value))?,
            }),
            _ => Err(invalid()),
        })
        .collect()
}

pub fn write_keys(keys: &[MotionKey]) -> Out {
    Out::List(
        keys.iter()
            .map(|key| Out::List(vec![Out::Int(key.time.into()), Out::vec(key.value)]))
            .collect(),
    )
}

pub fn lights(field: Option<&Value>) -> Result<Vec<Light>> {
    let list = field.and_then(Value::as_array).ok_or_else(invalid)?;
    if list.len() > crate::glb::render::MAX_LIGHTS {
        return Err(invalid());
    }
    list.iter()
        .map(|item| {
            let item = item.as_object().ok_or_else(invalid)?;
            Ok(Light {
                enabled: boolean(item.get("enabled"))?,
                point: boolean(item.get("point"))?,
                color: vec3(item.get("color"))?,
                intensity: number(item.get("intensity"))?,
                position: vec3(item.get("position"))?,
                range: number(item.get("range"))?,
                azimuth: number(item.get("azimuth"))?,
                elevation: number(item.get("elevation"))?,
            })
        })
        .collect()
}

pub fn write_lights(lights: &[Light]) -> Out {
    Out::List(
        lights
            .iter()
            .map(|light| {
                Out::object([
                    ("enabled", Out::Bool(light.enabled)),
                    ("point", Out::Bool(light.point)),
                    ("color", Out::vec(light.color)),
                    ("intensity", Out::Num(light.intensity)),
                    ("position", Out::vec(light.position)),
                    ("range", Out::Num(light.range)),
                    ("azimuth", Out::Num(light.azimuth)),
                    ("elevation", Out::Num(light.elevation)),
                ])
            })
            .collect(),
    )
}
