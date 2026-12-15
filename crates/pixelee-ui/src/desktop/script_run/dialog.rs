// SPDX-License-Identifier: GPL-2.0-only

//! Script dialogs in the editor. The windows mirror what scripts hand over;
//! user input waits in a queue and goes to the owning script one activation
//! at a time, each against the active document as it is when the input is
//! sent, so an event never works on a document that misses an earlier
//! result. A result is one scripted action made of the steps the script
//! marked, and a slider drag is one action of one step. Each dialog shows
//! controls to undo and redo its script's latest action by step or whole.

use super::super::Editor;
use super::ScriptTask;
use pixelee_editor::{ActionStatus, ScriptEdit};
use pixelee_scripting::{
    DialogAction, DialogChange, DialogId, DialogInput, DialogView, InputValue, Widget, WidgetKind,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// LibreSprite's text box flag for word wrapping.
const WORDWRAP: u32 = 0x0200_0000;
const CENTER: u32 = 0x0008_0000;
const RIGHT: u32 = 0x0010_0000;

/// The open script dialogs and the input waiting for their scripts.
#[derive(Default)]
pub(in crate::desktop) struct ScriptDialogs {
    windows: Vec<DialogWindow>,
    queue: VecDeque<Queued>,
    pending: Option<Pending>,
    /// The document whose control gesture a slider drag opened, kept open
    /// until the drag's last result is in.
    control: Option<usize>,
    /// Whether a script slider is being dragged.
    dragging: bool,
    /// Each script's latest scripted action: its document and action ID.
    actions: HashMap<PathBuf, (usize, u64)>,
}

struct DialogWindow {
    script: PathBuf,
    view: DialogView,
    /// The size last reported to the script.
    size: Option<(u32, u32)>,
    /// Image view textures and the pixels they show.
    textures: HashMap<usize, (egui::TextureHandle, Arc<[u8]>)>,
}

struct Queued {
    script: PathBuf,
    input: DialogInput,
}

struct Pending {
    doc_id: usize,
    script: PathBuf,
    /// The name its result's scripted action gets.
    name: String,
    task: Box<dyn ScriptTask>,
}

/// What a script dialog's undo controls show.
enum Latest {
    /// The script has changed no document yet.
    None,
    /// The document it changed last is closed.
    Closed,
    /// Its action is no longer in the undo history.
    Gone,
    Action {
        doc_id: usize,
        status: ActionStatus,
    },
}

/// An undo control pressed in a script dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UndoKind {
    Step,
    Whole,
    RedoStep,
    RedoWhole,
}

/// The shortcut text for each undo control, in `UndoKind` order.
type ShortcutTexts = [String; 4];

impl ScriptDialogs {
    /// Applies what a script handed over.
    fn apply(&mut self, script: PathBuf, changes: Vec<DialogChange>) {
        for change in changes {
            match change {
                DialogChange::Open(view) => self.windows.push(DialogWindow {
                    script: script.clone(),
                    view,
                    size: None,
                    textures: HashMap::new(),
                }),
                DialogChange::Update {
                    id,
                    title,
                    closable,
                    widgets,
                } => {
                    if let Some(window) = self.window_mut(id) {
                        if let Some(title) = title {
                            window.view.title = title;
                        }
                        if let Some(closable) = closable {
                            window.view.closable = closable;
                        }
                        for (index, widget) in widgets {
                            if let Some(slot) = window.view.widgets.get_mut(index) {
                                *slot = widget;
                            }
                        }
                    }
                }
                DialogChange::Close(id) => {
                    self.windows.retain(|window| window.view.id != id);
                    self.queue.retain(|queued| queued.input.dialog != id);
                }
            }
        }
    }

    fn window_mut(&mut self, id: DialogId) -> Option<&mut DialogWindow> {
        self.windows.iter_mut().find(|window| window.view.id == id)
    }

