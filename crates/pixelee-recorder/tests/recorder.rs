// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use pixelee_core::{Depth, Image};
use pixelee_recorder::summary::{self, TimelineOptions};
use pixelee_recorder::{
    Button, DEFAULT_MAX_SIZE_MB, DRAG_EVERY_MS, EVENTS_FILE, EditorPoint, Event, LocalTime,
    MIN_SIZE_MB, ManualClock, Mods, MouseKind, RECORD_VAR, Recorder, RecorderPrefs, SHOT_DELAY_MS,
    SHOT_MIN_GAP_MS, SHOTS_DIR, SessionInfo, ShotReason, SiteContext, UITEST_DIR_VAR, WidgetLevel,
    blocked_by, is_session_name, prune_sessions, widget_path,
};
use serde_json::{Value, json};

const MIB: u64 = 1024 * 1024;

fn noon(second: u8) -> LocalTime {
    LocalTime {
        year: 2026,
        month: 12,
        day: 28,
        hour: 12,
        minute: 30,
        second,
    }
}

fn info() -> SessionInfo {
    SessionInfo {
        app: "Pixelee Studio".into(),
        version: "1.2.3".into(),
        screen: Some((1280, 720, 2.0)),
    }
}

fn recorder(root: &Path, clock: &ManualClock) -> Recorder<ManualClock> {
    Recorder::new(root, RecorderPrefs::default(), false, info(), clock.clone())
}

fn clock() -> ManualClock {
    ManualClock::new(10_000, noon(0))
}

fn lines(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join(EVENTS_FILE))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn types(dir: &Path) -> Vec<String> {
    lines(dir)
        .iter()
        .map(|line| line["type"].as_str().unwrap().to_owned())
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn key(text: &str, c: Option<char>) -> Event {
    Event::Key {
        key: text.into(),
        char: c,
        repeat: 0,
        focus: None,
        modifier_only: false,
    }
}

fn mouse(kind: MouseKind) -> Event {
    Event::Mouse {
        kind,
        button: Button::Left,
        pos: [10, 20],
        mods: Mods::default(),
        widget: None,
        editor: None,
    }
}

fn drag(x: i32) -> Event {
    Event::Drag {
        pos: [x, 0],
        widget: None,
        editor: None,
    }
}

fn site(frame: u32) -> SiteContext {
    SiteContext {
        file: Some("C:/art/hero.aseprite".into()),
        size: Some([32, 32]),
        layer: Some("Layer 1".into()),
        frame,
        tool: Some("pencil".into()),
    }
}

fn shot() -> Image {
    let mut image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&[10, 20, 30, 255]);
    image
}

/// A folder with one file of `bytes`, sized without writing its data.
fn session_of(root: &Path, name: &str, bytes: u64) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(dir.join("shots")).unwrap();
    File::create(dir.join("shots").join("big.bin"))
        .unwrap()
        .set_len(bytes)
        .unwrap();
    dir
}

#[test]
fn recorder_preferences_defaults_and_minimum() {
    let prefs = RecorderPrefs::default();
    assert_eq!(
        prefs,
        RecorderPrefs {
            enabled: true,
            screenshots: true,
            max_size_mb: 1000
        }
    );
    assert_eq!((DEFAULT_MAX_SIZE_MB, MIN_SIZE_MB), (1000, 50));
    assert_eq!(prefs.limit_bytes(), 1000 * MIB);
    for (mb, expected) in [
        (49, 50),
        (0, 50),
        (-5, 50),
        (50, 50),
        (51, 51),
        (2000, 2000),
    ] {
        let prefs = RecorderPrefs {
            max_size_mb: mb,
            ..prefs
        };
        assert_eq!(prefs.limit_bytes(), expected * MIB, "{mb}");
    }
    // The recorder keeps them and changes them on request.
    let root = tempfile::tempdir().unwrap();
    let mut recorder = recorder(root.path(), &clock());
    recorder.set_max_size_mb(70);
    recorder.set_screenshots(false);
    assert_eq!(
        recorder.prefs(),
        RecorderPrefs {
            enabled: true,
            screenshots: false,
            max_size_mb: 70
        }
    );
}

