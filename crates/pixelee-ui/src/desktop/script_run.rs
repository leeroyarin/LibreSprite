// SPDX-License-Identifier: GPL-2.0-only

//! Running a script from the editor: the permission prompt, then a running
//! indicator with Cancel while the script works away from the UI thread.

#[cfg(feature = "scripting")]
mod dialog;

#[cfg(feature = "scripting")]
pub(super) use dialog::ScriptDialogs;

use super::Editor;
use pixelee_editor::ScriptEdit;
use pixelee_editor::tools::ToolPresets;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Starts a script on a copy of a document; the second path is the
/// document's file, and the presets are the tools the script's `tools`
/// calls draw with.
pub type StartScript = fn(
    &Path,
    Option<&Path>,
    &pixelee_editor::Document,
    &ToolPresets,
) -> crate::Result<Box<dyn ScriptTask>>;

/// Runs scripts using the studio host.
#[derive(Clone, Copy)]
pub struct ScriptRunner {
    /// The permissions, by name, the script asks for and has not been
    /// granted.
    pub missing: fn(&Path) -> crate::Result<Vec<&'static str>>,
    /// Grants the named permissions to the script for its later runs too.
    pub grant: fn(&Path, &[&'static str]) -> crate::Result<()>,
    /// Starts the script on a copy of the document.
    pub start: StartScript,
    /// The dialog changes scripts handed over since the last call, with
    /// the script that owns each dialog.
    #[cfg(feature = "scripting")]
    pub dialog_changes: fn() -> Vec<(PathBuf, Vec<pixelee_scripting::DialogChange>)>,
    /// Sends user input on a dialog to the script that owns it, against a
    /// copy of a document and its file.
    #[cfg(feature = "scripting")]
    pub dialog_input: DialogInputFn,
    /// The file formats scripts registered.
    pub formats: super::ScriptFormats,
    /// The script folders, their `///listen` events and installs.
    pub folders: super::ScriptFolders,
}

/// Sends dialog input to a script; see [`ScriptRunner::dialog_input`].
#[cfg(feature = "scripting")]
pub type DialogInputFn = fn(
    &Path,
    pixelee_scripting::DialogInput,
    Option<(&pixelee_editor::Document, Option<&Path>)>,
    &ToolPresets,
) -> Box<dyn ScriptTask>;

/// A script running away from the UI thread.
pub trait ScriptTask {
    /// The result once the run has ended: the sprite the script left, with
    /// the undo steps it marked, when it changed it; or the error.
    fn poll(&mut self) -> Option<Result<Option<ScriptEdit>, String>>;
    /// Asks the run to stop.
    fn cancel(&mut self);
}

/// LibreSprite's prompt text for each permission.
pub(super) fn permission_label(name: &str) -> &str {
    match name {
        "fs.read" => "Read files (fs.read)",
        "fs.write" => "Write and delete files (fs.write)",
        "net.fetch" => "Make network requests (net.fetch)",
        "net.serve" => "Serve HTTP (net.serve)",
        "app.launch" => "Open files/URLs or launch processes with the OS (app.launch)",
        other => other,
    }
}

pub(super) enum ScriptRun {
    /// Asking which of the missing permissions to grant; each is checked
    /// at first.
    Asking {
        path: PathBuf,
        doc_id: usize,
        choices: Vec<(&'static str, bool)>,
    },
    Running {
        path: PathBuf,
        doc_id: usize,
        task: Box<dyn ScriptTask>,
        cancelled: bool,
    },
    /// Asking which permissions a script just installed gets, without
    /// running it.
    Granting {
        path: PathBuf,
        choices: Vec<(&'static str, bool)>,
    },
}

/// What the permission prompt's buttons asked for, if anything yet.
enum Answer {
    Waiting,
    Ok,
    Cancel,
}

/// Shows LibreSprite's permission prompt for `path`.
fn permission_prompt(
    ctx: &egui::Context,
    path: &Path,
    choices: &mut [(&'static str, bool)],
) -> Answer {
    let response = egui::Modal::new(egui::Id::unique("script_permissions")).show(ctx, |ui| {
        ui.heading("Script Permissions");
        ui.label(file_name(path));
        ui.label("requests the following permissions:");
        for (name, checked) in choices.iter_mut() {
            ui.checkbox(checked, permission_label(name));
        }
        ui.horizontal(|ui| {
            if ui.button("OK").clicked() {
                Some(true)
            } else if ui.button("Cancel").clicked() {
                Some(false)
            } else {
                None
            }
        })
        .inner
    });
    match response.inner {
        Some(true) => Answer::Ok,
        Some(false) => Answer::Cancel,
        None if response.should_close() => Answer::Cancel,
        None => Answer::Waiting,
    }
}

/// The permissions checked in a prompt.
fn chosen(choices: &[(&'static str, bool)]) -> Vec<&'static str> {
    choices
        .iter()
        .filter(|(_, checked)| *checked)
        .map(|(name, _)| *name)
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Editor {
    /// Runs the script at `path` on the active document, asking first for
    /// the permissions it has not been granted.
    pub(super) fn start_script(&mut self, path: PathBuf) {
        let Some(runner) = self.script_runner else {
            return;
        };
        #[cfg(feature = "scripting")]
        if self.script_dialogs.busy() {
            // A dialog's script is still working on the document.
            self.status = "A script dialog is still working. Try again in a moment.".into();
            return;
        }
        let doc_id = self.views[self.active_view].doc_id;
        match (runner.missing)(&path) {
            Ok(missing) if missing.is_empty() => self.launch_script(path, doc_id),
            Ok(missing) => {
                self.script_run = Some(ScriptRun::Asking {
                    path,
                    doc_id,
                    choices: missing.into_iter().map(|name| (name, true)).collect(),
                });
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    /// The tools, brush, ink and colors as the user has set them, which a
    /// script's `tools` calls draw with.
    pub(super) fn tool_presets(&mut self) -> ToolPresets {
        ToolPresets::capture(
            &mut self.tools,
            self.tool,
            self.colors.foreground(),
            self.colors.background(),
        )
    }

    fn launch_script(&mut self, path: PathBuf, doc_id: usize) {
        let Some(runner) = self.script_runner else {
            return;
        };
        let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id) else {
            return;
        };
        let presets = self.tool_presets();
        let doc = &self.documents[index].doc;
        match (runner.start)(&path, doc.path.as_deref(), &doc.editor, &presets) {
            Ok(task) => {
                self.script_run = Some(ScriptRun::Running {
                    path,
                    doc_id,
                    task,
                    cancelled: false,
                });
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    /// Shows the prompt or the running indicator, and applies a finished
    /// run as one undo step.
    pub(super) fn script_run_ui(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "scripting")]
        self.script_dialogs_ui(ctx);
        self.poll_format_tasks(ctx);
        self.script_events_ui(ctx);
        match self.script_run.take() {
            None => {}
            Some(ScriptRun::Asking {
                path,
                doc_id,
                mut choices,
            }) => match permission_prompt(ctx, &path, &mut choices) {
                Answer::Ok => self.grant_and_launch(path, doc_id, &choices),
                Answer::Cancel => {}
                Answer::Waiting => {
                    self.script_run = Some(ScriptRun::Asking {
                        path,
                        doc_id,
                        choices,
                    });
                }
            },
            Some(ScriptRun::Granting { path, mut choices }) => {
                match permission_prompt(ctx, &path, &mut choices) {
                    Answer::Ok => self.grant(&path, &choices),
                    Answer::Cancel => {}
                    Answer::Waiting => {
                        self.script_run = Some(ScriptRun::Granting { path, choices })
                    }
                }
            }
            Some(ScriptRun::Running {
                path,
                doc_id,
                mut task,
                mut cancelled,
            }) => {
                if let Some(result) = task.poll() {
                    self.finish_script(&path, doc_id, result);
                    return;
                }
                egui::Modal::new(egui::Id::unique("script_running")).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Running {}", file_name(&path)));
                    });
                    let cancel = ui.add_enabled(!cancelled, egui::Button::new("Cancel"));
                    if cancel.clicked() {
                        task.cancel();
                        cancelled = true;
                    }
                });
                ctx.request_repaint_after(Duration::from_millis(30));
                self.script_run = Some(ScriptRun::Running {
                    path,
                    doc_id,
                    task,
                    cancelled,
                });
            }
        }
    }

    fn grant_and_launch(&mut self, path: PathBuf, doc_id: usize, choices: &[(&'static str, bool)]) {
        self.grant(&path, choices);
        self.launch_script(path, doc_id);
    }

    /// Saves the permissions checked in a prompt for `path`.
    pub(super) fn grant(&mut self, path: &Path, choices: &[(&'static str, bool)]) {
        let chosen = chosen(choices);
        if let Some(runner) = self.script_runner
            && !chosen.is_empty()
            && let Err(error) = (runner.grant)(path, &chosen)
        {
            self.status = format!("Could not save the script permissions. {error}");
        }
    }

    fn finish_script(
        &mut self,
        path: &Path,
        doc_id: usize,
        result: Result<Option<ScriptEdit>, String>,
    ) {
        let edit = match result {
            Ok(edit) => edit,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        // The document may have closed while the script ran.
        if let Some(edit) = edit
            && let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id)
        {
            let name = file_name(path);
            match self.documents[index]
                .doc
                .editor
                .record_script_action(&name, edit)
            {
                Ok((action, Some(edit))) => {
                    self.record_doc_edit(doc_id, edit);
                    #[cfg(feature = "scripting")]
                    self.script_dialogs.recorded(path, doc_id, action);
                    #[cfg(not(feature = "scripting"))]
                    let _ = action;
                }
                Ok((_, None)) => {}
                Err(error) => {
                    self.status = error.to_string();
                    return;
                }
            }
        }
        self.status = format!("Ran {}", file_name(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_core::Sprite;
    use std::cell::RefCell;

    thread_local! {
        static GRANTED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        static PRESETS: RefCell<Option<ToolPresets>> = const { RefCell::new(None) };
    }

    fn name(path: &Path) -> String {
        file_name(path)
    }

    fn missing(path: &Path) -> crate::Result<Vec<&'static str>> {
        match name(path).as_str() {
            "ask.js" => Ok(vec!["fs.read", "net.fetch"]),
            "unreadable.js" => Err("unreadable.js: not found".into()),
            _ => Ok(Vec::new()),
        }
    }

    fn grant(_: &Path, names: &[&'static str]) -> crate::Result<()> {
        GRANTED.with(|granted| granted.borrow_mut().extend_from_slice(names));
        Ok(())
    }

    /// Finishes after a few polls with a frame added, an error, or, for
    /// `slow.js`, only once cancelled.
    struct Fake {
        script: String,
        sprite: Sprite,
        polls: usize,
        cancelled: bool,
    }

    impl ScriptTask for Fake {
        fn poll(&mut self) -> Option<Result<Option<ScriptEdit>, String>> {
            self.polls += 1;
            match self.script.as_str() {
                "slow.js" if self.cancelled => Some(Err("slow.js: script cancelled".into())),
                "slow.js" => None,
                "fail.js" => Some(Err("fail.js: boom".into())),
                _ if self.polls < 3 => None,
                _ => {
                    let mut sprite = self.sprite.clone();
                    sprite.append_frame(100).unwrap();
                    Some(Ok(Some(sprite.into())))
                }
            }
        }

        fn cancel(&mut self) {
            self.cancelled = true;
        }
    }

    fn start(
        path: &Path,
        _: Option<&Path>,
        document: &pixelee_editor::Document,
        presets: &ToolPresets,
    ) -> crate::Result<Box<dyn ScriptTask>> {
        PRESETS.with(|started| *started.borrow_mut() = Some(presets.clone()));
        Ok(Box::new(Fake {
            script: name(path),
            sprite: document.sprite().clone(),
            polls: 0,
            cancelled: false,
        }))
    }

    fn editor() -> Editor {
        let runner = ScriptRunner {
            missing,
            grant,
            start,
            #[cfg(feature = "scripting")]
            dialog_changes: Vec::new,
            #[cfg(feature = "scripting")]
            dialog_input: |_, _, _, _| unreachable!("no dialogs in these tests"),
            formats: crate::desktop::ScriptFormats::NONE,
            folders: crate::desktop::ScriptFolders::NONE,
        };
        Editor::with_profile(Vec::new(), None, Some(runner), None, String::new())
    }

    fn frame(editor: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(960.0, 624.0),
            )),
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| editor.ui(ui, None))
            .textures_delta
            .clear();
    }

    fn frames(editor: &Editor) -> usize {
        editor.doc().editor.sprite().frames().len()
    }

    #[test]
    fn runs_ask_for_missing_permissions_then_apply_as_one_undo_step() {
        let ctx = egui::Context::default();
        let mut editor = editor();
        let before = frames(&editor);

        editor.start_script(PathBuf::from("ask.js"));
        let Some(ScriptRun::Asking { choices, .. }) = &mut editor.script_run else {
            panic!("expected the permission prompt");
        };
        assert_eq!(choices, &vec![("fs.read", true), ("net.fetch", true)]);
        assert_eq!(
            permission_label("net.fetch"),
            "Make network requests (net.fetch)"
        );
        assert!(editor.modal_open());
        frame(&mut editor, &ctx, Vec::new());
        assert!(matches!(editor.script_run, Some(ScriptRun::Asking { .. })));

        // OK with one permission unchecked grants only the other.
        let Some(ScriptRun::Asking { path, doc_id, .. }) = editor.script_run.take() else {
            unreachable!()
        };
        editor.grant_and_launch(path, doc_id, &[("fs.read", true), ("net.fetch", false)]);
        GRANTED.with(|granted| assert_eq!(*granted.borrow(), vec!["fs.read"]));
        assert!(matches!(editor.script_run, Some(ScriptRun::Running { .. })));
        assert!(editor.modal_open());

        // The run is polled each frame and its result applied when done.
        frame(&mut editor, &ctx, Vec::new());
        assert!(editor.script_run.is_some());
        assert_eq!(frames(&editor), before);
        frame(&mut editor, &ctx, Vec::new());
        frame(&mut editor, &ctx, Vec::new());
        assert!(editor.script_run.is_none());
        assert!(!editor.modal_open());
        assert_eq!(frames(&editor), before + 1);
        assert_eq!(editor.status, "Ran ask.js");
        assert!(editor.doc_mut().editor.undo().is_some());
        assert_eq!(frames(&editor), before);
    }

    #[test]
    fn granted_scripts_start_at_once_and_errors_and_cancels_reach_the_status() {
        let ctx = egui::Context::default();
        let mut editor = editor();
        let before = frames(&editor);

        editor.start_script(PathBuf::from("unreadable.js"));
        assert!(editor.script_run.is_none());
        assert_eq!(editor.status, "unreadable.js: not found");

        editor.start_script(PathBuf::from("fail.js"));
        assert!(matches!(editor.script_run, Some(ScriptRun::Running { .. })));
        frame(&mut editor, &ctx, Vec::new());
        assert!(editor.script_run.is_none());
        assert_eq!(editor.status, "fail.js: boom");

        editor.start_script(PathBuf::from("slow.js"));
        for _ in 0..3 {
            frame(&mut editor, &ctx, Vec::new());
        }
        // A second run waits for the first.
        editor.run_script(None);
        let Some(ScriptRun::Running { task, .. }) = &mut editor.script_run else {
            panic!("expected the running indicator");
        };
        task.cancel();
        frame(&mut editor, &ctx, Vec::new());
        assert!(editor.script_run.is_none());
        assert_eq!(editor.status, "slow.js: script cancelled");
        assert_eq!(frames(&editor), before);
        GRANTED.with(|granted| assert!(granted.borrow().is_empty()));
    }

    #[test]
    fn runs_get_the_tools_and_colors_the_user_has_set() {
        let mut editor = editor();
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "eraser")
            .unwrap();
        let square = pixelee_core::Brush::new(pixelee_core::BrushType::Square, 7, 0);
        *editor.tools[editor.tool].settings().brush.unwrap() = square;
        editor.start_script(PathBuf::from("draw.js"));
        let presets = PRESETS
            .with(|started| started.borrow_mut().take())
            .expect("the run got the presets");
        assert_eq!(presets.active, "eraser");
        assert_eq!(presets.foreground, editor.colors.foreground());
        assert_eq!(presets.background, editor.colors.background());
        let eraser = presets.tools.iter().find(|preset| preset.id == "eraser");
        let size = eraser
            .and_then(|preset| preset.brush.as_ref())
            .map(pixelee_core::Brush::size);
        assert_eq!(size, Some(7));
    }

    #[test]
    fn the_cancel_button_stops_the_run() {
        let ctx = egui::Context::default();
        let mut editor = editor();
        editor.start_script(PathBuf::from("slow.js"));
        frame(&mut editor, &ctx, Vec::new());
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        // Cancel is the only control, so Tab focuses it and Enter presses it.
        frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
        frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
        frame(&mut editor, &ctx, Vec::new());
        assert!(editor.script_run.is_none());
        assert_eq!(editor.status, "slow.js: script cancelled");
    }

    #[test]
    fn a_result_for_a_closed_document_is_dropped() {
        let ctx = egui::Context::default();
        let mut editor = editor();
        editor.start_script(PathBuf::from("grow.js"));
        let Some(ScriptRun::Running { doc_id, .. }) = &editor.script_run else {
            panic!("expected the running indicator");
        };
        let closed = *doc_id;
        editor.force_close_view(0);
        assert!(editor.documents.iter().all(|entry| entry.id != closed));
        let before = frames(&editor);
        for _ in 0..3 {
            frame(&mut editor, &ctx, Vec::new());
        }
        assert!(editor.script_run.is_none());
        assert_eq!(editor.status, "Ran grow.js");
        // The document that replaced it is untouched.
        assert_eq!(frames(&editor), before);
        assert!(editor.doc_mut().editor.undo().is_none());
    }

    #[test]
    fn escape_dismisses_the_prompt_without_running() {
        let ctx = egui::Context::default();
        let mut editor = editor();
        editor.start_script(PathBuf::from("ask.js"));
        frame(&mut editor, &ctx, Vec::new());
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut editor, &ctx, vec![escape]);
        assert!(editor.script_run.is_none());
        GRANTED.with(|granted| assert!(granted.borrow().is_empty()));
    }
}
