// SPDX-License-Identifier: GPL-2.0-only

//! Typed reads from glTF JSON. A present value of the wrong type fails validation.

use serde_json::Value;

use super::issue::{self, ModelIssue, Result};

fn invalid() -> ModelIssue {
    ModelIssue::new(issue::VALIDATION)
}

/// The array at `key`, empty when absent.
pub fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    match value.get(key) {
        None => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(invalid()),
    }
}

/// A non-negative integer at `key`.
pub fn index(value: &Value, key: &str) -> Result<Option<usize>> {
    match value.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(invalid),
    }
}

/// An index at `key` that must refer to one of `len` items.
pub fn reference(value: &Value, key: &str, len: usize) -> Result<Option<usize>> {
    match index(value, key)? {
        Some(i) if i >= len => Err(invalid()),
        other => Ok(other),
    }
}

pub fn number(value: &Value, key: &str) -> Result<Option<f64>> {
    match value.get(key) {
        None => Ok(None),
        Some(v) => v.as_f64().map(Some).ok_or_else(invalid),
    }
}

pub fn boolean(value: &Value, key: &str) -> Result<bool> {
    match value.get(key) {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or_else(invalid),
    }
}

pub fn string<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match value.get(key) {
        None => Ok(None),
        Some(v) => v.as_str().map(Some).ok_or_else(invalid),
    }
}

/// `N` numbers at `key` as `f32`; fails with `id` when the array has another length or an entry
/// that is not finite as `f32`.
pub fn numbers<const N: usize>(
    value: &Value,
    key: &str,
    id: &'static str,
) -> Result<Option<[f32; N]>> {
    let Some(v) = value.get(key) else {
        return Ok(None);
    };
    let items = v.as_array().filter(|items| items.len() == N);
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items.ok_or(ModelIssue::new(id))?) {
        *slot = item
            .as_f64()
            .map(|x| x as f32)
            .filter(|x| x.is_finite())
            .ok_or(ModelIssue::new(id))?;
    }
    Ok(Some(out))
}

/// True when the object at `value.extensions` has `name`.
pub fn has_extension(value: &Value, name: &str) -> bool {
    value.get("extensions").and_then(|e| e.get(name)).is_some()
}
