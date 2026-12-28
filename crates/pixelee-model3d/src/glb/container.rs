// SPDX-License-Identifier: GPL-2.0-only

//! The GLB 2.0 container: a header, a JSON chunk and an optional binary chunk.

use serde_json::Value;

use super::issue::{self, ModelIssue, Result, require};

pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
const MAGIC: u32 = 0x4654_6c67;
const JSON_CHUNK: u32 = 0x4e4f_534a;
const BIN_CHUNK: u32 = 0x004e_4942;
const SUPPORTED_REQUIRED: [&str; 2] = ["KHR_texture_transform", "KHR_materials_unlit"];

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let chunk = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes(chunk.try_into().ok()?))
}

/// Splits a GLB file into its parsed JSON and its binary chunk.
pub fn split(bytes: &[u8]) -> Result<(Value, &[u8])> {
    require(
        (20..=MAX_FILE_BYTES).contains(&bytes.len()),
        issue::FILE_SIZE,
    )?;
    let complete = word(bytes, 0) == Some(MAGIC)
        && word(bytes, 4) == Some(2)
        && word(bytes, 8).map(|n| n as usize) == Some(bytes.len());
    require(complete, issue::INCOMPLETE)?;
    let json_length = word(bytes, 12).unwrap_or(0) as usize;
    let json_end = 20usize.saturating_add(json_length);
    require(
        word(bytes, 16) == Some(JSON_CHUNK)
            && json_length.is_multiple_of(4)
            && json_length > 0
            && json_end <= bytes.len(),
        issue::INCOMPLETE,
    )?;
    let json: Value =
        serde_json::from_slice(&bytes[20..json_end]).map_err(|_| ModelIssue::new(issue::PARSE))?;
    require(json.is_object(), issue::PARSE)?;
    let version = json
        .get("asset")
        .and_then(|asset| asset.get("version"))
        .and_then(Value::as_str);
    require(version == Some("2.0"), issue::PARSE)?;

    let mut bin: &[u8] = &[];
    if json_end < bytes.len() {
        let length = word(bytes, json_end).unwrap_or(0) as usize;
        let start = json_end + 8;
        let end = start.saturating_add(length);
        require(
            word(bytes, json_end + 4) == Some(BIN_CHUNK) && end <= bytes.len(),
            issue::INCOMPLETE,
        )?;
        bin = &bytes[start..end];
    }

    if let Some(required) = json.get("extensionsRequired") {
        let names = required
            .as_array()
            .ok_or(ModelIssue::new(issue::VALIDATION))?;
        for name in names {
            let name = name.as_str().unwrap_or_default();
            if !SUPPORTED_REQUIRED.contains(&name) {
                return Err(ModelIssue {
                    id: issue::REQUIRED_EXTENSION,
                    detail: name.to_owned(),
                });
            }
        }
    }
    Ok((json, bin))
}
