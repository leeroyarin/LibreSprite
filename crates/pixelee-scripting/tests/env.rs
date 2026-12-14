// SPDX-License-Identifier: GPL-2.0-only

//! Resident script environments (A08): a script's interpreter survives
//! between activations, each event sees the document it is dispatched
//! against, and scripts do not share state.

use pixelee_core::{Depth, Layer, Sprite};
use pixelee_scripting::{
    Access, Activation, EditHost, Env, EventArg, Hooks, Input, NoPlatform, Permission, Permissions,
    RangeRequest,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

type Lines = Rc<RefCell<Vec<String>>>;

fn sprite(width: u16) -> Sprite {
    Sprite::blank(width, 4, Depth::Rgba).unwrap()
}

fn input<'a>(sprite: Option<&'a Sprite>) -> Input<'a> {
    Input {
        source: b"",
        sprite,
        filename: "doc.ase",
        layer: None,
        frame: 0,
        version: "9.9.9-test",
        headless: false,
        storage: BTreeMap::new(),
    }
}

/// An environment that runs `source` on `start`, with its console lines.
fn env_with(source: &str, start: Option<&Sprite>, access: Access) -> (Env, Lines) {
    let lines = Lines::default();
    let sink = lines.clone();
    let hooks = Hooks {
        console: Some(Box::new(move |line: &str| {
            sink.borrow_mut().push(line.to_owned())
        })),
        platform: Some(Box::new(NoPlatform)),
        access,
        ..Hooks::default()
    };
    let mut env = Env::new(&input(start), hooks).unwrap();
    env.run(source.as_bytes(), &[]).unwrap();
    (env, lines)
}

fn env(source: &str) -> (Env, Lines) {
    env_with(source, None, Access::default())
}

fn on(sprite: &Sprite) -> Activation<'_> {
    Activation {
        sprite: Some(sprite),
        filename: "doc.ase",
        ..Activation::default()
    }
}

fn layer_name(sprite: &Sprite) -> &str {
    sprite.layers()[0].name()
}

