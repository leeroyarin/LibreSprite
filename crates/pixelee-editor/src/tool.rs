// SPDX-License-Identifier: GPL-2.0-only

use crate::commands::slice::SliceCommand;
use crate::tools::{InkOptions, Symmetry};
use crate::{Point, Position};
use pixelee_core::{
    Brush, CelRange, FreehandAlgorithm, Image, InkPaint, LayerId, Mask, Rgba, Sprite, TileEntry,
    TiledMode,
};

/// How tools edit tilemap layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TilemapMode {
    /// Edits pixels of tiles according to [`TilePixelMode`].
    #[default]
    Pixels,
    /// Writes tile entries (ID and flip flags) onto the tilemap grid.
    Tiles,
}

/// How pixel tools edit a tilemap layer when [`TilemapMode::Pixels`] is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TilePixelMode {
    /// Edits existing tiles directly in place without creating or deduplicating tiles.
    Manual,
    /// Creates or reuses matching tiles (including flips) and removes unused tiles.
    #[default]
    Auto,
    /// Creates or reuses matching tiles (including flips) while keeping unused tiles.
    Stack,
}

/// The toolbox section a tool belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolGroup {
    Paint,
    Shape,
    Selection,
    Effect,
    #[default]
    Utility,
}

/// The ink controls a tool supports.
pub enum ToolInk<'a> {
    /// Paint ink and, where supported by the selected ink, opacity.
    Paint(&'a mut InkOptions),
    /// The tool fixes the ink but supports opacity.
    Effect(&'a mut u8),
}

/// Settings a frontend can change on the tool between gestures.
#[derive(Default)]
pub struct ToolSettings<'a> {
    pub brush: Option<&'a mut Brush>,
    pub freehand: Option<&'a mut FreehandAlgorithm>,
    /// Pressure and velocity dynamics and the stabilizer.
    pub dynamics: Option<&'a mut crate::tools::Dynamics>,
    pub ink: Option<ToolInk<'a>>,
    pub tolerance: Option<&'a mut u8>,
    /// Whether a fill covers only the area connected to the pressed pixel.
    pub contiguous: Option<&'a mut bool>,
    /// Whether a contiguous fill also spreads to diagonal pixels.
    pub connectivity: Option<&'a mut pixelee_core::floodfill::Connectivity>,
    /// Whether a fill stays inside the grid cell of the pressed pixel.
    pub stop_at_grid: Option<&'a mut bool>,
    /// The corner radius of rectangles.
    pub corner_radius: Option<&'a mut u16>,
    /// The degrees, clockwise, that rectangles and ellipses turn.
    pub shape_angle: Option<&'a mut i32>,
}

/// What a tool can read while it handles input.
pub struct ToolContext<'a> {
    pub sprite: &'a Sprite,
    pub frame: u16,
    pub layer: Option<LayerId>,
    /// The foreground color.
    pub color: Rgba,
    pub background: Rgba,
    pub button: Button,
    /// Palette indices for the shading ink. With fewer than two, shading
    /// steps through the whole palette.
    pub shade: &'a [u8],
    /// Optional composited RGBA pixels for the current frame.
    pub rendered: Option<&'a Image>,
    pub modifiers: Modifiers,
    /// Mirrors brush points of painting tools.
    pub symmetry: Symmetry,
    /// Wraps painting at the canvas edges.
    pub tiled: TiledMode,
    /// Whether this press continues a gesture held open between clicks.
    pub continues: bool,
    /// The routed Timeline range, which multi-cel tools work on instead of
    /// the current cel.
    pub range: Option<&'a CelRange>,
    /// Slice selection is per document and independent of the pixel selection.
    pub selected_slices: &'a [usize],
    /// How tools edit tilemap layers (`Pixels` vs `Tiles`).
    pub tilemap_mode: TilemapMode,
    /// The tile entry written by primary Draw Tiles strokes.
    pub fg_tile: TileEntry,
    /// The tile entry written by secondary Draw Tiles strokes.
    pub bg_tile: TileEntry,
    /// The pen pressure and pointer velocity of this pointer event.
    pub sensor: crate::tools::Sensor,
}

/// The pointer button of a gesture. The secondary button swaps the
/// foreground and background colors and changes some inks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Button {
    #[default]
    Primary,
    Secondary,
}

/// Which pixels an ink reads, after LibreSprite's trace policies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InkSource {
    /// The pixels when the gesture began, so a stroke does not build up
    /// over itself.
    #[default]
    Start,
    /// The pixels as they are now, so each step works on the last one.
    Current,
}

