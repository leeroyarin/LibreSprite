// SPDX-License-Identifier: GPL-2.0-only

//! The H02 rows in docs/migration/coverage/import-versions.md. Each test
//! drives the server's frame hook on the test thread, as the desktop editor
//! does, while client threads talk to it over its socket.

use super::*;
use pixelee_codecs::Project;
use pixelee_core::{Depth, Layer, Sprite};
use pixelee_editor::{Document, Edit};
use pixelee_ui::{InputEvent, Key, Mods, PointerButton, Screenshot, Widget};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use tempfile::TempDir;

/// A stand-in for the desktop editor.
#[derive(Default)]
struct Fake {
    document: Option<Document>,
    path: Option<PathBuf>,
    edits: usize,
    modal: bool,
    closed: bool,
    pointer: Option<[f32; 2]>,
    injected: Vec<(Instant, InputEvent)>,
    widgets: Vec<Widget>,
    shape: &'static str,
    scale: f32,
    shot_requests: usize,
    screenshot: Option<Screenshot>,
    cel: Option<[f32; 4]>,
}

impl Fake {
    fn with_sprite(width: u16, layers: usize) -> Self {
        let mut sprite = Sprite::empty(width, 3, Depth::Rgba).unwrap();
        for index in 0..layers {
            sprite
                .add_layer(Layer::image(format!("Layer {index}")), 0)
                .unwrap();
        }
        Self {
            document: Some(Document::new(Project::new(sprite))),
            path: Some(PathBuf::from("art.ase")),
            ..Self::default()
        }
    }
}

impl UiHost for Fake {
    fn active_document(&mut self) -> Option<(&mut Document, Option<&Path>)> {
        let path = self.path.as_deref();
        self.document.as_mut().map(|document| (document, path))
    }

    fn record_edit(&mut self, _edit: Edit) {
        self.edits += 1;
    }

    fn tool(&self) -> Option<String> {
        Some("pencil".into())
    }

    fn modal_open(&self) -> bool {
        self.modal
    }

    fn request_close(&mut self) {
        self.closed = true;
    }

    fn pointer(&self) -> Option<[f32; 2]> {
        self.pointer
    }

    fn inject(&mut self, event: InputEvent) {
        self.injected.push((Instant::now(), event));
    }

    fn widgets(&self) -> Vec<Widget> {
        self.widgets.clone()
    }

    fn cursor_shape(&self) -> &'static str {
        self.shape
    }

    fn screen_rect(&self) -> [f32; 4] {
        [0.0, 0.0, 800.4, 600.6]
    }

    fn scale(&self) -> f32 {
        self.scale
    }

    fn request_screenshot(&mut self) {
        self.shot_requests += 1;
    }

    fn take_screenshot(&mut self) -> Option<Screenshot> {
        if self.shot_requests == 0 {
            return None;
        }
        self.screenshot.take()
    }

    fn active_cel_screen(&self) -> Option<[f32; 4]> {
        self.cel
    }
}

/// A server in a new folder whose `kill` sets the returned flag instead of
/// ending the test process.
fn server() -> (TempDir, UiTest, Arc<AtomicBool>) {
    let dir = tempfile::tempdir().unwrap();
    let mut server = start(Some(dir.path().join("ui").into()), true)
        .unwrap()
        .unwrap();
    let killed = Arc::new(AtomicBool::new(false));
    let flag = killed.clone();
    server.exit = Box::new(move || flag.store(true, Ordering::SeqCst));
    (dir, server, killed)
}

fn ready(dir: &TempDir) -> Value {
    let text = fs::read_to_string(dir.path().join("ui/ready.json")).unwrap();
    assert!(text.ends_with('\n'));
    serde_json::from_str(&text).unwrap()
}

fn token_of(dir: &TempDir) -> String {
    ready(dir)["token"].as_str().unwrap().to_owned()
}

fn log(dir: &TempDir) -> Vec<String> {
    fs::read_to_string(dir.path().join("ui/server.log"))
        .unwrap()
        .lines()
        .map(|line| {
            let (at, text) = line.split_once(' ').unwrap();
            assert!(at.parse::<u64>().is_ok(), "{line}");
            text.to_owned()
        })
        .collect()
}

/// A request line carrying the token.
fn request(token: &str, id: i64, op: &str, mut fields: Value) -> String {
    let object = fields.as_object_mut().unwrap();
    object.insert("id".into(), id.into());
    object.insert("op".into(), op.into());
    object.insert("token".into(), token.into());
    fields.to_string()
}

/// Sends `lines` from a new thread and reads replies until the server
/// closes the connection or `replies` have come back.
fn client(server: &UiTest, lines: Vec<String>, replies: usize) -> JoinHandle<Vec<Value>> {
    let address = server.address();
    std::thread::spawn(move || {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        for line in &lines {
            stream.write_all(line.as_bytes()).unwrap();
            stream.write_all(b"\n").unwrap();
        }
        BufReader::new(stream)
            .lines()
            .take(replies)
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect()
    })
}

