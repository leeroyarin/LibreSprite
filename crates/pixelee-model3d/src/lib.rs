// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface and Model Studio geometry. Pure and deterministic: RGBA buffers and rects in, results out.

pub mod bake;
pub mod carve;
pub mod glb;
pub mod project;
pub mod render;
pub mod surface;

pub use bake::{
    MATERIAL_NAME, ObjIndices, ObjPart, SINGLE_OBJECT_NAME, format_g, mtl_text, obj_object_name,
    obj_text, write_obj_mesh,
};
pub use carve::{
    ColumnLinks, LinkedSamples, PIVOT_CENTER, Pivot, VOLUME_CACHE_SIZE, Volume, VolumeCache, carve,
    column_of, is_upper, volume_key,
};
pub use render::{
    CUTOUT_TINT, DEPTH_TIE, GRID_LINE, LIGHT, MIN_MAP_DIM, OUTLINE_DEPTH, OUTLINE_DIFFUSE,
    OUTLINE_NORMAL, PanelGrid, PriorityInput, RenderMaps, RenderStyle, SceneObject, SceneRender,
    TOP_EDGE_TINT, View, WIRE_EDGE, band_shade, box_half_extents, clamp_byte, grid_lines, map_side,
    object_priorities, on_grid_line, render, render_cached, render_half_extents, render_scene,
};
pub use surface::{
    Axis, BOX_DIM_MAX, BOX_DIM_MIN, CameraPreset, DRAWN_ALPHA, DepthTexel, FACE_SIZE_MAX,
    FLAT_GRAY, Face, FaceAxis, FaceSamples, FaceSize, FaceSizes, Layout, MODEL_SIZE_MAX, ModelSize,
    SheetImage, SheetInputs, SurfaceSamples, UvCoord, box_dims, composite, decode_depth,
    depth_gray, depth_half_extent, depth_offset,
};
