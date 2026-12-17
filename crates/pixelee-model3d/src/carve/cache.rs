// SPDX-License-Identifier: GPL-2.0-only

//! A small cache of carved volumes, so moving the camera never carves again.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::surface::{DepthTexel, Face};

use super::linked::LinkedSamples;
use super::volume::{Pivot, Volume, carve};

/// How many volumes a [`VolumeCache`] keeps.
pub const VOLUME_CACHE_SIZE: usize = 8;

/// A hash of everything carving reads: the pivot, the links, the Base flag and each face's size,
/// colours and Base alpha, and its depth when a Depth sheet is present.
pub fn volume_key(samples: &LinkedSamples, pivot: Pivot) -> u64 {
    let surface = samples.samples();
    let mut hasher = DefaultHasher::new();
    pivot.hash(&mut hasher);
    samples.links().hash(&mut hasher);
    surface.base_layer().hash(&mut hasher);
    for face in Face::ALL {
        let f = surface.face(face);
        (f.w, f.h).hash(&mut hasher);
        f.color.hash(&mut hasher);
        f.base_alpha.hash(&mut hasher);
        if surface.depth_present() {
            for depth in &f.depth {
                hasher.write_u16(match depth {
                    DepthTexel::Hole => 256,
                    DepthTexel::Gray(g) => u16::from(*g),
                });
            }
        }
    }
    hasher.finish()
}

/// Up to [`VOLUME_CACHE_SIZE`] carved volumes by [`volume_key`]; a new volume past that drops
/// the one used least recently.
#[derive(Clone, Debug, Default)]
pub struct VolumeCache {
    /// Most recently used last.
    entries: Vec<(u64, Arc<Volume>)>,
}

impl VolumeCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The cached volume for these samples and pivot, carving it on a miss.
    pub fn volume(&mut self, samples: &LinkedSamples, pivot: Pivot) -> Arc<Volume> {
        let key = volume_key(samples, pivot);
        if let Some(at) = self.entries.iter().position(|(k, _)| *k == key) {
            let entry = self.entries.remove(at);
            let volume = Arc::clone(&entry.1);
            self.entries.push(entry);
            return volume;
        }
        let volume = Arc::new(carve(samples, pivot));
        if self.entries.len() == VOLUME_CACHE_SIZE {
            self.entries.remove(0);
        }
        self.entries.push((key, Arc::clone(&volume)));
        volume
    }

    /// Whether a volume for these samples and pivot is cached.
    pub fn contains(&self, samples: &LinkedSamples, pivot: Pivot) -> bool {
        let key = volume_key(samples, pivot);
        self.entries.iter().any(|(k, _)| *k == key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
