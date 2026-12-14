// SPDX-License-Identifier: GPL-2.0-only

use super::*;
use pixelee_core::Depth;
use std::sync::mpsc::RecvTimeoutError;
use std::thread::ThreadId;
use std::time::Instant;

const WAIT: Duration = Duration::from_secs(30);

fn target(width: u16) -> Target {
    Target {
        sprite: Some(Sprite::blank(width, 4, Depth::Rgba).unwrap()),
        ..Target::default()
    }
}

fn job(script: Option<&str>, source: &str, target: Target) -> Run {
    Run {
        source: source.as_bytes().to_vec(),
        name: script.unwrap_or("typed").into(),
        script: script.map(PathBuf::from),
        access: Access::default(),
        headless: false,
        storage: BTreeMap::new(),
        console: None,
        target,
        cancel: Arc::default(),
    }
}

fn wait(outcome: Receiver<Outcome>) -> Outcome {
    outcome
        .recv_timeout(WAIT)
        .expect("the scripting thread answers")
}

fn run(scripts: &ScriptThread, script: &str, source: &str, target: Target) -> Outcome {
    wait(scripts.run(job(Some(script), source, target)))
}

fn send(scripts: &ScriptThread, script: &str, name: &str, target: Target) -> Outcome {
    let event = vec![Event::Str(name.into())];
    wait(scripts.dispatch(Path::new(script), event, target, Arc::default()))
}

fn layer_name(outcome: Outcome) -> String {
    outcome.unwrap().unwrap().sprite.layers()[0]
        .name()
        .to_owned()
}

/// Counts events in a global and names the layer after the count.
const COUNTER: &str = r#"
    var count = 0;
    setEventHandler((name) => {
        if (name === "init") return;
        count += 1;
        app.activeSprite.layer(0).name = name + " " + count;
    });
"#;

#[test]
fn one_thread_runs_every_script() {
    let scripts = ScriptThread::start().unwrap();
    let (sender, threads) = channel::<ThreadId>();
    for script in ["one.js", "two.js", "three.js"] {
        let sender = sender.clone();
        let mut run = job(Some(script), "console.log('ran');", target(4));
        run.console = Some(Box::new(move |_: &str| {
            let _ = sender.send(std::thread::current().id());
        }));
        wait(scripts.run(run)).unwrap();
    }
    let seen: Vec<ThreadId> = threads.try_iter().collect();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|thread| *thread == seen[0]));
    assert_ne!(seen[0], std::thread::current().id());
    assert_eq!(
        scripts.loaded(),
        ["one.js", "three.js", "two.js"].map(PathBuf::from)
    );
    assert!(scripts.stop(WAIT));
}

#[test]
fn a_script_keeps_its_globals_between_events_and_others_keep_theirs() {
    let scripts = ScriptThread::start().unwrap();
    run(&scripts, "a.js", COUNTER, target(4)).unwrap();
    run(&scripts, "b.js", COUNTER, target(4)).unwrap();
    assert_eq!(
        layer_name(send(&scripts, "a.js", "click", target(4))),
        "click 1"
    );
    assert_eq!(
        layer_name(send(&scripts, "a.js", "click", target(4))),
        "click 2"
    );
    assert_eq!(
        layer_name(send(&scripts, "b.js", "other", target(4))),
        "other 1"
    );
    assert_eq!(
        layer_name(send(&scripts, "a.js", "click", target(4))),
        "click 3"
    );
    assert!(scripts.stop(WAIT));
}

#[test]
fn each_event_works_on_the_document_it_is_sent_with() {
    let scripts = ScriptThread::start().unwrap();
    let source = "setEventHandler((name) => { if (app.activeSprite) app.activeSprite.layer(0).name = name + ' ' + app.activeSprite.width; });";
    run(&scripts, "size.js", source, target(4)).unwrap();
    assert_eq!(
        layer_name(send(&scripts, "size.js", "first", target(8))),
        "first 8"
    );
    assert_eq!(
        layer_name(send(&scripts, "size.js", "then", target(16))),
        "then 16"
    );
    // Without a document the handler sees none and nothing comes back.
    assert_eq!(
        send(&scripts, "size.js", "none", Target::default()).unwrap(),
        None
    );
    assert!(scripts.stop(WAIT));
}

#[test]
fn a_rerun_replaces_the_environment() {
    let scripts = ScriptThread::start().unwrap();
    run(&scripts, "count.js", COUNTER, target(4)).unwrap();
    send(&scripts, "count.js", "click", target(4)).unwrap();
    assert_eq!(
        layer_name(send(&scripts, "count.js", "click", target(4))),
        "click 2"
    );
    run(&scripts, "count.js", COUNTER, target(4)).unwrap();
    assert_eq!(
        layer_name(send(&scripts, "count.js", "click", target(4))),
        "click 1"
    );
    assert!(scripts.stop(WAIT));
}

