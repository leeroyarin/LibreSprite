// SPDX-License-Identifier: GPL-2.0-only

//! The studio library re-exports the shared editor for the CLI, the desktop
//! launcher, and existing callers. Editing code lives in `pixelee-editor`.

#![forbid(unsafe_code)]

pub use pixelee_editor::{Edit, Region, Session};
