// SPDX-License-Identifier: GPL-2.0-only

//! The scripting thread. Every script runs here, and a script that ran
//! from a file keeps its interpreter between activations, as LibreSprite
//! keeps one environment per script. A Boa context belongs to the thread
//! that made it, so contexts are made, run and dropped only here: callers
//! send owned data and receive owned results, and never wait for this
//! thread while it might wait for them. The thread sleeps until a request
//! arrives; an activation's own timers and host operations wake it.

use super::tools::StudioTools;
use super::{SCRIPT_STACK, StudioEdits};
use crate::VERSION;
use pixelee_core::{CelRange, LayerId, Sprite};
use pixelee_editor::smart_object::SourceCache;
use pixelee_editor::tools::ToolPresets;
use pixelee_editor::{Document, ScriptEdit};
use pixelee_scripting::{
    Access, Activation, DialogChange, DialogHost, DialogInput, Env, EventArg, Hooks, Inbox, Input,
};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// What an activation hands back: the sprite it left with the undo steps
/// it marked, or an error.
pub(crate) type Outcome = Result<Option<ScriptEdit>, String>;

/// The sprite an activation left, with the undo steps it marked.
fn with_steps(env: &mut Env, sprite: Option<Sprite>) -> Option<ScriptEdit> {
    let steps = env.take_steps();
    sprite.map(|sprite| ScriptEdit {
        earlier: steps.earlier,
        label: steps.label,
        sprite,
    })
}

/// The document an activation starts from, resolved by the caller when it
/// sends the request.
#[derive(Clone, Default)]
pub(crate) struct Target {
    pub(crate) sprite: Option<Sprite>,
    pub(crate) layer: Option<LayerId>,
    pub(crate) frame: u16,
    pub(crate) range: Option<CelRange>,
    /// The document's file, against whose folder linked sources resolve.
    pub(crate) filename: Option<PathBuf>,
    /// The tools, brush, ink and colors `tools` calls draw with.
    pub(crate) tools: ToolPresets,
}

impl Target {
    pub(crate) fn of(document: Option<&Document>, filename: Option<&Path>, headless: bool) -> Self {
        Self {
            sprite: document.map(|document| document.sprite().clone()),
            layer: document.filter(|_| !headless).and_then(Document::layer),
            frame: document.map_or(0, Document::frame),
            range: document.and_then(Document::range).cloned(),
            filename: filename.map(Path::to_path_buf),
            tools: ToolPresets::default(),
        }
    }

    fn tools(&self) -> StudioTools {
        StudioTools::new(self.tools.clone())
    }

    fn edits(&self) -> StudioEdits {
        StudioEdits {
            cache: SourceCache::new(),
            folder: self
                .filename
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        }
    }

    fn filename(&self) -> String {
        self.filename
            .as_deref()
            .map_or_else(String::new, |path| path.to_string_lossy().into_owned())
    }

    /// The activation for this target.
    fn activation<'a>(&'a self, filename: &'a str, cancel: Arc<AtomicBool>) -> Activation<'a> {
        Activation {
            sprite: self.sprite.as_ref(),
            filename,
            layer: self.layer,
            frame: self.frame,
            range: self.range.clone(),
            edits: Some(Box::new(self.edits())),
            tools: Some(Box::new(self.tools())),
            cancel: Some(cancel),
        }
    }
}

/// An owned event argument.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    dead_code,
    reason = "dialogs (A11), formats (A14) and boot events (A15) send events"
)]
pub(crate) enum Event {
    Str(String),
    Num(f64),
    Bool(bool),
    Bytes(Vec<u8>),
    /// A sprite whose frames the script receives as `format_save` frames.
    Frames(Box<Sprite>),
}

/// A script run: the source, who may do what, and its document.
pub(crate) struct Run {
    pub(crate) source: Vec<u8>,
    /// The name errors start with.
    pub(crate) name: String,
    /// The canonical script file. A run with one replaces that script's
    /// environment and keeps the new one; a run without one is dropped
    /// when it ends.
    pub(crate) script: Option<PathBuf>,
    pub(crate) access: Access,
    pub(crate) headless: bool,
    pub(crate) storage: BTreeMap<String, String>,
    pub(crate) console: Option<super::Console>,
    pub(crate) target: Target,
    pub(crate) cancel: Arc<AtomicBool>,
}

