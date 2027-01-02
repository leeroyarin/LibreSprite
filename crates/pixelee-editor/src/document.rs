// SPDX-License-Identifier: GPL-2.0-only

use crate::commands::clipboard::{
    Clipboard, ClipboardCels, ClipboardContent, ClipboardImage, PasteTarget,
};
use crate::commands::range::RangeCut;
use crate::commands::select::SelectCommand;
use crate::commands::transform::{
    Flip, Handle, MovingPixels, RotationAlgorithm, Transformation, Turn,
};
use crate::tools::replay::{Pointer, Replay, Step, replays};
use crate::tools::{Sensor, Symmetry};
use crate::{
    Button, Command, Edit, Modifiers, Point, Position, ScriptEdit, Session, TilePixelMode,
    TilemapMode, Tool, ToolContext,
};
use pixelee_codecs::{Project, Result};
use pixelee_core::ink::wrap;
use pixelee_core::{
    Brush, CelRange, CelRef, CelTarget, Depth, Image, Layer, LayerId, Mask, RangeKind, Rect, Rgba,
    Selection, SelectionMode, Sprite, TileEntry, TiledMode,
};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ops::RangeInclusive;

/// The editing state of one open document: its session, the current frame and
/// layer, the selection, and the gesture in progress.
///
/// A tool gesture runs from `press` to `release`, and a continuous control such
/// as a slider runs from `begin_control` to `end_control`. Each is one undo
/// step. Starting another gesture or a discrete edit finishes the open one.
pub struct Document {
    session: Session,
    frame: u16,
    layer: Option<LayerId>,
    modifiers: Modifiers,
    background: Rgba,
    button: Button,
    sensor: Sensor,
    shade: Vec<u8>,
    symmetry: Symmetry,
    tiled: TiledMode,
    view: Option<Rect>,
    rotation: RotationAlgorithm,
    opaque: Option<bool>,
    range: Option<CelRange>,
    /// Whether flips, turns, shifts, lifted pixels and Clear apply to the
    /// whole range or only to the current cel.
    range_transforms: bool,
    move_snap: Option<Rect>,
    pixel_move_snap: Option<Rect>,
    tilemap_mode: TilemapMode,
    tile_pixel_mode: TilePixelMode,
    fg_tile: TileEntry,
    bg_tile: TileEntry,
    gesture: Option<Gesture>,
    last_drawing_point: Option<Position>,
    selected_slices: (u64, Vec<usize>),
}

enum Gesture {
    /// `held` names the tool whose gesture stays open between clicks.
    /// `moving` marks a Move drag, which is cancelled rather than recorded
    /// if it ends any way other than a release. `stroke` records a paint
    /// gesture over the range, which is cancelled the same way.
    Tool {
        last: Position,
        held: Option<&'static str>,
        moving: bool,
        stroke: Option<Box<Replay>>,
    },
    /// A cancelled Move drag; pointer input is ignored until the release.
    Cancelled,
    Control,
    /// Selected pixels float above their layer until they are dropped.
    Pixels(Box<MovingPixels>),
}

/// What the frontend needs to show after input.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Feedback {
    pub edits: Vec<Edit>,
    pub picked: Option<Rgba>,
}