#[test]
fn recorder_creates_session_folder_lazily_with_unique_name() {
    let root = tempfile::tempdir().unwrap();
    let usage = root.path().join("profile").join("usage");
    let clock = clock();
    let mut first = recorder(&usage, &clock);
    // Nothing exists before the first event, not even the usage folder.
    first.set_screenshots(true);
    first.command_finished();
    assert!(first.session_dir().is_none());
    assert!(!usage.exists());

    first.record(Event::Tool {
        tool: "pencil".into(),
    });
    let dir = first.session_dir().unwrap().to_owned();
    assert_eq!(dir, usage.join("20261228-123000"));
    assert_eq!(names(&dir), [EVENTS_FILE, SHOTS_DIR]);
    let start = &lines(&dir)[0];
    assert_eq!(start["type"], "session_start");
    assert_eq!(start["app"], "Pixelee Studio");
    assert_eq!(start["version"], "1.2.3");
    assert_eq!(start["screen"], json!([1280, 720, 2.0]));
    assert_eq!(types(&dir), ["session_start", "tool"]);

    // Later runs in the same second get -2 and -3; a recorder without a screen leaves it out.
    let mut second = recorder(&usage, &clock);
    second.record(key("A", Some('a')));
    let mut third = Recorder::new(
        &usage,
        RecorderPrefs::default(),
        false,
        SessionInfo {
            screen: None,
            ..info()
        },
        clock.clone(),
    );
    third.record(key("A", Some('a')));
    assert_eq!(
        second.session_dir().unwrap(),
        usage.join("20261228-123000-2")
    );
    assert_eq!(
        third.session_dir().unwrap(),
        usage.join("20261228-123000-3")
    );
    assert!(
        lines(third.session_dir().unwrap())[0]
            .get("screen")
            .is_none()
    );
    // Each run writes only into its own folder.
    assert_eq!(types(&dir), ["session_start", "tool"]);
}

#[test]
fn recorder_folder_failure_disables_recording() {
    let root = tempfile::tempdir().unwrap();
    // A file where the usage folder should be.
    let usage = root.path().join("usage");
    fs::write(&usage, b"not a folder").unwrap();
    let clock = clock();
    let mut recorder = recorder(&usage, &clock);
    recorder.record(key("A", Some('a')));
    assert!(recorder.failed());
    assert!(recorder.session_dir().is_none());
    // No retry for the rest of the run, even once the folder could be made.
    fs::remove_file(&usage).unwrap();
    recorder.record(key("B", Some('b')));
    assert!(recorder.note("still off", &site(1)));
    assert!(!recorder.submit_shot(ShotReason::Note, shot()));
    assert!(!usage.exists());
    assert!(recorder.failed());
    // A session folder that cannot be made fails the same way.
    let usage = root.path().join("usage2");
    fs::create_dir_all(&usage).unwrap();
    fs::write(usage.join("20261228-123000"), b"file").unwrap();
    let mut blocked = self::recorder(&usage, &clock);
    blocked.record(key("A", None));
    assert_eq!(
        blocked.session_dir().unwrap(),
        usage.join("20261228-123000-2")
    );
}

#[test]
fn recorder_prunes_oldest_sessions_to_limit() {
    for (name, expected) in [
        ("20261228-123000", true),
        ("20261228-123000-2", true),
        ("20261228-123000-15", true),
        ("20261228-123000-", false),
        ("20261228-1230", false),
        ("20261228_123000", false),
        ("2026122a-123000", false),
        ("20261228-123000-x", false),
        ("20261228-12300012", false),
        ("notes", false),
    ] {
        assert_eq!(is_session_name(name), expected, "{name}");
    }

    // Directly: the oldest sessions go first until the rest fit; other folders stay and do
    // not count.
    let root = tempfile::tempdir().unwrap();
    let usage = root.path();
    session_of(usage, "20261201-100000", 300);
    session_of(usage, "20261202-100000", 300);
    session_of(usage, "20261202-100000-2", 300);
    session_of(usage, "my-notes", 5000);
    fs::write(usage.join("readme.txt"), vec![0; 5000]).unwrap();
    prune_sessions(usage, 650);
    assert_eq!(
        names(usage),
        [
            "20261202-100000",
            "20261202-100000-2",
            "my-notes",
            "readme.txt"
        ]
    );
    prune_sessions(usage, 600);
    assert_eq!(names(usage).len(), 4, "already within the limit");
    prune_sessions(usage, 0);
    assert_eq!(names(usage), ["my-notes", "readme.txt"]);

    // Before a new session the recorder prunes to its limit, which is at least 50 MiB.
    let root = tempfile::tempdir().unwrap();
    let usage = root.path();
    session_of(usage, "20261101-090000", 30 * MIB);
    session_of(usage, "20261102-090000", 30 * MIB);
    let clock = clock();
    let mut recorder = Recorder::new(
        usage,
        RecorderPrefs {
            max_size_mb: 10,
            ..RecorderPrefs::default()
        },
        false,
        info(),
        clock.clone(),
    );
    recorder.record(key("A", None));
    assert_eq!(names(usage), ["20261102-090000", "20261228-123000"]);
    // With room for both, nothing is deleted.
    let root = tempfile::tempdir().unwrap();
    let usage = root.path();
    session_of(usage, "20261101-090000", 30 * MIB);
    session_of(usage, "20261102-090000", 30 * MIB);
    let mut recorder = Recorder::new(
        usage,
        RecorderPrefs {
            max_size_mb: 61,
            ..RecorderPrefs::default()
        },
        false,
        info(),
        clock.clone(),
    );
    recorder.record(key("A", None));
    assert_eq!(names(usage).len(), 3);
}

