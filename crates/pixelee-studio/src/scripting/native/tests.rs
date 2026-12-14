// SPDX-License-Identifier: GPL-2.0-only

use super::*;
use std::sync::mpsc::Receiver;
use std::time::Instant;

/// Answers `/echo` with the request, holds `/hang` unanswered, and leaves
/// everything else unhandled.
fn handler(held: Arc<Mutex<Vec<Respond>>>) -> Handler {
    Box::new(
        move |request: ServerRequest, respond: Respond| match request.path.as_str() {
            "/echo" => {
                let query: Vec<String> = request
                    .query
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect();
                let agent = request
                    .headers
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case("x-test"))
                    .map(|(_, value)| value.clone())
                    .unwrap_or_default();
                let mut body = format!(
                    "{} {} {} {agent}|",
                    request.method,
                    request.path,
                    query.join("&")
                )
                .into_bytes();
                body.extend_from_slice(&request.body);
                respond(Some(ServerResponse {
                    status: 201,
                    content_type: Some("text/x-echo".into()),
                    headers: vec![
                        ("X-Mode".into(), "echo".into()),
                        ("x-default".into(), "replaced".into()),
                        ("Connection".into(), "keep-alive".into()),
                        ("Content-Length".into(), "999".into()),
                    ],
                    body,
                }));
            }
            "/hang" => lock(&held).push(respond),
            "/none" => respond(Some(ServerResponse {
                status: 204,
                content_type: Some("text/plain".into()),
                headers: Vec::new(),
                body: b"dropped".to_vec(),
            })),
            _ => respond(Some(ServerResponse {
                status: 404,
                content_type: Some("text/plain".into()),
                headers: Vec::new(),
                body: b"Not Found".to_vec(),
            })),
        },
    )
}

fn serve(static_root: Option<PathBuf>) -> (Box<dyn Server>, Arc<Mutex<Vec<Respond>>>) {
    let held = Arc::new(Mutex::new(Vec::new()));
    let server = NativePlatform::with_storage(None)
        .serve(
            ServeOptions {
                host: "localhost".into(),
                port: 0,
                static_root,
                default_headers: vec![
                    ("X-Default".into(), "yes".into()),
                    ("Access-Control-Allow-Origin".into(), "*".into()),
                ],
            },
            handler(held.clone()),
        )
        .unwrap();
    (server, held)
}

/// Sends `request` as is and returns the whole reply.
fn raw(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request).unwrap();
    let mut reply = Vec::new();
    if let Err(error) = stream.read_to_end(&mut reply) {
        panic!(
            "{}: {error}",
            String::from_utf8_lossy(&request[..request.len().min(40)])
        );
    }
    String::from_utf8_lossy(&reply).into_owned()
}

fn get(port: u16, path: &str) -> String {
    raw(
        port,
        format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes(),
    )
}

fn curl_available() -> bool {
    let found = command("curl", &["--version".into()], None)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !found {
        eprintln!("curl is not installed; skipping");
    }
    found
}

fn wait_for<T: Send + 'static>(receiver: &Receiver<T>) -> T {
    receiver.recv_timeout(Duration::from_secs(30)).unwrap()
}

