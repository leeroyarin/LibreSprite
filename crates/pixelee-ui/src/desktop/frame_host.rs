// SPDX-License-Identifier: GPL-2.0-only

//! The desktop editor as seen by a [`FrameHook`].

use super::*;
use crate::frame_hook::{
    FrameHook, InputEvent, Key, Mods, PointerButton, Screenshot, UiHost, Widget,
};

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

    fn inject(&mut self, event: InputEvent) {
        let events = egui_events(event, &mut self.editor.injected_mods);
        self.editor.injected.extend(events);
    }

    fn widgets(&self) -> Vec<Widget> {
        self.editor.widget_tree.widgets()
    }

    fn cursor_shape(&self) -> &'static str {
        let screen = self.ctx.input(|input| input.content_rect());
        match self.ctx.input(|input| input.pointer.latest_pos()) {
            Some(at) if screen.contains(at) => cursor_name(self.editor.cursor_icon),
            _ => "outside",
        }
    }

    fn screen_rect(&self) -> [f32; 4] {
        let screen = self.ctx.input(|input| input.content_rect());
        [screen.min.x, screen.min.y, screen.width(), screen.height()]
    }

    fn scale(&self) -> f32 {
        self.ctx.pixels_per_point()
    }

    fn request_screenshot(&mut self) {
        self.editor.screenshot = None;
        self.editor.screenshot_wanted = true;
    }

    fn take_screenshot(&mut self) -> Option<Screenshot> {
        self.editor.screenshot.take()
    }

    fn active_cel_screen(&self) -> Option<[f32; 4]> {
        let canvas = self.editor.recorder_canvas()?;
        let doc = &self.editor.doc().editor;
        let (sprite, frame, layer) = (doc.sprite(), doc.frame(), doc.layer()?);
        let cel = sprite.cel(frame, layer)?;
        let image = sprite.image(frame, layer)?;
        let [sx, sy] = canvas.scale;
        Some([
            canvas.origin.x + f32::from(cel.x) * sx,
            canvas.origin.y + f32::from(cel.y) * sy,
            image.width() as f32 * sx,
            image.height() as f32 * sy,
        ])
    }
}

/// The egui events for an injected event; `held` tracks the modifiers injected input holds.
pub(super) fn egui_events(event: InputEvent, held: &mut Modifiers) -> Vec<egui::Event> {
    let mut events = Vec::new();
    let mut hold = |mods: Mods, events: &mut Vec<egui::Event>| {
        let modifiers = egui_modifiers(mods);
        if modifiers != *held {
            *held = modifiers;
            events.push(egui::Event::ModifiersChanged(modifiers));
        }
        modifiers
    };
    match event {
        InputEvent::PointerMove { pos, mods } => {
            hold(mods, &mut events);
            events.push(egui::Event::PointerMoved(Pos2::from(pos)));
        }
        InputEvent::PointerButton {
            pos,
            button,
            pressed,
            mods,
        } => {
            let modifiers = hold(mods, &mut events);
            events.push(egui::Event::PointerButton {
                pos: Pos2::from(pos),
                button: match button {
                    PointerButton::Left => egui::PointerButton::Primary,
                    PointerButton::Right => egui::PointerButton::Secondary,
                    PointerButton::Middle => egui::PointerButton::Middle,
                },
                pressed,
                modifiers,
            });
        }
        InputEvent::Wheel { pos, delta, mods } => {
            let modifiers = hold(mods, &mut events);
            events.push(egui::Event::PointerMoved(Pos2::from(pos)));
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(-delta[0], -delta[1]),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers,
            });
        }
        InputEvent::Key {
            key,
            pressed,
            text,
            mods,
        } => {
            let modifiers = hold(mods, &mut events);
            let key = egui_key(key);
            if pressed && modifiers.command && !modifiers.shift && !modifiers.alt {
                match key {
                    egui::Key::C => events.push(egui::Event::Copy),
                    egui::Key::X => events.push(egui::Event::Cut),
                    _ => {}
                }
            }
            events.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            });
            if let Some(text) = text.filter(|_| pressed && !modifiers.command && !modifiers.alt) {
                events.push(egui::Event::Text(text.to_string()));
            }
        }
        InputEvent::Text(text) => events.push(egui::Event::Text(text)),
        InputEvent::Modifiers(mods) => {
            hold(mods, &mut events);
        }
    }
    events
}