#[test]
fn recorder_lines_have_type_time_and_monotonic_t() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    recorder.record(Event::Edit {
        label: "Pencil".into(),
    });
    let dir = recorder.session_dir().unwrap().to_owned();
    clock.advance(1234);
    clock.set_local(noon(2));
    recorder.record(Event::Tool {
        tool: "eraser".into(),
    });
    // A clock that steps back does not make `t` decrease.
    clock.set_ms(5_000);
    recorder.record(Event::Edit {
        label: "Eraser".into(),
    });
    clock.set_ms(11_500);
    recorder.record(Event::Edit {
        label: "Fill".into(),
    });
    // Every line is flushed: readable before the recorder stops.
    let raw = fs::read_to_string(dir.join(EVENTS_FILE)).unwrap();
    assert!(raw.ends_with('\n'));
    let found = lines(&dir);
    let t: Vec<u64> = found
        .iter()
        .map(|line| line["t"].as_u64().unwrap())
        .collect();
    assert_eq!(t, [0, 0, 1234, 1234, 1500]);
    let times: Vec<&str> = found
        .iter()
        .map(|line| line["time"].as_str().unwrap())
        .collect();
    assert_eq!(
        times,
        ["12:30:00", "12:30:00", "12:30:02", "12:30:02", "12:30:02"]
    );
    // One compact object per line, keys sorted, each with a type.
    for line in raw.lines() {
        let value: Value = serde_json::from_str(line).unwrap();
        let object = value.as_object().unwrap();
        assert!(object.contains_key("type"));
        let keys: Vec<&String> = object.keys().collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "{line}");
        assert!(!line.contains(": "), "compact: {line}");
    }
    assert!(raw.starts_with("{\"app\":\"Pixelee Studio\",\"screen\":[1280,720,2.0],\"t\":0,\"time\":\"12:30:00\",\"type\":\"session_start\",\"version\":\"1.2.3\"}\n"));
}

