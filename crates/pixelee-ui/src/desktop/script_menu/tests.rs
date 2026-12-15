use super::*;
use crate::desktop::{ScriptFormats, ScriptRunner};
use std::cell::RefCell;

thread_local! {
    /// What the fake host was asked to do, in order.
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The scripts that ran since the last rescan.
    static LOADED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

fn log(entry: String) {
    LOG.with(|log| log.borrow_mut().push(entry));
}

fn logged() -> Vec<String> {
    LOG.with(|log| log.borrow().clone())
}

/// Answers on its first poll.
struct Done(Option<Result<Option<ScriptEdit>, String>>);

impl ScriptTask for Done {
    fn poll(&mut self) -> Option<Result<Option<ScriptEdit>, String>> {
        self.0.take()
    }

    fn cancel(&mut self) {}
}

fn menu() -> Vec<ScriptMenuEntry> {
    log("rescan".into());
    LOADED.with(|loaded| loaded.borrow_mut().clear());
    vec![ScriptMenuEntry {
        name: "tools".into(),
        path: PathBuf::from("scripts/tools"),
        children: Some(vec![ScriptMenuEntry {
            name: "boot.js".into(),
            path: PathBuf::from("scripts/tools/boot.js"),
            children: None,
        }]),
    }]
}

/// `asks.js` wants fs.read, `broken.js` fails to run, and the others run.
fn editor() -> Editor {
    LOG.with(|log| log.borrow_mut().clear());
    LOADED.with(|loaded| loaded.borrow_mut().clear());
    let runner = ScriptRunner {
        missing: |path| {
            Ok(if path.ends_with("asks.js") {
                vec!["fs.read"]
            } else {
                Vec::new()
            })
        },
        grant: |path, names| {
            log(format!("grant {} {names:?}", file_name(path)));
            Ok(())
        },
        start: |path, _, _, _| {
            log(format!("run {}", file_name(path)));
            if path.ends_with("broken.js") {
                return Ok(Box::new(Done(Some(Err("broken.js: boom".into())))));
            }
            LOADED.with(|loaded| loaded.borrow_mut().push(path.to_owned()));
            Ok(Box::new(Done(Some(Ok(None)))))
        },
        #[cfg(feature = "scripting")]
        dialog_changes: Vec::new,
        #[cfg(feature = "scripting")]
        dialog_input: |_, _, _, _| unreachable!("no dialogs in these tests"),
        formats: ScriptFormats::NONE,
        folders: ScriptFolders {
            rescan: menu,
            folder: || Some(PathBuf::from("scripts")),
            install: |path| {
                if path.ends_with("missing.js") {
                    return Err("Could not install missing.js".into());
                }
                log(format!("install {}", file_name(path)));
                Ok(PathBuf::from("scripts").join(path.file_name().unwrap()))
            },
            listeners: |event| match event {
                "app_boot" => ["one.js", "asks.js", "broken.js"]
                    .map(PathBuf::from)
                    .to_vec(),
                "tst_edit" | "tst_fail" => vec![PathBuf::from("one.js")],
                _ => Vec::new(),
            },
            loaded: |path| LOADED.with(|loaded| loaded.borrow().iter().any(|p| p == path)),
            dispatch: |path, event, document, _| {
                assert!(document.is_some(), "events see the active document");
                log(format!("{event} {}", file_name(path)));
                match event {
                    // Adds a frame to the document it was given.
                    "tst_edit" => {
                        let mut sprite = document.unwrap().0.sprite().clone();
                        sprite.append_frame(100).unwrap();
                        Box::new(Done(Some(Ok(Some(sprite.into())))))
                    }
                    "tst_fail" => Box::new(Done(Some(Err("one.js: event failed".into())))),
                    _ => Box::new(Done(Some(Ok(None)))),
                }
            },
            install_extension: |path| {
                if path.ends_with("bad.aseprite-extension") {
                    return Err("not an archive".into());
                }
                Ok(PathBuf::from("skins").join(path.file_stem().unwrap()))
            },
        },
    };
    Editor::with_profile(Vec::new(), None, Some(runner), None, String::new())
}

fn frame(editor: &mut Editor, ctx: &egui::Context) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(960.0, 624.0),
        )),
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| editor.ui(ui, None))
        .textures_delta
        .clear();
}

#[test]
fn startup_builds_the_menu_and_queues_app_boot() {
    let editor = editor();
    assert_eq!(logged(), ["rescan"]);
    assert_eq!(editor.script_menu, menu());
    assert!(editor.script_events.busy());
}

/// Each `app_boot` script runs first, then gets the event; a cancelled
/// prompt or a failed run drops that script's event.
#[test]
fn boot_events_load_each_script_then_reach_it() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    for _ in 0..3 {
        frame(&mut editor, &ctx);
    }
    // asks.js waits for its permission prompt.
    assert!(matches!(editor.script_run, Some(ScriptRun::Asking { .. })));
    editor.script_run = None;
    for _ in 0..6 {
        frame(&mut editor, &ctx);
    }
    assert!(!editor.script_events.busy());
    assert_eq!(
        logged(),
        ["rescan", "run one.js", "app_boot one.js", "run broken.js"]
    );
    assert!(
        editor.status.contains("broken.js: boom"),
        "{}",
        editor.status
    );

    // A loaded script gets later events without running again.
    editor.raise_script_event("app_boot");
    for _ in 0..8 {
        frame(&mut editor, &ctx);
        editor.script_run = None;
    }
    assert_eq!(logged()[4..], ["app_boot one.js", "run broken.js"]);
}