/// Dialog changes a script's activation handed the frontend.
#[derive(Debug)]
#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the desktop shows dialogs")
)]
pub(crate) struct Presented {
    /// The script that owns the dialogs, as its environment is keyed.
    pub(crate) script: PathBuf,
    pub(crate) changes: Vec<DialogChange>,
}

/// Passes a script's dialog changes to whoever shows dialogs.
struct ThreadDialogs {
    script: PathBuf,
    sender: Sender<Presented>,
}

impl DialogHost for ThreadDialogs {
    fn present(&mut self, changes: Vec<DialogChange>) {
        let _ = self.sender.send(Presented {
            script: self.script.clone(),
            changes,
        });
    }
}

enum Request {
    Run(Run, Sender<Outcome>),
    /// User input on one of `script`'s dialogs.
    #[cfg_attr(
        not(feature = "desktop"),
        allow(dead_code, reason = "only the desktop shows dialogs")
    )]
    Input {
        script: PathBuf,
        input: DialogInput,
        target: Target,
        cancel: Arc<AtomicBool>,
        reply: Sender<Outcome>,
    },
    #[allow(
        dead_code,
        reason = "dialogs (A11), formats (A14) and boot events (A15) send events"
    )]
    Dispatch {
        script: PathBuf,
        event: Vec<Event>,
        target: Target,
        cancel: Arc<AtomicBool>,
        reply: Sender<Outcome>,
        /// The codec request the event carries, whose watchdog starts when
        /// the event is delivered.
        codec: Option<i32>,
    },
    #[allow(dead_code, reason = "Rescan scripts (A15) forgets environments")]
    Forget {
        script: PathBuf,
        reply: Sender<Result<(), String>>,
    },
    #[allow(
        dead_code,
        reason = "tests and the Scripts menu (A15) ask what is loaded"
    )]
    Loaded(Sender<Vec<PathBuf>>),
    Stop,
}

/// The script whose codec activation is running, with its inbox.
type Live = Arc<Mutex<Option<(PathBuf, Inbox)>>>;

/// A handle to a scripting thread.
pub(crate) struct ScriptThread {
    requests: Sender<Request>,
    /// The cancel flag of the activation running now, so a stop can end it.
    current: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    /// The script whose codec activation is running, and its inbox, so
    /// input on its dialogs reaches the codec waiting for it.
    live: Live,
    /// Set by a stop, so it overtakes the requests queued before it.
    stopping: Arc<AtomicBool>,
    stopped: Receiver<()>,
    /// Dialog changes waiting for the frontend.
    presented: Receiver<Presented>,
}

impl ScriptThread {
    pub(crate) fn start() -> std::io::Result<Self> {
        let (requests, receiver) = channel();
        let (done, stopped) = channel();
        let (presenter, presented) = channel();
        let current = Arc::new(Mutex::new(None));
        let running = current.clone();
        let live: Live = Arc::default();
        let serving = live.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        std::thread::Builder::new()
            .name("pixelee-scripting".into())
            .stack_size(SCRIPT_STACK)
            .spawn(move || {
                serve(&receiver, &running, &stop, &presenter, &serving);
                let _ = done.send(());
            })?;
        Ok(Self {
            requests,
            current,
            live,
            stopping,
            stopped,
            presented,
        })
    }

    fn send(&self, request: Request) -> Result<(), String> {
        self.requests
            .send(request)
            .map_err(|_| "the scripting thread has stopped".to_owned())
    }

    /// Queues `run`; its outcome arrives on the returned receiver.
    pub(crate) fn run(&self, run: Run) -> Receiver<Outcome> {
        let (reply, outcome) = channel();
        let name = run.name.clone();
        if let Err(error) = self.send(Request::Run(run, reply.clone())) {
            let _ = reply.send(Err(format!("{name}: {error}")));
        }
        outcome
    }

