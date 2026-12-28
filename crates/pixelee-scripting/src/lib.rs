// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

mod command;
mod dialog;
mod file;
mod host_api;
mod permissions;
mod platform;
mod range;
mod runtime;
mod slice;
mod smart;
mod sprite;
mod steps;
mod storage;
mod surface;
mod tools;

use boa_engine::builtins::promise::PromiseState;
use boa_engine::{
    Context, JsNativeError, JsResult, JsString, JsSymbol, JsValue, NativeFunction, Source,
    js_string,
    module::IdleModuleLoader,
    object::{
        FunctionObjectBuilder,
        builtins::{JsFunction, JsPromise},
    },
    property::Attribute,
    vm::RuntimeLimits,
};
use pixelee_core::{CelRange, Depth, Layer, LayerId, Sprite};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub use dialog::{
    DialogAction, DialogChange, DialogHost, DialogId, DialogInput, DialogView, InputValue, Widget,
    WidgetKind,
};
pub use file::{CodecReply, FormatHost, MAX_CODEC_FRAMES, ScriptFormat};
pub use host_api::USER_AGENT;
pub use permissions::{Access, Permission, Permissions, requested};
pub use platform::{
    Abort, Child, ExecOutput, FetchRequest, FetchResponse, Handler, NoPlatform, Platform,
    ProcessRequest, Reply, Respond, ServeOptions, Server, ServerRequest, ServerResponse,
};
pub use range::{EditHost, RangeEdit, RangeRequest, SmartFields};
pub use smart::{LoadedSource, SourceLink};
pub use steps::Steps;
pub use surface::{NO_SURFACE_HOST, SurfaceOutcome, SurfaceRequest};
pub use tools::{
    BrushOptions, Gesture, INK_IDS, Pointer, PointerEvent, TOOL_IDS, Text, ToolCall, ToolHost,
    ToolOutcome, ToolRequest,
};

/// Receives a script's console lines.
pub type Console = Box<dyn FnMut(&str)>;

/// Host services a script run can use besides its document.
#[derive(Default)]
pub struct Hooks {
    /// What `app.range` starts as.
    pub range: Option<CelRange>,
    /// Runs `app.range` edits; without it they throw.
    pub edits: Option<Box<dyn EditHost>>,
    /// Receives each `console` line; without it lines go to standard output.
    pub console: Option<Console>,
    /// Threads, network, processes and the like; without it a run has no
    /// such capabilities.
    pub platform: Option<Box<dyn Platform>>,
    /// What the script may do with them.
    pub access: Access,
    /// The script file, against whose folder relative paths resolve.
    pub script: Option<PathBuf>,
    /// Set from another thread to stop the run.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Shows the script's dialogs; without it they are never shown.
    pub dialogs: Option<Box<dyn DialogHost>>,
    /// Runs `tools` calls; without it they throw.
    pub tools: Option<Box<dyn ToolHost>>,
    /// Keeps the formats the script registers and answers their requests;
    /// without it `file.registerFormat` registers nothing.
    pub formats: Option<Box<dyn FormatHost>>,
}

const MAX_SCRIPT_BYTES: usize = 1024 * 1024;

pub(crate) struct Host {
    pub(crate) sprite: Option<Sprite>,
    pub(crate) filename: String,
    pub(crate) layer: Option<LayerId>,
    pub(crate) frame: u16,
    pub(crate) version: String,
    pub(crate) headless: bool,
    pub(crate) storage: storage::StorageStore,
    pub(crate) command_params_sym: JsSymbol,
    pub(crate) event_handler_sym: JsSymbol,
    pub(crate) transaction_depth: usize,
    pub(crate) critical_depth: usize,
    pub(crate) range: Option<CelRange>,
    pub(crate) edits: Option<Box<dyn EditHost>>,
    pub(crate) tools: Option<Box<dyn ToolHost>>,
    pub(crate) formats: Option<Box<dyn FormatHost>>,
    /// Dialog input that arrived while an activation was running.
    pub(crate) inbox: Arc<Mutex<VecDeque<DialogInput>>>,
    pub(crate) console: Option<Console>,
    pub(crate) platform: Rc<dyn Platform>,
    pub(crate) access: Access,
    pub(crate) script: Option<PathBuf>,
    pub(crate) runtime: runtime::Runtime,
    /// Snapshots of asynchronous transactions still open, by id.
    pub(crate) open_transactions: BTreeMap<u64, Snapshot>,
    pub(crate) dialogs: dialog::Dialogs,
    /// The undo steps the current activation marked.
    pub(crate) steps: Steps,
}