#[test]
fn recorder_event_fields_match_schema() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    let editor = EditorPoint {
        sprite: [3, -4],
        zoom: 2.5,
        active: true,
        face: Some("Front".into()),
    };
    let mods = Mods {
        ctrl: true,
        alt: true,
        ..Mods::default()
    };
    recorder.record(Event::Mouse {
        kind: MouseKind::Down,
        button: Button::Right,
        pos: [5, 6],
        mods,
        widget: Some("Window#main > Editor".into()),
        editor: Some(editor.clone()),
    });
    recorder.record(Event::Drag {
        pos: [7, 8],
        widget: Some("Editor".into()),
        editor: Some(EditorPoint {
            face: None,
            ..editor.clone()
        }),
    });
    recorder.record(Event::Mouse {
        kind: MouseKind::Up,
        button: Button::X2,
        pos: [7, 8],
        mods: Mods::default(),
        widget: None,
        editor: None,
    });
    recorder.record(Event::Mouse {
        kind: MouseKind::DoubleClick,
        button: Button::None,
        pos: [1, 1],
        mods: Mods {
            shift: true,
            cmd: true,
            ..Mods::default()
        },
        widget: None,
        editor: None,
    });
    recorder.record(Event::Wheel {
        delta: [0, -1],
        precise: true,
        pos: [9, 9],
        mods: Mods::default(),
        widget: Some("Timeline".into()),
        editor: None,
    });
    recorder.record(Event::Magnify { amount: 0.25 });
    recorder.record(Event::Key {
        key: "Ctrl+Z".into(),
        char: None,
        repeat: 0,
        focus: None,
        modifier_only: false,
    });
    recorder.record(Event::Key {
        key: "Right".into(),
        char: None,
        repeat: 3,
        focus: Some("Entry#name".into()),
        modifier_only: false,
    });
    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), "1".to_owned());
    recorder.record(Event::Command {
        id: "RestoreVersion".into(),
        name: "Restore Version".into(),
        params,
        canceled: true,
    });
    recorder.record(Event::Command {
        id: "Undo".into(),
        name: "Undo".into(),
        params: BTreeMap::new(),
        canceled: false,
    });
    recorder.record(Event::Edit {
        label: "Pencil".into(),
    });
    recorder.record(Event::Tool {
        tool: "pencil".into(),
    });
    recorder.record(Event::Site(site(3)));
    recorder.record(Event::Site(SiteContext {
        frame: 1,
        ..SiteContext::default()
    }));
    // Views: the first sighting of an editor is a baseline; a change is written.
    recorder.record(Event::View {
        editor: 7,
        zoom: 1.0,
        scroll: [0, 0],
        face: None,
    });
    recorder.record(Event::View {
        editor: 7,
        zoom: 2.0,
        scroll: [4, 5],
        face: Some("Top".into()),
    });
    assert!(recorder.note("colors are off", &site(2)));
    let dir = recorder.session_dir().unwrap().to_owned();
    let found = lines(&dir);
    let strip = |line: &Value| {
        let mut line = line.clone();
        let object = line.as_object_mut().unwrap();
        object.remove("t");
        object.remove("time");
        line
    };
    let expected = [
        json!({"type": "mouse_down", "button": "right", "pos": [5, 6], "mods": ["ctrl", "alt"], "widget": "Window#main > Editor", "editor": {"sprite": [3, -4], "zoom": 2.5, "active": true, "face": "Front"}}),
        json!({"type": "drag", "pos": [7, 8], "widget": "Editor", "editor": {"sprite": [3, -4], "zoom": 2.5, "active": true}}),
        json!({"type": "mouse_up", "button": "x2", "pos": [7, 8]}),
        json!({"type": "double_click", "button": "none", "pos": [1, 1], "mods": ["shift", "cmd"]}),
        json!({"type": "wheel", "delta": [0, -1], "precise": true, "pos": [9, 9], "widget": "Timeline"}),
        json!({"type": "magnify", "amount": 0.25}),
        json!({"type": "key", "key": "Ctrl+Z"}),
        json!({"type": "key", "key": "Right", "repeat": 3, "focus": "Entry#name"}),
        json!({"type": "command", "id": "RestoreVersion", "name": "Restore Version", "params": {"id": "1"}, "canceled": true}),
        json!({"type": "command", "id": "Undo", "name": "Undo"}),
        json!({"type": "edit", "label": "Pencil"}),
        json!({"type": "tool", "tool": "pencil"}),
        json!({"type": "site", "context": {"file": "C:/art/hero.aseprite", "size": [32, 32], "layer": "Layer 1", "frame": 3, "tool": "pencil"}}),
        json!({"type": "site", "context": {"frame": 1}}),
        json!({"type": "view", "zoom": 2.0, "scroll": [4, 5], "face": "Top"}),
        json!({"type": "note", "text": "colors are off", "context": {"file": "C:/art/hero.aseprite", "size": [32, 32], "layer": "Layer 1", "frame": 2, "tool": "pencil"}}),
    ];
    assert_eq!(found.len(), expected.len() + 1);
    for (line, expected) in found[1..].iter().zip(expected) {
        assert_eq!(strip(line), expected);
    }

    // A site already recorded is skipped; an unchanged view too.
    recorder.record(Event::Site(SiteContext {
        frame: 1,
        ..SiteContext::default()
    }));
    recorder.record(Event::View {
        editor: 7,
        zoom: 2.0,
        scroll: [4, 5],
        face: Some("Top".into()),
    });
    assert_eq!(lines(&dir).len(), found.len());
    recorder.record(Event::Site(site(3)));
    assert_eq!(lines(&dir).len(), found.len() + 1);

    // Drags: only while a button is held, at most every 60 ms.
    let root = tempfile::tempdir().unwrap();
    let mut recorder = self::recorder(root.path(), &clock);
    recorder.record(drag(1));
    recorder.record(mouse(MouseKind::Down));
    recorder.record(drag(2));
    clock.advance(DRAG_EVERY_MS - 1);
    recorder.record(drag(3));
    clock.advance(1);
    recorder.record(drag(4));
    recorder.record(mouse(MouseKind::Up));
    clock.advance(DRAG_EVERY_MS);
    recorder.record(drag(5));
    let dir = recorder.session_dir().unwrap().to_owned();
    let drags: Vec<i64> = lines(&dir)
        .iter()
        .filter(|line| line["type"] == "drag")
        .map(|line| line["pos"][0].as_i64().unwrap())
        .collect();
    assert_eq!(drags, [2, 4]);

    // Widget paths: up to four levels, outermost first.
    let level = |class, id, text, entry| WidgetLevel {
        class,
        id,
        text,
        entry,
    };
    assert_eq!(
        widget_path(&[
            level("Button", "", "Confirm", false),
            level("Grid", "", "", false),
            level("Window", "", "A very long window title for sure", false),
            level("Box", "root", "", false),
            level("Manager", "", "", false),
        ]),
        "Box#root > Window:A very long window title... > Grid > Button:Confirm"
    );
    assert_eq!(
        widget_path(&[level("Entry", "", "secret typed text", true)]),
        "Entry"
    );
    assert_eq!(
        widget_path(&[level("Entry", "name", "typed", true)]),
        "Entry#name"
    );
    assert_eq!(
        widget_path(&[level("Label", "", "A very long window title", false)]),
        "Label:A very long window title"
    );
    assert_eq!(widget_path(&[]), "");
    let all = Mods {
        ctrl: true,
        shift: true,
        alt: true,
        cmd: true,
    };
    assert_eq!(all.names(), ["ctrl", "shift", "alt", "cmd"]);
}

