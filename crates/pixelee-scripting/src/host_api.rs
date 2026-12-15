// SPDX-License-Identifier: GPL-2.0-only

//! LibreSprite's host APIs: `fs`, `fetch` and `Headers`, `child_process`
//! and `Process`, `HTTPServer`, `app.launch`, `app.yield`, `LS` and the
//! console extras. As in LibreSprite, small JavaScript wrappers in [`SHIM`]
//! sit on native `__` functions that check permissions and hand work to the
//! [`Platform`](crate::Platform).

use crate::permissions::Permission;
use crate::platform::{
    ExecOutput, FetchRequest, FetchResponse, ProcessRequest, ServeOptions, ServerRequest,
    ServerResponse,
};
use crate::runtime::{ServerEntry, Value};
use crate::{host, print};
use boa_engine::object::builtins::{JsFunction, JsUint8Array};
use boa_engine::property::Attribute;
use boa_engine::{Context, JsResult, JsString, JsValue, NativeFunction, Source, js_string};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

/// Requests without a `User-Agent` get this one, as in LibreSprite.
pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

fn platform(context: &Context) -> JsResult<Rc<dyn crate::Platform>> {
    Ok(host(context)?.borrow().platform.clone())
}

pub(crate) fn allowed(context: &Context, permission: Permission) -> JsResult<bool> {
    Ok(host(context)?.borrow().access.allows(permission))
}

fn function_arg(args: &[JsValue], position: usize) -> Option<JsFunction> {
    args.get(position)
        .and_then(JsValue::as_object)
        .and_then(|object| JsFunction::from_object(object.clone()))
}

/// A string argument; anything else counts as empty, as in LibreSprite.
fn text_arg(args: &[JsValue], position: usize) -> String {
    args.get(position)
        .and_then(JsValue::as_string)
        .map(|text| text.to_std_string_escaped())
        .unwrap_or_default()
}

/// The bytes of a `Uint8Array` or `Uint8ClampedArray`.
pub(crate) fn bytes_of(value: &JsValue, context: &mut Context) -> JsResult<Option<Vec<u8>>> {
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    if let Ok(array) = JsUint8Array::from_object(object.clone()) {
        return array.to_vec(context).map(Some);
    }
    if let Ok(array) =
        boa_engine::object::builtins::JsUint8ClampedArray::from_object(object.clone())
    {
        return Ok(Some(array.iter(context).collect()));
    }
    Ok(None)
}

fn field(object: &JsValue, name: &str, context: &mut Context) -> JsResult<JsValue> {
    match object.as_object() {
        Some(object) => object.get(JsString::from(name), context),
        None => Ok(JsValue::undefined()),
    }
}

/// The own enumerable string keys of `object` with their values.
fn entries(object: &JsValue, context: &mut Context) -> JsResult<Vec<(String, JsValue)>> {
    if !object.is_object() {
        return Ok(Vec::new());
    }
    let constructor = context.global_object().get(js_string!("Object"), context)?;
    let Some(list) = field(&constructor, "entries", context)?.as_callable() else {
        return Ok(Vec::new());
    };
    let pairs = list.call(&constructor, std::slice::from_ref(object), context)?;
    let length = field(&pairs, "length", context)?.to_u32(context)?;
    let mut out = Vec::with_capacity(length as usize);
    for index in 0..length {
        let pair = field(&pairs, &index.to_string(), context)?;
        let name = field(&pair, "0", context)?.to_string(context)?;
        out.push((name.to_std_string_escaped(), field(&pair, "1", context)?));
    }
    Ok(out)
}

/// Header pairs from an object; values that are not strings become empty.
fn header_pairs(object: &JsValue, context: &mut Context) -> JsResult<Vec<(String, String)>> {
    Ok(entries(object, context)?
        .into_iter()
        .map(|(name, value)| {
            let value = value
                .as_string()
                .map(|text| text.to_std_string_escaped())
                .unwrap_or_default();
            (name, value)
        })
        .collect())
}

/// Pairs as an object, the last value winning for a repeated name.
fn pairs_value(pairs: &[(String, String)]) -> Value {
    let mut fields: Vec<(String, Value)> = Vec::new();
    for (name, value) in pairs {
        match fields.iter_mut().find(|(key, _)| key == name) {
            Some(entry) => entry.1 = Value::String(value.clone()),
            None => fields.push((name.clone(), Value::String(value.clone()))),
        }
    }
    Value::Object(fields)
}

/// The folder relative paths resolve against: the running script's folder,
/// or the current folder when there is no script file.
fn base_dir(context: &Context) -> JsResult<PathBuf> {
    let state = host(context)?.borrow();
    Ok(state
        .script
        .as_deref()
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(
            || PathBuf::from(state.platform.current_path()),
            Path::to_path_buf,
        ))
}

pub(crate) fn resolve(context: &Context, raw: &str) -> JsResult<PathBuf> {
    let path = Path::new(raw);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Ok(normalize(&base_dir(context)?.join(path)))
}

/// Removes `.` and folds `..` without touching the file system.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

/// Calls `callback` at once with `value`, as LibreSprite does for denied
/// and malformed requests.
fn reply_now(callback: &JsFunction, value: Value, context: &mut Context) -> JsResult<JsValue> {
    let value = value.to_js(context)?;
    callback.call(&JsValue::undefined(), &[value], context)?;
    Ok(JsValue::undefined())
}

