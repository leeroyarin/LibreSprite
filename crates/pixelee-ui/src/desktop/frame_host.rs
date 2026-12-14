// SPDX-License-Identifier: GPL-2.0-only

//! The desktop editor as seen by a [`FrameHook`].

use super::*;
use crate::frame_hook::{FrameHook, UiHost};

pub(super) struct FrameHost<'a> {
    pub(super) editor: &'a mut Editor,
    pub(super) ctx: &'a egui::Context,
}

impl UiHost for FrameHost<'_> {
    fn active_document(&mut self) -> Option<(&mut pixelee_editor::Document, Option<&Path>)> {
        if self.editor.home_open {
            return None;
        }
        let doc_id = self.editor.views.get(self.editor.active_view)?.doc_id;
        let entry = self
            .editor
            .documents
            .iter_mut()
            .find(|entry| entry.id == doc_id)?;
        Some((&mut entry.doc.editor, entry.doc.path.as_deref()))
    }

    fn record_edit(&mut self, edit: pixelee_editor::Edit) {
        if !self.editor.views.is_empty() {
            self.editor.record_active_doc_edit(edit);
        }
    }

    fn tool(&self) -> Option<String> {
        let tool = self.editor.tools.get(self.editor.tool)?;
        Some(tool.id().to_owned())
    }

    fn modal_open(&self) -> bool {
        self.editor.modal_open()
    }

    fn request_close(&mut self) {
        self.editor.close_requested = true;
    }

    fn pointer(&self) -> Option<[f32; 2]> {
        let at = self.ctx.input(|input| input.pointer.latest_pos())?;
        Some([at.x, at.y])
    }
}

impl Editor {
    /// Whether a dialog or prompt that blocks the editor is open.
    pub(super) fn modal_open(&self) -> bool {
        self.pending_close_document().is_some()
            || self.close_documents.is_some()
            || self.preferences_dialog.is_some()
            || self.new_sprite.is_some()
            || self.sprite_dialog.is_some()
            || self.output_dialog.kind.is_some()
            || self.grid_dialog.is_some()
            || self.tag_dialog.is_some()
            || self.about_open
            || self.script_run.is_some()
            || self.layers.properties_open()
            || self.colors.editor_open()
    }

    /// Runs the frame hook, if any, and schedules its next run.
    pub(super) fn run_frame_hook(&mut self, ctx: &egui::Context) {
        let Some(mut hook) = self.frame_hook.take() else {
            return;
        };
        let again = hook.frame(&mut FrameHost { editor: self, ctx });
        self.frame_hook = Some(hook);
        if let Some(delay) = again {
            ctx.request_repaint_after(delay);
        }
    }

    pub(super) fn set_frame_hook(&mut self, hook: Option<Box<dyn FrameHook>>) {
        self.frame_hook = hook;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Seen {
        frames: usize,
        tool: Option<String>,
        modal: Vec<bool>,
        layers: Option<usize>,
        pointer: Option<[f32; 2]>,
    }

    struct Probe(Rc<RefCell<Seen>>);

    impl FrameHook for Probe {
        fn frame(&mut self, host: &mut dyn UiHost) -> Option<Duration> {
            let mut seen = self.0.borrow_mut();
            seen.frames += 1;
            seen.tool = host.tool();
            seen.modal.push(host.modal_open());
            seen.pointer = host.pointer();
            seen.layers = host
                .active_document()
                .map(|(doc, _)| doc.sprite().layers().len());
            if seen.frames == 3 {
                host.request_close();
            }
            Some(Duration::from_millis(40))
        }
    }

    fn run_frame(editor: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| editor.ui(ui, None))
            .textures_delta
            .clear();
    }

