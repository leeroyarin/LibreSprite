// SPDX-License-Identifier: GPL-2.0-only

//! The desktop [`Platform`]: threads, `fetch` through the system `curl`
//! program, processes, a small HTTP/1.1 server and the system opener.

use pixelee_scripting::{
    Abort, Child, ExecOutput, FetchRequest, FetchResponse, Handler, Platform, ProcessRequest,
    Reply, Respond, ServeOptions, Server, ServerRequest, ServerResponse,
};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The most output `child_process.exec` collects, as in LibreSprite.
const MAX_OUTPUT: usize = 1024 * 1024;
const OUTPUT_LIMIT: &str = "Output exceeds 1 MiB; the process was terminated";
/// How long a server waits for a client to send its request.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_HEADER: usize = 64 * 1024;
const MAX_BODY: usize = 64 * 1024 * 1024;

pub struct NativePlatform {
    storage: Option<PathBuf>,
}

impl NativePlatform {
    /// A platform whose `storage.save` folder is `storage` in the profile.
    pub fn new() -> Self {
        Self {
            storage: pixelee_ui::user_dir::profile_dir().map(|profile| profile.join("storage")),
        }
    }

    #[cfg(test)]
    pub fn with_storage(storage: Option<PathBuf>) -> Self {
        Self { storage }
    }
}