/// Starts an operation for `callback` and runs `work` on a host thread.
fn run_async(
    context: &mut Context,
    callback: JsFunction,
    work: impl FnOnce() -> Value + Send + 'static,
) -> JsResult<JsValue> {
    let (completer, platform) = {
        let mut state = host(context)?.borrow_mut();
        (state.runtime.begin(callback), state.platform.clone())
    };
    platform.spawn(Box::new(move || completer.finish(work())));
    Ok(JsValue::undefined())
}

// fs

#[derive(Clone, Copy)]
enum ReadAs {
    Text,
    Binary,
    Base64,
}

fn mtime(metadata: &std::fs::Metadata) -> f64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0.0, |since| since.as_secs() as f64)
}

fn read_file(path: &Path, read_as: ReadAs) -> Value {
    let name = path_text(path);
    if path.is_dir() {
        return Value::error(format!("Path is a directory: {name}"));
    }
    let Ok(bytes) = std::fs::read(path) else {
        return Value::error(format!("Unable to open file for reading: {name}"));
    };
    match read_as {
        ReadAs::Text => Value::String(String::from_utf8_lossy(&bytes).into_owned()),
        ReadAs::Binary => Value::Bytes(bytes),
        ReadAs::Base64 => Value::String(crate::storage::encode_base64_bytes(&bytes)),
    }
}

fn write_file(path: &Path, data: &[u8]) -> Value {
    let name = path_text(path);
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        return Value::error(format!(
            "Failed to create parent directories for {name}: {error}"
        ));
    }
    let Ok(mut file) = std::fs::File::create(path) else {
        return Value::error(format!("Unable to open file for writing: {name}"));
    };
    if std::io::Write::write_all(&mut file, data).is_err() {
        return Value::error(format!("Failed while writing file: {name}"));
    }
    Value::object([("bytesWritten", Value::Number(data.len() as f64))])
}

fn stat(path: &Path) -> Value {
    let name = path_text(path);
    let Ok(metadata) = std::fs::metadata(path) else {
        return Value::error(format!("Path does not exist: {name}"));
    };
    let size = if metadata.is_file() {
        metadata.len() as f64
    } else {
        0.0
    };
    Value::object([
        ("isFile", Value::Bool(metadata.is_file())),
        ("isDirectory", Value::Bool(metadata.is_dir())),
        ("size", Value::Number(size)),
        ("lastModified", Value::Number(mtime(&metadata))),
        ("path", Value::String(name)),
    ])
}

fn list_dir(path: &Path) -> Value {
    let name = path_text(path);
    if !path.is_dir() {
        return Value::error(if path.exists() {
            format!("Path is not a directory: {name}")
        } else {
            format!("Path does not exist: {name}")
        });
    }
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) => return Value::error(format!("Failed to iterate directory {name}: {error}")),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                return Value::error(format!("Failed to iterate directory {name}: {error}"));
            }
        };
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                return Value::error(format!("Failed to read entry type in {name}: {error}"));
            }
        };
        let size = if metadata.is_file() {
            metadata.len() as f64
        } else {
            0.0
        };
        out.push(Value::object([
            (
                "name",
                Value::String(entry.file_name().to_string_lossy().into_owned()),
            ),
            ("isDirectory", Value::Bool(metadata.is_dir())),
            ("isFile", Value::Bool(metadata.is_file())),
            ("size", Value::Number(size)),
            ("lastModified", Value::Number(mtime(&metadata))),
        ]));
    }
    Value::object([("entries", Value::Array(out))])
}

fn copy_file(source: &Path, destination: &Path, append: bool) -> Value {
    let (from, to) = (path_text(source), path_text(destination));
    let Ok(mut input) = std::fs::File::open(source) else {
        return Value::error(format!("Unable to open source for reading: {from}"));
    };
    if let Some(parent) = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        return Value::error(format!(
            "Failed to create destination directories for {to}: {error}"
        ));
    }
    let output = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(destination);
    let Ok(mut output) = output else {
        return Value::error(format!("Unable to open destination for writing: {to}"));
    };
    let Ok(copied) = std::io::copy(&mut input, &mut output) else {
        return Value::error(format!("Failed while copying to {to}"));
    };
    Value::object([
        ("bytesCopied", Value::Number(copied as f64)),
        ("source", Value::String(from)),
        ("destination", Value::String(to)),
        ("append", Value::Bool(append)),
    ])
}

fn delete_file(path: &Path) -> Value {
    let name = path_text(path);
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return Value::error(format!("Path does not exist: {name}"));
    };
    let removed = if metadata.is_dir() {
        std::fs::remove_dir(path)
    } else {
        std::fs::remove_file(path)
    };
    match removed {
        Ok(()) => Value::object([
            ("path", Value::String(name)),
            ("deleted", Value::Bool(true)),
        ]),
        Err(error) => Value::error(format!("Failed to delete {name}: {error}")),
    }
}

/// Checks `permission` and the callback; on denial answers at once.
fn fs_gate(
    args: &[JsValue],
    callback_at: usize,
    permission: Permission,
    context: &mut Context,
) -> JsResult<Option<JsFunction>> {
    let Some(callback) = function_arg(args, callback_at) else {
        return Ok(None);
    };
    if !allowed(context, permission)? {
        reply_now(&callback, Value::error(permission.deny_message()), context)?;
        return Ok(None);
    }
    Ok(Some(callback))
}

