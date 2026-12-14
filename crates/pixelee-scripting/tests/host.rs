// SPDX-License-Identifier: GPL-2.0-only

//! LibreSprite's host APIs (A09): permissions, `fs`, timers, `fetch` and
//! `Headers`, `child_process`, `HTTPServer`, `storage` files and requests,
//! the console extras and how a run settles. A mock platform answers on
//! other threads, as a real host does.

use pixelee_scripting::{
    Abort, Access, Child, ExecOutput, FetchRequest, FetchResponse, Handler, Hooks, Input,
    NoPlatform, Permission, Permissions, Platform, ProcessRequest, Reply, ServeOptions, Server,
    ServerRequest, ServerResponse, requested, run_with_hooks,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    fetches: Vec<FetchRequest>,
    /// The answer to every fetch; `None` leaves requests unanswered.
    fetch_reply: Option<Result<FetchResponse, String>>,
    aborted: usize,
    execs: Vec<ProcessRequest>,
    exec_reply: Option<Result<ExecOutput, String>>,
    spawned: Vec<ProcessRequest>,
    killed: usize,
    processes: bool,
    launched: Vec<String>,
    served: Vec<ServeOptions>,
    handler: Option<Arc<Handler>>,
    files: Vec<(String, Vec<u8>, String)>,
    stopped: usize,
    storage: Option<PathBuf>,
}

#[derive(Clone, Default)]
struct Mock(Arc<Mutex<State>>);

impl Mock {
    fn with(edit: impl FnOnce(&mut State)) -> Self {
        let mock = Self::default();
        edit(&mut mock.0.lock().unwrap());
        mock
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
}

struct MockChild {
    state: Arc<Mutex<State>>,
    killed: bool,
}

impl Child for MockChild {
    fn pid(&self) -> i64 {
        4242
    }

    fn exit_code(&mut self) -> Option<i32> {
        self.killed.then_some(143)
    }

    fn kill(&mut self) -> bool {
        self.killed = true;
        self.state.lock().unwrap().killed += 1;
        true
    }
}

struct MockServer(Arc<Mutex<State>>);

impl Server for MockServer {
    fn port(&self) -> u16 {
        9000
    }

    fn add_virtual_file(&self, path: &str, content: Vec<u8>, content_type: &str) {
        self.0
            .lock()
            .unwrap()
            .files
            .push((path.into(), content, content_type.into()));
    }

    fn stop(&mut self) {
        let mut state = self.0.lock().unwrap();
        state.stopped += 1;
        state.handler = None;
    }
}

impl Platform for Mock {
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(job);
    }

    fn fetch(&self, request: FetchRequest, reply: Reply<FetchResponse>) -> Option<Abort> {
        let mut state = self.state();
        state.fetches.push(request);
        match state.fetch_reply.clone() {
            Some(answer) => {
                std::thread::spawn(move || reply(answer));
                None
            }
            None => {
                let shared = self.0.clone();
                // Holding `reply` keeps the request open until aborted.
                Some(Box::new(move || {
                    shared.lock().unwrap().aborted += 1;
                    drop(reply);
                }))
            }
        }
    }

    fn exec(&self, request: ProcessRequest, reply: Reply<ExecOutput>) -> Option<Abort> {
        let mut state = self.state();
        state.execs.push(request);
        let answer = state.exec_reply.clone().unwrap_or(Err("no answer".into()));
        std::thread::spawn(move || reply(answer));
        None
    }

    fn spawn_process(&self, request: ProcessRequest) -> Result<Box<dyn Child>, String> {
        self.state().spawned.push(request);
        Ok(Box::new(MockChild {
            state: self.0.clone(),
            killed: false,
        }))
    }

    fn has_processes(&self) -> bool {
        self.state().processes
    }

    fn serve(&self, options: ServeOptions, handler: Handler) -> Result<Box<dyn Server>, String> {
        let mut state = self.state();
        if options.port == 1 {
            return Err("Port 1 is already in use".into());
        }
        state.served.push(options);
        state.handler = Some(Arc::new(handler));
        Ok(Box::new(MockServer(self.0.clone())))
    }

    fn launch(&self, target: &str) -> bool {
        self.state().launched.push(target.into());
        true
    }

    fn current_path(&self) -> String {
        "/work".into()
    }

    fn executable_path(&self) -> String {
        "/opt/pixelee".into()
    }

    fn cache_path(&self) -> String {
        "/tmp/cache".into()
    }

    fn storage_dir(&self) -> Option<PathBuf> {
        self.state().storage.clone()
    }
}

