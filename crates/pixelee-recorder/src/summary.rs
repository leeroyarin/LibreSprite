// SPDX-License-Identifier: GPL-2.0-only

//! Reading recordings back as a readable timeline, as `pixelee-session-summary` prints it.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::recorder::EVENTS_FILE;

/// How many events before each note `--notes` shows.
pub const NOTE_CONTEXT: usize = 25;

/// The recordings root: `PIXELEE_USER_FOLDER/usage`, else `usage` in the profile folder. The
/// profile folder follows the same platform rule as `pixelee_ui::user_dir`, which the
/// frontend uses to place the recorder.
pub fn default_root() -> Option<PathBuf> {
    if let Some(user) = env::var_os("PIXELEE_USER_FOLDER").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(user).join("usage"));
    }
    let home = || {
        env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let profile = if cfg!(target_os = "windows") {
        env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(|root| PathBuf::from(root).join("Pixelee Studio"))
    } else if cfg!(target_os = "macos") {
        home().map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("Pixelee Studio")
        })
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home().map(|home| home.join(".config")))
            .map(|root| root.join("pixelee-studio"))
    };
    profile.map(|profile| profile.join("usage"))
}

/// The session folders under `root`, those holding an event log, sorted by name.
pub fn sessions(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join(EVENTS_FILE).is_file())
        .collect();
    found.sort();
    found
}

/// The events of `session`. Empty lines and lines that are not JSON, such as one cut off by a
/// crash, are skipped.
pub fn load_events(session: &Path) -> Vec<Value> {
    let Ok(text) = fs::read(session.join(EVENTS_FILE)) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn size_of(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
            Err(_) => 0,
        })
        .sum()
}

/// One line of `--list`: name, size, event count and note count.
pub fn list_line(session: &Path) -> String {
    let events = load_events(session);
    let notes = events.iter().filter(|event| kind(event) == "note").count();
    format!(
        "{}  {:6.1} MB  {:5} events  {} notes",
        file_name(session),
        size_of(session) as f64 / 1e6,
        events.len(),
        notes
    )
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn kind(event: &Value) -> &str {
    event["type"].as_str().unwrap_or_default()
}

fn text(value: &Value) -> String {
    py_str(value)
}

/// A number as C's `%g`: six significant digits, trailing zeros dropped.
fn format_g(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return if value.is_nan() {
            "nan".into()
        } else if value.is_infinite() {
            if value > 0.0 { "inf" } else { "-inf" }.into()
        } else {
            "0".into()
        };
    }
    let exponent = value.abs().log10().floor() as i32;
    let trim = |s: String| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s
        }
    };
    let scientific = format!("{value:.5e}");
    let (mantissa, power) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let power: i32 = power.parse().unwrap_or(exponent);
    if !(-4..6).contains(&power) {
        let sign = if power < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa.to_owned()), power.abs())
    } else {
        let decimals = usize::try_from(5 - power).unwrap_or(0);
        trim(format!("{value:.decimals$}"))
    }
}

/// A Python `repr` of a string.
fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 32 || c as u32 == 127 => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_number(value: &Value) -> String {
    match value.as_i64().map(|n| n.to_string()) {
        Some(n) => n,
        None => match value.as_u64() {
            Some(n) => n.to_string(),
            None => format!("{:?}", value.as_f64().unwrap_or_default()),
        },
    }
}

/// A JSON value as Python's `repr` writes the parsed value.
fn py_repr(value: &Value) -> String {
    match value {
        Value::String(s) => py_repr_str(s),
        other => py_str(other),
    }
}

