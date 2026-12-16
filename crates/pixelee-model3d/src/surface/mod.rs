// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface face table, axes, name matching and the exact sheet layout.

mod face;
mod layout;

pub use face::{Axis, CameraPreset, Face, FaceAxis, UvCoord};
pub use layout::{FACE_SIZE_MAX, FaceSize, FaceSizes, Layout, MODEL_SIZE_MAX, ModelSize};