#[test]
fn servers_route_static_files_and_requests() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("index.html"), "<p>home</p>").unwrap();
    std::fs::write(root.path().join("data.json"), "{}").unwrap();
    std::fs::write(root.path().join("notes.md"), "unknown type").unwrap();
    let (mut server, held) = serve(Some(root.path().to_path_buf()));
    let port = server.port();
    assert!((9000..=9099).contains(&port));

    let home = get(port, "/");
    assert!(home.starts_with("HTTP/1.1 200 OK\r\n"), "{home}");
    assert!(home.contains("Content-Type: text/html\r\n"));
    assert!(home.contains("X-Default: yes\r\n"));
    assert!(home.contains("Connection: close\r\n"));
    assert!(home.ends_with("\r\n\r\n<p>home</p>"));
    assert!(get(port, "/data.json").contains("Content-Type: application/json\r\n"));
    assert!(get(port, "/../secret.html").starts_with("HTTP/1.1 403 Forbidden"));
    assert!(get(port, "/a/%2e%2e/secret.html").starts_with("HTTP/1.1 403 Forbidden"));
    // Unknown types and missing files go to the handler.
    assert!(get(port, "/notes.md").starts_with("HTTP/1.1 404 Not Found"));
    assert!(get(port, "/missing.html").starts_with("HTTP/1.1 404 Not Found"));

    // Virtual files win over the disk, and need no static folder.
    server.add_virtual_file("/index.html", b"virtual".to_vec(), "text/x-virtual");
    let virtual_home = get(port, "/");
    assert!(virtual_home.contains("Content-Type: text/x-virtual\r\n"));
    assert!(virtual_home.ends_with("virtual"));

    let echo = raw(
        port,
        b"POST /echo?a=1&b=x+y%21&flag HTTP/1.1\r\nX-Test: hi\r\nContent-Length: 4\r\n\r\nbody",
    );
    assert!(echo.starts_with("HTTP/1.1 201 Created\r\n"), "{echo}");
    assert!(echo.contains("X-Mode: echo\r\n"));
    // The server owns the framing headers.
    assert_eq!(echo.matches("Connection:").count(), 1);
    assert!(!echo.contains("keep-alive") && !echo.contains("999"));
    let none = get(port, "/none");
    assert!(none.starts_with("HTTP/1.1 204 No Content\r\n"), "{none}");
    assert!(!none.contains("Content-Length") && !none.contains("Content-Type"));
    assert!(none.ends_with("\r\n\r\n"));
    // The response's own headers replace the defaults, whatever the case.
    assert!(echo.contains("x-default: replaced\r\n"));
    assert!(!echo.contains("X-Default: yes"));
    assert!(echo.contains("Content-Type: text/x-echo\r\n"));
    assert!(echo.contains("Content-Length: 35\r\n"));
    assert!(
        echo.ends_with("POST /echo a=1&b=x y!&flag= hi|body"),
        "{echo}"
    );

    let chunked = raw(
        port,
        b"PUT /echo HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=1\r\nde\r\n0\r\n\r\n",
    );
    assert!(chunked.ends_with("PUT /echo  |abcde"), "{chunked}");

    // HEAD is a GET without the body.
    let head = raw(port, b"HEAD /echo HTTP/1.1\r\n\r\n");
    assert!(head.starts_with("HTTP/1.1 201 Created\r\n"));
    assert!(head.contains("Content-Length: 12\r\n"));
    assert!(head.ends_with("\r\n\r\n"));

    assert!(raw(port, b"BREW /pot HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400 Bad Request"));
    assert!(raw(port, b"nonsense\r\n\r\n").starts_with("HTTP/1.1 400 Bad Request"));
    assert!(raw(port, b"GET / HTTP/1.1\r\nContent-Length: zz\r\n\r\n").starts_with("HTTP/1.1 400"));

    // One server to a port, and a stop frees it.
    let taken = NativePlatform::with_storage(None)
        .serve(
            ServeOptions {
                host: "localhost".into(),
                port,
                ..ServeOptions::default()
            },
            handler(held.clone()),
        )
        .err()
        .unwrap();
    assert_eq!(taken, format!("Port {port} is already in use"));

    // Oversized headers are refused. The server may close before the
    // whole request is sent.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let filler = "a".repeat(80 * 1024);
    let _ = stream.write_all(format!("GET / HTTP/1.1\r\nX-Big: {filler}\r\n\r\n").as_bytes());
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply);
    let reply = String::from_utf8_lossy(&reply);
    assert!(reply.starts_with("HTTP/1.1 431 "), "{reply}");

    // A request waiting for the script ends without a reply when the
    // server closes, even if the script answers it late.
    let waiting = thread::spawn(move || get(port, "/hang"));
    while lock(&held).is_empty() {
        thread::sleep(Duration::from_millis(5));
    }
    server.stop();
    for respond in lock(&held).drain(..) {
        respond(Some(ServerResponse {
            status: 200,
            content_type: Some("text/plain".into()),
            headers: Vec::new(),
            body: b"late".to_vec(),
        }));
    }
    assert_eq!(waiting.join().unwrap(), "");
    // Another test's server may take the freed port at once.
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err() || lock(&PORTS).contains(&port));
    server.stop();
}

