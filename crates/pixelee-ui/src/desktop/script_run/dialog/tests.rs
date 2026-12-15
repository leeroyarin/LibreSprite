// SPDX-License-Identifier: GPL-2.0-only

use super::*;
use crate::command::Command;
use crate::desktop::script_run::{ScriptRun, ScriptRunner};
use pixelee_core::Sprite;
use std::cell::RefCell;
use std::path::Path;

thread_local! {
    static CHANGES: RefCell<Vec<(PathBuf, Vec<DialogChange>)>> = const { RefCell::new(Vec::new()) };
    static INPUTS: RefCell<Vec<(PathBuf, DialogInput)>> = const { RefCell::new(Vec::new()) };
}

fn hand_over(script: &str, changes: Vec<DialogChange>) {
    CHANGES.with(|queue| queue.borrow_mut().push((PathBuf::from(script), changes)));
}

fn take_changes() -> Vec<(PathBuf, Vec<DialogChange>)> {
    CHANGES.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

fn inputs() -> Vec<(PathBuf, DialogInput)> {
    INPUTS.with(|inputs| inputs.borrow().clone())
}

/// Finishes on its second poll: a click or change adds a frame (two for
/// `steps.js`, one step each), `fail.js` fails, and anything else changes
/// nothing.
struct Fake {
    script: PathBuf,
    action: DialogAction,
    sprite: Option<Sprite>,
    polls: usize,
}

impl ScriptTask for Fake {
    fn poll(&mut self) -> Option<Result<Option<ScriptEdit>, String>> {
        self.polls += 1;
        if self.polls < 2 {
            return None;
        }
        if self.script == Path::new("fail.js") {
            return Some(Err("fail.js: boom".into()));
        }
        Some(Ok(match self.action {
            DialogAction::Click(_) | DialogAction::Change(..) => {
                let steps = self.script == Path::new("steps.js");
                self.sprite.take().map(|mut sprite| {
                    sprite.append_frame(100).unwrap();
                    if !steps {
                        return sprite.into();
                    }
                    let first = sprite.clone();
                    sprite.append_frame(100).unwrap();
                    ScriptEdit {
                        earlier: vec![(Some("First Frame".into()), first)],
                        label: Some("Second Frame".into()),
                        sprite,
                    }
                })
            }
            _ => None,
        }))
    }

    fn cancel(&mut self) {}
}

fn dialog_input(
    script: &Path,
    input: DialogInput,
    document: Option<(&pixelee_editor::Document, Option<&Path>)>,
    _: &pixelee_editor::tools::ToolPresets,
) -> Box<dyn ScriptTask> {
    INPUTS.with(|inputs| {
        inputs
            .borrow_mut()
            .push((script.to_path_buf(), input.clone()))
    });
    Box::new(Fake {
        script: script.to_path_buf(),
        action: input.action,
        sprite: document.map(|(document, _)| document.sprite().clone()),
        polls: 0,
    })
}

fn editor() -> Editor {
    INPUTS.with(|inputs| inputs.borrow_mut().clear());
    take_changes();
    let runner = ScriptRunner {
        missing: |_| Ok(Vec::new()),
        grant: |_, _| Ok(()),
        start: |_, _, _, _| Err("no runs in these tests".into()),
        dialog_changes: take_changes,
        dialog_input,
        formats: crate::desktop::ScriptFormats::NONE,
        folders: crate::desktop::ScriptFolders::NONE,
    };
    Editor::with_profile(Vec::new(), None, Some(runner), None, String::new())
}

/// Runs a frame showing only the script dialogs, so keyboard focus reaches
/// their widgets first.
fn frame(editor: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(960.0, 624.0),
        )),
        events,
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| editor.script_dialogs_ui(ui.ctx()))
        .textures_delta
        .clear();
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn widget(name: &str, kind: WidgetKind) -> Widget {
    Widget {
        name: name.into(),
        kind,
    }
}

fn view(id: DialogId, widgets: Vec<Widget>) -> DialogView {
    DialogView {
        id,
        title: "Script".into(),
        // Without a close button, Tab reaches the widgets first.
        closable: false,
        rows: (0..widgets.len()).map(|index| vec![index]).collect(),
        widgets,
    }
}

fn frames(editor: &Editor) -> usize {
    editor.doc().editor.sprite().frames().len()
}

/// Runs frames until no input waits or runs.
fn settle(editor: &mut Editor, ctx: &egui::Context) {
    for _ in 0..20 {
        frame(editor, ctx, Vec::new());
        if !editor.script_dialogs.busy() {
            return;
        }
    }
    panic!("dialog input did not settle");
}

