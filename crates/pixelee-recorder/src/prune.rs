// SPDX-License-Identifier: GPL-2.0-only

//! Keeping the `usage` folder under its size limit.

use std::fs;
use std::path::Path;

/// Whether `name` is a session folder's: `YYYYMMDD-HHMMSS`, optionally followed by `-N`.
pub fn is_session_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() < 15 || bytes[8] != b'-' {
        return false;
    }
    let stamp_digits = bytes[..15]
        .iter()
        .enumerate()
        .all(|(i, b)| i == 8 || b.is_ascii_digit());
    let suffix = &bytes[15..];
    stamp_digits
        && (suffix.is_empty()
            || (suffix.len() > 1
                && suffix[0] == b'-'
                && suffix[1..].iter().all(u8::is_ascii_digit)))
}

fn size_of(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
            _ => 0,
        })
        .sum()
}

/// Deletes the oldest session folders in `usage`, by name, until the sessions total at most
/// `limit` bytes. Other folders and files are neither counted nor deleted. Errors are ignored.
pub fn prune_sessions(usage: &Path, limit: u64) {
    let Ok(entries) = fs::read_dir(usage) else {
        return;
    };
    let mut sessions: Vec<(String, u64)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            is_session_name(&name).then(|| (name, size_of(&entry.path())))
        })
        .collect();
    sessions.sort();
    let mut total: u64 = sessions.iter().map(|(_, size)| size).sum();
    for (name, size) in sessions {
        if total <= limit {
            break;
        }
        let _ = fs::remove_dir_all(usage.join(name));
        total -= size;
    }
}