impl Default for NativePlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for NativePlatform {
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        thread::spawn(job);
    }

    fn fetch(&self, request: FetchRequest, reply: Reply<FetchResponse>) -> Option<Abort> {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let worker = slot.clone();
        thread::spawn(move || reply(curl_fetch(request, &worker)));
        Some(Box::new(move || lock(&slot).abort()))
    }

    fn exec(&self, request: ProcessRequest, reply: Reply<ExecOutput>) -> Option<Abort> {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let worker = slot.clone();
        thread::spawn(move || reply(exec(request, &worker)));
        Some(Box::new(move || lock(&slot).abort()))
    }

    fn spawn_process(&self, request: ProcessRequest) -> Result<Box<dyn Child>, String> {
        let child = command(&request.program, &request.args, request.cwd.as_deref())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        Ok(Box::new(NativeChild(child)))
    }

    fn has_processes(&self) -> bool {
        true
    }

    fn serve(&self, options: ServeOptions, handler: Handler) -> Result<Box<dyn Server>, String> {
        NativeServer::start(options, handler).map(|server| Box::new(server) as Box<dyn Server>)
    }

    fn launch(&self, target: &str) -> bool {
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("rundll32", &["url.dll,FileProtocolHandler"])
        } else if cfg!(target_os = "macos") {
            ("open", &[])
        } else {
            ("xdg-open", &[])
        };
        let mut args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        args.push(target.to_string());
        command(program, &args, None)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }

    fn executable_path(&self) -> String {
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    }

    fn storage_dir(&self) -> Option<PathBuf> {
        self.storage.clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A program run without a console window.
fn command(program: &str, args: &[String], cwd: Option<&Path>) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// A running helper process that an abort ends.
#[derive(Default)]
struct Slot {
    child: Option<std::process::Child>,
    aborted: bool,
}

impl Slot {
    fn abort(&mut self) {
        self.aborted = true;
        if let Some(child) = &mut self.child {
            let _ = child.kill();
        }
    }
}

/// Keeps `child` where an abort can end it, ending it at once if the
/// abort came first. False when it was aborted.
fn hold(slot: &Mutex<Slot>, mut child: std::process::Child) -> bool {
    let mut slot = lock(slot);
    if slot.aborted {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    slot.child = Some(child);
    true
}

/// Waits for the held process to end, without blocking an abort.
fn wait(slot: &Mutex<Slot>) -> Option<std::process::ExitStatus> {
    loop {
        {
            let mut slot = lock(slot);
            let child = slot.child.as_mut()?;
            match child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {}
                Err(_) => return None,
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn kill(slot: &Mutex<Slot>) {
    if let Some(child) = &mut lock(slot).child {
        let _ = child.kill();
    }
}

// child_process

fn exec(request: ProcessRequest, slot: &Mutex<Slot>) -> Result<ExecOutput, String> {
    let failed =
        |error: std::io::Error| format!("child_process.exec: {}: {error}", request.program);
    let (mut reader, writer) = std::io::pipe().map_err(failed)?;
    let child = {
        // The command holds the writing ends until it is dropped, so the
        // read below ends when the process does.
        let mut command = command(&request.program, &request.args, request.cwd.as_deref());
        command
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(failed)?)
            .stderr(writer);
        command.spawn().map_err(failed)?
    };
    if !hold(slot, child) {
        return Err("child_process.exec: cancelled".into());
    }
    let mut output = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                output.extend_from_slice(&buffer[..count]);
                if output.len() > MAX_OUTPUT {
                    kill(slot);
                    let _ = wait(slot);
                    return Err(OUTPUT_LIMIT.into());
                }
            }
        }
    }
    let status = wait(slot).ok_or_else(|| "child_process.exec: cancelled".to_string())?;
    Ok(ExecOutput {
        exit_code: status.code().unwrap_or(-1),
        output,
    })
}

struct NativeChild(std::process::Child);

impl Child for NativeChild {
    fn pid(&self) -> i64 {
        i64::from(self.0.id())
    }

    fn exit_code(&mut self) -> Option<i32> {
        self.0
            .try_wait()
            .ok()
            .flatten()
            .map(|status| status.code().unwrap_or(-1))
    }

    fn kill(&mut self) -> bool {
        self.exit_code().is_none() && self.0.kill().is_ok()
    }
}

// fetch

/// The arguments for one request. The response body goes to `body_file`,
/// the headers to standard output and the request body comes from
/// standard input.
fn curl_args(
    request: &FetchRequest,
    method: &str,
    body_file: &Path,
    sends_body: bool,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "-q",
        "-sS",
        "-g",
        "--http1.1",
        "--proto",
        "=http,https",
        "--connect-timeout",
        "300",
        "-X",
        method,
        "-D",
        "-",
        "-o",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    args.push(body_file.display().to_string());
    if sends_body {
        args.extend(["--data-binary".into(), "@-".into()]);
    }
    let mut expect = false;
    for (name, value) in &request.headers {
        expect |= name.eq_ignore_ascii_case("expect");
        args.push("-H".into());
        // `Name;` is how curl sends an empty header.
        args.push(if value.is_empty() {
            format!("{name};")
        } else {
            format!("{name}: {value}")
        });
    }
    if !expect {
        args.extend(["-H".into(), "Expect:".into()]);
    }
    args.extend(["--url".into(), request.url.clone()]);
    args
}

/// LibreSprite's error text for a curl exit code.
fn curl_error(code: Option<i32>) -> &'static str {
    match code {
        Some(5 | 97) => "Proxy connection failed",
        Some(6 | 7) => "Could not establish connection",
        Some(28) => "Connection timed out",
        Some(35) => "SSL connection failed",
        Some(42) => "Connection handling canceled",
        Some(51 | 60) => "SSL server verification failed",
        Some(52) => "Connection closed by server",
        Some(55) => "Failed to write connection",
        Some(56) => "Failed to read connection",
        Some(58 | 77) => "SSL certificate loading failed",
        _ => "Unknown",
    }
}

