// SPDX-License-Identifier: GPL-2.0-only

//! Command metadata shared by frontends, with an optional native desktop host.

#![forbid(unsafe_code)]

#[cfg(feature = "desktop")]
pub mod canvas_handles;
#[cfg(feature = "desktop")]
mod color;
pub mod command;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
mod dialogs;
#[cfg(feature = "desktop")]
pub mod easymetric;
#[cfg(feature = "desktop")]
mod files;
#[cfg(feature = "desktop")]
pub mod frame_hook;
#[cfg(feature = "desktop")]
mod layers;
#[cfg(feature = "desktop")]
mod prefs;
#[cfg(feature = "desktop")]
mod profile;
#[cfg(feature = "desktop")]
mod recorder;
#[cfg(feature = "desktop")]
pub mod smart_object_watch;
#[cfg(feature = "desktop")]
mod tileset;
#[cfg(feature = "desktop")]
mod timeline;
#[cfg(feature = "desktop")]
mod toolbox;
pub mod user_dir;
pub mod view;
#[cfg(feature = "desktop")]
mod widget_tree;

#[cfg(feature = "desktop")]
pub use desktop::{
    DispatchFn, FormatTask, ScriptFolders, ScriptFormatInfo, ScriptFormats, ScriptMenuEntry,
    ScriptRunner, ScriptTask, SheetOperation, SheetRunner, run, run_with_hook, run_with_sheets,
};
#[cfg(feature = "desktop")]
pub use dialogs::output::{SheetLayout, SheetSettings};
#[cfg(feature = "desktop")]
pub use frame_hook::{FrameHook, InputEvent, Key, Mods, PointerButton, Screenshot, UiHost, Widget};

pub const NAME: &str = "Pixelee Studio";
pub const APP_ID: &str = "io.github.leeroyarin.pixeleestudio";

#[cfg(feature = "desktop")]
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
