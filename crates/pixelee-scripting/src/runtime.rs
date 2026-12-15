// SPDX-License-Identifier: GPL-2.0-only

//! The event loop of a script run. Host operations finish on other threads
//! and send a [`Task`] back; timers fire here. A run settles when no timer,
//! operation or server is left, or ends early when it is cancelled.

use crate::platform::{Abort, Child, Respond, ServeOptions, Server};
use crate::{Error, host, js_error};
use boa_engine::object::builtins::{JsArray, JsFunction, JsUint8Array};
use boa_engine::{Context, JsResult, JsString, JsValue, js_string};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

/// Work for the script thread.
pub(crate) type Task = Box<dyn FnOnce(&mut Context) -> JsResult<()> + Send>;

/// How often a waiting run looks at its cancel flag.
const POLL: Duration = Duration::from_millis(50);

/// A value a host operation hands back to the script.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Bool(bool),
    Number(f64),
    String(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub(crate) fn object<const N: usize>(fields: [(&str, Value); N]) -> Self {
        Self::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    pub(crate) fn error(message: impl Into<String>) -> Self {
        Self::object([("error", Self::String(message.into()))])
    }

    pub(crate) fn to_js(&self, context: &mut Context) -> JsResult<JsValue> {
        Ok(match self {
            Self::Bool(value) => (*value).into(),
            Self::Number(value) => (*value).into(),
            Self::String(value) => JsString::from(value.as_str()).into(),
            Self::Bytes(bytes) => JsUint8Array::from_iter(bytes.iter().copied(), context)?.into(),
            Self::Array(items) => {
                let values = items
                    .iter()
                    .map(|item| item.to_js(context))
                    .collect::<JsResult<Vec<_>>>()?;
                JsArray::from_iter(values, context).into()
            }
            Self::Object(fields) => {
                let object = boa_engine::object::ObjectInitializer::new(context).build();
                for (key, value) in fields {
                    let value = value.to_js(context)?;
                    object.set(JsString::from(key.as_str()), value, false, context)?;
                }
                object.into()
            }
        })
    }
}

struct Timer {
    id: u32,
    due: Instant,
    /// The order timers were set in, so equal due times fire first-in
    /// first-out.
    order: u64,
    interval: Option<Interval>,
    callback: JsFunction,
}

struct Interval {
    start: Instant,
    every: Duration,
    fired: u32,
}

/// An `HTTPServer` the script made, running or not.
pub(crate) struct ServerEntry {
    pub(crate) options: ServeOptions,
    /// Handlers by method.
    pub(crate) handlers: HashMap<String, JsFunction>,
    /// Virtual files by path, with content and type.
    pub(crate) files: Vec<(String, Vec<u8>, String)>,
    pub(crate) error: String,
    /// Whether the script may serve, decided when the server was made.
    pub(crate) allowed: bool,
    pub(crate) running: Option<Box<dyn Server>>,
    pub(crate) next_request: u64,
}

pub(crate) struct Runtime {
    sender: Sender<Task>,
    /// Operations whose [`Completer`] has not reported back.
    pending: usize,
    callbacks: HashMap<u64, JsFunction>,
    aborts: HashMap<u64, Abort>,
    next_id: u64,
    timers: Vec<Timer>,
    next_timer: u32,
    timer_order: u64,
    pub(crate) servers: HashMap<u64, ServerEntry>,
    /// Requests waiting for the handler's answer, with their server.
    pub(crate) responders: HashMap<u64, (u64, Respond)>,
    pub(crate) children: HashMap<u64, Box<dyn Child>>,
    cancel: Option<Arc<AtomicBool>>,
}

impl Runtime {
    pub(crate) fn new(sender: Sender<Task>, cancel: Option<Arc<AtomicBool>>) -> Self {
        Self {
            sender,
            pending: 0,
            callbacks: HashMap::new(),
            aborts: HashMap::new(),
            next_id: 1,
            timers: Vec::new(),
            next_timer: 1,
            timer_order: 0,
            servers: HashMap::new(),
            responders: HashMap::new(),
            children: HashMap::new(),
            cancel,
        }
    }

    /// The flag that stops the current activation.
    pub(crate) fn set_cancel(&mut self, cancel: Option<Arc<AtomicBool>>) {
        self.cancel = cancel;
    }

    pub(crate) fn sender(&self) -> Sender<Task> {
        self.sender.clone()
    }

    pub(crate) fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Starts an operation that calls `callback` with its result.
    pub(crate) fn begin(&mut self, callback: JsFunction) -> Completer {
        let id = self.next_id();
        self.callbacks.insert(id, callback);
        self.pending += 1;
        Completer {
            id,
            sender: Some(self.sender.clone()),
        }
    }

    /// Lets cancelling the run stop operation `id`.
    pub(crate) fn on_abort(&mut self, id: u64, abort: Abort) {
        self.aborts.insert(id, abort);
    }

    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    fn alive(&self) -> bool {
        self.pending > 0
            || !self.timers.is_empty()
            || self.servers.values().any(|entry| entry.running.is_some())
    }

    fn next_due(&self) -> Option<Instant> {
        self.timers.iter().map(|timer| timer.due).min()
    }

    /// Removes and returns the timers due at `now`, re-arming intervals
    /// first so a callback can clear its own interval.
    fn take_due(&mut self, now: Instant) -> Vec<JsFunction> {
        let mut due: Vec<(Instant, u64, JsFunction)> = Vec::new();
        let mut kept = Vec::with_capacity(self.timers.len());
        for mut timer in std::mem::take(&mut self.timers) {
            if timer.due > now {
                kept.push(timer);
                continue;
            }
            due.push((timer.due, timer.order, timer.callback.clone()));
            if let Some(interval) = &mut timer.interval {
                interval.fired += 1;
                let next = interval.start + interval.every * interval.fired;
                timer.due = if next > now {
                    next
                } else {
                    now + Duration::from_millis(1)
                };
                timer.order = self.timer_order;
                self.timer_order += 1;
                kept.push(timer);
            }
        }
        self.timers = kept;
        due.sort_by_key(|(at, order, _)| (*at, *order));
        due.into_iter().map(|(_, _, callback)| callback).collect()
    }

    /// Stops what the run left behind: servers close, unfinished requests
    /// and `exec` processes are stopped, timers are dropped. Processes from
    /// `child_process.spawn` keep running, as in LibreSprite.
    pub(crate) fn shut_down(&mut self) {
        for (_, (_, respond)) in self.responders.drain() {
            respond(None);
        }
        for (_, mut entry) in self.servers.drain() {
            if let Some(mut server) = entry.running.take() {
                server.stop();
            }
        }
        for (_, abort) in self.aborts.drain() {
            abort();
        }
        self.timers.clear();
        self.callbacks.clear();
        self.children.clear();
    }
}

/// Reports one operation's result to the script thread. Dropping it
/// unused reports an error, so a run never waits for a lost operation.
pub(crate) struct Completer {
    id: u64,
    sender: Option<Sender<Task>>,
}

impl Completer {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn finish(mut self, value: Value) {
        self.send(value);
    }

    fn send(&mut self, value: Value) {
        let Some(sender) = self.sender.take() else {
            return;
        };
        let id = self.id;
        // A run that has ended no longer listens.
        let _ = sender.send(Box::new(move |context: &mut Context| {
            let callback = {
                let mut state = host(context)?.borrow_mut();
                let runtime = &mut state.runtime;
                runtime.pending = runtime.pending.saturating_sub(1);
                runtime.aborts.remove(&id);
                runtime.callbacks.remove(&id)
            };
            let Some(callback) = callback else {
                return Ok(());
            };
            let value = value.to_js(context)?;
            callback.call(&JsValue::undefined(), &[value], context)?;
            Ok(())
        }));
    }
}

impl Drop for Completer {
    fn drop(&mut self) {
        self.send(Value::error("the operation ended without a result"));
    }
}

/// Runs jobs, timers and host tasks until nothing is left to wait for.
pub(crate) fn settle(context: &mut Context, tasks: &Receiver<Task>) -> Result<(), Error> {
    let result = drive(context, tasks);
    if let Ok(state) = host(context) {
        state.borrow_mut().runtime.shut_down();
    }
    result
}

fn drive(context: &mut Context, tasks: &Receiver<Task>) -> Result<(), Error> {
    loop {
        context.run_jobs().map_err(js_error)?;
        crate::deliver_inbox(context)?;
        let (cancelled, due, alive, next) = {
            let state = host(context).map_err(js_error)?;
            let mut state = state.borrow_mut();
            let runtime = &mut state.runtime;
            let due = runtime.take_due(Instant::now());
            (
                runtime.cancelled(),
                due,
                runtime.alive(),
                runtime.next_due(),
            )
        };
        if cancelled {
            return Err(Error("script cancelled".into()));
        }
        if !due.is_empty() {
            for callback in due {
                if let Err(error) = callback.call(&JsValue::null(), &[], context) {
                    report(context, &error);
                }
                context.run_jobs().map_err(js_error)?;
            }
            continue;
        }
        match tasks.try_recv() {
            Ok(task) => {
                task(context).map_err(js_error)?;
                continue;
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => {}
        }
        if !alive {
            return Ok(());
        }
        crate::yielding(context)?;
        let wait = next.map_or(POLL, |due| {
            due.saturating_duration_since(Instant::now()).min(POLL)
        });
        match tasks.recv_timeout(wait) {
            Ok(task) => task(context).map_err(js_error)?,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
    }
}

/// Prints an error from a callback the run does not wait on, such as a
/// timer, and goes on.
pub(crate) fn report(context: &mut Context, error: &boa_engine::JsError) {
    let text = format!("JavaScript exception: {error}");
    crate::print(context, &text);
}

fn timer_delay(args: &[JsValue], context: &mut Context) -> JsResult<f64> {
    let delay = match args.get(1) {
        Some(value) if value.is_number() => value.to_number(context)?,
        _ => 0.0,
    };
    Ok(if delay.is_finite() {
        delay.trunc()
    } else {
        0.0
    })
}

fn add_timer(args: &[JsValue], context: &mut Context, repeat: bool) -> JsResult<JsValue> {
    let Some(callback) = args
        .first()
        .and_then(JsValue::as_object)
        .and_then(|object| JsFunction::from_object(object.clone()))
    else {
        return Ok(0.into());
    };
    let delay = timer_delay(args, context)?;
    let delay = if repeat {
        delay.max(1.0)
    } else {
        delay.max(0.0)
    };
    let every = Duration::from_millis(delay.min(u32::MAX as f64) as u64);
    let now = Instant::now();
    let mut state = host(context)?.borrow_mut();
    let runtime = &mut state.runtime;
    let id = runtime.next_timer;
    runtime.next_timer += 1;
    let order = runtime.timer_order;
    runtime.timer_order += 1;
    runtime.timers.push(Timer {
        id,
        due: now + every,
        order,
        interval: repeat.then_some(Interval {
            start: now,
            every,
            fired: 0,
        }),
        callback,
    });
    Ok(id.into())
}

fn set_timeout(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    add_timer(args, context, false)
}

fn set_interval(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    add_timer(args, context, true)
}

fn clear_timer(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = match args.first() {
        Some(value) if value.is_number() => value.to_number(context)?,
        _ => 0.0,
    };
    let mut state = host(context)?.borrow_mut();
    state
        .runtime
        .timers
        .retain(|timer| f64::from(timer.id) != id);
    Ok(JsValue::undefined())
}

pub(crate) fn install(context: &mut Context) -> JsResult<()> {
    use boa_engine::NativeFunction;
    for (name, function) in [
        (
            js_string!("setTimeout"),
            set_timeout as boa_engine::native_function::NativeFunctionPointer,
        ),
        (js_string!("setInterval"), set_interval),
        (js_string!("clearTimeout"), clear_timer),
        (js_string!("clearInterval"), clear_timer),
    ] {
        context.register_global_callable(name, 2, NativeFunction::from_fn_ptr(function))?;
    }
    Ok(())
}
