// SPDX-License-Identifier: GPL-2.0-only

use crate::{InkSource, TilePixelMode};
use pixelee_codecs::{EncodedFile, Error, Project, Result};
use pixelee_core::{
    Cel, Depth, History, Image, InkPaint, Layer, LayerId, Rect, Rgba, Selection, Sprite, TileEntry,
};
use std::collections::VecDeque;
use std::io::{Seek, Write};
use std::path::Path;
use std::sync::Arc;

/// The part of the document that an edit changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Canvas pixels inside `area` of one frame.
    Frame { frame: u16, area: Rect },
    /// Canvas pixels inside `area` of a cel that linked frames share.
    AllFrames { area: Rect },
    /// Document data that has no effect on rendered pixels.
    Metadata,
    /// Structure or settings that can affect any frame.
    Document,
}

impl Region {
    pub(crate) fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Metadata, region) | (region, Self::Metadata) => region,
            (
                Self::Frame { frame, area },
                Self::Frame {
                    frame: other_frame,
                    area: other_area,
                },
            ) if frame == other_frame => Self::Frame {
                frame,
                area: union(area, other_area),
            },
            (Self::Document, _) | (_, Self::Document) => Self::Document,
            (
                Self::Frame { area, .. } | Self::AllFrames { area },
                Self::Frame {
                    area: other_area, ..
                }
                | Self::AllFrames { area: other_area },
            ) => Self::AllFrames {
                area: union(area, other_area),
            },
        }
    }
}

/// A script result split into the undo steps the script marked.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptEdit {
    /// The document at the end of each step before the last, with that
    /// step's label.
    pub earlier: Vec<(Option<String>, Sprite)>,
    /// The last step's label.
    pub label: Option<String>,
    /// The document the script left.
    pub sprite: Sprite,
}

impl From<Sprite> for ScriptEdit {
    /// One step without a label.
    fn from(sprite: Sprite) -> Self {
        Self {
            earlier: Vec::new(),
            label: None,
            sprite,
        }
    }
}

/// Where a scripted action stands in the undo history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionStatus {
    /// The action's ID, unique within its session.
    pub id: u64,
    /// The action's name, such as the clicked button's text.
    pub name: String,
    /// Steps of the action that are applied.
    pub applied: usize,
    /// Steps of the action that are undone and can be redone.
    pub undone: usize,
    /// The step Undo would take back, when it belongs to this action.
    pub undo_step: Option<String>,
    /// The step Redo would put back, when it belongs to this action.
    pub redo_step: Option<String>,
    /// Newer changes sit above the action's applied steps, so they must be
    /// undone first.
    pub undo_blocked: bool,
    /// Other undone changes sit above the action's undone steps, so they
    /// must be redone first.
    pub redo_blocked: bool,
}

/// A successful change: the new document revision and what it touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub revision: u64,
    pub region: Region,
}

/// Document state shared by frontends that provide their own file access.
///
/// All document changes go through this type. Each change outside a gesture is
/// one undo step, and all changes between `begin_gesture` and `end_gesture` are
/// one undo step. Failed and no-op edits leave the document and history alone.
pub struct Session {
    project: Project,
    history: History<HistoryStep>,
    revision: u64,
    state_revision: u64,
    saved_revision: u64,
    gesture: Option<Gesture>,
    next_action: u64,
    /// The scripted action the next recorded step belongs to.
    tag: Option<Tag>,
    /// The undo label for steps recorded now, set by `with_label`.
    label: Option<Arc<str>>,
    /// Undo steps recorded since the session began.
    committed: u64,
    /// The labels of the latest recorded steps, oldest first.
    recent: VecDeque<Arc<str>>,
}

/// The undo label of a step nothing named.
pub const DEFAULT_LABEL: &str = "Change";

/// How many recorded steps keep their label for `labels_since`.
const RECENT_LABELS: usize = 64;

struct Gesture {
    before: Sprite,
    state_revision: u64,
    region: Option<Region>,
    tag: Option<Tag>,
    label: Option<Arc<str>>,
}

#[derive(Clone)]
struct HistoryStep {
    region: Region,
    before: u64,
    after: u64,
    tag: Option<Tag>,
    label: Arc<str>,
}

/// Marks an undo step as one step of a scripted action.
#[derive(Clone, Debug)]
struct Tag {
    action: u64,
    name: Arc<str>,
    label: Arc<str>,
}

impl HistoryStep {
    fn action(&self) -> Option<u64> {
        self.tag.as_ref().map(|tag| tag.action)
    }
}

impl Session {
    pub fn new(project: Project) -> Self {
        let history = History::new(project.sprite.clone());
        Self {
            project,
            history,
            revision: 0,
            state_revision: 0,
            saved_revision: 0,
            gesture: None,
            next_action: 1,
            tag: None,
            label: None,
            committed: 0,
            recent: VecDeque::new(),
        }
    }

    pub fn from_bytes(extension: &str, bytes: Vec<u8>) -> Result<Self> {
        Ok(Self::new(Project::from_bytes(extension, bytes)?))
    }

    pub fn from_bytes_with_sidecar(
        extension: &str,
        bytes: Vec<u8>,
        sidecar: Option<&[u8]>,
    ) -> Result<Self> {
        Ok(Self::new(Project::from_bytes_with_sidecar(
            extension, bytes, sidecar,
        )?))
    }

    pub fn to_bytes(&self, extension: &str) -> Result<EncodedFile> {
        self.project
            .to_bytes_sprite(&self.history.sprite, extension)
    }

    pub fn sprite(&self) -> &Sprite {
        &self.history.sprite
    }

