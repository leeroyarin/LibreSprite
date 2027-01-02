// SPDX-License-Identifier: GPL-2.0-only

//! The UI test server (H02). With `PIXELEE_UITEST_DIR` set, the desktop
//! editor listens on a local socket and runs one JSON command per line
//! between frames. `ready.json` in that folder gives clients the port and
//! the token every request must carry, because the `js` op runs code.

use crate::Result;
use pixelee_editor::state_json::StateReport;
use pixelee_ui::{FrameHook, UiHost};
use serde_json::{Map, Value, json};
use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod ops;
#[cfg(test)]
mod tests;

/// The environment variable that enables the server.
pub const ENV_DIR: &str = "PIXELEE_UITEST_DIR";
/// Set to `1` to keep the system's pointer and key input while testing.
pub const ENV_REAL_INPUT: &str = "PIXELEE_UITEST_REAL_INPUT";
/// How long to wait after a command before replying, unless it says.
const SETTLE: Duration = Duration::from_millis(60);
/// How often an idle server looks for commands.
const IDLE: Duration = Duration::from_millis(30);
/// How often a busy server runs.
const BUSY: Duration = Duration::from_millis(4);

/// Starts the server when the desktop window opens and `PIXELEE_UITEST_DIR`
/// is set. Batch mode never calls this.
pub fn from_env() -> Result<Option<UiTest>> {
    start(std::env::var_os(ENV_DIR), true)
}

/// Starts the server in folder `dir` when there is one and a window (`gui`).
pub fn start(dir: Option<OsString>, gui: bool) -> Result<Option<UiTest>> {
    let Some(dir) = dir.filter(|dir| gui && !dir.is_empty()) else {
        return Ok(None);
    };
    UiTest::start(PathBuf::from(dir)).map(Some)
}

