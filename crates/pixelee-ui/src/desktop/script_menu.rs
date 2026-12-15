// SPDX-License-Identifier: GPL-2.0-only

//! The Scripts menu and boot-time scripts (A15), after LibreSprite's
//! `ScriptMenu`, Rescan scripts, Install script and `///listen` events. An
//! event a script listens for runs the script first if it has not run since
//! the last rescan, through the usual permission prompt, then reaches its
//! handler against the active document.

use super::Editor;
use super::script_run::{ScriptRun, ScriptTask};
use pixelee_editor::ScriptEdit;
use pixelee_editor::tools::ToolPresets;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A script or folder in the Scripts menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptMenuEntry {
    pub name: String,
    pub path: PathBuf,
    /// A folder's entries; `None` for a script.
    pub children: Option<Vec<ScriptMenuEntry>>,
}

/// Delivers an event to a loaded script against a copy of a document.
pub type DispatchFn = fn(
    &Path,
    &str,
    Option<(&pixelee_editor::Document, Option<&Path>)>,
    &ToolPresets,
) -> Box<dyn ScriptTask>;

/// The script folders, as the studio host keeps them.
#[derive(Clone, Copy)]
pub struct ScriptFolders {
    /// Scans the folders again, replacing the `///listen` events and
    /// forgetting which scripts ran, and returns the menu.
    pub rescan: fn() -> Vec<ScriptMenuEntry>,
    /// The user's scripts folder, created if needed.
    pub folder: fn() -> Option<PathBuf>,
    /// Copies a script into the user's scripts folder and returns the copy.
    pub install: fn(&Path) -> Result<PathBuf, String>,
    /// The scripts that listen for an event.
    pub listeners: fn(&str) -> Vec<PathBuf>,
    /// Whether a script ran since the last rescan.
    pub loaded: fn(&Path) -> bool,
    pub dispatch: DispatchFn,
    /// Installs an `.aseprite-extension` archive and returns where.
    pub install_extension: fn(&Path) -> Result<PathBuf, String>,
}

impl ScriptFolders {
    /// No folders: an empty menu, and installs that fail.
    pub const NONE: Self = Self {
        rescan: Vec::new,
        folder: || None,
        install: |_| Err("scripts cannot be installed here".into()),
        listeners: |_| Vec::new(),
        loaded: |_| false,
        dispatch: |_, _, _, _| unreachable!("no script listens without folders"),
        install_extension: |_| Err("extensions cannot be installed here".into()),
    };
}

/// Events waiting for their scripts, one at a time.
#[derive(Default)]
pub(super) struct ScriptEvents {
    steps: VecDeque<(PathBuf, String)>,
    /// The script whose run, for the first step, was started.
    loading: Option<PathBuf>,
    pending: Option<Pending>,
}

struct Pending {
    doc_id: usize,
    script: PathBuf,
    task: Box<dyn ScriptTask>,
}

impl ScriptEvents {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() || !self.steps.is_empty()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Editor {
    fn script_folders(&self) -> Option<super::ScriptFolders> {
        self.script_runner.map(|runner| runner.folders)
    }

    /// Builds the Scripts menu and raises `app_boot`, at startup.
    pub(super) fn boot_scripts(&mut self) {
        if self.script_runner.is_none() {
            return;
        }
        self.rescan_scripts();
        self.raise_script_event("app_boot");
    }

    /// Scans the script folders again, as Rescan scripts.
    pub(super) fn rescan_scripts(&mut self) {
        if let Some(folders) = self.script_folders() {
            self.script_menu = (folders.rescan)();
        }
    }

    /// Queues `event` for every script that listens for it.
    pub(super) fn raise_script_event(&mut self, event: &str) {
        let Some(folders) = self.script_folders() else {
            return;
        };
        for script in (folders.listeners)(event) {
            self.script_events
                .steps
                .push_back((script, event.to_owned()));
        }
    }

    /// Whether another script holds the document.
    fn scripts_idle(&self) -> bool {
        #[cfg(feature = "scripting")]
        if self.script_dialogs.busy() {
            return false;
        }
        self.script_run.is_none()
    }