fn curl_fetch(request: FetchRequest, slot: &Mutex<Slot>) -> Result<FetchResponse, String> {
    // LibreSprite sends only these methods, and anything else as GET.
    let method = match request.method.as_str() {
        "POST" | "PUT" | "DELETE" => request.method.as_str(),
        _ => "GET",
    };
    let body = match method {
        "POST" | "PUT" => Some(request.body.clone().unwrap_or_default()),
        "DELETE" => request.body.clone().filter(|body| !body.is_empty()),
        _ => None,
    };
    let body_file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    let args = curl_args(&request, method, body_file.path(), body.is_some());
    let mut child = command("curl", &args, None)
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("fetch needs the curl program: {error}"))?;
    let stdin = child.stdin.take();
    let mut stdout = child.stdout.take().expect("piped");
    if !hold(slot, child) {
        return Err(curl_error(Some(42)).into());
    }
    let writer = stdin.zip(body).map(|(mut stdin, body)| {
        thread::spawn(move || {
            let _ = stdin.write_all(&body);
        })
    });
    let mut headers = Vec::new();
    let _ = stdout.read_to_end(&mut headers);
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let status = wait(slot);
    if lock(slot).aborted {
        return Err(curl_error(Some(42)).into());
    }
    match status {
        Some(status) if status.success() => {}
        Some(status) => return Err(curl_error(status.code()).into()),
        None => return Err(curl_error(None).into()),
    }
    let mut response = parse_head(&headers).ok_or_else(|| curl_error(None).to_string())?;
    response.body = std::fs::read(body_file.path()).map_err(|error| error.to_string())?;
    Ok(response)
}

/// The status and headers of the last response in curl's header dump;
/// earlier ones are interim responses such as `100 Continue`.
fn parse_head(dump: &[u8]) -> Option<FetchResponse> {
    let text = String::from_utf8_lossy(dump);
    let block = text
        .split("\r\n\r\n")
        .filter(|block| block.starts_with("HTTP/"))
        .last()?;
    let mut lines = block.split("\r\n");
    let status_line = lines.next()?;
    let mut parts = status_line.splitn(3, ' ');
    parts.next()?;
    let status = parts.next()?.parse().ok()?;
    let reason = parts.next().unwrap_or_default().to_string();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect();
    Some(FetchResponse {
        status,
        reason,
        headers,
        body: Vec::new(),
    })
}

// HTTPServer

/// The ports this process's servers listen on: one server to a port.
static PORTS: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());

type Files = Arc<RwLock<HashMap<String, (Vec<u8>, String)>>>;

struct Shared {
    handler: Handler,
    files: Files,
    static_root: Option<PathBuf>,
    default_headers: Vec<(String, String)>,
    running: AtomicBool,
}

struct NativeServer {
    port: u16,
    shared: Arc<Shared>,
    /// Where to connect to wake the accept loop.
    wake: SocketAddr,
    thread: Option<JoinHandle<()>>,
}

fn bind_address(host: &str, port: u16) -> Option<SocketAddr> {
    if host.eq_ignore_ascii_case("localhost") {
        return Some(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port));
    }
    (host, port).to_socket_addrs().ok()?.next()
}

impl NativeServer {
    fn start(options: ServeOptions, handler: Handler) -> Result<Self, String> {
        let taken = |port: u16| format!("Port {port} is already in use");
        let mut ports = lock(&PORTS);
        let listener = if options.port == 0 {
            (9000..=9099)
                .filter(|port| !ports.contains(port))
                .find_map(|port| TcpListener::bind(bind_address(&options.host, port)?).ok())
                .ok_or("No free port found in range 9000-9099")?
        } else if ports.contains(&options.port) {
            return Err(taken(options.port));
        } else {
            bind_address(&options.host, options.port)
                .and_then(|address| TcpListener::bind(address).ok())
                .ok_or_else(|| taken(options.port))?
        };
        let local = listener.local_addr().map_err(|error| error.to_string())?;
        let port = local.port();
        ports.insert(port);
        drop(ports);
        let wake = match local.ip() {
            IpAddr::V4(ip) if ip.is_unspecified() => {
                SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)
            }
            IpAddr::V6(ip) if ip.is_unspecified() => {
                SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port)
            }
            _ => local,
        };
        let shared = Arc::new(Shared {
            handler,
            files: Files::default(),
            static_root: options.static_root,
            default_headers: options.default_headers,
            running: AtomicBool::new(true),
        });
        let accepting = shared.clone();
        let thread = thread::spawn(move || {
            for stream in listener.incoming() {
                if !accepting.running.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let shared = accepting.clone();
                thread::spawn(move || {
                    let _ = serve_client(stream, &shared);
                });
            }
        });
        Ok(Self {
            port,
            shared,
            wake,
            thread: Some(thread),
        })
    }
}