#[test]
fn pending_critical_work_blocks_a_rerun_and_a_forget() {
    let scripts = ScriptThread::start().unwrap();
    let source = "var kept = 'old'; setEventHandler((name) => { if (name !== 'init') app.activeSprite.layer(0).name = kept; }); app.transaction(() => new Promise(() => {}));";
    let error = run(&scripts, "stuck.js", source, target(4)).unwrap_err();
    assert!(
        error.ends_with("script finished with a pending promise"),
        "{error}"
    );
    let expected = "Script has pending critical work, re-run it later: stuck.js";
    assert_eq!(
        run(&scripts, "stuck.js", "var kept = 'new';", target(4)).unwrap_err(),
        expected
    );
    assert_eq!(scripts.forget(Path::new("stuck.js")).unwrap_err(), expected);
    // The running instance keeps working.
    assert_eq!(
        layer_name(send(&scripts, "stuck.js", "go", target(4))),
        "old"
    );
    // App exit drops it anyway.
    assert!(scripts.stop(WAIT));
}

#[test]
fn forgetting_a_script_drops_its_environment() {
    let scripts = ScriptThread::start().unwrap();
    run(&scripts, "gone.js", COUNTER, target(4)).unwrap();
    scripts.forget(Path::new("gone.js")).unwrap();
    assert!(scripts.loaded().is_empty());
    assert_eq!(
        send(&scripts, "gone.js", "click", target(4)).unwrap_err(),
        "gone.js: the script is not loaded"
    );
    // Forgetting what is not loaded is not an error.
    scripts.forget(Path::new("gone.js")).unwrap();
    assert!(scripts.stop(WAIT));
}

#[test]
fn a_failed_run_keeps_what_it_set_up() {
    let scripts = ScriptThread::start().unwrap();
    let source = "setEventHandler((name) => { if (name !== 'init') app.activeSprite.layer(0).name = 'still here'; }); throw new Error('late failure');";
    let error = run(&scripts, "half.js", source, target(4)).unwrap_err();
    assert!(error.starts_with("half.js: "), "{error}");
    assert!(error.contains("late failure"), "{error}");
    assert_eq!(
        layer_name(send(&scripts, "half.js", "go", target(4))),
        "still here"
    );
    assert!(scripts.stop(WAIT));
}

#[test]
fn runs_without_a_file_are_not_kept() {
    let scripts = ScriptThread::start().unwrap();
    let outcome = wait(scripts.run(job(
        None,
        "app.activeSprite.layer(0).name = 'typed';",
        target(4),
    )));
    assert_eq!(layer_name(outcome), "typed");
    assert!(scripts.loaded().is_empty());
    assert!(scripts.stop(WAIT));
}

#[test]
fn requests_queue_behind_a_running_activation_in_order() {
    let scripts = ScriptThread::start().unwrap();
    run(&scripts, "count.js", COUNTER, target(4)).unwrap();
    // A slow run, then events for another script: none blocks the caller,
    // and they are answered in the order they were sent.
    let started = Instant::now();
    let slow = scripts.run(job(
        Some("slow.js"),
        "setTimeout(() => { app.activeSprite.layer(0).name = 'slow'; }, 100);",
        target(4),
    ));
    let first = scripts.dispatch(
        Path::new("count.js"),
        vec![Event::Str("a".into())],
        target(4),
        Arc::default(),
    );
    let second = scripts.dispatch(
        Path::new("count.js"),
        vec![Event::Str("b".into())],
        target(4),
        Arc::default(),
    );
    assert!(started.elapsed() < Duration::from_millis(100));
    assert_eq!(
        first.recv_timeout(Duration::from_millis(10)),
        Err(RecvTimeoutError::Timeout)
    );
    assert_eq!(layer_name(wait(slow)), "slow");
    assert_eq!(layer_name(wait(first)), "a 1");
    assert_eq!(layer_name(wait(second)), "b 2");
    assert!(scripts.stop(WAIT));
}

#[test]
fn a_stop_cancels_the_running_activation_and_answers_the_queue() {
    let scripts = ScriptThread::start().unwrap();
    let forever = scripts.run(job(
        Some("forever.js"),
        "setInterval(() => {}, 5);",
        target(4),
    ));
    let queued = scripts.run(job(Some("queued.js"), "var x = 1;", target(4)));
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    assert!(scripts.stop(WAIT));
    assert!(started.elapsed() < Duration::from_secs(2));
    let error = wait(forever).unwrap_err();
    assert!(error.ends_with("script cancelled"), "{error}");
    assert_eq!(
        wait(queued).unwrap_err(),
        "the scripting thread has stopped"
    );
}