#[test]
fn globals_and_closures_survive_between_events() {
    let (mut env, _) = env(r#"
        let count = 0;
        const add = (n) => { count += n; return count; };
        setEventHandler((name, n) => {
            if (name === "init") return;
            app.activeSprite.layer(0).name = name + add(n);
        });
        "#);
    let first = env
        .dispatch(&[EventArg::Str("a"), EventArg::Num(2.0)], on(&sprite(4)))
        .unwrap()
        .unwrap();
    assert_eq!(layer_name(&first), "a2");
    let second = env
        .dispatch(&[EventArg::Str("b"), EventArg::Num(3.0)], on(&first))
        .unwrap()
        .unwrap();
    assert_eq!(layer_name(&second), "b5");
}

#[test]
fn scripts_keep_their_own_globals() {
    let script = |start: u32| {
        format!(
            "var shared = {start}; setEventHandler((name) => {{ if (name === 'init') return; shared += 1; console.log('shared ' + shared); }});"
        )
    };
    let (mut one, one_lines) = env(&script(1));
    let (mut two, two_lines) = env(&script(100));
    let document = sprite(4);
    for _ in 0..2 {
        one.dispatch(&[EventArg::Str("tick")], on(&document))
            .unwrap();
        two.dispatch(&[EventArg::Str("tick")], on(&document))
            .unwrap();
    }
    assert_eq!(*one_lines.borrow(), ["shared 2", "shared 3"]);
    assert_eq!(*two_lines.borrow(), ["shared 101", "shared 102"]);
}

#[test]
fn each_event_sees_the_document_it_is_dispatched_against() {
    let start = sprite(2);
    let (mut env, lines) = env_with(
        "setEventHandler(() => console.log(app.activeSprite ? 'width ' + app.activeSprite.width : 'none'));",
        Some(&start),
        Access::default(),
    );
    // The run's own document is not kept for later events.
    env.dispatch(&[EventArg::Str("a")], Activation::default())
        .unwrap();
    env.dispatch(&[EventArg::Str("b")], on(&sprite(8))).unwrap();
    env.dispatch(&[EventArg::Str("c")], on(&sprite(16)))
        .unwrap();
    assert_eq!(*lines.borrow(), ["width 2", "none", "width 8", "width 16"]);
}

#[test]
fn an_event_settles_its_promises_and_timers_before_it_returns() {
    let (mut env, _) = env(r#"
        setEventHandler(async (name) => {
            if (name === "init") return;
            await app.yield();
            await new Promise((done) => setTimeout(done, 5));
            app.activeSprite.layer(0).name = name + " later";
        });
        "#);
    let edited = env
        .dispatch(&[EventArg::Str("event")], on(&sprite(4)))
        .unwrap()
        .unwrap();
    assert_eq!(layer_name(&edited), "event later");
}

#[test]
fn errors_end_the_event_but_keep_the_script() {
    let (mut env, lines) = env(r#"
        let calls = 0;
        setEventHandler((name) => {
            if (name === "init") return;
            calls += 1;
            if (name === "bad") throw new Error("bad event");
            console.log(name + " " + calls);
        });
        "#);
    let document = sprite(4);
    let error = env
        .dispatch(&[EventArg::Str("bad")], on(&document))
        .unwrap_err();
    assert!(error.to_string().contains("bad event"), "{error}");
    env.dispatch(&[EventArg::Str("good")], on(&document))
        .unwrap();
    assert_eq!(*lines.borrow(), ["good 2"]);
}

#[test]
fn events_without_a_handler_change_nothing() {
    let (mut env, _) = env("var x = 1;");
    let document = sprite(4);
    let left = env
        .dispatch(&[EventArg::Str("init")], on(&document))
        .unwrap()
        .unwrap();
    assert_eq!(left, document);
}

#[test]
fn later_events_keep_the_script_permissions() {
    let granted = Access::Granted(Permissions::from_iter([Permission::NetFetch]));
    let (mut env, lines) = env_with(
        r#"
        setEventHandler((name) => {
            if (name === "init") return;
            try { fs.shareFile("a.txt"); } catch (e) { console.log(e.message); }
        });
        "#,
        None,
        granted,
    );
    env.dispatch(&[EventArg::Str("go")], on(&sprite(4)))
        .unwrap();
    assert_eq!(*lines.borrow(), [Permission::FsRead.deny_message()]);
}

#[test]
fn a_cancelled_event_stops_and_the_script_stays_usable() {
    let (mut env, lines) = env(r#"
        setEventHandler((name) => {
            if (name === "init") return;
            if (name === "forever") setInterval(() => {}, 5);
            else console.log("after " + name);
        });
        "#);
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        flag.store(true, Ordering::SeqCst);
    });
    let document = sprite(4);
    let error = env
        .dispatch(
            &[EventArg::Str("forever")],
            Activation {
                cancel: Some(cancel),
                ..on(&document)
            },
        )
        .unwrap_err();
    stopper.join().unwrap();
    assert_eq!(error.to_string(), "script cancelled");
    // The interval went with the cancelled event.
    env.dispatch(&[EventArg::Str("next")], on(&document))
        .unwrap();
    assert_eq!(*lines.borrow(), ["after next"]);
}

#[test]
fn an_unfinished_transaction_keeps_the_script_busy() {
    let start = sprite(4);
    let mut env = Env::new(&input(Some(&start)), Hooks::default()).unwrap();
    assert!(!env.busy());
    let error = env
        .run(b"app.transaction(() => new Promise(() => {}));", &[])
        .unwrap_err();
    assert_eq!(error.to_string(), "script finished with a pending promise");
    assert!(env.busy());

    let mut idle = Env::new(&input(Some(&start)), Hooks::default()).unwrap();
    idle.run(
        b"app.transaction(() => { app.activeSprite.layer(0).name = 'x'; });",
        &[],
    )
    .unwrap();
    assert!(!idle.busy());
}

#[test]
fn each_event_sees_the_layer_it_is_dispatched_with() {
    let mut document = sprite(4);
    let bottom = document.layers()[0].id();
    document.add_layer(Layer::image("Top"), 0).unwrap();
    let (mut env, lines) = env_with(
        "setEventHandler((name) => { if (name !== 'init') console.log(name + ' ' + app.activeLayerNumber); });",
        Some(&document),
        Access::default(),
    );
    let on_bottom = Activation {
        layer: Some(bottom),
        ..on(&document)
    };
    env.dispatch(&[EventArg::Str("bottom")], on_bottom).unwrap();
    // Without a layer the event starts on the top visible layer again.
    env.dispatch(&[EventArg::Str("default")], on(&document))
        .unwrap();
    assert_eq!(*lines.borrow(), ["bottom 0", "default 1"]);
}

#[test]
fn an_event_reports_how_its_handler_promise_ended() {
    let (mut env, lines) = env(r#"
        setEventHandler(async (name) => {
            if (name === "init") return;
            await app.yield();
            if (name === "reject") throw new Error("async failure");
            if (name === "hang") await new Promise(() => {});
            console.log(name);
        });
        "#);
    let document = sprite(4);
    let error = env
        .dispatch(&[EventArg::Str("reject")], on(&document))
        .unwrap_err();
    assert!(error.to_string().contains("async failure"), "{error}");
    let error = env
        .dispatch(&[EventArg::Str("hang")], on(&document))
        .unwrap_err();
    assert_eq!(error.to_string(), "script finished with a pending promise");
    env.dispatch(&[EventArg::Str("fine")], on(&document))
        .unwrap();
    assert_eq!(*lines.borrow(), ["fine"]);
}

#[test]
fn a_failed_event_drops_its_pending_work() {
    let (mut env, lines) = env(r#"
        setEventHandler((name) => {
            if (name === "init") return;
            if (name === "bad") {
                setTimeout(() => console.log("late timer"), 0);
                throw new Error("bad event");
            }
            console.log(name);
        });
        "#);
    let document = sprite(4);
    env.dispatch(&[EventArg::Str("bad")], on(&document))
        .unwrap_err();
    env.dispatch(&[EventArg::Str("next")], on(&document))
        .unwrap();
    assert_eq!(*lines.borrow(), ["next"]);
}

/// An edit host that records when it is dropped.
struct Dropped(Arc<AtomicBool>);

impl EditHost for Dropped {
    fn edit_range(&mut self, _: RangeRequest<'_>) -> Result<Option<Sprite>, String> {
        Ok(None)
    }
}

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn an_event_releases_its_edit_host_when_it_ends() {
    let (mut env, _) =
        env("setEventHandler((name) => { if (name === 'bad') throw new Error('bad event'); });");
    let document = sprite(4);
    for (name, fails) in [("good", false), ("bad", true)] {
        let dropped = Arc::new(AtomicBool::new(false));
        let activation = Activation {
            edits: Some(Box::new(Dropped(dropped.clone()))),
            ..on(&document)
        };
        let result = env.dispatch(&[EventArg::Str(name)], activation);
        assert_eq!(result.is_err(), fails, "{name}");
        assert!(dropped.load(Ordering::SeqCst), "{name}");
    }
}