fn fs_read_file(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = fs_gate(args, 2, Permission::FsRead, context)? else {
        return Ok(JsValue::undefined());
    };
    let path = resolve(context, &text_arg(args, 0))?;
    let options = args.get(1).cloned().unwrap_or_default();
    let mut read_as = ReadAs::Text;
    if options.is_object() {
        let encoding = field(&options, "encoding", context)?;
        match encoding
            .as_string()
            .map(|text| text.to_std_string_escaped())
            .as_deref()
        {
            Some("binary") => read_as = ReadAs::Binary,
            Some("base64") => read_as = ReadAs::Base64,
            _ => {}
        }
        if field(&options, "binary", context)?.as_boolean() == Some(true)
            && matches!(read_as, ReadAs::Text)
        {
            read_as = ReadAs::Binary;
        }
        if field(&options, "base64", context)?.as_boolean() == Some(true) {
            read_as = ReadAs::Base64;
        }
    }
    run_async(context, callback, move || read_file(&path, read_as))
}

fn fs_write_file(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = fs_gate(args, 3, Permission::FsWrite, context)? else {
        return Ok(JsValue::undefined());
    };
    let path = resolve(context, &text_arg(args, 0))?;
    let content = args.get(1).cloned().unwrap_or_default();
    let mut data = match content.as_string() {
        Some(text) => text.to_std_string_escaped().into_bytes(),
        None => bytes_of(&content, context)?.unwrap_or_default(),
    };
    let options = args.get(2).cloned().unwrap_or_default();
    if options.is_object() {
        let encoding = field(&options, "encoding", context)?;
        let base64 = encoding
            .as_string()
            .is_some_and(|text| text.to_std_string_escaped() == "base64")
            || field(&options, "base64", context)?.as_boolean() == Some(true);
        if base64 {
            let text = String::from_utf8_lossy(&data).into_owned();
            data = crate::storage::decode_base64_bytes(text.trim()).unwrap_or_default();
        }
    }
    run_async(context, callback, move || write_file(&path, &data))
}

fn fs_stat(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = fs_gate(args, 1, Permission::FsRead, context)? else {
        return Ok(JsValue::undefined());
    };
    let path = resolve(context, &text_arg(args, 0))?;
    run_async(context, callback, move || stat(&path))
}

fn fs_list_dir(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = fs_gate(args, 1, Permission::FsRead, context)? else {
        return Ok(JsValue::undefined());
    };
    let path = resolve(context, &text_arg(args, 0))?;
    run_async(context, callback, move || list_dir(&path))
}

fn fs_copy_file(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = fs_gate(args, 3, Permission::FsWrite, context)? else {
        return Ok(JsValue::undefined());
    };
    let source = resolve(context, &text_arg(args, 0))?;
    let destination = resolve(context, &text_arg(args, 1))?;
    let append = args.get(2).and_then(JsValue::as_boolean) == Some(true);
    run_async(context, callback, move || {
        copy_file(&source, &destination, append)
    })
}

fn fs_delete_file(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = fs_gate(args, 1, Permission::FsWrite, context)? else {
        return Ok(JsValue::undefined());
    };
    let path = resolve(context, &text_arg(args, 0))?;
    run_async(context, callback, move || delete_file(&path))
}

fn fs_share_file(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if !allowed(context, Permission::FsRead)? {
        return Err(crate::script_error(&Permission::FsRead.deny_message()).into());
    }
    let path = resolve(context, &text_arg(args, 0))?;
    platform(context)?
        .share_file(&path)
        .map_err(|error| crate::script_error(&error))?;
    Ok(true.into())
}

fn fs_current_path(_: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(JsString::from(platform(context)?.current_path()).into())
}

fn fs_executable_path(_: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(JsString::from(platform(context)?.executable_path()).into())
}

fn fs_cache_path(_: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(JsString::from(platform(context)?.cache_path()).into())
}

// fetch

/// Whether `url` has the `http(s)://host[:port][path]` form LibreSprite
/// accepts.
pub(crate) fn valid_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
    else {
        return false;
    };
    let end = rest.find(['/']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    !host.is_empty()
        && port.is_none_or(|port| port.bytes().all(|byte| byte.is_ascii_digit()))
        && !(port.is_some_and(str::is_empty))
}

fn fetch_value(result: Result<FetchResponse, String>) -> Value {
    match result {
        Ok(response) => Value::object([
            ("error", Value::Bool(false)),
            ("status", Value::Number(f64::from(response.status))),
            ("reason", Value::String(response.reason)),
            ("headers", pairs_value(&response.headers)),
            ("body", Value::Bytes(response.body)),
        ]),
        Err(reason) => Value::object([
            ("error", Value::Bool(true)),
            ("reason", Value::String(reason)),
        ]),
    }
}

/// Builds the request `fetch(url, opts)` sends.
fn fetch_request(url: String, options: &JsValue, context: &mut Context) -> JsResult<FetchRequest> {
    let mut request = FetchRequest {
        url,
        method: "GET".into(),
        ..FetchRequest::default()
    };
    let mut binary = false;
    if options.is_object() {
        if let Some(method) = field(options, "method", context)?.as_string() {
            request.method = method.to_std_string_escaped().to_uppercase();
        }
        let body = field(options, "body", context)?;
        if let Some(text) = body.as_string() {
            request.body = Some(text.to_std_string_escaped().into_bytes());
        } else if let Some(bytes) = bytes_of(&body, context)? {
            request.body = Some(bytes);
            binary = true;
        }
        let headers = field(options, "headers", context)?;
        if headers.is_object() {
            request.headers = header_pairs(&headers, context)?;
        }
    }
    let has = |name: &str, headers: &[(String, String)]| {
        headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    };
    if !has("user-agent", &request.headers) {
        request
            .headers
            .push(("User-Agent".into(), USER_AGENT.into()));
    }
    if request.body.is_some() && !has("content-type", &request.headers) {
        let kind = if binary {
            "application/octet-stream"
        } else {
            "application/json"
        };
        request.headers.push(("Content-Type".into(), kind.into()));
    }
    Ok(request)
}