#[test]
fn recorder_char_field_rules() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    for c in ['\u{1}', '\u{1f}', ' ', 'a', '~', '\u{7f}', 'é', '✓', '😀'] {
        recorder.record(key("K", Some(c)));
    }
    let dir = recorder.session_dir().unwrap().to_owned();
    let chars: Vec<Value> = lines(&dir)[1..]
        .iter()
        .map(|line| line.get("char").cloned().unwrap_or(Value::Null))
        .collect();
    assert_eq!(
        chars,
        [
            Value::Null,
            Value::Null,
            json!(" "),
            json!("a"),
            json!("~"),
            json!("\u{7f}"),
            json!("?"),
            json!("?"),
            json!("?"),
        ]
    );
}

#[test]
fn recorder_off_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    // Off before any session: nothing at all, and no recorder_off.
    recorder.set_enabled(false);
    assert!(!recorder.active());
    recorder.record(mouse(MouseKind::Down));
    recorder.record(mouse(MouseKind::Up));
    recorder.record(key("A", Some('a')));
    recorder.command_finished();
    assert!(!recorder.note("ignored", &site(1)));
    assert!(!recorder.shot_pending());
    clock.advance(1000);
    assert_eq!(recorder.shot_due(), None);
    assert!(!recorder.submit_shot(ShotReason::Key, shot()));
    assert!(names(root.path()).is_empty());

    // On opens a session with recorder_on.
    recorder.set_enabled(true);
    let dir = recorder.session_dir().unwrap().to_owned();
    assert_eq!(types(&dir), ["session_start", "recorder_on"]);
    recorder.record(key("A", Some('a')));
    assert!(recorder.shot_pending());
    // Off with a session open: recorder_off, the pending shot cleared, then silence.
    recorder.set_enabled(false);
    assert!(!recorder.shot_pending());
    recorder.record(key("B", Some('b')));
    clock.advance(1000);
    assert_eq!(recorder.shot_due(), None);
    assert!(!recorder.submit_shot(ShotReason::Key, shot()));
    assert_eq!(
        types(&dir),
        ["session_start", "recorder_on", "key", "recorder_off"]
    );
    assert!(names(&dir.join(SHOTS_DIR)).is_empty());
    recorder.set_enabled(true);
    assert_eq!(types(&dir).last().unwrap(), "recorder_on");
    assert_eq!(
        recorder.session_dir().unwrap(),
        dir,
        "the same session goes on"
    );

    // A pending shot is also dropped when it falls due while off.
    recorder.record(key("C", Some('c')));
    recorder.set_enabled(false);
    recorder.set_enabled(true);
    clock.advance(1000);
    assert_eq!(recorder.shot_due(), None);
}

#[test]
fn recorder_screenshot_timing_rules() {
    assert_eq!((SHOT_DELAY_MS, SHOT_MIN_GAP_MS), (150, 500));
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    // A key press: due 150 ms later.
    recorder.record(key("A", Some('a')));
    clock.advance(149);
    assert_eq!(recorder.shot_due(), None);
    clock.advance(1);
    assert_eq!(recorder.shot_due(), Some(ShotReason::Key));
    assert_eq!(recorder.shot_due(), None, "taken once");
    // The next one waits until 500 ms after the last.
    recorder.record(mouse(MouseKind::Up));
    clock.advance(150);
    assert_eq!(recorder.shot_due(), None);
    clock.advance(349);
    assert_eq!(recorder.shot_due(), None);
    clock.advance(1);
    assert_eq!(recorder.shot_due(), Some(ShotReason::MouseUp));
    // A note forces one 150 ms later, gap or not.
    clock.advance(10);
    assert!(recorder.note("now", &site(1)));
    clock.advance(150);
    assert_eq!(recorder.shot_due(), Some(ShotReason::Note));
    // A forced shot replaces a pending one; a later request does not.
    clock.advance(1000);
    recorder.record(Event::Wheel {
        delta: [0, 1],
        precise: false,
        pos: [0, 0],
        mods: Mods::default(),
        widget: None,
        editor: None,
    });
    clock.advance(100);
    recorder.command_finished();
    clock.advance(50);
    assert_eq!(recorder.shot_due(), Some(ShotReason::Wheel));
    clock.advance(1000);
    recorder.command_finished();
    clock.advance(100);
    assert!(recorder.note("forced", &site(1)));
    clock.advance(50);
    assert_eq!(recorder.shot_due(), None, "the note moved it later");
    clock.advance(100);
    assert_eq!(recorder.shot_due(), Some(ShotReason::Note));

    // A finished command asks for one on its own.
    clock.advance(1000);
    recorder.command_finished();
    clock.advance(SHOT_DELAY_MS);
    assert_eq!(recorder.shot_due(), Some(ShotReason::Command));

    // Modifier-only keys, repeats, drags, presses, edits and plain events ask for none.
    clock.advance(1000);
    recorder.record(Event::Key {
        key: "Shift".into(),
        char: None,
        repeat: 0,
        focus: None,
        modifier_only: true,
    });
    recorder.record(Event::Key {
        key: "A".into(),
        char: Some('a'),
        repeat: 1,
        focus: None,
        modifier_only: false,
    });
    recorder.record(mouse(MouseKind::Down));
    recorder.record(drag(1));
    recorder.record(mouse(MouseKind::DoubleClick));
    recorder.record(Event::Edit { label: "x".into() });
    recorder.record(Event::Magnify { amount: 1.0 });
    assert!(!recorder.shot_pending());
    // With screenshots off, nothing is requested, and turning them off clears a pending one.
    recorder.set_screenshots(false);
    recorder.record(key("B", Some('b')));
    assert!(recorder.note("no shot", &site(1)));
    assert!(!recorder.shot_pending());
    recorder.set_screenshots(true);
    recorder.record(key("C", Some('c')));
    assert!(recorder.shot_pending());
    recorder.set_screenshots(false);
    assert!(!recorder.shot_pending());
}

