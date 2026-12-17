// SPDX-License-Identifier: GPL-2.0-only

//! The Six Surface preview: carved volumes raymarched into Diffuse, Normal and Depth maps.

mod grid;
mod priority;
mod raymarch;
mod view;

pub use grid::{GRID_LINE, PanelGrid, grid_lines, on_grid_line};
pub use priority::{PriorityInput, object_priorities};
pub use raymarch::{
    CUTOUT_TINT, DEPTH_TIE, LIGHT, MIN_MAP_DIM, OUTLINE_DEPTH, OUTLINE_DIFFUSE, OUTLINE_NORMAL,
    RenderMaps, SceneObject, SceneRender, TOP_EDGE_TINT, WIRE_EDGE, band_shade, box_half_extents,
    clamp_byte, map_side, render, render_cached, render_half_extents, render_scene,
};
pub use view::{RenderStyle, View};
