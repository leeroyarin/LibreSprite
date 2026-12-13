// SPDX-License-Identifier: GPL-2.0-only

//! The H02 rows in docs/migration/coverage/import-versions.md. Each test
//! drives the server's frame hook on the test thread, as the desktop editor
//! does, while client threads talk to it over its socket.

use super::*;
use pixelee_codecs::Project;
use pixelee_core::{Depth, Layer, Sprite};
use pixelee_editor::{Document, Edit};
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