#[test]
fn recorder_screenshots_are_numbered_pngs() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    // A screenshot can open the session itself.
    assert!(recorder.submit_shot(ShotReason::Command, shot()));
    assert!(recorder.submit_shot(
        ShotReason::Note,
        Image::blank(5, 4, Depth::Rgba, 0).unwrap()
    ));
    let dir = recorder.session_dir().unwrap().to_owned();
    recorder.shutdown();
    let shots: Vec<Value> = lines(&dir)
        .into_iter()
        .filter(|line| line["type"] == "shot")
        .collect();
    assert_eq!(shots[0]["file"], "shots/000001.png");
    assert_eq!(shots[0]["reason"], "command");
    assert_eq!(shots[0]["size"], json!([3, 2]));
    assert_eq!(shots[1]["file"], "shots/000002.png");
    assert_eq!(shots[1]["reason"], "note");
    assert_eq!(shots[1]["size"], json!([5, 4]));
    assert_eq!(names(&dir.join(SHOTS_DIR)), ["000001.png", "000002.png"]);
    let png = fs::read(dir.join("shots/000001.png")).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let decoded = pixelee_codecs::Project::from_bytes("png", png)
        .unwrap()
        .sprite;
    let image = decoded.render(0, None, false).unwrap();
    assert_eq!((image.width(), image.height()), (3, 2));
    assert_eq!(image.pixel(2, 1).unwrap(), [10, 20, 30, 255]);
    for reason in [
        (ShotReason::Key, "key"),
        (ShotReason::MouseUp, "mouse_up"),
        (ShotReason::Wheel, "wheel"),
        (ShotReason::Command, "command"),
        (ShotReason::Note, "note"),
    ] {
        assert_eq!(reason.0.name(), reason.1);
    }
}

#[test]
fn recorder_shutdown_drains_and_ends_session() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    recorder.record(key("A", Some('a')));
    for _ in 0..5 {
        assert!(recorder.submit_shot(ShotReason::Key, shot()));
    }
    let dir = recorder.session_dir().unwrap().to_owned();
    recorder.record(key("B", Some('b')));
    assert!(recorder.shot_pending());
    clock.advance(40);
    recorder.shutdown();
    assert_eq!(names(&dir.join(SHOTS_DIR)).len(), 5);
    let found = lines(&dir);
    assert_eq!(found.last().unwrap()["type"], "session_end");
    assert_eq!(found.last().unwrap()["t"], 40);
    // Nothing is recorded afterwards, and a second shutdown writes nothing.
    assert!(!recorder.active());
    assert!(!recorder.shot_pending());
    recorder.record(key("C", Some('c')));
    assert!(!recorder.note("late", &site(1)));
    recorder.set_enabled(false);
    recorder.set_enabled(true);
    recorder.shutdown();
    assert_eq!(lines(&dir).len(), found.len());

    // Dropping the recorder ends the session the same way; an unopened one writes nothing.
    let root = tempfile::tempdir().unwrap();
    let dir = {
        let mut recorder = self::recorder(root.path(), &clock);
        recorder.record(key("A", Some('a')));
        assert!(recorder.submit_shot(ShotReason::Key, shot()));
        recorder.session_dir().unwrap().to_owned()
    };
    assert_eq!(types(&dir).last().unwrap(), "session_end");
    assert_eq!(names(&dir.join(SHOTS_DIR)), ["000001.png"]);
    let empty = tempfile::tempdir().unwrap();
    drop(self::recorder(empty.path(), &clock));
    assert!(names(empty.path()).is_empty());
}