impl Document {
    pub fn new(project: Project) -> Self {
        let layer = first_layer(&project.sprite);
        Self {
            session: Session::new(project),
            frame: 0,
            layer,
            modifiers: Modifiers::default(),
            background: [0, 0, 0, 255],
            button: Button::Primary,
            sensor: Sensor::default(),
            shade: Vec::new(),
            symmetry: Symmetry::default(),
            tiled: TiledMode::default(),
            view: None,
            rotation: RotationAlgorithm::default(),
            opaque: None,
            range: None,
            range_transforms: true,
            move_snap: None,
            pixel_move_snap: None,
            tilemap_mode: TilemapMode::default(),
            tile_pixel_mode: TilePixelMode::default(),
            fg_tile: TileEntry::new(1, false, false, false),
            bg_tile: TileEntry::EMPTY,
            gesture: None,
            last_drawing_point: None,
            selected_slices: (0, Vec::new()),
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// For saving and other operations that do not change the cursor.
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn sprite(&self) -> &Sprite {
        self.session.sprite()
    }

    pub fn frame(&self) -> u16 {
        self.frame
    }

    pub fn layer(&self) -> Option<LayerId> {
        self.layer
    }

    /// Slice indices selected for the current document revision.
    pub fn selected_slices(&self) -> &[usize] {
        let (revision, indices) = &self.selected_slices;
        if *revision == self.session.revision() {
            indices
        } else {
            &[]
        }
    }

    pub fn selected_slice_bounds(&self) -> Option<pixelee_core::SliceBounds> {
        crate::commands::slice::group_bounds(self.sprite(), self.frame(), self.selected_slices())
    }

    pub(crate) fn set_selected_slices(&mut self, indices: Vec<usize>) {
        self.selected_slices = (self.session.revision(), indices);
    }

    /// The bounds of the shown pixel selection.
    pub fn selection(&self) -> Option<Rect> {
        self.mask().and_then(Mask::bounds)
    }

    /// The shown selection, which limits painting.
    pub fn mask(&self) -> Option<&Mask> {
        self.sprite().selection().active()
    }

    /// Ignored during a Move drag or a range paint stroke, like the other
    /// site changes.
    pub fn set_frame(&mut self, frame: u16) {
        if self.holds_site() {
            return;
        }
        self.finish();
        self.frame = frame.min(last_index(self.sprite().frames().len()));
    }

    /// Ignored during a Move drag or a range paint stroke.
    pub fn set_layer(&mut self, layer: LayerId) {
        if self.holds_site() {
            return;
        }
        self.finish();
        self.layer = self
            .sprite()
            .layer(layer)
            .map(Layer::id)
            .or_else(|| first_layer(self.sprite()));
    }

    /// Finds the foremost visible image cel under a Move press, using LibreSprite's
    /// alpha threshold. Multi-cel and layer or frame ranges retain their targets.
    pub fn move_layer_at(&self, at: Point) -> Option<LayerId> {
        if self.holds_site()
            || self.range.as_ref().is_some_and(|range| {
                range.kind() != RangeKind::Cels
                    || range.selected_layers().len() != 1
                    || range.selected_frames().len() != 1
            })
        {
            return None;
        }

        let sprite = self.sprite();
        sprite.layer_states().into_iter().rev().find_map(|state| {
            if !state.visible {
                return None;
            }
            let id = state.layer.id();
            let cel = sprite.cel(self.frame, id)?;
            let image = sprite.image(self.frame, id)?;
            let x = u16::try_from(i32::from(at.0) - i32::from(cel.x)).ok()?;
            let y = u16::try_from(i32::from(at.1) - i32::from(cel.y)).ok()?;
            let pixel = image.pixel(x, y)?;
            let opaque = match image.depth() {
                Depth::Rgba => pixel[3] >= 128,
                Depth::Grayscale => pixel[1] >= 128,
                Depth::Indexed => pixel[0] != sprite.transparent,
            };
            opaque.then_some(id)
        })
    }

    /// Selects a rectangle, or deselects. Each change is an undo step.
    pub fn set_selection(&mut self, selection: Option<Rect>) {
        let command = match selection {
            Some(area) => SelectCommand::Set(Mask::from_rect(area)),
            None => SelectCommand::Deselect,
        };
        self.select(command)
            .expect("setting or hiding a mask cannot fail");
    }

    /// Replaces the selection without an undo step, as a studio panel does with its face mask.
    /// Ignored while a gesture is open.
    pub fn set_selection_quietly(&mut self, selection: Selection) -> Option<Edit> {
        if self.gesture_open() {
            return None;
        }
        self.session.set_selection_quietly(selection)
    }

    /// Runs a selection command as its own undo step.
    pub fn select(&mut self, command: SelectCommand) -> Result<Option<Edit>> {
        self.finish();
        self.session.select(command)
    }

    /// Selects the pixels of the current cel within `tolerance` of `color`.
    pub fn select_by_color(&mut self, color: Rgba, tolerance: u8) -> Result<Option<Edit>> {
        self.select_by_color_with(color, tolerance, SelectionMode::Replace)
    }

    /// Like [`Document::select_by_color`], combining the pixels with the
    /// shown selection by `mode`.
    pub fn select_by_color_with(
        &mut self,
        color: Rgba,
        tolerance: u8,
        mode: SelectionMode,
    ) -> Result<Option<Edit>> {
        let Some(layer) = self.layer else {
            return Ok(None);
        };
        self.select(SelectCommand::ByColor {
            frame: self.frame,
            layer,
            color,
            tolerance,
            mode,
        })
    }

    /// Shows the mask from an MSK file, like LibreSprite's load mask command.
    pub fn load_mask(&mut self, bytes: &[u8]) -> Result<Option<Edit>> {
        let mask = pixelee_codecs::msk::decode_msk(bytes)?;
        self.select(SelectCommand::Set(mask))
    }

    /// The shown selection as an MSK file, like LibreSprite's save mask command.
    pub fn save_mask(&self) -> Result<Vec<u8>> {
        match self.mask() {
            Some(mask) => pixelee_codecs::msk::encode_msk(mask),
            None => Err(pixelee_codecs::Error::Invalid(
                "there is no selection to save",
            )),
        }
    }

    /// Selects the rectangle around the current cel's content.
    pub fn select_content(&mut self) -> Result<Option<Edit>> {
        let Some(layer) = self.layer else {
            return Ok(None);
        };
        self.select(SelectCommand::Content {
            frame: self.frame,
            layer,
        })
    }

    /// The keys that tools see from now on.
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    /// The background color that tools see from now on. LibreSprite starts
    /// with black.
    pub fn set_background_color(&mut self, color: Rgba) {
        self.background = color;
    }

    /// The background color tools see.
    pub fn background_color(&self) -> Rgba {
        self.background
    }

    /// The pointer button of the following gestures.
    pub fn set_button(&mut self, button: Button) {
        self.button = button;
    }

    /// The pen pressure and pointer velocity of the next pointer events.
    pub fn set_sensor(&mut self, sensor: Sensor) {
        self.sensor = sensor;
    }

    pub fn sensor(&self) -> Sensor {
        self.sensor
    }

    /// The palette indices that the shading ink steps through.
    pub fn set_shade(&mut self, shade: Vec<u8>) {
        self.shade = shade;
    }

    pub fn symmetry(&self) -> Symmetry {
        self.symmetry
    }

    /// The symmetry that painting tools use from the next press.
    pub fn set_symmetry(&mut self, symmetry: Symmetry) {
        self.symmetry = symmetry;
    }

    pub fn tiled_mode(&self) -> TiledMode {
        self.tiled
    }

    /// In tiled mode painting wraps at the canvas edges, and pointer
    /// positions may be given within the canvas: a move across an edge
    /// continues the stroke past it instead of jumping back.
    pub fn set_tiled_mode(&mut self, tiled: TiledMode) {
        self.tiled = tiled;
    }

    /// The tool position of a pointer position. In tiled mode a gesture
    /// takes the shortest way to the pointer, so strokes cross the edges.
    fn position(&self, at: Point) -> Position {
        let at = (i32::from(at.0), i32::from(at.1));
        let Some(Gesture::Tool { last, .. }) = self.gesture else {
            return at;
        };
        let sprite = self.sprite();
        let unwrap = |value: i32, last: i32, size: u16, tiled: bool| {
            let size = i32::from(size);
            if !tiled || size == 0 {
                return value;
            }
            let mut step = wrap(value - last, size);
            if step > size / 2 {
                step -= size;
            }
            last + step
        };
        (
            unwrap(at.0, last.0, sprite.width, self.tiled.x),
            unwrap(at.1, last.1, sprite.height, self.tiled.y),
        )
    }

    pub fn press(&mut self, tool: &mut dyn Tool, at: Point, color: Rgba) -> Result<Feedback> {
        self.press_with_render(tool, at, color, None)
    }

    fn press_with_render(
        &mut self,
        tool: &mut dyn Tool,
        at: Point,
        color: Rgba,
        rendered: Option<&Image>,
    ) -> Result<Feedback> {
        let continues = matches!(
            self.gesture,
            Some(Gesture::Tool { held: Some(id), .. }) if id == tool.id()
        );
        let cursor = at;
        let at = if continues {
            self.position(at)
        } else {
            (i32::from(at.0), i32::from(at.1))
        };
        if !continues && self.presses_pixels(tool, at) {
            return self.catch_pixels(at, Handle::Move);
        }
        let stroke = if continues {
            self.take_stroke()
        } else {
            self.finish();
            let stroke = self.start_stroke(tool)?;
            if tool.edits() {
                self.session.begin_gesture();
                self.session.label_gesture(tool.label());
            }
            stroke
        };
        let start =
            if !continues && self.modifiers.straight_line && tool.can_start_from_last_point() {
                self.last_drawing_point.unwrap_or(at)
            } else {
                at
            };
        self.gesture = Some(Gesture::Tool {
            last: start,
            held: None,
            moving: false,
            stroke,
        });
        self.record(Pointer::Press { continues }, start, color);
        let mut context = self.context(color, rendered);
        context.continues = continues;
        let commands = tool.press(&context, start);
        let mut feedback = self.run(commands)?;
        if start != at {
            let next = self.drag_with_render(tool, cursor, color, rendered)?;
            feedback.edits.extend(next.edits);
            feedback.picked = next.picked.or(feedback.picked);
        }
        Ok(feedback)
    }

    /// Continues the tool gesture, or starts one if none is open.
    pub fn drag(&mut self, tool: &mut dyn Tool, at: Point, color: Rgba) -> Result<Feedback> {
        self.drag_with_render(tool, at, color, None)
    }

    /// Continues a pointer gesture with an optional up-to-date render of the current frame.
    pub fn drag_with_render(
        &mut self,
        tool: &mut dyn Tool,
        at: Point,
        color: Rgba,
        rendered: Option<&Image>,
    ) -> Result<Feedback> {
        if matches!(&self.gesture, Some(Gesture::Pixels(moving)) if moving.dragging()) {
            return self.drag_pixels((i32::from(at.0), i32::from(at.1)));
        }
        if matches!(self.gesture, Some(Gesture::Cancelled)) {
            return Ok(Feedback::default());
        }
        if !matches!(self.gesture, Some(Gesture::Tool { .. })) {
            return self.press_with_render(tool, at, color, rendered);
        }
        let at = self.position(at);
        if let Some(Gesture::Tool { last, .. }) = &mut self.gesture {
            *last = at;
        }
        self.record(Pointer::Drag, at, color);
        let commands = tool.drag(&self.context(color, rendered), at);
        self.run(commands)
    }

    /// Passes a pointer move without a pressed button to a tool whose
    /// gesture is open between clicks, such as the curve and polygon tools.
    pub fn hover(&mut self, tool: &mut dyn Tool, at: Point, color: Rgba) -> Result<Feedback> {
        let at = self.position(at);
        match &mut self.gesture {
            Some(Gesture::Tool {
                last,
                held: Some(id),
                ..
            }) if *id == tool.id() => *last = at,
            _ => return Ok(Feedback::default()),
        }
        self.record(Pointer::Drag, at, color);
        let commands = tool.drag(&self.context(color, None), at);
        self.run(commands)
    }

    /// Ends the tool gesture at the last pointer position. A paint gesture
    /// over the range then runs again on the range's other cels.
    pub fn release(&mut self, tool: &mut dyn Tool, color: Rgba) -> Result<Feedback> {
        if matches!(self.gesture, Some(Gesture::Pixels(_))) {
            return self.release_pixels();
        }
        if matches!(self.gesture, Some(Gesture::Cancelled)) {
            self.gesture = None;
            return Ok(Feedback::default());
        }
        let Some(Gesture::Tool {
            last,
            held: None,
            moving,
            ..
        }) = self.gesture
        else {
            return Ok(Feedback::default());
        };
        self.record(Pointer::Release, last, color);
        let commands = tool.release(&self.context(color, None), last);
        let mut result = self.run(commands);
        if tool.holds_gesture() && result.is_ok() {
            let stroke = self.take_stroke();
            self.gesture = Some(Gesture::Tool {
                last,
                held: Some(tool.id()),
                moving: false,
                stroke,
            });
        } else {
            if let Ok(feedback) = &mut result {
                match self.replay(tool) {
                    Ok(edits) => feedback.edits.extend(edits),
                    Err(error) => result = Err(error),
                }
            }
            self.commit();
        }
        if result.is_ok() && tool.edits() && !tool.shows_slices() && !moving {
            self.last_drawing_point = Some(last);
        }
        result
    }

    /// The recording of a paint gesture of `tool` over the range, which
    /// paints the range's primary pixel target live.
    fn start_stroke(&self, tool: &dyn Tool) -> Result<Option<Box<Replay>>> {
        let Some(range) = self.range.as_ref().filter(|_| replays(tool)) else {
            return Ok(None);
        };
        let primary = range
            .primary(self.sprite(), self.layer, self.frame, CelTarget::Pixels)
            .ok_or(pixelee_codecs::Error::Invalid(
                "All selected layers are locked",
            ))?;
        Ok(Some(Box::new(Replay::new(primary))))
    }

    fn take_stroke(&mut self) -> Option<Box<Replay>> {
        match &mut self.gesture {
            Some(Gesture::Tool { stroke, .. }) => stroke.take(),
            _ => None,
        }
    }

    fn record(&mut self, pointer: Pointer, at: Position, color: Rgba) {
        let (modifiers, sensor) = (self.modifiers, self.sensor);
        if let Some(Gesture::Tool {
            stroke: Some(stroke),
            ..
        }) = &mut self.gesture
        {
            stroke.record(Step {
                pointer,
                at,
                color,
                modifiers,
                sensor,
            });
        }
    }

    /// The cel a range paint gesture paints live.
    fn primary(&self) -> Option<CelRef> {
        match &self.gesture {
            Some(Gesture::Tool {
                stroke: Some(stroke),
                ..
            }) => Some(stroke.primary()),
            _ => None,
        }
    }

    /// Runs the recorded steps of a range paint gesture through `tool` on
    /// every other pixel target of the range. Each cel reads its own pixels,
    /// and its frame as composited when the gesture began.
    fn replay(&mut self, tool: &mut dyn Tool) -> Result<Vec<Edit>> {
        let (Some(stroke), Some(range)) = (self.take_stroke(), self.range.as_ref()) else {
            return Ok(Vec::new());
        };
        let targets = stroke.targets(self.sprite(), range);
        let steps = stroke.steps(tool.traces_last());
        let mut frames = BTreeMap::new();
        for target in &targets {
            if let Entry::Vacant(entry) = frames.entry(target.frame) {
                let start = self.session.gesture_start();
                entry.insert(start.render(target.frame, None, false)?);
            }
        }
        let mut edits = Vec::new();
        for target in targets {
            for step in &steps {
                let commands = {
                    let mut context = self.context(step.color, None);
                    context.frame = target.frame;
                    context.layer = Some(target.layer);
                    context.rendered = frames.get(&target.frame);
                    context.modifiers = step.modifiers;
                    context.sensor = step.sensor;
                    match step.pointer {
                        Pointer::Press { continues } => {
                            context.continues = continues;
                            tool.press(&context, step.at)
                        }
                        Pointer::Drag => tool.drag(&context, step.at),
                        Pointer::Release => tool.release(&context, step.at),
                    }
                };
                edits.extend(self.run_on(commands, Some(target))?.edits);
            }
        }
        Ok(edits)
    }

    /// Whether a Move drag is in progress. Frame and layer changes are
    /// ignored meanwhile, and the frontend should not run other commands or
    /// cycle tools; zoom and scroll stay free.
    pub fn moving_cels(&self) -> bool {
        matches!(self.gesture, Some(Gesture::Tool { moving: true, .. }))
    }

    /// Whether a Move drag or a range paint stroke is under the pointer.
    fn holds_site(&self) -> bool {
        matches!(
            self.gesture,
            Some(Gesture::Tool { moving: true, .. })
                | Some(Gesture::Tool {
                    stroke: Some(_),
                    held: None,
                    ..
                })
        )
    }

    /// Cancels a Move drag or a paint gesture over the range, like Esc: the
    /// cels and the selection go back to where they were at the press,
    /// nothing is recorded, and pointer input is ignored until the release.
    /// Returns the area to redraw.
    pub fn cancel(&mut self) -> Option<Edit> {
        if !self.moving_cels() && self.primary().is_none() {
            return None;
        }
        self.gesture = Some(Gesture::Cancelled);
        self.session.cancel_gesture()
    }

    /// The routed Timeline range (see `CelRange::routed`) that multi-cel
    /// tools work on. Ignored during a Move drag or a range paint stroke.
    pub fn set_range(&mut self, range: Option<CelRange>) {
        if !self.holds_site() {
            self.range = range.filter(|range| !range.is_empty());
        }
    }

    pub fn range(&self) -> Option<&CelRange> {
        self.range.as_ref()
    }

    /// Whether flips, turns, shifts, lifted pixels (moved, scaled or
    /// rotated) and Clear apply to every cel of the range, as they do by
    /// default. When off they change only the current cel. Move-tool cel
    /// moves and range paint strokes always use the range.
    pub fn set_range_transforms(&mut self, enabled: bool) {
        self.range_transforms = enabled;
    }

    pub fn range_transforms(&self) -> bool {
        self.range_transforms
    }

    /// Clears the selected pixels, like LibreSprite's Clear (Delete).
    /// Floating pixels are dropped. Otherwise every pixel target of the
    /// range, or the current cel, loses its selected pixels, or its whole
    /// cel without a shown selection, as one undo step; a shown selection
    /// is then hidden. `locked_layers` reports range cels left alone.
    pub fn clear(&mut self) -> Result<RangeCut> {
        if let Some(Gesture::Pixels(moving)) = &self.gesture {
            let edit = moving.discard(&mut self.session)?;
            self.finish();
            return Ok(RangeCut {
                edit,
                locked_layers: false,
            });
        }
        self.finish();
        let range = match self.range.as_ref().filter(|_| self.range_transforms) {
            Some(range) => range.clone(),
            None => match self.layer {
                Some(layer) if self.sprite().layer(layer).is_some_and(|l| !l.is_group()) => {
                    CelRange::of_cels([layer], [self.frame])
                }
                _ => {
                    return Ok(RangeCut {
                        edit: None,
                        locked_layers: false,
                    });
                }
            },
        };
        self.session.clear_range(&range, self.background)
    }

    /// The grid a range move snaps to on release; see `move_snap`.
    pub fn set_move_snap(&mut self, grid: Option<Rect>) {
        self.move_snap = grid;
    }

    /// Sets the grid for the current floating-pixel move.
    pub fn set_pixel_move_snap(&mut self, grid: Option<Rect>) {
        self.pixel_move_snap = grid.filter(|grid| grid.w > 0 && grid.h > 0);
    }

    pub fn tilemap_mode(&self) -> TilemapMode {
        self.tilemap_mode
    }

    pub fn set_tilemap_mode(&mut self, mode: TilemapMode) {
        self.tilemap_mode = mode;
    }

    pub fn tile_pixel_mode(&self) -> TilePixelMode {
        self.tile_pixel_mode
    }

    pub fn set_tile_pixel_mode(&mut self, mode: TilePixelMode) {
        self.tile_pixel_mode = mode;
    }

    pub fn foreground_tile(&self) -> TileEntry {
        self.fg_tile
    }

    pub fn set_foreground_tile(&mut self, tile: TileEntry) {
        self.fg_tile = tile;
    }

    pub fn background_tile(&self) -> TileEntry {
        self.bg_tile
    }

    pub fn set_background_tile(&mut self, tile: TileEntry) {
        self.bg_tile = tile;
    }

    pub fn in_tool_gesture(&self) -> bool {
        matches!(self.gesture, Some(Gesture::Tool { .. }))
    }

    /// Whether any gesture is open: a stroke, a Move drag, floating pixels
    /// or a control drag. Background work that would end it waits.
    pub fn gesture_open(&self) -> bool {
        self.gesture.is_some()
    }

    /// Starts grouping continuous control changes into one undo step.
    pub fn begin_control(&mut self) {
        if !matches!(self.gesture, Some(Gesture::Control)) {
            self.finish();
            self.session.begin_gesture();
            self.gesture = Some(Gesture::Control);
        }
    }

    /// Records the control gesture, if one is open.
    pub fn end_control(&mut self) {
        if matches!(self.gesture, Some(Gesture::Control)) {
            self.finish();
        }
    }

    /// Records any open gesture as one undo step. A Move drag or a range
    /// paint gesture that has not been released is cancelled instead.
    pub fn finish(&mut self) {
        self.cancel();
        self.commit();
    }

    fn commit(&mut self) {
        self.gesture = None;
        self.session.end_gesture();
    }

    /// During a Move drag or a range paint gesture this cancels it and
    /// leaves history alone.
    pub fn undo(&mut self) -> Option<Edit> {
        if self.moving_cels() || self.primary().is_some() {
            return self.cancel();
        }
        self.finish();
        let edit = self.session.undo();
        if edit.is_some() {
            self.clamp_cursor();
        }
        edit
    }

    /// During a Move drag or a range paint gesture this cancels it and
    /// leaves history alone.
    pub fn redo(&mut self) -> Option<Edit> {
        if self.moving_cels() || self.primary().is_some() {
            return self.cancel();
        }
        self.finish();
        let edit = self.session.redo();
        if edit.is_some() {
            self.clamp_cursor();
        }
        edit
    }

    /// Undoes the whole scripted action on top of the undo history, or what
    /// is left of it after partial undo. Does nothing when the latest change
    /// is not a scripted action. During a Move drag or a range paint gesture
    /// this cancels it and leaves history alone.
    pub fn undo_action(&mut self) -> Option<Edit> {
        if self.moving_cels() || self.primary().is_some() {
            return self.cancel();
        }
        self.finish();
        let edit = self.session.undo_action();
        if edit.is_some() {
            self.clamp_cursor();
        }
        edit
    }

    /// Redoes the undone steps of the scripted action next in the redo
    /// history. Does nothing when the next change is not a scripted action.
    pub fn redo_action(&mut self) -> Option<Edit> {
        if self.moving_cels() || self.primary().is_some() {
            return self.cancel();
        }
        self.finish();
        let edit = self.session.redo_action();
        if edit.is_some() {
            self.clamp_cursor();
        }
        edit
    }

    /// Records a script result as one scripted action named `name`, one
    /// undo step per step the script marked. During a control gesture, such
    /// as dragging a script dialog's slider, the result joins that gesture's
    /// single step. Returns the action's ID and the change.
    pub fn record_script_action(
        &mut self,
        name: &str,
        edit: ScriptEdit,
    ) -> Result<(u64, Option<Edit>)> {
        if !matches!(self.gesture, Some(Gesture::Control)) {
            self.finish();
        }
        let (action, change) = self.session.record_script_action(name, edit)?;
        if change.is_some() {
            self.clamp_cursor();
        }
        Ok((action, change))
    }

    /// Runs a layer command and keeps the cursor on a surviving layer.
    pub fn edit_layer(
        &mut self,
        command: crate::commands::layer::LayerCommand,
    ) -> Result<Option<Edit>> {
        self.finish();
        let label = layer_label(&command);
        let (edit, selected) = self
            .session
            .named(label, |session| session.edit_layer(command))?;
        if let Some(layer) = selected {
            self.layer = Some(layer);
        } else if self
            .layer
            .is_some_and(|layer| self.sprite().layer(layer).is_none())
        {
            self.layer = first_layer(self.sprite());
        }
        Ok(edit)
    }

    pub fn add_layer(&mut self) -> Result<Edit> {
        self.finish();
        let (layer, edit) = self.session.add_layer()?;
        self.layer = Some(layer);
        Ok(edit)
    }

    pub fn edit_frame(
        &mut self,
        command: crate::commands::frame::FrameCommand,
    ) -> Result<Option<Edit>> {
        self.finish();
        let label = frame_label(&command);
        let (edit, selected) = self
            .session
            .named(label, |session| session.edit_frame(command))?;
        if let Some(frame) = selected {
            self.set_frame(frame);
        }
        Ok(edit)
    }

    /// Moves the cursor without changing history.
    pub fn go_to_frame(&mut self, destination: crate::commands::frame::FrameDestination) {
        use crate::commands::frame::FrameDestination::*;
        let last = last_index(self.sprite().frames().len());
        let tag_bounds = || {
            let tags = self.sprite().tags();
            tags.iter()
                .filter(|tag| tag.from() <= self.frame && self.frame <= tag.to())
                .min_by_key(|tag| tag.to() - tag.from())
                .or_else(|| tags.iter().find(|tag| tag.name() == "Loop"))
                .map_or((0, last), |tag| (tag.from(), tag.to()))
        };
        let next = match destination {
            Number(frame) => frame,
            First => 0,
            Previous => self.frame.checked_sub(1).unwrap_or(last),
            Next => {
                if self.frame >= last {
                    0
                } else {
                    self.frame + 1
                }
            }
            Last => last,
            PreviousInTag => {
                let (from, to) = tag_bounds();
                if self.frame <= from || self.frame > to {
                    to
                } else {
                    self.frame - 1
                }
            }
            NextInTag => {
                let (from, to) = tag_bounds();
                if self.frame < from || self.frame >= to {
                    from
                } else {
                    self.frame + 1
                }
            }
        };
        self.set_frame(next);
    }

    pub fn add_frame(&mut self) -> Result<Edit> {
        self.finish();
        let (frame, edit) = self.session.add_frame()?;
        self.frame = frame;
        Ok(edit)
    }

    pub fn set_layer_visible(&mut self, layer: LayerId, visible: bool) -> Result<Option<Edit>> {
        self.finish();
        self.session.set_layer_visible(layer, visible)
    }

    /// Sets the current frame's duration. Inside a control gesture the changes
    /// share one undo step.
    pub fn set_frame_duration(&mut self, duration: u16) -> Result<Option<Edit>> {
        if !matches!(self.gesture, Some(Gesture::Control)) {
            self.finish();
        }
        self.session.set_frame_duration(self.frame, duration)
    }

    /// The current frame as shown, cropped to the selection. Pixels outside
    /// the selection are transparent.
    pub fn copy(&self) -> Result<Image> {
        let image = self.sprite().render(self.frame, None, false)?;
        let Some(mask) = self.mask() else {
            return Ok(image);
        };
        let area = mask.bounds().expect("a shown mask has pixels");
        let mut image = image.crop(area, 0)?;
        for v in 0..image.height() {
            for u in 0..image.width() {
                if !mask.contains(area.x + i32::from(u), area.y + i32::from(v)) {
                    image.set_pixel(u, v, &[0; 4]);
                }
            }
        }
        Ok(image)
    }

    /// Pastes `image` on a new layer at the selection's corner and selects that layer.
    pub fn paste(&mut self, image: Image) -> Result<Edit> {
        self.finish();
        let (x, y) = self.selection().map_or((0, 0), |area| (area.x, area.y));
        let (layer, edit) = self.session.paste(self.frame, image, x, y)?;
        self.layer = Some(layer);
        Ok(edit)
    }

    /// The part of the canvas that the frontend shows, which places pasted
    /// images. `None`, the default, is the whole canvas.
    pub fn set_view(&mut self, view: Option<Rect>) {
        self.view = view;
    }

    /// Copies the selected pixels of the current cel, like LibreSprite's
    /// copy. Returns `false` and leaves the clipboard alone when the
    /// selection is hidden or the current layer is not a shown image layer
    /// with a cel.
    pub fn copy_to(&self, clipboard: &mut dyn Clipboard) -> Result<bool> {
        self.copy_image_to(clipboard, false)
    }

    /// Copies the selected pixels of the frame as shown, like LibreSprite's
    /// copy merged. Returns `false` when the selection is hidden.
    pub fn copy_merged_to(&self, clipboard: &mut dyn Clipboard) -> Result<bool> {
        self.copy_image_to(clipboard, true)
    }

    fn copy_image_to(&self, clipboard: &mut dyn Clipboard, merged: bool) -> Result<bool> {
        if let (false, Some(Gesture::Pixels(moving))) = (merged, &self.gesture) {
            let Some(image) = moving.dragged_copy(self.sprite())? else {
                return Ok(false);
            };
            clipboard.set(ClipboardContent::Image(image));
            return Ok(true);
        }
        let copied = ClipboardImage::copy(self.sprite(), self.frame, self.layer, merged)?;
        Ok(copied
            .map(|image| clipboard.set(ClipboardContent::Image(image)))
            .is_some())
    }

    /// Copies the selected pixels of the current cel, clears them and
    /// deselects, as one undo step. Background layers are cleared to the
    /// background color. Returns `None` and leaves the clipboard alone when
    /// the layer cannot be cut.
    pub fn cut_to(&mut self, clipboard: &mut dyn Clipboard) -> Result<Option<Edit>> {
        if let Some(Gesture::Pixels(moving)) = &self.gesture {
            // Like MovingPixelsState: copy the floating pixels and drop
            // nothing, as one undo step with the lift.
            let copied = moving.dragged_copy(self.sprite())?;
            let edit = moving.discard(&mut self.session)?;
            if let Some(image) = copied {
                clipboard.set(ClipboardContent::Image(image));
            }
            self.finish();
            return Ok(edit);
        }
        self.finish();
        let Some(layer) = self.layer else {
            return Ok(None);
        };
        let Some((image, edit)) = self.session.cut(self.frame, layer, self.background)? else {
            return Ok(None);
        };
        clipboard.set(ClipboardContent::Image(image));
        Ok(Some(edit))
    }

    /// Fills the shown selection on the current cel with `color`; see
    /// [`Session::paint_selection`].
    pub fn fill_selection(&mut self, color: Rgba) -> Result<Option<Edit>> {
        self.paint_selection(color, None)
    }

    /// Strokes the edge of the shown selection on the current cel with
    /// `brush`.
    pub fn stroke_selection(&mut self, color: Rgba, brush: &Brush) -> Result<Option<Edit>> {
        self.paint_selection(color, Some(brush))
    }

    fn paint_selection(&mut self, color: Rgba, stroke: Option<&Brush>) -> Result<Option<Edit>> {
        self.finish();
        let Some(layer) = self.layer else {
            return Ok(None);
        };
        self.session
            .paint_selection(self.frame, layer, color, stroke)
    }

    /// Copies the selected pixels of the current cel, or the whole cel
    /// without a shown selection, to a new layer above it, which becomes
    /// the current layer; see [`Session::new_layer_via`].
    pub fn new_layer_via_copy(&mut self) -> Result<Option<Edit>> {
        self.new_layer_via(false)
    }

    /// Like [`Document::new_layer_via_copy`], and clears the pixels it took.
    pub fn new_layer_via_cut(&mut self) -> Result<Option<Edit>> {
        self.new_layer_via(true)
    }

    fn new_layer_via(&mut self, cut: bool) -> Result<Option<Edit>> {
        self.finish();
        let Some(layer) = self.layer else {
            return Ok(None);
        };
        let Some((added, edit)) =
            self.session
                .new_layer_via(self.frame, layer, cut, self.background)?
        else {
            return Ok(None);
        };
        self.layer = Some(added);
        Ok(Some(edit))
    }

    /// Copies the cels of `frames` on the layers at `layers`, which are
    /// indices into [`Sprite::layers`] counted from the bottom.
    pub fn copy_cels_to(
        &self,
        clipboard: &mut dyn Clipboard,
        frames: RangeInclusive<u16>,
        layers: RangeInclusive<usize>,
    ) -> Result<()> {
        let cels = ClipboardCels::copy(self.sprite(), frames, layers)?;
        clipboard.set(ClipboardContent::Cels(cels));
        Ok(())
    }

    /// Copies the current cel, like a one-cel timeline range.
    pub fn copy_cel_to(&self, clipboard: &mut dyn Clipboard) -> Result<()> {
        let index = self
            .layer
            .and_then(|layer| {
                self.sprite()
                    .layers()
                    .iter()
                    .position(|info| info.id() == layer)
            })
            .ok_or(pixelee_codecs::Error::Invalid("missing layer"))?;
        self.copy_cels_to(clipboard, self.frame..=self.frame, index..=index)
    }

    /// Pastes the clipboard. An image goes to `target` and becomes the
    /// selection; a new layer becomes the current layer. Copied cels land
    /// with their top layer on the current layer, from the current frame
    /// on. An empty clipboard does nothing.
    pub fn paste_from(
        &mut self,
        clipboard: &mut dyn Clipboard,
        target: PasteTarget,
    ) -> Result<Option<Edit>> {
        self.finish();
        match clipboard.get() {
            None => Ok(None),
            Some(ClipboardContent::Image(image)) => {
                let view = self.view.unwrap_or(Rect {
                    x: 0,
                    y: 0,
                    w: self.sprite().width,
                    h: self.sprite().height,
                });
                let (layer, edit) = self
                    .session
                    .paste_image(self.frame, self.layer, &image, target, view)?;
                if layer.is_some() {
                    self.layer = layer;
                }
                Ok(edit)
            }
            Some(ClipboardContent::Cels(cels)) => {
                let layer = self
                    .layer
                    .ok_or(pixelee_codecs::Error::Invalid("missing layer"))?;
                self.session.paste_cels(self.frame, layer, &cels)
            }
        }
    }

    /// Replaces the document with a script result as one undo step.
    pub fn replace_sprite(&mut self, sprite: Sprite) -> Result<Option<Edit>> {
        self.finish();
        let edit = self.session.replace_sprite(sprite)?;
        if edit.is_some() {
            self.clamp_cursor();
        }
        Ok(edit)
    }

    /// Replaces the document as one undo step named `label`.
    pub fn replace_sprite_named(&mut self, label: &str, sprite: Sprite) -> Result<Option<Edit>> {
        self.finish();
        let edit = self
            .session
            .with_label(label, |session| session.replace_sprite(sprite))?;
        if edit.is_some() {
            self.clamp_cursor();
        }
        Ok(edit)
    }

    /// Replaces the document with a script result. During a control gesture,
    /// such as dragging a script dialog's slider, the result joins that
    /// gesture's undo step; otherwise it is one undo step of its own.
    pub fn replace_sprite_in_control(&mut self, sprite: Sprite) -> Result<Option<Edit>> {
        if !matches!(self.gesture, Some(Gesture::Control)) {
            return self.replace_sprite(sprite);
        }
        let edit = self.session.replace_sprite(sprite)?;
        if edit.is_some() {
            self.clamp_cursor();
        }
        Ok(edit)
    }

    /// Whether selected pixels float, waiting to be dropped.
    pub fn moving_pixels(&self) -> bool {
        matches!(self.gesture, Some(Gesture::Pixels(_)))
    }

    /// Where the floating pixels are drawn, for the frontend's handles.
    pub fn transformation(&self) -> Option<Transformation> {
        match &self.gesture {
            Some(Gesture::Pixels(moving)) => Some(moving.transformation()),
            _ => None,
        }
    }

    /// Starts dragging a handle of the selected pixels, like a press on
    /// LibreSprite's transform handles. The first catch lifts the pixels:
    /// it cuts them, or copies them with the copy-selection key. Catching
    /// floating pixels by the middle with that key leaves a copy behind.
    /// The pixels float until another command or [`Document::finish`]
    /// drops them; the whole movement is one undo step.
    pub fn catch_pixels(&mut self, at: Position, handle: Handle) -> Result<Feedback> {
        let copy = self.modifiers.copy_selection;
        if let Some(Gesture::Pixels(moving)) = &mut self.gesture {
            if handle == Handle::Move && copy {
                moving.stamp(&self.session);
            }
            moving.catch(at, handle);
            return Ok(Feedback::default());
        }
        let edit = self.start_pixels()?;
        if let Some(Gesture::Pixels(moving)) = &mut self.gesture {
            moving.catch(at, handle);
        }
        Ok(Feedback {
            edits: edit.into_iter().collect(),
            picked: None,
        })
    }

    /// Drags the caught handle of the floating pixels to `at`.
    pub fn drag_pixels(&mut self, at: Position) -> Result<Feedback> {
        let modifiers = self.modifiers;
        let Some(Gesture::Pixels(moving)) = &mut self.gesture else {
            return Ok(Feedback::default());
        };
        if !moving.dragging() {
            return Ok(Feedback::default());
        }
        moving.drag(at, modifiers, self.pixel_move_snap);
        let edit = moving.redraw(&mut self.session)?;
        Ok(Feedback {
            edits: edit.into_iter().collect(),
            picked: None,
        })
    }

    /// Ends a drag of the floating pixels; they keep floating.
    pub fn release_pixels(&mut self) -> Result<Feedback> {
        let Some(Gesture::Pixels(moving)) = &mut self.gesture else {
            return Ok(Feedback::default());
        };
        moving.release();
        let edit = moving.redraw_mask(&mut self.session)?;
        Ok(Feedback {
            edits: edit.into_iter().collect(),
            picked: None,
        })
    }

    /// Drops floating pixels where they are, like Enter in LibreSprite.
    /// Returns whether there were any. Esc also deselects afterwards.
    pub fn drop_pixels(&mut self) -> bool {
        let moving = self.moving_pixels();
        if moving {
            self.finish();
        }
        moving
    }

    /// How scaled and turned pixels are drawn. LibreSprite starts with the
    /// fast algorithm.
    pub fn set_rotation_algorithm(&mut self, algorithm: RotationAlgorithm) -> Result<Option<Edit>> {
        self.rotation = algorithm;
        self.change_pixels(|moving| moving.set_algorithm(algorithm))
            .unwrap_or(Ok(None))
    }

    /// Whether floating indexed pixels of the transparent index cover the
    /// layer. `None`, the default, makes them opaque on background layers
    /// only, like LibreSprite's automatic opacity.
    pub fn set_pixels_opaque(&mut self, opaque: Option<bool>) -> Result<Option<Edit>> {
        self.opaque = opaque;
        self.change_pixels(|moving| moving.set_opaque(opaque))
            .unwrap_or(Ok(None))
    }

    /// Mirrors the selected pixels of the current cel, or the whole cel
    /// without a shown selection, like LibreSprite's flip command. With a
    /// range every pixel target is mirrored. Floating pixels are mirrored
    /// where they are.
    pub fn flip_selection(&mut self, flip: Flip) -> Result<Option<Edit>> {
        if let Some(result) = self.change_pixels(|moving| moving.flip(flip)) {
            return result;
        }
        self.finish();
        if let Some(range) = self.range.as_ref().filter(|_| self.range_transforms) {
            return self.session.flip_range(range, flip, self.background);
        }
        let layer = self
            .layer
            .ok_or(pixelee_codecs::Error::Invalid("missing layer"))?;
        self.session
            .flip_cel(self.frame, layer, flip, self.background)
    }

    /// Turns the selected pixels, which then float, or the whole current
    /// cel without a shown selection, like LibreSprite's rotate command.
    /// With a range every pixel target turns.
    pub fn rotate_selection(&mut self, turn: Turn) -> Result<Option<Edit>> {
        let degrees = f64::from(turn.degrees());
        if let Some(result) = self.change_pixels(|moving| moving.rotate(degrees)) {
            return result;
        }
        self.finish();
        if let Some(range) = self.range.as_ref().filter(|_| self.range_transforms) {
            if self.session.sprite().selection().active().is_none() {
                return self.session.rotate_range(range, degrees);
            }
        } else {
            let layer = self
                .layer
                .ok_or(pixelee_codecs::Error::Invalid("missing layer"))?;
            if self.sprite().cel(self.frame, layer).is_none() {
                return Ok(None);
            }
            if self.mask().is_none() {
                return self.session.turn_cel(self.frame, layer, turn);
            }
        }
        let lifted = self.start_pixels()?;
        let turned = self
            .change_pixels(|moving| moving.rotate(degrees))
            .expect("the pixels float")?;
        Ok(merge_edits(lifted, turned))
    }

    /// Moves the shown selection without its pixels.
    pub fn move_selection(&mut self, dx: i32, dy: i32) -> Result<Option<Edit>> {
        self.finish();
        self.session.move_selection(dx, dy)
    }

    /// Moves the selected pixels, which then float, like LibreSprite's
    /// move selection content command. With `wrap` they shift inside the
    /// selection bounds instead and are dropped at once. With a range every
    /// pixel target moves. A zero offset does nothing.
    pub fn move_selection_content(&mut self, dx: i32, dy: i32, wrap: bool) -> Result<Option<Edit>> {
        if (dx, dy) == (0, 0) {
            return Ok(None);
        }
        if wrap {
            self.finish();
            if let Some(range) = self.range.as_ref().filter(|_| self.range_transforms) {
                return self.session.shift_range(range, dx, dy);
            }
            let layer = self
                .layer
                .ok_or(pixelee_codecs::Error::Invalid("missing layer"))?;
            return self.session.shift_cel(self.frame, layer, dx, dy);
        }
        if let Some(result) = self.change_pixels(|moving| moving.translate(dx, dy)) {
            return result;
        }
        if self.mask().is_none() {
            return Ok(None);
        }
        let lifted = self.start_pixels()?;
        let moved = self
            .change_pixels(|moving| moving.translate(dx, dy))
            .expect("the pixels float")?;
        Ok(merge_edits(lifted, moved))
    }

    /// Lifts the selected pixels of the current cel, or of every pixel
    /// target of the range.
    fn start_pixels(&mut self) -> Result<Option<Edit>> {
        self.finish();
        let (moving, edit) = MovingPixels::start(
            &mut self.session,
            self.frame,
            self.layer,
            self.range.as_ref().filter(|_| self.range_transforms),
            self.modifiers.copy_selection,
            self.background,
            self.opaque,
            self.rotation,
        )?;
        self.gesture = Some(Gesture::Pixels(Box::new(moving)));
        Ok(edit)
    }

    /// Changes floating pixels and draws them again; `None` when no pixels
    /// float.
    fn change_pixels(
        &mut self,
        change: impl FnOnce(&mut MovingPixels),
    ) -> Option<Result<Option<Edit>>> {
        let Some(Gesture::Pixels(moving)) = &mut self.gesture else {
            return None;
        };
        change(moving);
        Some(moving.redraw(&mut self.session))
    }

    /// Whether a press of `tool` at `at` catches the selected pixels, like
    /// `Editor::isInsideSelection`.
    fn presses_pixels(&self, tool: &dyn Tool, at: Position) -> bool {
        tool.selects()
            && self.button == Button::Primary
            && !self.modifiers.add_selection
            && !self.modifiers.subtract_selection
            && !self.modifiers.intersect_selection
            && (self.layer.is_some() || (self.range.is_some() && self.range_transforms))
            && self.mask().is_some_and(|mask| mask.contains(at.0, at.1))
    }

    /// What tools see. A range paint gesture works on its primary cel, and
    /// `rendered` is used only when that cel is on the current frame.
    fn context<'a>(&'a self, color: Rgba, rendered: Option<&'a Image>) -> ToolContext<'a> {
        let (frame, layer) = match self.primary() {
            Some(cel) => (cel.frame, Some(cel.layer)),
            None => (self.frame, self.layer),
        };
        ToolContext {
            sprite: self.session.sprite(),
            frame,
            layer,
            color,
            rendered: rendered.filter(|_| frame == self.frame),
            modifiers: self.modifiers,
            background: self.background,
            button: self.button,
            shade: &self.shade,
            symmetry: self.symmetry,
            tiled: self.tiled,
            continues: false,
            range: self.range.as_ref(),
            selected_slices: self.selected_slices(),
            tilemap_mode: self.tilemap_mode,
            fg_tile: self.fg_tile,
            bg_tile: self.bg_tile,
            sensor: self.sensor,
        }
    }

    fn run(&mut self, commands: Vec<Command>) -> Result<Feedback> {
        self.run_on(commands, self.primary())
    }

    /// Runs commands with paint going to `target`, or to the current cel.
    fn run_on(&mut self, commands: Vec<Command>, target: Option<CelRef>) -> Result<Feedback> {
        let cel = |document: &Self| match target {
            Some(cel) => Ok((cel.frame, cel.layer)),
            None => document
                .layer
                .map(|layer| (document.frame, layer))
                .ok_or(pixelee_codecs::Error::Invalid("missing layer")),
        };
        let mut feedback = Feedback::default();
        for command in commands {
            match command {
                Command::Paint {
                    mut points,
                    ink,
                    source,
                } => {
                    let (frame, layer) = cel(self)?;
                    if self.tilemap_mode == TilemapMode::Tiles
                        && self.sprite().layer(layer).is_some_and(Layer::is_tilemap)
                    {
                        return Err(pixelee_codecs::Error::Invalid(
                            "switch to Draw Pixels to edit tile pixels",
                        ));
                    }
                    if let Some(mask) = self.mask() {
                        points.retain(|&(x, y)| mask.contains(x.into(), y.into()));
                    }
                    let edit = self.session.paint_ink_with_tile_mode(
                        frame,
                        layer,
                        &points,
                        &ink,
                        source,
                        self.tile_pixel_mode,
                    )?;
                    feedback.edits.extend(edit);
                }
                Command::PaintPixels {
                    mut pixels,
                    ink,
                    source,
                } => {
                    let (frame, layer) = cel(self)?;
                    if self.tilemap_mode == TilemapMode::Tiles
                        && self.sprite().layer(layer).is_some_and(Layer::is_tilemap)
                    {
                        return Err(pixelee_codecs::Error::Invalid(
                            "switch to Draw Pixels to edit tile pixels",
                        ));
                    }
                    if let Some(mask) = self.mask() {
                        pixels.retain(|&((x, y), _)| mask.contains(x.into(), y.into()));
                    }
                    let edit = self.session.paint_colored_pixels_with_tile_mode(
                        frame,
                        layer,
                        &pixels,
                        &ink,
                        source,
                        self.tile_pixel_mode,
                    )?;
                    feedback.edits.extend(edit);
                }
                Command::Restore(points) => {
                    let (frame, layer) = cel(self)?;
                    if self.tilemap_mode == TilemapMode::Tiles
                        && self.sprite().layer(layer).is_some_and(Layer::is_tilemap)
                    {
                        return Err(pixelee_codecs::Error::Invalid(
                            "switch to Draw Pixels to edit tile pixels",
                        ));
                    }
                    let edit = self.session.restore_with_tile_mode(
                        frame,
                        layer,
                        &points,
                        self.tile_pixel_mode,
                    )?;
                    feedback.edits.extend(edit);
                }
                Command::PaintTiles { mut points, entry } => {
                    if let Some(mask) = self.mask() {
                        points.retain(|&(x, y)| mask.contains(x.into(), y.into()));
                    }
                    let (frame, layer) = cel(self)?;
                    let edit = self.session.paint_tiles(frame, layer, &points, entry)?;
                    feedback.edits.extend(edit);
                }
                Command::RestoreTiles(points) => {
                    let (frame, layer) = cel(self)?;
                    let edit = self.session.restore_tiles(frame, layer, &points)?;
                    feedback.edits.extend(edit);
                }
                Command::Select(mask) => {
                    let edit = self.session.select(SelectCommand::Set(mask))?;
                    feedback.edits.extend(edit);
                }
                Command::Pick(color) => feedback.picked = Some(color),
                Command::SelectSlices(indices) => {
                    self.set_selected_slices(indices);
                }
                Command::Slice(command) => {
                    feedback.edits.extend(self.session.edit_slice(command)?);
                }
                Command::MoveCel { dx, dy, snap } => {
                    let edit = match &self.range {
                        Some(range) => {
                            let snap = self.move_snap.filter(|_| snap);
                            self.session
                                .move_range(range, self.layer, self.frame, dx, dy, snap)?
                        }
                        None => {
                            let layer = self
                                .layer
                                .ok_or(pixelee_codecs::Error::Invalid("missing layer"))?;
                            self.session.move_cel(self.frame, layer, dx, dy)?
                        }
                    };
                    if let Some(Gesture::Tool { moving, .. }) = &mut self.gesture {
                        *moving = true;
                    }
                    feedback.edits.extend(edit);
                }
            }
        }
        Ok(feedback)
    }

    fn clamp_cursor(&mut self) {
        let sprite = self.session.sprite();
        self.frame = self.frame.min(last_index(sprite.frames().len()));
        if self.layer.and_then(|id| sprite.layer(id)).is_none() {
            self.layer = first_layer(sprite);
        }
    }
}

/// Two edits of one call as one, for the frontend's redraw.
fn merge_edits(first: Option<Edit>, second: Option<Edit>) -> Option<Edit> {
    match (first, second) {
        (Some(first), Some(second)) => Some(Edit {
            revision: second.revision,
            region: first.region.merge(second.region),
        }),
        (first, second) => second.or(first),
    }
}

fn last_index(len: usize) -> u16 {
    len.saturating_sub(1).min(usize::from(u16::MAX)) as u16
}

/// The topmost visible image layer, which new documents edit first.
fn first_layer(sprite: &Sprite) -> Option<LayerId> {
    sprite
        .layers()
        .iter()
        .rfind(|layer| !layer.is_group() && layer.visible())
        .or_else(|| sprite.layers().first())
        .map(Layer::id)
}

/// LibreSprite's undo label for a layer command.
fn layer_label(command: &crate::commands::layer::LayerCommand) -> &'static str {
    use crate::commands::layer::LayerCommand;
    match command {
        LayerCommand::New { group: true, .. } | LayerCommand::Group { .. } => "New Group",
        LayerCommand::SetCollapsed {
            collapsed: true, ..
        } => "Collapse Group",
        LayerCommand::SetCollapsed { .. } => "Expand Group",
        LayerCommand::New { .. } => "New Layer",
        LayerCommand::Remove(_) => "Remove Layer",
        LayerCommand::Duplicate(_) => "Layer Duplication",
        LayerCommand::MergeDown(_) => "Merge Down Layer",
        LayerCommand::Flatten => "Flatten Layers",
        LayerCommand::Properties { .. } => "Set Layer Properties",
        LayerCommand::SetLocked { .. } => "Layer Lock",
        LayerCommand::ToBackground { .. } => "Background from Layer",
        LayerCommand::FromBackground(_) => "Layer from Background",
        LayerCommand::ToTilemap { .. } => "Convert to Tilemap",
        LayerCommand::Move { .. } => "Move Layer",
    }
}

/// LibreSprite's undo label for a frame, cel or tag command.
fn frame_label(command: &crate::commands::frame::FrameCommand) -> &'static str {
    use crate::commands::frame::FrameCommand;
    match command {
        FrameCommand::Import { .. } => "Import Frames",
        FrameCommand::Insert { .. } | FrameCommand::Duplicate { .. } => "New Frame",
        FrameCommand::Remove(_) => "Remove Frame",
        FrameCommand::Move { .. } => "Move Frame",
        FrameCommand::Reverse(_) => "Reverse Frames",
        FrameCommand::Duration { .. } => "Frame Duration",
        FrameCommand::CopyCel { .. } => "Copy Cel",
        FrameCommand::MoveCel { .. } => "Cel Movement",
        FrameCommand::LinkCel { .. } => "Link Cels",
        FrameCommand::UnlinkCel(_) => "Unlink Cel",
        FrameCommand::ClearCel { .. } => "Clear Cel",
        FrameCommand::CelProperties { .. } => "Set Cel Properties",
        FrameCommand::AddTag(_) => "New Frames Tag",
        FrameCommand::EditTag { .. } => "Change Frame Tag Properties",
        FrameCommand::DeleteTag(_) => "Remove Frame Tag",
        FrameCommand::Loop(Some(_)) => "Set Loop Range",
        FrameCommand::Loop(None) => "Remove Loop",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Brush, Marquee, Picker};
    use crate::{Region, rect_between};
    use pixelee_core::Depth;