#[test]
fn a_cancelled_event_leaves_the_script_loaded() {
    let scripts = ScriptThread::start().unwrap();
    let source = "var calls = 0; setEventHandler((name) => { if (name === 'init') return; calls += 1; if (name === 'spin') setInterval(() => {}, 5); else app.activeSprite.layer(0).name = 'calls ' + calls; });";
    run(&scripts, "spin.js", source, target(4)).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let spinning = scripts.dispatch(
        Path::new("spin.js"),
        vec![Event::Str("spin".into())],
        target(4),
        cancel.clone(),
    );
    std::thread::sleep(Duration::from_millis(50));
    cancel.store(true, Ordering::SeqCst);
    let error = wait(spinning).unwrap_err();
    assert!(error.ends_with("script cancelled"), "{error}");
    assert_eq!(
        layer_name(send(&scripts, "spin.js", "next", target(4))),
        "calls 2"
    );
    assert!(scripts.stop(WAIT));
}

#[test]
fn a_stop_cancels_a_running_event() {
    let scripts = ScriptThread::start().unwrap();
    let source = "setEventHandler((name) => { if (name === 'spin') setInterval(() => {}, 5); });";
    run(&scripts, "spin.js", source, target(4)).unwrap();
    let spinning = scripts.dispatch(
        Path::new("spin.js"),
        vec![Event::Str("spin".into())],
        target(4),
        Arc::default(),
    );
    std::thread::sleep(Duration::from_millis(50));
    assert!(scripts.stop(WAIT));
    let error = wait(spinning).unwrap_err();
    assert!(error.ends_with("script cancelled"), "{error}");
}

