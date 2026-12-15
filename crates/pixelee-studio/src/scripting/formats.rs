// SPDX-License-Identifier: GPL-2.0-only

//! File formats written in script, after LibreSprite's
//! `FileFormatsManager::registerScriptFormat`, `ScriptFileFormat` and
//! `ScriptCodecRequests`. A format belongs to the script that registered
//! it. Opening or saving a file with one of its extensions sends that
//! script a `format_load` or `format_save` event with a request ID, and the
//! script's reply settles the request. The built-in formats come first, as
//! in LibreSprite, so a script cannot take over one of their extensions.

use super::thread::{self, Event, Outcome, Target};
use pixelee_core::Sprite;
use pixelee_scripting::{CodecReply, FormatHost, ScriptFormat};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a codec may go without replying or resetting its watchdog,
/// counted only while its script's event loop waits.
pub(crate) const WATCHDOG: Duration = Duration::from_millis(2000);

/// The last resort for a request that never settles, as LibreSprite's.
pub(crate) const BACKSTOP: Duration = Duration::from_secs(300);

pub(crate) const TIMEOUT: &str = "format codec did not reply (timeout)";

const SHUTTING_DOWN: &str = "app is shutting down";

/// The formats scripts registered, in registration order.
static FORMATS: Mutex<Vec<ScriptFormat>> = Mutex::new(Vec::new());

struct Waiting {
    reply: Sender<CodecReply>,
    /// Set when the codec event is delivered.
    deadline: Option<Instant>,
}

struct Requests {
    next: i32,
    waiting: BTreeMap<i32, Waiting>,
}

static REQUESTS: Mutex<Requests> = Mutex::new(Requests {
    next: 1,
    waiting: BTreeMap::new(),
});

fn requests() -> std::sync::MutexGuard<'static, Requests> {
    REQUESTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn formats_list() -> std::sync::MutexGuard<'static, Vec<ScriptFormat>> {
    FORMATS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Registers `format`. A script registering again replaces its format.
pub fn register(format: ScriptFormat) {
    let mut formats = formats_list();
    formats.retain(|old| old.script != format.script);
    formats.push(format);
}

/// The formats scripts registered.
#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the desktop lists formats")
)]
pub fn formats() -> Vec<ScriptFormat> {
    formats_list().clone()
}

/// Forgets the formats `script` registered.
#[allow(dead_code, reason = "Rescan scripts (A15) forgets environments")]
pub fn unregister(script: &Path) {
    formats_list().retain(|format| format.script != script);
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// The script format for `path`'s extension, unless a built-in format
/// handles it.
pub fn format_for(path: &Path) -> Option<ScriptFormat> {
    let extension = extension(path);
    if extension.is_empty() || pixelee_codecs::format_by_extension(&extension).is_some() {
        return None;
    }
    formats_list()
        .iter()
        .find(|format| {
            format
                .extensions
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(&extension))
        })
        .cloned()
}

/// Answers the codec requests of the scripts' formats.
pub(crate) struct StudioFormats;

impl FormatHost for StudioFormats {
    fn register(&mut self, format: ScriptFormat) {
        register(format);
    }

    fn settle(&mut self, id: i32, reply: CodecReply) -> bool {
        let Some(waiting) = requests().waiting.remove(&id) else {
            return false;
        };
        let _ = waiting.reply.send(reply);
        true
    }

    fn reset_watchdog(&mut self, id: i32) -> bool {
        requests().arm(id, Instant::now())
    }

    fn tick(&mut self) {
        requests().sweep(Instant::now());
    }
}

impl Requests {
    fn create(&mut self) -> (i32, Receiver<CodecReply>) {
        let (reply, receiver) = channel();
        let id = self.next;
        self.next = self.next.checked_add(1).unwrap_or(1);
        self.waiting.insert(
            id,
            Waiting {
                reply,
                deadline: None,
            },
        );
        (id, receiver)
    }

    /// Restarts request `id`'s watchdog from `now`. False when it is not
    /// waiting.
    fn arm(&mut self, id: i32, now: Instant) -> bool {
        match self.waiting.get_mut(&id) {
            Some(waiting) => {
                waiting.deadline = Some(now + WATCHDOG);
                true
            }
            None => false,
        }
    }