    /// Loads and delivers queued events, one at a time.
    pub(super) fn script_events_ui(&mut self, ctx: &egui::Context) {
        let Some(folders) = self.script_folders() else {
            return;
        };
        if let Some(mut pending) = self.script_events.pending.take() {
            match pending.task.poll() {
                Some(result) => self.finish_script_event(pending.doc_id, &pending.script, result),
                None => self.script_events.pending = Some(pending),
            }
        }
        while self.script_events.pending.is_none() && self.scripts_idle() {
            let Some((script, event)) = self.script_events.steps.front().cloned() else {
                break;
            };
            if !(folders.loaded)(&script) {
                if self.script_events.loading.as_ref() == Some(&script) {
                    // Its run failed or its prompt was cancelled: LibreSprite
                    // drops the event.
                    self.script_events.loading = None;
                    self.script_events.steps.pop_front();
                    continue;
                }
                self.script_events.loading = Some(script.clone());
                self.start_script(script);
                break;
            }
            self.script_events.loading = None;
            self.script_events.steps.pop_front();
            let doc_id = self.views[self.active_view].doc_id;
            let presets = self.tool_presets();
            let doc = self.doc();
            let task = (folders.dispatch)(
                &script,
                &event,
                Some((&doc.editor, doc.path.as_deref())),
                &presets,
            );
            self.script_events.pending = Some(Pending {
                doc_id,
                script,
                task,
            });
        }
        if self.script_events.busy() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn finish_script_event(
        &mut self,
        doc_id: usize,
        script: &Path,
        result: Result<Option<ScriptEdit>, String>,
    ) {
        let edit = match result {
            Ok(edit) => edit,
            Err(error) => {
                self.append_status(&error);
                return;
            }
        };
        if let Some(edit) = edit
            && let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id)
        {
            match self.documents[index]
                .doc
                .editor
                .record_script_action(&file_name(script), edit)
            {
                Ok((action, Some(edit))) => {
                    self.record_doc_edit(doc_id, edit);
                    #[cfg(feature = "scripting")]
                    self.script_dialogs.recorded(script, doc_id, action);
                    #[cfg(not(feature = "scripting"))]
                    let _ = action;
                }
                Ok((_, None)) => {}
                Err(error) => self.status = error.to_string(),
            }
        }
    }

    /// Copies a script into the user's scripts folder, rescans, and asks
    /// for the permissions it requests, as Install script. False when the
    /// copy failed.
    pub(super) fn install_script(&mut self, path: &Path) -> bool {
        let (Some(runner), Some(folders)) = (self.script_runner, self.script_folders()) else {
            return false;
        };
        let installed = match (folders.install)(path) {
            Ok(installed) => installed,
            Err(error) => {
                self.status = error;
                return false;
            }
        };
        self.rescan_scripts();
        self.status = format!("Installed {}", file_name(&installed));
        match (runner.missing)(&installed) {
            Ok(missing) if missing.is_empty() => {}
            Ok(missing) if self.script_run.is_none() => {
                self.script_run = Some(ScriptRun::Granting {
                    path: installed,
                    choices: missing.into_iter().map(|name| (name, true)).collect(),
                });
            }
            Ok(_) => {}
            Err(error) => self.status = error.to_string(),
        }
        true
    }

    /// Installs an `.aseprite-extension` archive. False when it failed.
    pub(super) fn install_extension(&mut self, path: &Path) -> bool {
        let Some(folders) = self.script_folders() else {
            self.status = format!(
                "Could not install {}. Extensions need a build with scripting.",
                file_name(path)
            );
            return false;
        };
        match (folders.install_extension)(path) {
            Ok(destination) => {
                self.status = format!(
                    "Installed {} into {}",
                    file_name(path),
                    destination.display()
                );
                true
            }
            Err(error) => {
                self.status = format!("Could not install {}. {error}", file_name(path));
                false
            }
        }
    }

    fn open_scripts_folder(&mut self) {
        let Some(folders) = self.script_folders() else {
            return;
        };
        match (folders.folder)() {
            Some(folder) => {
                if let Err(error) = crate::files::open_associated(&folder, true) {
                    self.status = format!("Could not open {}. {error}", folder.display());
                }
            }
            None => self.status = "There is no scripts folder.".into(),
        }
    }

    /// The Scripts menu: Open Folder, Rescan scripts, then the scripts.
    pub(super) fn scripts_menu(&mut self, ui: &mut egui::Ui) {
        if self.script_runner.is_none() {
            return;
        }
        ui.menu_button("Scripts", |ui| {
            if ui.button("Open Folder").clicked() {
                self.open_scripts_folder();
                ui.close();
            }
            if ui.button("Rescan scripts").clicked() {
                self.rescan_scripts();
                ui.close();
            }
            ui.separator();
            let entries = self.script_menu.clone();
            if let Some(script) = entries_ui(ui, &entries) {
                ui.close();
                self.finish_gesture();
                self.start_script(script);
            }
        });
    }
}

/// Shows `entries`, folders as submenus, and returns the script clicked.
fn entries_ui(ui: &mut egui::Ui, entries: &[ScriptMenuEntry]) -> Option<PathBuf> {
    let mut clicked = None;
    for entry in entries {
        match &entry.children {
            Some(children) => {
                if let Some(script) = ui
                    .menu_button(&entry.name, |ui| entries_ui(ui, children))
                    .inner
                    .flatten()
                {
                    clicked = Some(script);
                }
            }
            None => {
                if ui.button(&entry.name).clicked() {
                    clicked = Some(entry.path.clone());
                }
            }
        }
    }
    clicked
}

#[cfg(test)]
mod tests;