    /// Queues input for a script. A change or resize replaces the one
    /// still waiting for the same widget or window, so a drag does not pile
    /// up events.
    pub(in crate::desktop) fn push(&mut self, script: &Path, input: DialogInput) {
        if let Some(last) = self.queue.back_mut()
            && last.input.dialog == input.dialog
            && match (&last.input.action, &input.action) {
                (DialogAction::Change(old, _), DialogAction::Change(new, _)) => old == new,
                (DialogAction::Resize(..), DialogAction::Resize(..)) => true,
                _ => false,
            }
        {
            last.input = input;
            return;
        }
        self.queue.push_back(Queued {
            script: script.to_path_buf(),
            input,
        });
    }

    /// Whether input is waiting or running.
    pub(in crate::desktop) fn busy(&self) -> bool {
        self.pending.is_some() || !self.queue.is_empty()
    }

    /// Notes the scripted action a script's result recorded.
    pub(in crate::desktop) fn recorded(&mut self, script: &Path, doc_id: usize, action: u64) {
        self.actions.insert(script.to_path_buf(), (doc_id, action));
    }

    /// The name of the scripted action `queued` makes: the dialog title and
    /// the widget's text, or its ID when it has no text.
    fn action_name(&self, queued: &Queued) -> String {
        let Some(window) = self
            .windows
            .iter()
            .find(|window| window.view.id == queued.input.dialog)
        else {
            return "Script dialog".into();
        };
        let title = &window.view.title;
        let what = match &queued.input.action {
            DialogAction::Click(index) | DialogAction::Change(index, _) => {
                match window.view.widgets.get(*index) {
                    Some(widget) => match &widget.kind {
                        WidgetKind::Button { text }
                        | WidgetKind::LinkLabel { text, .. }
                        | WidgetKind::CheckBox { text, .. }
                            if !text.is_empty() =>
                        {
                            text.clone()
                        }
                        _ => widget.name.clone(),
                    },
                    None => String::new(),
                }
            }
            DialogAction::Close => "Close".into(),
            DialogAction::Resize(..) => "Resize".into(),
        };
        if what.is_empty() {
            title.clone()
        } else {
            format!("{title}: {what}")
        }
    }
}

impl Editor {
    /// Applies dialog changes, sends waiting input, applies finished
    /// results and shows the dialogs.
    pub(super) fn script_dialogs_ui(&mut self, ctx: &egui::Context) {
        let Some(runner) = self.script_runner else {
            return;
        };
        for (script, changes) in (runner.dialog_changes)() {
            self.script_dialogs.apply(script, changes);
        }
        if let Some(mut pending) = self.script_dialogs.pending.take() {
            match pending.task.poll() {
                Some(result) => {
                    self.finish_dialog_input(pending.doc_id, &pending.script, &pending.name, result)
                }
                None => self.script_dialogs.pending = Some(pending),
            }
        }
        // A script run has the document until it ends.
        if self.script_dialogs.pending.is_none()
            && self.script_run.is_none()
            && let Some(queued) = self.script_dialogs.queue.pop_front()
        {
            let doc_id = self.views[self.active_view].doc_id;
            let name = self.script_dialogs.action_name(&queued);
            let presets = self.tool_presets();
            let doc = self.doc();
            let task = (runner.dialog_input)(
                &queued.script,
                queued.input,
                Some((&doc.editor, doc.path.as_deref())),
                &presets,
            );
            self.script_dialogs.pending = Some(Pending {
                doc_id,
                script: queued.script,
                name,
                task,
            });
        }
        if !self.script_dialogs.dragging
            && !self.script_dialogs.busy()
            && let Some(doc_id) = self.script_dialogs.control.take()
            && let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id)
        {
            self.documents[index].doc.editor.end_control();
        }
        self.show_script_dialogs(ctx);
        if self.script_dialogs.busy() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn finish_dialog_input(
        &mut self,
        doc_id: usize,
        script: &Path,
        name: &str,
        result: Result<Option<ScriptEdit>, String>,
    ) {
        let edit = match result {
            Ok(edit) => edit,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        // The document may have closed while the script worked.
        if let Some(edit) = edit
            && let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id)
        {
            match self.documents[index]
                .doc
                .editor
                .record_script_action(name, edit)
            {
                Ok((action, Some(edit))) => {
                    self.record_doc_edit(doc_id, edit);
                    self.script_dialogs.recorded(script, doc_id, action);
                }
                Ok((_, None)) => {}
                Err(error) => self.status = error.to_string(),
            }
        }
    }