/// Runs frames until every client has finished. `stall` makes the first
/// frame of each command take that long.
fn drive(
    server: &mut UiTest,
    host: &mut Fake,
    clients: Vec<JoinHandle<Vec<Value>>>,
    stall: Duration,
) -> Vec<Vec<Value>> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !clients.iter().all(JoinHandle::is_finished) {
        assert!(Instant::now() < deadline, "clients did not finish");
        let idle = server.running.is_none();
        server.frame(host);
        if idle && server.running.is_some() {
            std::thread::sleep(stall);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    clients
        .into_iter()
        .map(|client| client.join().unwrap())
        .collect()
}

fn one(server: &mut UiTest, host: &mut Fake, lines: Vec<String>, replies: usize) -> Vec<Value> {
    let client = client(server, lines, replies);
    drive(server, host, vec![client], Duration::ZERO).remove(0)
}

#[test]
fn test_server_transport() {
    let (dir, mut server, _) = server();
    let mut host = Fake::default();
    assert!(server.address().ip().is_loopback());
    let token = token_of(&dir);
    assert_eq!(token.len(), 32);
    assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let (other, _second, _) = self::server();
    assert_ne!(token_of(&other), token);

    // A missing or wrong token is refused and the connection closed, so
    // the command after it never runs.
    let ping = request(&token, 2, "ping", json!({}));
    let missing = json!({ "id": 1, "op": "ping" }).to_string();
    let replies = one(&mut server, &mut host, vec![missing, ping.clone()], 2);
    assert_eq!(
        replies,
        [json!({ "id": 1, "ok": false, "error": "bad token" })]
    );
    let wrong = request(&"0".repeat(32), 3, "ping", json!({}));
    let replies = one(&mut server, &mut host, vec![wrong, ping.clone()], 2);
    assert_eq!(
        replies,
        [json!({ "id": 3, "ok": false, "error": "bad token" })]
    );
    let short = request(&token[..31], 4, "ping", json!({}));
    let replies = one(&mut server, &mut host, vec![short], 1);
    assert_eq!(replies[0]["error"], "bad token");
    let replies = one(&mut server, &mut host, vec![ping], 1);
    assert_eq!(replies[0]["ok"], true);
    let log = log(&dir);
    assert!(log.iter().any(|line| line == "bad token id=1"));
    assert!(log.iter().any(|line| line == "bad token id=3"));

    assert!(same("abc", "abc"));
    assert!(!same("abc", "abd"));
    assert!(!same("abc", "xbc"));
    assert!(!same("ab", "abc"));
    assert!(!same("", "abc"));
}

#[test]
fn test_server_starts_only_in_gui_with_dir() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("ui");
    assert!(start(None, true).unwrap().is_none());
    assert!(start(Some(OsString::new()), true).unwrap().is_none());
    assert!(start(Some(folder.clone().into()), false).unwrap().is_none());
    assert!(!folder.exists());
    assert!(start(Some(folder.clone().into()), true).unwrap().is_some());
    assert!(folder.join("ready.json").exists());
}

#[test]
fn test_server_writes_ready_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("a/b");
    let server = start(Some(folder.clone().into()), true).unwrap().unwrap();
    let text = fs::read_to_string(folder.join("ready.json")).unwrap();
    assert!(text.ends_with('\n'));
    let ready: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(ready["ready"], true);
    assert_eq!(ready["pid"], std::process::id());
    assert_eq!(ready["port"], server.address().port());
    assert!(ready["token"].is_string());
    assert_eq!(ready.as_object().unwrap().len(), 4);
    let log = fs::read_to_string(folder.join("server.log")).unwrap();
    assert!(log.ends_with(&format!("ready port={}\n", server.address().port())));
}

#[test]
fn test_server_rejects_bad_json_lines() {
    let (dir, mut server, _) = server();
    let mut host = Fake::default();
    let token = token_of(&dir);
    let lines = vec![
        String::new(),
        "not json".into(),
        "[1, 2]".into(),
        "42".into(),
        request(&token, 7, "ping", json!({})),
    ];
    let replies = one(&mut server, &mut host, lines, 5);
    let bad = json!({ "id": -1, "ok": false, "error": "bad json" });
    assert_eq!(replies[..4], [bad.clone(), bad.clone(), bad.clone(), bad]);
    assert_eq!(replies[4]["id"], 7);
    assert_eq!(replies[4]["ok"], true);
    let log = log(&dir);
    assert_eq!(log.iter().filter(|line| *line == "bad cmd").count(), 4);
}

#[test]
fn test_server_answers_with_id_and_timing() {
    let (dir, mut server, _) = server();
    let mut host = Fake {
        pointer: Some([3.5, 4.0]),
        ..Fake::default()
    };
    let token = token_of(&dir);

    // The id comes back as sent, with the timing fields, after the default
    // settle time.
    let ping = json!({ "id": "abc", "op": "ping", "token": token }).to_string();
    let started = Instant::now();
    let replies = one(&mut server, &mut host, vec![ping], 1);
    assert!(started.elapsed() >= SETTLE);
    let reply = replies[0].as_object().unwrap();
    assert_eq!(reply["id"], "abc");
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["cursor"], json!([3.5, 4.0]));
    assert!(reply["uiMaxGapMs"].is_u64());
    assert_eq!(reply.len(), 4);

    // A request without an id is answered with id -1, and settle can be
    // shortened.
    host.pointer = None;
    let ping = json!({ "op": "ping", "token": token, "settle": 0 }).to_string();
    let replies = one(&mut server, &mut host, vec![ping], 1);
    assert_eq!(replies[0]["id"], -1);
    assert_eq!(replies[0]["cursor"], Value::Null);

    // A longer settle delays the reply.
    let ping = request(&token, 1, "ping", json!({ "settle": 150 }));
    let started = Instant::now();
    one(&mut server, &mut host, vec![ping], 1);
    assert!(started.elapsed() >= Duration::from_millis(150));

    // A stalled frame while a command runs shows in uiMaxGapMs, and a long
    // command with steady frames does not.
    let sleep = request(&token, 2, "sleep", json!({ "ms": 20, "settle": 0 }));
    let client = client(&server, vec![sleep], 1);
    let replies = drive(
        &mut server,
        &mut host,
        vec![client],
        Duration::from_millis(120),
    );
    assert!(replies[0][0]["uiMaxGapMs"].as_u64().unwrap() >= 100);
    let sleep = request(&token, 3, "sleep", json!({ "ms": 150, "settle": 0 }));
    let replies = one(&mut server, &mut host, vec![sleep], 1);
    assert!(replies[0]["uiMaxGapMs"].as_u64().unwrap() < 100);
}