/// Whether `PIXELEE_UITEST_REAL_INPUT` asks to keep the system's input.
fn keeps_real_input(value: Option<OsString>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// A command waiting for the UI thread, with where its reply goes.
struct Job {
    id: Value,
    op: String,
    request: Map<String, Value>,
    reply: Sender<String>,
}

/// The command the UI thread is running.
struct Running {
    job: Job,
    started: Instant,
    last_frame: Instant,
    longest_gap: Duration,
    settle: Duration,
    /// The steps of an op that injects input or waits for the window.
    plan: Option<ops::Plan>,
    /// The result, once the op has finished, and when to send it.
    done: Option<(Instant, bool, Map<String, Value>)>,
}

enum Step {
    Pending,
    Done(bool, Map<String, Value>),
    Plan(ops::Plan),
    Kill,
}

pub struct UiTest {
    jobs: Receiver<Job>,
    log: Arc<Log>,
    #[cfg(test)]
    address: std::net::SocketAddr,
    running: Option<Running>,
    exit: Box<dyn Fn()>,
    /// Keeps the system's input, from `PIXELEE_UITEST_REAL_INPUT=1`.
    real_input: bool,
}

impl UiTest {
    fn start(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        let log = Arc::new(Log::open(&dir.join("server.log"))?);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let token = token();
        let (sender, jobs) = channel();
        let ready = json!({
            "ready": true,
            "pid": std::process::id(),
            "port": address.port(),
            "token": token,
        });
        pixelee_codecs::atomic_write(&dir.join("ready.json"), |file| {
            serde_json::to_writer(&mut *file, &ready).map_err(std::io::Error::from)?;
            file.write_all(b"\n")?;
            Ok(())
        })?;
        let listen_log = log.clone();
        std::thread::Builder::new()
            .name("uitest".into())
            .spawn(move || listen(listener, token, sender, listen_log))?;
        log.line(&format!("ready port={}", address.port()));
        Ok(Self {
            jobs,
            log,
            #[cfg(test)]
            address,
            running: None,
            exit: Box::new(|| std::process::exit(0)),
            real_input: keeps_real_input(std::env::var_os(ENV_REAL_INPUT)),
        })
    }

    /// Where the server listens.
    #[cfg(test)]
    fn address(&self) -> std::net::SocketAddr {
        self.address
    }

    fn begin(&mut self, now: Instant) -> bool {
        let job = match self.jobs.try_recv() {
            Ok(job) => job,
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return false,
        };
        self.log.line(&format!("begin id={} op={}", job.id, job.op));
        let settle = job
            .request
            .get("settle")
            .and_then(Value::as_u64)
            .map_or(SETTLE, Duration::from_millis);
        self.running = Some(Running {
            job,
            started: now,
            last_frame: now,
            longest_gap: Duration::ZERO,
            settle,
            plan: None,
            done: None,
        });
        true
    }

    fn finish(&mut self, host: &dyn UiHost) {
        let Some(running) = self.running.take() else {
            return;
        };
        let (_, ok, fields) = running.done.expect("a finished command has a result");
        let mut reply = Map::new();
        reply.insert("id".into(), running.job.id.clone());
        reply.insert("ok".into(), ok.into());
        reply.insert(
            "uiMaxGapMs".into(),
            (running.longest_gap.as_millis() as u64).into(),
        );
        reply.insert(
            "cursor".into(),
            host.pointer().map_or(Value::Null, |[x, y]| json!([x, y])),
        );
        reply.extend(fields);
        let line = Value::Object(reply).to_string();
        self.log.line(&format!(
            "finish id={} op={} ok={ok}",
            running.job.id, running.job.op
        ));
        // A client that went away gets no reply.
        let _ = running.job.reply.send(line);
    }
}

impl FrameHook for UiTest {
    fn frame(&mut self, host: &mut dyn UiHost) -> Option<Duration> {
        let now = Instant::now();
        if self.running.is_none() && !self.begin(now) {
            return Some(IDLE);
        }
        let running = self.running.as_mut().expect("a command is running");
        running.longest_gap = running
            .longest_gap
            .max(now.saturating_duration_since(running.last_frame));
        running.last_frame = now;
        if running.done.is_none() && running.plan.is_none() {
            match step(&running.job, running.started, now, host) {
                Step::Pending => return Some(BUSY),
                Step::Done(ok, fields) => {
                    running.done = Some((now + running.settle, ok, fields));
                }
                Step::Plan(plan) => running.plan = Some(plan),
                Step::Kill => {
                    self.log.line(&format!("kill id={}", running.job.id));
                    (self.exit)();
                    self.running = None;
                    return Some(BUSY);
                }
            }
        }
        if let Some(plan) = running.plan.as_mut() {
            let Some((ok, fields)) = plan.run(now, host) else {
                return Some(BUSY);
            };
            running.plan = None;
            running.done = Some((now + running.settle, ok, fields));
        }
        if running.done.as_ref().is_some_and(|(at, ..)| now >= *at) {
            self.finish(host);
        }
        Some(BUSY)
    }

    fn ignores_native_input(&self) -> bool {
        !self.real_input
    }
}

/// Runs one frame of `job`'s op.
fn step(job: &Job, started: Instant, now: Instant, host: &mut dyn UiHost) -> Step {
    let fail = |error: String| {
        let mut fields = Map::new();
        fields.insert("error".into(), error.into());
        Step::Done(false, fields)
    };
    match job.op.as_str() {
        "ping" => Step::Done(true, Map::new()),
        "state" => {
            let tool = host.tool();
            let report = match host.active_document() {
                Some((document, path)) => {
                    let name = path.map_or_else(String::new, |path| path.display().to_string());
                    StateReport::from_document(document, name, true, tool.as_deref())
                }
                None => StateReport::empty(true, tool.as_deref()),
            };
            match serde_json::from_str::<Value>(&report.to_json()) {
                Ok(state) => Step::Done(true, Map::from_iter([("state".into(), state)])),
                Err(error) => fail(error.to_string()),
            }
        }
        "sleep" => {
            let ms = job.request.get("ms").and_then(Value::as_u64).unwrap_or(0);
            match now.saturating_duration_since(started) >= Duration::from_millis(ms) {
                true => Step::Done(true, Map::new()),
                false => Step::Pending,
            }
        }
        "quit" => {
            host.request_close();
            Step::Done(true, Map::new())
        }
        "kill" => Step::Kill,
        "js" => match job.request.get("code").and_then(Value::as_str) {
            Some(code) => script(code, host),
            None => fail("js needs code".into()),
        },
        op => match ops::run(op, &job.request, now, host) {
            Some(ops::Outcome::Done(ok, fields)) => Step::Done(ok, fields),
            Some(ops::Outcome::Plan(plan)) => Step::Plan(plan),
            None => fail(format!("unknown op: {op}")),
        },
    }
}

/// The `js` op: runs `code` on the active document as one undo step, with
/// every host capability, as LibreSprite's console does.
#[cfg(feature = "scripting")]
fn script(code: &str, host: &mut dyn UiHost) -> Step {
    use std::sync::{Arc, Mutex};

    let output = Arc::new(Mutex::new(Vec::<String>::new()));
    let lines = output.clone();
    let console = Box::new(move |line: &str| {
        lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line.to_owned());
    });
    let result = match host.active_document() {
        Some((document, path)) => {
            let path = path.map(Path::to_path_buf);
            crate::scripting::run_source(
                code.as_bytes(),
                "js",
                path.as_deref(),
                Some(document),
                false,
                Default::default(),
                Some(console),
            )
        }
        None => crate::scripting::run_source(
            code.as_bytes(),
            "js",
            None,
            None,
            false,
            Default::default(),
            Some(console),
        ),
    };
    let mut fields = Map::new();
    let output = output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .join("\n");
    fields.insert("output".into(), output.into());
    let error = match result {
        Ok(edit) => {
            if let Some(edit) = edit {
                host.record_edit(edit);
            }
            None
        }
        Err(error) => Some(error.to_string()),
    };
    let error = error.or_else(|| host.modal_open().then(|| "modal dialog open".to_owned()));
    let ok = error.is_none();
    fields.insert("error".into(), error.map_or(Value::Null, Value::from));
    Step::Done(ok, fields)
}