    /// Queues `event` for the loaded `script`, against `target`.
    #[allow(
        dead_code,
        reason = "dialogs (A11), formats (A14) and boot events (A15) send events"
    )]
    pub(crate) fn dispatch(
        &self,
        script: &Path,
        event: Vec<Event>,
        target: Target,
        cancel: Arc<AtomicBool>,
    ) -> Receiver<Outcome> {
        self.send_event(script, event, target, cancel, None)
    }

    /// Queues the codec event of request `codec` for the loaded `script`.
    /// While it runs, input on the script's dialogs goes straight to it.
    pub(crate) fn dispatch_codec(
        &self,
        script: &Path,
        event: Vec<Event>,
        codec: i32,
        target: Target,
        cancel: Arc<AtomicBool>,
    ) -> Receiver<Outcome> {
        self.send_event(script, event, target, cancel, Some(codec))
    }

    fn send_event(
        &self,
        script: &Path,
        event: Vec<Event>,
        target: Target,
        cancel: Arc<AtomicBool>,
        codec: Option<i32>,
    ) -> Receiver<Outcome> {
        let (reply, outcome) = channel();
        let request = Request::Dispatch {
            script: script.to_path_buf(),
            event,
            target,
            cancel,
            reply: reply.clone(),
            codec,
        };
        if let Err(error) = self.send(request) {
            let _ = reply.send(Err(error));
        }
        outcome
    }

    /// Queues user input on one of `script`'s dialogs, against `target`.
    /// Input for a script that is no longer loaded runs nothing.
    #[cfg_attr(
        not(feature = "desktop"),
        allow(dead_code, reason = "only the desktop shows dialogs")
    )]
    pub(crate) fn input(
        &self,
        script: &Path,
        input: DialogInput,
        target: Target,
        cancel: Arc<AtomicBool>,
    ) -> Receiver<Outcome> {
        let (reply, outcome) = channel();
        {
            let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((running, inbox)) = &*live
                && running == script
            {
                // A codec waits for this input; its activation applies it.
                inbox.send(input);
                let _ = reply.send(Ok(None));
                return outcome;
            }
        }
        let request = Request::Input {
            script: script.to_path_buf(),
            input,
            target,
            cancel,
            reply: reply.clone(),
        };
        if let Err(error) = self.send(request) {
            let _ = reply.send(Err(error));
        }
        outcome
    }

    /// The dialog changes handed over since the last call, in order.
    #[cfg_attr(
        not(feature = "desktop"),
        allow(dead_code, reason = "only the desktop shows dialogs")
    )]
    pub(crate) fn take_presented(&self) -> Vec<Presented> {
        self.presented.try_iter().collect()
    }

    /// Drops `script`'s environment, unless a transaction or critical
    /// section of it is still open.
    #[allow(dead_code, reason = "Rescan scripts (A15) forgets environments")]
    pub(crate) fn forget(&self, script: &Path) -> Result<(), String> {
        let (reply, result) = channel();
        self.send(Request::Forget {
            script: script.to_path_buf(),
            reply,
        })?;
        result
            .recv()
            .map_err(|_| "the scripting thread has stopped".to_owned())?
    }

    /// The scripts whose environments are loaded.
    #[allow(
        dead_code,
        reason = "tests and the Scripts menu (A15) ask what is loaded"
    )]
    pub(crate) fn loaded(&self) -> Vec<PathBuf> {
        let (reply, loaded) = channel();
        if self.send(Request::Loaded(reply)).is_err() {
            return Vec::new();
        }
        loaded.recv().unwrap_or_default()
    }

    /// Cancels the running activation, drops every environment and waits
    /// up to `timeout` for the thread to end. Queued requests are answered
    /// with an error.
    pub(crate) fn stop(self, timeout: Duration) -> bool {
        self.stopping.store(true, Ordering::SeqCst);
        if let Some(cancel) = &*self.current.lock().unwrap_or_else(PoisonError::into_inner) {
            cancel.store(true, Ordering::SeqCst);
        }
        let _ = self.requests.send(Request::Stop);
        self.stopped.recv_timeout(timeout).is_ok()
    }
}