struct Run {
    result: Result<(), String>,
    lines: Vec<String>,
}

fn grant(permissions: &[Permission]) -> Access {
    Access::Granted(permissions.iter().copied().collect())
}

fn run_script(
    source: &str,
    platform: Box<dyn Platform>,
    access: Access,
    script: Option<&Path>,
    cancel: Option<Arc<AtomicBool>>,
) -> Run {
    let lines = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let input = Input {
        source: source.as_bytes(),
        sprite: None,
        filename: "test.js",
        layer: None,
        frame: 0,
        version: "9.9.9-test",
        headless: true,
        storage: BTreeMap::new(),
    };
    let hooks = Hooks {
        console: Some(Box::new(move |line: &str| {
            sink.borrow_mut().push(line.to_owned())
        })),
        platform: Some(platform),
        access,
        script: script.map(Path::to_path_buf),
        cancel,
        ..Hooks::default()
    };
    let result = run_with_hooks(input, &[], hooks)
        .map(|_| ())
        .map_err(|error| error.to_string());
    let lines = lines.borrow().clone();
    Run { result, lines }
}

fn run(source: &str, platform: Box<dyn Platform>, access: Access) -> Run {
    run_script(source, platform, access, None, None)
}

fn ok_lines(source: &str, platform: Box<dyn Platform>, access: Access) -> Vec<String> {
    let run = run(source, platform, access);
    assert_eq!(run.result, Ok(()), "{:?}", run.lines);
    run.lines
}

#[test]
fn permissions_are_read_from_the_header() {
    let names = |source: &str| -> Vec<&'static str> {
        requested(source.as_bytes())
            .into_iter()
            .map(Permission::name)
            .collect()
    };
    assert_eq!(
        names("///permission fs.read net.fetch\n/// PERMISSION app.launch\nrest"),
        ["fs.read", "net.fetch", "app.launch"]
    );
    // Other keys are skipped, unknown names and names in the wrong case
    // are ignored, and the header ends at the first other line.
    assert_eq!(
        names(
            "/// listen x\n/// permission fs.write FS.READ net.unknown\n// permission net.serve\n///permission app.launch"
        ),
        ["fs.write"]
    );
    assert_eq!(names("///\n///permission fs.read"), Vec::<&str>::new());
    assert_eq!(names("\n///permission fs.read"), Vec::<&str>::new());
    assert_eq!(names("  ///permission  net.serve  "), ["net.serve"]);
    assert_eq!(names(""), Vec::<&str>::new());

    for permission in Permission::ALL {
        assert_eq!(Permission::from_name(permission.name()), Some(permission));
    }
    assert_eq!(Permission::from_name("Fs.read"), None);
    assert_eq!(
        Permission::NetServe.deny_message(),
        "Permission denied: 'net.serve' permission not granted to this script"
    );
    assert!(Access::Unrestricted.allows(Permission::AppLaunch));
    assert!(!Access::default().allows(Permission::FsRead));
    let some: Permissions = [Permission::FsRead].into();
    assert!(Access::Granted(some.clone()).allows(Permission::FsRead));
    assert!(!Access::Granted(some).allows(Permission::FsWrite));
}