    /// Advances on every change, including undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn dirty(&self) -> bool {
        self.state_revision != self.saved_revision
    }

    pub fn write_ase(&self, writer: &mut (impl Write + Seek)) -> Result<()> {
        self.project.write_ase(&self.history.sprite, writer)
    }

    pub fn mark_saved(&mut self) {
        self.end_gesture();
        self.saved_revision = self.state_revision;
    }

    /// Marks the session dirty (used when reopening unsaved recovery snapshots).
    pub fn mark_unsaved(&mut self) {
        self.saved_revision = u64::MAX;
    }

    pub fn save_ase(&mut self, path: &Path) -> Result<()> {
        self.project.save_ase(&self.history.sprite, path)?;
        self.mark_saved();
        Ok(())
    }

    /// Exports a derived sprite while preserving the document and its save state.
    pub fn save_copy(&self, sprite: &Sprite, path: &Path) -> Result<()> {
        self.project.save_sprite(sprite, path)
    }

    /// Groups the following edits into one undo step. Does nothing if a gesture is open.
    pub fn begin_gesture(&mut self) {
        if self.gesture.is_none() {
            self.gesture = Some(Gesture {
                before: self.history.sprite.clone(),
                state_revision: self.state_revision,
                region: None,
                tag: None,
                label: self.label.clone(),
            });
        }
    }

    /// Names the open gesture's undo step, such as after the tool that
    /// draws it. Does nothing outside a gesture.
    pub fn label_gesture(&mut self, label: &str) {
        if let Some(gesture) = &mut self.gesture {
            gesture.label = Some(label.into());
        }
    }

    /// Runs `edit` with `label` as the undo label of the steps it records,
    /// as LibreSprite's transactions name theirs. A gesture still unnamed
    /// takes the label too.
    pub fn with_label<T>(&mut self, label: &str, edit: impl FnOnce(&mut Self) -> T) -> T {
        let label: Arc<str> = label.into();
        if let Some(gesture) = &mut self.gesture {
            gesture.label.get_or_insert_with(|| label.clone());
        }
        let outer = self.label.replace(label);
        let result = edit(self);
        self.label = outer;
        result
    }

    /// `with_label`, unless a label is set already.
    pub(crate) fn named<T>(&mut self, label: &str, edit: impl FnOnce(&mut Self) -> T) -> T {
        if self.label.is_some() {
            edit(self)
        } else {
            self.with_label(label, edit)
        }
    }

    /// The label of the step Undo would take back.
    pub fn undo_label(&self) -> Option<&str> {
        self.history.undo_steps().next().map(|step| &*step.label)
    }

    /// The label of the step Redo would put back.
    pub fn redo_label(&self) -> Option<&str> {
        self.history.redo_steps().next().map(|step| &*step.label)
    }

    /// How many undo steps were recorded since the session began. Undo and
    /// redo do not count.
    pub fn committed(&self) -> u64 {
        self.committed
    }

    /// The labels of the steps recorded after the first `committed`, oldest
    /// first. Only the latest 64 are kept.
    pub fn labels_since(&self, committed: u64) -> impl Iterator<Item = &str> {
        let newer = self.committed.saturating_sub(committed);
        let skip = self
            .recent
            .len()
            .saturating_sub(usize::try_from(newer).unwrap_or(usize::MAX));
        self.recent.iter().skip(skip).map(|label| &**label)
    }

    /// The document when the open gesture began, or now outside a gesture.
    pub(crate) fn gesture_start(&self) -> &Sprite {
        self.gesture
            .as_ref()
            .map_or(&self.history.sprite, |gesture| &gesture.before)
    }

    /// Records the open gesture as one undo step if it changed the document.
    pub fn end_gesture(&mut self) {
        if let Some(gesture) = self.gesture.take()
            && let Some(region) = gesture.region
        {
            let label = gesture.label;
            self.record(
                gesture.before,
                gesture.state_revision,
                region,
                gesture.tag,
                label,
            );
        }
    }

    /// Puts the document back as it was when the open gesture began and
    /// records nothing. Returns the area to redraw if the gesture changed it.
    pub fn cancel_gesture(&mut self) -> Option<Edit> {
        let gesture = self.gesture.take()?;
        let region = gesture.region?;
        self.history.sprite = gesture.before;
        self.state_revision = gesture.state_revision;
        Some(self.advance(region))
    }

    pub fn undo(&mut self) -> Option<Edit> {
        self.end_gesture();
        let step = self.history.undo()?.clone();
        self.state_revision = step.before;
        Some(self.advance(step.region))
    }

    pub fn redo(&mut self) -> Option<Edit> {
        self.end_gesture();
        let step = self.history.redo()?.clone();
        self.state_revision = step.after;
        Some(self.advance(step.region))
    }

    /// Records a script result as one scripted action named `name`, with
    /// one undo step per step the script marked; steps that change nothing
    /// are left out. Inside an open gesture, such as a dialog slider drag,
    /// the result joins the gesture's single step, and the gesture becomes
    /// that action. Returns the action's ID and the change.
    pub fn record_script_action(
        &mut self,
        name: &str,
        edit: ScriptEdit,
    ) -> Result<(u64, Option<Edit>)> {
        let name: Arc<str> = name.into();
        if let Some(gesture) = &mut self.gesture {
            let action = match &gesture.tag {
                Some(tag) => tag.action,
                None => {
                    let action = self.next_action;
                    self.next_action += 1;
                    gesture.tag = Some(Tag {
                        action,
                        name: name.clone(),
                        label: name,
                    });
                    action
                }
            };
            return Ok((action, self.replace_sprite(edit.sprite)?));
        }
        let action = self.next_action;
        self.next_action += 1;
        let mut change: Option<Edit> = None;
        let steps = edit.earlier.into_iter().chain([(edit.label, edit.sprite)]);
        for (label, sprite) in steps {
            self.tag = Some(Tag {
                action,
                name: name.clone(),
                label: label.map_or_else(|| name.clone(), Arc::from),
            });
            let result = self.replace_sprite(sprite);
            self.tag = None;
            if let Some(edit) = result? {
                change = Some(merge_edits(change, edit));
            }
        }
        Ok((action, change))
    }

    /// Undoes every applied step of the scripted action on top of the undo
    /// history. Does nothing when the latest change is not a scripted action.
    pub fn undo_action(&mut self) -> Option<Edit> {
        self.end_gesture();
        let action = self.history.undo_steps().next()?.action()?;
        let mut change = None;
        while self
            .history
            .undo_steps()
            .next()
            .and_then(HistoryStep::action)
            == Some(action)
        {
            let Some(edit) = self.undo() else { break };
            change = Some(merge_edits(change, edit));
        }
        change
    }

    /// Redoes every undone step of the scripted action next in the redo
    /// history. Does nothing when the next change is not a scripted action.
    pub fn redo_action(&mut self) -> Option<Edit> {
        self.end_gesture();
        let action = self.history.redo_steps().next()?.action()?;
        let mut change = None;
        while self
            .history
            .redo_steps()
            .next()
            .and_then(HistoryStep::action)
            == Some(action)
        {
            let Some(edit) = self.redo() else { break };
            change = Some(merge_edits(change, edit));
        }
        change
    }

    /// The scripted action that Undo would reach next, if the latest change
    /// is one.
    pub fn latest_action(&self) -> Option<ActionStatus> {
        let action = self.history.undo_steps().next()?.action()?;
        self.action_status(action)
    }

    /// The scripted action that Redo would reach next, if the next change
    /// is one.
    pub fn next_redo_action(&self) -> Option<ActionStatus> {
        let action = self.history.redo_steps().next()?.action()?;
        self.action_status(action)
    }

    /// Where the scripted action `id` stands, or `None` once none of its
    /// steps are left in the history.
    pub fn action_status(&self, id: u64) -> Option<ActionStatus> {
        let mut name = None;
        let mut count = |steps: &mut dyn Iterator<Item = &HistoryStep>| {
            let mut ahead = 0;
            let mut own = 0;
            let mut top = None;
            for step in steps {
                match &step.tag {
                    Some(tag) if tag.action == id => {
                        if own == 0 && ahead == 0 {
                            top = Some(tag.label.to_string());
                        }
                        name.get_or_insert_with(|| tag.name.to_string());
                        own += 1;
                    }
                    _ if own > 0 => break,
                    _ => ahead += 1,
                }
            }
            (own, top, own > 0 && ahead > 0)
        };
        let (applied, undo_step, undo_blocked) = count(&mut self.history.undo_steps());
        let (undone, redo_step, redo_blocked) = count(&mut self.history.redo_steps());
        Some(ActionStatus {
            id,
            name: name?,
            applied,
            undone,
            undo_step,
            redo_step,
            undo_blocked,
            redo_blocked,
        })
    }

    pub fn paint(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        color: Rgba,
    ) -> Result<Option<Edit>> {
        self.paint_with_tile_mode(frame, layer, points, color, TilePixelMode::default())
    }

    pub fn paint_with_tile_mode(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        color: Rgba,
        tile_mode: TilePixelMode,
    ) -> Result<Option<Edit>> {
        crate::smart_object::refuse_pixels(self.sprite(), layer)?;
        if self.sprite().layer(layer).is_some_and(Layer::is_tilemap) {
            return self.apply(|sprite| {
                let native = sprite.native_color(frame, color)?;
                let mut value = [0; 4];
                value[..native.len()].copy_from_slice(&native);
                let pixels: Vec<_> = points.iter().map(|&point| (point, value)).collect();
                let changed = match tile_mode {
                    TilePixelMode::Manual => {
                        sprite.paint_tile_pixels_manual(frame, layer, &pixels)?
                    }
                    TilePixelMode::Auto => sprite.paint_tile_pixels_auto(frame, layer, &pixels)?,
                    TilePixelMode::Stack => {
                        sprite.paint_tile_pixels_stack(frame, layer, &pixels)?
                    }
                };
                if !changed {
                    return Ok(None);
                }
                Ok(Some(Region::Document))
            });
        }
        self.apply(|sprite| {
            let old_bounds = cel_bounds(sprite, frame, layer);
            if !sprite.paint(frame, layer, points, color)? {
                return Ok(None);
            }
            Ok(Some(paint_region(sprite, frame, layer, points, old_bounds)))
        })
    }

    /// Paints canvas points with an ink. Inside a gesture, `InkSource::Start`
    /// reads the pixels as they were when the gesture began, like
    /// LibreSprite's accumulate and last trace policies.
    pub fn paint_ink(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        ink: &InkPaint,
        source: InkSource,
    ) -> Result<Option<Edit>> {
        self.paint_ink_with_tile_mode(frame, layer, points, ink, source, TilePixelMode::default())
    }

    pub fn paint_ink_with_tile_mode(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        ink: &InkPaint,
        source: InkSource,
        tile_mode: TilePixelMode,
    ) -> Result<Option<Edit>> {
        crate::smart_object::refuse_pixels(self.sprite(), layer)?;
        let reader = match (&self.gesture, source) {
            (Some(gesture), InkSource::Start) => &gesture.before,
            _ => &self.history.sprite,
        };
        let pixels = reader.ink_pixels(frame, layer, points, ink);
        self.commit_ink_pixels(frame, layer, pixels, tile_mode)
    }

    pub fn paint_colored_pixels_with_tile_mode(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), pixelee_core::Rgba)],
        ink: &InkPaint,
        source: InkSource,
        tile_mode: TilePixelMode,
    ) -> Result<Option<Edit>> {
        crate::smart_object::refuse_pixels(self.sprite(), layer)?;
        let reader = match (&self.gesture, source) {
            (Some(gesture), InkSource::Start) => &gesture.before,
            _ => &self.history.sprite,
        };
        let pixels = reader.ink_colored_pixels(frame, layer, pixels, ink);
        self.commit_ink_pixels(frame, layer, pixels, tile_mode)
    }

    fn commit_ink_pixels(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: Vec<((u16, u16), pixelee_core::ink::Pixel)>,
        tile_mode: TilePixelMode,
    ) -> Result<Option<Edit>> {
        if pixels.is_empty() {
            return Ok(None);
        }
        if self.sprite().layer(layer).is_some_and(Layer::is_tilemap) {
            return self.apply(|sprite| {
                let changed = match tile_mode {
                    TilePixelMode::Manual => {
                        sprite.paint_tile_pixels_manual(frame, layer, &pixels)?
                    }
                    TilePixelMode::Auto => sprite.paint_tile_pixels_auto(frame, layer, &pixels)?,
                    TilePixelMode::Stack => {
                        sprite.paint_tile_pixels_stack(frame, layer, &pixels)?
                    }
                };
                if !changed {
                    return Ok(None);
                }
                Ok(Some(Region::Document))
            });
        }
        let points: Vec<_> = pixels.iter().map(|(point, _)| *point).collect();
        self.apply(|sprite| {
            let old_bounds = cel_bounds(sprite, frame, layer);
            if !sprite.paint_native(frame, layer, &pixels)? {
                return Ok(None);
            }
            Ok(Some(paint_region(
                sprite, frame, layer, &points, old_bounds,
            )))
        })
    }

    /// Writes `entry` into the tilemap cells covered by `points` on `layer`.
    pub fn paint_tiles(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        entry: TileEntry,
    ) -> Result<Option<Edit>> {
        self.apply(|sprite| {
            if !sprite.paint_tiles(frame, layer, points, entry)? {
                return Ok(None);
            }
            Ok(Some(tile_paint_region(sprite, frame, layer, points)))
        })
    }

    /// Puts tilemap cells covered by `points` back to their entries when the
    /// open gesture began, so Draw Tiles shape previews can redraw cleanly.
    pub fn restore_tiles(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
    ) -> Result<Option<Edit>> {
        let Some(gesture) = &self.gesture else {
            return Ok(None);
        };
        if !self
            .history
            .sprite
            .layer(layer)
            .is_some_and(Layer::is_tilemap)
        {
            return Ok(None);
        }
        let before_cel = gesture.before.cel(frame, layer).cloned();
        let before_map = gesture.before.tilemap(frame, layer).cloned();
        let mut updates: Vec<(TileEntry, Vec<(u16, u16)>)> = Vec::new();
        let mut changed_points: Vec<(u16, u16)> = Vec::new();
        for &point in points {
            let before = tile_entry_at(&gesture.before, frame, layer, point);
            let current = tile_entry_at(&self.history.sprite, frame, layer, point);
            if before != current {
                changed_points.push(point);
                if let Some((_, group)) = updates.iter_mut().find(|(entry, _)| *entry == before) {
                    group.push(point);
                } else {
                    updates.push((before, vec![point]));
                }
            }
        }
        if updates.is_empty() {
            return Ok(None);
        }
        self.apply(|sprite| {
            let region = tile_paint_region(sprite, frame, layer, &changed_points);
            let mut changed = false;
            for (entry, pts) in &updates {
                changed |= sprite.paint_tiles(frame, layer, pts, *entry)?;
            }
            if before_cel.is_none()
                && sprite
                    .tilemap(frame, layer)
                    .is_some_and(|map| map.tiles().iter().all(|tile| tile.is_empty()))
            {
                changed |= sprite.clear_timeline_cel((frame, layer), None)?;
            } else if let Some(mut cel) = sprite.cel(frame, layer).cloned()
                && let pixelee_core::CelData::Tilemap(mut map) = cel.data.clone()
                && let Some(tileset) = sprite
                    .layer(layer)
                    .and_then(|info| sprite.layer_tileset(info))
            {
                let tw = i32::from(tileset.tile_width());
                let th = i32::from(tileset.tile_height());
                let mut min_x = u16::MAX;
                let mut min_y = u16::MAX;
                let mut max_x = 0u16;
                let mut max_y = 0u16;
                let mut any = false;
                for y in 0..map.height() {
                    for x in 0..map.width() {
                        if !map.get(x, y).is_some_and(TileEntry::is_empty) {
                            min_x = min_x.min(x);
                            min_y = min_y.min(y);
                            max_x = max_x.max(x);
                            max_y = max_y.max(y);
                            any = true;
                        }
                    }
                }
                if let (Some(bcel), Some(bmap)) = (&before_cel, &before_map)
                    && (i32::from(bcel.x) - i32::from(cel.x)).rem_euclid(tw) == 0
                    && (i32::from(bcel.y) - i32::from(cel.y)).rem_euclid(th) == 0
                {
                    let bx0 = (i32::from(bcel.x) - i32::from(cel.x)) / tw;
                    let by0 = (i32::from(bcel.y) - i32::from(cel.y)) / th;
                    let bx1 = bx0 + i32::from(bmap.width()) - 1;
                    let by1 = by0 + i32::from(bmap.height()) - 1;
                    if bx0 >= 0
                        && by0 >= 0
                        && bx1 < i32::from(map.width())
                        && by1 < i32::from(map.height())
                    {
                        min_x = min_x.min(bx0 as u16);
                        min_y = min_y.min(by0 as u16);
                        max_x = max_x.max(bx1 as u16);
                        max_y = max_y.max(by1 as u16);
                        any = true;
                    }
                }
                if any {
                    let new_w = max_x - min_x + 1;
                    let new_h = max_y - min_y + 1;
                    if (min_x, min_y, new_w, new_h) != (0, 0, map.width(), map.height()) {
                        map.crop(min_x, min_y, new_w, new_h)?;
                        cel.x = i16::try_from(i32::from(cel.x) + i32::from(min_x) * tw).map_err(
                            |_| Error::Invalid("tilemap cel position exceeds ASE range"),
                        )?;
                        cel.y = i16::try_from(i32::from(cel.y) + i32::from(min_y) * th).map_err(
                            |_| Error::Invalid("tilemap cel position exceeds ASE range"),
                        )?;
                        cel.data = pixelee_core::CelData::Tilemap(map.clone());
                        sprite.set_cel(frame, layer, cel.clone())?;
                        changed = true;
                    }
                }
                if let (Some(bcel), Some(bmap)) = (&before_cel, &before_map)
                    && (cel.x, cel.y) == (bcel.x, bcel.y)
                    && &map == bmap
                {
                    sprite.set_cel(frame, layer, bcel.clone())?;
                    changed = true;
                }
            }
            Ok(changed.then_some(region))
        })
    }

    /// Puts cel pixels back to their state when the open gesture began, so a
    /// tool can redraw a preview. Only changed points are written, in the
    /// sprite's native format. Does nothing outside a gesture.
    pub fn restore(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
    ) -> Result<Option<Edit>> {
        self.restore_with_tile_mode(frame, layer, points, TilePixelMode::default())
    }

    pub fn restore_with_tile_mode(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        tile_mode: TilePixelMode,
    ) -> Result<Option<Edit>> {
        let Some(gesture) = &self.gesture else {
            return Ok(None);
        };
        if self
            .history
            .sprite
            .layer(layer)
            .is_some_and(Layer::is_tilemap)
        {
            let channels = self.history.sprite.depth.channels();
            let fill = if self.history.sprite.depth == Depth::Indexed {
                [self.history.sprite.transparent, 0, 0, 0]
            } else {
                [0; 4]
            };
            if tile_mode == TilePixelMode::Manual {
                let changes: Vec<_> = points
                    .iter()
                    .filter_map(|&point| {
                        let before = gesture.before.tilemap_pixel(
                            frame,
                            layer,
                            point.0.into(),
                            point.1.into(),
                        )?;
                        let current = self.history.sprite.tilemap_pixel(
                            frame,
                            layer,
                            point.0.into(),
                            point.1.into(),
                        )?;
                        if before == current {
                            return None;
                        }
                        let mut pixel = [0; 4];
                        pixel[..channels].copy_from_slice(before);
                        Some((point, pixel))
                    })
                    .collect();
                if changes.is_empty() {
                    return Ok(None);
                }
                return self.apply(|sprite| {
                    if !sprite.paint_tile_pixels_manual(frame, layer, &changes)? {
                        return Ok(None);
                    }
                    Ok(Some(Region::Document))
                });
            }

            let changes: Vec<_> = points
                .iter()
                .filter_map(|&point| {
                    let before = gesture
                        .before
                        .tilemap_pixel(frame, layer, point.0.into(), point.1.into())
                        .unwrap_or(&fill[..channels]);
                    let current = self
                        .history
                        .sprite
                        .tilemap_pixel(frame, layer, point.0.into(), point.1.into())
                        .unwrap_or(&fill[..channels]);
                    if before == current {
                        return None;
                    }
                    let mut pixel = [0; 4];
                    pixel[..channels].copy_from_slice(before);
                    Some((point, pixel))
                })
                .collect();
            if changes.is_empty() {
                return Ok(None);
            }
            let before_cel_none = gesture.before.cel(frame, layer).is_none();
            let before_tiles_len = gesture
                .before
                .layer(layer)
                .and_then(|info| gesture.before.layer_tileset(info))
                .map_or(1, |ts| ts.tiles().len());
            return self.apply(|sprite| {
                let mut changed = match tile_mode {
                    TilePixelMode::Manual => unreachable!(),
                    TilePixelMode::Auto => sprite.paint_tile_pixels_auto(frame, layer, &changes)?,
                    TilePixelMode::Stack => {
                        let ok = sprite.paint_tile_pixels_stack(frame, layer, &changes)?;
                        if let Some(ts_idx) = sprite
                            .layer(layer)
                            .and_then(|info| sprite.layer_tileset_index(info))
                        {
                            sprite.prune_unused_tiles_from(ts_idx, before_tiles_len)?;
                        }
                        ok
                    }
                };
                if before_cel_none
                    && sprite
                        .tilemap(frame, layer)
                        .is_some_and(|map| map.tiles().iter().all(|tile| tile.is_empty()))
                {
                    changed |= sprite.clear_timeline_cel((frame, layer), None)?;
                    if let Some(ts_idx) = sprite
                        .layer(layer)
                        .and_then(|info| sprite.layer_tileset_index(info))
                    {
                        let min_idx = if tile_mode == TilePixelMode::Auto {
                            1
                        } else {
                            before_tiles_len
                        };
                        changed |= sprite.prune_unused_tiles_from(ts_idx, min_idx)?;
                    }
                }
                if !changed {
                    return Ok(None);
                }
                Ok(Some(Region::Document))
            });
        }
        let current = &self.history.sprite;
        let changes: Vec<_> = points
            .iter()
            .filter_map(|&point| {
                let before = native_pixel(&gesture.before, frame, layer, point);
                (before != native_pixel(current, frame, layer, point)).then_some((point, before))
            })
            .collect();
        if changes.is_empty() {
            return Ok(None);
        }
        let points: Vec<_> = changes.iter().map(|(point, _)| *point).collect();
        self.apply(|sprite| {
            let old_bounds = cel_bounds(sprite, frame, layer);
            let Some(origin) = old_bounds else {
                return Ok(None);
            };
            let Ok(changed) =
                sprite.edit_image::<std::convert::Infallible>(frame, layer, |image| {
                    for ((x, y), pixel) in &changes {
                        let u = u16::try_from(i32::from(*x) - origin.x);
                        let v = u16::try_from(i32::from(*y) - origin.y);
                        if let (Ok(u), Ok(v)) = (u, v) {
                            image.set_pixel(u, v, pixel);
                        }
                    }
                    Ok(())
                });
            if !changed {
                return Ok(None);
            }
            Ok(Some(paint_region(
                sprite, frame, layer, &points, old_bounds,
            )))
        })
    }

    pub fn add_layer(&mut self) -> Result<(LayerId, Edit)> {
        let mut layer = None;
        let edit = self.named("New Layer", |session| {
            session.apply(|sprite| {
                layer = Some(sprite.add_image_layer()?);
                Ok(Some(Region::Document))
            })
        })?;
        Ok((
            layer.expect("adding a layer assigns its ID"),
            edit.expect("adding a layer changes the document"),
        ))
    }

    pub fn add_frame(&mut self) -> Result<(u16, Edit)> {
        let mut index = 0;
        let edit = self.named("New Frame", |session| {
            session.apply(|sprite| {
                index = sprite.append_frame(100)?;
                Ok(Some(Region::Document))
            })
        })?;
        Ok((index, edit.expect("adding a frame changes the document")))
    }

    pub fn set_layer_visible(&mut self, layer: LayerId, visible: bool) -> Result<Option<Edit>> {
        self.named("Layer Visibility", |session| {
            session.apply(|sprite| {
                Ok(sprite
                    .set_layer_visible(layer, visible)?
                    .then_some(Region::Document))
            })
        })
    }

    pub fn show_all_layers(&mut self) -> Result<Option<Edit>> {
        self.named("Show All Layers", |session| {
            session.apply(|sprite| Ok(sprite.show_all_layers().then_some(Region::Document)))
        })
    }

    pub fn scale(&mut self, factor: f64) -> Result<Option<Edit>> {
        let mut scaled = self.sprite().clone();
        scaled.scale(factor)?;
        self.named("Sprite Size", |session| session.replace_sprite(scaled))
    }

    pub fn set_frame_duration(&mut self, frame: u16, duration: u16) -> Result<Option<Edit>> {
        self.named("Frame Duration", |session| {
            session.apply(|sprite| {
                if duration == 0 {
                    return Err(Error::Invalid("frame duration must be at least 1 ms"));
                }
                Ok(sprite
                    .set_frame_duration(frame, duration)?
                    .then_some(Region::Metadata))
            })
        })
    }

    /// Adds a layer that holds `image` at (`x`, `y`) in `frame`.
    pub fn paste(&mut self, frame: u16, image: Image, x: i32, y: i32) -> Result<(LayerId, Edit)> {
        let mut layer = None;
        let edit = self.named("Paste", |session| {
            session.apply(|sprite| {
                if sprite.depth != Depth::Rgba || image.depth() != Depth::Rgba {
                    return Err(Error::Invalid(
                        "Pasting RGBA images is available in RGBA documents.",
                    ));
                }
                if usize::from(frame) >= sprite.frames().len() {
                    return Err(Error::Invalid("missing frame"));
                }
                let mut cel = Cel::image(image);
                let outside = || Error::Invalid("the paste position is outside the canvas range");
                cel.x = i16::try_from(x).map_err(|_| outside())?;
                cel.y = i16::try_from(y).map_err(|_| outside())?;
                let id = sprite.add_image_layer()?;
                sprite.set_cel(frame, id, cel)?;
                layer = Some(id);
                Ok(Some(Region::Document))
            })
        })?;
        Ok((
            layer.expect("pasting assigns a layer ID"),
            edit.expect("pasting changes the document"),
        ))
    }

    /// Replaces the selection without an undo step and without marking the document changed,
    /// like the face mask of a studio panel. The next step starts from it, and undoing an
    /// earlier step drops it. Ignored during a gesture.
    pub fn set_selection_quietly(&mut self, selection: Selection) -> Option<Edit> {
        if self.gesture.is_some() || *self.history.sprite.selection() == selection {
            return None;
        }
        self.history.sprite.set_selection(selection);
        Some(self.advance(Region::Metadata))
    }

    /// Commits a prepared document as one edit.
    pub fn replace_sprite(&mut self, sprite: Sprite) -> Result<Option<Edit>> {
        self.apply(|current| {
            if *current == sprite {
                return Ok(None);
            }
            *current = sprite;
            Ok(Some(Region::Document))
        })
    }

    /// Runs one edit. `edit` must return an error before it changes the sprite,
    /// because inside a gesture there is no per-edit snapshot to roll back to.
    /// Keeping one snapshot per gesture lets subsequent edits reuse writable tiles.
    pub(crate) fn apply(
        &mut self,
        edit: impl FnOnce(&mut Sprite) -> Result<Option<Region>>,
    ) -> Result<Option<Edit>> {
        self.apply_edit(edit, true)
    }

    /// Runs one selection edit. Like LibreSprite's selection commands, it is
    /// an undo step but does not mark the document as changed.
    pub(crate) fn apply_selection(
        &mut self,
        edit: impl FnOnce(&mut Sprite) -> Result<Option<Region>>,
    ) -> Result<Option<Edit>> {
        self.apply_edit(edit, false)
    }

    fn apply_edit(
        &mut self,
        edit: impl FnOnce(&mut Sprite) -> Result<Option<Region>>,
        modifies: bool,
    ) -> Result<Option<Edit>> {
        let before = self.gesture.is_none().then(|| self.history.sprite.clone());
        let region = match edit(&mut self.history.sprite) {
            Ok(Some(region)) => region,
            Ok(None) => return Ok(None),
            Err(error) => {
                if let Some(before) = before {
                    self.history.sprite = before;
                }
                return Err(error);
            }
        };
        let prior_state = self.state_revision;
        let change = self.advance(region);
        if modifies {
            self.state_revision = change.revision;
        }
        match (before, &mut self.gesture) {
            (Some(before), _) => {
                let (tag, label) = (self.tag.clone(), self.label.clone());
                self.record(before, prior_state, region, tag, label);
            }
            (None, Some(gesture)) => {
                gesture.region = Some(
                    gesture
                        .region
                        .map_or(region, |previous| previous.merge(region)),
                );
            }
            (None, None) => unreachable!("an edit without a snapshot runs inside a gesture"),
        }
        Ok(Some(change))
    }

    /// Records one undo step. A scripted step takes its script's label,
    /// others `label`, or `DEFAULT_LABEL` when nothing named them.
    fn record(
        &mut self,
        before: Sprite,
        previous_revision: u64,
        region: Region,
        tag: Option<Tag>,
        label: Option<Arc<str>>,
    ) {
        let label = tag
            .as_ref()
            .map(|tag| tag.label.clone())
            .or(label)
            .unwrap_or_else(|| DEFAULT_LABEL.into());
        let step = HistoryStep {
            region,
            before: previous_revision,
            after: self.state_revision,
            tag,
            label: label.clone(),
        };
        if self.history.record(before, step) {
            self.committed += 1;
            if self.recent.len() == RECENT_LABELS {
                self.recent.pop_front();
            }
            self.recent.push_back(label);
        } else {
            self.state_revision = previous_revision;
        }
    }

    fn advance(&mut self, region: Region) -> Edit {
        self.revision += 1;
        Edit {
            revision: self.revision,
            region,
        }
    }
}