    /// Where `script`'s latest scripted action stands.
    fn latest_action(&self, script: &Path) -> Latest {
        let Some(&(doc_id, action)) = self.script_dialogs.actions.get(script) else {
            return Latest::None;
        };
        let Some(entry) = self.documents.iter().find(|entry| entry.id == doc_id) else {
            return Latest::Closed;
        };
        match entry.doc.editor.session().action_status(action) {
            Some(status) => Latest::Action { doc_id, status },
            None => Latest::Gone,
        }
    }

    /// Whether a script dialog's undo controls must wait: the script is
    /// working or a control drag is open.
    fn dialog_undo_waits(&self) -> bool {
        self.script_dialogs.busy()
            || self.script_dialogs.dragging
            || self.script_dialogs.control.is_some()
            || self.script_run.is_some()
    }

    /// Runs an undo control of a script dialog on the document its action
    /// changed; on the active document it works like the shortcut.
    fn dialog_undo(&mut self, doc_id: usize, kind: UndoKind) {
        let (redo, whole) = match kind {
            UndoKind::Step => (false, false),
            UndoKind::Whole => (false, true),
            UndoKind::RedoStep => (true, false),
            UndoKind::RedoWhole => (true, true),
        };
        if self.views[self.active_view].doc_id == doc_id {
            self.undo_by(redo, whole);
            return;
        }
        let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id) else {
            return;
        };
        let editor = &mut self.documents[index].doc.editor;
        let edit = match kind {
            UndoKind::Step => editor.undo(),
            UndoKind::Whole => editor.undo_action(),
            UndoKind::RedoStep => editor.redo(),
            UndoKind::RedoWhole => editor.redo_action(),
        };
        if let Some(edit) = edit {
            self.record_doc_edit(doc_id, edit);
        }
    }

    fn show_script_dialogs(&mut self, ctx: &egui::Context) {
        let mut windows = std::mem::take(&mut self.script_dialogs.windows);
        let mut inputs = Vec::new();
        let mut drag = Drag::default();
        let waits = self.dialog_undo_waits();
        let latest: Vec<Latest> = windows
            .iter()
            .map(|window| self.latest_action(&window.script))
            .collect();
        let shortcuts = shortcut_texts(ctx);
        let mut undo = None;
        let mut latest = latest.into_iter();
        windows.retain_mut(|window| {
            let latest = latest.next().unwrap_or(Latest::None);
            let mut open = true;
            let shown = egui::Window::new(window.view.title.as_str())
                .id(egui::Id::unique(("script_dialog", window.view.id)))
                .collapsible(false)
                .resizable(true)
                .open_if(window.view.closable, &mut open)
                .show(ctx, |ui| {
                    dialog_contents(ui, window, &mut inputs, &mut drag);
                    ui.separator();
                    if let Some(pressed) = undo_controls(ui, &latest, waits, &shortcuts) {
                        undo = Some(pressed);
                    }
                });
            if !open {
                inputs.push((window.script.clone(), window.view.id, DialogAction::Close));
                return false;
            }
            if let Some(shown) = shown {
                let size = shown.response.rect.size();
                let size = (size.x.round() as u32, size.y.round() as u32);
                if window.size != Some(size) {
                    window.size = Some(size);
                    inputs.push((
                        window.script.clone(),
                        window.view.id,
                        DialogAction::Resize(size.0, size.1),
                    ));
                }
            }
            true
        });
        self.script_dialogs.windows = windows;
        if let Some((doc_id, kind)) = undo {
            self.dialog_undo(doc_id, kind);
        }
        if drag.started && self.script_dialogs.control.is_none() {
            let doc_id = self.views[self.active_view].doc_id;
            self.doc_mut().editor.begin_control();
            self.script_dialogs.control = Some(doc_id);
        }
        if drag.started {
            self.script_dialogs.dragging = true;
        }
        if drag.stopped {
            self.script_dialogs.dragging = false;
        }
        for (script, dialog, action) in inputs {
            self.script_dialogs
                .push(&script, DialogInput { dialog, action });
        }
    }
}