#[test]
fn rescan_forgets_which_scripts_ran() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    frame(&mut editor, &ctx);
    frame(&mut editor, &ctx);
    assert!(logged().contains(&"app_boot one.js".to_owned()));
    editor.script_run = None;
    editor.script_events = ScriptEvents::default();
    editor.rescan_scripts();
    LOG.with(|log| log.borrow_mut().clear());
    editor.raise_script_event("app_boot");
    frame(&mut editor, &ctx);
    frame(&mut editor, &ctx);
    assert_eq!(logged()[..2], ["run one.js", "app_boot one.js"]);
}

#[test]
fn installing_copies_rescans_and_asks_for_permissions() {
    let mut editor = editor();
    editor.script_events = ScriptEvents::default();
    LOG.with(|log| log.borrow_mut().clear());

    assert!(editor.open(PathBuf::from("downloads/plain.js")));
    assert_eq!(logged(), ["install plain.js", "rescan"]);
    assert_eq!(editor.status, "Installed plain.js");
    assert!(editor.script_run.is_none(), "nothing to ask");

    assert!(editor.open(PathBuf::from("downloads/asks.js")));
    let Some(ScriptRun::Granting { path, choices }) = editor.script_run.take() else {
        panic!("expected the permission prompt");
    };
    assert_eq!(path, Path::new("scripts/asks.js"));
    assert_eq!(choices, [("fs.read", true)]);
    editor.grant(&path, &choices);
    assert_eq!(logged().last().unwrap(), r#"grant asks.js ["fs.read"]"#);
    assert!(
        !logged().iter().any(|entry| entry.starts_with("run")),
        "not run"
    );

    assert!(!editor.open(PathBuf::from("missing.js")));
    assert_eq!(editor.status, "Could not install missing.js");
}

#[test]
fn extensions_install_from_open() {
    let mut editor = editor();
    let documents = editor.documents.len();
    assert!(editor.open(PathBuf::from("theme.aseprite-extension")));
    assert_eq!(
        editor.status,
        format!(
            "Installed theme.aseprite-extension into {}",
            Path::new("skins").join("theme").display()
        )
    );
    assert!(!editor.open(PathBuf::from("bad.aseprite-extension")));
    assert_eq!(
        editor.status,
        "Could not install bad.aseprite-extension. not an archive"
    );
    assert_eq!(editor.documents.len(), documents);
}

#[test]
fn without_a_runner_scripts_open_as_files_and_nothing_boots() {
    let mut editor = Editor::with_profile(Vec::new(), None, None, None, String::new());
    assert!(editor.script_menu.is_empty());
    assert!(!editor.script_events.busy());
    assert!(!editor.open(PathBuf::from("missing-dir/tool.js")));
    assert!(
        editor.status.starts_with("Could not open"),
        "{}",
        editor.status
    );
    assert!(!editor.open(PathBuf::from("theme.aseprite-extension")));
    assert!(
        editor
            .status
            .contains("Extensions need a build with scripting")
    );
}

/// An event's edit is one undo step on its document; its error is shown.
#[test]
fn event_results_reach_their_document() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    editor.script_events = ScriptEvents::default();
    LOADED.with(|loaded| loaded.borrow_mut().push(PathBuf::from("one.js")));
    let frames = editor.doc().editor.sprite().frames().len();
    editor.raise_script_event("tst_edit");
    frame(&mut editor, &ctx);
    frame(&mut editor, &ctx);
    assert_eq!(logged().last().unwrap(), "tst_edit one.js");
    assert_eq!(editor.doc().editor.sprite().frames().len(), frames + 1);
    assert!(editor.doc_mut().editor.undo().is_some());
    assert_eq!(editor.doc().editor.sprite().frames().len(), frames);

    editor.raise_script_event("tst_fail");
    frame(&mut editor, &ctx);
    frame(&mut editor, &ctx);
    assert!(
        editor.status.contains("one.js: event failed"),
        "{}",
        editor.status
    );
    assert!(!editor.script_events.busy());
}

/// Events wait while another script holds the document.
#[test]
fn events_wait_for_other_scripts() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    editor.script_events = ScriptEvents::default();
    LOADED.with(|loaded| loaded.borrow_mut().push(PathBuf::from("one.js")));
    LOG.with(|log| log.borrow_mut().clear());
    editor.script_run = Some(ScriptRun::Granting {
        path: PathBuf::from("other.js"),
        choices: Vec::new(),
    });
    editor.raise_script_event("tst_edit");
    editor.script_events_ui(&ctx);
    assert!(logged().is_empty(), "{:?}", logged());
    editor.script_run = None;

    #[cfg(feature = "scripting")]
    {
        editor.script_dialogs.push(
            Path::new("other.js"),
            pixelee_scripting::DialogInput {
                dialog: 1,
                action: pixelee_scripting::DialogAction::Click(0),
            },
        );
        editor.script_events_ui(&ctx);
        assert!(logged().is_empty(), "{:?}", logged());
        editor.script_dialogs = Default::default();
    }

    editor.script_events_ui(&ctx);
    assert_eq!(logged(), ["tst_edit one.js"]);
}