/// Answers requests until a stop, then drops every environment.
fn serve(
    requests: &Receiver<Request>,
    current: &Mutex<Option<Arc<AtomicBool>>>,
    stopping: &AtomicBool,
    presenter: &Sender<Presented>,
    live: &Live,
) {
    let mut envs: HashMap<PathBuf, Env> = HashMap::new();
    let set_live = |running: Option<(PathBuf, Inbox)>| {
        *live.lock().unwrap_or_else(PoisonError::into_inner) = running;
    };
    let set_current = |cancel: Option<&Arc<AtomicBool>>| {
        *current.lock().unwrap_or_else(PoisonError::into_inner) = cancel.cloned();
    };
    while let Ok(request) = requests.recv() {
        if stopping.load(Ordering::SeqCst) {
            refuse(request);
            break;
        }
        match request {
            Request::Run(run, reply) => {
                set_current(Some(&run.cancel));
                let outcome = start(&mut envs, run, presenter);
                set_current(None);
                let _ = reply.send(outcome);
            }
            Request::Dispatch {
                script,
                event,
                target,
                cancel,
                reply,
                codec,
            } => {
                set_current(Some(&cancel));
                let outcome = match envs.get_mut(&script) {
                    Some(env) => {
                        if let Some(id) = codec {
                            set_live(Some((script.clone(), env.inbox())));
                            super::formats::arm(id);
                        }
                        let outcome = deliver(env, &event, &target, cancel.clone())
                            .map_err(|error| format!("{}: {error}", script.display()));
                        if codec.is_some() {
                            set_live(None);
                            // Input that came as the codec ended still reaches the script.
                            let target = Target::default();
                            for input in env.take_inbox() {
                                let _ = env.deliver(&input, target.activation("", cancel.clone()));
                            }
                        }
                        outcome
                    }
                    None => Err(format!("{}: the script is not loaded", script.display())),
                };
                set_current(None);
                let _ = reply.send(outcome);
            }
            Request::Input {
                script,
                input,
                target,
                cancel,
                reply,
            } => {
                set_current(Some(&cancel));
                let outcome = match envs.get_mut(&script) {
                    Some(env) => env
                        .deliver(&input, target.activation(&target.filename(), cancel))
                        .map(|sprite| with_steps(env, sprite))
                        .map_err(|error| format!("{}: {error}", script.display())),
                    // LibreSprite drops events for a script whose environment ended.
                    None => Ok(None),
                };
                set_current(None);
                let _ = reply.send(outcome);
            }
            Request::Forget { script, reply } => {
                let result = match envs.get(&script) {
                    Some(env) if env.busy() => Err(pending(&script)),
                    _ => {
                        if let Some(mut env) = envs.remove(&script) {
                            env.shut_down();
                        }
                        Ok(())
                    }
                };
                let _ = reply.send(result);
            }
            Request::Loaded(reply) => {
                let mut loaded: Vec<PathBuf> = envs.keys().cloned().collect();
                loaded.sort();
                let _ = reply.send(loaded);
            }
            Request::Stop => break,
        }
    }
    // App exit ignores open critical sections, as LibreSprite does: a hung
    // one must not keep the app from quitting.
    for (_, mut env) in envs.drain() {
        env.shut_down();
    }
    while let Ok(request) = requests.try_recv() {
        refuse(request);
    }
}

/// Answers a request that came too late.
fn refuse(request: Request) {
    let stopped = || "the scripting thread has stopped".to_owned();
    match request {
        Request::Run(_, reply) | Request::Dispatch { reply, .. } | Request::Input { reply, .. } => {
            let _ = reply.send(Err(stopped()));
        }
        Request::Forget { reply, .. } => {
            let _ = reply.send(Err(stopped()));
        }
        Request::Loaded(_) | Request::Stop => {}
    }
}

