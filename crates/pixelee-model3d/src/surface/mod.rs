// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface face table, axes, name matching, the exact sheet layout and face sampling.

mod face;
mod layout;
mod sample;

pub use face::{Axis, CameraPreset, Face, FaceAxis, UvCoord};
pub use layout::{FACE_SIZE_MAX, FaceSize, FaceSizes, Layout, MODEL_SIZE_MAX, ModelSize};
pub use sample::{
    BOX_DIM_MAX, BOX_DIM_MIN, DRAWN_ALPHA, DepthTexel, FLAT_GRAY, FaceSamples, SheetImage,
    SheetInputs, SurfaceSamples, box_dims, composite, decode_depth, depth_gray, depth_half_extent,
    depth_offset,
};