#[test]
fn fetch_runs_curl_against_a_server() {
    if !curl_available() {
        return;
    }
    let (mut server, held) = serve(None);
    let port = server.port();
    let platform = NativePlatform::with_storage(None);
    let fetch = |request: FetchRequest| {
        let (sender, receiver) = mpsc::channel();
        let abort = platform.fetch(
            request,
            Box::new(move |result| sender.send(result).unwrap()),
        );
        (receiver, abort)
    };

    let (receiver, _) = fetch(FetchRequest {
        url: format!("http://127.0.0.1:{port}/echo?q=1"),
        method: "POST".into(),
        headers: vec![
            ("X-Test".into(), "sent".into()),
            ("X-Empty".into(), String::new()),
        ],
        body: Some(b"\x00\x01payload".to_vec()),
    });
    let response = wait_for(&receiver).unwrap();
    assert_eq!(response.status, 201);
    assert_eq!(response.reason, "Created");
    assert!(response.headers.contains(&("X-Mode".into(), "echo".into())));
    assert!(
        response
            .headers
            .contains(&("Content-Type".into(), "text/x-echo".into()))
    );
    assert_eq!(response.body, b"POST /echo q=1 sent|\x00\x01payload");

    // Methods LibreSprite does not send go as GET, without a body.
    let (receiver, _) = fetch(FetchRequest {
        url: format!("http://127.0.0.1:{port}/echo"),
        method: "PATCH".into(),
        headers: Vec::new(),
        body: Some(b"dropped".to_vec()),
    });
    assert_eq!(wait_for(&receiver).unwrap().body, b"GET /echo  |");

    let (receiver, _) = fetch(FetchRequest {
        url: format!("http://127.0.0.1:{port}/nothing"),
        method: "GET".into(),
        ..FetchRequest::default()
    });
    let missing = wait_for(&receiver).unwrap();
    assert_eq!(
        (missing.status, missing.reason.as_str()),
        (404, "Not Found")
    );
    assert_eq!(missing.body, b"Not Found");

    // An abort ends a request the server never answers.
    let (receiver, abort) = fetch(FetchRequest {
        url: format!("http://127.0.0.1:{port}/hang"),
        method: "GET".into(),
        ..FetchRequest::default()
    });
    while lock(&held).is_empty() {
        thread::sleep(Duration::from_millis(5));
    }
    abort.unwrap()();
    assert_eq!(
        wait_for(&receiver).unwrap_err(),
        "Connection handling canceled"
    );

    server.stop();
    // A port nothing listens on; the freed server port may be taken by
    // another test's server.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (receiver, _) = fetch(FetchRequest {
        url: format!("http://127.0.0.1:{closed}/echo"),
        method: "GET".into(),
        ..FetchRequest::default()
    });
    assert_eq!(
        wait_for(&receiver).unwrap_err(),
        "Could not establish connection"
    );
}

#[test]
fn exec_collects_output_and_spawned_processes_can_be_killed() {
    if !curl_available() {
        return;
    }
    let (mut server, held) = serve(None);
    let port = server.port();
    server.add_virtual_file("/big", vec![b'x'; MAX_OUTPUT + 10], "text/plain");
    let platform = NativePlatform::with_storage(None);
    let exec = |args: &[&str]| {
        let (sender, receiver) = mpsc::channel();
        let abort = platform.exec(
            ProcessRequest {
                program: "curl".into(),
                args: args.iter().map(|arg| arg.to_string()).collect(),
                cwd: None,
            },
            Box::new(move |result| sender.send(result).unwrap()),
        );
        (receiver, abort)
    };
    let url = |path: &str| format!("http://127.0.0.1:{port}{path}");

    // Standard output and error are merged; the exit code comes through.
    let (receiver, _) = exec(&["-sS", "-H", "X-Test: out", &url("/echo")]);
    let output = wait_for(&receiver).unwrap();
    assert_eq!(output.exit_code, 0);
    assert_eq!(output.output, b"GET /echo  out|");
    let (receiver, _) = exec(&["-sS", "--proto", "=https", &url("/echo")]);
    let output = wait_for(&receiver).unwrap();
    assert_eq!(output.exit_code, 1);
    assert!(String::from_utf8_lossy(&output.output).contains("curl"));

    let (receiver, _) = exec(&["-sS", &url("/big")]);
    assert_eq!(wait_for(&receiver).unwrap_err(), OUTPUT_LIMIT);

    let (receiver, abort) = exec(&["-sS", &url("/hang")]);
    while lock(&held).is_empty() {
        thread::sleep(Duration::from_millis(5));
    }
    abort.unwrap()();
    assert!(wait_for(&receiver).unwrap().exit_code != 0);
    lock(&held).clear();

    let (sender, receiver) = mpsc::channel();
    platform.exec(
        ProcessRequest {
            program: "pixelee-no-such-program".into(),
            ..ProcessRequest::default()
        },
        Box::new(move |result| sender.send(result).unwrap()),
    );
    let error = wait_for(&receiver).unwrap_err();
    assert!(
        error.starts_with("child_process.exec: pixelee-no-such-program: "),
        "{error}"
    );

    let mut child = platform
        .spawn_process(ProcessRequest {
            program: "curl".into(),
            args: vec!["-sS".into(), url("/hang")],
            cwd: Some(std::env::temp_dir()),
        })
        .unwrap();
    assert!(child.pid() > 0);
    assert_eq!(child.exit_code(), None);
    assert!(child.kill());
    while child.exit_code().is_none() {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!child.kill());
    assert!(
        platform
            .spawn_process(ProcessRequest {
                program: "pixelee-no-such-program".into(),
                ..ProcessRequest::default()
            })
            .is_err()
    );
    assert!(platform.has_processes());
    server.stop();
}

