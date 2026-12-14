// SPDX-License-Identifier: GPL-2.0-only

//! What a script host provides beyond the document: threads, network
//! requests, processes, a web server and the system's file opener. Each
//! frontend implements [`Platform`] with what its platform allows; the
//! default methods report that a capability is missing.

use std::path::PathBuf;

/// A finished request: the result, or the error the script sees.
pub type Reply<T> = Box<dyn FnOnce(Result<T, String>) + Send>;

/// Stops work that is still running, such as a request or a process.
pub type Abort = Box<dyn FnOnce() + Send>;

/// A `fetch` request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FetchRequest {
    pub url: String,
    /// Upper case, such as `GET`.
    pub method: String,
    /// In the order the script gave them.
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

/// A `fetch` response, whatever its status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FetchResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// A program to run without a shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessRequest {
    pub program: String,
    pub args: Vec<String>,
    /// The script's folder, when it has one.
    pub cwd: Option<PathBuf>,
}

/// What `child_process.exec` gives back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExecOutput {
    pub exit_code: i32,
    /// Standard output and error, merged.
    pub output: Vec<u8>,
}

/// A process started with `child_process.spawn`.
pub trait Child: Send {
    fn pid(&self) -> i64;
    /// The exit code once the process has ended.
    fn exit_code(&mut self) -> Option<i32>;
    /// Asks the process to end; false when that failed.
    fn kill(&mut self) -> bool;
}

/// How an `HTTPServer` listens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServeOptions {
    pub host: String,
    /// 0 picks a free port from 9000 to 9099.
    pub port: u16,
    /// The folder static files come from, when reading files is allowed.
    pub static_root: Option<PathBuf>,
    pub default_headers: Vec<(String, String)>,
}

/// A request for the script's handler.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerRequest {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// The script's answer to a [`ServerRequest`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Sends the answer to a request; `None` when the server is closing.
pub type Respond = Box<dyn FnOnce(Option<ServerResponse>) + Send>;

/// Passes each request the server cannot answer itself to the script.
pub type Handler = Box<dyn Fn(ServerRequest, Respond) + Send + Sync>;

/// A running `HTTPServer`.
pub trait Server: Send {
    fn port(&self) -> u16;
    /// Serves `content` at exactly `path`.
    fn add_virtual_file(&self, path: &str, content: Vec<u8>, content_type: &str);
    /// Stops listening and answers waiting requests with `None`.
    fn stop(&mut self);
}

/// The host side of the scripting runtime.
pub trait Platform {
    /// Runs `job` away from the script thread. Hosts without threads run it
    /// at once.
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        job();
    }

    fn fetch(&self, request: FetchRequest, reply: Reply<FetchResponse>) -> Option<Abort> {
        let _ = request;
        reply(Err("fetch is not supported on this platform".into()));
        None
    }

    /// Runs a program to its end, collecting its output.
    fn exec(&self, request: ProcessRequest, reply: Reply<ExecOutput>) -> Option<Abort> {
        let _ = request;
        reply(Err(unsupported_processes()));
        None
    }

    /// Starts a program and leaves it running.
    fn spawn_process(&self, request: ProcessRequest) -> Result<Box<dyn Child>, String> {
        let _ = request;
        Err(unsupported_processes())
    }

    /// Whether this host can run programs at all.
    fn has_processes(&self) -> bool {
        false
    }

    fn serve(&self, options: ServeOptions, handler: Handler) -> Result<Box<dyn Server>, String> {
        let _ = (options, handler);
        Err("HTTPServer is not supported on this platform".into())
    }

    /// Opens a file, folder, URL or program the way the system does; false
    /// when that failed.
    fn launch(&self, target: &str) -> bool {
        let _ = target;
        false
    }

    fn share_file(&self, path: &std::path::Path) -> Result<(), String> {
        let _ = path;
        Err("shareFile is not supported on this platform".into())
    }

    fn current_path(&self) -> String {
        std::env::current_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    }

    fn executable_path(&self) -> String {
        String::new()
    }

    fn cache_path(&self) -> String {
        std::env::temp_dir().display().to_string()
    }

    /// The folder `storage.save` and `storage.load` use.
    fn storage_dir(&self) -> Option<PathBuf> {
        None
    }
}

fn unsupported_processes() -> String {
    "child_process is not supported on this platform".into()
}

/// A host that provides nothing beyond running jobs at once.
pub struct NoPlatform;

impl Platform for NoPlatform {}
