// SPDX-License-Identifier: GPL-2.0-only

//! The editor engine that every frontend shares: the document session, the
//! editing state of an open document, and the drawing tools.

#![forbid(unsafe_code)]

pub mod commands;
mod document;
pub mod easymetric;
pub mod export;
pub mod filters;
mod geometry;
pub mod observer;
pub mod recovery;
mod session;
pub mod smart_object;
pub mod state_json;
mod tool;
pub mod tools;

pub use document::{Document, Feedback};
pub use geometry::{Point, Position, line, rect_between};
pub use session::{ActionStatus, DEFAULT_LABEL, Edit, Region, ScriptEdit, Session};
pub use tool::{
    Button, Command, InkSource, Modifiers, TilePixelMode, TilemapMode, Tool, ToolContext,
    ToolGroup, ToolInk, ToolSettings,
};