#[test]
fn event_arguments_keep_their_types_and_values() {
    let scripts = ScriptThread::start().unwrap();
    let source = "setEventHandler((...args) => { if (args[0] === 'init') return; app.activeSprite.layer(0).name = JSON.stringify(args); });";
    run(&scripts, "args.js", source, target(4)).unwrap();
    let outcome = wait(scripts.dispatch(
        Path::new("args.js"),
        vec![
            Event::Str("args".into()),
            Event::Num(2.5),
            Event::Bool(true),
        ],
        target(4),
        Arc::default(),
    ));
    assert_eq!(layer_name(outcome), r#"["args",2.5,true]"#);
    assert!(scripts.stop(WAIT));
}

#[test]
fn a_target_takes_the_current_layer_unless_headless() {
    let mut sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    let bottom = sprite.layers()[0].id();
    sprite
        .add_layer(pixelee_core::Layer::image("Top"), 0)
        .unwrap();
    let mut document = Document::new(pixelee_codecs::Project::new(sprite));
    document.set_layer(bottom);
    assert_eq!(Target::of(Some(&document), None, false).layer, Some(bottom));
    // Like a LibreSprite batch run, a headless script starts on its own layer.
    assert_eq!(Target::of(Some(&document), None, true).layer, None);
}

/// Waits for the dialog changes the thread hands over.
fn presented(scripts: &ScriptThread) -> Vec<Presented> {
    let deadline = Instant::now() + WAIT;
    loop {
        let presented = scripts.take_presented();
        if !presented.is_empty() || Instant::now() > deadline {
            return presented;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn opened(scripts: &ScriptThread) -> (PathBuf, pixelee_scripting::DialogView) {
    let mut presented = presented(scripts);
    assert_eq!(presented.len(), 1, "{presented:?}");
    let Presented { script, changes } = presented.remove(0);
    match changes.as_slice() {
        [pixelee_scripting::DialogChange::Open(view)] => (script, view.clone()),
        other => panic!("{other:?}"),
    }
}

const NAMER: &str = r#"
    var d = app.createDialog("namer");
    var name = d.addEntry("Name:", "name");
    d.addButton("Apply", "apply");
    setEventHandler((event) => {
        if (event === "apply_click") app.activeSprite.layer(0).name = name.value;
    });
"#;

#[test]
fn a_dialog_answers_input_on_the_thread_against_the_document_sent() {
    use pixelee_scripting::{DialogAction, DialogInput, InputValue};
    let scripts = ScriptThread::start().unwrap();
    run(&scripts, "namer.js", NAMER, target(4)).unwrap();
    let (script, view) = opened(&scripts);
    assert_eq!(script, Path::new("namer.js"));
    let input = |action| DialogInput {
        dialog: view.id,
        action,
    };
    let send = |action, target| wait(scripts.input(&script, input(action), target, Arc::default()));
    send(
        DialogAction::Change(1, InputValue::Text("Ada".into())),
        target(4),
    )
    .unwrap();
    assert_eq!(layer_name(send(DialogAction::Click(2), target(8))), "Ada");
    // Input after the script is gone runs nothing.
    scripts.forget(&script).unwrap();
    assert_eq!(
        scripts.take_presented().len(),
        1,
        "forgetting closes the dialog"
    );
    assert!(send(DialogAction::Click(2), target(4)).unwrap().is_none());
    assert!(scripts.stop(WAIT));
}

#[test]
fn only_loaded_scripts_with_a_window_show_dialogs() {
    let scripts = ScriptThread::start().unwrap();
    run(&scripts, "first.js", NAMER, target(4)).unwrap();
    let (_, first) = opened(&scripts);
    // A rerun closes the old environment's dialogs and opens new ones.
    run(&scripts, "first.js", NAMER, target(4)).unwrap();
    let changes: Vec<_> = presented(&scripts)
        .into_iter()
        .flat_map(|presented| presented.changes)
        .collect();
    assert!(matches!(
        changes.as_slice(),
        [
            pixelee_scripting::DialogChange::Close(closed),
            pixelee_scripting::DialogChange::Open(_)
        ] if *closed == first.id
    ));
    // Typed scripts and batch runs never show one.
    wait(scripts.run(job(None, NAMER, target(4)))).unwrap();
    let mut batch = job(Some("batch.js"), NAMER, target(4));
    batch.headless = true;
    wait(scripts.run(batch)).unwrap();
    assert!(scripts.take_presented().is_empty());
    assert!(scripts.stop(WAIT));
}

#[test]
fn runs_events_and_dialog_input_hand_back_the_steps_they_marked() {
    use pixelee_scripting::{DialogAction, DialogInput};
    let scripts = ScriptThread::start().unwrap();
    let source = r#"
        const name = (text) => { app.activeSprite.layer(0).name = text; };
        app.beginStep("Run One");
        name("one");
        app.beginStep("Run Two");
        name("two");
        const dialog = app.createDialog("steps");
        dialog.addButton("Go", "b");
        setEventHandler((event) => {
            if (event === "go") { name("went"); app.beginStep("After"); name("after"); }
            if (event === "b_click") { app.beginStep("Clicked"); name("clicked"); }
        });
    "#;
    let ran = run(&scripts, "steps.js", source, target(4))
        .unwrap()
        .unwrap();
    assert_eq!(ran.sprite.layers()[0].name(), "two");
    let labels: Vec<_> = ran.earlier.iter().map(|(label, _)| label.clone()).collect();
    assert_eq!(labels, [None, Some("Run One".to_owned())]);
    assert_eq!(ran.label.as_deref(), Some("Run Two"));

    let went = send(&scripts, "steps.js", "go", target(4))
        .unwrap()
        .unwrap();
    assert_eq!(went.earlier.len(), 1);
    assert_eq!(went.earlier[0].1.layers()[0].name(), "went");
    assert_eq!(went.label.as_deref(), Some("After"));

    let (script, view) = opened(&scripts);
    let input = DialogInput {
        dialog: view.id,
        action: DialogAction::Click(0),
    };
    let clicked = wait(scripts.input(&script, input, target(4), Arc::default()))
        .unwrap()
        .unwrap();
    assert_eq!(clicked.sprite.layers()[0].name(), "clicked");
    assert_eq!(clicked.label.as_deref(), Some("Clicked"));
    assert!(scripts.stop(WAIT));
}

#[test]
fn events_and_dialog_input_draw_with_the_presets_of_their_target() {
    use pixelee_scripting::{DialogAction, DialogInput};
    let blue = [0, 0, 255, 255];
    let presets = || {
        let mut target = target(4);
        target.tools.foreground = blue;
        target
    };
    let pixel = |outcome: Outcome| {
        let sprite = outcome.unwrap().unwrap().sprite;
        let layer = sprite.layers()[0].id();
        let image = sprite.image(0, layer).unwrap();
        <[u8; 4]>::try_from(image.pixel(1, 0).unwrap()).unwrap()
    };
    let scripts = ScriptThread::start().unwrap();
    let source = r#"
        const dialog = app.createDialog("draw");
        dialog.addButton("Draw", "b");
        setEventHandler((event) => {
            if (event === "go" || event === "b_click") tools.line({x1: 0, y1: 0, x2: 3, y2: 0});
        });
    "#;
    run(&scripts, "draw.js", source, presets()).unwrap();
    assert_eq!(pixel(send(&scripts, "draw.js", "go", presets())), blue);
    let (script, view) = opened(&scripts);
    let input = DialogInput {
        dialog: view.id,
        action: DialogAction::Click(0),
    };
    assert_eq!(
        pixel(wait(scripts.input(
            &script,
            input,
            presets(),
            Arc::default()
        ))),
        blue
    );
    assert!(scripts.stop(WAIT));
}
