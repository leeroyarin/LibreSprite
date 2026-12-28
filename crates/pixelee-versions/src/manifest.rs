// SPDX-License-Identifier: GPL-2.0-only

//! `manifest.json`: the list of a document's versions.

use serde_json::{Map, Value};

/// The manifest's file name in the versions folder.
pub const MANIFEST_FILE: &str = "manifest.json";
/// The only manifest format.
pub const MANIFEST_FORMAT: i64 = 1;

/// One saved version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionEntry {
    pub id: i64,
    /// The snapshot, relative to the versions folder: `vNNNN_YYYYMMDD-HHMMSS.aseprite`.
    pub file: String,
    /// The thumbnail, relative to the versions folder; empty when there is none.
    pub thumbnail: String,
    /// Local time to the second: `YYYY-MM-DDTHH:MM:SS`.
    pub created: String,
    pub note: String,
    /// `user`, `agent`, `auto`, `recovered` or anything else, kept as written.
    pub author: String,
    pub width: i64,
    pub height: i64,
    pub frames: i64,
    /// Every layer, groups and their children included.
    pub layers: i64,
    /// The snapshot's size.
    pub bytes: u64,
}

/// The versions of one document, ascending by id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub format: i64,
    /// The document's file name.
    pub document: String,
    /// The id the next save takes. Never at or below a listed id.
    pub next_id: i64,
    pub versions: Vec<VersionEntry>,
}

/// A number as json11's `int_value` reads it: 0 unless it is a number, truncated.
fn int(value: &Value) -> i64 {
    value.as_f64().map_or(0, |n| n as i64)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl Manifest {
    /// An empty manifest for `document`.
    pub fn new(document: impl Into<String>) -> Self {
        Self {
            format: MANIFEST_FORMAT,
            document: document.into(),
            next_id: 1,
            versions: Vec::new(),
        }
    }

    /// The manifest in `bytes`, or `None` when it is not JSON, not an object, or not format 1.
    /// A missing field reads as 0 or empty. Next id is at least 1 and above every listed id.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let json: Value = serde_json::from_slice(bytes).ok()?;
        let root = json.as_object()?;
        let field = |key: &str| root.get(key).unwrap_or(&Value::Null);
        if int(field("format")) != MANIFEST_FORMAT {
            return None;
        }
        let versions: Vec<VersionEntry> = field("versions")
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| {
                        let get = |key: &str| item.get(key).unwrap_or(&Value::Null);
                        VersionEntry {
                            id: int(get("id")),
                            file: text(get("file")),
                            thumbnail: text(get("thumbnail")),
                            created: text(get("created")),
                            note: text(get("note")),
                            author: text(get("author")),
                            width: int(get("width")),
                            height: int(get("height")),
                            frames: int(get("frames")),
                            layers: int(get("layers")),
                            bytes: get("bytes").as_f64().map_or(0, |n| n as u64),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut next_id = int(field("nextId")).max(1);
        for entry in &versions {
            next_id = next_id.max(entry.id.saturating_add(1));
        }
        Some(Self {
            format: MANIFEST_FORMAT,
            document: text(field("document")),
            next_id,
            versions,
        })
    }

    /// Compact JSON with the keys sorted, as json11 writes it.
    pub fn to_json(&self) -> String {
        let versions: Vec<Value> = self
            .versions
            .iter()
            .map(|entry| {
                let mut item = Map::new();
                item.insert("author".into(), entry.author.clone().into());
                item.insert("bytes".into(), entry.bytes.into());
                item.insert("created".into(), entry.created.clone().into());
                item.insert("file".into(), entry.file.clone().into());
                item.insert("frames".into(), entry.frames.into());
                item.insert("height".into(), entry.height.into());
                item.insert("id".into(), entry.id.into());
                item.insert("layers".into(), entry.layers.into());
                item.insert("note".into(), entry.note.clone().into());
                item.insert("thumbnail".into(), entry.thumbnail.clone().into());
                item.insert("width".into(), entry.width.into());
                Value::Object(item)
            })
            .collect();
        let mut root = Map::new();
        root.insert("document".into(), self.document.clone().into());
        root.insert("format".into(), self.format.into());
        root.insert("nextId".into(), self.next_id.into());
        root.insert("versions".into(), Value::Array(versions));
        Value::Object(root).to_string()
    }

    /// The entry with `id`.
    pub fn entry(&self, id: i64) -> Option<&VersionEntry> {
        self.versions.iter().find(|entry| entry.id == id)
    }
}
