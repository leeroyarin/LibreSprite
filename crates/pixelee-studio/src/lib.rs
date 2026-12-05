// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

use pixelee_codecs::{Project, Result};
use pixelee_core::{History, Sprite};
use std::io::{Seek, Write};
use std::path::Path;

/// Document state shared by frontends that provide their own file access.
pub struct Session {
    project: Project,
    pub history: History,
    saved: Sprite,
}

impl Session {
    pub fn new(project: Project) -> Self {
        let saved = project.sprite.clone();
        let history = History::new(saved.clone());
        Self {
            project,
            history,
            saved,
        }
    }

    pub fn from_bytes(extension: &str, bytes: Vec<u8>) -> Result<Self> {
        Ok(Self::new(Project::from_bytes(extension, bytes)?))
    }

    pub fn dirty(&self) -> bool {
        self.history.sprite != self.saved
    }

    pub fn write_ase(&self, writer: &mut (impl Write + Seek)) -> Result<()> {
        self.project.write_ase(&self.history.sprite, writer)
    }

    pub fn mark_saved(&mut self) {
        self.saved.clone_from(&self.history.sprite);
    }

    pub fn save_ase(&mut self, path: &Path) -> Result<()> {
        self.project.save_ase(&self.history.sprite, path)?;
        self.mark_saved();
        Ok(())
    }
}