    const RED: Rgba = [255, 0, 0, 255];

    fn document() -> Document {
        let image = Image::blank(8, 8, Depth::Rgba, 0).unwrap();
        Document::new(Project::new(Sprite::from_image(image).unwrap()))
    }

    fn pixel(document: &Document, x: u16, y: u16) -> Rgba {
        let image = document
            .sprite()
            .image(document.frame(), document.layer().unwrap())
            .unwrap();
        image.pixel(x, y).unwrap().try_into().unwrap()
    }

    #[test]
    fn a_brush_stroke_is_one_undo_step_with_connected_points() {
        let mut document = document();
        let mut pencil = Brush::pencil();
        let first = document.press(&mut pencil, (0, 0), RED).unwrap();
        assert_eq!(first.edits.len(), 1);
        let second = document.drag(&mut pencil, (3, 0), RED).unwrap();
        let area = Rect {
            x: 0,
            y: 0,
            w: 4,
            h: 1,
        };
        assert_eq!(second.edits[0].region, Region::Frame { frame: 0, area });
        document.release(&mut pencil, RED).unwrap();
        assert_eq!(pixel(&document, 2, 0), RED);
        assert!(document.undo().is_some());
        assert_eq!(pixel(&document, 0, 0), [0; 4]);
        assert!(document.undo().is_none());
    }