    /// Fails every request whose watchdog ran out by `now`.
    fn sweep(&mut self, now: Instant) {
        let expired: Vec<i32> = self
            .waiting
            .iter()
            .filter(|(_, waiting)| waiting.deadline.is_some_and(|deadline| deadline <= now))
            .map(|(&id, _)| id)
            .collect();
        for id in expired {
            if let Some(waiting) = self.waiting.remove(&id) {
                let _ = waiting.reply.send(CodecReply::Error(TIMEOUT.into()));
            }
        }
    }

    /// Fails every waiting request.
    fn cancel_all(&mut self) {
        for (_, waiting) in std::mem::take(&mut self.waiting) {
            let _ = waiting.reply.send(CodecReply::Error(SHUTTING_DOWN.into()));
        }
    }
}

fn create() -> (i32, Receiver<CodecReply>) {
    requests().create()
}

/// Starts request `id`'s watchdog: its codec event is being delivered.
pub(crate) fn arm(id: i32) {
    requests().arm(id, Instant::now());
}

/// Settles request `id` with an error, if it still waits.
fn cancel(id: i32, message: &str) {
    if let Some(waiting) = requests().waiting.remove(&id) {
        let _ = waiting.reply.send(CodecReply::Error(message.into()));
    }
}

/// Fails every waiting request: the app is quitting.
pub(crate) fn cancel_all() {
    requests().cancel_all();
}

/// Whether request `id`'s watchdog ran out, failing it if so.
fn expire_if_due(id: i32, now: Instant) -> bool {
    let mut requests = requests();
    let due = requests
        .waiting
        .get(&id)
        .is_some_and(|waiting| waiting.deadline.is_none_or(|deadline| deadline <= now));
    if due && let Some(waiting) = requests.waiting.remove(&id) {
        let _ = waiting.reply.send(CodecReply::Error(TIMEOUT.into()));
    }
    due
}

/// What a finished request gives: the loaded sprite, or nothing for a save.
pub type Finished = Result<Option<Sprite>, String>;

enum Kind {
    Load,
    Save(PathBuf),
}

/// A codec request in flight. Poll it from a UI loop, or wait for it.
pub struct FormatJob {
    id: i32,
    kind: Kind,
    reply: Receiver<CodecReply>,
    /// The end of the activation that received the codec event.
    delivered: Receiver<Outcome>,
    activation_ended: bool,
    started: Instant,
    cancel: Arc<AtomicBool>,
    finished: Option<Finished>,
}

impl FormatJob {
    fn failed(message: String) -> Self {
        let (_, reply) = channel();
        let (_, delivered) = channel();
        Self {
            id: 0,
            kind: Kind::Load,
            reply,
            delivered,
            activation_ended: true,
            started: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            finished: Some(Err(message)),
        }
    }

    /// The result once the codec has answered, failed or run out of time.
    pub fn poll(&mut self) -> Option<Finished> {
        if let Some(finished) = self.finished.take() {
            return Some(finished);
        }
        match self.reply.try_recv() {
            Ok(reply) => return Some(self.finish(reply)),
            Err(TryRecvError::Disconnected) => return Some(Err(TIMEOUT.into())),
            Err(TryRecvError::Empty) => {}
        }
        if !self.activation_ended
            && let Ok(outcome) = self.delivered.try_recv()
        {
            self.activation_ended = true;
            // The reply may have come just before the activation ended.
            if let Ok(reply) = self.reply.try_recv() {
                return Some(self.finish(reply));
            }
            if let Err(error) = outcome {
                cancel(self.id, &error);
                return Some(Err(error));
            }
        }
        let now = Instant::now();
        // While the activation runs, its own loop keeps the watchdog.
        if self.activation_ended && expire_if_due(self.id, now) {
            return Some(Err(format!("Error: {TIMEOUT}")));
        }
        if now.duration_since(self.started) >= BACKSTOP {
            cancel(self.id, TIMEOUT);
            return Some(Err(format!("Error: {TIMEOUT}")));
        }
        None
    }