/// `ctrl` is the command modifier: Cmd on macOS, Ctrl elsewhere.
fn egui_modifiers(mods: Mods) -> Modifiers {
    let mac = cfg!(target_os = "macos");
    Modifiers {
        alt: mods.alt,
        ctrl: mods.ctrl && !mac,
        shift: mods.shift,
        mac_cmd: mods.ctrl && mac,
        command: mods.ctrl,
    }
}

fn egui_key(key: Key) -> egui::Key {
    use egui::Key as K;
    match key {
        Key::Letter(letter) => {
            K::from_name(&letter.to_ascii_uppercase().to_string()).unwrap_or(K::A)
        }
        Key::Digit(digit) => K::from_name(&digit.min(9).to_string()).unwrap_or(K::Num0),
        Key::Space => K::Space,
        Key::Minus => K::Minus,
        Key::Equals => K::Equals,
        Key::Semicolon => K::Semicolon,
        Key::Period => K::Period,
        Key::F(number) => K::from_name(&format!("F{}", number.clamp(1, 12))).unwrap_or(K::F1),
        Key::Enter => K::Enter,
        Key::Escape => K::Escape,
        Key::Tab => K::Tab,
        Key::Backspace => K::Backspace,
        Key::Delete => K::Delete,
        Key::Home => K::Home,
        Key::End => K::End,
        Key::PageUp => K::PageUp,
        Key::PageDown => K::PageDown,
        Key::Left => K::ArrowLeft,
        Key::Right => K::ArrowRight,
        Key::Up => K::ArrowUp,
        Key::Down => K::ArrowDown,
    }
}