#[test]
fn test_server_error_replies() {
    let (dir, mut server, _) = server();
    let mut host = Fake::default();
    let token = token_of(&dir);
    let lines = vec![
        request(&token, 1, "fly", json!({})),
        json!({ "id": 2, "token": token }).to_string(),
        request(&token, 3, "js", json!({})),
        request(&token, 4, "js", json!({ "code": 5 })),
        request(&token, 5, "ping", json!({})),
    ];
    let replies = one(&mut server, &mut host, lines, 5);
    let errors: Vec<_> = replies.iter().map(|reply| &reply["error"]).collect();
    assert_eq!(
        errors[..4],
        [
            "unknown op: fly",
            "unknown op: ",
            "js needs code",
            "js needs code"
        ]
    );
    for (index, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], index as u64 + 1);
        assert_eq!(reply["ok"], index == 4);
    }
    assert!(replies[4].get("error").is_none());
}

#[test]
fn test_server_writes_replies_atomically() {
    let (dir, mut server, _) = server();
    // Enough layers for a state reply far larger than one socket write.
    let mut host = Fake::with_sprite(4, 1000);
    let token = token_of(&dir);
    let clients = (0..4)
        .map(|client_index| {
            let lines = (0..5)
                .map(|n| {
                    request(
                        &token,
                        client_index * 10 + n,
                        "state",
                        json!({ "settle": 0 }),
                    )
                })
                .collect();
            client(&server, lines, 5)
        })
        .collect();
    let replies = drive(&mut server, &mut host, clients, Duration::ZERO);
    for (client_index, replies) in replies.iter().enumerate() {
        let ids: Vec<_> = replies.iter().map(|reply| reply["id"].clone()).collect();
        let expected: Vec<_> = (0..5).map(|n| json!(client_index * 10 + n)).collect();
        assert_eq!(ids, expected);
        for reply in replies {
            assert_eq!(reply["state"]["layers"].as_array().unwrap().len(), 1000);
        }
    }
    let size = replies[0][0].to_string().len();
    assert!(size > 64 * 1024, "{size}");

    // Commands from different clients ran one at a time.
    let log = log(&dir);
    let steps: Vec<_> = log
        .iter()
        .filter_map(|line| line.split(' ').next())
        .filter(|step| matches!(*step, "begin" | "finish"))
        .collect();
    assert_eq!(steps.len(), 40);
    for pair in steps.chunks(2) {
        assert_eq!(pair, ["begin", "finish"]);
    }
}

#[test]
fn test_server_log_lines() {
    let (dir, mut server, _) = server();
    let mut host = Fake::default();
    let token = token_of(&dir);
    let lines = vec![
        request(&token, 1, "ping", json!({ "settle": 0 })),
        request(&token, 2, "fly", json!({ "settle": 0 })),
    ];
    one(&mut server, &mut host, lines, 2);
    let log = log(&dir);
    assert_eq!(
        log[1..],
        [
            "begin id=1 op=ping",
            "finish id=1 op=ping ok=true",
            "begin id=2 op=fly",
            "finish id=2 op=fly ok=false",
        ]
    );
    assert!(log[0].starts_with("ready port="));
}

