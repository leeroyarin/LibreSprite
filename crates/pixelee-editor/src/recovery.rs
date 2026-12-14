// SPDX-License-Identifier: GPL-2.0-only

//! Data recovery, cross-session edited sprite retention, and closed sprite
//! reopening (`ReopenClosedFile`).

use crate::Document;
use pixelee_codecs::{Error, Project, Result, ase, atomic_write};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const MAX_CLOSED_PATHS: usize = 32;
const MAX_RECOVERY_BYTES: usize = pixelee_codecs::MAX_FILE_BYTES;

/// Data recovery and closed-sprite retention preferences matching Aseprite's
/// `general` recovery defaults (`2.0` min snapshot period, `7` days edited
/// sprite retention, `15.0` min in-memory closed sprite retention).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryConfig {
    pub enabled: bool,
    pub period_seconds: u64,
    pub keep_edited_sprite_data: bool,
    pub keep_edited_days: u16,
    pub keep_closed_in_memory: bool,
    pub keep_closed_minutes: u32,
}

impl Default for RecoveryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            period_seconds: 120,
            keep_edited_sprite_data: true,
            keep_edited_days: 7,
            keep_closed_in_memory: true,
            keep_closed_minutes: 15,
        }
    }
}

impl RecoveryConfig {
    /// Seconds to retain closed documents in memory (`0` disables memory caching).
    pub fn closed_memory_ttl_secs(&self) -> u64 {
        if self.keep_closed_in_memory {
            u64::from(self.keep_closed_minutes).saturating_mul(60)
        } else {
            0
        }
    }

    /// Seconds to retain edited recovery sessions across clean exits (`0` deletes on exit).
    pub fn edited_retention_secs(&self) -> u64 {
        if self.keep_edited_sprite_data {
            u64::from(self.keep_edited_days).saturating_mul(86_400)
        } else {
            0
        }
    }
}

/// Current UNIX timestamp in whole seconds on native targets; returns `0` on
/// `wasm32-unknown-unknown` where wall-clock `SystemTime` is unavailable.
pub fn unix_now_secs() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}

/// Result returned by [`ClosedSpriteCache::reopen_last`].
pub struct ReopenedDocument {
    pub document: Document,
    pub path: Option<PathBuf>,
    pub title: String,
    pub from_memory: bool,
}

struct ClosedMemoryEntry {
    document: Document,
    path: Option<PathBuf>,
    title: String,
    closed_at_secs: u64,
}

/// Remembers closed documents in memory (with full undo history until TTL expiry)
/// and closed file paths on disk so `ReopenClosedFile` restores the last closed item.
#[derive(Default)]
pub struct ClosedSpriteCache {
    in_memory: Vec<ClosedMemoryEntry>,
    closed_paths: Vec<PathBuf>,
}

impl ClosedSpriteCache {
    /// Records a closed document and/or path according to `config`.
    pub fn record_close(
        &mut self,
        document: Document,
        path: Option<PathBuf>,
        title: impl Into<String>,
        now_secs: u64,
        config: &RecoveryConfig,
    ) {
        self.prune(now_secs, config);
        if let Some(ref file_path) = path {
            if let Some(existing) = self.closed_paths.iter().position(|p| p == file_path) {
                self.closed_paths.remove(existing);
            }
            self.closed_paths.push(file_path.clone());
            if self.closed_paths.len() > MAX_CLOSED_PATHS {
                let excess = self.closed_paths.len() - MAX_CLOSED_PATHS;
                self.closed_paths.drain(0..excess);
            }
        }
        if config.closed_memory_ttl_secs() > 0 {
            self.in_memory.push(ClosedMemoryEntry {
                document,
                path,
                title: title.into(),
                closed_at_secs: now_secs,
            });
            if self.in_memory.len() > MAX_CLOSED_PATHS {
                let excess = self.in_memory.len() - MAX_CLOSED_PATHS;
                self.in_memory.drain(0..excess);
            }
        }
    }

    /// Evicts any in-memory closed sprites whose retention period has elapsed.
    pub fn prune(&mut self, now_secs: u64, config: &RecoveryConfig) {
        let ttl = config.closed_memory_ttl_secs();
        if ttl == 0 {
            self.in_memory.clear();
            return;
        }
        self.in_memory
            .retain(|entry| now_secs.saturating_sub(entry.closed_at_secs) < ttl);
    }

    /// Number of closed documents currently retained in memory.
    pub fn in_memory_len(&self) -> usize {
        self.in_memory.len()
    }