/// A JSON value as Python's `%s` writes the parsed value.
fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(_) => py_number(value),
        Value::String(s) => s.clone(),
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(py_repr).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!("{}: {}", py_repr_str(key), py_repr(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// A JSON value as Python's `json.dumps` writes it, ASCII only.
fn py_dumps(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(_) => py_number(value),
        Value::String(s) => {
            let mut out = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 32 || (c as u32) > 126 => {
                        let mut units = [0u16; 2];
                        for unit in c.encode_utf16(&mut units) {
                            out.push_str(&format!("\\u{unit:04x}"));
                        }
                    }
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        }
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(py_dumps).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!(
                    "{}: {}",
                    py_dumps(&Value::String(key.clone())),
                    py_dumps(value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn place(event: &Value) -> String {
    let editor = &event["editor"];
    if editor.is_object() {
        let face = editor["face"]
            .as_str()
            .filter(|face| !face.is_empty())
            .unwrap_or("canvas");
        let at = |i: usize| editor["sprite"][i].as_i64().unwrap_or_default();
        let zoom = editor["zoom"].as_f64().unwrap_or(1.0);
        format!(
            " on {face} at ({},{}) zoom {}",
            at(0),
            at(1),
            format_g(zoom)
        )
    } else if let Some(widget) = event["widget"].as_str().filter(|w| !w.is_empty()) {
        format!(" on {widget}")
    } else {
        String::new()
    }
}

/// One event as a readable line, without its time.
pub fn describe(event: &Value) -> String {
    let mods: Vec<String> = event["mods"]
        .as_array()
        .map(|mods| mods.iter().map(text).collect())
        .unwrap_or_default();
    let mods = if mods.is_empty() {
        String::new()
    } else {
        format!("{}+", mods.join("+"))
    };
    let field = |key: &str| text(&event[key]);
    match kind(event) {
        "session_start" => format!(
            "SESSION START {} {} screen {}",
            field("app"),
            field("version"),
            field("screen")
        ),
        "session_end" => "SESSION END".into(),
        k @ ("mouse_down" | "mouse_up" | "double_click") => {
            let verb = match k {
                "mouse_down" => "press",
                "mouse_up" => "release",
                _ => "double-click",
            };
            format!("{mods}{} {verb}{}", field("button"), place(event))
        }
        "drag" => format!("  drag{}", place(event)),
        "wheel" => format!("{mods}wheel {}{}", field("delta"), place(event)),
        "key" => {
            let focus = match event["focus"].as_str().filter(|f| !f.is_empty()) {
                Some(focus) => format!(" (in {focus})"),
                None => String::new(),
            };
            format!("key {}{focus}", field("key"))
        }
        "command" => {
            let params = match &event["params"] {
                Value::Object(map) if !map.is_empty() => {
                    format!(" {}", py_dumps(&event["params"]))
                }
                _ => String::new(),
            };
            format!("COMMAND {} ({}){params}", field("name"), field("id"))
        }
        "edit" => format!("edit: {}", field("label")),
        "tool" => format!("tool -> {}", field("tool")),
        "view" => {
            let face = match event["face"].as_str().filter(|f| !f.is_empty()) {
                Some(face) => format!("{face} "),
                None => String::new(),
            };
            let zoom = event["zoom"]
                .as_f64()
                .map_or_else(|| field("zoom"), format_g);
            format!("view {face}zoom {zoom} scroll {}", field("scroll"))
        }
        "site" => {
            let context = &event["context"];
            let file = context["file"]
                .as_str()
                .filter(|file| !file.is_empty())
                .map_or_else(
                    || "?".to_owned(),
                    |file| file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned(),
                );
            format!(
                "now on {file} layer {} frame {}",
                text(&context["layer"]),
                text(&context["frame"])
            )
        }
        "shot" => format!(
            "  [screenshot {}, after {}]",
            field("file"),
            field("reason")
        ),
        "note" => {
            let context = match &event["context"] {
                Value::Null => Value::Object(Default::default()),
                other => other.clone(),
            };
            format!(
                ">>> PROBLEM MARKED: {}  context {}",
                py_repr(&event["text"]),
                py_dumps(&context)
            )
        }
        k @ ("recorder_on" | "recorder_off") => k.replace('_', " ").to_uppercase(),
        "magnify" => format!(
            "pinch {}",
            format_g(event["amount"].as_f64().unwrap_or_default())
        ),
        _ => py_dumps(event),
    }
}

/// The time of an event: `MM:SS.mmm` since the start, then the wall clock.
pub fn stamp(event: &Value) -> String {
    let ms = event["t"].as_u64().unwrap_or_default();
    format!(
        "{:02}:{:02}.{:03} {}",
        ms / 60000,
        (ms / 1000) % 60,
        ms % 1000,
        event["time"].as_str().unwrap_or_default()
    )
}

/// What the timeline shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimelineOptions {
    /// Only notes, each with the [`NOTE_CONTEXT`] events before it and the one after.
    pub notes_only: bool,
    /// Hide drag samples.
    pub no_drag: bool,
}

/// A typed key: printable, no modifiers, and not a shortcut.
fn typed_char(event: &Value) -> Option<String> {
    if kind(event) != "key" {
        return None;
    }
    let c = event["char"].as_str().filter(|c| !c.is_empty())?;
    let no_mods = event["mods"].as_array().is_none_or(Vec::is_empty);
    let key = event["key"].as_str().unwrap_or_default();
    (no_mods && !key.contains('+')).then(|| c.to_owned())
}

/// The timeline lines of `events`. Runs of typed characters into one field become one
/// `typed` line, and gaps between shown events are marked `...`.
pub fn timeline(events: &[Value], options: TimelineOptions) -> Vec<String> {
    let keep: Vec<usize> = if options.notes_only {
        let mut shown = BTreeSet::new();
        for (i, event) in events.iter().enumerate() {
            if kind(event) == "note" {
                shown.extend(i.saturating_sub(NOTE_CONTEXT)..(i + 2).min(events.len()));
            }
        }
        shown.into_iter().collect()
    } else {
        (0..events.len()).collect()
    };
    let mut out = Vec::new();
    // The first typed key, the text so far and its field.
    let mut typing: Option<(usize, String, Value)> = None;
    let flush = |typing: &mut Option<(usize, String, Value)>, out: &mut Vec<String>| {
        if let Some((first, typed, focus)) = typing.take() {
            out.push(format!(
                "{}  typed {} (in {})",
                stamp(&events[first]),
                py_repr_str(&typed),
                py_str(&focus)
            ));
        }
    };
    let mut last: Option<usize> = None;
    for i in keep {
        let event = &events[i];
        if options.no_drag && kind(event) == "drag" {
            last = Some(i);
            continue;
        }
        if last.is_some_and(|last| i != last + 1) {
            flush(&mut typing, &mut out);
            out.push("   ...".into());
        }
        last = Some(i);
        if let Some(c) = typed_char(event) {
            let focus = event["focus"].clone();
            match &mut typing {
                Some((_, typed, field)) if *field == focus => typed.push_str(&c),
                _ => {
                    flush(&mut typing, &mut out);
                    typing = Some((i, c, focus));
                }
            }
            continue;
        }
        if kind(event) == "shot" && typing.is_some() {
            continue;
        }
        flush(&mut typing, &mut out);
        out.push(format!("{}  {}", stamp(event), describe(event)));
    }
    flush(&mut typing, &mut out);
    out
}

const USAGE: &str =
    "usage: pixelee-session-summary [session] [--root DIR] [--list] [--notes] [--no-drag]";

/// The `pixelee-session-summary` program: prints to `out` and returns the exit code.
///
/// - no session: the latest one; `session`: that folder;
/// - `--root DIR`: where sessions are, by default [`default_root`];
/// - `--list`: every session with its size, events and notes;
/// - `--notes`: only notes and what led up to them; `--no-drag`: hide drag samples.
pub fn run(args: &[String], out: &mut dyn Write) -> i32 {
    let mut session: Option<PathBuf> = None;
    let mut root: Option<PathBuf> = None;
    let mut list = false;
    let mut options = TimelineOptions::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--list" => list = true,
            "--notes" => options.notes_only = true,
            "--no-drag" => options.no_drag = true,
            "--root" => match args.next() {
                Some(dir) => root = Some(PathBuf::from(dir)),
                None => {
                    let _ = writeln!(out, "{USAGE}");
                    return 2;
                }
            },
            "-h" | "--help" => {
                let _ = writeln!(out, "{USAGE}");
                return 0;
            }
            other if other.starts_with('-') || session.is_some() => {
                let _ = writeln!(out, "{USAGE}");
                return 2;
            }
            other => session = Some(PathBuf::from(other)),
        }
    }
    let Some(root) = root.or_else(default_root) else {
        let _ = writeln!(out, "no recordings folder; give one with --root");
        return 1;
    };
    let all = sessions(&root);
    if list {
        for session in &all {
            let _ = writeln!(out, "{}", list_line(session));
        }
        return 0;
    }
    let Some(session) = session.or_else(|| all.last().cloned()) else {
        let _ = writeln!(out, "no recordings under {}", root.display());
        return 1;
    };
    let events = load_events(&session);
    let _ = writeln!(out, "# {} ({} events)", session.display(), events.len());
    for line in timeline(&events, options) {
        let _ = writeln!(out, "{line}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formats_numbers_and_values_as_python() {
        for (value, expected) in [
            (1.0, "1"),
            (0.5, "0.5"),
            (2.25, "2.25"),
            (1234567.0, "1.23457e+06"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (100000.0, "100000"),
            (-3.0, "-3"),
            (0.0, "0"),
        ] {
            assert_eq!(format_g(value), expected, "{value}");
        }
        assert_eq!(py_str(&json!([1920, 1080, 2.0])), "[1920, 1080, 2.0]");
        assert_eq!(py_str(&json!(["a", null, true])), "['a', None, True]");
        assert_eq!(py_repr_str("it's"), "\"it's\"");
        assert_eq!(py_repr_str("a'b\"c\n"), "'a\\'b\"c\\n'");
        assert_eq!(
            py_dumps(&json!({"a": "é", "b": [1, 2]})),
            "{\"a\": \"\\u00e9\", \"b\": [1, 2]}"
        );
    }
}