fn actions() -> Vec<DialogAction> {
    inputs()
        .into_iter()
        .map(|(_, input)| input.action)
        .collect()
}

#[test]
fn dialogs_open_update_and_close_as_their_scripts_say() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let label = |text: &str| widget("status", WidgetKind::Label { text: text.into() });
    hand_over(
        "a.js",
        vec![DialogChange::Open(view(7, vec![label("idle")]))],
    );
    frame(&mut editor, &ctx, Vec::new());
    assert_eq!(editor.script_dialogs.windows.len(), 1);
    assert_eq!(editor.script_dialogs.windows[0].script, Path::new("a.js"));

    hand_over(
        "a.js",
        vec![DialogChange::Update {
            id: 7,
            title: Some("Working".into()),
            closable: Some(false),
            widgets: vec![(0, label("busy"))],
        }],
    );
    frame(&mut editor, &ctx, Vec::new());
    let shown = &editor.script_dialogs.windows[0].view;
    assert_eq!(shown.title, "Working");
    assert!(!shown.closable);
    assert_eq!(shown.widgets[0], label("busy"));

    hand_over("a.js", vec![DialogChange::Close(7)]);
    frame(&mut editor, &ctx, Vec::new());
    assert!(editor.script_dialogs.windows.is_empty());
}

#[test]
fn a_click_goes_to_its_script_and_the_result_is_one_undo_step() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = frames(&editor);
    hand_over(
        "go.js",
        vec![DialogChange::Open(view(
            3,
            vec![widget("go", WidgetKind::Button { text: "Go".into() })],
        ))],
    );
    // Opening reports the window's size, as LibreSprite does.
    settle(&mut editor, &ctx);
    assert!(matches!(actions().first(), Some(DialogAction::Resize(..))));
    // The first Tab focuses the title bar, the second the button.
    frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
    frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
    frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
    settle(&mut editor, &ctx);
    let clicks: Vec<_> = inputs()
        .into_iter()
        .filter(|(_, input)| !matches!(input.action, DialogAction::Resize(..)))
        .collect();
    assert_eq!(
        clicks,
        [(
            PathBuf::from("go.js"),
            DialogInput {
                dialog: 3,
                action: DialogAction::Click(0)
            }
        )]
    );
    assert_eq!(frames(&editor), before + 1);
    assert!(editor.doc_mut().editor.undo().is_some());
    assert_eq!(frames(&editor), before);
    assert!(editor.doc_mut().editor.undo().is_none());
}

#[test]
fn the_close_button_tells_the_script_and_closes_the_window() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let mut closable = view(
        5,
        vec![widget("go", WidgetKind::Button { text: "Go".into() })],
    );
    closable.closable = true;
    hand_over("close.js", vec![DialogChange::Open(closable)]);
    settle(&mut editor, &ctx);
    // The close button comes first in the window.
    frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
    frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
    settle(&mut editor, &ctx);
    assert!(editor.script_dialogs.windows.is_empty());
    assert_eq!(actions().last(), Some(&DialogAction::Close));
}

#[test]
fn typing_and_checking_send_changes_in_order() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    hand_over(
        "form.js",
        vec![DialogChange::Open(view(
            4,
            vec![
                widget(
                    "name",
                    WidgetKind::Entry {
                        value: String::new(),
                        max_size: 3,
                    },
                ),
                widget(
                    "check",
                    WidgetKind::CheckBox {
                        text: "Check".into(),
                        checked: false,
                    },
                ),
            ],
        ))],
    );
    settle(&mut editor, &ctx);
    frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
    frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
    // The entry keeps at most its maximum size.
    frame(&mut editor, &ctx, vec![egui::Event::Text("Adam".into())]);
    frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
    frame(&mut editor, &ctx, vec![key(egui::Key::Space)]);
    settle(&mut editor, &ctx);
    let sent: Vec<_> = actions()
        .into_iter()
        .filter(|action| !matches!(action, DialogAction::Resize(..)))
        .collect();
    assert_eq!(
        sent,
        [
            DialogAction::Change(0, InputValue::Text("Ada".into())),
            DialogAction::Change(1, InputValue::Checked(true)),
            DialogAction::Click(1),
        ]
    );
}

