// SPDX-License-Identifier: GPL-2.0-only

//! Work a frontend runs in the desktop editor between frames, such as the
//! UI test server.

use pixelee_editor::{Document, Edit};
use std::path::Path;
use std::time::Duration;

/// Modifier keys held with an injected event. `ctrl` is the platform's command modifier, so
/// it is Cmd on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Mods {
    pub fn any(self) -> bool {
        self.shift || self.ctrl || self.alt
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
}

/// A key the test server can press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `a` to `z`, lowercase.
    Letter(char),
    /// `0` to `9`.
    Digit(u8),
    Space,
    Minus,
    Equals,
    Semicolon,
    Period,
    /// F1 to F12.
    F(u8),
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
}

/// Input a frame hook injects into the next frame, in points.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    PointerMove {
        pos: [f32; 2],
        mods: Mods,
    },
    PointerButton {
        pos: [f32; 2],
        button: PointerButton,
        pressed: bool,
        mods: Mods,
    },
    /// A wheel turn in lines; a positive `y` turns the wheel toward the user.
    Wheel {
        pos: [f32; 2],
        delta: [f32; 2],
        mods: Mods,
    },
    /// A key press or release, with the character it types when pressed.
    Key {
        key: Key,
        pressed: bool,
        text: Option<char>,
        mods: Mods,
    },
    /// Typed text with no key, as a text entry reads it.
    Text(String),
    /// Changes the modifiers held, with no other input.
    Modifiers(Mods),
}

/// A node of the widget tree of the last frame, in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Widget {
    pub id: u64,
    /// The accessibility role, such as `Button` or `Window`.
    pub role: String,
    pub text: String,
    /// A text entry's contents.
    pub value: Option<String>,
    /// `[x, y, width, height]`.
    pub rect: [f32; 4],
    pub visible: bool,
    pub enabled: bool,
    pub selected: bool,
    pub focus: bool,
    pub children: Vec<Widget>,
}

/// The window's picture, in pixels, as RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What a frame hook can read and change in the desktop editor.
pub trait UiHost {
    /// The active document and its file, if a document is open.
    fn active_document(&mut self) -> Option<(&mut Document, Option<&Path>)>;
    /// Redraws the views of the active document after `edit` changed it.
    fn record_edit(&mut self, edit: Edit);
    /// The id of the active tool.
    fn tool(&self) -> Option<String>;
    /// Whether a modal dialog or prompt is open.
    fn modal_open(&self) -> bool;
    /// Closes the window as its close button does, prompting for unsaved
    /// documents.
    fn request_close(&mut self);
    /// Where the UI last saw the pointer, in points.
    fn pointer(&self) -> Option<[f32; 2]>;
    /// Queues `event` for the next frame.
    fn inject(&mut self, event: InputEvent);
    /// The widget tree of the last frame, from its root.
    fn widgets(&self) -> Vec<Widget>;
    /// The cursor shape of the last frame by the test server's names, or `outside` when the
    /// pointer is not over the window.
    fn cursor_shape(&self) -> &'static str;
    /// The window's rectangle in points.
    fn screen_rect(&self) -> [f32; 4];
    /// Pixels per point.
    fn scale(&self) -> f32;
    /// Asks for the next drawn frame to be read back.
    fn request_screenshot(&mut self);
    /// The frame read back since the request, if it is ready.
    fn take_screenshot(&mut self) -> Option<Screenshot>;
    /// The active cel's rectangle on the canvas in points, when there is one.
    fn active_cel_screen(&self) -> Option<[f32; 4]>;
}

/// Runs at the start of every frame.
pub trait FrameHook {
    /// Returns how soon to run again when no input arrives.
    fn frame(&mut self, host: &mut dyn UiHost) -> Option<Duration>;
    /// Whether the window drops the system's pointer and key input, so only injected input
    /// reaches the UI.
    fn ignores_native_input(&self) -> bool {
        false
    }
}
