// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

mod command;
mod range;
mod sprite;
mod storage;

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
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub use range::{EditHost, RangeEdit, RangeRequest, SmartFields};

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
    pub(crate) console: Option<Console>,
}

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
    let Hooks {
        range,
        edits,
        console,
    } = hooks;
    if input.source.len() > MAX_SCRIPT_BYTES {
        return Err(Error("script exceeds the size limit".into()));
    }
    let layer = input.layer.or_else(|| {
        let sprite = input.sprite?;
        sprite
            .layers()
            .iter()
            .rfind(|layer| !layer.is_group() && layer.visible())
            .or_else(|| sprite.layers().first())
            .map(Layer::id)
    });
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
    let host_state = Host {
        sprite: input.sprite.cloned(),
        filename: input.filename.to_owned(),
        layer,
        frame: input.frame,
        version: input.version.to_owned(),
        headless: input.headless,
        storage: storage::StorageStore::new(input.filename, input.storage),
        command_params_sym,
        event_handler_sym: event_handler_sym.clone(),
        transaction_depth: 0,
        critical_depth: 0,
        range: range.filter(|range| input.sprite.is_some() && !range.is_empty()),
        edits,
        console,
    };
    context.insert_data(RefCell::new(host_state));
    install_api(&mut context).map_err(js_error)?;

    let value = context
        .eval(Source::from_bytes(input.source))
        .map_err(js_error)?;
    context
        .eval(Source::from_bytes(
            br#"if (typeof onEvent === "function") setEventHandler(onEvent, true);"#,
        ))
        .map_err(js_error)?;

    let mut pending = Vec::with_capacity(1 + events.len());
    pending.push(value);
    pending.push(
        dispatch_event(&mut context, &event_handler_sym, &[EventArg::Str("init")])
            .map_err(js_error)?,
    );
    for event in events {
        pending.push(dispatch_event(&mut context, &event_handler_sym, event).map_err(js_error)?);
    }

    context.run_jobs().map_err(js_error)?;
    for item in pending {
        check_settled_promise(&item)?;
    }
    Ok(context
        .remove_data::<RefCell<Host>>()
        .and_then(|state| state.into_inner().sprite))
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

fn dispatch_event(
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
    let js_args: Vec<JsValue> = args
        .iter()
        .map(|arg| match *arg {
            EventArg::Str(s) => JsString::from(s).into(),
            EventArg::Num(n) => n.into(),
            EventArg::Bool(b) => b.into(),
        })
        .collect();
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
        )
    };
    let result = callback
        .call(&JsValue::undefined(), &[], context)
        .and_then(|value| {
            if value.is_promise() {
                Err(script_error("asynchronous transactions require the full script host").into())
            } else {
                Ok(value)
            }
        });
    let mut state = host(context)?.borrow_mut();
    state.transaction_depth = state.transaction_depth.saturating_sub(1);
    if result.is_err() {
        (state.sprite, state.layer, state.frame, state.filename) = before;
    }
    result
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
    match host(context)?.borrow_mut().console.as_mut() {
        Some(console) => console(&text),
        None => println!("{text}"),
    }
    Ok(JsValue::undefined())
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

fn js_error(error: boa_engine::JsError) -> Error {
    Error(error.to_string())
}