#[test]
fn test_server_basic_ops() {
    let (dir, mut server, killed) = server();
    let token = token_of(&dir);

    // An idle server checks for commands less often than a busy one.
    let mut host = Fake::default();
    assert_eq!(server.frame(&mut host), Some(IDLE));

    let replies = one(
        &mut server,
        &mut host,
        vec![request(&token, 1, "ping", json!({}))],
        1,
    );
    assert_eq!(replies[0]["ok"], true);

    // state without a document.
    let replies = one(
        &mut server,
        &mut host,
        vec![request(&token, 2, "state", json!({}))],
        1,
    );
    let state = &replies[0]["state"];
    assert_eq!(state["uiAvailable"], true);
    assert_eq!(state["sprite"], Value::Null);
    assert_eq!(state["tool"], "pencil");

    // state with a document.
    let mut host = Fake::with_sprite(5, 2);
    let replies = one(
        &mut server,
        &mut host,
        vec![request(&token, 3, "state", json!({}))],
        1,
    );
    let state = &replies[0]["state"];
    assert_eq!(state["uiAvailable"], true);
    assert_eq!(state["sprite"]["width"], 5);
    assert_eq!(state["sprite"]["filename"], "art.ase");
    assert_eq!(state["layers"].as_array().unwrap().len(), 2);

    // sleep waits at least its time, running frames meanwhile.
    let started = Instant::now();
    let replies = one(
        &mut server,
        &mut host,
        vec![request(
            &token,
            4,
            "sleep",
            json!({ "ms": 80, "settle": 0 }),
        )],
        1,
    );
    assert!(started.elapsed() >= Duration::from_millis(80));
    assert_eq!(replies[0]["ok"], true);

    // quit closes as the window's close button does, and replies first.
    let replies = one(
        &mut server,
        &mut host,
        vec![request(&token, 5, "quit", json!({}))],
        1,
    );
    assert_eq!(replies[0]["ok"], true);
    assert!(host.closed);
    assert!(!killed.load(Ordering::SeqCst));

    // kill ends the process without a reply.
    let lines = vec![
        request(&token, 6, "kill", json!({})),
        request(&token, 7, "ping", json!({})),
    ];
    let replies = one(&mut server, &mut host, lines, 2);
    assert!(replies.is_empty());
    assert!(killed.load(Ordering::SeqCst));
    assert!(server.running.is_none());
    assert!(log(&dir).iter().any(|line| line == "kill id=6"));
}

#[cfg(feature = "scripting")]
#[test]
fn test_server_script_op_and_modal_dialog() {
    let (dir, mut server, _) = server();
    let token = token_of(&dir);
    let mut host = Fake::with_sprite(4, 1);
    let js = |id, code: &str| request(&token, id, "js", json!({ "code": code, "settle": 0 }));
    let lines = vec![
        js(1, "console.log('hi'); console.log(app.activeSprite.width)"),
        js(2, "app.activeSprite.width = 6"),
        js(3, "throw new Error('boom')"),
    ];
    let replies = one(&mut server, &mut host, lines, 3);
    assert_eq!(replies[0]["ok"], true);
    assert_eq!(replies[0]["output"], "hi\n4");
    assert_eq!(replies[0]["error"], Value::Null);
    // The edit is one undo step the editor records.
    assert_eq!(replies[1]["ok"], true);
    assert_eq!(host.edits, 1);
    assert_eq!(host.document.as_ref().unwrap().sprite().width, 6);
    assert_eq!(replies[2]["ok"], false);
    assert!(replies[2]["error"].as_str().unwrap().contains("boom"));
    assert_eq!(host.edits, 1);

    // A script that leaves a modal dialog open fails with a known message.
    host.modal = true;
    let replies = one(&mut server, &mut host, vec![js(4, "console.log(1)")], 1);
    assert_eq!(replies[0]["ok"], false);
    assert_eq!(replies[0]["error"], "modal dialog open");
    assert_eq!(replies[0]["output"], "1");

    // Without a document, a script still runs.
    let mut host = Fake::default();
    let replies = one(&mut server, &mut host, vec![js(5, "console.log(2 + 3)")], 1);
    assert_eq!(replies[0]["ok"], true);
    assert_eq!(replies[0]["output"], "5");
}

#[cfg(not(feature = "scripting"))]
#[test]
fn test_server_script_op_and_modal_dialog() {
    let (dir, mut server, _) = server();
    let token = token_of(&dir);
    let mut host = Fake::default();
    let line = request(&token, 1, "js", json!({ "code": "1" }));
    let replies = one(&mut server, &mut host, vec![line], 1);
    assert_eq!(replies[0]["ok"], false);
    assert_eq!(
        replies[0]["error"],
        "js requires a build with --features scripting"
    );
}

// The H03 rows: the fake host records injected input with its time, and
// serves a widget tree, a cursor shape, a screenshot and a cel rectangle.

fn widget(id: u64, role: &str, text: &str, rect: [f32; 4], children: Vec<Widget>) -> Widget {
    Widget {
        id,
        role: role.into(),
        text: text.into(),
        rect,
        visible: true,
        enabled: true,
        children,
        ..Widget::default()
    }
}

/// A window with a button row, a hidden panel whose child is visible, and
/// a focused text entry.
fn widget_host() -> Fake {
    let mut hidden = widget(
        5,
        "Group",
        "Hidden",
        [0.0, 100.0, 50.0, 50.0],
        vec![widget(6, "Button", "OK", [10.0, 110.0, 20.0, 10.0], vec![])],
    );
    hidden.visible = false;
    let mut cancel = widget(3, "Button", "Cancel", [60.0, 10.0, 40.0, 20.0], vec![]);
    cancel.enabled = false;
    let mut grid = widget(4, "CheckBox", "Grid", [110.2, 10.6, 30.0, 20.0], vec![]);
    grid.selected = true;
    let mut entry = widget(12, "TextInput", "Name", [0.0, 200.0, 100.0, 20.0], vec![]);
    entry.value = Some("abc".into());
    entry.focus = true;
    let row = widget(
        8,
        "GenericContainer",
        "",
        [0.0, 0.0, 200.0, 40.0],
        vec![
            widget(2, "Button", "OK", [10.0, 10.0, 40.0, 20.0], vec![]),
            cancel,
            grid,
        ],
    );
    Fake {
        widgets: vec![widget(
            1,
            "Window",
            "",
            [0.0, 0.0, 800.0, 600.0],
            vec![row, hidden, entry],
        )],
        shape: "arrow",
        scale: 1.5,
        ..Fake::default()
    }
}