#[test]
fn waiting_changes_of_one_widget_merge_and_input_goes_one_at_a_time() {
    let mut dialogs = ScriptDialogs::default();
    let script = PathBuf::from("s.js");
    let input = |action| DialogInput { dialog: 1, action };
    let number = |value| DialogAction::Change(0, InputValue::Number(value));
    dialogs.push(&script, input(number(1)));
    dialogs.push(&script, input(number(2)));
    dialogs.push(&script, input(DialogAction::Click(1)));
    dialogs.push(&script, input(DialogAction::Click(1)));
    dialogs.push(&script, input(DialogAction::Resize(1, 1)));
    dialogs.push(&script, input(DialogAction::Resize(2, 2)));
    let queued: Vec<_> = dialogs
        .queue
        .iter()
        .map(|queued| queued.input.action.clone())
        .collect();
    assert_eq!(
        queued,
        [
            number(2),
            DialogAction::Click(1),
            DialogAction::Click(1),
            DialogAction::Resize(2, 2)
        ]
    );
    // A closed dialog's waiting input is dropped.
    dialogs.apply(script, vec![DialogChange::Close(1)]);
    assert!(!dialogs.busy());

    let ctx = egui::Context::default();
    let mut editor = editor();
    for _ in 0..2 {
        editor
            .script_dialogs
            .push(&PathBuf::from("s.js"), input(DialogAction::Click(0)));
    }
    frame(&mut editor, &ctx, Vec::new());
    assert_eq!(inputs().len(), 1, "the second waits for the first");
    settle(&mut editor, &ctx);
    assert_eq!(inputs().len(), 2);
}

#[test]
fn a_slider_drag_is_one_undo_step() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = frames(&editor);
    let doc_id = editor.views[editor.active_view].doc_id;
    // What a drag start does.
    editor.doc_mut().editor.begin_control();
    editor.script_dialogs.control = Some(doc_id);
    editor.script_dialogs.dragging = true;
    let script = PathBuf::from("slide.js");
    for value in [3, 4] {
        editor.script_dialogs.push(
            &script,
            DialogInput {
                dialog: 1,
                action: DialogAction::Change(0, InputValue::Number(value)),
            },
        );
        settle(&mut editor, &ctx);
    }
    assert_eq!(frames(&editor), before + 2);
    assert_eq!(editor.script_dialogs.control, Some(doc_id));
    editor.script_dialogs.dragging = false;
    frame(&mut editor, &ctx, Vec::new());
    assert_eq!(editor.script_dialogs.control, None);
    assert!(editor.doc_mut().editor.undo().is_some());
    assert_eq!(frames(&editor), before);
    assert!(editor.doc_mut().editor.undo().is_none());
}

#[test]
fn errors_reach_the_status_and_results_for_closed_documents_are_dropped() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let click = DialogInput {
        dialog: 1,
        action: DialogAction::Click(0),
    };
    editor
        .script_dialogs
        .push(&PathBuf::from("fail.js"), click.clone());
    settle(&mut editor, &ctx);
    assert_eq!(editor.status, "fail.js: boom");

    editor.script_dialogs.push(&PathBuf::from("grow.js"), click);
    frame(&mut editor, &ctx, Vec::new());
    editor.force_close_view(0);
    let before = frames(&editor);
    settle(&mut editor, &ctx);
    assert_eq!(frames(&editor), before);
    assert!(editor.doc_mut().editor.undo().is_none());
}

#[test]
fn input_waits_for_a_script_run_and_a_run_waits_for_input() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    editor.script_run = Some(ScriptRun::Asking {
        path: PathBuf::from("run.js"),
        doc_id: editor.views[editor.active_view].doc_id,
        choices: Vec::new(),
    });
    editor.script_dialogs.push(
        &PathBuf::from("s.js"),
        DialogInput {
            dialog: 1,
            action: DialogAction::Click(0),
        },
    );
    frame(&mut editor, &ctx, Vec::new());
    assert!(inputs().is_empty());
    editor.script_run = None;
    frame(&mut editor, &ctx, Vec::new());
    assert_eq!(inputs().len(), 1);

    editor.start_script(PathBuf::from("run.js"));
    assert!(editor.script_run.is_none());
    assert_eq!(
        editor.status,
        "A script dialog is still working. Try again in a moment."
    );
}

/// Presses Enter on the widget `tabs` presses of Tab reach from no focus.
fn press(editor: &mut Editor, ctx: &egui::Context, tabs: usize) {
    ctx.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
    for _ in 0..tabs {
        frame(editor, ctx, vec![key(egui::Key::Tab)]);
    }
    frame(editor, ctx, vec![key(egui::Key::Enter)]);
    settle(editor, ctx);
}

/// A dialog with one button, whose undo controls follow it.
fn steps_dialog(editor: &mut Editor, ctx: &egui::Context) -> usize {
    hand_over(
        "steps.js",
        vec![DialogChange::Open(view(
            8,
            vec![widget(
                "outline",
                WidgetKind::Button {
                    text: "Generate Outline".into(),
                },
            )],
        ))],
    );
    settle(editor, ctx);
    let before = frames(editor);
    // Title bar, then the button.
    press(editor, ctx, 2);
    assert_eq!(frames(editor), before + 2);
    before
}