#[test]
fn denied_calls_fail_with_the_permission_message() {
    let mock = Mock::with(|state| state.processes = true);
    let lines = ok_lines(
        r#"
        const report = (name) => (e) => console.log(name + ": " + e.message);
        fs.readFile("a.txt").catch(report("readFile"));
        fs.stat("a.txt").catch(report("stat"));
        fs.listDir(".").catch(report("listDir"));
        fs.writeFile("a.txt", "x").catch(report("writeFile"));
        fs.copyFile("a.txt", "b.txt").catch(report("copyFile"));
        fs.deleteFile("a.txt").catch(report("deleteFile"));
        try { fs.shareFile("a.txt"); } catch (e) { console.log("shareFile: " + e.message); }
        fetch("http://example.com/").catch(report("fetch"));
        try { child_process.spawn("tool", []); } catch (e) { console.log("spawn: " + e.message); }
        child_process.exec("tool", []).catch(report("exec"));
        const server = new HTTPServer({ port: 9000 });
        console.log("server: " + server.start() + " " + server.error);
        console.log("launch: " + app.launch("https://example.com"));
        storage.fetch("http://example.com/", "page");
        console.log("seeded: " + storage.get("page"));
        "#,
        Box::new(mock.clone()),
        Access::default(),
    );
    let deny = |permission: Permission| permission.deny_message();
    let expected = [
        format!("shareFile: {}", deny(Permission::FsRead)),
        format!("spawn: {}", deny(Permission::AppLaunch)),
        format!("server: 0 {}", deny(Permission::NetServe)),
        deny(Permission::AppLaunch),
        "launch: false".into(),
        deny(Permission::NetFetch),
        "seeded: null".into(),
        format!("readFile: {}", deny(Permission::FsRead)),
        format!("stat: {}", deny(Permission::FsRead)),
        format!("listDir: {}", deny(Permission::FsRead)),
        format!("writeFile: {}", deny(Permission::FsWrite)),
        format!("copyFile: {}", deny(Permission::FsWrite)),
        format!("deleteFile: {}", deny(Permission::FsWrite)),
        format!("fetch: {}", deny(Permission::NetFetch)),
        format!("exec: {}", deny(Permission::AppLaunch)),
    ];
    assert_eq!(lines, expected);
    let state = mock.state();
    assert!(state.fetches.is_empty() && state.execs.is_empty() && state.spawned.is_empty());
    assert!(state.served.is_empty() && state.launched.is_empty());

    // Unrestricted code, such as a console line, may do everything.
    let mock = Mock::default();
    ok_lines(
        r#"console.log(app.launch("notes.txt"));"#,
        Box::new(mock.clone()),
        Access::Unrestricted,
    );
    assert_eq!(mock.state().launched, ["notes.txt"]);
}

#[test]
fn fs_reads_writes_and_lists_relative_to_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("scripts/tool.js");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    let run = run_script(
        r#"
        (async () => {
            console.log(await fs.writeFile("out/a.txt", "héllo"));
            console.log(await fs.readFile("out/a.txt"));
            const bytes = await fs.readFile("out/a.txt", { encoding: "binary" });
            console.log(bytes instanceof Uint8Array, bytes.length);
            console.log(await fs.readFile("out/a.txt", { base64: true }));
            console.log(await fs.writeFile("out/b.bin", new Uint8Array([0, 255, 7])));
            console.log((await fs.readFile("out/b.bin", { binary: true })).join(","));
            console.log(await fs.writeFile("out/c.txt", "aGk=", { encoding: "base64" }));
            console.log(await fs.readFile("out/c.txt"));
            console.log(await fs.copyFile("out/c.txt", "out/a.txt", true));
            console.log(await fs.readFile("out/a.txt"));
            console.log(await fs.copyFile("out/c.txt", "copy/d.txt"));
            const info = await fs.stat("out/a.txt");
            console.log(info.isFile, info.isDirectory, info.size, info.lastModified > 0);
            console.log(info.path.endsWith("a.txt"));
            const folder = await fs.stat("out");
            console.log(folder.isDirectory, folder.size);
            const names = (await fs.listDir("out")).map((e) => e.name + ":" + e.isFile + ":" + e.size);
            console.log(names.sort().join(" "));
            const removed = await fs.deleteFile("copy/d.txt");
            console.log(removed.deleted, removed.path.endsWith("d.txt"));
        })();
        "#,
        Box::new(NoPlatform),
        grant(&[Permission::FsRead, Permission::FsWrite]),
        Some(&script),
        None,
    );
    assert_eq!(run.result, Ok(()), "{:?}", run.lines);
    assert_eq!(
        run.lines,
        [
            "6",
            "héllo",
            "true 6",
            "aMOpbGxv",
            "3",
            "0,255,7",
            "2",
            "hi",
            "2",
            "héllohi",
            "2",
            "true false 8 true",
            "true",
            "true 0",
            "a.txt:true:8 b.bin:true:3 c.txt:true:2",
            "true true",
        ]
    );
    let out = dir.path().join("scripts/out");
    assert_eq!(
        std::fs::read(out.join("a.txt")).unwrap(),
        "héllohi".as_bytes()
    );
    assert!(!dir.path().join("scripts/copy/d.txt").exists());
}