/// The shortcut text for each undo control, as the platform writes it.
fn shortcut_texts(ctx: &egui::Context) -> ShortcutTexts {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let alt = Modifiers::COMMAND.plus(Modifiers::ALT);
    [
        KeyboardShortcut::new(Modifiers::COMMAND, Key::Z),
        KeyboardShortcut::new(alt, Key::Z),
        KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z),
        KeyboardShortcut::new(alt.plus(Modifiers::SHIFT), Key::Z),
    ]
    .map(|shortcut| ctx.format_shortcut(&shortcut))
}

/// Shows a dialog's undo controls for its script's latest action and
/// returns the one pressed, with the document to run it on.
fn undo_controls(
    ui: &mut egui::Ui,
    latest: &Latest,
    waits: bool,
    shortcuts: &ShortcutTexts,
) -> Option<(usize, UndoKind)> {
    let (summary, action) = match latest {
        Latest::None => ("No script action to undo yet.".to_owned(), None),
        Latest::Closed => (
            "The document this script changed last is closed.".to_owned(),
            None,
        ),
        Latest::Gone => (
            "This script's last action is no longer in the undo history.".to_owned(),
            None,
        ),
        Latest::Action { doc_id, status } => {
            let total = status.applied + status.undone;
            let steps = if total == 1 { "step" } else { "steps" };
            (
                format!(
                    "Last action: {} \u{2014} {} of {total} {steps} applied",
                    status.name, status.applied
                ),
                Some((*doc_id, status)),
            )
        }
    };
    ui.label(summary);
    let mut pressed = None;
    ui.horizontal_wrapped(|ui| {
        for (kind, text, shortcut) in [
            (UndoKind::Step, "Undo Step", &shortcuts[0]),
            (UndoKind::Whole, "Undo Whole Action", &shortcuts[1]),
            (UndoKind::RedoStep, "Redo Step", &shortcuts[2]),
            (UndoKind::RedoWhole, "Redo Whole Action", &shortcuts[3]),
        ] {
            let (enabled, tip) = match action {
                None => (
                    false,
                    "Nothing this script did can be undone here.".to_owned(),
                ),
                Some(_) if waits => (
                    false,
                    "Wait until the script's current work is done.".to_owned(),
                ),
                Some((_, status)) => undo_tip(kind, status, shortcut),
            };
            let response = ui.add_enabled(enabled, egui::Button::new(text));
            let response = if enabled {
                response.on_hover_text(tip)
            } else {
                response.on_disabled_hover_text(tip)
            };
            if response.clicked()
                && let Some((doc_id, _)) = action
            {
                pressed = Some((doc_id, kind));
            }
        }
    });
    pressed
}

/// Whether an undo control can run, and its tooltip: what it would do with
/// its shortcut, or why it cannot.
fn undo_tip(kind: UndoKind, status: &ActionStatus, shortcut: &str) -> (bool, String) {
    let name = &status.name;
    let steps = |count: usize| if count == 1 { "step" } else { "steps" };
    match kind {
        UndoKind::Step | UndoKind::Whole if status.undo_blocked => (
            false,
            "Newer changes come after this action. Undo them first.".into(),
        ),
        UndoKind::Step | UndoKind::Whole if status.applied == 0 => {
            (false, "No step of this action is applied.".into())
        }
        UndoKind::RedoStep | UndoKind::RedoWhole if status.redo_blocked => (
            false,
            "Other undone changes come before this action. Redo them first.".into(),
        ),
        UndoKind::RedoStep | UndoKind::RedoWhole if status.undone == 0 => {
            (false, "No step of this action is undone.".into())
        }
        UndoKind::Step => (
            true,
            format!(
                "Undo the step \u{201c}{}\u{201d} ({shortcut})",
                status.undo_step.as_deref().unwrap_or(name)
            ),
        ),
        UndoKind::Whole => (
            true,
            format!(
                "Undo the {} applied {} of \u{201c}{name}\u{201d} ({shortcut})",
                status.applied,
                steps(status.applied)
            ),
        ),
        UndoKind::RedoStep => (
            true,
            format!(
                "Redo the step \u{201c}{}\u{201d} ({shortcut})",
                status.redo_step.as_deref().unwrap_or(name)
            ),
        ),
        UndoKind::RedoWhole => (
            true,
            format!(
                "Redo the {} undone {} of \u{201c}{name}\u{201d} ({shortcut})",
                status.undone,
                steps(status.undone)
            ),
        ),
    }
}

