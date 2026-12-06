// SPDX-License-Identifier: GPL-2.0-only

//! Studio frontend entry points and the shared editor API.

#![forbid(unsafe_code)]

pub use pixelee_editor::{Edit, Region, Session};

pub mod atlas;
mod batch;
#[cfg(feature = "extensions")]
mod extensions;
#[cfg(feature = "scripting")]
mod scripting;

use std::ffi::OsString;
use std::path::PathBuf;

pub use pixelee_ui::{APP_ID, NAME};
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn run(args: Vec<OsString>) -> Result<()> {
    if args.first().is_some_and(|arg| arg == "--extract-extension") {
        return extract_extension(args);
    }
    let arguments = batch::parse(args)?;
    match arguments {
        batch::Invocation::Help => {
            print!("{}", batch::HELP);
            Ok(())
        }
        batch::Invocation::Version => {
            println!("{NAME} {VERSION}");
            Ok(())
        }
        batch::Invocation::Batch(actions) => batch::run(actions),
        batch::Invocation::Thumbnail(input, output, size) => {
            batch::thumbnail(&input, &output, size)
        }
        batch::Invocation::Editor(files) => launch(files),
    }
}

#[cfg(feature = "desktop")]
fn launch(files: Vec<PathBuf>) -> Result<()> {
    #[cfg(feature = "scripting")]
    let runner: Option<pixelee_ui::ScriptRunner> = Some(|path, filename, editor| {
        scripting::run(path, filename, Some(editor), false, Default::default())
    });
    #[cfg(not(feature = "scripting"))]
    let runner = None;
    pixelee_ui::run(files, runner)
}

#[cfg(not(feature = "desktop"))]
fn launch(_files: Vec<PathBuf>) -> Result<()> {
    Err("the desktop editor requires a build with --features desktop; use --batch for headless commands".into())
}

#[cfg(feature = "extensions")]
fn extract_extension(args: Vec<OsString>) -> Result<()> {
    let [_, archive, output]: [OsString; 3] = args
        .try_into()
        .map_err(|_| "--extract-extension requires an archive and a new directory")?;
    extensions::extract(
        std::path::Path::new(&archive),
        std::path::Path::new(&output),
    )
}

#[cfg(not(feature = "extensions"))]
fn extract_extension(_args: Vec<OsString>) -> Result<()> {
    Err("--extract-extension requires a build with --features extensions".into())
}