fn run_op(server: &mut UiTest, host: &mut Fake, dir: &TempDir, op: &str, fields: Value) -> Value {
    let line = request(&token_of(dir), 1, op, fields);
    one(server, host, vec![line], 1).remove(0)
}

/// The injected events with the time since the first, in whole
/// milliseconds rounded down.
fn timeline(host: &mut Fake) -> Vec<(u128, InputEvent)> {
    let events = std::mem::take(&mut host.injected);
    let start = events.first().map(|(at, _)| *at);
    events
        .into_iter()
        .map(|(at, event)| (at.duration_since(start.unwrap()).as_millis(), event))
        .collect()
}

/// Checks the events and that each came at least `gap` ms after the one
/// before it (1 ms is allowed for the clock read before each frame).
fn assert_steps(got: &[(u128, InputEvent)], want: &[(u128, InputEvent)]) {
    let events: Vec<&InputEvent> = got.iter().map(|(_, event)| event).collect();
    let wanted: Vec<&InputEvent> = want.iter().map(|(_, event)| event).collect();
    assert_eq!(events, wanted);
    for pair in got.windows(2).zip(want.windows(2)) {
        let ([(a, _), (b, _)], [_, (gap, _)]) = pair else {
            unreachable!()
        };
        assert!(b - a + 1 >= *gap, "{b} - {a} < {gap}");
    }
}

const NONE: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};

fn moved(pos: [f32; 2], mods: Mods) -> InputEvent {
    InputEvent::PointerMove { pos, mods }
}

fn button(pos: [f32; 2], button: PointerButton, pressed: bool, mods: Mods) -> InputEvent {
    InputEvent::PointerButton {
        pos,
        button,
        pressed,
        mods,
    }
}

#[test]
fn test_server_ignores_native_input_by_default() {
    let (_dir, mut server, _) = server();
    assert!(server.ignores_native_input());
    server.real_input = true;
    assert!(!server.ignores_native_input());
    assert!(!keeps_real_input(None));
    assert!(!keeps_real_input(Some("0".into())));
    assert!(!keeps_real_input(Some("".into())));
    assert!(keeps_real_input(Some("1".into())));
}

#[test]
fn test_server_ui_tree() {
    let (dir, mut server, _) = server();
    let mut host = widget_host();
    let reply = run_op(&mut server, &mut host, &dir, "ui", json!({}));
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["shape"], "arrow");
    assert_eq!(reply["screen"], json!([0, 0, 800, 601]));
    let window = &reply["windows"][0];
    assert_eq!(reply["windows"].as_array().unwrap().len(), 1);
    assert_eq!(window["cls"], "Window");
    assert_eq!(window["id"], "1");
    assert_eq!(window.get("text"), None);
    assert_eq!(window["rect"], json!([0, 0, 800, 600]));
    assert_eq!(window["screen"], json!([0, 0, 1200, 900]));
    // The hidden panel is left out.
    let children = window["children"].as_array().unwrap();
    assert_eq!(children.len(), 2);
    let row = &children[0]["children"];
    assert_eq!(
        row[0],
        json!({
            "cls": "Button", "id": "2", "text": "OK", "rect": [10, 10, 40, 20],
            "screen": [15, 15, 60, 30], "visible": true, "enabled": true,
        })
    );
    assert_eq!(row[1]["enabled"], false);
    assert_eq!(row[2]["selected"], true);
    assert_eq!(row[2]["rect"], json!([110, 11, 30, 20]));
    assert_eq!(row[0].get("selected"), None);
    let entry = &children[1];
    assert_eq!(entry["value"], "abc");
    assert_eq!(entry["focus"], true);
    assert_eq!(row[0].get("focus"), None);

    // maxDepth stops the children; all includes hidden widgets.
    let reply = run_op(&mut server, &mut host, &dir, "ui", json!({ "maxDepth": 1 }));
    let children = reply["windows"][0]["children"].as_array().unwrap();
    assert!(children.iter().all(|child| child.get("children").is_none()));
    let reply = run_op(&mut server, &mut host, &dir, "ui", json!({ "maxDepth": 0 }));
    assert_eq!(reply["windows"][0].get("children"), None);
    let reply = run_op(&mut server, &mut host, &dir, "ui", json!({ "all": true }));
    let hidden = &reply["windows"][0]["children"][1];
    assert_eq!(hidden["text"], "Hidden");
    assert_eq!(hidden["visible"], false);
    assert_eq!(hidden["children"][0]["text"], "OK");
    host.widgets[0].visible = false;
    let reply = run_op(&mut server, &mut host, &dir, "ui", json!({}));
    assert_eq!(reply["windows"], json!([]));
    let reply = run_op(&mut server, &mut host, &dir, "ui", json!({ "all": true }));
    assert_eq!(reply["windows"].as_array().unwrap().len(), 1);
}

