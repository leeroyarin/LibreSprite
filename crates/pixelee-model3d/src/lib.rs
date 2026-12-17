// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface and Model Studio geometry. Pure and deterministic: RGBA buffers and rects in, results out.

pub mod surface;

pub use surface::{
    Axis, BOX_DIM_MAX, BOX_DIM_MIN, CameraPreset, DRAWN_ALPHA, DepthTexel, FACE_SIZE_MAX,
    FLAT_GRAY, Face, FaceAxis, FaceSamples, FaceSize, FaceSizes, Layout, MODEL_SIZE_MAX, ModelSize,
    SheetImage, SheetInputs, SurfaceSamples, UvCoord, box_dims, composite, decode_depth,
    depth_gray, depth_half_extent, depth_offset,
};
