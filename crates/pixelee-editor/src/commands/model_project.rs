// SPDX-License-Identifier: GPL-2.0-only

//! Model Studio project edits. The scene, and the embedded GLB with its scene, are each stored
//! as one undo step; the studio follows undo and redo through `ProjectState::sync`.

use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};

use pixelee_codecs::{Error, Result};
use pixelee_core::{PropertyMap, Sprite};
use pixelee_model3d::glb::issue::ModelIssue;
use pixelee_model3d::project::{self, Import, ProjectState};

use crate::{Edit, Region, Session};

/// The undo label of a settings edit.
pub const EDIT_SETUP: &str = "Edit Easymetric Model Setup";
/// The undo label of an import.
pub const IMPORT_MODEL: &str = "Import GLB Model";

fn issue(issue: ModelIssue) -> Error {
    Error::Codec(issue.to_string())
}

/// A version 4 UUID for a new asset. It mixes the GLB and a process counter into std's random
/// hash keys, so it differs between imports even where those keys are fixed.
pub fn new_asset_id(bytes: &[u8]) -> [u8; 16] {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let keys = RandomState::new();
    let mut id = [0; 16];
    id[..8].copy_from_slice(&keys.hash_one((count, 0u8, bytes)).to_le_bytes());
    id[8..].copy_from_slice(&keys.hash_one((count, 1u8, bytes)).to_le_bytes());
    id[6] = id[6] & 0x0f | 0x40;
    id[8] = id[8] & 0x3f | 0x80;
    id
}

fn store(sprite: &mut Sprite, asset: Option<PropertyMap>, scene: String) -> Result<Option<Region>> {
    let asset = asset.filter(|asset| project::embedded_model(sprite).ok().flatten() != Some(asset));
    if asset.is_none() && project::saved_scene(sprite) == scene {
        return Ok(None);
    }
    if let Some(asset) = asset {
        project::set_asset(sprite, asset)?;
    }
    project::set_scene(sprite, scene)?;
    Ok(Some(Region::Metadata))
}

impl Session {
    /// Stores the scene as one "Edit Easymetric Model Setup" step.
    pub fn set_model_scene(&mut self, scene: String) -> Result<Option<Edit>> {
        self.with_label(EDIT_SETUP, |s| s.apply(|sprite| store(sprite, None, scene)))
    }

    /// Stores an asset and its scene as one step named `label`.
    pub fn set_model_project(
        &mut self,
        asset: PropertyMap,
        scene: String,
        label: &str,
    ) -> Result<Option<Edit>> {
        self.with_label(label, |s| {
            s.apply(|sprite| store(sprite, Some(asset), scene))
        })
    }

    /// Stores a prepared import as one "Import GLB Model" step and hands it to `state`.
    pub fn import_model(
        &mut self,
        state: &mut ProjectState,
        import: Import,
    ) -> Result<Option<Edit>> {
        let edit =
            self.set_model_project(import.asset.clone(), import.scene.clone(), IMPORT_MODEL)?;
        state.adopt(import);
        Ok(edit)
    }

    /// Stores the studio's settings when they changed, as one "Edit Easymetric Model Setup"
    /// step.
    pub fn commit_model(&mut self, state: &mut ProjectState) -> Result<Option<Edit>> {
        let Some(scene) = state.commit().map_err(issue)? else {
            return Ok(None);
        };
        let edit = self.set_model_scene(scene.clone())?;
        state.stored(scene);
        Ok(edit)
    }
}