/// What a transaction restores when it fails.
pub(crate) type Snapshot = (Option<Sprite>, Option<LayerId>, u16, String, steps::Mark);

pub struct Input<'a> {
    pub source: &'a [u8],
    pub sprite: Option<&'a Sprite>,
    pub filename: &'a str,
    pub layer: Option<LayerId>,
    pub frame: u16,
    pub version: &'a str,
    pub headless: bool,
    pub storage: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug)]
pub enum EventArg<'a> {
    Str(&'a str),
    Num(f64),
    Bool(bool),
    /// A `Uint8Array`.
    Bytes(&'a [u8]),
    /// The frames of a sprite, rendered as `format_save` descriptors.
    Frames(&'a Sprite),
}

/// Hands dialog input to an activation that is running, from any thread.
#[derive(Clone)]
pub struct Inbox {
    queue: Arc<Mutex<VecDeque<DialogInput>>>,
    wake: std::sync::mpsc::Sender<runtime::Task>,
}

impl Inbox {
    /// Queues `input` for the running activation, which delivers it the next
    /// time its event loop goes round.
    pub fn send(&self, input: DialogInput) {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(input);
        let _ = self.wake.send(Box::new(|_| Ok(())));
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

/// Returns the edited document only if the script and its queued jobs finish successfully.
pub fn run(input: Input<'_>) -> Result<Option<Sprite>, Error> {
    run_with_events(input, &[])
}

/// Runs a script, delivers `"init"` if an event handler was registered, and dispatches extra events.
pub fn run_with_events(
    input: Input<'_>,
    events: &[&[EventArg<'_>]],
) -> Result<Option<Sprite>, Error> {
    run_with_hooks(input, events, Hooks::default())
}

/// [`run_with_events`] with the host services in `hooks`.
pub fn run_with_hooks(
    input: Input<'_>,
    events: &[&[EventArg<'_>]],
    hooks: Hooks,
) -> Result<Option<Sprite>, Error> {
    let mut env = Env::new(&input, hooks)?;
    let result = env.run(input.source, events);
    env.shut_down();
    result
}

/// The layer a run starts on: the given one, else the topmost visible
/// image layer, else the first.
fn start_layer(sprite: Option<&Sprite>, layer: Option<LayerId>) -> Option<LayerId> {
    layer.or_else(|| {
        let sprite = sprite?;
        sprite
            .layers()
            .iter()
            .rfind(|layer| !layer.is_group() && layer.visible())
            .or_else(|| sprite.layers().first())
            .map(Layer::id)
    })
}

/// The document an event is delivered against, resolved when it is
/// dispatched.
#[derive(Default)]
pub struct Activation<'a> {
    pub sprite: Option<&'a Sprite>,
    pub filename: &'a str,
    pub layer: Option<LayerId>,
    pub frame: u16,
    /// What `app.range` starts as.
    pub range: Option<CelRange>,
    /// Runs `app.range` edits; without it they throw.
    pub edits: Option<Box<dyn EditHost>>,
    /// Runs `tools` calls; without it they throw.
    pub tools: Option<Box<dyn ToolHost>>,
    /// Set from another thread to stop this activation.
    pub cancel: Option<Arc<AtomicBool>>,
}

/// One script's interpreter, kept between activations: its globals,
/// closures and event handler survive from one call to the next. A Boa
/// context belongs to the thread that made it, so an `Env` is neither
/// `Send` nor `Sync` and stays on that thread.
///
/// Each activation (the run, or one event) lasts until its promises,
/// timers, operations and servers settle, as a one-off run does, and
/// returns the sprite it left.
pub struct Env {
    context: Context,
    event_handler_sym: JsSymbol,
    tasks: std::sync::mpsc::Receiver<runtime::Task>,
    /// The steps the last activation marked.
    steps: Steps,
    inbox: Inbox,
}

impl Env {
    /// Makes the interpreter for a script with the document in `input`
    /// (its `source` is not run) and the services in `hooks`.
    pub fn new(input: &Input<'_>, hooks: Hooks) -> Result<Self, Error> {
        let Hooks {
            range,
            edits,
            console,
            platform,
            access,
            script,
            cancel,
            dialogs,
            tools,
            formats,
        } = hooks;
        let (sender, tasks) = std::sync::mpsc::channel();
        if input.source.len() > MAX_SCRIPT_BYTES {
            return Err(Error("script exceeds the size limit".into()));
        }
        let mut context = Context::builder()
            .module_loader(Rc::new(IdleModuleLoader))
            .build()
            .map_err(js_error)?;
        let mut limits = RuntimeLimits::default();
        limits.set_loop_iteration_limit(10_000_000);
        limits.set_recursion_limit(128);
        context.set_runtime_limits(limits);

        let event_handler_sym = JsSymbol::new(Some(js_string!("pixelee.eventHandler")))
            .ok_or_else(|| Error("failed to allocate event handler symbol".to_owned()))?;
        let command_params_sym = JsSymbol::new(Some(js_string!("pixelee.commandParams")))
            .ok_or_else(|| Error("failed to allocate command params symbol".to_owned()))?;
        let queue: Arc<Mutex<VecDeque<DialogInput>>> = Arc::default();
        let inbox = Inbox {
            queue: queue.clone(),
            wake: sender.clone(),
        };
        let host_state = Host {
            sprite: input.sprite.cloned(),
            filename: input.filename.to_owned(),
            layer: start_layer(input.sprite, input.layer),
            frame: input.frame,
            version: input.version.to_owned(),
            headless: input.headless,
            storage: storage::StorageStore::new(input.filename, input.storage.clone()),
            command_params_sym,
            event_handler_sym: event_handler_sym.clone(),
            transaction_depth: 0,
            critical_depth: 0,
            range: range.filter(|range| input.sprite.is_some() && !range.is_empty()),
            edits,
            tools,
            formats,
            inbox: queue.clone(),
            console,
            platform: platform.map_or_else(|| Rc::new(NoPlatform) as Rc<dyn Platform>, Rc::from),
            access,
            script,
            runtime: runtime::Runtime::new(sender, cancel),
            open_transactions: BTreeMap::new(),
            dialogs: dialog::Dialogs::new(dialogs),
            steps: Steps::default(),
        };
        context.insert_data(RefCell::new(host_state));
        install_api(&mut context).map_err(js_error)?;
        runtime::install(&mut context).map_err(js_error)?;
        install_transactions(&mut context).map_err(js_error)?;
        host_api::install(&mut context, input.version).map_err(js_error)?;
        Ok(Self {
            context,
            event_handler_sym,
            tasks,
            steps: Steps::default(),
            inbox,
        })
    }

    /// Hands dialog input to this script's activation while it runs.
    pub fn inbox(&self) -> Inbox {
        self.inbox.clone()
    }

    /// Dialog input sent through [`Env::inbox`] that the last activation
    /// ended before delivering.
    pub fn take_inbox(&mut self) -> Vec<DialogInput> {
        self.inbox
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }

    /// Runs `source`, its `"init"` and `events`, and returns the sprite it
    /// left.
    pub fn run(
        &mut self,
        source: &[u8],
        events: &[&[EventArg<'_>]],
    ) -> Result<Option<Sprite>, Error> {
        if source.len() > MAX_SCRIPT_BYTES {
            return Err(Error("script exceeds the size limit".into()));
        }
        let outcome = execute(
            &mut self.context,
            source,
            events,
            &self.event_handler_sym,
            &self.tasks,
        )
        .and_then(|()| self.drain_queued());
        self.finish(outcome)
    }

    /// Delivers `event` to the script's handler against `document` and
    /// returns the sprite it left. Without a handler nothing runs.
    pub fn dispatch(
        &mut self,
        event: &[EventArg<'_>],
        document: Activation<'_>,
    ) -> Result<Option<Sprite>, Error> {
        self.target(document)?;
        let outcome = self.deliver_event(event).and_then(|()| self.drain_queued());
        self.finish(outcome)
    }

    /// Applies user input on one of the script's dialogs and delivers the
    /// event it raises against `document`. Input for a dialog that is gone
    /// or closed runs nothing and returns `None`.
    pub fn deliver(
        &mut self,
        input: &DialogInput,
        document: Activation<'_>,
    ) -> Result<Option<Sprite>, Error> {
        let raised = {
            let mut state = host(&self.context).map_err(js_error)?.borrow_mut();
            let state = &mut *state;
            state.dialogs.apply(input, &mut state.storage)
        };
        let Some((name, size)) = raised else {
            return Ok(None);
        };
        self.target(document)?;
        let outcome = match size {
            Some((width, height)) => self.deliver_event(&[
                EventArg::Str(&name),
                EventArg::Num(f64::from(width)),
                EventArg::Num(f64::from(height)),
            ]),
            None => self.deliver_event(&[EventArg::Str(&name)]),
        }
        .and_then(|()| self.drain_queued());
        self.finish(outcome)
    }

    /// Points the host at the document an activation works on.
    fn target(&mut self, document: Activation<'_>) -> Result<(), Error> {
        {
            let mut state = host(&self.context).map_err(js_error)?.borrow_mut();
            state.sprite = document.sprite.cloned();
            state.filename = document.filename.to_owned();
            state.layer = start_layer(document.sprite, document.layer);
            state.frame = document.frame;
            state.range = document
                .range
                .filter(|range| document.sprite.is_some() && !range.is_empty());
            state.edits = document.edits;
            state.tools = document.tools;
            state.runtime.set_cancel(document.cancel);
        }
        Ok(())
    }

    /// Calls the handler with `event` and lets what it started settle.
    fn deliver_event(&mut self, event: &[EventArg<'_>]) -> Result<(), Error> {
        let value =
            dispatch_event(&mut self.context, &self.event_handler_sym, event).map_err(js_error)?;
        runtime::settle(&mut self.context, &self.tasks)?;
        check_settled_promise(&value)
    }

    /// Delivers the events the script's own calls raised, such as a
    /// dropdown selecting its first option, until none are left.
    fn drain_queued(&mut self) -> Result<(), Error> {
        loop {
            let next = host(&self.context)
                .map_err(js_error)?
                .borrow_mut()
                .dialogs
                .next_queued();
            let Some(name) = next else {
                return Ok(());
            };
            self.deliver_event(&[EventArg::Str(&name)])?;
        }
    }

    /// Whether a transaction or critical section is still open, so the
    /// script may not be replaced yet.
    pub fn busy(&self) -> bool {
        host(&self.context).is_ok_and(|state| {
            let state = state.borrow();
            // An open asynchronous transaction counts in `transaction_depth`.
            state.transaction_depth > 0 || state.critical_depth > 0
        })
    }

    /// Stops the servers, requests, processes and timers left behind.
    pub fn shut_down(&mut self) {
        if let Ok(state) = host(&self.context) {
            state.borrow_mut().runtime.shut_down();
        }
    }

    /// Ends an activation: what it left running stops, and the sprite it
    /// leaves is handed back.
    fn finish(&mut self, outcome: Result<(), Error>) -> Result<Option<Sprite>, Error> {
        self.shut_down();
        let state = host(&self.context).map_err(js_error)?;
        let mut state = state.borrow_mut();
        // Dialogs built or changed before an error still show.
        state.dialogs.flush();
        // The edit and tool hosts belong to this activation only.
        state.edits = None;
        state.tools = None;
        let steps = std::mem::take(&mut state.steps).finish();
        // A failed activation hands back no edits, so no steps either.
        self.steps = if outcome.is_ok() {
            steps
        } else {
            Steps::default()
        };
        outcome?;
        Ok(state.sprite.take())
    }

    /// The undo steps the last activation marked with `app.beginStep`,
    /// leading up to the sprite it returned. Empty when it marked none.
    pub fn take_steps(&mut self) -> Steps {
        std::mem::take(&mut self.steps)
    }
}

impl Drop for Env {
    /// The script's dialogs close with its environment.
    fn drop(&mut self) {
        if let Ok(state) = host(&self.context) {
            state.borrow_mut().dialogs.close_all();
        }
    }
}

/// Runs the script, its `"init"` and `events`, then the event loop.
fn execute(
    context: &mut Context,
    source: &[u8],
    events: &[&[EventArg<'_>]],
    event_handler_sym: &JsSymbol,
    tasks: &std::sync::mpsc::Receiver<runtime::Task>,
) -> Result<(), Error> {
    let value = context.eval(Source::from_bytes(source)).map_err(js_error)?;
    context
        .eval(Source::from_bytes(
            br#"if (typeof onEvent === "function") setEventHandler(onEvent, true);"#,
        ))
        .map_err(js_error)?;

    let mut pending = Vec::with_capacity(2 + events.len());
    pending.push(value);
    pending.push(
        dispatch_event(context, event_handler_sym, &[EventArg::Str("init")]).map_err(js_error)?,
    );
    for event in events {
        pending.push(dispatch_event(context, event_handler_sym, event).map_err(js_error)?);
    }

    runtime::settle(context, tasks)?;
    for item in pending {
        check_settled_promise(&item)?;
    }
    Ok(())
}

fn check_settled_promise(value: &JsValue) -> Result<(), Error> {
    if value.is_promise()
        && let Some(object) = value.as_object()
    {
        match JsPromise::from_object(object).map_err(js_error)?.state() {
            PromiseState::Rejected(reason) => {
                return Err(js_error(boa_engine::JsError::from_opaque(reason)));
            }
            PromiseState::Pending => {
                return Err(Error("script finished with a pending promise".to_owned()));
            }
            PromiseState::Fulfilled(_) => {}
        }
    }
    Ok(())
}

pub(crate) fn dispatch_event(
    context: &mut Context,
    handler_sym: &JsSymbol,
    args: &[EventArg<'_>],
) -> JsResult<JsValue> {
    let handler_val = context.global_object().get(handler_sym.clone(), context)?;
    let Some(handler_obj) = handler_val.as_object() else {
        return Ok(JsValue::undefined());
    };
    if !handler_obj.is_callable() {
        return Ok(JsValue::undefined());
    }
    let mut js_args = Vec::with_capacity(args.len());
    for arg in args {
        js_args.push(match *arg {
            EventArg::Str(s) => JsString::from(s).into(),
            EventArg::Num(n) => n.into(),
            EventArg::Bool(b) => b.into(),
            EventArg::Bytes(bytes) => boa_engine::object::builtins::JsUint8Array::from_iter(
                bytes.iter().copied(),
                context,
            )?
            .into(),
            EventArg::Frames(sprite) => file::save_frames(sprite, context)?,
        });
    }
    handler_obj.call(&JsValue::undefined(), &js_args, context)
}

fn install_api(context: &mut Context) -> JsResult<()> {
    let color_mode = boa_engine::object::ObjectInitializer::new(context)
        .property(js_string!("RGB"), 0, Attribute::ENUMERABLE)
        .property(js_string!("GRAYSCALE"), 1, Attribute::ENUMERABLE)
        .property(js_string!("INDEXED"), 2, Attribute::ENUMERABLE)
        .property(js_string!("BITMAP"), 3, Attribute::ENUMERABLE)
        .build();
    context.register_global_property(js_string!("ColorMode"), color_mode, Attribute::READONLY)?;
    context.eval(Source::from_bytes(b"Object.freeze(ColorMode);"))?;

    let console = boa_engine::object::ObjectInitializer::new(context)
        .function(NativeFunction::from_fn_ptr(log), js_string!("log"), 1)
        .function(NativeFunction::from_fn_ptr(log), js_string!("error"), 1)
        .function(NativeFunction::from_fn_ptr(log), js_string!("warn"), 1)
        .build();
    context.register_global_property(js_string!("console"), console, Attribute::READONLY)?;

    let storage_obj = storage::build_storage_object(context);
    context.register_global_property(js_string!("storage"), storage_obj, Attribute::READONLY)?;

    // LibreSprite assigns `globalThis.tools`, so scripts may replace it.
    let tools_obj = tools::build_tools_object(context);
    context.register_global_property(js_string!("tools"), tools_obj, Attribute::all())?;
    file::install(context)?;

    context.register_global_callable(
        js_string!("setEventHandler"),
        2,
        NativeFunction::from_fn_ptr(set_event_handler),
    )?;

    let app_ctor = sprite::build_app_constructor(context)?;
    let doc_ctor = sprite::build_document_constructor(context)?;
    let sprite_ctor = sprite::build_sprite_constructor(context)?;
    let layer_ctor = sprite::build_layer_constructor(context)?;
    let cel_ctor = sprite::build_cel_constructor(context)?;
    let frame_ctor = sprite::build_frame_constructor(context)?;
    let image_ctor = sprite::build_image_constructor(context)?;
    let palette_ctor = sprite::build_palette_constructor(context)?;
    let pixel_color_ctor = sprite::build_pixel_color_constructor(context)?;
    let selection_ctor = sprite::build_selection_constructor(context)?;
    let command_ctor = command::build_command_constructor(context)?;

    for (name, ctor) in [
        ("App", app_ctor),
        ("Document", doc_ctor),
        ("Sprite", sprite_ctor),
        ("Layer", layer_ctor),
        ("Cel", cel_ctor),
        ("Frame", frame_ctor),
        ("Image", image_ctor),
        ("Palette", palette_ctor),
        ("PixelColor", pixel_color_ctor),
        ("Selection", selection_ctor),
        ("Command", command_ctor),
    ] {
        context.register_global_property(js_string!(name), ctor, Attribute::READONLY)?;
    }

    let pixel_color = sprite::pixel_color_object(context);
    context.register_global_property(js_string!("pixelColor"), pixel_color, Attribute::READONLY)?;

    let command_obj = command::build_command_object(context)?;
    context.register_global_property(js_string!("command"), command_obj, Attribute::READONLY)?;

    let sprite_global = sprite::sprite_object(context)?;
    context.register_global_property(js_string!("sprite"), sprite_global, Attribute::READONLY)?;

    let app = sprite::build_app_object(context)?;
    dialog::install(context, &app)?;
    context.register_global_property(js_string!("app"), app, Attribute::READONLY)?;
    Ok(())
}

fn set_event_handler(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(handler) = args
        .first()
        .filter(|val| val.as_object().is_some_and(|obj| obj.is_callable()))
        .cloned()
    else {
        return Ok(JsValue::undefined());
    };
    let if_empty = args.get(1).is_some_and(JsValue::to_boolean);
    let sym = host(context)?.borrow().event_handler_sym.clone();
    if if_empty {
        let existing = context.global_object().get(sym.clone(), context)?;
        if !existing.is_undefined() {
            return Ok(JsValue::undefined());
        }
    }
    context.global_object().set(sym, handler, false, context)?;
    Ok(JsValue::undefined())
}

pub(crate) fn transaction(
    _: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let callback = args.first().and_then(JsValue::as_callable).ok_or_else(|| {
        JsNativeError::typ().with_message("app.transaction: fn must be a function")
    })?;
    let before = {
        let mut state = host(context)?.borrow_mut();
        if state.sprite.is_none() {
            return Err(no_sprite().into());
        }
        state.transaction_depth += 1;
        (
            state.sprite.clone(),
            state.layer,
            state.frame,
            state.filename.clone(),
            state.steps.mark(),
        )
    };
    let result = callback.call(&JsValue::undefined(), &[], context);
    if let Ok(value) = &result
        && value.is_promise()
    {
        // An asynchronous transaction stays open until its promise settles.
        let id = {
            let mut state = host(context)?.borrow_mut();
            let id = state.runtime.next_id();
            state.open_transactions.insert(id, before);
            id
        };
        let settle = context
            .global_object()
            .get(js_string!("__transactionSettle"), context)?;
        let settle = settle
            .as_callable()
            .ok_or_else(|| script_error("the transaction helper is missing"))?;
        return settle.call(
            &JsValue::undefined(),
            &[value.clone(), (id as f64).into()],
            context,
        );
    }
    let mut state = host(context)?.borrow_mut();
    state.transaction_depth = state.transaction_depth.saturating_sub(1);
    if result.is_err() {
        let mark;
        (state.sprite, state.layer, state.frame, state.filename, mark) = before;
        state.steps.reset(mark);
    }
    result
}

/// `__transactionEnd(id, ok)`: closes an asynchronous transaction, rolling
/// it back unless it succeeded.
fn transaction_end(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = args.first().and_then(JsValue::as_number).unwrap_or(0.0) as u64;
    let ok = args.get(1).and_then(JsValue::as_boolean) == Some(true);
    let mut state = host(context)?.borrow_mut();
    let Some(before) = state.open_transactions.remove(&id) else {
        return Ok(JsValue::undefined());
    };
    state.transaction_depth = state.transaction_depth.saturating_sub(1);
    if !ok {
        let mark;
        (state.sprite, state.layer, state.frame, state.filename, mark) = before;
        state.steps.reset(mark);
    }
    Ok(JsValue::undefined())
}

/// Registers the asynchronous transaction helpers.
fn install_transactions(context: &mut Context) -> JsResult<()> {
    context.register_global_callable(
        js_string!("__transactionEnd"),
        2,
        NativeFunction::from_fn_ptr(transaction_end),
    )?;
    context.eval(Source::from_bytes(
        br#"globalThis.__transactionSettle = function(promise, id) {
  return promise.then(
    (value) => { __transactionEnd(id, true); return value; },
    (error) => { __transactionEnd(id, false); throw error; });
};"#,
    ))?;
    Ok(())
}

pub(crate) fn critical(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let callback = args
        .first()
        .and_then(JsValue::as_callable)
        .ok_or_else(|| JsNativeError::typ().with_message("app.critical: fn must be a function"))?;
    host(context)?.borrow_mut().critical_depth += 1;
    let result = callback.call(&JsValue::undefined(), &[], context);
    let mut state = host(context)?.borrow_mut();
    state.critical_depth = state.critical_depth.saturating_sub(1);
    result
}

/// Delivers the dialog input that arrived while the activation runs, as
/// LibreSprite delivers dialog events while a script's work is pending.
pub(crate) fn deliver_inbox(context: &mut Context) -> Result<(), Error> {
    loop {
        let raised = {
            let state = host(context).map_err(js_error)?;
            let mut state = state.borrow_mut();
            let state = &mut *state;
            let next = state
                .inbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            let Some(input) = next else {
                return Ok(());
            };
            (
                state.dialogs.apply(&input, &mut state.storage),
                state.event_handler_sym.clone(),
            )
        };
        let (Some((name, size)), symbol) = raised else {
            continue;
        };
        let result = match size {
            Some((width, height)) => dispatch_event(
                context,
                &symbol,
                &[
                    EventArg::Str(&name),
                    EventArg::Num(f64::from(width)),
                    EventArg::Num(f64::from(height)),
                ],
            ),
            None => dispatch_event(context, &symbol, &[EventArg::Str(&name)]),
        };
        if let Err(error) = result {
            runtime::report(context, &error);
        }
        context.run_jobs().map_err(js_error)?;
    }
}

/// Runs when the activation's event loop is about to wait: the dialogs it
/// changed are shown, and the format watchdog runs.
pub(crate) fn yielding(context: &mut Context) -> Result<(), Error> {
    let state = host(context).map_err(js_error)?;
    let mut state = state.borrow_mut();
    state.dialogs.flush();
    if let Some(formats) = state.formats.as_mut() {
        formats.tick();
    }
    Ok(())
}

pub(crate) fn getter(
    context: &Context,
    callback: impl Fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue> + Copy + 'static,
) -> JsFunction {
    FunctionObjectBuilder::new(context.realm(), NativeFunction::from_copy_closure(callback)).build()
}

pub(crate) fn setter(
    context: &Context,
    callback: impl Fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue> + Copy + 'static,
) -> JsFunction {
    FunctionObjectBuilder::new(context.realm(), NativeFunction::from_copy_closure(callback))
        .length(1)
        .build()
}

fn log(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let text = args
        .iter()
        .map(|value| {
            value
                .to_string(context)
                .map(|value| value.to_std_string_escaped())
        })
        .collect::<JsResult<Vec<_>>>()?
        .join(" ");
    print(context, &text);
    Ok(JsValue::undefined())
}

/// Prints a line to the script's console.
pub(crate) fn print(context: &Context, text: &str) {
    let Ok(state) = host(context) else {
        println!("{text}");
        return;
    };
    match state.borrow_mut().console.as_mut() {
        Some(console) => console(text),
        None => println!("{text}"),
    }
}

pub(crate) fn as_string(
    args: &[JsValue],
    position: usize,
    context: &mut Context,
) -> JsResult<String> {
    Ok(args
        .get(position)
        .cloned()
        .unwrap_or_default()
        .to_string(context)?
        .to_std_string_escaped())
}

pub(crate) fn u32_arg(args: &[JsValue], position: usize, context: &mut Context) -> JsResult<u32> {
    args.get(position)
        .cloned()
        .unwrap_or_default()
        .to_u32(context)
}

pub(crate) fn i32_arg(args: &[JsValue], position: usize, context: &mut Context) -> JsResult<i32> {
    args.get(position)
        .cloned()
        .unwrap_or_default()
        .to_i32(context)
}

pub(crate) fn host(context: &Context) -> JsResult<&RefCell<Host>> {
    context
        .get_data::<RefCell<Host>>()
        .ok_or_else(|| script_error("missing Pixelee Studio host").into())
}

pub(crate) fn mode(depth: Depth) -> u8 {
    match depth {
        Depth::Rgba => 0,
        Depth::Grayscale => 1,
        Depth::Indexed => 2,
    }
}

pub(crate) fn platform() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "emscripten"
    } else {
        std::env::consts::OS
    }
}

pub(crate) fn no_sprite() -> JsNativeError {
    script_error("no active sprite")
}

pub(crate) fn script_error(message: &str) -> JsNativeError {
    JsNativeError::error().with_message(message.to_owned())
}

pub(crate) fn core_error(error: pixelee_core::Error) -> JsNativeError {
    script_error(&error.to_string())
}

pub(crate) fn js_error(error: boa_engine::JsError) -> Error {
    Error(error.to_string())
}