#[test]
fn test_server_find_selectors() {
    let (dir, mut server, _) = server();
    let mut host = widget_host();
    let mut find = |fields: Value| {
        let reply = run_op(&mut server, &mut host, &dir, "find", fields);
        (
            reply["ok"].clone(),
            reply["matches"].clone(),
            reply["error"].clone(),
        )
    };
    // Exact text; the OK in the hidden panel is visible itself, so it
    // matches, in tree order.
    let (ok, matches, _) = find(json!({ "text": "OK" }));
    assert_eq!(ok, true);
    assert_eq!(matches.as_array().unwrap().len(), 2);
    assert_eq!(
        matches[0],
        json!({ "cls": "Button", "text": "OK", "id": "2", "selected": false,
                "enabled": true, "rect": [10, 10, 40, 20] })
    );
    assert_eq!(matches[1]["id"], "6");
    assert_eq!(find(json!({ "text": "O" })).1, json!([]));
    // The hidden panel never matches.
    assert_eq!(find(json!({ "text": "Hidden" })).1, json!([]));
    // Exact widget id, and role substring.
    let (_, matches, _) = find(json!({ "wid": "4" }));
    assert_eq!(matches[0]["text"], "Grid");
    assert_eq!(matches[0]["selected"], true);
    assert_eq!(find(json!({ "wid": "40" })).1, json!([]));
    // The id matches whole: 1 is the window, not the entry with id 12.
    let (_, matches, _) = find(json!({ "wid": "1" }));
    assert_eq!(matches.as_array().unwrap().len(), 1);
    assert_eq!(matches[0]["cls"], "Window");
    let (_, matches, _) = find(json!({ "cls": "Butt" }));
    let texts: Vec<&str> = matches
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["OK", "Cancel", "OK"]);
    assert_eq!(matches[1]["enabled"], false);
    // Every given selector must match.
    let (_, matches, _) = find(json!({ "cls": "Button", "text": "Cancel" }));
    assert_eq!(matches[0]["id"], "3");
    assert_eq!(
        find(json!({ "cls": "CheckBox", "text": "OK" })).1,
        json!([])
    );
    // At least one selector.
    let (ok, _, error) = find(json!({ "nth": 1 }));
    assert_eq!(ok, false);
    assert_eq!(error, "find needs text, wid or cls");
    assert_eq!(find(json!({ "text": "" })).2, "find needs text, wid or cls");
}

#[test]
fn test_server_pointer_ops() {
    let (dir, mut server, _) = server();
    let mut host = widget_host();
    let ok = [30.0, 20.0];
    let step = 20;
    let left = PointerButton::Left;

    // click_widget by selector, with the widget in the reply.
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "click_widget",
        json!({ "text": "OK", "stepMs": step }),
    );
    assert_eq!(reply["ok"], true);
    assert_eq!(
        reply["widget"],
        json!({ "cls": "Button", "text": "OK", "rect": [10, 10, 40, 20] })
    );
    assert_steps(
        &timeline(&mut host),
        &[
            (0, moved(ok, NONE)),
            (20, moved(ok, NONE)),
            (40, button(ok, left, true, NONE)),
            (40, button(ok, left, false, NONE)),
        ],
    );
    // nth picks the second match.
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "click",
        json!({ "cls": "Button", "nth": 1, "stepMs": 0, "button": "right" }),
    );
    assert_eq!(reply["widget"]["text"], "Cancel");
    let events = timeline(&mut host);
    assert_eq!(
        events[2].1,
        button([80.0, 20.0], PointerButton::Right, true, NONE)
    );

    // A position, with modifiers released at the end.
    let shift_ctrl = Mods {
        shift: true,
        ctrl: true,
        alt: false,
    };
    let at = [5.0, 7.5];
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "double_click",
        json!({ "x": 5, "y": 7.5, "mods": "ctrl+shift", "button": "middle", "stepMs": step }),
    );
    assert_eq!(reply.get("widget"), None);
    let middle = PointerButton::Middle;
    assert_steps(
        &timeline(&mut host),
        &[
            (0, moved(at, shift_ctrl)),
            (20, moved(at, shift_ctrl)),
            (40, button(at, middle, true, shift_ctrl)),
            (40, button(at, middle, false, shift_ctrl)),
            (20, button(at, middle, true, shift_ctrl)),
            (20, button(at, middle, false, shift_ctrl)),
            (0, InputEvent::Modifiers(NONE)),
        ],
    );

    let mut ops = |op: &str, extra: Value| {
        let mut fields = json!({ "x": 5, "y": 7.5, "stepMs": step });
        fields
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let reply = run_op(&mut server, &mut host, &dir, op, fields);
        (reply, timeline(&mut host))
    };
    let (_, events) = ops("mouse_move", json!({}));
    assert_steps(&events, &[(0, moved(at, NONE)), (20, moved(at, NONE))]);
    let (_, events) = ops("mouse_down", json!({}));
    assert_steps(
        &events,
        &[
            (0, moved(at, NONE)),
            (20, moved(at, NONE)),
            (20, button(at, left, true, NONE)),
        ],
    );
    let (_, events) = ops("mouse_up", json!({ "mods": ["alt"] }));
    let alt = Mods { alt: true, ..NONE };
    assert_steps(
        &events,
        &[
            (0, moved(at, alt)),
            (20, moved(at, alt)),
            (20, button(at, left, false, alt)),
            (0, InputEvent::Modifiers(NONE)),
        ],
    );
    let (_, events) = ops("wheel", json!({ "dx": 1, "dy": -3 }));
    assert_steps(
        &events,
        &[
            (0, moved(at, NONE)),
            (20, moved(at, NONE)),
            (
                40,
                InputEvent::Wheel {
                    pos: at,
                    delta: [1.0, -3.0],
                    mods: NONE,
                },
            ),
        ],
    );
    // Errors send no input.
    let (reply, events) = ops("click", json!({ "button": "x1" }));
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "unknown button 'x1'");
    assert!(events.is_empty());
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "click",
        json!({ "text": "Nope" }),
    );
    assert_eq!(reply["error"], "widget not found (matches: 0)");
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "click",
        json!({ "text": "OK", "nth": 2 }),
    );
    assert_eq!(reply["error"], "widget not found (matches: 2)");
    let reply = run_op(&mut server, &mut host, &dir, "click", json!({ "x": 3 }));
    assert_eq!(reply["error"], "widget not found (matches: 0)");
    assert!(host.injected.is_empty());
}

