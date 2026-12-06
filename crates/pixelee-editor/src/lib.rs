// SPDX-License-Identifier: GPL-2.0-only

//! The editor engine that every frontend shares: the document session, the
//! editing state of an open document, and the drawing tools.

#![forbid(unsafe_code)]

pub mod commands;
pub mod filters;
mod document;
mod geometry;
mod session;
mod tool;
pub mod tools;

pub use document::{Document, Feedback};
pub use geometry::{Point, Position, line, rect_between};
pub use session::{Edit, Region, Session};
pub use tool::{Button, Command, InkSource, Modifiers, Tool, ToolContext};