#[test]
fn recorder_write_errors_are_ignored() {
    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = recorder(root.path(), &clock);
    recorder.record(key("A", Some('a')));
    let dir = recorder.session_dir().unwrap().to_owned();
    // The session folder disappears and a file takes its place: writes fail quietly.
    fs::remove_dir_all(&dir).unwrap();
    fs::write(&dir, b"in the way").unwrap();
    recorder.record(key("B", Some('b')));
    assert!(recorder.note("lost", &site(1)));
    assert!(recorder.submit_shot(ShotReason::Note, shot()));
    assert!(recorder.active());
    assert!(!recorder.failed());
    recorder.shutdown();
    assert_eq!(fs::read(&dir).unwrap(), b"in the way");

    // The shots folder replaced by a file: the PNG write fails quietly, events go on.
    let root = tempfile::tempdir().unwrap();
    let mut recorder = self::recorder(root.path(), &clock);
    recorder.record(key("A", Some('a')));
    let dir = recorder.session_dir().unwrap().to_owned();
    fs::remove_dir_all(dir.join(SHOTS_DIR)).unwrap();
    fs::write(dir.join(SHOTS_DIR), b"in the way").unwrap();
    assert!(recorder.submit_shot(ShotReason::Key, shot()));
    recorder.record(key("B", Some('b')));
    recorder.shutdown();
    assert_eq!(types(&dir).last().unwrap(), "session_end");

    // A crash can leave a truncated last line; the reader skips it.
    fs::write(
        dir.join(EVENTS_FILE),
        format!(
            "{}\n{{\"type\":\"key\",\"t\":5,\"ti",
            "{\"type\":\"session_start\",\"t\":0,\"time\":\"12:30:00\"}"
        ),
    )
    .unwrap();
    let events = summary::load_events(&dir);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "session_start");
}

#[test]
fn recorder_blocked_under_test_harness_unless_forced() {
    assert_eq!(
        (UITEST_DIR_VAR, RECORD_VAR),
        ("PIXELEE_UITEST_DIR", "PIXELEE_RECORD")
    );
    let os = |s: &'static str| Some(OsStr::new(s));
    assert!(!blocked_by(None, None));
    assert!(!blocked_by(os(""), None), "an empty folder does not block");
    assert!(blocked_by(os("C:/uitest"), None));
    assert!(blocked_by(os("C:/uitest"), os("0")));
    assert!(blocked_by(os("C:/uitest"), os("true")));
    assert!(blocked_by(os("C:/uitest"), os("")));
    assert!(!blocked_by(os("C:/uitest"), os("1")));
    assert!(!blocked_by(None, os("1")));

    let root = tempfile::tempdir().unwrap();
    let clock = clock();
    let mut recorder = Recorder::new(
        root.path(),
        RecorderPrefs::default(),
        true,
        info(),
        clock.clone(),
    );
    assert!(recorder.blocked());
    assert!(!recorder.active());
    recorder.record(key("A", Some('a')));
    assert!(!recorder.note("blocked", &site(1)));
    assert!(!recorder.submit_shot(ShotReason::Note, shot()));
    // Toggling still changes the preference, and writes nothing.
    recorder.set_enabled(false);
    assert!(!recorder.prefs().enabled);
    recorder.set_enabled(true);
    assert!(recorder.prefs().enabled);
    recorder.shutdown();
    assert!(names(root.path()).is_empty());
}

