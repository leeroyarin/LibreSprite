// SPDX-License-Identifier: GPL-2.0-only

//! Reloads the changed linked files of Smart Objects in tracked documents.

use pixelee_core::{Layer, LayerId};
use pixelee_editor::smart_object::{
    HostRef, RefreshRequest, SourceCache, SourceFiles, Sources, refresh_targets,
};
use pixelee_editor::{Document, Edit};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

/// How often tracked documents are checked.
pub const INTERVAL: Duration = Duration::from_millis(1000);

/// An open document, as the frontend shows it to the watcher.
pub struct Host<'a> {
    pub id: usize,
    pub document: &'a mut Document,
    /// The document's own file, if it has been saved.
    pub path: Option<&'a Path>,
    /// The frontend cannot change the document now, for example during a
    /// Smart Object handle drag or a save. The check is retried later.
    pub held: bool,
}

/// A document whose Smart Objects were reloaded and need a redraw.
#[derive(Debug)]
pub struct Reloaded {
    pub id: usize,
    pub edit: Edit,
}

/// Polls tracked documents with an injected clock.
#[derive(Debug, Default)]
pub struct Watcher {
    tracked: BTreeSet<usize>,
    next: Option<Instant>,
}

impl Watcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Watches a document that was opened or that gained a Smart Object.
    pub fn track(&mut self, id: usize) {
        self.tracked.insert(id);
    }

    /// Stops watching a closed document.
    pub fn untrack(&mut self, id: usize) {
        self.tracked.remove(&id);
    }

    pub fn is_tracked(&self, id: usize) -> bool {
        self.tracked.contains(&id)
    }

    /// When the timer fires next, or `None` while it is stopped.
    pub fn deadline(&self) -> Option<Instant> {
        self.next
    }

    /// Runs the timer: it starts while a tracked document has a Smart
    /// Object, stops otherwise, and checks every [`INTERVAL`].
    pub fn tick(
        &mut self,
        now: Instant,
        hosts: &mut [Host],
        cache: &mut SourceCache,
        files: &dyn SourceFiles,
    ) -> Vec<Reloaded> {
        if !self.has_objects(hosts) {
            self.next = None;
            return Vec::new();
        }
        match self.next {
            Some(next) if now >= next => {
                self.next = Some(now + INTERVAL);
                self.check(hosts, cache, files)
            }
            Some(_) => Vec::new(),
            None => {
                self.next = Some(now + INTERVAL);
                Vec::new()
            }
        }
    }

    /// Checks at once, as when the active site changes.
    pub fn site_changed(
        &mut self,
        hosts: &mut [Host],
        cache: &mut SourceCache,
        files: &dyn SourceFiles,
    ) -> Vec<Reloaded> {
        self.check(hosts, cache, files)
    }

    fn has_objects(&self, hosts: &[Host]) -> bool {
        hosts.iter().any(|host| {
            self.tracked.contains(&host.id)
                && host
                    .document
                    .sprite()
                    .layers()
                    .iter()
                    .any(Layer::is_smart_object)
        })
    }

    /// Reloads the changed sources of every tracked document that is free.
    fn check(
        &self,
        hosts: &mut [Host],
        cache: &mut SourceCache,
        files: &dyn SourceFiles,
    ) -> Vec<Reloaded> {
        let mut reloaded = Vec::new();
        for host in hosts.iter_mut() {
            if !self.tracked.contains(&host.id) || host.held || host.document.gesture_open() {
                continue;
            }
            let folder = host.path.and_then(Path::parent);
            let layers = watched(host.document, host.path, folder, files);
            if layers.is_empty() {
                continue;
            }
            let sources = Sources {
                cache: &mut *cache,
                files,
                host_folder: folder,
            };
            if let Ok(refreshed) = host.document.refresh_smart_objects(&layers, sources, false)
                && let Some(edit) = refreshed.edit
            {
                reloaded.push(Reloaded { id: host.id, edit });
            }
        }
        reloaded
    }
}

/// The Smart Objects to check, except those linked to the host's own file.
fn watched(
    document: &Document,
    path: Option<&Path>,
    folder: Option<&Path>,
    files: &dyn SourceFiles,
) -> Vec<LayerId> {
    let sprite = document.sprite();
    let own: Vec<LayerId> = match path {
        Some(path) => {
            let request = RefreshRequest {
                filename: Some(path),
                ..RefreshRequest::default()
            };
            refresh_targets(&[HostRef { sprite, folder }], None, &request, files)
                .into_iter()
                .flat_map(|(_, layers)| layers)
                .collect()
        }
        None => Vec::new(),
    };
    sprite
        .layers()
        .iter()
        .filter(|layer| layer.is_smart_object() && !own.contains(&layer.id()))
        .map(Layer::id)
        .collect()
}