fn fetch(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = function_arg(args, 2) else {
        return Ok(JsValue::undefined());
    };
    if !allowed(context, Permission::NetFetch)? {
        let denied = fetch_value(Err(Permission::NetFetch.deny_message()));
        return reply_now(&callback, denied, context);
    }
    let url = text_arg(args, 0);
    let options = args.get(1).cloned().unwrap_or_default();
    let request = fetch_request(url, &options, context)?;
    start_fetch(context, callback, request, fetch_value)
}

/// Sends `request` and reports its result through `convert`.
fn start_fetch(
    context: &mut Context,
    callback: JsFunction,
    request: FetchRequest,
    convert: fn(Result<FetchResponse, String>) -> Value,
) -> JsResult<JsValue> {
    let (completer, platform) = {
        let mut state = host(context)?.borrow_mut();
        (state.runtime.begin(callback), state.platform.clone())
    };
    if !valid_url(&request.url) {
        completer.finish(convert(Err("Invalid URL".into())));
        return Ok(JsValue::undefined());
    }
    let id = completer.id();
    let abort = platform.fetch(
        request,
        Box::new(move |result| completer.finish(convert(result))),
    );
    if let Some(abort) = abort {
        host(context)?.borrow_mut().runtime.on_abort(id, abort);
    }
    Ok(JsValue::undefined())
}

