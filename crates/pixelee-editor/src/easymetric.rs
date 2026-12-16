// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface documents: shared Base, Texture and Depth sheets with one slice per face, set up
//! from new sprites, single layers and the legacy per-face layouts.

mod block;
mod lookup;
mod setup;
mod sheets;
mod starter;

use std::path::Path;

use pixelee_codecs::Result;
use pixelee_core::{LayerId, Rgba, Sprite};
use pixelee_model3d::{Face, FaceSizes};

use crate::smart_object::Sources;
use crate::{Document, Edit, Region, Session};

pub use block::BlockPlan;
pub use lookup::{BASE, DEPTH, SharedLayers, TEXTURE, shared_layers};
pub use setup::{Seed, SetupKind, setup_kind};
pub use starter::{easy_seed_size, starter_pixel};

/// Undo label of [`Session::setup_surface_smart_objects`].
pub const SMART_OBJECTS_LABEL: &str = "Setup 2-Layer Smart Objects";
/// Undo label of [`Session::convert_surface_smart_objects_to_groups`].
pub const CONVERT_TO_GROUPS_LABEL: &str = "Convert to Groups";
/// Undo label of [`Session::easy_start`].
pub const EASY_START_LABEL: &str = "Start From Block";

impl Session {
    /// Runs `change` on a copy of the sprite and commits the result as one labelled step.
    fn edit_surfaces(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Sprite) -> Result<()>,
    ) -> Result<Option<Edit>> {
        self.with_label(label, |session| {
            session.apply(|current| {
                let mut next = current.clone();
                change(&mut next)?;
                if next == *current {
                    return Ok(None);
                }
                *current = next;
                Ok(Some(Region::Document))
            })
        })
    }

    /// Runs several edits as one undo step named `label`. On an error, every edit is taken back.
    fn surfaces_gesture(
        &mut self,
        label: &str,
        steps: impl FnOnce(&mut Self) -> Result<bool>,
    ) -> Result<Option<Edit>> {
        self.begin_gesture();
        match self.with_label(label, steps) {
            Ok(changed) => {
                self.end_gesture();
                Ok(changed.then(|| Edit {
                    revision: self.revision(),
                    region: Region::Document,
                }))
            }
            Err(error) => {
                self.cancel_gesture();
                Err(error)
            }
        }
    }

    /// Sets up the shared Six Surface sheets as one undo step.
    ///
    /// When `Surface_Base` or `Surface_Texture` exists (or a `Base`, `base` or lone image layer,
    /// which becomes `Surface_Base`), only the face slices are created or moved to the exact
    /// layout, and a canvas that does not match it is resized, keeping each face. Otherwise the
    /// legacy per-face layers are moved into new `Surface_DEPTH`, `Surface_Base` and
    /// `Surface_Texture` sheets and removed; a Base that receives no pixels gets `seed`.
    pub fn setup_six_surfaces(&mut self, seed: Seed) -> Result<Option<Edit>> {
        let label = setup_kind(self.sprite()).label();
        self.edit_surfaces(label, |sprite| setup::setup(sprite, seed).map(drop))
    }

    /// Sets up the sheets with the starter pattern, then converts `Surface_Texture` to a Smart
    /// Object whose source is saved at `path`, as one undo step. Without a Texture sheet, or when
    /// it is a Smart Object already, only the setup runs.
    pub fn setup_surface_smart_objects(
        &mut self,
        path: &Path,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.surfaces_gesture(SMART_OBJECTS_LABEL, |session| {
            let mut changed = session.setup_six_surfaces(Seed::Starter)?.is_some();
            if let Some(texture) = shared_layers(session.sprite()).texture
                && !session
                    .sprite()
                    .layer(texture)
                    .is_some_and(|layer| layer.is_smart_object())
            {
                session.convert_to_smart_object(&[texture], path, sources)?;
                changed = true;
            }
            Ok(changed)
        })
    }

    /// Converts every Smart Object layer back to a group of its source's layers, as one undo step.
    pub fn convert_surface_smart_objects_to_groups(
        &mut self,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        let objects: Vec<LayerId> = self
            .sprite()
            .layers()
            .iter()
            .filter(|layer| layer.is_smart_object())
            .map(|layer| layer.id())
            .collect();
        if objects.is_empty() {
            return Ok(None);
        }
        let Sources {
            cache,
            files,
            host_folder,
        } = sources;
        self.surfaces_gesture(CONVERT_TO_GROUPS_LABEL, |session| {
            for layer in objects {
                let sources = Sources {
                    cache: &mut *cache,
                    files,
                    host_folder,
                };
                session.convert_to_group(&[layer], sources)?;
            }
            Ok(true)
        })
    }

    /// Easy Start: replaces the faces on `frame` with a 1×1×1 block of `color` (made opaque)
    /// centred in a cell the size of the current model, as one undo step. Texture is cleared and
    /// Depth becomes flat grey. A sprite without sheets is set up first, unseeded.
    pub fn easy_start(&mut self, frame: u16, color: Rgba) -> Result<Option<Edit>> {
        let sizes = FaceSizes::from_sprite(self.sprite());
        let (front, right) = (sizes.get(Face::Front), sizes.get(Face::Right));
        let plan = BlockPlan::new([1; 3], [front.w, front.h, right.w]);
        self.edit_surfaces(EASY_START_LABEL, |sprite| {
            block::start_from_block(sprite, frame, &plan, color)
        })
    }
}

impl Document {
    /// See [`Session::setup_six_surfaces`].
    pub fn setup_six_surfaces(&mut self, seed: Seed) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().setup_six_surfaces(seed)
    }

    /// See [`Session::setup_surface_smart_objects`].
    pub fn setup_surface_smart_objects(
        &mut self,
        path: &Path,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut()
            .setup_surface_smart_objects(path, sources)
    }

    /// See [`Session::convert_surface_smart_objects_to_groups`].
    pub fn convert_surface_smart_objects_to_groups(
        &mut self,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut()
            .convert_surface_smart_objects_to_groups(sources)
    }

    /// See [`Session::easy_start`].
    pub fn easy_start(&mut self, frame: u16, color: Rgba) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().easy_start(frame, color)
    }
}