/// Slider drags seen this frame.
#[derive(Default)]
struct Drag {
    started: bool,
    stopped: bool,
}

/// `open` for a window with a close button, nothing for one without.
trait OpenIf<'a> {
    fn open_if(self, closable: bool, open: &'a mut bool) -> Self;
}

impl<'a> OpenIf<'a> for egui::Window<'a> {
    fn open_if(self, closable: bool, open: &'a mut bool) -> Self {
        if closable { self.open(open) } else { self }
    }
}

type Inputs = Vec<(PathBuf, DialogId, DialogAction)>;

/// Lays the widgets out like LibreSprite: a grid as wide as the longest
/// row, where each row's first widget takes the columns the row lacks.
fn dialog_contents(
    ui: &mut egui::Ui,
    window: &mut DialogWindow,
    inputs: &mut Inputs,
    drag: &mut Drag,
) {
    let DialogWindow {
        script,
        view,
        textures,
        ..
    } = window;
    let columns = view.rows.iter().map(Vec::len).max().unwrap_or(0);
    let id = view.id;
    egui::Grid::new(("script_dialog_grid", id))
        .num_columns(columns.max(1))
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            for row in &view.rows {
                for (position, &index) in row.iter().enumerate() {
                    let Some(widget) = view.widgets.get_mut(index) else {
                        continue;
                    };
                    for action in widget_ui(ui, id, index, widget, textures, drag) {
                        inputs.push((script.clone(), id, action));
                    }
                    if position == 0 {
                        for _ in row.len()..columns {
                            ui.label("");
                        }
                    }
                }
                ui.end_row();
            }
        });
}

/// Shows one widget and returns the input it produced.
fn widget_ui(
    ui: &mut egui::Ui,
    id: DialogId,
    index: usize,
    widget: &mut Widget,
    textures: &mut HashMap<usize, (egui::TextureHandle, Arc<[u8]>)>,
    drag: &mut Drag,
) -> Vec<DialogAction> {
    widget_actions(ui, id, index, &mut widget.kind, textures, drag).unwrap_or_default()
}