fn utf8_decode(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let bytes = match args.first() {
        Some(value) => bytes_of(value, context)?.unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(JsString::from(String::from_utf8_lossy(&bytes).as_ref()).into())
}

// child_process

const BAD_ARGS: &str = "child_process: args must be an array of strings";

fn process_args(value: Option<&JsValue>, context: &mut Context) -> JsResult<Option<Vec<String>>> {
    let Some(value) = value.filter(|value| !value.is_null() && !value.is_undefined()) else {
        return Ok(Some(Vec::new()));
    };
    let Some(array) = value.as_object().filter(|object| object.is_array()) else {
        return Ok(None);
    };
    let length = array.get(js_string!("length"), context)?.to_u32(context)?;
    let mut args = Vec::with_capacity(length as usize);
    for index in 0..length {
        let Some(text) = array.get(index, context)?.as_string() else {
            return Ok(None);
        };
        args.push(text.to_std_string_escaped());
    }
    Ok(Some(args))
}

/// Where a program runs: the script's folder, against which a relative
/// path with a `/` resolves.
fn process_request(
    program: String,
    args: Vec<String>,
    context: &Context,
) -> JsResult<ProcessRequest> {
    let cwd = host(context)?
        .borrow()
        .script
        .as_deref()
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let program = match &cwd {
        Some(cwd) if program.contains('/') && Path::new(&program).is_relative() => {
            normalize(&cwd.join(&program)).display().to_string()
        }
        _ => program,
    };
    Ok(ProcessRequest { program, args, cwd })
}

fn cp_supported(_: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(platform(context)?.has_processes().into())
}

fn cp_spawn(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if !allowed(context, Permission::AppLaunch)? {
        return Err(crate::script_error(&Permission::AppLaunch.deny_message()).into());
    }
    let Some(list) = process_args(args.get(1), context)? else {
        return Err(crate::script_error(BAD_ARGS).into());
    };
    let path = text_arg(args, 0);
    let request = process_request(path.clone(), list, context)?;
    let child = platform(context)?
        .spawn_process(request)
        .map_err(|error| crate::script_error(&format!("child_process.spawn: {path}: {error}")))?;
    let mut state = host(context)?.borrow_mut();
    let id = state.runtime.next_id();
    state.runtime.children.insert(id, child);
    Ok((id as f64).into())
}

fn child_id(args: &[JsValue]) -> u64 {
    args.first()
        .and_then(JsValue::as_number)
        .filter(|id| *id >= 1.0)
        .map_or(0, |id| id as u64)
}

fn cp_pid(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let state = host(context)?.borrow();
    let pid = state
        .runtime
        .children
        .get(&child_id(args))
        .map_or(-1, |child| child.pid());
    Ok((pid as f64).into())
}

fn cp_exit_code(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let mut state = host(context)?.borrow_mut();
    let code = state
        .runtime
        .children
        .get_mut(&child_id(args))
        .and_then(|child| child.exit_code());
    Ok(code.map_or(JsValue::null(), JsValue::from))
}

fn cp_kill(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let mut state = host(context)?.borrow_mut();
    let killed = state
        .runtime
        .children
        .get_mut(&child_id(args))
        .is_some_and(|child| child.pid() > 0 && child.kill());
    Ok(killed.into())
}

fn exec_value(result: Result<ExecOutput, String>) -> Value {
    match result {
        Ok(output) => Value::object([
            ("exitCode", Value::Number(f64::from(output.exit_code))),
            (
                "output",
                Value::String(String::from_utf8_lossy(&output.output).into_owned()),
            ),
        ]),
        Err(error) => Value::error(error),
    }
}

fn cp_exec(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = function_arg(args, 2) else {
        return Ok(JsValue::undefined());
    };
    if !allowed(context, Permission::AppLaunch)? {
        return reply_now(
            &callback,
            Value::error(Permission::AppLaunch.deny_message()),
            context,
        );
    }
    let Some(list) = process_args(args.get(1), context)? else {
        return reply_now(&callback, Value::error(BAD_ARGS), context);
    };
    let request = process_request(text_arg(args, 0), list, context)?;
    let (completer, platform) = {
        let mut state = host(context)?.borrow_mut();
        (state.runtime.begin(callback), state.platform.clone())
    };
    let id = completer.id();
    let abort = platform.exec(
        request,
        Box::new(move |result| completer.finish(exec_value(result))),
    );
    if let Some(abort) = abort {
        host(context)?.borrow_mut().runtime.on_abort(id, abort);
    }
    Ok(JsValue::undefined())
}

// HTTPServer

const SERVER_METHODS: [(&str, &str); 6] = [
    ("onGet", "GET"),
    ("onPost", "POST"),
    ("onPut", "PUT"),
    ("onDelete", "DELETE"),
    ("onPatch", "PATCH"),
    ("onOptions", "OPTIONS"),
];

fn server_id(args: &[JsValue]) -> u64 {
    child_id(args)
}

fn server_create(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let options = args.first().cloned().unwrap_or_default();
    let mut serve = ServeOptions {
        host: "localhost".into(),
        ..ServeOptions::default()
    };
    let mut bad_port = None;
    if let Some(port) = field(&options, "port", context)?.as_number() {
        let port = port.trunc();
        if (0.0..=65535.0).contains(&port) {
            serve.port = port as u16;
        } else {
            bad_port = Some(format!("Port {port} is already in use"));
        }
    }
    if let Some(name) = field(&options, "host", context)?.as_string() {
        serve.host = name.to_std_string_escaped();
    }
    let root = field(&options, "staticFilePath", context)?
        .as_string()
        .map(|text| text.to_std_string_escaped())
        .unwrap_or_default();
    let headers = field(&options, "defaultHeaders", context)?;
    if headers.is_object() {
        serve.default_headers = header_pairs(&headers, context)?;
    }
    let mut handlers = HashMap::new();
    for (key, method) in SERVER_METHODS {
        if let Some(handler) = field(&options, key, context)?
            .as_object()
            .and_then(|object| JsFunction::from_object(object.clone()))
        {
            handlers.insert(method.to_owned(), handler);
        }
    }
    let serve_allowed = allowed(context, Permission::NetServe)?;
    if !root.is_empty() && allowed(context, Permission::FsRead)? {
        let current = PathBuf::from(platform(context)?.current_path());
        let root = Path::new(&root);
        serve.static_root = Some(if root.is_absolute() {
            root.to_path_buf()
        } else {
            normalize(&current.join(root))
        });
    }
    let mut state = host(context)?.borrow_mut();
    let id = state.runtime.next_id();
    state.runtime.servers.insert(
        id,
        ServerEntry {
            options: serve,
            handlers,
            files: Vec::new(),
            error: match (&bad_port, serve_allowed) {
                (_, false) => Permission::NetServe.deny_message(),
                (Some(error), true) => error.clone(),
                (None, true) => String::new(),
            },
            allowed: serve_allowed && bad_port.is_none(),
            running: None,
            next_request: 0,
        },
    );
    Ok((id as f64).into())
}

fn server_start(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = server_id(args);
    let (options, sender, platform) = {
        let state = host(context)?.borrow();
        let Some(entry) = state.runtime.servers.get(&id) else {
            return Ok(0.into());
        };
        if !entry.allowed {
            return Ok(0.into());
        }
        if let Some(server) = &entry.running {
            return Ok(server.port().into());
        }
        (
            entry.options.clone(),
            state.runtime.sender(),
            state.platform.clone(),
        )
    };
    let handler: crate::platform::Handler = Box::new(move |request, respond| {
        let task: crate::runtime::Task =
            Box::new(move |context: &mut Context| dispatch(context, id, request, respond));
        // After the run has ended the task, and with it `respond`, is
        // dropped, which the host treats as the server closing.
        let _ = sender.send(task);
    });
    let started = platform.serve(options, handler);
    let mut state = host(context)?.borrow_mut();
    let Some(entry) = state.runtime.servers.get_mut(&id) else {
        return Ok(0.into());
    };
    match started {
        Ok(server) => {
            for (path, content, kind) in &entry.files {
                server.add_virtual_file(path, content.clone(), kind);
            }
            let port = server.port();
            entry.error.clear();
            entry.running = Some(server);
            Ok(port.into())
        }
        Err(error) => {
            entry.error = error;
            Ok(0.into())
        }
    }
}

fn server_stop(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = server_id(args);
    let mut state = host(context)?.borrow_mut();
    let runtime = &mut state.runtime;
    if let Some(mut server) = runtime
        .servers
        .get_mut(&id)
        .and_then(|entry| entry.running.take())
    {
        server.stop();
    }
    let waiting: Vec<u64> = runtime
        .responders
        .iter()
        .filter(|(_, (server, _))| *server == id)
        .map(|(key, _)| *key)
        .collect();
    for key in waiting {
        if let Some((_, respond)) = runtime.responders.remove(&key) {
            respond(None);
        }
    }
    Ok(JsValue::undefined())
}

fn server_add_file(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = server_id(args);
    let path = text_arg(args, 1);
    let content = text_arg(args, 2).into_bytes();
    let kind = text_arg(args, 3);
    let mut state = host(context)?.borrow_mut();
    let Some(entry) = state.runtime.servers.get_mut(&id) else {
        return Ok(false.into());
    };
    if let Some(server) = &entry.running {
        server.add_virtual_file(&path, content.clone(), &kind);
    }
    entry.files.retain(|(existing, ..)| *existing != path);
    entry.files.push((path, content, kind));
    Ok(true.into())
}

fn server_port(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let state = host(context)?.borrow();
    let port = state
        .runtime
        .servers
        .get(&server_id(args))
        .and_then(|entry| entry.running.as_ref())
        .map_or(0, |server| server.port());
    Ok(port.into())
}

fn server_error(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let state = host(context)?.borrow();
    let error = state
        .runtime
        .servers
        .get(&server_id(args))
        .map(|entry| entry.error.clone())
        .unwrap_or_default();
    Ok(JsString::from(error).into())
}

fn text_response(status: u16, text: &str) -> ServerResponse {
    ServerResponse {
        status,
        content_type: Some("text/plain".into()),
        headers: Vec::new(),
        body: text.as_bytes().to_vec(),
    }
}

/// Hands a request to the script's handler, or answers 404 without one.
fn dispatch(
    context: &mut Context,
    server: u64,
    request: ServerRequest,
    respond: crate::platform::Respond,
) -> JsResult<()> {
    let (handler, request_id) = {
        let mut state = host(context)?.borrow_mut();
        let Some(entry) = state
            .runtime
            .servers
            .get_mut(&server)
            .filter(|entry| entry.running.is_some())
        else {
            respond(None);
            return Ok(());
        };
        let Some(handler) = entry.handlers.get(&request.method).cloned() else {
            respond(Some(text_response(404, "Not Found")));
            return Ok(());
        };
        let request_id = entry.next_request;
        entry.next_request += 1;
        (handler, request_id)
    };
    let request_value = Value::object([
        ("path", Value::String(request.path)),
        ("method", Value::String(request.method)),
        ("body", Value::Bytes(request.body)),
        ("id", Value::Number(request_id as f64)),
        ("headers", pairs_value(&request.headers)),
        ("query", pairs_value(&request.query)),
    ])
    .to_js(context)?;
    let responder = {
        let mut state = host(context)?.borrow_mut();
        let responder = state.runtime.next_id();
        state
            .runtime
            .responders
            .insert(responder, (server, respond));
        responder
    };
    let call = context
        .global_object()
        .get(js_string!("__serverCall"), context)?;
    if let Some(call) = call.as_callable() {
        call.call(
            &JsValue::undefined(),
            &[handler.into(), request_value, (responder as f64).into()],
            context,
        )?;
    }
    Ok(())
}

fn stringify(value: &JsValue, context: &mut Context) -> JsResult<String> {
    let json = context.global_object().get(js_string!("JSON"), context)?;
    let stringify = field(&json, "stringify", context)?;
    let Some(stringify) = stringify.as_callable() else {
        return Ok(String::new());
    };
    let text = stringify.call(&json, std::slice::from_ref(value), context)?;
    Ok(if text.is_undefined() {
        String::new()
    } else {
        text.to_string(context)?.to_std_string_escaped()
    })
}

/// Turns a handler's result into a response, as LibreSprite maps it.
fn response_of(value: &JsValue, context: &mut Context) -> JsResult<ServerResponse> {
    let mut response = ServerResponse {
        status: 200,
        ..ServerResponse::default()
    };
    if value.is_null() {
        response.status = 204;
        return Ok(response);
    }
    if let Some(status) = value.as_number() {
        response.status = status as u16;
        return Ok(response);
    }
    if value.is_undefined() || value.is_boolean() {
        return Ok(response);
    }
    if let Some(text) = value.as_string() {
        return Ok(text_response(200, &text.to_std_string_escaped()));
    }
    if let Some(bytes) = bytes_of(value, context)? {
        response.content_type = Some("application/octet-stream".into());
        response.body = bytes;
        return Ok(response);
    }
    let Some(object) = value.as_object() else {
        return Ok(response);
    };
    if !object.has_own_property(js_string!("body"), context)? {
        response.content_type = Some("application/json".into());
        response.body = stringify(value, context)?.into_bytes();
        return Ok(response);
    }
    if let Some(status) = field(value, "status", context)?.as_number() {
        response.status = status as u16;
    }
    let headers = field(value, "headers", context)?;
    let mut content_type = None;
    if headers.is_object() {
        for (name, header) in header_pairs(&headers, context)? {
            if name.eq_ignore_ascii_case("content-type") {
                content_type = Some(header);
            } else {
                response.headers.push((name, header));
            }
        }
    }
    let body = field(value, "body", context)?;
    let (default_type, bytes) = if let Some(text) = body.as_string() {
        ("text/plain", text.to_std_string_escaped().into_bytes())
    } else if let Some(bytes) = bytes_of(&body, context)? {
        ("application/octet-stream", bytes)
    } else {
        ("application/json", stringify(&body, context)?.into_bytes())
    };
    response.content_type = Some(content_type.unwrap_or_else(|| default_type.into()));
    response.body = bytes;
    Ok(response)
}

fn server_respond(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = child_id(args);
    let Some((_, respond)) = host(context)?.borrow_mut().runtime.responders.remove(&id) else {
        return Ok(JsValue::undefined());
    };
    let error = args.get(2).filter(|value| !value.is_undefined());
    let response = match error {
        Some(error) => text_response(500, &error.to_string(context)?.to_std_string_escaped()),
        None => match response_of(&args.get(1).cloned().unwrap_or_default(), context) {
            Ok(response) => response,
            Err(error) => text_response(500, &error.to_string()),
        },
    };
    respond(Some(response));
    Ok(JsValue::undefined())
}

// storage.fetch and events

/// `__storageFetch(url, key, domain, pairs, callback)`: the native half of
/// `storage.fetch`. A `POST` pair gives the body and makes it a POST.
fn storage_fetch(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(callback) = function_arg(args, 4) else {
        return Ok(JsValue::undefined());
    };
    if !allowed(context, Permission::NetFetch)? {
        print(context, &Permission::NetFetch.deny_message());
        return Ok(false.into());
    }
    let key = text_arg(args, 1);
    let domain = text_arg(args, 2);
    host(context)?.borrow_mut().storage.set(
        crate::storage::StorageValue::String(String::new()),
        key,
        &domain,
    );
    let pairs = process_args(args.get(3), context)?.unwrap_or_default();
    let mut request = FetchRequest {
        url: text_arg(args, 0),
        method: "GET".into(),
        ..FetchRequest::default()
    };
    for pair in pairs.chunks_exact(2) {
        if pair[0] == "POST" {
            request.body = Some(pair[1].clone().into_bytes());
            request.method = "POST".into();
        } else {
            request.headers.push((pair[0].clone(), pair[1].clone()));
        }
    }
    let has = |name: &str, headers: &[(String, String)]| {
        headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    };
    if !has("user-agent", &request.headers) {
        request
            .headers
            .push(("User-Agent".into(), USER_AGENT.into()));
    }
    if request.body.is_some() && !has("content-type", &request.headers) {
        request
            .headers
            .push(("Content-Type".into(), "application/json".into()));
    }
    start_fetch(context, callback, request, fetch_value)?;
    Ok(true.into())
}

/// `__dispatchEvent(name)`: delivers an event to the script's handler,
/// printing what it throws.
fn dispatch_named_event(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let name = text_arg(args, 0);
    let symbol = host(context)?.borrow().event_handler_sym.clone();
    if let Err(error) = crate::dispatch_event(context, &symbol, &[crate::EventArg::Str(&name)]) {
        crate::runtime::report(context, &error);
    }
    Ok(JsValue::undefined())
}

// app, LS and console

fn launch(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if !allowed(context, Permission::AppLaunch)? {
        print(context, &Permission::AppLaunch.deny_message());
        return Ok(false.into());
    }
    let target = text_arg(args, 0);
    Ok(platform(context)?.launch(&target).into())
}

fn console_assert(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if args.first().and_then(JsValue::as_boolean) != Some(true) {
        let message = text_arg(args, 1);
        print(context, &message);
    }
    Ok(JsValue::undefined())
}

/// The JavaScript side of the host APIs, after LibreSprite's boot scripts.
const SHIM: &str = r#"
globalThis.fs = {
  readFile(path, options) {
    return new Promise((ok, nok) => __fsReadFile(path, options || {}, (r) => {
      if (typeof r === "string" || r instanceof Uint8Array) ok(r);
      else nok(new Error((r && r.error) || "Failed to read file"));
    }));
  },
  stat(path) {
    return new Promise((ok, nok) => __fsStat(path, (r) => {
      if (r && !r.error) ok(r); else nok(new Error((r && r.error) || "Failed to stat path"));
    }));
  },
  writeFile(path, content, options) {
    return new Promise((ok, nok) => __fsWriteFile(path, content || "", options || {}, (r) => {
      if (r && !r.error) ok(r.bytesWritten || 0);
      else nok(new Error((r && r.error) || "Failed to write file"));
    }));
  },
  copyFile(src, dst, append) {
    return new Promise((ok, nok) => __fsCopyFile(src, dst, !!append, (r) => {
      if (r && !r.error) ok(r.bytesCopied || 0);
      else nok(new Error((r && r.error) || "Failed to copy file"));
    }));
  },
  listDir(path) {
    return new Promise((ok, nok) => __fsListDir(path, (r) => {
      if (r && !r.error) ok(r.entries || []);
      else nok(new Error((r && r.error) || "Failed to list directory"));
    }));
  },
  deleteFile(path) {
    return new Promise((ok, nok) => __fsDeleteFile(path, (r) => {
      if (r && !r.error) ok(r); else nok(new Error((r && r.error) || "Failed to delete path"));
    }));
  },
  shareFile(path) { return __fsShareFile(path); },
  getCurrentPath() { return __fsGetCurrentPath(); },
  getExecutablePath() { return __fsGetExecutablePath(); },
  getCachePath() { return __fsGetCachePath(); },
};

globalThis.Headers = class Headers {
  constructor(init = {}) {
    this._map = new Map();
    if (init instanceof Headers) init._map.forEach((v, k) => this._map.set(k, v));
    else if (init && typeof init === "object")
      for (const [k, v] of Object.entries(init)) this._map.set(String(k).toLowerCase(), v);
  }
  get(name) { return this._map.get(String(name).toLowerCase()); }
  set(name, value) { this._map.set(String(name).toLowerCase(), value); }
  has(name) { return this._map.has(String(name).toLowerCase()); }
  delete(name) { return this._map.delete(String(name).toLowerCase()); }
  forEach(cb) { this._map.forEach((v, k) => cb(v, k)); }
};

globalThis.fetch = function(url, opts = {}) {
  return new Promise((ok, nok) => __fetchCB(url, opts, (r) => {
    if (!r || r.error) { nok(new Error((r && r.reason) || "Request failed")); return; }
    let used = false;
    const take = () => {
      if (used) return Promise.reject(new TypeError("Body has already been consumed"));
      used = true;
      return Promise.resolve(r.body);
    };
    ok({
      ok: r.status >= 200 && r.status <= 299,
      status: r.status,
      statusText: r.reason || "",
      headers: new Headers(r.headers || {}),
      url,
      text() { return take().then((b) => __utf8decode(b)); },
      json() {
        return take().then((b) => {
          try { return JSON.parse(__utf8decode(b)); }
          catch (e) { throw new Error("Failed to parse JSON: " + e.message); }
        });
      },
      arrayBuffer() { return take(); },
    });
  }));
};

globalThis.child_process = {
  spawn(path, args) {
    if (!__cpSupported()) throw new Error("child_process is not supported on this platform");
    return new Process(__cpSpawn(path, args || []));
  },
  exec(path, args) {
    if (!__cpSupported())
      return Promise.reject(new Error("child_process is not supported on this platform"));
    return new Promise((ok, nok) => __cpExec(path, args || [], (r) => {
      if (r && !r.error) ok({ exitCode: r.exitCode, output: r.output });
      else nok(new Error((r && r.error) || "child_process.exec failed"));
    }));
  },
};
if (__cpSupported()) {
  globalThis.Process = class Process {
    constructor(handle) { Object.defineProperty(this, "__handle", { value: handle || 0 }); }
    get pid() { return __cpPid(this.__handle); }
    get exitCode() { return __cpExitCode(this.__handle); }
    kill() { return __cpKill(this.__handle); }
  };
}

globalThis.HTTPServer = class HTTPServer {
  constructor(opts) {
    Object.defineProperty(this, "__id", { value: __serverCreate(opts && typeof opts === "object" ? opts : {}) });
  }
  start() { return __serverStart(this.__id); }
  stop() { __serverStop(this.__id); }
  addVirtualFile(path, content, contentType) {
    return __serverAddFile(this.__id, path, content, contentType);
  }
  get port() { return __serverPort(this.__id); }
  get error() { return __serverError(this.__id); }
};
globalThis.__serverCall = async function(handler, req, responder) {
  try { __serverRespond(responder, await handler(req)); }
  catch (ex) { __serverRespond(responder, undefined, String(ex) + "\n" + ((ex && ex.stack) || "")); }
};

storage.fetch = function(url, key, domain, ...pairs) {
  if (arguments.length < 2) return undefined;
  const k = String(key);
  const d = domain === undefined || domain === null ? "" : String(domain);
  __storageFetch(String(url), k, d, pairs.map(String), (r) => {
    const failed = !r || r.error;
    storage.set(failed ? "" : __utf8decode(r.body), k, d);
    storage.set(failed ? 0 : r.status, k + "_status", d);
    __dispatchEvent(k + "_fetch");
  });
  return undefined;
};

app.yield = function() { return new Promise((resolve) => setTimeout(resolve, 0)); };
"#;

pub(crate) fn install(context: &mut Context, version: &str) -> JsResult<()> {
    let functions: [(
        &str,
        boa_engine::native_function::NativeFunctionPointer,
        usize,
    ); 27] = [
        ("__fsReadFile", fs_read_file, 3),
        ("__fsWriteFile", fs_write_file, 4),
        ("__fsStat", fs_stat, 2),
        ("__fsListDir", fs_list_dir, 2),
        ("__fsCopyFile", fs_copy_file, 4),
        ("__fsDeleteFile", fs_delete_file, 2),
        ("__fsShareFile", fs_share_file, 1),
        ("__fsGetCurrentPath", fs_current_path, 0),
        ("__fsGetExecutablePath", fs_executable_path, 0),
        ("__fsGetCachePath", fs_cache_path, 0),
        ("__fetchCB", fetch, 3),
        ("__utf8decode", utf8_decode, 1),
        ("__cpSupported", cp_supported, 0),
        ("__cpSpawn", cp_spawn, 2),
        ("__cpExec", cp_exec, 3),
        ("__cpPid", cp_pid, 1),
        ("__cpExitCode", cp_exit_code, 1),
        ("__cpKill", cp_kill, 1),
        ("__serverCreate", server_create, 1),
        ("__serverStart", server_start, 1),
        ("__serverStop", server_stop, 1),
        ("__serverAddFile", server_add_file, 4),
        ("__serverPort", server_port, 1),
        ("__serverError", server_error, 1),
        ("__serverRespond", server_respond, 3),
        ("__storageFetch", storage_fetch, 5),
        ("__dispatchEvent", dispatch_named_event, 1),
    ];
    for (name, function, length) in functions {
        context.register_global_callable(
            JsString::from(name),
            length,
            NativeFunction::from_fn_ptr(function),
        )?;
    }
    let app = context.global_object().get(js_string!("app"), context)?;
    if let Some(app) = app.as_object() {
        let launch = boa_engine::object::FunctionObjectBuilder::new(
            context.realm(),
            NativeFunction::from_fn_ptr(launch),
        )
        .name(js_string!("launch"))
        .length(1)
        .build();
        app.set(js_string!("launch"), launch, false, context)?;
    }
    let console = context
        .global_object()
        .get(js_string!("console"), context)?;
    if let Some(console) = console.as_object() {
        let log = console.get(js_string!("log"), context)?;
        console.set(js_string!("verbose"), log, false, context)?;
        let assert = boa_engine::object::FunctionObjectBuilder::new(
            context.realm(),
            NativeFunction::from_fn_ptr(console_assert),
        )
        .name(js_string!("assert"))
        .length(2)
        .build();
        console.set(js_string!("assert"), assert, false, context)?;
    }
    let ls = boa_engine::object::ObjectInitializer::new(context)
        .property(
            js_string!("version"),
            JsString::from(version),
            Attribute::all(),
        )
        .property(
            js_string!("package"),
            js_string!("Pixelee Studio"),
            Attribute::all(),
        )
        .build();
    context.register_global_property(js_string!("LS"), ls, Attribute::all())?;
    context.eval(Source::from_bytes(SHIM))?;
    Ok(())
}