fn latest(editor: &Editor) -> ActionStatus {
    match editor.latest_action(Path::new("steps.js")) {
        Latest::Action { status, .. } => status,
        _ => panic!("no action"),
    }
}

#[test]
fn a_handler_result_is_one_action_of_the_steps_the_script_marked() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = steps_dialog(&mut editor, &ctx);
    let status = latest(&editor);
    assert_eq!(status.name, "Script: Generate Outline");
    assert_eq!((status.applied, status.undone), (2, 0));
    assert_eq!(status.undo_step.as_deref(), Some("Second Frame"));
    // Ctrl+Z takes back one step, Ctrl+Alt+Z the rest of the action.
    editor.dispatch(Command::Undo, None);
    assert_eq!(frames(&editor), before + 1);
    editor.dispatch(Command::UndoAction, None);
    assert_eq!(frames(&editor), before);
    assert_eq!(
        editor.status,
        "Undid the script action \u{201c}Script: Generate Outline\u{201d}"
    );
    editor.dispatch(Command::RedoAction, None);
    assert_eq!(frames(&editor), before + 2);
    editor.dispatch(Command::UndoAction, None);
    editor.dispatch(Command::Redo, None);
    assert_eq!(frames(&editor), before + 1);
}

#[test]
fn the_dialog_undo_controls_undo_by_step_and_whole_and_skip_disabled_ones() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = steps_dialog(&mut editor, &ctx);
    // Title bar, button, then the enabled controls: Undo Step and Undo
    // Whole Action; both redo controls are disabled and take no focus.
    press(&mut editor, &ctx, 3);
    assert_eq!(frames(&editor), before + 1);
    assert_eq!(latest(&editor).undone, 1);
    // Now all four are enabled: Undo Whole Action is the second.
    press(&mut editor, &ctx, 4);
    assert_eq!(frames(&editor), before);
    // On the active document the controls work like the shortcuts.
    assert_eq!(
        editor.status,
        "Undid the script action \u{201c}Script: Generate Outline\u{201d}"
    );
    // With nothing applied, Redo Step comes first.
    press(&mut editor, &ctx, 3);
    assert_eq!(frames(&editor), before + 1);
    // The dialog stays open throughout.
    assert_eq!(editor.script_dialogs.windows.len(), 1);
}

#[test]
fn newer_changes_disable_whole_action_undo_with_an_explanation() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = steps_dialog(&mut editor, &ctx);
    editor.add_frame();
    let status = latest(&editor);
    assert!(status.undo_blocked);
    let (enabled, tip) = undo_tip(UndoKind::Whole, &status, "Ctrl+Alt+Z");
    assert!(!enabled);
    assert_eq!(
        tip,
        "Newer changes come after this action. Undo them first."
    );
    // The shortcut explains instead of undoing unrelated work.
    editor.dispatch(Command::UndoAction, None);
    assert_eq!(frames(&editor), before + 3);
    assert_eq!(
        editor.status,
        "The latest change is not a script action. Use Undo to take it back."
    );
    editor.dispatch(Command::Undo, None);
    let (enabled, tip) = undo_tip(UndoKind::Whole, &latest(&editor), "Ctrl+Alt+Z");
    assert!(enabled);
    assert_eq!(
        tip,
        "Undo the 2 applied steps of \u{201c}Script: Generate Outline\u{201d} (Ctrl+Alt+Z)"
    );
}

#[test]
fn undo_controls_follow_the_document_the_action_changed() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = steps_dialog(&mut editor, &ctx);
    let Latest::Action { doc_id, .. } = editor.latest_action(Path::new("steps.js")) else {
        panic!("no action");
    };
    editor.new_document();
    assert_ne!(editor.views[editor.active_view].doc_id, doc_id);
    editor.dialog_undo(doc_id, UndoKind::Whole);
    let index = editor
        .documents
        .iter()
        .position(|entry| entry.id == doc_id)
        .unwrap();
    assert_eq!(
        editor.documents[index].doc.editor.sprite().frames().len(),
        before
    );
    editor.force_close_view(
        editor
            .views
            .iter()
            .position(|view| view.doc_id == doc_id)
            .unwrap(),
    );
    assert!(matches!(
        editor.latest_action(Path::new("steps.js")),
        Latest::Closed
    ));
}