#[cfg(not(feature = "scripting"))]
fn script(_code: &str, _host: &mut dyn UiHost) -> Step {
    let error = "js requires a build with --features scripting";
    Step::Done(false, Map::from_iter([("error".into(), error.into())]))
}

/// Accepts clients and reads their commands.
fn listen(listener: TcpListener, token: String, jobs: Sender<Job>, log: Arc<Log>) {
    for stream in listener.incoming().flatten() {
        let (token, jobs, log) = (token.clone(), jobs.clone(), log.clone());
        let _ = std::thread::Builder::new()
            .name("uitest-client".into())
            .spawn(move || serve(stream, &token, &jobs, &log));
    }
}

/// Runs one client's commands in order until it disconnects or sends a
/// wrong token.
fn serve(stream: TcpStream, token: &str, jobs: &Sender<Job>, log: &Log) {
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut writer = stream;
    for line in BufReader::new(reader).lines() {
        let Ok(line) = line else {
            return;
        };
        let Some(Value::Object(request)) = serde_json::from_str::<Value>(&line).ok() else {
            log.line("bad cmd");
            let reply = json!({ "id": -1, "ok": false, "error": "bad json" });
            if send(&mut writer, &reply.to_string()).is_err() {
                return;
            }
            continue;
        };
        let id = request.get("id").cloned().unwrap_or(json!(-1));
        let given = request.get("token").and_then(Value::as_str).unwrap_or("");
        if !same(given, token) {
            log.line(&format!("bad token id={id}"));
            let reply = json!({ "id": id, "ok": false, "error": "bad token" });
            let _ = send(&mut writer, &reply.to_string());
            return;
        }
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let (reply, answer) = channel();
        let job = Job {
            id,
            op,
            request,
            reply,
        };
        if jobs.send(job).is_err() {
            return;
        }
        // No answer means the command killed the editor.
        let Ok(answer) = answer.recv() else {
            return;
        };
        if send(&mut writer, &answer).is_err() {
            return;
        }
    }
}

/// Writes `line` and its newline in one call, so a client never reads part
/// of a reply.
fn send(writer: &mut TcpStream, line: &str) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(line.len() + 1);
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Compares tokens in time that does not depend on where they differ.
fn same(given: &str, token: &str) -> bool {
    given.len() == token.len()
        && given
            .bytes()
            .zip(token.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// 128 random bits as hex, from the standard library's randomly keyed
/// hasher, which the system seeds.
fn token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    (0..2u8)
        .map(|half| {
            let mut hasher = RandomState::new().build_hasher();
            hasher.write_u8(half);
            hasher.write_u128(nanos);
            hasher.write_u32(std::process::id());
            format!("{:016x}", hasher.finish())
        })
        .collect()
}

/// `server.log`, shared by the UI and client threads.
struct Log {
    file: Mutex<File>,
    start: Instant,
}

impl Log {
    fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            file: Mutex::new(file),
            start: Instant::now(),
        })
    }

    fn line(&self, text: &str) {
        let at = self.start.elapsed().as_millis();
        if let Ok(mut file) = self.file.lock() {
            let _ = writeln!(file, "{at} {text}");
        }
    }
}
