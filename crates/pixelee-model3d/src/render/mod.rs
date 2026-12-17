// SPDX-License-Identifier: GPL-2.0-only

//! The Six Surface preview: the carved volume raymarched into Diffuse, Normal and Depth maps.

mod raymarch;
mod view;

pub use raymarch::{
    LIGHT, MIN_MAP_DIM, RenderMaps, WIRE_EDGE, box_half_extents, clamp_byte, map_side, render,
    render_cached, render_half_extents,
};
pub use view::{RenderStyle, View};