#[test]
fn test_server_drag_via_points() {
    let (dir, mut server, _) = server();
    let mut host = Fake::default();
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "drag",
        json!({ "x1": 0, "y1": 0, "via": [[8, 0]], "x2": 8, "y2": 4,
                "steps": 2, "stepMs": 10, "mods": "shift" }),
    );
    assert_eq!(reply["ok"], true);
    let shift = Mods {
        shift: true,
        ..NONE
    };
    let left = PointerButton::Left;
    assert_steps(
        &timeline(&mut host),
        &[
            (0, moved([0.0, 0.0], shift)),
            (10, moved([0.0, 0.0], shift)),
            (30, button([0.0, 0.0], left, true, shift)),
            (10, moved([4.0, 0.0], shift)),
            (10, moved([8.0, 0.0], shift)),
            (10, moved([8.0, 2.0], shift)),
            (10, moved([8.0, 4.0], shift)),
            (30, button([8.0, 4.0], left, false, shift)),
            (0, InputEvent::Modifiers(NONE)),
        ],
    );
    // Eight steps by default, and at least one.
    run_op(
        &mut server,
        &mut host,
        &dir,
        "drag",
        json!({ "x1": 0, "y1": 0, "x2": 16, "y2": 0, "stepMs": 0, "button": "right" }),
    );
    let events = timeline(&mut host);
    assert_eq!(events.len(), 2 + 1 + 8 + 1);
    assert_eq!(events[3].1, moved([2.0, 0.0], NONE));
    assert_eq!(
        events[11].1,
        button([16.0, 0.0], PointerButton::Right, false, NONE)
    );
    run_op(
        &mut server,
        &mut host,
        &dir,
        "drag",
        json!({ "x1": 0, "y1": 0, "x2": 16, "y2": 0, "stepMs": 0, "steps": 0 }),
    );
    assert_eq!(timeline(&mut host).len(), 2 + 1 + 1 + 1);
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "drag",
        json!({ "button": "left2" }),
    );
    assert_eq!(reply["error"], "unknown button 'left2'");
}

#[test]
fn test_server_key_and_type() {
    let (dir, mut server, _) = server();
    let mut host = Fake::default();
    let key = |key, pressed, text: Option<char>, mods| InputEvent::Key {
        key,
        pressed,
        text,
        mods,
    };
    let shift = Mods {
        shift: true,
        ..NONE
    };
    let ctrl = Mods { ctrl: true, ..NONE };
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "key",
        json!({ "key": "z", "mods": "ctrl", "stepMs": 20 }),
    );
    assert_eq!(reply["ok"], true);
    assert_steps(
        &timeline(&mut host),
        &[
            (0, key(Key::Letter('z'), true, Some('z'), ctrl)),
            (40, key(Key::Letter('z'), false, Some('z'), ctrl)),
            (0, InputEvent::Modifiers(NONE)),
        ],
    );
    // A single uppercase letter adds Shift.
    run_op(
        &mut server,
        &mut host,
        &dir,
        "key",
        json!({ "key": "B", "stepMs": 0 }),
    );
    let events = timeline(&mut host);
    assert_eq!(events[0].1, key(Key::Letter('b'), true, Some('B'), shift));
    assert_eq!(events[2].1, InputEvent::Modifiers(NONE));
    run_op(
        &mut server,
        &mut host,
        &dir,
        "key",
        json!({ "key": "F12", "stepMs": 0 }),
    );
    let events = timeline(&mut host);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].1, key(Key::F(12), true, None, NONE));

    let names = [
        ("a", Key::Letter('a'), Some('a')),
        ("7", Key::Digit(7), Some('7')),
        (" ", Key::Space, Some(' ')),
        ("space", Key::Space, Some(' ')),
        ("-", Key::Minus, Some('-')),
        ("minus", Key::Minus, Some('-')),
        ("=", Key::Equals, Some('=')),
        ("equals", Key::Equals, Some('=')),
        (";", Key::Semicolon, Some(';')),
        (".", Key::Period, Some('.')),
        ("f1", Key::F(1), None),
        ("enter", Key::Enter, None),
        ("Return", Key::Enter, None),
        ("esc", Key::Escape, None),
        ("escape", Key::Escape, None),
        ("tab", Key::Tab, None),
        ("backspace", Key::Backspace, None),
        ("delete", Key::Delete, None),
        ("del", Key::Delete, None),
        ("home", Key::Home, None),
        ("end", Key::End, None),
        ("pageup", Key::PageUp, None),
        ("pagedown", Key::PageDown, None),
        ("left", Key::Left, None),
        ("right", Key::Right, None),
        ("up", Key::Up, None),
        ("down", Key::Down, None),
    ];
    for (name, want, text) in names {
        assert_eq!(ops::key_from_name(name), Some((want, text)), "{name}");
    }
    for bad in ["", "f0", "f13", "fx", "aa", "é", "pgup"] {
        assert_eq!(ops::key_from_name(bad), None, "{bad}");
    }
    let reply = run_op(&mut server, &mut host, &dir, "key", json!({ "key": "f13" }));
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "unknown key 'f13'");
    assert!(host.injected.is_empty());

    // Type: keys with their characters, Shift for capitals, Enter and Tab,
    // and other characters as text.
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "type",
        json!({ "text": "aB\n\té", "stepMs": 10 }),
    );
    assert_eq!(reply["ok"], true);
    assert_steps(
        &timeline(&mut host),
        &[
            (0, key(Key::Letter('a'), true, Some('a'), NONE)),
            (10, key(Key::Letter('a'), false, Some('a'), NONE)),
            (10, key(Key::Letter('b'), true, Some('B'), shift)),
            (10, key(Key::Letter('b'), false, Some('B'), shift)),
            (10, key(Key::Enter, true, None, NONE)),
            (10, key(Key::Enter, false, None, NONE)),
            (10, key(Key::Tab, true, None, NONE)),
            (10, key(Key::Tab, false, None, NONE)),
            (10, InputEvent::Text("é".into())),
            (0, InputEvent::Modifiers(NONE)),
        ],
    );
    run_op(
        &mut server,
        &mut host,
        &dir,
        "type",
        json!({ "text": "x", "stepMs": 0 }),
    );
    assert_eq!(timeline(&mut host).len(), 2);
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "type",
        json!({ "text": "ok\u{7}" }),
    );
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "cannot type U+0007");
    assert!(host.injected.is_empty());
}