    #[test]
    fn modal_open_covers_each_blocking_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.ase");
        let mut sprite = pixelee_core::Sprite::empty(4, 4, pixelee_core::Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        sprite
            .add_layer(pixelee_core::Layer::image("A"), 0)
            .unwrap();
        Project::new(sprite).save(&path).unwrap();
        type Open = fn(&mut Editor);
        let opens: [(&str, Open); 13] = [
            ("new sprite", |editor| editor.dispatch(Command::New, None)),
            ("preferences", |editor| {
                editor.dispatch(Command::Preferences, None)
            }),
            ("sprite", |editor| {
                editor.dispatch(Command::CanvasSize, None)
            }),
            ("output", |editor| {
                editor.dispatch(Command::ExportOptions, None)
            }),
            ("grid", |editor| {
                editor.dispatch(Command::GridSettings, None)
            }),
            ("tag", |editor| {
                let frame = editor.doc().editor.frame();
                editor.open_tag_dialog(TagDraft::new(frame));
            }),
            ("about", |editor| editor.about_open = true),
            ("script prompt", |editor| {
                editor.script_run = Some(super::super::script_run::ScriptRun::Asking {
                    path: PathBuf::from("a.js"),
                    doc_id: editor.views[editor.active_view].doc_id,
                    choices: vec![("fs.read", true)],
                });
            }),
            ("layer properties", |editor| {
                let index = editor.doc_index(editor.views[editor.active_view].doc_id);
                let entry = &editor.documents[index];
                editor.layers.open_properties(entry.id, &entry.doc.editor);
            }),
            ("color editor", |editor| {
                let index = editor.doc_index(editor.views[editor.active_view].doc_id);
                let entry = &editor.documents[index];
                editor.colors.open_editor(entry.id, &entry.doc.editor);
            }),
            ("close prompt", |editor| {
                editor.pending_close_view = Some(editor.views[editor.active_view].id);
            }),
            ("close documents", |editor| {
                editor.close_documents = Some(CloseDocuments {
                    exit: false,
                    pending: VecDeque::new(),
                });
            }),
            ("nothing", |_| {}),
        ];
        for (name, open) in opens {
            let mut editor =
                Editor::with_profile(vec![path.clone()], None, None, None, String::new());
            assert!(!editor.modal_open());
            open(&mut editor);
            assert_eq!(editor.modal_open(), name != "nothing", "{name}");
        }
    }

    #[test]
    fn frame_hook_runs_each_frame_and_sees_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.ase");
        let mut sprite = pixelee_core::Sprite::empty(4, 4, pixelee_core::Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        sprite
            .add_layer(pixelee_core::Layer::image("A"), 0)
            .unwrap();
        Project::new(sprite).save(&path).unwrap();
        let mut editor = Editor::with_profile(vec![path], None, None, None, String::new());
        let seen = Rc::new(RefCell::new(Seen::default()));
        editor.set_frame_hook(Some(Box::new(Probe(seen.clone()))));
        let ctx = egui::Context::default();

        let at = Pos2::new(300.0, 200.0);
        run_frame(&mut editor, &ctx, vec![egui::Event::PointerMoved(at)]);
        {
            let seen = seen.borrow();
            assert_eq!(seen.frames, 1);
            assert_eq!(seen.tool.as_deref(), Some(editor.tools[editor.tool].id()));
            assert_eq!(seen.layers, Some(1));
            assert_eq!(seen.modal, [false]);
            assert_eq!(seen.pointer, Some([at.x, at.y]));
        }

        // Edits made through the host are recorded on the active document.
        let mut host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        let (doc, file) = host.active_document().unwrap();
        assert_eq!(file.and_then(Path::file_name), Some("a.ase".as_ref()));
        let edit = doc.set_frame_duration(250).unwrap().unwrap();
        host.record_edit(edit);
        assert!(editor.doc().editor.session().dirty());

        // The Home screen hides the open documents from the hook.
        editor.home_open = true;
        let mut host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert!(host.active_document().is_none());
        editor.home_open = false;

        // A dialog makes the editor modal.
        editor.about_open = true;
        run_frame(&mut editor, &ctx, Vec::new());
        assert_eq!(seen.borrow().modal.last(), Some(&true));
        editor.about_open = false;

        // The hook asks to close on its third frame, as the close button
        // does, and the same frame handles it: the unsaved document prompts,
        // which the hook sees as modal on the next frame.
        run_frame(&mut editor, &ctx, Vec::new());
        assert!(!editor.close_requested);
        assert!(editor.modal_open());
        assert!(!editor.should_close);
        run_frame(&mut editor, &ctx, Vec::new());
        assert_eq!(seen.borrow().modal.last(), Some(&true));
        assert_eq!(seen.borrow().frames, 4);

        // Without a hook nothing runs.
        editor.set_frame_hook(None);
        run_frame(&mut editor, &ctx, Vec::new());
        assert_eq!(seen.borrow().frames, 4);
    }
}
