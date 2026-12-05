// SPDX-License-Identifier: GPL-2.0-only

//! Built-in tools. Add a tool by writing a `Tool` and listing it in `all`.

mod brush;
mod picker;
mod select;

pub use brush::Brush;
pub use picker::{Picker, sample};
pub use select::RectangleSelect;

use crate::Tool;

/// The built-in tools in toolbox order.
pub fn all() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(Brush::pencil()),
        Box::new(Brush::eraser()),
        Box::new(Picker),
        Box::new(RectangleSelect::default()),
    ]
}