    #[test]
    fn painting_stays_inside_the_selection() {
        let mut document = document();
        let mut select = Marquee::rectangle();
        document.press(&mut select, (2, 2), RED).unwrap();
        document.drag(&mut select, (3, 3), RED).unwrap();
        document.release(&mut select, RED).unwrap();
        assert_eq!(document.selection(), Some(rect_between((2, 2), (3, 3))));
        assert!(
            !document.session().dirty(),
            "selecting does not change the file"
        );

        let mut pencil = Brush::pencil();
        document.press(&mut pencil, (0, 2), RED).unwrap();
        document.drag(&mut pencil, (7, 2), RED).unwrap();
        document.release(&mut pencil, RED).unwrap();
        assert_eq!(pixel(&document, 1, 2), [0; 4]);
        assert_eq!(pixel(&document, 2, 2), RED);
        assert_eq!(pixel(&document, 3, 2), RED);
        assert_eq!(pixel(&document, 4, 2), [0; 4]);
    }

    #[test]
    fn the_eraser_and_picker_use_the_document() {
        let mut document = document();
        let mut pencil = Brush::pencil();
        document.press(&mut pencil, (1, 1), RED).unwrap();
        document.release(&mut pencil, RED).unwrap();
        let picked = document.press(&mut Picker, (1, 1), [0; 4]).unwrap();
        assert_eq!(picked.picked, Some(RED));
        document.release(&mut Picker, [0; 4]).unwrap();
        let mut eraser = Brush::eraser();
        document.press(&mut eraser, (1, 1), RED).unwrap();
        document.release(&mut eraser, RED).unwrap();
        assert_eq!(pixel(&document, 1, 1), [0; 4]);
        assert!(document.undo().is_some());
        assert_eq!(pixel(&document, 1, 1), RED);
    }

