// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface documents: shared Base, Texture and Depth sheets with one slice per face, set up
//! from new sprites, single layers and the legacy per-face layouts, and extra objects, each with
//! its own sheets in a band below the root model's.

mod align;
mod block;
mod depth;
mod flip;
mod ghost;
mod headless;
mod lookup;
mod meta;
mod objects;
mod render;
mod resize;
mod setup;
mod sheets;
mod starter;

use std::path::Path;

use pixelee_codecs::Result;
use pixelee_core::{LayerId, Rgba, Sprite};
use pixelee_model3d::{Face, RenderMaps};

use crate::smart_object::Sources;
use crate::{Document, Edit, Position, Region, Session};

pub use align::{ALIGN_LIMIT_MAX, AlignPlan, AlignSettings, plan_align};
pub use block::{BlockPlan, box_face_sizes};
pub use depth::{
    DEPTH_LAYER_COLOR, DEPTH_SIZE_MAX, DepthStroke, DepthTool, DepthValue, FLAT_DEPTH,
    GENERATE_DEPTH_LABEL, GENERATED_DEPTH_TIP, depth_footprint, depth_key, depth_line,
    depth_normal_size, depth_step, depth_value,
};
pub use flip::{FLIP_H_LABEL, FLIP_V_LABEL};
pub use ghost::{
    FaceGrid, GHOST_BAND_ALPHA, GHOST_DEFAULT_ON, GHOST_TOOLTIP, GhostHints, Occupancy,
    face_occupancy, ghost_hints, ghost_toggle_tip, grid_cells,
};
pub use headless::{
    PreviewFloat, PreviewStats, SHADES_ERROR, SOURCES_ERROR, StudioRequest, SurfaceEnv,
    SurfaceReply, parse_face, preview_stats, run_surface_action, surface_state,
};
pub use lookup::{
    BASE, DEPTH, OBJECT_PREFIX, OBJECT_PROPERTY, ROOT_KEY, ROOT_PROPERTY, SharedLayers, TEXTURE,
    display_name, find_object_group, object_groups, object_layers, object_meta, object_slice_name,
    shared_layers,
};
pub use meta::{ObjectMeta, RootProps};
pub use objects::{
    BlockSpec, DELETE_ROOT_ERROR, DRAWN_ALPHA, GHOST_ALPHA, NEW_OBJECT_COLOR, NewObject,
    ObjectEdit, ObjectInfo, PaintedBox, Place, Placement, ROOT_NAME, composited_objects,
    delete_prompt, deleted_tip, face_image, focus_after, ghost_overlay, is_drawn, model_box,
    object_name, painted_box, place_block, previous_object_key, resolve_object_key,
    resolve_objects, root_props, unique_object_key,
};
pub use render::{
    ISO_DEPTH, ISO_DIFFUSE, ISO_NORMAL, IsoMaps, ObjBundle, RENDER_LABEL, SceneSource,
    SurfaceExport, bake_render, bake_view, export_surface_obj, render_surface_scene,
    surface_obj_bundle, surface_scene,
};
pub use resize::{
    block_tip, links_legacy_faces, model_size_prompt, model_size_tip, needs_unify,
    reconciles_objects, unify_tip,
};
pub use setup::{Seed, SetupKind, setup_kind};
pub use sheets::{ResizeMode, atlas_size, band_y, object_rects, object_sizes};
pub use starter::{easy_seed_size, starter_pixel};

/// Undo label of [`Session::setup_surface_smart_objects`].
pub const SMART_OBJECTS_LABEL: &str = "Setup 2-Layer Smart Objects";
/// Undo label of [`Session::convert_surface_smart_objects_to_groups`].
pub const CONVERT_TO_GROUPS_LABEL: &str = "Convert to Groups";
/// Undo label of [`Session::easy_start`].
pub const EASY_START_LABEL: &str = "Start From Block";
/// Undo label of [`Session::new_surface_object`].
pub const NEW_OBJECT_LABEL: &str = "New Easymetric Object";
/// Undo label of [`Session::set_surface_object`].
pub const EDIT_OBJECT_LABEL: &str = "Edit Easymetric Object";
/// Undo label of [`Session::delete_surface_object`].
pub const DELETE_OBJECT_LABEL: &str = "Delete Easymetric Object";
/// Undo label of [`Session::link_surface_dims`] and [`Session::reconcile_surface_canvas`] when
/// the document has objects.
pub const RESIZE_OBJECTS_LABEL: &str = "Resize Easymetric Objects";
/// Undo label of [`Session::link_surface_dims`] and [`Session::reconcile_surface_canvas`]
/// without objects.
pub const RESIZE_SHEET_LABEL: &str = "Resize Easymetric UV Sheet";
/// Undo label of [`Session::link_surface_dims`] on legacy per-face layers.
pub const RESIZE_FACES_LABEL: &str = "Resize Easymetric Surface Dimensions";
/// Undo label of [`Session::resize_surface_model`].
pub const RESIZE_MODEL_LABEL: &str = "Resize Easymetric Model";
/// Undo label of [`Session::unify_surface_objects`].
pub const UNIFY_LABEL: &str = "Unify Easymetric Object Sizes";
/// Undo label of [`Session::surface_block_layout`].
pub const BLOCK_LAYOUT_LABEL: &str = "Start From Block";