impl Server for NativeServer {
    fn port(&self) -> u16 {
        self.port
    }

    fn add_virtual_file(&self, path: &str, content: Vec<u8>, content_type: &str) {
        self.shared
            .files
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_string(), (content, content_type.to_string()));
    }

    fn stop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.shared.running.store(false, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.wake, Duration::from_secs(1));
        let _ = thread.join();
        lock(&PORTS).remove(&self.port);
    }
}

impl Drop for NativeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A request as read from the socket.
struct Incoming {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

enum ReadError {
    Closed,
    Status(u16),
}

impl From<std::io::Error> for ReadError {
    fn from(_: std::io::Error) -> Self {
        ReadError::Closed
    }
}

fn read_request(reader: &mut impl BufRead) -> Result<Incoming, ReadError> {
    let mut head = Vec::new();
    loop {
        let mut line = Vec::new();
        if (&mut *reader)
            .take(MAX_HEADER as u64 + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Err(ReadError::Closed);
        }
        if line == b"\r\n" || line == b"\n" {
            // Blank lines before a request are allowed.
            if head.is_empty() {
                continue;
            }
            break;
        }
        head.extend_from_slice(&line);
        if head.len() > MAX_HEADER {
            return Err(ReadError::Status(431));
        }
    }
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.lines();
    let mut request_line = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version)) = (
        request_line.next(),
        request_line.next(),
        request_line.next(),
    ) else {
        return Err(ReadError::Status(400));
    };
    if !version.starts_with("HTTP/1.") || method.is_empty() || !target.starts_with('/') {
        return Err(ReadError::Status(400));
    }
    let headers: Vec<(String, String)> = lines
        .filter(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let body =
        if header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) {
            read_chunked(reader)?
        } else {
            let length = match header("content-length") {
                Some(value) => value.parse::<usize>().map_err(|_| ReadError::Status(400))?,
                None => 0,
            };
            if length > MAX_BODY {
                return Err(ReadError::Status(413));
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body)?;
            body
        };
    Ok(Incoming {
        method: method.to_string(),
        target: target.to_string(),
        headers,
        body,
    })
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>, ReadError> {
    let mut body = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let size = line.trim().split(';').next().unwrap_or_default();
        let size = usize::from_str_radix(size, 16).map_err(|_| ReadError::Status(400))?;
        if body.len() + size > MAX_BODY {
            return Err(ReadError::Status(413));
        }
        if size == 0 {
            // Skip trailers up to the closing blank line.
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
                    return Ok(body);
                }
            }
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..])?;
        line.clear();
        reader.read_line(&mut line)?;
    }
}

fn serve_client(stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_read_timeout(Some(CLIENT_TIMEOUT))?;
    // One handle for both directions: on Windows a cloned socket handle is
    // inherited by processes spawned meanwhile, which keeps the
    // connection open after it is closed here.
    let mut reader = BufReader::new(&stream);
    let mut writer = &stream;
    let incoming = match read_request(&mut reader) {
        Ok(incoming) => incoming,
        Err(ReadError::Closed) => return Ok(()),
        Err(ReadError::Status(status)) => {
            let response = text(status, reason(status));
            return write_response(&mut writer, shared, &response, true);
        }
    };
    let head = incoming.method == "HEAD";
    let method = if head {
        "GET"
    } else {
        incoming.method.as_str()
    };
    let (path, query) = match incoming.target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (incoming.target.as_str(), ""),
    };
    let path = decode(path, false);
    if !matches!(
        method,
        "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "OPTIONS"
    ) {
        return write_response(&mut writer, shared, &text(400, "Bad Request"), head);
    }
    if method == "GET"
        && let Some(response) = serve_static(shared, &path)
    {
        return write_response(&mut writer, shared, &response, head);
    }
    let request = ServerRequest {
        method: method.to_string(),
        path,
        query: parse_query(query),
        headers: incoming.headers,
        body: incoming.body,
    };
    let (sender, receiver) = mpsc::sync_channel(1);
    let respond: Respond = Box::new(move |response| {
        let _ = sender.send(response);
    });
    (shared.handler)(request, respond);
    // No answer, or the server closing, ends the connection silently.
    match receiver.recv() {
        Ok(Some(response)) if shared.running.load(Ordering::SeqCst) => {
            write_response(&mut writer, shared, &response, head)
        }
        _ => Ok(()),
    }
}

