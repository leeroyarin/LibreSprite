use super::*;
use crate::scripting::{Job, grants};
use pixelee_core::{Depth, Image, LayerFlag};
use pixelee_scripting::Access;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;

/// Held by the tests that read the shared thread's dialog changes, which
/// taking drains for every script.
#[cfg(feature = "desktop")]
static PRESENTED: Mutex<()> = Mutex::new(());

/// A fresh folder for one test.
fn folder(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!(
        "pixelee-formats-{}-{name}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Runs `source` as the script file `name` in `folder`, keeping its
/// environment, and returns its canonical path.
fn load(folder: &Path, name: &str, source: &str, headless: bool) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, source).unwrap();
    load_file(&path, headless, BTreeMap::new())
}

fn load_file(path: &Path, headless: bool, storage: BTreeMap<String, String>) -> PathBuf {
    let script = grants::canonical(path);
    let mut job = Job::new(
        std::fs::read(path).unwrap(),
        path.display().to_string(),
        None,
        None,
        headless,
        storage,
    );
    job.access = Access::Unrestricted;
    job.script = Some(script.clone());
    job.run().unwrap();
    script
}

fn rgba(width: u16, height: u16, pixels: &[[u8; 4]]) -> Sprite {
    let bytes = pixels.iter().flatten().copied().collect();
    Sprite::from_image(Image::from_bytes(width, height, Depth::Rgba, bytes).unwrap()).unwrap()
}

fn loaded(path: &Path) -> Sprite {
    start_load(path)
        .expect("a script format")
        .wait()
        .unwrap_or_else(|error| panic!("{error}"))
        .expect("a sprite")
}

/// A save's result, without a sprite to print.
fn saved(job: Option<FormatJob>) -> Result<(), String> {
    job.expect("a script format")
        .wait()
        .map(|sprite| assert!(sprite.is_none()))
}

fn error(job: Option<FormatJob>) -> String {
    match job.expect("a script format").wait() {
        Err(error) => error,
        Ok(_) => panic!("the request succeeded"),
    }
}

#[test]
fn codec_events_carry_the_request_the_file_and_its_bytes() {
    let folder = folder("events");
    load(
        &folder,
        "codec.js",
        r#"file.registerFormat({name: "Test", extensions: "tsta", load: true, save: true});
setEventHandler((name, id, path, payload) => {
  if (name === "format_load") {
    const ok = typeof id === "number" && path.endsWith("in.tsta") && payload instanceof Uint8Array;
    file.onLoad(id, {width: 1, height: 1, format: ok ? "RGB" : "RGBA", data: payload});
  }
});"#,
        true,
    );
    let input = folder.join("in.tsta");
    std::fs::write(&input, [1, 2, 3]).unwrap();
    let sprite = loaded(&input);
    assert_eq!(
        sprite.image(0, sprite.layers()[0].id()).unwrap().to_bytes(),
        [1, 2, 3, 255]
    );
    // RGB has no alpha, so it loads as a background layer.
    assert!(sprite.layers()[0].flags().contains(LayerFlag::Background));
}

#[test]
fn a_codec_that_never_replies_times_out_after_its_activation() {
    let folder = folder("timeout");
    load(
        &folder,
        "silent.js",
        r#"file.registerFormat({name: "Silent", extensions: "tstb", load: true});
setEventHandler(() => {});"#,
        true,
    );
    let input = folder.join("a.tstb");
    std::fs::write(&input, b"x").unwrap();
    let started = Instant::now();
    assert_eq!(
        error(start_load(&input)),
        "Error: format codec did not reply (timeout)"
    );
    assert!(started.elapsed() >= WATCHDOG - Duration::from_millis(100));
}

#[test]
fn reset_watchdog_keeps_a_slow_codec_alive() {
    let folder = folder("slow");
    load(
        &folder,
        "slow.js",
        r#"file.registerFormat({name: "Slow", extensions: "tstc", load: true});
setEventHandler((name, id, path, payload) => {
  if (name !== "format_load") return;
  const keep = setInterval(() => file.resetWatchdog(id), 400);
  setTimeout(() => {
    clearInterval(keep);
    file.onLoad(id, {frames: [{width: 1, height: 1, format: "RGBA", data: new Uint8Array([9, 8, 7, 6])}]});
  }, 2600);
});"#,
        true,
    );
    let input = folder.join("a.tstc");
    std::fs::write(&input, b"x").unwrap();
    let sprite = loaded(&input);
    assert_eq!(
        sprite.image(0, sprite.layers()[0].id()).unwrap().to_bytes(),
        [9, 8, 7, 6]
    );
}

