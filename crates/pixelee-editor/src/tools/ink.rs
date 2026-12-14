// SPDX-License-Identifier: GPL-2.0-only

//! How painting tools choose their ink, following LibreSprite's
//! `ActiveToolManager::activeInk` in `src/app/tools/active_tool.cpp`, the
//! inks in `src/app/tools/inks.h` and the tool loop in
//! `src/app/ui/editor/tool_loop_impl.cpp`.

use crate::{Button, ToolContext};
use pixelee_core::{Ink, InkPaint, InkType};

/// The ink and opacity options of a painting tool. LibreSprite's defaults
/// are the simple ink at full opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InkOptions {
    pub ink: InkType,
    pub opacity: u8,
}

impl Default for InkOptions {
    fn default() -> Self {
        Self {
            ink: InkType::Simple,
            opacity: 255,
        }
    }
}

/// The `ink` and `set_ink` methods of a tool with an `ink` field.
macro_rules! ink_options {
    () => {
        /// The ink option and opacity.
        pub fn ink(&self) -> InkOptions {
            self.ink
        }

        pub fn set_ink(&mut self, ink: InkOptions) {
            self.ink = ink;
        }
    };
}
pub(crate) use ink_options;

/// The colors for the pressed button: the foreground color first for the
/// primary button, the background color first for the secondary one.
fn colors(context: &ToolContext) -> ([u8; 4], [u8; 4]) {
    match context.button {
        Button::Primary => (context.color, context.background),
        Button::Secondary => (context.background, context.color),
    }
}

impl InkOptions {
    /// The ink of a painting tool for the pressed button.
    pub(crate) fn paint(&self, context: &ToolContext) -> InkPaint {
        let (primary, secondary) = colors(context);
        // Only some inks use the tool opacity.
        let opacity = if self.ink.has_opacity() {
            self.opacity
        } else {
            255
        };
        let opaque = || {
            opacity == 255
                && context.layer.is_some_and(|layer| {
                    context.sprite.paints_opaque(context.frame, layer, primary)
                })
        };
        let ink = match self.ink {
            InkType::Simple if primary[3] == 0 => Ink::Copy,
            InkType::Simple | InkType::AlphaCompositing if opaque() => Ink::Copy,
            InkType::Simple | InkType::AlphaCompositing => Ink::Transparent,
            InkType::CopyColor => Ink::Copy,
            InkType::LockAlpha => Ink::LockAlpha,
            InkType::Shading => Ink::Shading {
                ramp: context.shade.to_vec(),
                forward: context.button == Button::Secondary,
            },
        };
        InkPaint {
            ink,
            primary,
            secondary,
            opacity,
            tiled: context.tiled,
        }
    }

    /// Ink configuration for multi-color tools such as the gradient tool.
    /// Simple and AlphaCompositing always composite per-pixel alpha instead of
    /// assuming the tool's primary color alpha applies to every pixel.
    pub(crate) fn paint_per_pixel(&self, context: &ToolContext) -> InkPaint {
        let mut ink = self.paint(context);
        if matches!(self.ink, InkType::Simple | InkType::AlphaCompositing) {
            ink.ink = Ink::Transparent;
        }
        ink
    }

    /// An effect ink, such as blur or jumble, keeps the tool opacity
    /// whatever the ink option is.
    pub(crate) fn effect(&self, context: &ToolContext, ink: Ink) -> InkPaint {
        let (primary, secondary) = colors(context);
        InkPaint {
            ink,
            primary,
            secondary,
            opacity: self.opacity,
            tiled: context.tiled,
        }
    }
}

/// What the eraser's secondary button replaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Replace {
    /// Pixels of the foreground color become the background color, as
    /// LibreSprite's eraser does with the right button.
    #[default]
    ForegroundWithBackground,
    /// Pixels of the background color become the foreground color.
    BackgroundWithForeground,
}

/// The eraser's ink, like LibreSprite's `EraserInk`. The primary button
/// clears to transparent, or to the background color on a background layer.
pub(crate) fn eraser(context: &ToolContext, opacity: u8, replace: Replace) -> InkPaint {
    let (fg, bg) = (context.color, context.background);
    if context.button == Button::Secondary {
        let (primary, secondary) = match replace {
            Replace::ForegroundWithBackground => (fg, bg),
            Replace::BackgroundWithForeground => (bg, fg),
        };
        return InkPaint {
            ink: Ink::Replace,
            primary,
            secondary,
            opacity,
            tiled: context.tiled,
        };
    }
    let background = context
        .layer
        .and_then(|layer| context.sprite.layer(layer))
        .is_some_and(|layer| layer.background());
    let clear = if background {
        [bg[0], bg[1], bg[2], 255]
    } else {
        [0; 4]
    };
    let ink = if opacity == 255 {
        Ink::Copy
    } else if background {
        Ink::Transparent
    } else {
        Ink::Merge
    };
    InkPaint {
        ink,
        primary: clear,
        secondary: clear,
        opacity,
        tiled: context.tiled,
    }
}