/// The test server's name for an egui cursor.
pub(super) fn cursor_name(icon: egui::CursorIcon) -> &'static str {
    use egui::CursorIcon as C;
    match icon {
        C::Default => "arrow",
        C::None => "none",
        C::PointingHand => "hand",
        C::Crosshair => "crosshair",
        C::NotAllowed | C::NoDrop => "forbidden",
        C::AllScroll => "scroll",
        C::Move | C::Grab | C::Grabbing => "move",
        C::Copy | C::Alias => "arrowPlus",
        C::ResizeVertical | C::ResizeRow => "sizeNS",
        C::ResizeHorizontal | C::ResizeColumn => "sizeWE",
        C::ResizeNorth => "sizeN",
        C::ResizeNorthEast => "sizeNE",
        C::ResizeEast => "sizeE",
        C::ResizeSouthEast => "sizeSE",
        C::ResizeSouth => "sizeS",
        C::ResizeSouthWest => "sizeSW",
        C::ResizeWest => "sizeW",
        C::ResizeNorthWest => "sizeNW",
        _ => "custom",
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

    /// A hook that only turns on the AccessKit tree and, optionally, drops native input.
    struct Idle(bool);

    impl FrameHook for Idle {
        fn frame(&mut self, _host: &mut dyn UiHost) -> Option<Duration> {
            None
        }

        fn ignores_native_input(&self) -> bool {
            self.0
        }
    }

    fn sprite_file(dir: &Path, sprite: pixelee_core::Sprite) -> PathBuf {
        let path = dir.join("a.ase");
        Project::new(sprite).save(&path).unwrap();
        path
    }

    fn testing_editor(path: PathBuf) -> (Editor, egui::Context) {
        let mut editor = Editor::with_profile(vec![path], None, None, None, String::new());
        editor.set_frame_hook(Some(Box::new(Idle(true))));
        (editor, egui::Context::default())
    }

    fn plain_sprite() -> pixelee_core::Sprite {
        let mut sprite = pixelee_core::Sprite::empty(4, 4, pixelee_core::Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        sprite
            .add_layer(pixelee_core::Layer::image("A"), 0)
            .unwrap();
        sprite
    }

    /// One frame as the desktop loop runs it: injected input first, then the frame, then the
    /// cursor, the AccessKit tree and a 4x3 picture when one was asked for.
    fn loop_frame(editor: &mut Editor, ctx: &egui::Context, time: f64) {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            time: Some(time),
            ..Default::default()
        };
        raw.events.append(&mut editor.injected);
        editor.record_input(ctx, &raw.events, 1.0);
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        editor.keep_frame_output(&mut out.platform_output);
        if editor.screenshot_wanted {
            let screen = egui::ColorImage::new([4, 3], vec![egui::Color32::WHITE; 12]);
            editor.keep_screen(None, &screen);
        }
    }

    fn find<'a>(widgets: &'a [Widget], role: &str, text: &str) -> Option<&'a Widget> {
        widgets.iter().find_map(|widget| {
            (widget.role == role && widget.text == text)
                .then_some(widget)
                .or_else(|| find(&widget.children, role, text))
        })
    }

    #[test]
    fn test_server_first_click_reaches_target() {
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, ctx) = testing_editor(sprite_file(dir.path(), plain_sprite()));
        // The layout settles over the first frames, as in the window.
        for frame in 0..3 {
            loop_frame(&mut editor, &ctx, f64::from(frame) * 0.01);
        }
        let widgets = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        }
        .widgets();
        let eraser = find(&widgets, "Button", "Eraser").expect("the Eraser button");
        let [x, y, w, h] = eraser.rect;
        let at = [x + w / 2.0, y + h / 2.0];
        assert_eq!(editor.tools[editor.tool].id(), "pencil");
        let steps = [
            InputEvent::PointerMove {
                pos: at,
                mods: Mods::default(),
            },
            InputEvent::PointerButton {
                pos: at,
                button: PointerButton::Left,
                pressed: true,
                mods: Mods::default(),
            },
            InputEvent::PointerButton {
                pos: at,
                button: PointerButton::Left,
                pressed: false,
                mods: Mods::default(),
            },
        ];
        // The first injected click after launch reaches its button.
        for (index, step) in steps.into_iter().enumerate() {
            FrameHost {
                editor: &mut editor,
                ctx: &ctx,
            }
            .inject(step);
            loop_frame(&mut editor, &ctx, 0.1 + 0.05 * index as f64);
        }
        assert_eq!(editor.tools[editor.tool].id(), "eraser");
        loop_frame(&mut editor, &ctx, 0.5);
        // The pointer the UI reports is the injected one.
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.pointer(), Some(at));
        assert_eq!(host.scale(), 1.0);
        assert_eq!(host.screen_rect(), [0.0, 0.0, 960.0, 624.0]);
        let widgets = host.widgets();
        assert!(find(&widgets, "Button", "Eraser").unwrap().selected);
        assert!(!find(&widgets, "Button", "Pencil").unwrap().selected);
    }

    #[test]
    fn native_input_is_dropped_while_testing() {
        use sdl3::event::Event as Sdl;
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, _) = testing_editor(sprite_file(dir.path(), plain_sprite()));
        assert!(editor.ignores_native_input());
        editor.set_frame_hook(Some(Box::new(Idle(false))));
        assert!(!editor.ignores_native_input());
        editor.set_frame_hook(None);
        assert!(!editor.ignores_native_input());
        let window = |win_event| Sdl::Window {
            timestamp: 0,
            window_id: 1,
            win_event,
        };
        assert!(is_native_input(&window(WindowEvent::MouseLeave)));
        assert!(is_native_input(&window(WindowEvent::MouseEnter)));
        assert!(is_native_input(&Sdl::TextInput {
            timestamp: 0,
            window_id: 1,
            text: "a".into(),
        }));
        assert!(!is_native_input(&window(WindowEvent::FocusGained)));
        assert!(!is_native_input(&window(WindowEvent::CloseRequested)));
        assert!(!is_native_input(&Sdl::Quit { timestamp: 0 }));
        assert!(!is_native_input(&Sdl::DropFile {
            timestamp: 0,
            window_id: 1,
            filename: "a.png".into(),
        }));
    }

    #[test]
    fn injected_events_become_egui_input() {
        let mut held = Modifiers::NONE;
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let command = egui_modifiers(ctrl);
        assert!(command.command);
        assert_eq!(command.mac_cmd, cfg!(target_os = "macos"));
        assert_eq!(command.ctrl, !cfg!(target_os = "macos"));
        let events = egui_events(
            InputEvent::Key {
                key: Key::Letter('c'),
                pressed: true,
                text: Some('c'),
                mods: ctrl,
            },
            &mut held,
        );
        assert_eq!(
            events,
            [
                egui::Event::ModifiersChanged(command),
                egui::Event::Copy,
                egui::Event::Key {
                    key: egui::Key::C,
                    physical_key: Some(egui::Key::C),
                    pressed: true,
                    repeat: false,
                    modifiers: command,
                },
            ]
        );
        assert_eq!(held, command);
        // Held modifiers are not announced again; Cut needs Ctrl alone.
        let events = egui_events(
            InputEvent::Key {
                key: Key::Letter('x'),
                pressed: true,
                text: Some('x'),
                mods: ctrl,
            },
            &mut held,
        );
        assert_eq!(events[0], egui::Event::Cut);
        assert_eq!(events.len(), 2);
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        let events = egui_events(
            InputEvent::Key {
                key: Key::Letter('x'),
                pressed: true,
                text: Some('X'),
                mods: Mods {
                    ctrl: true,
                    shift: true,
                    alt: false,
                },
            },
            &mut held,
        );
        assert!(!events.contains(&egui::Event::Cut));
        // A printable key types its character when pressed without Ctrl or Alt.
        let events = egui_events(
            InputEvent::Key {
                key: Key::Letter('b'),
                pressed: true,
                text: Some('B'),
                mods: shift,
            },
            &mut held,
        );
        assert_eq!(events.last(), Some(&egui::Event::Text("B".into())));
        assert_eq!(
            events[0],
            egui::Event::ModifiersChanged(egui_modifiers(shift))
        );
        let released = egui_events(
            InputEvent::Key {
                key: Key::Letter('b'),
                pressed: false,
                text: Some('B'),
                mods: shift,
            },
            &mut held,
        );
        assert_eq!(released.len(), 1);
        let alt = egui_events(
            InputEvent::Key {
                key: Key::F(5),
                pressed: true,
                text: Some('5'),
                mods: Mods {
                    alt: true,
                    ..Mods::default()
                },
            },
            &mut held,
        );
        assert!(matches!(
            alt[1],
            egui::Event::Key {
                key: egui::Key::F5,
                ..
            }
        ));
        assert_eq!(alt.len(), 2);
        // A wheel turn toward the user scrolls down, in lines.
        let events = egui_events(
            InputEvent::Wheel {
                pos: [3.0, 4.0],
                delta: [1.0, 2.0],
                mods: Mods::default(),
            },
            &mut held,
        );
        assert_eq!(events[0], egui::Event::ModifiersChanged(Modifiers::NONE));
        assert_eq!(events[1], egui::Event::PointerMoved(Pos2::new(3.0, 4.0)));
        assert!(matches!(
            events[2],
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta,
                ..
            } if delta == Vec2::new(-1.0, -2.0)
        ));
        let buttons = [
            (PointerButton::Left, egui::PointerButton::Primary),
            (PointerButton::Right, egui::PointerButton::Secondary),
            (PointerButton::Middle, egui::PointerButton::Middle),
        ];
        for (button, want) in buttons {
            let events = egui_events(
                InputEvent::PointerButton {
                    pos: [1.0, 2.0],
                    button,
                    pressed: false,
                    mods: Mods::default(),
                },
                &mut held,
            );
            assert_eq!(
                events,
                [egui::Event::PointerButton {
                    pos: Pos2::new(1.0, 2.0),
                    button: want,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }]
            );
        }
        assert_eq!(
            egui_events(InputEvent::Text("é".into()), &mut held),
            [egui::Event::Text("é".into())]
        );
        assert_eq!(
            egui_events(InputEvent::Modifiers(shift), &mut held),
            [egui::Event::ModifiersChanged(egui_modifiers(shift))]
        );
        assert!(egui_events(InputEvent::Modifiers(shift), &mut held).is_empty());
        let keys = [
            (Key::Letter('q'), egui::Key::Q),
            (Key::Digit(7), egui::Key::Num7),
            (Key::Space, egui::Key::Space),
            (Key::Minus, egui::Key::Minus),
            (Key::Equals, egui::Key::Equals),
            (Key::Semicolon, egui::Key::Semicolon),
            (Key::Period, egui::Key::Period),
            (Key::F(12), egui::Key::F12),
            (Key::Enter, egui::Key::Enter),
            (Key::Escape, egui::Key::Escape),
            (Key::Tab, egui::Key::Tab),
            (Key::Backspace, egui::Key::Backspace),
            (Key::Delete, egui::Key::Delete),
            (Key::Home, egui::Key::Home),
            (Key::End, egui::Key::End),
            (Key::PageUp, egui::Key::PageUp),
            (Key::PageDown, egui::Key::PageDown),
            (Key::Left, egui::Key::ArrowLeft),
            (Key::Right, egui::Key::ArrowRight),
            (Key::Up, egui::Key::ArrowUp),
            (Key::Down, egui::Key::ArrowDown),
        ];
        for (key, want) in keys {
            assert_eq!(egui_key(key), want, "{key:?}");
        }
    }

    #[test]
    fn widget_tree_reports_roles_state_and_focus() {
        use crate::recorder::tests::node;
        use egui::accesskit::{NodeId, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
        let mut check = node(Role::CheckBox, "Grid", [0.0, 0.0, 20.0, 10.0], &[]);
        check.set_toggled(Toggled::True);
        let mut off = node(Role::Button, "Save", [20.0, 0.0, 60.0, 10.0], &[]);
        off.set_disabled();
        let mut hidden = node(Role::Group, "Hidden", [0.0, 0.0, 1.0, 1.0], &[]);
        hidden.set_hidden();
        let mut entry = node(Role::TextInput, "Name", [0.0, 20.0, 100.0, 40.0], &[]);
        entry.set_value("abc");
        let mut tab = node(Role::Tab, "a.ase", [0.0, 40.0, 10.0, 50.0], &[]);
        tab.set_selected(true);
        let update = TreeUpdate {
            nodes: vec![
                (
                    NodeId(1),
                    node(Role::Window, "", [0.0, 0.0, 800.0, 600.0], &[2, 3, 4, 5, 6]),
                ),
                (NodeId(2), check),
                (NodeId(3), off),
                (NodeId(4), hidden),
                (NodeId(5), entry),
                (NodeId(6), tab),
            ],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(5),
        };
        let widgets = crate::widget_tree::WidgetTree::new(update).widgets();
        assert_eq!(widgets.len(), 1);
        let root = &widgets[0];
        assert_eq!((root.id, root.role.as_str()), (1, "Window"));
        assert_eq!(root.rect, [0.0, 0.0, 800.0, 600.0]);
        let kids = &root.children;
        let texts: Vec<&str> = kids.iter().map(|kid| kid.text.as_str()).collect();
        assert_eq!(texts, ["Grid", "Save", "Hidden", "Name", "a.ase"]);
        assert!(kids[0].selected && kids[0].enabled && kids[0].visible);
        assert_eq!(kids[1].rect, [20.0, 0.0, 40.0, 10.0]);
        assert!(!kids[1].enabled && !kids[1].selected);
        assert!(!kids[2].visible);
        assert_eq!(kids[3].value.as_deref(), Some("abc"));
        assert!(kids[3].focus && !kids[0].focus && !root.focus);
        assert!(kids[4].selected);
        assert_eq!(kids[0].value, None);
        assert!(
            crate::widget_tree::WidgetTree::default()
                .widgets()
                .is_empty()
        );
        // Without tree info the node with no parent is the root.
        let update = TreeUpdate {
            nodes: vec![
                (
                    NodeId(9),
                    node(Role::Button, "B", [0.0, 0.0, 1.0, 1.0], &[]),
                ),
                (
                    NodeId(8),
                    node(Role::Window, "W", [0.0, 0.0, 9.0, 9.0], &[9]),
                ),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: NodeId(8),
        };
        let widgets = crate::widget_tree::WidgetTree::new(update).widgets();
        assert_eq!(widgets[0].text, "W");
        assert_eq!(widgets[0].children[0].text, "B");
        // A malformed tree with a cycle ends instead of recursing forever.
        let update = TreeUpdate {
            nodes: vec![
                (
                    NodeId(1),
                    node(Role::Window, "W", [0.0, 0.0, 9.0, 9.0], &[2]),
                ),
                (
                    NodeId(2),
                    node(Role::Group, "G", [0.0, 0.0, 1.0, 1.0], &[1]),
                ),
            ],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        };
        let widgets = crate::widget_tree::WidgetTree::new(update).widgets();
        assert_eq!(widgets[0].children[0].text, "G");
    }

    #[test]
    fn cursor_shapes_by_the_test_server_names() {
        use egui::CursorIcon as C;
        let names = [
            (C::Default, "arrow"),
            (C::None, "none"),
            (C::PointingHand, "hand"),
            (C::Crosshair, "crosshair"),
            (C::NotAllowed, "forbidden"),
            (C::NoDrop, "forbidden"),
            (C::AllScroll, "scroll"),
            (C::Move, "move"),
            (C::Grab, "move"),
            (C::Grabbing, "move"),
            (C::Copy, "arrowPlus"),
            (C::Alias, "arrowPlus"),
            (C::ResizeVertical, "sizeNS"),
            (C::ResizeRow, "sizeNS"),
            (C::ResizeHorizontal, "sizeWE"),
            (C::ResizeColumn, "sizeWE"),
            (C::ResizeNorth, "sizeN"),
            (C::ResizeNorthEast, "sizeNE"),
            (C::ResizeEast, "sizeE"),
            (C::ResizeSouthEast, "sizeSE"),
            (C::ResizeSouth, "sizeS"),
            (C::ResizeSouthWest, "sizeSW"),
            (C::ResizeWest, "sizeW"),
            (C::ResizeNorthWest, "sizeNW"),
            (C::Text, "custom"),
            (C::Wait, "custom"),
            (C::ZoomIn, "custom"),
        ];
        for (icon, name) in names {
            assert_eq!(cursor_name(icon), name, "{icon:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, ctx) = testing_editor(sprite_file(dir.path(), plain_sprite()));
        loop_frame(&mut editor, &ctx, 0.0);
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.cursor_shape(), "outside");
        // Over the splitter between the canvas and the side panel.
        host.editor
            .injected
            .push(egui::Event::PointerMoved(Pos2::new(679.0, 300.0)));
        loop_frame(&mut editor, &ctx, 0.1);
        loop_frame(&mut editor, &ctx, 0.2);
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.cursor_shape(), "sizeWE");
        host.editor
            .injected
            .push(egui::Event::PointerMoved(Pos2::new(2000.0, 300.0)));
        loop_frame(&mut editor, &ctx, 0.3);
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.cursor_shape(), "outside");
    }

    #[test]
    fn screenshots_are_read_back_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, ctx) = testing_editor(sprite_file(dir.path(), plain_sprite()));
        loop_frame(&mut editor, &ctx, 0.0);
        let mut host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.take_screenshot(), None);
        host.request_screenshot();
        assert!(host.take_screenshot().is_none());
        loop_frame(&mut editor, &ctx, 0.1);
        assert!(!editor.screenshot_wanted);
        let mut host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        let shot = host.take_screenshot().unwrap();
        assert_eq!((shot.width, shot.height), (4, 3));
        assert_eq!(shot.rgba, vec![255; 48]);
        assert_eq!(host.take_screenshot(), None);
        // A picture read back for the recorder alone is not kept.
        let screen = egui::ColorImage::new([2, 1], vec![egui::Color32::BLACK; 2]);
        editor.keep_screen(None, &screen);
        assert!(editor.screenshot.is_none());
    }

    #[test]
    fn active_cel_screen_maps_the_cel_onto_the_canvas() {
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, ctx) = testing_editor(sprite_file(dir.path(), plain_sprite()));
        loop_frame(&mut editor, &ctx, 0.0);
        // The layer has no cel on its frame.
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.active_cel_screen(), None);

        let mut sprite = pixelee_core::Sprite::blank(8, 8, pixelee_core::Depth::Rgba).unwrap();
        let layer = sprite.layers()[0].id();
        let image = pixelee_core::Image::blank(2, 3, pixelee_core::Depth::Rgba, 0).unwrap();
        let mut cel = pixelee_core::Cel::image(image);
        (cel.x, cel.y) = (3, -1);
        sprite.set_cel(0, layer, cel).unwrap();
        let other = tempfile::tempdir().unwrap();
        let (mut editor, ctx) = testing_editor(sprite_file(other.path(), sprite));
        loop_frame(&mut editor, &ctx, 0.0);
        let canvas = editor.recorder_canvas().unwrap();
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        let [sx, sy] = canvas.scale;
        assert_eq!(
            host.active_cel_screen(),
            Some([
                canvas.origin.x + 3.0 * sx,
                canvas.origin.y - sy,
                2.0 * sx,
                3.0 * sy
            ])
        );
        editor.home_open = true;
        let host = FrameHost {
            editor: &mut editor,
            ctx: &ctx,
        };
        assert_eq!(host.active_cel_screen(), None);
    }
}