#[test]
fn recorder_summary_lists_notes_with_context() {
    let root = tempfile::tempdir().unwrap();
    let usage = root.path().join("usage");
    let clock = clock();
    let mut recorder = recorder(&usage, &clock);
    recorder.record(Event::Site(site(1)));
    recorder.record(Event::Tool {
        tool: "pencil".into(),
    });
    for i in 0..30 {
        clock.advance(10);
        recorder.record(Event::Edit {
            label: format!("Step {i}"),
        });
    }
    // Typing into one field becomes one line; a shot taken meanwhile is hidden.
    for c in "hi'x".chars() {
        recorder.record(Event::Key {
            key: c.to_uppercase().to_string(),
            char: Some(c),
            repeat: 0,
            focus: Some("Entry#name".into()),
            modifier_only: false,
        });
    }
    assert!(recorder.submit_shot(ShotReason::Key, shot()));
    // A key with a modifier ends the typed text.
    recorder.record(Event::Key {
        key: "Ctrl+S".into(),
        char: Some('s'),
        repeat: 0,
        focus: Some("Entry#name".into()),
        modifier_only: false,
    });
    recorder.record(mouse(MouseKind::Down));
    clock.advance(100);
    recorder.record(drag(4));
    recorder.record(Event::Mouse {
        kind: MouseKind::Up,
        button: Button::Left,
        pos: [4, 0],
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        widget: None,
        editor: Some(EditorPoint {
            sprite: [1, 2],
            zoom: 3.0,
            active: true,
            face: None,
        }),
    });
    assert!(recorder.note("too dark", &site(2)));
    recorder.record(Event::Edit {
        label: "After".into(),
    });
    for i in 0..30 {
        recorder.record(Event::Edit {
            label: format!("Later {i}"),
        });
    }
    assert!(recorder.note("again", &SiteContext::default()));
    recorder.record(Event::Edit {
        label: "Last".into(),
    });
    let dir = recorder.session_dir().unwrap().to_owned();
    recorder.shutdown();
    // A second, older session with a broken line.
    let older = usage.join("20261101-080000");
    fs::create_dir_all(&older).unwrap();
    fs::write(
        older.join(EVENTS_FILE),
        "{\"type\":\"session_start\",\"t\":0,\"time\":\"08:00:00\",\"app\":\"Pixelee Studio\",\"version\":\"1\"}\nnot json\n\n{\"type\":\"note\",\"t\":61001,\"time\":\"08:01:01\",\"text\":\"x\",\"context\":{}}\n",
    )
    .unwrap();
    fs::create_dir_all(usage.join("empty-folder")).unwrap();

    assert_eq!(summary::sessions(&usage), [older.clone(), dir.clone()]);
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let mut out = Vec::new();
        let code = summary::run(&args, &mut out);
        (code, String::from_utf8(out).unwrap())
    };
    let root_arg = usage.to_str().unwrap();
    let (code, listed) = run(&["--list", "--root", root_arg]);
    assert_eq!(code, 0);
    let listed: Vec<&str> = listed.lines().collect();
    assert_eq!(listed.len(), 2);
    assert!(
        listed[0].starts_with("20261101-080000     0.0 MB      2 events  1 notes"),
        "{}",
        listed[0]
    );
    assert!(listed[1].starts_with("20261228-123000 "), "{}", listed[1]);
    assert!(listed[1].ends_with("events  2 notes"));

    // The latest session, whole.
    let (code, whole) = run(&["--root", root_arg]);
    assert_eq!(code, 0);
    let whole: Vec<&str> = whole.lines().collect();
    assert_eq!(
        whole[0],
        format!("# {} ({} events)", dir.display(), lines(&dir).len())
    );
    assert!(whole[1].ends_with("SESSION START Pixelee Studio 1.2.3 screen [1280, 720, 2.0]"));
    assert!(whole[1].starts_with("00:00.000 12:30:00  "));
    assert_eq!(
        whole[2],
        "00:00.000 12:30:00  now on hero.aseprite layer Layer 1 frame 1"
    );
    assert_eq!(whole[3], "00:00.000 12:30:00  tool -> pencil");
    assert_eq!(whole[4], "00:00.010 12:30:00  edit: Step 0");
    let typed = whole
        .iter()
        .position(|line| *line == "00:00.300 12:30:00  typed \"hi'x\" (in Entry#name)")
        .unwrap();
    assert_eq!(
        whole[typed + 1],
        "00:00.300 12:30:00  key Ctrl+S (in Entry#name)"
    );
    assert!(!whole.iter().any(|line| line.contains("[screenshot")));
    assert!(whole.contains(&"00:00.300 12:30:00  left press"));
    assert!(whole.contains(&"00:00.400 12:30:00    drag"));
    assert!(whole.contains(&"00:00.400 12:30:00  ctrl+left release on canvas at (1,2) zoom 3"));
    assert!(whole.iter().any(|line| line.ends_with(
        ">>> PROBLEM MARKED: 'too dark'  context {\"file\": \"C:/art/hero.aseprite\", \"frame\": 2, \"layer\": \"Layer 1\", \"size\": [32, 32], \"tool\": \"pencil\"}"
    )));
    assert_eq!(whole.last().unwrap(), &"00:00.400 12:30:00  SESSION END");

    // Only notes: the 25 events before and the one after, with gaps marked.
    let events = summary::load_events(&dir);
    let note = events.iter().position(|e| e["type"] == "note").unwrap();
    let notes = summary::timeline(
        &events,
        TimelineOptions {
            notes_only: true,
            no_drag: false,
        },
    );
    assert!(notes[0].ends_with(&summary::describe(&events[note - 25])));
    assert!(notes[0].ends_with("edit: Step 14"));
    let after = notes
        .iter()
        .position(|line| line.ends_with("edit: After"))
        .unwrap();
    assert_eq!(notes[after + 1], "   ...");
    assert!(notes[after + 2].ends_with("edit: Later 5"));
    assert!(notes.last().unwrap().ends_with("edit: Last"));
    assert_eq!(notes.iter().filter(|line| *line == "   ...").count(), 1);
    assert!(
        !notes
            .iter()
            .any(|line| line.contains("SESSION") || line.contains("Later 4"))
    );
    // Hiding drags leaves no gap marker in their place.
    let (_, no_drag) = run(&[dir.to_str().unwrap(), "--no-drag"]);
    assert!(!no_drag.contains("drag"));
    assert!(!no_drag.contains("   ..."));
    let (_, older_notes) = run(&[older.to_str().unwrap(), "--notes"]);
    assert!(older_notes.contains("01:01.001 08:01:01  >>> PROBLEM MARKED: 'x'  context {}"));

    // Bad use and empty roots.
    assert_eq!(run(&["--bogus"]).0, 2);
    assert_eq!(run(&["--root"]).0, 2);
    assert_eq!(run(&["a", "b", "--root", root_arg]).0, 2);
    let nothing = root.path().join("nothing");
    let (code, text) = run(&["--root", nothing.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(text.starts_with("no recordings under"));
    assert_eq!(
        run(&["--list", "--root", nothing.to_str().unwrap()]),
        (0, String::new())
    );
}