    /// Number of closed file paths retained for disk-backed reopening.
    pub fn path_len(&self) -> usize {
        self.closed_paths.len()
    }

    /// Reopens the most recently closed sprite from memory (preserving undo
    /// history) if still within the memory TTL, otherwise falls back to opening
    /// the last closed path from disk.
    pub fn reopen_last(
        &mut self,
        now_secs: u64,
        config: &RecoveryConfig,
    ) -> Result<Option<ReopenedDocument>> {
        self.prune(now_secs, config);
        if let Some(entry) = self.in_memory.pop() {
            if let Some(ref path) = entry.path
                && self.closed_paths.last() == Some(path)
            {
                self.closed_paths.pop();
            }
            return Ok(Some(ReopenedDocument {
                document: entry.document,
                path: entry.path,
                title: entry.title,
                from_memory: true,
            }));
        }
        while let Some(path) = self.closed_paths.pop() {
            if !path.is_file() {
                continue;
            }
            let project = Project::open(&path)?;
            let title = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            return Ok(Some(ReopenedDocument {
                document: Document::new(project),
                path: Some(path),
                title,
                from_memory: false,
            }));
        }
        Ok(None)
    }
}

/// Metadata for one recoverable document snapshot inside a [`RecoverableSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoverableDocument {
    pub doc_id: u64,
    pub title: String,
    pub source_path: Option<PathBuf>,
    pub dirty: bool,
    pub in_stroke: bool,
    pub saved_at_secs: u64,
    pub snapshot_path: PathBuf,
}

/// A persisted recovery session found on startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoverableSession {
    pub session_id: String,
    pub session_dir: PathBuf,
    pub clean_shutdown: bool,
    pub started_at_secs: u64,
    pub updated_at_secs: u64,
    pub documents: Vec<RecoverableDocument>,
}

impl RecoverableSession {
    /// Opens a snapshot inside this session as a fresh editable [`Document`],
    /// preserving the original source path and marking unsaved snapshots dirty.
    pub fn open_document(&self, entry: &RecoverableDocument) -> Result<Document> {
        let bytes = read_limited(&entry.snapshot_path, MAX_RECOVERY_BYTES)?;
        let project = Project::from_bytes("ase", bytes)?;
        let mut doc = Document::new(project);
        if entry.dirty || entry.in_stroke {
            doc.session_mut().mark_unsaved();
        }
        Ok(doc)
    }
}

/// Disk-backed crash recovery and cross-session edited-sprite retention store.
pub struct SessionRecovery {
    root: PathBuf,
    session_id: String,
    session_dir: PathBuf,
    started_at_secs: u64,
    last_snapshots: BTreeMap<u64, (u64, u64)>,
}