#[test]
fn curl_arguments_and_headers_parse_like_libresprite() {
    let request = FetchRequest {
        url: "https://example.com/a?b".into(),
        method: "PUT".into(),
        headers: vec![("A".into(), "1".into()), ("Empty".into(), String::new())],
        body: None,
    };
    let args = curl_args(&request, "PUT", Path::new("out.bin"), true);
    let joined = args.join(" ");
    assert!(
        joined.contains("-X PUT -D - -o out.bin --data-binary @-"),
        "{joined}"
    );
    assert!(joined.contains("-H A: 1 -H Empty; -H Expect: --url https://example.com/a?b"));
    assert!(joined.contains("--proto =http,https"));
    let own_expect = FetchRequest {
        headers: vec![("expect".into(), "x".into())],
        ..request
    };
    let args = curl_args(&own_expect, "GET", Path::new("o"), false);
    assert_eq!(
        args.iter().filter(|arg| arg.starts_with("Expect")).count(),
        0
    );
    assert!(!args.contains(&"--data-binary".to_string()));

    let head = parse_head(
        b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 418 I'm a teapot\r\nA: 1\r\nB:two words \r\n\r\n",
    )
    .unwrap();
    assert_eq!(head.status, 418);
    assert_eq!(head.reason, "I'm a teapot");
    assert_eq!(
        head.headers,
        vec![("A".into(), "1".into()), ("B".into(), "two words".into())]
    );
    assert!(parse_head(b"garbage").is_none());

    assert_eq!(curl_error(Some(7)), "Could not establish connection");
    assert_eq!(curl_error(Some(28)), "Connection timed out");
    assert_eq!(curl_error(Some(60)), "SSL server verification failed");
    assert_eq!(curl_error(None), "Unknown");

    assert_eq!(decode("a%20b+c%zz%4", false), "a b+c%zz%4");
    assert_eq!(decode("a+b%2B", true), "a b+");
    assert_eq!(
        parse_query("x=1&&y&z=a%3Db"),
        vec![
            ("x".into(), "1".into()),
            ("y".into(), String::new()),
            ("z".into(), "a=b".into())
        ]
    );
    assert_eq!(mime(".jpeg"), Some("image/jpeg"));
    assert_eq!(mime(".md"), None);
}

#[test]
fn paths_come_from_the_system() {
    let dir = tempfile::tempdir().unwrap();
    let platform = NativePlatform::with_storage(Some(dir.path().to_path_buf()));
    assert_eq!(platform.storage_dir().as_deref(), Some(dir.path()));
    assert_eq!(
        platform.executable_path(),
        std::env::current_exe().unwrap().display().to_string()
    );
    let (sender, receiver) = mpsc::channel();
    platform.spawn(Box::new(move || {
        sender.send(thread::current().id()).unwrap()
    }));
    assert_ne!(wait_for(&receiver), thread::current().id());
}

#[test]
fn servers_on_localhost_listen_on_loopback_only() {
    let address = bind_address("localhost", 9000).unwrap();
    assert_eq!(address, SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 9000));
    assert!(bind_address("LocalHost", 0).unwrap().ip().is_loopback());
}

#[test]
fn a_process_started_after_an_abort_is_not_kept() {
    if !curl_available() {
        return;
    }
    let slot = Mutex::new(Slot {
        child: None,
        aborted: true,
    });
    let child = command("curl", &["--version".into()], None)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(!hold(&slot, child));
    assert!(lock(&slot).child.is_none());
}

#[test]
fn closed_connections_are_not_held_open_by_spawned_processes() {
    if !curl_available() {
        return;
    }
    let (mut server, held) = serve(None);
    let port = server.port();
    let waiting = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .write_all(b"GET /hang HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let started = Instant::now();
        let mut reply = Vec::new();
        (
            stream.read_to_end(&mut reply).map(|_| reply),
            started.elapsed(),
        )
    });
    while lock(&held).is_empty() {
        thread::sleep(Duration::from_millis(5));
    }
    // A process started while the request is open, and still running when
    // it is answered.
    let mut child = command(
        "curl",
        &["-sS".into(), format!("http://127.0.0.1:{port}/hang")],
        None,
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .unwrap();
    while lock(&held).len() < 2 {
        thread::sleep(Duration::from_millis(5));
    }
    let first = lock(&held).remove(0);
    first(None);
    let (reply, elapsed) = waiting.join().unwrap();
    assert_eq!(reply.unwrap(), b"");
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    for respond in lock(&held).drain(..) {
        respond(None);
    }
    let _ = child.wait();
    server.stop();
}

#[test]
fn a_stopped_server_frees_its_port() {
    // Outside the automatic range, so no other test's server takes it.
    let port = 9150;
    let start = || {
        NativePlatform::with_storage(None).serve(
            ServeOptions {
                host: "localhost".into(),
                port,
                ..ServeOptions::default()
            },
            handler(Arc::default()),
        )
    };
    let mut server = start().unwrap();
    assert!(lock(&PORTS).contains(&port));
    server.stop();
    assert!(!lock(&PORTS).contains(&port));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    let mut again = start().unwrap();
    again.stop();
}