#[test]
fn fs_reports_errors_and_platform_paths() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("file.txt"), "x").unwrap();
    let root = dir.path().display().to_string().replace('\\', "/");
    let source = format!(
        r#"
        const root = "{root}";
        const report = (e) => console.log(e.message.replace(/\\/g, "/").replace(root, "ROOT"));
        (async () => {{
            await fs.readFile(root + "/sub").catch(report);
            await fs.readFile(root + "/missing.txt").catch(report);
            await fs.stat(root + "/missing").catch(report);
            await fs.listDir(root + "/file.txt").catch(report);
            await fs.listDir(root + "/missing").catch(report);
            await fs.copyFile(root + "/missing", root + "/x").catch(report);
            await fs.deleteFile(root + "/missing").catch(report);
            try {{ fs.shareFile(root + "/file.txt"); }} catch (e) {{ console.log(e.message); }}
            console.log(fs.getCurrentPath(), fs.getExecutablePath(), fs.getCachePath());
        }})();
        "#
    );
    let lines = ok_lines(
        &source,
        Box::new(Mock::default()),
        grant(&[Permission::FsRead, Permission::FsWrite]),
    );
    let lines: Vec<String> = lines.iter().map(|line| line.replace('\\', "/")).collect();
    assert_eq!(
        lines,
        [
            "Path is a directory: ROOT/sub",
            "Unable to open file for reading: ROOT/missing.txt",
            "Path does not exist: ROOT/missing",
            "Path is not a directory: ROOT/file.txt",
            "Path does not exist: ROOT/missing",
            "Unable to open source for reading: ROOT/missing",
            "Path does not exist: ROOT/missing",
            "shareFile is not supported on this platform",
            "/work /opt/pixelee /tmp/cache",
        ]
    );

    // Without a script file, relative paths resolve against the current
    // folder.
    let lines = ok_lines(
        r#"fs.stat("nothing-here.txt").catch((e) => console.log(e.message));"#,
        Box::new(Mock::default()),
        grant(&[Permission::FsRead]),
    );
    assert_eq!(lines.len(), 1);
    let line = lines[0].replace('\\', "/");
    assert_eq!(line, "Path does not exist: /work/nothing-here.txt");
}

#[test]
fn timers_fire_in_order_and_clear() {
    let started = Instant::now();
    let lines = ok_lines(
        r#"
        const log = (text) => () => console.log(text);
        setTimeout(log("b"), 30);
        setTimeout(log("a1"), 10);
        setTimeout(log("a2"), 10);
        const gone = setTimeout(log("never"), 5);
        clearInterval(gone);
        console.log("not a function:", setTimeout("code", 1), setInterval(null, 1));
        setTimeout(log("string delay"), "500");
        let ticks = 0;
        const id = setInterval(() => {
            ticks += 1;
            console.log("tick " + ticks);
            if (ticks === 3) clearInterval(id);
        }, 0);
        setTimeout(() => { throw new Error("boom"); }, 15);
        setTimeout(function () { console.log("args", arguments.length); }, 20, "x");
        (async () => { await app.yield(); console.log("yielded"); })();
        console.log("ids", gone > 0, id > gone);
        "#,
        Box::new(NoPlatform),
        Access::default(),
    );
    // The first lines come from the script itself and the first turn of
    // the loop; later ones depend on the system timer's resolution, so only
    // their order is checked.
    assert_eq!(
        lines[..4],
        [
            "not a function: 0 0",
            "ids true true",
            "string delay",
            "yielded"
        ]
    );
    let at = |text: &str| {
        lines
            .iter()
            .position(|line| line.starts_with(text))
            .unwrap_or_else(|| panic!("{text} missing from {lines:?}"))
    };
    assert!(at("tick 1") < at("tick 2") && at("tick 2") < at("tick 3"));
    assert!(at("a1") < at("a2") && at("a2") < at("b"));
    assert!(at("JavaScript exception: Error: boom") < at("args 0"));
    assert!(at("args 0") < at("b"));
    assert_eq!(lines.len(), 12);
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("never") || line == "tick 4")
    );
    assert!(started.elapsed() >= Duration::from_millis(30));
}

#[test]
fn intervals_that_fall_behind_keep_their_order() {
    // Both intervals fall behind and are re-armed for the same instant,
    // so only their registration order decides which fires first.
    let lines = ok_lines(
        r#"
        const seen = [];
        const a = setInterval(() => seen.push("a"), 1);
        const b = setInterval(() => {
            seen.push("b");
            if (seen.length >= 6) {
                clearInterval(a);
                clearInterval(b);
                console.log(seen.join(""));
            }
        }, 1);
        const until = Date.now() + 20;
        while (Date.now() < until) {}
        "#,
        Box::new(NoPlatform),
        Access::default(),
    );
    assert_eq!(lines, ["ababab"]);
}

#[test]
fn console_extras_and_ls() {
    let lines = ok_lines(
        r#"
        console.verbose("detail", 1);
        console.assert(true, "hidden");
        console.assert(1, "truthy is not true");
        console.assert(false);
        console.assert(false, 5);
        console.log(LS.version, LS.package);
        "#,
        Box::new(NoPlatform),
        Access::default(),
    );
    assert_eq!(
        lines,
        [
            "detail 1",
            "truthy is not true",
            "",
            "",
            "9.9.9-test Pixelee Studio"
        ]
    );
}

