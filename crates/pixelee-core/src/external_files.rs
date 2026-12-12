// SPDX-License-Identifier: GPL-2.0-only

//! Files and extensions a sprite refers to by number, as in the ASE
//! external-files chunk.

use crate::{Error, Result};

/// What an external-file entry names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExternalKind {
    Palette,
    Tileset,
    /// An extension whose property maps use this entry's ID as their key.
    Properties,
    /// An extension that manages tile data.
    TileManagement,
}

impl ExternalKind {
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Palette,
            1 => Self::Tileset,
            2 => Self::Properties,
            3 => Self::TileManagement,
            _ => return None,
        })
    }

    pub fn code(self) -> u8 {
        match self {
            Self::Palette => 0,
            Self::Tileset => 1,
            Self::Properties => 2,
            Self::TileManagement => 3,
        }
    }
}

/// One entry: a file name, or an extension ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalFile {
    pub id: u32,
    pub kind: ExternalKind,
    pub name: String,
}

/// The entries of a sprite, with unique IDs.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExternalFiles {
    entries: Vec<ExternalFile>,
}

impl ExternalFiles {
    pub fn entries(&self) -> &[ExternalFile] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: u32) -> Option<&ExternalFile> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// Adds `entry`; an ID already in use is refused.
    pub fn insert(&mut self, entry: ExternalFile) -> Result<()> {
        if self.get(entry.id).is_some() {
            return Err(Error::Invalid("duplicate external file ID"));
        }
        self.entries.push(entry);
        Ok(())
    }

    /// The ID of the property extension called `name`.
    pub fn extension_id(&self, name: &str) -> Option<u32> {
        self.entries
            .iter()
            .find(|entry| entry.kind == ExternalKind::Properties && entry.name == name)
            .map(|entry| entry.id)
    }

    /// The ID of the property extension called `name`, adding an entry with
    /// the next free ID when there is none. ID 0 stays free, because
    /// property map 0 holds the user's own properties.
    pub fn ensure_extension(&mut self, name: &str) -> Result<u32> {
        if let Some(id) = self.extension_id(name) {
            return Ok(id);
        }
        let id = self
            .entries
            .iter()
            .map(|entry| entry.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(Error::Invalid("too many external files"))?;
        self.entries.push(ExternalFile {
            id,
            kind: ExternalKind::Properties,
            name: name.to_owned(),
        });
        Ok(id)
    }
}