/// Keys held during a gesture that change how shape tools draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Keeps a square aspect, or snaps lines to 45 degree steps (Shift).
    pub square_aspect: bool,
    /// Translates the shape in progress without changing its dimensions.
    pub move_origin: bool,
    /// Starts the next freehand stroke at the previous drawing point.
    pub straight_line: bool,
    /// Draws from the press point as the center (Ctrl).
    pub from_center: bool,
    /// Adds to the selection instead of the selection tool's mode (Shift).
    pub add_selection: bool,
    /// Subtracts from the selection (Shift+Alt, or the secondary button).
    /// This wins over `add_selection` and `intersect_selection`.
    pub subtract_selection: bool,
    /// Intersects with the selection (Ctrl+Shift, as in Aseprite). This
    /// wins over `add_selection`.
    pub intersect_selection: bool,
    /// Starts moving a copy of the selected pixels instead of cutting them
    /// (Ctrl).
    pub copy_selection: bool,
    /// Moves pixels or cels along one axis only (Shift).
    pub lock_axis: bool,
    /// Keeps the aspect ratio while scaling selected pixels (Shift).
    pub maintain_aspect: bool,
    /// Scales selected pixels from the pivot (Alt).
    pub scale_from_pivot: bool,
    /// Snaps rotated pixels to common pixel art angles (Shift).
    pub angle_snap: bool,
}

/// A change that a tool asks the document to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Paints canvas points on the current cel with an ink. Points outside
    /// the selection are skipped.
    Paint {
        points: Vec<Point>,
        ink: InkPaint,
        source: InkSource,
    },
    /// Paints canvas points with per-pixel RGBA colors through an ink. Points
    /// outside the selection are skipped.
    PaintPixels {
        pixels: Vec<(Point, Rgba)>,
        ink: InkPaint,
        source: InkSource,
    },
    /// Puts canvas points of the current cel back to how they were when the
    /// gesture began, so a tool can redraw its preview.
    Restore(Vec<Point>),
    /// Writes `entry` to the tilemap cells covered by `points` on the current
    /// tilemap cel. Points outside the selection are skipped.
    PaintTiles {
        points: Vec<Point>,
        entry: TileEntry,
    },
    /// Puts tilemap cells covered by `points` back to how they were when the
    /// gesture began, so shape tools can redraw previews in Draw Tiles mode.
    RestoreTiles(Vec<Point>),
    /// Shows `mask` as the selection.
    Select(Mask),
    /// Reports a color for the frontend to make current.
    Pick(Rgba),
    SelectSlices(Vec<usize>),
    Slice(SliceCommand),
    /// Moves the current cel, the cels linked to it, and the shown
    /// selection by (`dx`, `dy`) from where they were when the gesture
    /// began. With a range, its movable cels move instead, and `snap` puts
    /// them on the document's move grid.
    MoveCel {
        dx: i32,
        dy: i32,
        snap: bool,
    },
}

/// A pointer tool. Press, drag, and release produce commands, and the
/// document runs them. Positions may lie outside the canvas. All commands of one press-to-release gesture are one
/// undo step.
pub trait Tool {
    /// The LibreSprite tool ID, which profiles use for shortcuts.
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn group(&self) -> ToolGroup {
        ToolGroup::Utility
    }
    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings::default()
    }
    /// The default shortcut key.
    fn key(&self) -> char;
    fn shows_slices(&self) -> bool {
        false
    }
    fn canvas_outline(&self) -> Option<pixelee_core::SliceBounds> {
        None
    }
    /// Whether the tool changes the document. Gestures of other tools record no undo step.
    fn edits(&self) -> bool;
    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command>;
    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command>;
    fn release(&mut self, _context: &ToolContext, _at: Position) -> Vec<Command> {
        Vec::new()
    }
    /// Whether the gesture stays open after the release, for tools that take
    /// several clicks. Pointer moves then go to `drag` and the next press
    /// continues the same undo step.
    fn can_start_from_last_point(&self) -> bool {
        false
    }

    fn can_move_origin(&self) -> bool {
        false
    }

    fn holds_gesture(&self) -> bool {
        false
    }
    /// Whether each step redraws the shape from the gesture start, like
    /// LibreSprite's last trace policy. Replays on other range cels then keep
    /// only the final pointer move before each click.
    fn traces_last(&self) -> bool {
        false
    }
    /// Whether the tool selects, like LibreSprite's selection inks. Pressing
    /// it inside the shown selection moves the selected pixels.
    fn selects(&self) -> bool {
        false
    }
}