#[test]
fn fetch_sends_requests_and_builds_responses() {
    let mock = Mock::with(|state| {
        state.fetch_reply = Some(Ok(FetchResponse {
            status: 201,
            reason: "Created".into(),
            headers: vec![
                ("X-Count".into(), "1".into()),
                ("x-count".into(), "2".into()),
                ("Content-Type".into(), "application/json".into()),
            ],
            body: br#"{"answer": 42}"#.to_vec(),
        }));
    });
    let lines = ok_lines(
        r#"
        (async () => {
            const r = await fetch("https://Example.com:8443/api?q=1", {
                method: "post",
                body: "{}",
                headers: { "X-Token": "abc", "X-Number": 5 },
            });
            console.log(r.ok, r.status, r.statusText, r.url);
            console.log(r.headers.get("X-COUNT"), r.headers.get("content-type"), r.headers.get("missing"));
            console.log(JSON.stringify(await r.json()));
            await r.text().catch((e) => console.log(e.name, e.message));
            const bin = await fetch("http://example.com/", { body: new Uint8Array([1, 2]), headers: { "User-Agent": "mine" } });
            console.log((await bin.arrayBuffer()) instanceof Uint8Array);
            await fetch("ftp://example.com/").catch((e) => console.log(e.message));
            await fetch("http://:80/").catch((e) => console.log(e.message));
            await fetch(5).catch((e) => console.log(e.message));
            const plain = await fetch("http://example.com/", { body: new ArrayBuffer(2), method: 7 });
            console.log(plain.status);
            const fails = await fetch("http://example.com/", null).then(() => "resolved");
            console.log(fails);
        })();
        "#,
        Box::new(mock.clone()),
        grant(&[Permission::NetFetch]),
    );
    assert_eq!(
        lines,
        [
            "true 201 Created https://Example.com:8443/api?q=1",
            "2 application/json undefined",
            r#"{"answer":42}"#,
            "TypeError Body has already been consumed",
            "true",
            "Invalid URL",
            "Invalid URL",
            "Invalid URL",
            "201",
            "resolved",
        ]
    );
    let state = mock.state();
    assert_eq!(state.fetches.len(), 4);
    let first = &state.fetches[0];
    assert_eq!(first.url, "https://Example.com:8443/api?q=1");
    assert_eq!(first.method, "POST");
    assert_eq!(first.body.as_deref(), Some(b"{}".as_slice()));
    let header = |request: &FetchRequest, name: &str| {
        request
            .headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(header(first, "x-token"), ["abc"]);
    assert_eq!(header(first, "x-number"), [""]);
    assert_eq!(header(first, "user-agent"), [pixelee_scripting::USER_AGENT]);
    assert_eq!(header(first, "content-type"), ["application/json"]);
    let binary = &state.fetches[1];
    assert_eq!(binary.method, "GET");
    assert_eq!(binary.body.as_deref(), Some([1u8, 2].as_slice()));
    assert_eq!(header(binary, "user-agent"), ["mine"]);
    assert_eq!(header(binary, "content-type"), ["application/octet-stream"]);
    let plain = &state.fetches[2];
    assert_eq!(plain.body, None);
    assert_eq!(plain.method, "GET");
    assert!(header(plain, "content-type").is_empty());
}

#[test]
fn fetch_failures_reject_and_headers_behave_like_libresprite() {
    let mock =
        Mock::with(|state| state.fetch_reply = Some(Err("Could not establish connection".into())));
    let lines = ok_lines(
        r#"
        fetch("http://example.com/").catch((e) => console.log(e.message));
        const h = new Headers({ "Content-Type": "text/plain", Count: 3 });
        console.log(h.get("content-type"), h.get("COUNT"), h.has("count"), h.get("nope"));
        h.set("X-New", "v");
        const copy = new Headers(h);
        console.log(copy.get("x-new"), copy.delete("x-new"), copy.delete("x-new"), copy.has("x-new"));
        const seen = [];
        h.forEach(function (value, key) { seen.push(key + "=" + value + "/" + arguments.length); });
        console.log(seen.join(" "));
        console.log(typeof h.append, new Headers([["a", "b"]]).has("0"));
        "#,
        Box::new(mock),
        grant(&[Permission::NetFetch]),
    );
    assert_eq!(
        lines,
        [
            "text/plain 3 true undefined",
            "v true false false",
            "content-type=text/plain/2 count=3/2 x-new=v/2",
            "undefined true",
            "Could not establish connection",
        ]
    );
}

#[test]
fn child_process_exec_spawn_and_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("tool.js");
    let mock = Mock::with(|state| {
        state.processes = true;
        state.exec_reply = Some(Ok(ExecOutput {
            exit_code: 3,
            output: b"out\nerr\n".to_vec(),
        }));
    });
    let run = run_script(
        r#"
        (async () => {
            const r = await child_process.exec("bin/tool", ["-v", "x y"]);
            console.log(r.exitCode, JSON.stringify(r.output));
            await child_process.exec("tool", [1]).catch((e) => console.log(e.message));
            await child_process.exec("tool", "x").catch((e) => console.log(e.message));
            try { child_process.spawn("tool", [true]); } catch (e) { console.log(e.message); }
            const p = child_process.spawn("viewer");
            console.log(p instanceof Process, p.pid, p.exitCode);
            console.log(p.kill(), p.exitCode);
            const dummy = new Process();
            console.log(dummy.pid, dummy.kill(), dummy.exitCode);
        })();
        "#,
        Box::new(mock.clone()),
        grant(&[Permission::AppLaunch]),
        Some(&script),
        None,
    );
    assert_eq!(run.result, Ok(()), "{:?}", run.lines);
    let bad = "child_process: args must be an array of strings";
    assert_eq!(
        run.lines,
        [
            "3 \"out\\nerr\\n\"",
            bad,
            bad,
            bad,
            "true 4242 null",
            "true 143",
            "-1 false null",
        ]
    );
    let state = mock.state();
    let exec = &state.execs[0];
    assert_eq!(
        Path::new(&exec.program),
        dir.path().join("bin").join("tool")
    );
    assert_eq!(exec.args, ["-v", "x y"]);
    assert_eq!(exec.cwd.as_deref(), Some(dir.path()));
    assert_eq!(state.spawned[0].program, "viewer");
    assert!(state.spawned[0].args.is_empty());
    assert_eq!(state.killed, 1);
    drop(state);

    // A failed exec rejects with the host's message.
    let mock = Mock::with(|state| {
        state.processes = true;
        state.exec_reply = Some(Err(
            "child_process.exec: tool: No such file or directory".into()
        ));
    });
    let lines = ok_lines(
        r#"child_process.exec("tool").catch((e) => console.log(e.message));"#,
        Box::new(mock),
        grant(&[Permission::AppLaunch]),
    );
    assert_eq!(
        lines,
        ["child_process.exec: tool: No such file or directory"]
    );

    // Without processes, as in the browser and on Android, there is no
    // Process and both calls fail before any permission check.
    let lines = ok_lines(
        r#"
        console.log(typeof Process);
        try { child_process.spawn("tool"); } catch (e) { console.log(e.message); }
        child_process.exec("tool").catch((e) => console.log(e.message));
        "#,
        Box::new(NoPlatform),
        Access::default(),
    );
    assert_eq!(
        lines,
        [
            "undefined",
            "child_process is not supported on this platform",
            "child_process is not supported on this platform",
        ]
    );
}