#[test]
fn a_codec_that_waits_without_resetting_runs_out_while_its_loop_waits() {
    let folder = folder("late");
    load(
        &folder,
        "late.js",
        r#"file.registerFormat({name: "Late", extensions: "tstd", load: true});
setEventHandler((name, id) => {
  if (name === "format_load")
    setTimeout(() => file.onLoad(id, {width: 1, height: 1, format: "RGBA", data: new Uint8Array(4)}), 3000);
});"#,
        true,
    );
    let input = folder.join("a.tstd");
    std::fs::write(&input, b"x").unwrap();
    let started = Instant::now();
    assert_eq!(
        error(start_load(&input)),
        "Error: format codec did not reply (timeout)"
    );
    // The activation's own loop expired it, before the late reply.
    assert!(started.elapsed() < Duration::from_millis(2900));
}

#[test]
fn codec_errors_and_handler_errors_fail_the_request() {
    let folder = folder("errors");
    load(
        &folder,
        "errors.js",
        r#"file.registerFormat({name: "Errors", extensions: "tste,tstf,tstr", load: true});
setEventHandler((name, id, path) => {
  if (name !== "format_load") return;
  if (path.endsWith(".tste")) file.onLoadError(id, "bad header");
  else if (path.endsWith(".tstr")) file.onLoad(id, new Uint8Array([1, 2]));
  else throw new Error("handler broke");
});"#,
        true,
    );
    let input = folder.join("a.tste");
    std::fs::write(&input, b"x").unwrap();
    assert_eq!(error(start_load(&input)), "Error: bad header");
    let input = folder.join("a.tstf");
    std::fs::write(&input, b"x").unwrap();
    let message = error(start_load(&input));
    assert!(message.contains("handler broke"), "{message}");
    let input = folder.join("a.tstr");
    std::fs::write(&input, b"x").unwrap();
    assert_eq!(
        error(start_load(&input)),
        "format codec: expected { frames: [...] }"
    );
    assert_eq!(
        saved(start_save(&rgba(1, 1, &[[0; 4]]), &folder.join("out.tste"))),
        Err("Pixelee Studio can't save \"tste\" files".into())
    );
    assert_eq!(
        error(start_load(&folder.join("missing.tste"))),
        format!(
            "Error reading file \"{}\"",
            folder.join("missing.tste").display()
        )
    );
}

#[test]
fn saves_write_the_reply_and_check_its_type() {
    let folder = folder("save");
    load(
        &folder,
        "save.js",
        r#"file.registerFormat({name: "Save", extensions: "tstg,tsth,tsti", load: false, save: true});
setEventHandler((name, id, path, frames) => {
  if (name !== "format_save") return;
  const f = frames[0];
  if (path.endsWith(".tstg"))
    file.onSave(id, new Uint8Array([frames.length, f.width, f.height, f.format.length, ...f.data]));
  else if (path.endsWith(".tsth")) file.onSave(id, {not: "bytes"});
  else file.onSaveError(id, "disk full");
});"#,
        true,
    );
    let sprite = rgba(1, 1, &[[10, 20, 30, 40]]);
    let output = folder.join("out.tstg");
    assert_eq!(saved(start_save(&sprite, &output)), Ok(()));
    assert_eq!(
        std::fs::read(&output).unwrap(),
        [1, 1, 1, 4, 10, 20, 30, 40]
    );
    assert_eq!(
        saved(start_save(&sprite, &folder.join("out.tsth"))),
        Err("format codec: the save reply must be a byte array".into())
    );
    let failed = folder.join("out.tsti");
    assert_eq!(
        saved(start_save(&sprite, &failed)),
        Err("Error: disk full".into())
    );
    assert!(!failed.exists());
    assert_eq!(
        error(start_load(&output)),
        "Pixelee Studio can't open \"tstg\" files"
    );
}