fn widget_actions(
    ui: &mut egui::Ui,
    id: DialogId,
    index: usize,
    kind: &mut WidgetKind,
    textures: &mut HashMap<usize, (egui::TextureHandle, Arc<[u8]>)>,
    drag: &mut Drag,
) -> Option<Vec<DialogAction>> {
    let change = |value| Some(vec![DialogAction::Change(index, value)]);
    match kind {
        WidgetKind::Label { text } => {
            ui.label(text.as_str());
            None
        }
        WidgetKind::TextBox { text, align } => {
            let layout = if *align & CENTER != 0 {
                egui::Layout::top_down(egui::Align::Center)
            } else if *align & RIGHT != 0 {
                egui::Layout::top_down(egui::Align::Max)
            } else {
                egui::Layout::top_down(egui::Align::Min)
            };
            let wrap = *align & WORDWRAP != 0;
            ui.with_layout(layout, |ui| {
                let label = egui::Label::new(text.as_str());
                ui.add(if wrap { label.wrap() } else { label.extend() });
            });
            None
        }
        WidgetKind::Button { text } => ui
            .button(text.as_str())
            .clicked()
            .then(|| vec![DialogAction::Click(index)]),
        WidgetKind::LinkLabel { text, url } => {
            let clicked = ui.link(text.as_str()).on_hover_text(url.as_str()).clicked();
            if clicked && !url.is_empty() {
                // As in LibreSprite, the link opens before the event.
                let _ = sdl3::url::open_url(url);
            }
            clicked.then(|| vec![DialogAction::Click(index)])
        }
        WidgetKind::CheckBox { text, checked } => ui
            .checkbox(checked, text.as_str())
            .changed()
            // LibreSprite reports the change, then the click.
            .then(|| {
                vec![
                    DialogAction::Change(index, InputValue::Checked(*checked)),
                    DialogAction::Click(index),
                ]
            }),
        WidgetKind::Entry { value, max_size } => {
            let edit = egui::TextEdit::singleline(value).char_limit(*max_size as usize);
            if ui.add(edit).changed() {
                change(InputValue::Text(value.clone()))
            } else {
                None
            }
        }
        WidgetKind::IntEntry { value, min, max } => {
            let (low, high) = (*min, (*max).max(*min));
            *value = (*value).clamp(low, high);
            if ui
                .add(egui::DragValue::new(value).range(low..=high))
                .changed()
            {
                change(InputValue::Number(*value))
            } else {
                None
            }
        }
        WidgetKind::Slider { value, min, max } => {
            let response = ui.add(egui::Slider::new(value, *min..=(*max).max(*min)));
            drag.started |= response.drag_started();
            drag.stopped |= response.drag_stopped();
            if response.changed() {
                change(InputValue::Number(*value))
            } else {
                None
            }
        }
        WidgetKind::Dropdown { options, selected } => {
            let before = *selected;
            let text = usize::try_from(*selected)
                .ok()
                .and_then(|index| options.get(index))
                .cloned()
                .unwrap_or_default();
            egui::ComboBox::from_id_salt(("script_dropdown", id, index))
                .selected_text(text)
                .show_ui(ui, |ui| {
                    for (option, label) in options.iter().enumerate() {
                        ui.selectable_value(selected, option as i32, label.as_str());
                    }
                });
            (*selected != before)
                .then(|| vec![DialogAction::Change(index, InputValue::Selected(*selected))])
        }
        WidgetKind::ListBox {
            items: list,
            selected,
        }
        | WidgetKind::PaletteList {
            names: list,
            selected,
        } => {
            let before = *selected;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("script_list", id, index))
                    .max_height(140.0)
                    .show(ui, |ui| {
                        for (item, label) in list.iter().enumerate() {
                            ui.selectable_value(selected, item as i32, label.as_str());
                        }
                    });
            });
            (*selected != before)
                .then(|| vec![DialogAction::Change(index, InputValue::Selected(*selected))])
        }
        WidgetKind::Color { rgba } => {
            let mut color = rgba.to_le_bytes();
            if ui
                .color_edit_button_srgba_unmultiplied(&mut color)
                .changed()
            {
                *rgba = u32::from_le_bytes(color);
                change(InputValue::Color(*rgba))
            } else {
                None
            }
        }
        WidgetKind::ImageView {
            width,
            height,
            pixels,
        } => {
            if *width == 0 || *height == 0 {
                return None;
            }
            let size = [*width as usize, *height as usize];
            let texture = match textures.get_mut(&index) {
                Some((texture, shown)) if Arc::ptr_eq(shown, pixels) => texture.clone(),
                _ => {
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, pixels);
                    let texture = ui.ctx().load_texture(
                        format!("script_image_{id}_{index}"),
                        image,
                        egui::TextureOptions::NEAREST,
                    );
                    textures.insert(index, (texture.clone(), pixels.clone()));
                    texture
                }
            };
            ui.image((texture.id(), egui::vec2(*width as f32, *height as f32)));
            None
        }
    }
}

#[cfg(test)]
mod tests;