    #[test]
    fn copy_and_paste_round_trip_through_undo_and_redo() {
        let mut document = document();
        let mut pencil = Brush::pencil();
        document.press(&mut pencil, (2, 2), RED).unwrap();
        document.release(&mut pencil, RED).unwrap();
        document.set_selection(Some(rect_between((2, 2), (3, 3))));
        let copied = document.copy().unwrap();
        assert_eq!((copied.width(), copied.height()), (2, 2));
        document.set_selection(Some(rect_between((5, 5), (6, 6))));
        document.paste(copied).unwrap();
        assert_eq!(document.layer(), document.sprite().layer_id_at(1));
        let shown = |document: &Document| document.sprite().render(0, None, false).unwrap();
        assert_eq!(shown(&document).pixel(5, 5), Some(RED.as_slice()));
        assert!(document.undo().is_some());
        assert_eq!(document.layer(), document.sprite().layer_id_at(0));
        assert_eq!(shown(&document).pixel(5, 5), Some([0; 4].as_slice()));
        assert!(document.redo().is_some());
        assert_eq!(shown(&document).pixel(5, 5), Some(RED.as_slice()));
    }

    #[test]
    fn a_duration_drag_commits_on_release_and_keeps_tool_strokes_separate() {
        let mut document = document();
        document.begin_control();
        for duration in [110, 130, 150] {
            document.set_frame_duration(duration).unwrap();
        }
        document.end_control();
        let mut pencil = Brush::pencil();
        document.press(&mut pencil, (1, 1), RED).unwrap();
        document.end_control();
        document.drag(&mut pencil, (2, 1), RED).unwrap();
        document.release(&mut pencil, RED).unwrap();

        assert!(document.undo().is_some());
        assert_eq!(pixel(&document, 1, 1), [0; 4]);
        assert_eq!(document.sprite().frames()[0].duration(), 150);
        assert!(document.undo().is_some());
        assert_eq!(document.sprite().frames()[0].duration(), 100);
        assert!(document.undo().is_none());
    }

    #[test]
    fn layers_frames_and_visibility_are_separate_steps() {
        let mut document = document();
        document.add_layer().unwrap();
        assert_eq!(document.layer(), document.sprite().layer_id_at(1));
        document.add_frame().unwrap();
        assert_eq!(document.frame(), 1);
        assert!(
            document
                .set_layer_visible(document.sprite().layers()[0].id(), false)
                .unwrap()
                .is_some()
        );
        assert!(document.undo().is_some());
        assert!(document.sprite().layers()[0].visible());
        assert!(document.undo().is_some());
        assert_eq!(document.frame(), 0);
        assert!(document.undo().is_some());
        assert_eq!(document.layer(), document.sprite().layer_id_at(0));
        assert!(document.undo().is_none());
    }

    #[test]
    fn script_results_keep_the_cursor_inside_the_document() {
        let mut document = document();
        document.add_frame().unwrap();
        document.add_layer().unwrap();
        let sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        document.replace_sprite(sprite).unwrap();
        assert_eq!(
            (document.frame(), document.layer()),
            (0, document.sprite().layer_id_at(0))
        );
        assert!(document.undo().is_some());
        assert_eq!(document.sprite().frames().len(), 2);
    }
}