/// Joins two changes into one that reports the later revision.
fn merge_edits(earlier: Option<Edit>, later: Edit) -> Edit {
    match earlier {
        Some(earlier) => Edit {
            revision: later.revision,
            region: earlier.region.merge(later.region),
        },
        None => later,
    }
}

/// A canvas pixel of a cel in the sprite's format; transparent outside the cel.
fn native_pixel(sprite: &Sprite, frame: u16, layer: LayerId, (x, y): (u16, u16)) -> Vec<u8> {
    let inside = sprite
        .cel(frame, layer)
        .zip(sprite.image(frame, layer))
        .and_then(|(cel, image)| {
            let u = u16::try_from(i32::from(x) - i32::from(cel.x)).ok()?;
            let v = u16::try_from(i32::from(y) - i32::from(cel.y)).ok()?;
            image.pixel(u, v)
        });
    match inside {
        Some(pixel) => pixel.to_vec(),
        None if sprite.depth == Depth::Indexed => vec![sprite.transparent],
        None => vec![0; sprite.depth.channels()],
    }
}

pub(crate) fn cel_bounds(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<Rect> {
    let cel = sprite.cel(frame, layer)?;
    let image = sprite.image(frame, layer)?;
    Some(Rect {
        x: cel.x.into(),
        y: cel.y.into(),
        w: image.width(),
        h: image.height(),
    })
}

pub(crate) fn cel_move_bounds(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<Rect> {
    if let Some(bounds) = cel_bounds(sprite, frame, layer) {
        return Some(bounds);
    }
    let cel = sprite.cel(frame, layer)?;
    let tilemap = sprite.tilemap(frame, layer)?;
    let tileset = sprite.layer_tileset(sprite.layer(layer)?)?;
    Some(Rect {
        x: cel.x.into(),
        y: cel.y.into(),
        w: tilemap.width().saturating_mul(tileset.tile_width()),
        h: tilemap.height().saturating_mul(tileset.tile_height()),
    })
}

fn tile_entry_at(sprite: &Sprite, frame: u16, layer: LayerId, point: (u16, u16)) -> TileEntry {
    let Some(layer_info) = sprite.layer(layer).filter(|layer| layer.is_tilemap()) else {
        return TileEntry::EMPTY;
    };
    let Some(tileset) = sprite.layer_tileset(layer_info) else {
        return TileEntry::EMPTY;
    };
    let Some((cel, tilemap)) = sprite.cel(frame, layer).zip(sprite.tilemap(frame, layer)) else {
        return TileEntry::EMPTY;
    };
    let tw = i32::from(tileset.tile_width());
    let th = i32::from(tileset.tile_height());
    let Ok(tx) = u16::try_from((i32::from(point.0) - i32::from(cel.x)).div_euclid(tw)) else {
        return TileEntry::EMPTY;
    };
    let Ok(ty) = u16::try_from((i32::from(point.1) - i32::from(cel.y)).div_euclid(th)) else {
        return TileEntry::EMPTY;
    };
    tilemap.get(tx, ty).unwrap_or(TileEntry::EMPTY)
}

fn tile_paint_region(sprite: &Sprite, frame: u16, layer: LayerId, points: &[(u16, u16)]) -> Region {
    let Some(layer_info) = sprite.layer(layer) else {
        return Region::Document;
    };
    let Some(tileset) = sprite.layer_tileset(layer_info) else {
        return Region::Document;
    };
    let tw = i32::from(tileset.tile_width());
    let th = i32::from(tileset.tile_height());
    let (ox, oy) = sprite.cel(frame, layer).map_or_else(
        || {
            if sprite.grid().is_empty() {
                (0, 0)
            } else {
                (sprite.grid().x(), sprite.grid().y())
            }
        },
        |cel| (i32::from(cel.x), i32::from(cel.y)),
    );
    let mut area: Option<Rect> = None;
    for &(x, y) in points {
        if x < sprite.width && y < sprite.height {
            let tx = (i32::from(x) - ox).div_euclid(tw);
            let ty = (i32::from(y) - oy).div_euclid(th);
            let cell = Rect {
                x: ox + tx * tw,
                y: oy + ty * th,
                w: tileset.tile_width(),
                h: tileset.tile_height(),
            };
            if let Some(clipped) = clip(cell, sprite) {
                area = Some(area.map_or(clipped, |prev| union(prev, clipped)));
            }
        }
    }
    let Some(area) = area else {
        return Region::Document;
    };
    let linked = sprite.tilemap(frame, layer).is_some_and(|map| {
        (usize::from(frame) + 1..sprite.frames().len()).any(|other| {
            sprite
                .tilemap(other as u16, layer)
                .is_some_and(|other_map| std::ptr::eq(other_map, map))
        })
    });
    if linked {
        Region::Document
    } else {
        Region::Frame { frame, area }
    }
}

fn points_bounds(sprite: &Sprite, points: &[(u16, u16)]) -> Rect {
    let inside = points
        .iter()
        .filter(|&&(x, y)| x < sprite.width && y < sprite.height);
    let (mut left, mut top, mut right, mut bottom) = (u16::MAX, u16::MAX, 0, 0);
    for &(x, y) in inside {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    Rect {
        x: left.into(),
        y: top.into(),
        w: right.saturating_sub(left),
        h: bottom.saturating_sub(top),
    }
}

pub(crate) fn paint_region(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
    points: &[(u16, u16)],
    old_bounds: Option<Rect>,
) -> Region {
    let image = sprite
        .image(frame, layer)
        .expect("paint created a pixel cel");
    let new = cel_bounds(sprite, frame, layer).expect("paint created a pixel cel");
    let points = points_bounds(sprite, points);
    let indexed_background = sprite.depth == Depth::Indexed
        && sprite
            .layer(layer)
            .is_some_and(pixelee_core::Layer::background);
    let local_area = if indexed_background && Some(new) != old_bounds {
        new
    } else {
        points
    };
    let mut area = clip(local_area, sprite).unwrap_or(points);

    let mut linked = false;
    for other in usize::from(frame) + 1..sprite.frames().len() {
        if !sprite
            .image(other as u16, layer)
            .is_some_and(|other| std::ptr::eq(other, image))
        {
            continue;
        }
        let cel = sprite
            .cel(other as u16, layer)
            .expect("linked frame has a cel");
        let moved = old_bounds.is_some_and(|old| (old.x, old.y) != (new.x, new.y));
        let affected = if moved {
            // A linked cel keeps its position when the source grows up or left.
            Rect {
                x: cel.x.into(),
                y: cel.y.into(),
                ..new
            }
        } else {
            Rect {
                x: local_area.x + i32::from(cel.x) - new.x,
                y: local_area.y + i32::from(cel.y) - new.y,
                ..local_area
            }
        };
        if let Some(visible) = clip(affected, sprite) {
            area = union(area, visible);
        }
        linked = true;
    }
    if linked {
        Region::AllFrames { area }
    } else {
        Region::Frame { frame, area }
    }
}

pub(crate) fn clip(rect: Rect, sprite: &Sprite) -> Option<Rect> {
    let left = rect.x.max(0);
    let top = rect.y.max(0);
    let right = (rect.x + i32::from(rect.w)).min(i32::from(sprite.width));
    let bottom = (rect.y + i32::from(rect.h)).min(i32::from(sprite.height));
    (left < right && top < bottom).then(|| Rect {
        x: left,
        y: top,
        w: (right - left) as u16,
        h: (bottom - top) as u16,
    })
}

pub(crate) fn union(first: Rect, second: Rect) -> Rect {
    let x = first.x.min(second.x);
    let y = first.y.min(second.y);
    let right = (first.x + i32::from(first.w)).max(second.x + i32::from(second.w));
    let bottom = (first.y + i32::from(first.h)).max(second.y + i32::from(second.h));
    Rect {
        x,
        y,
        w: (right - x) as u16,
        h: (bottom - y) as u16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_core::{CelData, Layer, LayerFlag};

    const RED: Rgba = [255, 0, 0, 255];

    fn session(frames: usize) -> Session {
        let mut sprite = Sprite::from_image(Image::blank(16, 16, Depth::Rgba, 0).unwrap()).unwrap();
        for _ in 1..frames {
            sprite.append_frame(100).unwrap();
        }
        Session::new(Project::new(sprite))
    }

    fn pixel(session: &Session, frame: u16, x: u16, y: u16) -> [u8; 4] {
        let image = session.sprite().render(frame, None, false).unwrap();
        image.pixel(x, y).unwrap().try_into().unwrap()
    }

    #[test]
    fn edits_report_revision_and_region() {
        let mut session = session(1);
        let edit = session
            .paint(
                0,
                session.sprite().layers()[0].id(),
                &[(2, 3), (5, 4), (99, 99)],
                RED,
            )
            .unwrap();
        let area = Rect {
            x: 2,
            y: 3,
            w: 4,
            h: 2,
        };
        assert_eq!(
            edit,
            Some(Edit {
                revision: 1,
                region: Region::Frame { frame: 0, area }
            })
        );
        assert_eq!(
            session.undo().map(|edit| edit.region),
            Some(Region::Frame { frame: 0, area })
        );
        assert_eq!(session.revision(), 2);
    }

    #[test]
    fn a_stroke_is_one_undo_step_and_reuses_its_writable_tile() {
        let mut session = session(1);
        session
            .paint(0, session.sprite().layers()[0].id(), &[(0, 0)], RED)
            .unwrap();
        session.begin_gesture();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        let buffer = session
            .sprite()
            .image(0, session.sprite().layers()[0].id())
            .unwrap()
            .pixel(1, 1)
            .unwrap()
            .as_ptr();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(2, 2)], RED)
            .unwrap();
        assert_eq!(
            session
                .sprite()
                .image(0, session.sprite().layers()[0].id())
                .unwrap()
                .pixel(1, 1)
                .unwrap()
                .as_ptr(),
            buffer
        );
        session.end_gesture();
        assert_eq!(session.revision(), 3);

        assert!(session.undo().is_some());
        assert_eq!(pixel(&session, 0, 0, 0), RED);
        assert_eq!(pixel(&session, 0, 1, 1), [0; 4]);
        assert_eq!(pixel(&session, 0, 2, 2), [0; 4]);
        assert!(session.redo().is_some());
        assert_eq!(pixel(&session, 0, 2, 2), RED);
    }

    #[test]
    fn undo_and_redo_report_the_union_of_gesture_edits() {
        let mut session = session(1);
        session.begin_gesture();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(2, 4)], RED)
            .unwrap();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(5, 7)], RED)
            .unwrap();
        let region = Region::Frame {
            frame: 0,
            area: Rect {
                x: 2,
                y: 4,
                w: 4,
                h: 4,
            },
        };
        assert_eq!(session.undo().unwrap().region, region);
        assert_eq!(session.redo().unwrap().region, region);
    }

    #[test]
    fn linked_cels_at_other_offsets_are_restored_and_their_regions_are_reported() {
        let mut session = session(3);
        session
            .paint(0, session.sprite().layers()[0].id(), &[(0, 0)], RED)
            .unwrap();
        let mut sprite = session.sprite().clone();
        let first = sprite.layers()[0].id();
        let mut link = sprite.cel(0, first).unwrap().clone();
        link.x = 5;
        link.y = 6;
        link.data = CelData::Link(0);
        sprite.set_cel(2, first, link).unwrap();
        session.replace_sprite(sprite).unwrap();

        let region = Region::AllFrames {
            area: Rect {
                x: 1,
                y: 1,
                w: 6,
                h: 7,
            },
        };
        assert_eq!(
            session
                .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
                .unwrap()
                .unwrap()
                .region,
            region
        );
        assert_eq!(pixel(&session, 2, 6, 7), RED);
        assert_eq!(session.undo().unwrap().region, region);
        assert_eq!(pixel(&session, 2, 6, 7), [0; 4]);
        assert_eq!(session.redo().unwrap().region, region);
        assert_eq!(pixel(&session, 2, 6, 7), RED);
    }

    #[test]
    fn saved_revision_follows_undo_redo_and_discarded_history() {
        let mut session = session(1);
        assert!(!session.dirty());
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        assert!(session.dirty());
        session.mark_saved();
        assert!(!session.dirty());

        session
            .paint(0, session.sprite().layers()[0].id(), &[(2, 2)], RED)
            .unwrap();
        assert!(session.dirty());
        let undo = session.undo().unwrap();
        assert!(!session.dirty());
        let redo = session.redo().unwrap();
        assert!(redo.revision > undo.revision);
        assert!(session.dirty());

        session.undo().unwrap();
        assert!(!session.dirty());
        session.undo().unwrap();
        assert!(session.dirty());
        session.redo().unwrap();
        assert!(!session.dirty());

        session.undo().unwrap();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        assert!(session.dirty());
        assert!(session.redo().is_none());
    }

    #[test]
    fn no_op_gestures_and_saving_mid_gesture_preserve_the_saved_state() {
        let mut session = session(1);
        session.begin_gesture();
        session.set_frame_duration(200, 1).unwrap_err();
        assert_eq!(
            session.set_frame_duration(0, 150).unwrap().unwrap().region,
            Region::Metadata
        );
        assert!(session.dirty());
        session.set_frame_duration(0, 100).unwrap();
        session.end_gesture();
        assert!(!session.dirty());
        assert!(session.undo().is_none());

        session.begin_gesture();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        session.mark_saved();
        assert!(!session.dirty());
        session.begin_gesture();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(2, 2)], RED)
            .unwrap();
        assert!(session.dirty());
        session.undo().unwrap();
        assert!(!session.dirty());
    }

    #[test]
    fn failed_and_no_op_edits_preserve_history() {
        let mut session = session(1);
        let mut other = Sprite::blank(2, 2, Depth::Rgba).unwrap();
        let missing = other.add_layer(Layer::image("Unused"), 0).unwrap();
        assert!(session.paint(0, missing, &[(1, 1)], RED).is_err());
        assert!(
            session
                .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], [0; 4])
                .unwrap()
                .is_none()
        );
        assert!(
            session
                .set_layer_visible(session.sprite().layers()[0].id(), true)
                .unwrap()
                .is_none()
        );
        assert!(session.set_frame_duration(0, 0).is_err());
        assert!(session.set_frame_duration(3, 50).is_err());
        assert!(
            session
                .paste(0, Image::blank(2, 2, Depth::Rgba, 9).unwrap(), 0, 40_000)
                .is_err()
        );
        assert_eq!(session.sprite().layers().len(), 1);
        assert_eq!(session.revision(), 0);
        assert!(session.undo().is_none());
    }

    #[test]
    fn a_failed_edit_inside_a_gesture_keeps_the_stroke() {
        let mut session = session(1);
        session.begin_gesture();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        let mut other = Sprite::blank(2, 2, Depth::Rgba).unwrap();
        let missing = other.add_layer(Layer::image("Unused"), 0).unwrap();
        assert!(session.paint(0, missing, &[(2, 2)], RED).is_err());
        session
            .paint(0, session.sprite().layers()[0].id(), &[(3, 3)], RED)
            .unwrap();
        session.end_gesture();
        assert_eq!(pixel(&session, 0, 1, 1), RED);
        assert_eq!(pixel(&session, 0, 3, 3), RED);
        assert!(session.undo().is_some());
        assert_eq!(pixel(&session, 0, 1, 1), [0; 4]);
        assert!(session.undo().is_none());
    }

    #[test]
    fn an_unchanged_gesture_records_nothing() {
        let mut session = session(1);
        session.begin_gesture();
        session.end_gesture();
        assert!(session.undo().is_none());
    }

    #[test]
    fn undo_closes_an_open_gesture_first() {
        let mut session = session(1);
        session.begin_gesture();
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        assert!(session.undo().is_some());
        assert_eq!(pixel(&session, 0, 1, 1), [0; 4]);
        session
            .paint(0, session.sprite().layers()[0].id(), &[(2, 2)], RED)
            .unwrap();
        assert!(session.undo().is_some());
        assert!(session.undo().is_none());
    }

    #[test]
    fn paste_is_one_step_that_redo_restores_with_its_pixels() {
        let mut session = session(1);
        let image = Image::blank(2, 2, Depth::Rgba, 255).unwrap();
        let (layer, _) = session.paste(0, image, 3, 4).unwrap();
        assert_eq!(Some(layer), session.sprite().layer_id_at(1));
        assert_eq!(pixel(&session, 0, 3, 4), [255; 4]);
        assert!(session.undo().is_some());
        assert_eq!(session.sprite().layers().len(), 1);
        assert_eq!(pixel(&session, 0, 3, 4), [0; 4]);
        assert!(session.undo().is_none());
        assert!(session.redo().is_some());
        assert_eq!(session.sprite().layers().len(), 2);
        assert_eq!(pixel(&session, 0, 3, 4), [255; 4]);
    }

    #[test]
    fn paste_needs_an_rgba_document() {
        let sprite = Sprite::blank(8, 8, Depth::Indexed).unwrap();
        let mut session = Session::new(Project::new(sprite));
        let image = Image::blank(2, 2, Depth::Rgba, 1).unwrap();
        assert!(session.paste(0, image, 0, 0).is_err());
        assert_eq!(session.sprite().layers().len(), 1);
    }

    #[test]
    fn a_duration_drag_is_one_undo_step() {
        let mut session = session(1);
        session.begin_gesture();
        for duration in [120, 140, 160] {
            assert!(session.set_frame_duration(0, duration).unwrap().is_some());
        }
        session.end_gesture();
        assert!(session.undo().is_some());
        assert_eq!(session.sprite().frames()[0].duration(), 100);
        assert!(session.undo().is_none());
        assert!(session.redo().is_some());
        assert_eq!(session.sprite().frames()[0].duration(), 160);
    }

    #[test]
    fn restore_puts_back_gesture_pixels_and_keeps_one_undo_step() {
        let mut session = session(1);
        let layer = session.sprite().layers()[0].id();
        session.paint(0, layer, &[(2, 2)], RED).unwrap();
        let blue = [0, 0, 255, 255];
        assert!(
            session.restore(0, layer, &[(2, 2)]).unwrap().is_none(),
            "no gesture"
        );

        session.begin_gesture();
        session
            .paint(0, layer, &[(2, 2), (3, 2), (4, 2)], blue)
            .unwrap();
        let edit = session
            .restore(0, layer, &[(2, 2), (3, 2), (9, 9)])
            .unwrap()
            .unwrap();
        // Only the changed points are restored and reported.
        assert_eq!(
            edit.region,
            Region::Frame {
                frame: 0,
                area: Rect {
                    x: 2,
                    y: 2,
                    w: 2,
                    h: 1
                }
            }
        );
        assert_eq!(pixel(&session, 0, 2, 2), RED);
        assert_eq!(pixel(&session, 0, 3, 2), [0; 4]);
        assert_eq!(pixel(&session, 0, 4, 2), blue);
        assert!(
            session.restore(0, layer, &[(2, 2)]).unwrap().is_none(),
            "already restored"
        );
        session.end_gesture();

        session.undo().unwrap();
        assert_eq!(pixel(&session, 0, 4, 2), [0; 4]);
        assert_eq!(pixel(&session, 0, 2, 2), RED);
        session.redo().unwrap();
        assert_eq!(pixel(&session, 0, 4, 2), blue);
    }

    #[test]
    fn restore_writes_native_indexed_values() {
        let mut sprite = Sprite::blank(4, 1, Depth::Indexed).unwrap();
        let entry = |color| pixelee_core::PaletteEntry { color, name: None };
        // Indices 1 and 2 hold the same color, which painting cannot tell apart.
        sprite.palettes.insert(
            0,
            vec![
                entry([0; 4]),
                entry(RED),
                entry(RED),
                entry([0, 0, 255, 255]),
            ],
        );
        let layer = sprite.layers()[0].id();
        let mut cel =
            Cel::image(Image::from_bytes(4, 1, Depth::Indexed, vec![2, 2, 2, 2]).unwrap());
        cel.x = 0;
        sprite.set_cel(0, layer, cel).unwrap();
        let mut session = Session::new(Project::new(sprite));
        session.begin_gesture();
        session
            .paint(0, layer, &[(1, 0), (2, 0)], [0, 0, 255, 255])
            .unwrap();
        session
            .restore(0, layer, &[(1, 0), (2, 0)])
            .unwrap()
            .unwrap();
        session.end_gesture();
        let image = session.sprite().image(0, layer).unwrap();
        assert_eq!(image.to_bytes(), [2, 2, 2, 2]);
    }

    #[test]
    fn painting_a_linked_cel_reports_every_frame() {
        let mut session = session(3);
        session
            .paint(0, session.sprite().layers()[0].id(), &[(0, 0)], RED)
            .unwrap();
        let mut sprite = session.sprite().clone();
        let first = sprite.layers()[0].id();
        let mut link = sprite.cel(0, first).unwrap().clone();
        link.data = CelData::Link(0);
        sprite.set_cel(2, first, link).unwrap();
        session.replace_sprite(sprite).unwrap();

        let area = Rect {
            x: 1,
            y: 1,
            w: 1,
            h: 1,
        };
        let edit = session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap()
            .unwrap();
        assert_eq!(edit.region, Region::AllFrames { area });
        assert_eq!(pixel(&session, 2, 1, 1), RED);
        let edit = session
            .paint(1, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap()
            .unwrap();
        assert_eq!(edit.region, Region::Frame { frame: 1, area });
    }

    #[test]
    fn growing_an_indexed_background_cel_reports_the_new_bounds() {
        let mut sprite = Sprite::blank(8, 8, Depth::Indexed).unwrap();
        sprite
            .edit_layer(sprite.layers()[0].id(), |layer| {
                layer.set_flag(LayerFlag::Background, true)
            })
            .unwrap();
        sprite.palettes.insert(
            0,
            vec![
                pixelee_core::PaletteEntry {
                    color: [9, 9, 9, 255],
                    name: None,
                },
                pixelee_core::PaletteEntry {
                    color: RED,
                    name: None,
                },
            ],
        );
        let mut session = Session::new(Project::new(sprite));
        session
            .paint(0, session.sprite().layers()[0].id(), &[(1, 1)], RED)
            .unwrap();
        let edit = session
            .paint(0, session.sprite().layers()[0].id(), &[(4, 5)], RED)
            .unwrap()
            .unwrap();
        let area = Rect {
            x: 1,
            y: 1,
            w: 4,
            h: 5,
        };
        assert_eq!(edit.region, Region::Frame { frame: 0, area });
        assert_eq!(pixel(&session, 0, 4, 1), [9, 9, 9, 255]);
    }

    #[test]
    fn script_results_are_one_step_and_identical_results_are_no_ops() {
        let mut session = session(1);
        assert!(
            session
                .replace_sprite(session.sprite().clone())
                .unwrap()
                .is_none()
        );
        let mut sprite = session.sprite().clone();
        sprite.append_frame(100).unwrap();
        assert!(session.replace_sprite(sprite).unwrap().is_some());
        assert!(session.undo().is_some());
        assert_eq!(session.sprite().frames().len(), 1);
    }

    #[test]
    fn session_round_trips_pixly_bytes_with_sidecar() {
        let mut session = session(2);
        let layer = session.sprite().layers()[0].id();
        session.paint(0, layer, &[(2, 3)], RED).unwrap();
        let encoded = session.to_bytes("anim").unwrap();
        let (ext, sheet) = encoded.sidecar.as_ref().unwrap();
        assert_eq!(*ext, "png");
        let reopened =
            Session::from_bytes_with_sidecar("anim", encoded.primary, Some(sheet)).unwrap();
        assert_eq!(reopened.sprite().frames().len(), 2);
        assert_eq!(pixel(&reopened, 0, 2, 3), RED);
    }
}