fn pending(script: &Path) -> String {
    format!(
        "Script has pending critical work, re-run it later: {}",
        script.display()
    )
}

/// Runs `run` in a fresh environment, which replaces the script's old one
/// unless that one still has critical work open.
fn start(envs: &mut HashMap<PathBuf, Env>, run: Run, presenter: &Sender<Presented>) -> Outcome {
    let Run {
        source,
        name,
        script,
        access,
        headless,
        storage,
        console,
        target,
        cancel,
    } = run;
    if let Some(script) = &script {
        match envs.get(script) {
            Some(env) if env.busy() => return Err(pending(script)),
            Some(_) => {
                if let Some(mut old) = envs.remove(script) {
                    old.shut_down();
                }
            }
            None => {}
        }
    }
    let filename = target.filename();
    let input = Input {
        source: &source,
        sprite: target.sprite.as_ref(),
        filename: &filename,
        layer: target.layer,
        frame: target.frame,
        version: VERSION,
        headless,
        storage,
    };
    let hooks = Hooks {
        range: target.range.clone(),
        edits: Some(Box::new(target.edits())),
        tools: Some(Box::new(target.tools())),
        formats: Some(Box::new(super::formats::StudioFormats)),
        console: console.map(|console| console as pixelee_scripting::Console),
        platform: Some(Box::new(super::native::NativePlatform::new())),
        access,
        script: script.clone(),
        cancel: Some(cancel),
        // Only scripts that stay loaded can answer their dialogs, and batch
        // runs have no window to show them in.
        dialogs: script.clone().filter(|_| !headless).map(|script| {
            Box::new(ThreadDialogs {
                script,
                sender: presenter.clone(),
            }) as Box<dyn DialogHost>
        }),
    };
    let mut env = Env::new(&input, hooks).map_err(|error| format!("{name}: {error}"))?;
    let outcome = env
        .run(&source, &[])
        .map(|sprite| with_steps(&mut env, sprite))
        .map_err(|error| format!("{name}: {error}"));
    // As in LibreSprite, a failed run keeps its environment: what it set up
    // before the error still answers events.
    match script {
        Some(script) => {
            envs.insert(script, env);
        }
        None => env.shut_down(),
    }
    outcome
}

fn deliver(
    env: &mut Env,
    event: &[Event],
    target: &Target,
    cancel: Arc<AtomicBool>,
) -> Result<Option<ScriptEdit>, pixelee_scripting::Error> {
    let arguments: Vec<EventArg<'_>> = event
        .iter()
        .map(|argument| match argument {
            Event::Str(text) => EventArg::Str(text),
            Event::Num(number) => EventArg::Num(*number),
            Event::Bool(flag) => EventArg::Bool(*flag),
            Event::Bytes(bytes) => EventArg::Bytes(bytes),
            Event::Frames(sprite) => EventArg::Frames(sprite),
        })
        .collect();
    let filename = target.filename();
    env.dispatch(&arguments, target.activation(&filename, cancel))
        .map(|sprite| with_steps(env, sprite))
}

/// The app's scripting thread, started on first use.
static SHARED: Mutex<Option<ScriptThread>> = Mutex::new(None);

/// Runs `f` with the app's scripting thread, starting it if needed.
pub(crate) fn with_shared<T>(f: impl FnOnce(&ScriptThread) -> T) -> std::io::Result<T> {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if shared.is_none() {
        *shared = Some(ScriptThread::start()?);
    }
    Ok(f(shared.as_ref().expect("started above")))
}

/// The dialog changes the app's scripting thread handed over since the
/// last call; none if it has not started.
#[cfg(feature = "desktop")]
pub(crate) fn take_presented() -> Vec<Presented> {
    SHARED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(ScriptThread::take_presented)
        .unwrap_or_default()
}

/// Stops the app's scripting thread, if it started: the running
/// activation is cancelled and every environment dropped.
pub(crate) fn shut_down() {
    super::formats::cancel_all();
    let thread = SHARED.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(thread) = thread {
        thread.stop(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests;
