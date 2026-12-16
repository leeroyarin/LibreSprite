// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface and Model Studio geometry. Pure and deterministic: RGBA buffers and rects in, results out.

pub mod surface;

pub use surface::{
    Axis, CameraPreset, FACE_SIZE_MAX, Face, FaceAxis, FaceSize, FaceSizes, Layout, MODEL_SIZE_MAX,
    ModelSize, UvCoord,
};