#[test]
fn built_in_formats_come_first_and_registering_again_replaces() {
    let folder = folder("registry");
    let script = load(
        &folder,
        "registry.js",
        r#"file.registerFormat({name: "Mine", extensions: "png,tstj,TSTU", load: true});"#,
        true,
    );
    assert!(format_for(Path::new("a.png")).is_none());
    let format = format_for(Path::new("a.TSTJ")).expect("case-insensitive");
    assert_eq!(format.script, script);
    assert_eq!(format.name, "Mine");
    assert!(
        format_for(Path::new("a.tstu")).is_some(),
        "case-insensitive"
    );
    std::fs::write(
        folder.join("registry.js"),
        r#"file.registerFormat({name: "Mine", extensions: "tstk", save: true});"#,
    )
    .unwrap();
    load_file(&folder.join("registry.js"), true, BTreeMap::new());
    assert!(format_for(Path::new("a.tstj")).is_none());
    let format = format_for(Path::new("a.tstk")).unwrap();
    assert!(!format.load && format.save);
    assert_eq!(
        formats()
            .iter()
            .filter(|format| format.script == script)
            .count(),
        1
    );
}

#[test]
fn the_scripting_thread_never_waits_for_itself() {
    let folder = folder("self");
    load(
        &folder,
        "self.js",
        r#"file.registerFormat({name: "Self", extensions: "tstl", load: true});"#,
        true,
    );
    let input = folder.join("a.tstl");
    std::fs::write(&input, b"x").unwrap();
    let message = std::thread::Builder::new()
        .name(SCRIPT_THREAD.into())
        .spawn(move || error(start_load(&input)))
        .unwrap()
        .join()
        .unwrap();
    assert!(
        message.ends_with("a script format cannot be used from a script"),
        "{message}"
    );
}

#[test]
fn sweep_fails_only_requests_whose_watchdog_ran_out() {
    // A table of its own, so other tests' requests are left alone.
    let mut requests = Requests {
        next: i32::MAX,
        waiting: BTreeMap::new(),
    };
    let (armed, armed_reply) = requests.create();
    let (waiting, waiting_reply) = requests.create();
    assert_eq!((armed, waiting), (i32::MAX, 1), "IDs wrap to 1");
    let now = Instant::now();
    assert!(requests.arm(armed, now));
    requests.sweep(now + WATCHDOG - Duration::from_millis(1));
    assert!(armed_reply.try_recv().is_err(), "not yet due");
    requests.sweep(now + WATCHDOG);
    assert_eq!(
        armed_reply.try_recv(),
        Ok(CodecReply::Error(TIMEOUT.into()))
    );
    assert!(
        waiting_reply.try_recv().is_err(),
        "an unarmed request has no deadline"
    );
    assert!(!requests.arm(armed, now));
    assert!(requests.arm(waiting, now));
}

#[test]
fn cancel_all_fails_every_waiting_request() {
    let mut requests = Requests {
        next: 1,
        waiting: BTreeMap::new(),
    };
    let (_, first) = requests.create();
    let (_, second) = requests.create();
    requests.cancel_all();
    assert!(requests.waiting.is_empty());
    for reply in [first, second] {
        assert_eq!(
            reply.try_recv(),
            Ok(CodecReply::Error(SHUTTING_DOWN.into()))
        );
    }
}

/// A codec that keeps a timer after its request is over is stopped, so
/// the scripting thread serves the next request.
#[test]
fn a_finished_or_abandoned_request_stops_its_codec() {
    let folder = folder("linger");
    load(
        &folder,
        "linger.js",
        r#"file.registerFormat({name: "Linger", extensions: "tstp,tstq", load: true});
setEventHandler((name, id, path) => {
  if (name !== "format_load") return;
  setInterval(() => {}, 10);
  if (path.endsWith(".tstp"))
    file.onLoad(id, {width: 1, height: 1, format: "RGBA", data: new Uint8Array(4)});
});"#,
        true,
    );
    let answers = folder.join("a.tstp");
    std::fs::write(&answers, b"x").unwrap();
    loaded(&answers);
    let silent = folder.join("a.tstq");
    std::fs::write(&silent, b"x").unwrap();
    let job = start_load(&silent).unwrap();
    let id = job.id;
    drop(job);
    assert!(!requests().waiting.contains_key(&id), "the request is over");
    let (sender, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(loaded(&answers).width);
    });
    assert_eq!(done.recv_timeout(Duration::from_secs(20)), Ok(1));
}

#[test]
fn replies_settle_their_request_once() {
    let (id, reply) = create();
    assert!(StudioFormats.reset_watchdog(id));
    assert!(StudioFormats.settle(id, CodecReply::Bytes(vec![1])));
    assert_eq!(reply.try_recv(), Ok(CodecReply::Bytes(vec![1])));
    assert!(!StudioFormats.settle(id, CodecReply::Bytes(vec![1])));
    assert!(!StudioFormats.reset_watchdog(id));
}

