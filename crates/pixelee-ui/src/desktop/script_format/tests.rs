use super::*;
use crate::desktop::ScriptRunner;
use pixelee_core::{Depth, Image};
use std::cell::RefCell;

thread_local! {
    /// The files the fake codecs were asked to save, with the sprite size.
    static SAVED: RefCell<Vec<(PathBuf, (u16, u16))>> = const { RefCell::new(Vec::new()) };
}

/// Answers after `delay` empty polls.
struct Fake {
    polls: usize,
    delay: usize,
    result: Option<Result<Option<Sprite>, String>>,
}

impl FormatTask for Fake {
    fn poll(&mut self) -> Option<Result<Option<Sprite>, String>> {
        self.polls += 1;
        if self.polls <= self.delay {
            return None;
        }
        self.result.take()
    }
}

fn task(result: Result<Option<Sprite>, String>) -> Option<Box<dyn FormatTask>> {
    delayed(2, result)
}

fn delayed(delay: usize, result: Result<Option<Sprite>, String>) -> Option<Box<dyn FormatTask>> {
    Some(Box::new(Fake {
        polls: 0,
        delay,
        result: Some(result),
    }))
}

fn has(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|candidate| candidate == extension)
}

fn formats() -> Vec<ScriptFormatInfo> {
    vec![
        ScriptFormatInfo {
            name: "Opens".into(),
            extensions: vec!["tsto".into(), "tste".into()],
            load: true,
            save: false,
        },
        ScriptFormatInfo {
            name: "Saves".into(),
            extensions: vec!["tsts".into()],
            load: false,
            save: true,
        },
    ]
}

/// `.tsto` files open as a 3×2 sprite, `slow.tsto` only after many polls,
/// `.tste` files fail, and `.tsts` saves succeed.
fn editor() -> Editor {
    SAVED.with(|saved| saved.borrow_mut().clear());
    let runner = ScriptRunner {
        missing: |_| Ok(Vec::new()),
        grant: |_, _| Ok(()),
        start: |_, _, _, _| Err("no runs in these tests".into()),
        #[cfg(feature = "scripting")]
        dialog_changes: Vec::new,
        #[cfg(feature = "scripting")]
        dialog_input: |_, _, _, _| unreachable!("no dialogs in these tests"),
        formats: ScriptFormats {
            list: formats,
            open: |path| {
                if has(path, "tsto") {
                    let image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
                    let slow = path.file_stem().is_some_and(|stem| stem == "slow");
                    delayed(
                        if slow { 1000 } else { 2 },
                        Ok(Some(Sprite::from_image(image).unwrap())),
                    )
                } else if has(path, "tste") {
                    task(Err("Error: bad header".into()))
                } else {
                    None
                }
            },
            save: |sprite, path| {
                if !has(path, "tsts") {
                    return None;
                }
                SAVED.with(|saved| {
                    saved
                        .borrow_mut()
                        .push((path.to_owned(), (sprite.width, sprite.height)));
                });
                task(Ok(None))
            },
        },
        folders: crate::desktop::ScriptFolders::NONE,
    };
    Editor::with_profile(Vec::new(), None, Some(runner), None, String::new())
}

/// Polls until no request is left, at most `limit` times.
fn settle(editor: &mut Editor, limit: usize) {
    let ctx = egui::Context::default();
    for _ in 0..limit {
        if editor.format_tasks.is_empty() {
            return;
        }
        editor.poll_format_tasks(&ctx);
    }
    assert!(editor.format_tasks.is_empty(), "requests still waiting");
}

#[test]
fn the_pickers_list_the_formats_that_open_or_save() {
    let editor = editor();
    assert_eq!(editor.script_open_extensions(), ["tsto", "tste"]);
    let saving = editor.script_save_formats();
    assert_eq!(saving.len(), 1);
    assert_eq!(saving[0].name, "Saves");
    let open = editor.open_dialog_extensions();
    assert!(open.iter().any(|extension| extension == "png"));
    assert!(open.ends_with(&["tsto".to_owned(), "tste".to_owned()]));
}

#[test]
fn opening_waits_for_the_codec_then_adds_the_document() {
    let mut editor = editor();
    let documents = editor.documents.len();
    let path = PathBuf::from("art.tsto");
    assert!(editor.open(path.clone()));
    assert_eq!(
        editor.documents.len(),
        documents,
        "not before the codec answers"
    );
    assert_eq!(editor.status, "Opening art.tsto…");
    let ctx = egui::Context::default();
    editor.poll_format_tasks(&ctx);
    assert_eq!(editor.documents.len(), documents);
    settle(&mut editor, 5);
    assert_eq!(editor.documents.len(), documents + 1);
    assert!(editor.status.is_empty());
    let doc = editor.doc();
    assert_eq!(doc.path.as_deref(), Some(path.as_path()));
    assert_eq!(
        (doc.editor.sprite().width, doc.editor.sprite().height),
        (3, 2)
    );
    assert!(editor.recent.paths()[0].ends_with("art.tsto"));
}

#[test]
fn a_slow_codec_does_not_hold_up_the_others() {
    let mut editor = editor();
    let documents = editor.documents.len();
    assert!(editor.open(PathBuf::from("slow.tsto")));
    assert!(editor.open(PathBuf::from("art.tsto")));
    let ctx = egui::Context::default();
    for _ in 0..5 {
        editor.poll_format_tasks(&ctx);
    }
    assert_eq!(editor.documents.len(), documents + 1);
    assert_eq!(editor.format_tasks.len(), 1);
    assert_eq!(editor.format_tasks[0].path, Path::new("slow.tsto"));
}

#[test]
fn a_codec_error_is_shown_and_opens_nothing() {
    let mut editor = editor();
    let documents = editor.documents.len();
    assert!(editor.open(PathBuf::from("art.tste")));
    settle(&mut editor, 5);
    assert_eq!(editor.documents.len(), documents);
    assert_eq!(editor.status, "Could not open art.tste. Error: bad header");
}

#[test]
fn other_files_open_as_before() {
    let mut editor = editor();
    assert!(!editor.open(PathBuf::from("missing-file.png")));
    assert!(editor.format_tasks.is_empty());
    assert!(
        editor
            .status
            .starts_with("Could not open missing-file.png.")
    );
}

#[test]
fn exports_send_every_frame_to_the_codec_and_repeat() {
    let mut editor = editor();
    let sprite = editor.doc().editor.sprite();
    let size = (sprite.width, sprite.height);
    let path = PathBuf::from("out.tsts");
    editor.export_frame_to(path.clone());
    assert_eq!(editor.status, "Exporting out.tsts…");
    settle(&mut editor, 5);
    assert_eq!(editor.status, "Exported out.tsts");
    assert_eq!(editor.doc().last_export.as_deref(), Some(path.as_path()));
    editor.repeat_last_export(None);
    settle(&mut editor, 5);
    SAVED.with(|saved| {
        assert_eq!(
            *saved.borrow(),
            [(path.clone(), size), (path.clone(), size)]
        );
    });
}