    /// Waits for the result.
    pub fn wait(mut self) -> Finished {
        loop {
            if let Some(finished) = self.poll() {
                return finished;
            }
            // A reply wakes the wait at once; the timeout drives the checks.
            if let Ok(reply) = self.reply.recv_timeout(Duration::from_millis(10)) {
                return self.finish(reply);
            }
        }
    }

    fn finish(&mut self, reply: CodecReply) -> Finished {
        match (&self.kind, reply) {
            (_, CodecReply::Error(message)) => Err(format!("Error: {message}")),
            (Kind::Load, CodecReply::Sprite(sprite)) => Ok(Some(*sprite)),
            (Kind::Load, CodecReply::Invalid(message)) => Err(message),
            (Kind::Load, CodecReply::Bytes(_)) => {
                Err("format codec: expected { frames: [...] }".into())
            }
            (Kind::Save(path), CodecReply::Bytes(bytes)) => {
                pixelee_codecs::atomic_write(path, |file| Ok(file.write_all(&bytes)?))
                    .map(|()| None)
                    .map_err(|_| format!("Error writing file \"{}\"", path.display()))
            }
            (Kind::Save(_), _) => Err("format codec: the save reply must be a byte array".into()),
        }
    }
}

impl Drop for FormatJob {
    /// An activation keeps the scripting thread until it settles, so a codec
    /// still running once its request is over or abandoned is stopped.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if self.id != 0 {
            cancel(self.id, "operation canceled");
        }
    }
}

/// The name of the scripting thread, which must never wait for itself.
const SCRIPT_THREAD: &str = "pixelee-scripting";

fn start(format: &ScriptFormat, kind: Kind, path: &Path, payload: Event, name: &str) -> FormatJob {
    if std::thread::current().name() == Some(SCRIPT_THREAD) {
        return FormatJob::failed(format!(
            "{}: a script format cannot be used from a script",
            path.display()
        ));
    }
    let (id, reply) = create();
    let cancel = Arc::new(AtomicBool::new(false));
    let event = vec![
        Event::Str(name.into()),
        Event::Num(f64::from(id)),
        Event::Str(path.to_string_lossy().into_owned()),
        payload,
    ];
    let delivered = thread::with_shared(|scripts| {
        scripts.dispatch_codec(&format.script, event, id, Target::default(), cancel.clone())
    })
    .unwrap_or_else(|error| {
        let (sender, delivered) = channel();
        let _ = sender.send(Err(format!("the scripting thread did not start: {error}")));
        delivered
    });
    FormatJob {
        id,
        kind,
        reply,
        delivered,
        activation_ended: false,
        started: Instant::now(),
        cancel,
        finished: None,
    }
}

/// Starts loading `path` with the script format for its extension. None
/// when no script format handles it.
pub fn start_load(path: &Path) -> Option<FormatJob> {
    let format = format_for(path)?;
    if !format.load {
        return Some(FormatJob::failed(format!(
            "Pixelee Studio can't open \"{}\" files",
            extension(path)
        )));
    }
    let bytes = match read(path) {
        Ok(bytes) => bytes,
        Err(message) => return Some(FormatJob::failed(message)),
    };
    Some(start(
        &format,
        Kind::Load,
        path,
        Event::Bytes(bytes),
        "format_load",
    ))
}

/// Starts saving `sprite` to `path` with the script format for its
/// extension. None when no script format handles it.
pub fn start_save(sprite: &Sprite, path: &Path) -> Option<FormatJob> {
    let format = format_for(path)?;
    if !format.save {
        return Some(FormatJob::failed(format!(
            "Pixelee Studio can't save \"{}\" files",
            extension(path)
        )));
    }
    Some(start(
        &format,
        Kind::Save(path.to_path_buf()),
        path,
        Event::Frames(Box::new(sprite.clone())),
        "format_save",
    ))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let error = || format!("Error reading file \"{}\"", path.display());
    let size = std::fs::metadata(path).map_err(|_| error())?.len();
    if size > pixelee_codecs::MAX_FILE_BYTES as u64 {
        return Err(error());
    }
    std::fs::read(path).map_err(|_| error())
}

#[cfg(test)]
mod tests;
