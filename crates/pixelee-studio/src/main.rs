// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

mod atlas;
mod batch;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "extensions")]
mod extensions;
#[cfg(feature = "desktop")]
mod profile;
#[cfg(feature = "scripting")]
mod scripting;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

pub const NAME: &str = "Pixelee Studio";
pub const APP_ID: &str = "io.github.leeroyarin.pixeleestudio";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pixelee-studio: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<OsString>) -> Result<()> {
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
    desktop::run(files)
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