impl SessionRecovery {
    /// Starts a new recovery session directory under `root`.
    pub fn begin(
        root: impl Into<PathBuf>,
        session_id: impl Into<String>,
        now_secs: u64,
    ) -> Result<Self> {
        let root = root.into();
        let session_id = sanitize_id(&session_id.into())?;
        let session_dir = root.join(&session_id);
        fs::create_dir_all(&session_dir)?;
        let recovery = Self {
            root,
            session_id,
            session_dir,
            started_at_secs: now_secs,
            last_snapshots: BTreeMap::new(),
        };
        recovery.write_session_meta(now_secs, false)?;
        Ok(recovery)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn session_dir(&self) -> &Path {
        &self.session_dir
    }

    /// Returns `true` when `document` has uncaptured edits or an open stroke and
    /// `config.period_seconds` has elapsed since the previous snapshot.
    pub fn should_snapshot(
        &self,
        doc_id: u64,
        document: &Document,
        now_secs: u64,
        config: &RecoveryConfig,
    ) -> bool {
        if !config.enabled {
            return false;
        }
        if !document.session().dirty() && !document.in_tool_gesture() {
            return false;
        }
        let rev = document.session().revision();
        match self.last_snapshots.get(&doc_id) {
            None => true,
            Some(&(last_rev, last_at)) => {
                rev != last_rev && now_secs.saturating_sub(last_at) >= config.period_seconds
            }
        }
    }

    /// Snapshots `document` immediately if `should_snapshot` is `true`, and
    /// clears any previously written snapshot once `document` is saved cleanly.
    pub fn snapshot_if_due(
        &mut self,
        doc_id: u64,
        document: &Document,
        source_path: Option<&Path>,
        title: &str,
        now_secs: u64,
        config: &RecoveryConfig,
    ) -> Result<bool> {
        if !document.session().dirty()
            && !document.in_tool_gesture()
            && self.last_snapshots.contains_key(&doc_id)
        {
            self.remove_document(doc_id)?;
            return Ok(false);
        }
        if !self.should_snapshot(doc_id, document, now_secs, config) {
            return Ok(false);
        }
        self.snapshot_document(doc_id, document, source_path, title, now_secs, config)
    }

    /// Atomically persists the current sprite state of `document` (including
    /// partial live strokes when `document.in_tool_gesture()` is active).
    pub fn snapshot_document(
        &mut self,
        doc_id: u64,
        document: &Document,
        source_path: Option<&Path>,
        title: &str,
        now_secs: u64,
        config: &RecoveryConfig,
    ) -> Result<bool> {
        if !config.enabled {
            return Ok(false);
        }
        let sprite = document.sprite();
        let mut cursor = std::io::Cursor::new(Vec::new());
        ase::encode(sprite, &mut cursor)?;
        let bytes = cursor.into_inner();
        let snap_path = self.session_dir.join(format!("doc-{doc_id}.ase"));
        let meta_path = self.session_dir.join(format!("doc-{doc_id}.meta"));
        atomic_write(&snap_path, |file| Ok(file.write_all(&bytes)?))?;
        let dirty = document.session().dirty() || document.in_tool_gesture();
        let in_stroke = document.in_tool_gesture();
        let meta = encode_doc_meta(doc_id, title, source_path, dirty, in_stroke, now_secs);
        atomic_write(&meta_path, |file| Ok(file.write_all(meta.as_bytes())?))?;
        self.last_snapshots
            .insert(doc_id, (document.session().revision(), now_secs));
        self.write_session_meta(now_secs, false)?;
        Ok(true)
    }

    /// Removes the recovery files for a cleanly closed document.
    pub fn remove_document(&mut self, doc_id: u64) -> Result<()> {
        self.last_snapshots.remove(&doc_id);
        let snap_path = self.session_dir.join(format!("doc-{doc_id}.ase"));
        let meta_path = self.session_dir.join(format!("doc-{doc_id}.meta"));
        for path in [snap_path, meta_path] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok(())
    }

    /// Finishes the session cleanly. Retains dirty documents if
    /// `config.keep_edited_sprite_data && config.keep_edited_days > 0`;
    /// otherwise deletes the session directory immediately.
    pub fn finish_clean(
        mut self,
        open_documents: &[(u64, &Document, Option<&Path>, &str)],
        now_secs: u64,
        config: &RecoveryConfig,
    ) -> Result<bool> {
        let retention = config.edited_retention_secs();
        if !config.enabled || retention == 0 {
            self.discard_all()?;
            return Ok(false);
        }

        let mut kept_any = false;
        let open_ids: Vec<u64> = open_documents.iter().map(|(id, ..)| *id).collect();
        let stale: Vec<u64> = self
            .last_snapshots
            .keys()
            .copied()
            .filter(|id| !open_ids.contains(id))
            .collect();
        for id in stale {
            self.remove_document(id)?;
        }

        for &(doc_id, doc, path, title) in open_documents {
            if doc.session().dirty() || doc.in_tool_gesture() {
                if self.snapshot_document(doc_id, doc, path, title, now_secs, config)? {
                    kept_any = true;
                }
            } else {
                self.remove_document(doc_id)?;
            }
        }

        if kept_any {
            self.write_session_meta(now_secs, true)?;
            Ok(true)
        } else {
            self.discard_all()?;
            Ok(false)
        }
    }

    fn discard_all(&self) -> Result<()> {
        if self.session_dir.exists() {
            fs::remove_dir_all(&self.session_dir)?;
        }
        Ok(())
    }

    fn write_session_meta(&self, updated_secs: u64, clean_shutdown: bool) -> Result<()> {
        let meta = format!(
            "session_id={}\nstarted_secs={}\nupdated_secs={updated_secs}\nclean_shutdown={}\n",
            self.session_id,
            self.started_at_secs,
            u8::from(clean_shutdown),
        );
        atomic_write(&self.session_dir.join("session.meta"), |file| {
            Ok(file.write_all(meta.as_bytes())?)
        })?;
        Ok(())
    }
}

/// Purges expired recovery sessions under `root` and returns all remaining
/// recoverable sessions (both crashed sessions and retained edited sessions).
pub fn scan_recoverable_sessions(
    root: &Path,
    now_secs: u64,
    config: &RecoveryConfig,
) -> Result<Vec<RecoverableSession>> {
    if !config.enabled || !root.is_dir() {
        return Ok(Vec::new());
    }
    let edited_ttl = config.edited_retention_secs();
    let mut sessions = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some((session_id, clean_shutdown, started_at_secs, updated_at_secs)) =
            read_session_meta(&dir.join("session.meta"))?
        else {
            continue;
        };
        if clean_shutdown
            && (edited_ttl == 0 || now_secs.saturating_sub(updated_at_secs) >= edited_ttl)
        {
            fs::remove_dir_all(&dir)?;
            continue;
        }
        let documents = read_session_documents(&dir)?;
        if documents.is_empty() {
            fs::remove_dir_all(&dir)?;
            continue;
        }
        sessions.push(RecoverableSession {
            session_id,
            session_dir: dir,
            clean_shutdown,
            started_at_secs,
            updated_at_secs,
            documents,
        });
    }
    sessions.sort_by(|a, b| {
        b.updated_at_secs
            .cmp(&a.updated_at_secs)
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    Ok(sessions)
}

/// Removes a recovery session directory once recovered or dismissed.
pub fn discard_session(session_dir: &Path) -> Result<()> {
    if session_dir.exists() {
        fs::remove_dir_all(session_dir)?;
    }
    Ok(())
}

fn sanitize_id(id: &str) -> Result<String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(Error::Invalid("invalid recovery session identifier"));
    }
    Ok(id.to_owned())
}

fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let bytes = fs::read(path)?;
    if bytes.len() > limit {
        return Err(Error::Invalid("recovery snapshot exceeds maximum size"));
    }
    Ok(bytes)
}

fn encode_doc_meta(
    doc_id: u64,
    title: &str,
    source_path: Option<&Path>,
    dirty: bool,
    in_stroke: bool,
    saved_secs: u64,
) -> String {
    let clean_title: String = title
        .chars()
        .map(|ch| if ch == '\n' || ch == '\r' { ' ' } else { ch })
        .collect();
    let path_line = source_path
        .map(|p| p.to_string_lossy().replace(['\n', '\r'], ""))
        .unwrap_or_default();
    format!(
        "doc_id={doc_id}\ntitle={clean_title}\ndirty={}\nin_stroke={}\nsaved_secs={saved_secs}\npath={path_line}\n",
        u8::from(dirty),
        u8::from(in_stroke),
    )
}

fn read_session_meta(path: &Path) -> Result<Option<(String, bool, u64, u64)>> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(path)?;
    let mut session_id = None;
    let mut clean_shutdown = false;
    let mut started_secs = 0u64;
    let mut updated_secs = 0u64;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "session_id" => session_id = Some(value.to_owned()),
            "clean_shutdown" => clean_shutdown = value == "1" || value == "true",
            "started_secs" => started_secs = value.parse().unwrap_or(0),
            "updated_secs" => updated_secs = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    Ok(session_id.map(|id| (id, clean_shutdown, started_secs, updated_secs)))
}

fn read_session_documents(dir: &Path) -> Result<Vec<RecoverableDocument>> {
    let mut docs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("meta")
            || path.file_name().and_then(|s| s.to_str()) == Some("session.meta")
        {
            continue;
        }
        let text = fs::read_to_string(&path)?;
        let mut doc_id = None;
        let mut title = String::from("Recovered");
        let mut source_path = None;
        let mut dirty = true;
        let mut in_stroke = false;
        let mut saved_at_secs = 0u64;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "doc_id" => doc_id = value.parse().ok(),
                "title" if !value.is_empty() => title = value.to_owned(),
                "path" if !value.is_empty() => source_path = Some(PathBuf::from(value)),
                "dirty" => dirty = value == "1" || value == "true",
                "in_stroke" => in_stroke = value == "1" || value == "true",
                "saved_secs" => saved_at_secs = value.parse().unwrap_or(0),
                _ => {}
            }
        }
        let Some(doc_id) = doc_id else {
            continue;
        };
        let snapshot_path = dir.join(format!("doc-{doc_id}.ase"));
        if !snapshot_path.is_file() {
            continue;
        }
        docs.push(RecoverableDocument {
            doc_id,
            title,
            source_path,
            dirty,
            in_stroke,
            saved_at_secs,
            snapshot_path,
        });
    }
    docs.sort_by_key(|doc| doc.doc_id);
    Ok(docs)
}