#[test]
fn test_server_cursor_names() {
    let (dir, mut server, _) = server();
    let mut host = Fake {
        shape: "sizeNE",
        ..Fake::default()
    };
    let reply = run_op(&mut server, &mut host, &dir, "cursor", json!({}));
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["shape"], "sizeNE");
    host.shape = "outside";
    let reply = run_op(&mut server, &mut host, &dir, "cursor", json!({}));
    assert_eq!(reply["shape"], "outside");
}

#[test]
fn test_server_screenshot_op() {
    let (dir, mut server, _) = server();
    let mut pixels = vec![0u8; 3 * 2 * 4];
    pixels[..4].copy_from_slice(&[255, 0, 0, 0]);
    let mut host = Fake {
        scale: 2.0,
        screenshot: Some(Screenshot {
            width: 3,
            height: 2,
            rgba: pixels.clone(),
        }),
        ..Fake::default()
    };
    let reply = run_op(&mut server, &mut host, &dir, "screenshot", json!({}));
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "screenshot needs 'path'");
    assert_eq!(host.shot_requests, 0);

    let path = dir.path().join("shot.png");
    let started = Instant::now();
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "screenshot",
        json!({ "path": path }),
    );
    assert!(started.elapsed() >= Duration::from_millis(80));
    assert_eq!(reply["ok"], true);
    assert_eq!(
        reply["screenshot"],
        json!({ "path": path.display().to_string(), "width": 3, "height": 2,
                "scale": 2.0, "saveResult": 0 })
    );
    assert_eq!(host.shot_requests, 1);
    let sprite = Project::open(&path).unwrap().sprite;
    assert_eq!((sprite.width, sprite.height), (3, 2));
    let layer = sprite.layers()[0].id();
    let image = sprite.image(0, layer).unwrap();
    // The picture is saved opaque.
    assert_eq!(&image.to_bytes()[..8], &[255, 0, 0, 255, 0, 0, 0, 255]);

    // The format follows the extension.
    host.screenshot = Some(Screenshot {
        width: 3,
        height: 2,
        rgba: pixels.clone(),
    });
    let bmp = dir.path().join("shot.bmp");
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "screenshot",
        json!({ "path": bmp }),
    );
    assert_eq!(reply["ok"], true);
    assert_eq!(&fs::read(&bmp).unwrap()[..2], b"BM");

    // A failed save and a window that gives no picture fail the op.
    host.screenshot = Some(Screenshot {
        width: 3,
        height: 2,
        rgba: pixels,
    });
    let bad = dir.path().join("missing/shot.png");
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "screenshot",
        json!({ "path": bad }),
    );
    assert_eq!(reply["ok"], false);
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .starts_with("could not save the screenshot"),
        "{reply}"
    );
    let reply = run_op(
        &mut server,
        &mut host,
        &dir,
        "screenshot",
        json!({ "path": path }),
    );
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "no screenshot");
}

#[test]
fn test_server_active_cel_screen() {
    let (dir, mut server, _) = server();
    let mut host = Fake {
        cel: Some([10.4, 20.6, 32.0, 16.0]),
        scale: 1.25,
        ..Fake::default()
    };
    let reply = run_op(&mut server, &mut host, &dir, "active_cel_screen", json!({}));
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["bounds"], json!([10, 21, 32, 16]));
    assert_eq!(reply["scale"], 1.25);
    host.cel = None;
    let reply = run_op(&mut server, &mut host, &dir, "active_cel_screen", json!({}));
    assert_eq!(reply["ok"], true);
    assert_eq!(reply.get("bounds"), None);
    assert_eq!(reply.get("scale"), None);
}