/// A virtual file, or a file under the static folder with a known type.
fn serve_static(shared: &Shared, path: &str) -> Option<ServerResponse> {
    let path = if path == "/" { "/index.html" } else { path };
    if let Some((content, kind)) = shared
        .files
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(path)
    {
        return Some(ServerResponse {
            status: 200,
            content_type: Some(kind.clone()),
            headers: Vec::new(),
            body: content.clone(),
        });
    }
    let root = shared.static_root.as_ref()?;
    if path
        .split(['/', '\\'])
        .any(|segment| segment == ".." || segment.contains(':'))
    {
        return Some(text(403, "Forbidden"));
    }
    let name = path.rsplit('/').next().unwrap_or_default();
    let kind = mime(name.rfind('.').map_or("", |dot| &name[dot..]))?;
    let content = std::fs::read(root.join(path.trim_start_matches('/'))).ok()?;
    Some(ServerResponse {
        status: 200,
        content_type: Some(kind.into()),
        headers: Vec::new(),
        body: content,
    })
}

/// LibreSprite's static file types.
fn mime(extension: &str) -> Option<&'static str> {
    Some(match extension {
        ".html" => "text/html",
        ".css" => "text/css",
        ".js" => "application/javascript",
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".svg" => "image/svg+xml",
        ".json" => "application/json",
        ".txt" => "text/plain",
        ".pdf" => "application/pdf",
        ".zip" => "application/zip",
        ".mp3" => "audio/mpeg",
        ".mp4" => "video/mp4",
        _ => return None,
    })
}

fn text(status: u16, body: &str) -> ServerResponse {
    ServerResponse {
        status,
        content_type: Some("text/plain".into()),
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        418 => "I'm a teapot",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Unknown",
    }
}

/// Writes `response` after the server's default headers, which the
/// response's own headers replace.
fn write_response(
    writer: &mut impl Write,
    shared: &Shared,
    response: &ServerResponse,
    head: bool,
) -> std::io::Result<()> {
    let mut headers: Vec<(String, String)> = Vec::new();
    let reserved = |name: &str| {
        ["content-length", "connection", "transfer-encoding"]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
    };
    let mut set = |name: &str, value: &str| {
        if reserved(name) {
            return;
        }
        headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        headers.push((name.to_string(), value.to_string()));
    };
    for (name, value) in shared.default_headers.iter().chain(&response.headers) {
        set(name, value);
    }
    if let Some(kind) = &response.content_type {
        set("Content-Type", kind);
    }
    let status = response.status;
    let bodiless = status < 200 || status == 204 || status == 304;
    let mut out = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (name, value) in &headers {
        if !(bodiless && name.eq_ignore_ascii_case("content-type")) {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if !bodiless {
        out.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    }
    out.push_str("Connection: close\r\n\r\n");
    writer.write_all(out.as_bytes())?;
    if !head && !bodiless {
        writer.write_all(&response.body)?;
    }
    writer.flush()
}

/// Percent-decodes `text`; in a query, `+` is a space.
fn decode(text: &str, query: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|digit| (*digit as char).to_digit(16))
        };
        match byte {
            b'%' if hex(index + 1).is_some() && hex(index + 2).is_some() => {
                out.push((hex(index + 1).unwrap() * 16 + hex(index + 2).unwrap()) as u8);
                index += 3;
                continue;
            }
            b'+' if query => out.push(b' '),
            _ => out.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key, true), decode(value, true))
        })
        .collect()
}

#[cfg(test)]
mod tests;