/// What [`Session::auto_align_surface`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct AlignOutcome {
    pub plan: AlignPlan,
    /// The `Align <Face> View` step, when the view moved.
    pub edit: Option<Edit>,
}

impl AlignOutcome {
    pub fn applied(&self) -> bool {
        self.edit.is_some()
    }

    /// The tip text; empty when there is nothing to say.
    pub fn message(&self) -> String {
        self.plan.summary()
    }
}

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

    /// Easy Start: replaces the root's faces on `frame` with a 1×1×1 block of `color` (made
    /// opaque) centred in a cell the size of the current model, as one undo step. Texture is
    /// cleared and Depth becomes flat grey. A sprite without sheets is set up first, unseeded;
    /// objects are unified first when needed.
    pub fn easy_start(&mut self, frame: u16, color: Rgba) -> Result<Option<Edit>> {
        let [r, g, b, _] = color;
        self.edit_surfaces(EASY_START_LABEL, |sprite| {
            resize::unify(sprite)?;
            let plan = BlockPlan::new([1; 3], model_box(sprite));
            block::start_from_block(sprite, ROOT_KEY, frame, &plan, [r, g, b, 255])
        })
    }

    /// Start From Block in the object `key`: resizes every model's faces to the plan's cell
    /// (Keep), then replaces the object's faces on `frame` with the block in `color`, alpha
    /// included, as one undo step. Texture is cleared and Depth becomes flat grey; pixels outside
    /// the object's faces and other frames stay. Objects are unified first when needed.
    pub fn surface_block_layout(
        &mut self,
        key: &str,
        frame: u16,
        plan: &BlockPlan,
        color: Rgba,
    ) -> Result<Option<Edit>> {
        self.edit_surfaces(BLOCK_LAYOUT_LABEL, |sprite| {
            if key != ROOT_KEY && find_object_group(sprite, key).is_none() {
                return Err(pixelee_codecs::Error::Invalid("no such object"));
            }
            resize::unify(sprite)?;
            block::start_from_block(sprite, key, frame, plan, color)
        })
    }

    /// Resizes the shared model to `model` (each side 1..=256) on every frame of every object,
    /// stretching or keeping each face's pixels, as one undo step. Objects are unified first when
    /// needed. Nothing happens when the faces, the objects and the canvas already fit.
    pub fn resize_surface_model(
        &mut self,
        model: [u32; 3],
        mode: ResizeMode,
    ) -> Result<Option<Edit>> {
        self.edit_surfaces(RESIZE_MODEL_LABEL, |sprite| {
            resize::resize_model(sprite, model, mode)
        })
    }

    /// Sets `face` of the object `key` to `w` × `h` (each 1..=256), with every face that shows
    /// the same model side following, on every object (Keep), as one undo step. A root without
    /// sheets resizes its legacy per-face layers and slices instead.
    pub fn link_surface_dims(
        &mut self,
        key: &str,
        face: Face,
        w: u32,
        h: u32,
    ) -> Result<Option<Edit>> {
        let label = if links_legacy_faces(self.sprite(), key) {
            RESIZE_FACES_LABEL
        } else if object_groups(self.sprite()).is_empty() {
            RESIZE_SHEET_LABEL
        } else {
            RESIZE_OBJECTS_LABEL
        };
        self.edit_surfaces(label, |sprite| resize::link_dims(sprite, key, face, w, h))
    }

    /// Gives objects from before the shared model size one model space, the union of their boxes
    /// placed by their offsets, as one undo step. Drawings keep their size and place. Returns the
    /// new model size, or `None` with no step when nothing needed unifying.
    pub fn unify_surface_objects(&mut self) -> Result<(Option<[u32; 3]>, Option<Edit>)> {
        let mut model = None;
        let edit = self.edit_surfaces(UNIFY_LABEL, |sprite| {
            model = resize::unify(sprite)?;
            Ok(())
        })?;
        Ok((model, edit))
    }

    /// Adds an object as one undo step and returns its key. The object is a top-level group
    /// `Object: <name>` holding blank `Surface_DEPTH`, `Surface_Base` and `Surface_Texture`
    /// sheets on every frame, with `<key>:<FACE>` slices in a new band below the others. Every
    /// model takes the root model's size; the optional block is painted on its frame only. A
    /// document without a root Base is set up first, unseeded, as its own step.
    pub fn new_surface_object(&mut self, spec: &NewObject) -> Result<(String, Edit)> {
        if object_layers(self.sprite(), ROOT_KEY).base.is_none() {
            self.setup_six_surfaces(Seed::None)?;
        }
        let mut key = String::new();
        let edit = self.edit_surfaces(NEW_OBJECT_LABEL, |sprite| {
            key = objects::new_object(sprite, spec)?;
            Ok(())
        })?;
        Ok((key, edit.expect("a new object changes the document")))
    }

    /// Deletes an object, with its sheets on every frame and its slices, and moves the later
    /// bands up, as one undo step. The root, "Object 1", cannot be deleted.
    pub fn delete_surface_object(&mut self, key: &str) -> Result<Option<Edit>> {
        self.edit_surfaces(DELETE_OBJECT_LABEL, |sprite| {
            objects::delete_object(sprite, key)
        })
    }

    /// Changes an object's rank, visibility or name as one undo step. The root's rank and
    /// visibility are stored on the sprite; a group's visibility is its layer's.
    pub fn set_surface_object(&mut self, key: &str, edit: &ObjectEdit) -> Result<Option<Edit>> {
        self.edit_surfaces(EDIT_OBJECT_LABEL, |sprite| {
            objects::set_object(sprite, key, edit)
        })
    }

    /// Auto-align after a paint or eraser stroke in `face` of the object `key` on `frame`: plans
    /// against the reference views ([`plan_align`]) and, when the view should move, shifts its
    /// Base, Texture and Depth (and mirrors it into the lower face of a linked column) as its own
    /// undo step, `Align <Face> View`. `None` when auto-align is off.
    pub fn auto_align_surface(
        &mut self,
        key: &str,
        frame: u16,
        face: Face,
        linked: [bool; 3],
        settings: AlignSettings,
    ) -> Result<Option<AlignOutcome>> {
        if !settings.enabled {
            return Ok(None);
        }
        let plan = plan_align(self.sprite(), key, frame, face, linked, settings.limit);
        let edit = if plan.shifts() {
            self.edit_surfaces(&plan.label(), |sprite| {
                align::shift_face(sprite, key, frame, face, (plan.du, plan.dv), linked)
            })?
        } else {
            None
        };
        Ok(Some(AlignOutcome { plan, edit }))
    }

    /// Fits the sheets to a canvas resized some other way, as one undo step when anything
    /// changes. With objects, or slices of removed ones, those slices go, objects are unified if
    /// needed and the canvas and bands return to the exact atlas. Otherwise the model is rescaled
    /// by the canvas ratios: X and Z by the width's, Y by the height's, keeping pixels.
    pub fn reconcile_surface_canvas(&mut self) -> Result<Option<Edit>> {
        let label = if reconciles_objects(self.sprite()) {
            RESIZE_OBJECTS_LABEL
        } else {
            RESIZE_SHEET_LABEL
        };
        self.edit_surfaces(label, resize::reconcile)
    }

    /// Runs one depth stroke through canvas `points` (the press, then each pointer move) in a
    /// panel's face of the object `key`, as one undo step named after the tool. A first stroke on
    /// a frame whose Depth is missing or blank also generates Depth from Base in that step.
    pub fn depth_stroke(
        &mut self,
        key: &str,
        stroke: &DepthStroke,
        points: &[Position],
    ) -> Result<Option<Edit>> {
        self.edit_surfaces(stroke.tool.undo_label(), |sprite| {
            depth::stroke(sprite, key, stroke, points)
        })
    }

    /// Generate Depth from Base for the object `key` on `frame`, replacing its Depth there, as one
    /// undo step. `None` when there is no Base cel on `frame` or nothing changes.
    pub fn generate_depth_from_base(&mut self, key: &str, frame: u16) -> Result<Option<Edit>> {
        self.edit_surfaces(GENERATE_DEPTH_LABEL, |sprite| {
            depth::generate(sprite, key, frame)
        })
    }

    /// Mirrors `face` of the object `key` within its rect on `frame`, on its Base, Texture and
    /// Depth, as one undo step named after the axis. A cel that does not cover the face grows to
    /// the canvas first. `None` when no sheet has a cel there.
    pub fn flip_surface_face(
        &mut self,
        key: &str,
        face: Face,
        horizontal: bool,
        frame: u16,
    ) -> Result<Option<Edit>> {
        let label = if horizontal {
            FLIP_H_LABEL
        } else {
            FLIP_V_LABEL
        };
        self.edit_surfaces(label, |sprite| {
            flip::flip_face(sprite, key, face, horizontal, frame)
        })
    }

    /// Renders frame 0 at `yaw` and `pitch` with the fixed bake view and writes the Depth,
    /// Normal and Diffuse maps into the `Iso_` layers on frame 0, as one undo step. A missing
    /// layer is added on top. Refused unless the sprite is RGBA.
    pub fn bake_surface_render(&mut self, yaw: i32, pitch: i32) -> Result<Option<Edit>> {
        let maps = render::bake_render(self.sprite(), yaw, pitch)?;
        self.edit_surfaces(RENDER_LABEL, |sprite| {
            render::write_iso_layers(sprite, 0, &maps, IsoMaps::ALL)
        })
    }

    /// Writes the preview's `maps` into the chosen `Iso_` layers on `frame`, as one undo step.
    /// None chosen writes all three. Refused unless the sprite is RGBA.
    pub fn bake_surface_maps(
        &mut self,
        frame: u16,
        maps: &RenderMaps,
        chosen: IsoMaps,
    ) -> Result<Option<Edit>> {
        self.edit_surfaces(RENDER_LABEL, |sprite| {
            render::write_iso_layers(sprite, frame, maps, chosen)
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

    /// See [`Session::new_surface_object`].
    pub fn new_surface_object(&mut self, spec: &NewObject) -> Result<(String, Edit)> {
        self.finish();
        self.session_mut().new_surface_object(spec)
    }

    /// See [`Session::delete_surface_object`].
    pub fn delete_surface_object(&mut self, key: &str) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().delete_surface_object(key)
    }

    /// See [`Session::set_surface_object`].
    pub fn set_surface_object(&mut self, key: &str, edit: &ObjectEdit) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().set_surface_object(key, edit)
    }

    /// See [`Session::surface_block_layout`].
    pub fn surface_block_layout(
        &mut self,
        key: &str,
        frame: u16,
        plan: &BlockPlan,
        color: Rgba,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut()
            .surface_block_layout(key, frame, plan, color)
    }

    /// See [`Session::resize_surface_model`].
    pub fn resize_surface_model(
        &mut self,
        model: [u32; 3],
        mode: ResizeMode,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().resize_surface_model(model, mode)
    }

    /// See [`Session::link_surface_dims`].
    pub fn link_surface_dims(
        &mut self,
        key: &str,
        face: Face,
        w: u32,
        h: u32,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().link_surface_dims(key, face, w, h)
    }

    /// See [`Session::unify_surface_objects`].
    pub fn unify_surface_objects(&mut self) -> Result<(Option<[u32; 3]>, Option<Edit>)> {
        self.finish();
        self.session_mut().unify_surface_objects()
    }

    /// See [`Session::auto_align_surface`].
    pub fn auto_align_surface(
        &mut self,
        key: &str,
        frame: u16,
        face: Face,
        linked: [bool; 3],
        settings: AlignSettings,
    ) -> Result<Option<AlignOutcome>> {
        self.finish();
        self.session_mut()
            .auto_align_surface(key, frame, face, linked, settings)
    }

    /// See [`Session::reconcile_surface_canvas`].
    pub fn reconcile_surface_canvas(&mut self) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().reconcile_surface_canvas()
    }

    /// See [`Session::depth_stroke`].
    pub fn depth_stroke(
        &mut self,
        key: &str,
        stroke: &DepthStroke,
        points: &[Position],
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().depth_stroke(key, stroke, points)
    }

    /// See [`Session::generate_depth_from_base`].
    pub fn generate_depth_from_base(&mut self, key: &str, frame: u16) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().generate_depth_from_base(key, frame)
    }

    /// See [`Session::flip_surface_face`].
    pub fn flip_surface_face(
        &mut self,
        key: &str,
        face: Face,
        horizontal: bool,
        frame: u16,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut()
            .flip_surface_face(key, face, horizontal, frame)
    }

    /// See [`run_surface_action`].
    pub fn run_surface_action(
        &mut self,
        params: &std::collections::BTreeMap<String, String>,
        env: SurfaceEnv<'_>,
    ) -> Result<Option<SurfaceReply>> {
        self.finish();
        run_surface_action(self.session_mut(), params, env)
    }

    /// See [`Session::bake_surface_render`].
    pub fn bake_surface_render(&mut self, yaw: i32, pitch: i32) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().bake_surface_render(yaw, pitch)
    }

    /// See [`Session::bake_surface_maps`].
    pub fn bake_surface_maps(
        &mut self,
        frame: u16,
        maps: &RenderMaps,
        chosen: IsoMaps,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().bake_surface_maps(frame, maps, chosen)
    }
}
