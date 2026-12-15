// SPDX-License-Identifier: GPL-2.0-only

//! Files in formats that scripts registered (A14). Opening or exporting one
//! sends the script's codec a request that runs away from the UI thread, so
//! a dialog the codec shows, such as `c_array.js`'s export options, stays
//! usable while the request waits.

use super::{Document, Editor};
use pixelee_codecs::Project;
use pixelee_core::Sprite;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A file format a script registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFormatInfo {
    pub name: String,
    /// Without dots.
    pub extensions: Vec<String>,
    pub load: bool,
    pub save: bool,
}

/// A script codec request in flight.
pub trait FormatTask {
    /// The result once the codec has answered: the opened sprite, nothing
    /// for a save, or the error.
    fn poll(&mut self) -> Option<Result<Option<Sprite>, String>>;
}

/// Reaches the formats scripts registered; see [`super::ScriptRunner`].
#[derive(Clone, Copy)]
pub struct ScriptFormats {
    /// The formats scripts registered.
    pub list: fn() -> Vec<ScriptFormatInfo>,
    /// Starts opening a file; None when no script format takes it.
    pub open: fn(&Path) -> Option<Box<dyn FormatTask>>,
    /// Starts saving every frame of a sprite to a file; None when no script
    /// format takes it.
    pub save: fn(&Sprite, &Path) -> Option<Box<dyn FormatTask>>,
}

impl ScriptFormats {
    /// No script formats.
    pub const NONE: Self = Self {
        list: Vec::new,
        open: |_| None,
        save: |_, _| None,
    };
}

enum Purpose {
    Open,
    Export { doc_id: usize },
}

/// A request the editor waits for.
pub(super) struct Pending {
    purpose: Purpose,
    path: PathBuf,
    task: Box<dyn FormatTask>,
}

impl Editor {
    fn script_formats(&self) -> ScriptFormats {
        self.script_runner
            .map_or(ScriptFormats::NONE, |runner| runner.formats)
    }

    /// The extensions of the script formats that open files.
    pub(super) fn script_open_extensions(&self) -> Vec<String> {
        (self.script_formats().list)()
            .into_iter()
            .filter(|format| format.load)
            .flat_map(|format| format.extensions)
            .collect()
    }

    /// The script formats that save files.
    pub(super) fn script_save_formats(&self) -> Vec<ScriptFormatInfo> {
        (self.script_formats().list)()
            .into_iter()
            .filter(|format| format.save)
            .collect()
    }

    /// Starts opening `path` with the script format for its extension.
    /// False when no script format takes it.
    pub(super) fn open_with_script_format(&mut self, path: &Path) -> bool {
        let Some(task) = (self.script_formats().open)(path) else {
            return false;
        };
        self.status = format!("Opening {}…", path.display());
        self.format_tasks.push(Pending {
            purpose: Purpose::Open,
            path: path.to_owned(),
            task,
        });
        true
    }

    /// Starts exporting every frame of the active document to `path` with
    /// the script format for its extension. False when no script format
    /// takes it.
    pub(super) fn export_with_script_format(&mut self, path: &Path) -> bool {
        let Some(task) = (self.script_formats().save)(self.doc().editor.sprite(), path) else {
            return false;
        };
        self.status = format!("Exporting {}…", path.display());
        self.format_tasks.push(Pending {
            purpose: Purpose::Export {
                doc_id: self.views[self.active_view].doc_id,
            },
            path: path.to_owned(),
            task,
        });
        true
    }

    /// Finishes the requests whose codecs have answered.
    pub(super) fn poll_format_tasks(&mut self, ctx: &egui::Context) {
        let mut index = 0;
        while index < self.format_tasks.len() {
            match self.format_tasks[index].task.poll() {
                None => index += 1,
                Some(result) => {
                    let pending = self.format_tasks.remove(index);
                    self.finish_format_task(pending.purpose, pending.path, result);
                }
            }
        }
        if !self.format_tasks.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn finish_format_task(
        &mut self,
        purpose: Purpose,
        path: PathBuf,
        result: Result<Option<Sprite>, String>,
    ) {
        match (purpose, result) {
            (Purpose::Open, Ok(Some(sprite))) => {
                self.status.clear();
                self.record_recent(&path);
                self.push_document(Document::new(Project::new(sprite), Some(path)));
            }
            (Purpose::Open, Ok(None)) => {
                self.status = format!("Could not open {}.", path.display());
            }
            (Purpose::Open, Err(error)) => {
                self.status = format!("Could not open {}. {error}", path.display());
            }
            (Purpose::Export { doc_id }, Ok(_)) => {
                self.status = format!("Exported {}", path.display());
                if let Some(entry) = self.documents.iter_mut().find(|entry| entry.id == doc_id) {
                    entry.doc.last_export = Some(path);
                }
            }
            (Purpose::Export { .. }, Err(error)) => {
                self.status = format!("Could not export {}. {error}", path.display());
            }
        }
    }
}

#[cfg(test)]
mod tests;
