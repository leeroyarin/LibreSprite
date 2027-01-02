// SPDX-License-Identifier: GPL-2.0-only

//! The Six Surface studio shell: the 4 × 2 panel grid and its splitters, the panel views with
//! their wheel and fit rules, routing a press to its face, and entering and leaving the studio.

mod layout;
mod panel;
mod routing;
mod shell;

pub use layout::{
    Bounds, FIELDS_PANE, GAP, Geometry, MIN_EXTENT, PANE_COUNT, PREVIEW_PANE, Splitter,
    StudioLayout, face_pane, pane_column,
};
pub use panel::{PRECISE_UNITS_PER_STEP, PanelView, Resized, Wheel, WheelOutcome, cover_strips};
pub use routing::{
    PanelMove, auto_select_layer, face_mask, face_rect, face_symmetry, panel_layer, panel_move,
};
pub use shell::{
    CLAMP_TIP, CLOSE_TIP, CRASH_REPORT, ENTRY_TIP, Entry, Exit, HIDDEN_BASE_TIP, HostPrefs,
    MODEL_STUDIO_COMMAND, MODEL_STUDIO_MENU, STUDIO_COMMAND, STUDIO_MENU, STUDIO_SHORTCUT,
    StudioKind, SurfaceStudio, Tip, Toggle, close_tip, model_studio_enabled, silhouette_hash,
    studio_enabled, studio_toggle,
};