#[test]
fn undo_tips_name_the_step_and_why_a_control_is_disabled() {
    let status = ActionStatus {
        id: 1,
        name: "Outline".into(),
        applied: 1,
        undone: 2,
        undo_step: Some("Create Layer".into()),
        redo_step: Some("Draw".into()),
        undo_blocked: false,
        redo_blocked: false,
    };
    assert_eq!(
        undo_tip(UndoKind::Step, &status, "Ctrl+Z"),
        (
            true,
            "Undo the step \u{201c}Create Layer\u{201d} (Ctrl+Z)".into()
        )
    );
    assert_eq!(
        undo_tip(UndoKind::Whole, &status, "Ctrl+Alt+Z"),
        (
            true,
            "Undo the 1 applied step of \u{201c}Outline\u{201d} (Ctrl+Alt+Z)".into()
        )
    );
    assert_eq!(
        undo_tip(UndoKind::RedoStep, &status, "Ctrl+Shift+Z"),
        (
            true,
            "Redo the step \u{201c}Draw\u{201d} (Ctrl+Shift+Z)".into()
        )
    );
    assert_eq!(
        undo_tip(UndoKind::RedoWhole, &status, "Ctrl+Alt+Shift+Z"),
        (
            true,
            "Redo the 2 undone steps of \u{201c}Outline\u{201d} (Ctrl+Alt+Shift+Z)".into()
        )
    );
    let done = ActionStatus {
        applied: 3,
        undone: 0,
        redo_step: None,
        ..status.clone()
    };
    assert_eq!(
        undo_tip(UndoKind::RedoStep, &done, ""),
        (false, "No step of this action is undone.".into())
    );
    let undone = ActionStatus {
        applied: 0,
        undone: 3,
        undo_step: None,
        redo_blocked: true,
        ..status
    };
    assert_eq!(
        undo_tip(UndoKind::Step, &undone, ""),
        (false, "No step of this action is applied.".into())
    );
    assert_eq!(
        undo_tip(UndoKind::RedoWhole, &undone, ""),
        (
            false,
            "Other undone changes come before this action. Redo them first.".into()
        )
    );
}

#[test]
fn undo_controls_wait_while_the_script_works() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    steps_dialog(&mut editor, &ctx);
    assert!(!editor.dialog_undo_waits());
    editor.script_dialogs.push(
        &PathBuf::from("steps.js"),
        DialogInput {
            dialog: 8,
            action: DialogAction::Click(0),
        },
    );
    assert!(editor.dialog_undo_waits());
    settle(&mut editor, &ctx);
    assert!(!editor.dialog_undo_waits());
    assert_eq!(latest(&editor).applied, 2);
}

/// Presses Z with `modifiers` while no widget has keyboard focus, as after
/// a mouse click.
fn shortcut(editor: &mut Editor, ctx: &egui::Context, modifiers: egui::Modifiers) {
    ctx.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
    let raw = egui::RawInput {
        events: vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key: egui::Key::Z,
                physical_key: Some(egui::Key::Z),
                pressed: true,
                repeat: false,
                modifiers,
            },
        ],
        ..Default::default()
    };
    ctx.run_ui(raw, |_| editor.shortcuts(ctx, None))
        .textures_delta
        .clear();
}

#[test]
fn ctrl_alt_z_and_ctrl_alt_shift_z_undo_and_redo_the_whole_action() {
    let ctx = egui::Context::default();
    let mut editor = editor();
    let before = steps_dialog(&mut editor, &ctx);
    // Shortcuts reach a document only outside the Home view.
    editor.home_open = false;
    let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    let alt = ctrl | egui::Modifiers::ALT;
    shortcut(&mut editor, &ctx, alt);
    assert_eq!(frames(&editor), before);
    shortcut(&mut editor, &ctx, alt | egui::Modifiers::SHIFT);
    assert_eq!(frames(&editor), before + 2);
    shortcut(&mut editor, &ctx, ctrl);
    assert_eq!(frames(&editor), before + 1);
    shortcut(&mut editor, &ctx, ctrl | egui::Modifiers::SHIFT);
    assert_eq!(frames(&editor), before + 2);
}

#[test]
fn a_script_run_becomes_the_latest_action_of_its_dialogs() {
    let mut editor = editor();
    let doc_id = editor.views[editor.active_view].doc_id;
    let before = frames(&editor);
    let mut sprite = editor.doc().editor.sprite().clone();
    sprite.append_frame(100).unwrap();
    editor.finish_script(Path::new("steps.js"), doc_id, Ok(Some(sprite.into())));
    assert_eq!(frames(&editor), before + 1);
    let status = latest(&editor);
    assert_eq!((status.name.as_str(), status.applied), ("steps.js", 1));
}
