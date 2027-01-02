// SPDX-License-Identifier: GPL-2.0-only

//! Built-in tools. Add a tool by writing a `Tool` and listing it in `all`.

mod brush;
mod depth;
mod dynamics;
mod fill;
mod gradient;
mod ink;
mod move_tool;
mod picker;
mod presets;
pub(crate) mod replay;
mod select;
mod shapes;
mod slice;
mod symmetry;
pub mod tilemap;

pub use brush::Brush;
pub use depth::{
    STUDIO_EXIT_TOOL, STUDIO_GROUP, StudioTool, is_studio_tool, studio, tool_after_studio,
};
pub use dynamics::{
    Dynamics, DynamicsSource, MIN_ANGLE, STABILIZER_DISTANCE, Sensor, Stabilizer, Threshold,
    VelocityMeter,
};
pub use fill::{FillReference, PaintBucket};
pub use gradient::{Gradient, GradientDither, GradientOptions, GradientShape, GradientSpace};
pub use ink::{InkOptions, Replace};
pub use move_tool::MoveTool;
pub use picker::{Picker, sample};
pub use presets::{PresetInk, ToolPreset, ToolPresets};
pub use select::{Lasso, MagicWand, Marquee, PolygonalLasso};
pub use shapes::{Contour, Curve, Polygon, ShapeTool, Spray};
pub use symmetry::{Rotation, Symmetry};

use crate::Tool;

/// The built-in tools in toolbox order.
pub fn all() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(Brush::pencil()),
        Box::new(Brush::eraser()),
        Box::new(Picker),
        Box::new(Marquee::rectangle()),
        Box::new(Marquee::ellipse()),
        Box::new(Lasso::default()),
        Box::new(PolygonalLasso::default()),
        Box::new(MagicWand::default()),
        Box::new(MoveTool::default()),
        Box::new(slice::SliceTool::default()),
        Box::new(PaintBucket::default()),
        Box::new(Spray::default()),
        Box::new(Contour::default()),
        Box::new(ShapeTool::line()),
        Box::new(Curve::default()),
        Box::new(ShapeTool::rectangle()),
        Box::new(ShapeTool::filled_rectangle()),
        Box::new(ShapeTool::ellipse()),
        Box::new(ShapeTool::filled_ellipse()),
        Box::new(Polygon::default()),
        Box::new(Brush::blur()),
        Box::new(Brush::jumble()),
    ]
}
