// SPDX-License-Identifier: GPL-2.0-only

//! Work a frontend runs in the desktop editor between frames, such as the
//! UI test server.

use pixelee_editor::{Document, Edit};
use std::path::Path;
use std::time::Duration;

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
}

/// Runs at the start of every frame.
pub trait FrameHook {
    /// Returns how soon to run again when no input arrives.
    fn frame(&mut self, host: &mut dyn UiHost) -> Option<Duration>;
}
