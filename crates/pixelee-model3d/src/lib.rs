// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface and Model Studio geometry. Pure and deterministic: RGBA buffers and rects in, results out.

pub mod carve;
pub mod render;
pub mod surface;

pub use carve::{
    ColumnLinks, LinkedSamples, PIVOT_CENTER, Pivot, VOLUME_CACHE_SIZE, Volume, VolumeCache, carve,
    column_of, is_upper, volume_key,
};
pub use render::{
    LIGHT, MIN_MAP_DIM, RenderMaps, RenderStyle, View, WIRE_EDGE, box_half_extents, clamp_byte,
    map_side, render, render_cached, render_half_extents,
};
pub use surface::{
    Axis, BOX_DIM_MAX, BOX_DIM_MIN, CameraPreset, DRAWN_ALPHA, DepthTexel, FACE_SIZE_MAX,
    FLAT_GRAY, Face, FaceAxis, FaceSamples, FaceSize, FaceSizes, Layout, MODEL_SIZE_MAX, ModelSize,
    SheetImage, SheetInputs, SurfaceSamples, UvCoord, box_dims, composite, decode_depth,
    depth_gray, depth_half_extent, depth_offset,
};