/// Sends `requests` to the mock server once the script has started it,
/// collecting the responses.
fn client(
    mock: Mock,
    requests: Vec<ServerRequest>,
) -> std::thread::JoinHandle<Vec<Option<ServerResponse>>> {
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let handler = loop {
            if let Some(handler) = mock.state().handler.clone() {
                break handler;
            }
            assert!(Instant::now() < deadline, "the server did not start");
            std::thread::sleep(Duration::from_millis(5));
        };
        requests
            .into_iter()
            .map(|request| {
                let (sender, receiver) = channel();
                let sender: Sender<Option<ServerResponse>> = sender;
                handler(
                    request,
                    Box::new(move |response| {
                        let _ = sender.send(response);
                    }),
                );
                receiver
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap_or(None)
            })
            .collect()
    })
}

fn get(path: &str) -> ServerRequest {
    ServerRequest {
        method: "GET".into(),
        path: path.into(),
        ..ServerRequest::default()
    }
}

#[test]
fn http_server_routes_requests_to_handlers() {
    let mock = Mock::default();
    let mut post = get("/echo");
    post.method = "POST".into();
    post.body = b"payload".to_vec();
    post.headers = vec![("X-A".into(), "1".into()), ("X-A".into(), "2".into())];
    post.query = vec![("q".into(), "z".into())];
    let mut put = get("/");
    put.method = "PUT".into();
    let requests = vec![
        get("/text"),
        get("/bytes"),
        get("/null"),
        get("/status"),
        get("/object"),
        get("/json"),
        get("/throw"),
        get("/async"),
        get("/undefined"),
        post,
        put,
        get("/stop"),
    ];
    let client = client(mock.clone(), requests);
    let run = run_script(
        r#"
        const server = new HTTPServer({
            host: "0.0.0.0",
            staticFilePath: "site",
            defaultHeaders: { "X-Default": "yes", "X-Bad": 1 },
            onGet(req) {
                switch (req.path) {
                    case "/text": return "hello";
                    case "/bytes": return new Uint8Array([1, 2]);
                    case "/null": return null;
                    case "/status": return 418;
                    case "/object": return { status: 202, headers: { "Content-Type": "text/csv", "X-Extra": "e" }, body: "a,b" };
                    case "/json": return { a: 1, f() {} };
                    case "/throw": throw new Error("handler failed");
                    case "/async": return (async () => { await app.yield(); return { body: { n: 2 } }; })();
                    case "/stop": server.stop(); return "late";
                }
            },
            onPost(req) {
                return [req.method, req.path, TextDecoderLike(req.body), req.headers["X-A"], req.query.q, req.id].join("|");
            },
        });
        function TextDecoderLike(bytes) { return String.fromCharCode(...bytes); }
        server.addVirtualFile("/index.html", "<p>hi</p>", "text/html");
        console.log(server.port, server.error === "");
        console.log(server.start(), server.start(), server.port);
        console.log(new HTTPServer({ port: 1 }).start());
        const failed = new HTTPServer({ port: 1 });
        failed.start();
        console.log(failed.error);
        const negative = new HTTPServer({ port: -5 });
        console.log(negative.start(), negative.error);
        "#,
        Box::new(mock.clone()),
        grant(&[Permission::NetServe]),
        None,
        None,
    );
    assert_eq!(run.result, Ok(()), "{:?}", run.lines);
    assert_eq!(
        run.lines,
        [
            "0 true",
            "9000 9000 9000",
            "0",
            "Port 1 is already in use",
            "0 Port -5 is already in use"
        ]
    );
    let responses = client.join().unwrap();
    let body = |index: usize| String::from_utf8(responses[index].clone().unwrap().body).unwrap();
    let response = |index: usize| responses[index].clone().unwrap();
    assert_eq!((response(0).status, body(0)), (200, "hello".into()));
    assert_eq!(response(0).content_type.as_deref(), Some("text/plain"));
    assert_eq!(response(1).body, [1, 2]);
    assert_eq!(
        response(1).content_type.as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!((response(2).status, response(2).body.len()), (204, 0));
    assert_eq!((response(3).status, response(3).content_type), (418, None));
    assert_eq!((response(4).status, body(4)), (202, "a,b".into()));
    assert_eq!(response(4).content_type.as_deref(), Some("text/csv"));
    assert_eq!(
        response(4).headers,
        [("X-Extra".to_string(), "e".to_string())]
    );
    assert_eq!(body(5), r#"{"a":1}"#);
    assert_eq!(
        response(5).content_type.as_deref(),
        Some("application/json")
    );
    assert_eq!(response(6).status, 500);
    assert!(
        body(6).starts_with("Error: handler failed\n"),
        "{}",
        body(6)
    );
    assert_eq!(body(7), r#"{"n":2}"#);
    assert_eq!((response(8).status, body(8)), (200, String::new()));
    // Request ids count per server.
    assert_eq!(body(9), "POST|/echo|payload|2|z|9");
    assert_eq!((response(10).status, body(10)), (404, "Not Found".into()));
    // The handler stopped the server, so its own request gets no answer.
    assert_eq!(responses[11], None);

    let state = mock.state();
    let options = &state.served[0];
    assert_eq!((options.host.as_str(), options.port), ("0.0.0.0", 0));
    assert_eq!(
        options.default_headers,
        [
            ("X-Default".to_string(), "yes".to_string()),
            ("X-Bad".to_string(), String::new())
        ]
    );
    // Without fs.read the static folder is not served.
    assert_eq!(options.static_root, None);
    assert_eq!(
        state.files,
        [(
            "/index.html".to_string(),
            b"<p>hi</p>".to_vec(),
            "text/html".to_string()
        )]
    );
    assert_eq!(state.stopped, 1);
}

#[test]
fn http_server_static_root_needs_fs_read_and_the_run_ends_with_the_server() {
    let mock = Mock::default();
    let client = client(mock.clone(), vec![get("/stop")]);
    let run = run_script(
        r#"
        const server = new HTTPServer({ staticFilePath: "site", port: 9005, onGet() { server.stop(); } });
        server.start();
        "#,
        Box::new(mock.clone()),
        grant(&[Permission::NetServe, Permission::FsRead]),
        None,
        None,
    );
    assert_eq!(run.result, Ok(()));
    client.join().unwrap();
    let state = mock.state();
    let root = state.served[0].static_root.clone().unwrap();
    assert_eq!(root, Path::new("/work").join("site"));
    assert_eq!(state.served[0].host, "localhost");
}

#[test]
fn storage_saves_loads_and_fetches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store");
    let mock = Mock::with(|state| {
        state.storage = Some(path.clone());
        state.fetch_reply = Some(Ok(FetchResponse {
            status: 200,
            reason: "OK".into(),
            headers: Vec::new(),
            body: b"remote".to_vec(),
        }));
    });
    let lines = ok_lines(
        r#"
        storage.set(12, "count");
        const file = storage.save("count");
        console.log(file.endsWith("test.js.count"), storage.save("missing"), storage.save("../x"));
        storage.unload("count");
        console.log(storage.get("count"), storage.load("count"), storage.get("count"));
        console.log(storage.load("absent"), storage.load("a/b"));
        storage.set("v", "k", "dom");
        storage.save("k", "dom");
        storage.unload("k", "dom");
        console.log(storage.load("k", "dom"), storage.get("k", "dom"));
        function onEvent(name) {
            if (name === "page_fetch") console.log(name, storage.get("page"), storage.get("page_status"));
        }
        storage.fetch("http://example.com/", "page", undefined, "X-H", "1", "POST", "body");
        console.log("seeded", JSON.stringify(storage.get("page")));
        console.log(storage.fetch("only-url"));
        "#,
        Box::new(mock.clone()),
        grant(&[Permission::NetFetch]),
    );
    assert_eq!(
        lines,
        [
            "true  ",
            "null true 12",
            "false false",
            "true v",
            "seeded \"\"",
            "undefined",
            "page_fetch remote 200",
        ]
    );
    assert_eq!(
        std::fs::read_to_string(path.join("test.js.count")).unwrap(),
        "12"
    );
    let state = mock.state();
    let request = &state.fetches[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.body.as_deref(), Some(b"body".as_slice()));
    assert!(request.headers.contains(&("X-H".into(), "1".into())));
    assert!(
        request
            .headers
            .contains(&("Content-Type".into(), "application/json".into()))
    );
}

#[test]
fn runs_settle_before_ending_and_clean_up() {
    // A run waits for its timers and operations.
    let mock = Mock::with(|state| {
        state.fetch_reply = Some(Ok(FetchResponse {
            status: 200,
            ..FetchResponse::default()
        }));
    });
    let lines = ok_lines(
        r#"
        setTimeout(() => fetch("http://a.test/").then((r) => console.log("fetched", r.status)), 20);
        "#,
        Box::new(mock),
        grant(&[Permission::NetFetch]),
    );
    assert_eq!(lines, ["fetched 200"]);

    // Cancelling ends the run, aborts open requests and stops servers.
    let mock = Mock::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let outcome = run_script(
        r#"
        fetch("http://slow.test/");
        new HTTPServer({}).start();
        setInterval(() => {}, 10);
        "#,
        Box::new(mock.clone()),
        grant(&[Permission::NetFetch, Permission::NetServe]),
        None,
        Some(cancel),
    );
    stopper.join().unwrap();
    assert_eq!(outcome.result, Err("script cancelled".into()));
    assert!(started.elapsed() < Duration::from_secs(5));
    let state = mock.state();
    assert_eq!((state.aborted, state.stopped), (1, 1));
    drop(state);

    // An error in the script's own code stops its server too.
    let mock = Mock::default();
    let outcome = run(
        r#"new HTTPServer({}).start(); throw new Error("top level");"#,
        Box::new(mock.clone()),
        grant(&[Permission::NetServe]),
    );
    assert!(outcome.result.unwrap_err().contains("top level"));
    assert_eq!(mock.state().stopped, 1);

    // A promise that can never settle fails the run instead of hanging it.
    let outcome = run(
        "new Promise(() => {});",
        Box::new(NoPlatform),
        Access::default(),
    );
    assert_eq!(
        outcome.result,
        Err("script finished with a pending promise".into())
    );
}