#[cfg(feature = "desktop")]
fn bundled(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/scripts/formats")
        .join(name)
}

/// The export dialog of c_array.js opens while the save waits, and its
/// Export button, sent as dialog input, finishes the save.
#[cfg(feature = "desktop")]
#[test]
fn dialog_input_reaches_a_codec_that_waits_for_it() {
    use pixelee_scripting::{DialogAction, DialogChange, DialogInput};
    let _presented = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = folder("dialog");
    let script = folder.join("c_array.js");
    std::fs::copy(bundled("c_array.js"), &script).unwrap();
    let script = load_file(&script, false, BTreeMap::new());
    let sprite = rgba(2, 1, &[[1, 2, 3, 255], [16, 32, 48, 128]]);
    let output = folder.join("ship.c");
    let mut job = start_save(&sprite, &output).unwrap();
    let started = Instant::now();
    let view = loop {
        if let Some(ended) = job.poll() {
            panic!("the save ended before the dialog: {:?}", ended.map(|_| ()));
        }
        let opened = thread::take_presented()
            .into_iter()
            .filter(|presented| presented.script == script)
            .flat_map(|presented| presented.changes)
            .find_map(|change| match change {
                DialogChange::Open(view) if view.title == "Export C-Array" => Some(view),
                _ => None,
            });
        if let Some(view) = opened {
            break view;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "no dialog");
        std::thread::sleep(Duration::from_millis(20));
    };
    // The dialog stays open past the watchdog window.
    std::thread::sleep(WATCHDOG + Duration::from_millis(500));
    assert!(job.poll().is_none(), "the watchdog ended the save");
    let export = view
        .widgets
        .iter()
        .position(|widget| widget.name == "export")
        .expect("an Export button");
    let input = DialogInput {
        dialog: view.id,
        action: DialogAction::Click(export),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let applied =
        thread::with_shared(|scripts| scripts.input(&script, input, Target::default(), cancel))
            .unwrap()
            .recv()
            .unwrap();
    assert!(matches!(applied, Ok(None)));
    assert_eq!(saved(Some(job)), Ok(()));
    assert_eq!(
        std::fs::read_to_string(&output).unwrap(),
        "// Generated by LibreSprite (c_array.js)\n\
         /* LS-ARRAY v1 profile=rgba w=2 h=1 frames=1 layout=single */\n\
         \n\
         const unsigned char ship[] = {\n  \
         0x01, 0x02, 0x03, 0xff, 0x10, 0x20, 0x30, 0x80,\n\
         };\n"
    );
}

/// Once a codec request ends, input on its script's dialogs takes the usual
/// way again.
#[cfg(feature = "desktop")]
#[test]
fn dialog_input_after_a_request_reaches_the_script_as_usual() {
    use pixelee_scripting::{DialogAction, DialogChange, DialogInput};
    let _presented = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = folder("after");
    let script = load(
        &folder,
        "after.js",
        r#"file.registerFormat({name: "After", extensions: "tstv", load: true});
setEventHandler((name, id) => {
  if (name === "format_load") {
    const dialog = app.createDialog("after");
    dialog.addButton("Go", "go");
    file.onLoad(id, {width: 1, height: 1, format: "RGBA", data: new Uint8Array(4)});
  } else if (name === "go_click") {
    file.registerFormat({name: "Clicked", extensions: "tstw", load: true});
  }
});"#,
        false,
    );
    let input = folder.join("a.tstv");
    std::fs::write(&input, b"x").unwrap();
    loaded(&input);
    // The dialog shows when the activation ends, just after the reply.
    let started = Instant::now();
    let view = loop {
        let opened = thread::take_presented()
            .into_iter()
            .filter(|presented| presented.script == script)
            .flat_map(|presented| presented.changes)
            .find_map(|change| match change {
                DialogChange::Open(view) => Some(view),
                _ => None,
            });
        if let Some(view) = opened {
            break view;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "no dialog");
        std::thread::sleep(Duration::from_millis(20));
    };
    let go = view
        .widgets
        .iter()
        .position(|widget| widget.name == "go")
        .unwrap();
    let input = DialogInput {
        dialog: view.id,
        action: DialogAction::Click(go),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    thread::with_shared(|scripts| scripts.input(&script, input, Target::default(), cancel))
        .unwrap()
        .recv()
        .unwrap()
        .map(|_| ())
        .unwrap();
    let format = format_for(Path::new("a.tstw")).expect("the click ran");
    assert_eq!(format.name, "Clicked");
}
