// SPDX-License-Identifier: GPL-2.0-only

//! The tool settings and colors a frontend hands to a script run, so the
//! script's `tools` calls draw with the brush, ink and colors the user has
//! set, as LibreSprite's `tools` object reads them from its context bar,
//! tool preferences and color bar.

use crate::tool::{Tool, ToolInk};
use crate::tools::InkOptions;
use pixelee_core::{Brush, FreehandAlgorithm, Rgba};

/// The ink setting of one tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetInk {
    /// A paint ink and its opacity.
    Paint(InkOptions),
    /// The opacity of a tool with a fixed ink.
    Effect(u8),
}

/// The settings of one tool, as [`Tool::settings`] exposes them.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolPreset {
    pub id: &'static str,
    pub brush: Option<Brush>,
    pub freehand: Option<FreehandAlgorithm>,
    pub dynamics: Option<super::Dynamics>,
    pub ink: Option<PresetInk>,
    pub tolerance: Option<u8>,
}

impl ToolPreset {
    fn capture(tool: &mut dyn Tool) -> Self {
        let id = tool.id();
        let settings = tool.settings();
        Self {
            id,
            brush: settings.brush.map(|brush| brush.clone()),
            freehand: settings.freehand.map(|freehand| *freehand),
            dynamics: settings.dynamics.map(|dynamics| *dynamics),
            ink: settings.ink.map(|ink| match ink {
                ToolInk::Paint(options) => PresetInk::Paint(*options),
                ToolInk::Effect(opacity) => PresetInk::Effect(*opacity),
            }),
            tolerance: settings.tolerance.map(|tolerance| *tolerance),
        }
    }

    /// Copies these settings onto `tool`, where it has them.
    fn apply(&self, tool: &mut dyn Tool) {
        let settings = tool.settings();
        if let (Some(target), Some(brush)) = (settings.brush, &self.brush) {
            target.clone_from(brush);
        }
        if let (Some(target), Some(freehand)) = (settings.freehand, self.freehand) {
            *target = freehand;
        }
        if let (Some(target), Some(dynamics)) = (settings.dynamics, self.dynamics) {
            *target = dynamics;
        }
        match (settings.ink, self.ink) {
            (Some(ToolInk::Paint(target)), Some(PresetInk::Paint(options))) => *target = options,
            (Some(ToolInk::Paint(target)), Some(PresetInk::Effect(opacity))) => {
                target.opacity = opacity;
            }
            (Some(ToolInk::Effect(target)), Some(PresetInk::Paint(options))) => {
                *target = options.opacity;
            }
            (Some(ToolInk::Effect(target)), Some(PresetInk::Effect(opacity))) => *target = opacity,
            _ => {}
        }
        if let (Some(target), Some(tolerance)) = (settings.tolerance, self.tolerance) {
            *target = tolerance;
        }
    }
}

/// Every tool's settings, the active tool and the colors.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolPresets {
    pub foreground: Rgba,
    pub background: Rgba,
    /// The active tool's ID.
    pub active: &'static str,
    pub tools: Vec<ToolPreset>,
}

impl Default for ToolPresets {
    /// The built-in tools as they start, with the pencil active and
    /// LibreSprite's default colors: a white foreground on black.
    fn default() -> Self {
        Self::capture(&mut super::all(), 0, [255, 255, 255, 255], [0, 0, 0, 255])
    }
}

impl ToolPresets {
    /// Reads the settings of `tools`, of which `active` is the index of the
    /// active one.
    pub fn capture(
        tools: &mut [Box<dyn Tool>],
        active: usize,
        foreground: Rgba,
        background: Rgba,
    ) -> Self {
        Self {
            foreground,
            background,
            active: tools.get(active).map_or("pencil", |tool| tool.id()),
            tools: tools
                .iter_mut()
                .map(|tool| ToolPreset::capture(tool.as_mut()))
                .collect(),
        }
    }

    /// Gives `tool` the settings captured for its ID. A tool that was not
    /// captured keeps its own.
    pub fn apply(&self, tool: &mut dyn Tool) {
        if let Some(preset) = self.tools.iter().find(|preset| preset.id == tool.id()) {
            preset.apply(tool);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Brush as BrushTool, PaintBucket};
    use pixelee_core::{BrushType, InkType};

    #[test]
    fn captured_settings_apply_to_fresh_tools_by_id() {
        let mut tools = super::super::all();
        let pencil = tools.iter_mut().find(|tool| tool.id() == "pencil").unwrap();
        let settings = pencil.settings();
        *settings.brush.unwrap() = Brush::new(BrushType::Square, 5, 0);
        *settings.freehand.unwrap() = FreehandAlgorithm::Dots;
        let mut dynamics = crate::tools::Dynamics::default();
        dynamics.set_size(crate::tools::DynamicsSource::Pressure);
        dynamics.set_stabilizer(true);
        *settings.dynamics.unwrap() = dynamics;
        let Some(ToolInk::Paint(ink)) = settings.ink else {
            panic!("the pencil has a paint ink");
        };
        *ink = InkOptions {
            ink: InkType::LockAlpha,
            opacity: 99,
        };
        let bucket = tools
            .iter_mut()
            .find(|tool| tool.id() == "paint_bucket")
            .unwrap();
        *bucket.settings().tolerance.unwrap() = 40;
        let active = tools.iter().position(|tool| tool.id() == "eraser").unwrap();
        let presets = ToolPresets::capture(&mut tools, active, [1, 2, 3, 255], [4, 5, 6, 255]);
        assert_eq!(presets.active, "eraser");
        assert_eq!(presets.foreground, [1, 2, 3, 255]);
        assert_eq!(presets.background, [4, 5, 6, 255]);

        let mut pencil = BrushTool::pencil();
        presets.apply(&mut pencil);
        let settings = pencil.settings();
        let brush = settings.brush.unwrap();
        assert_eq!((brush.kind(), brush.size()), (BrushType::Square, 5));
        assert_eq!(*settings.freehand.unwrap(), FreehandAlgorithm::Dots);
        assert_eq!(pencil.dynamics(), dynamics);
        let mut bucket = PaintBucket::default();
        presets.apply(&mut bucket);
        assert_eq!(bucket.tolerance(), 40);
        // The eraser was not changed, so it keeps its defaults.
        let mut eraser = BrushTool::eraser();
        presets.apply(&mut eraser);
        assert_eq!(eraser.settings().brush.unwrap().size(), 1);
        assert_eq!(eraser.dynamics(), crate::tools::Dynamics::default());
    }

    #[test]
    fn apply_copies_the_ink_and_its_opacity() {
        let mut tools = super::super::all();
        let pencil = tools.iter_mut().find(|tool| tool.id() == "pencil").unwrap();
        if let Some(ToolInk::Paint(ink)) = pencil.settings().ink {
            *ink = InkOptions {
                ink: InkType::AlphaCompositing,
                opacity: 77,
            };
        }
        let blur = tools.iter_mut().find(|tool| tool.id() == "blur").unwrap();
        if let Some(ToolInk::Effect(opacity)) = blur.settings().ink {
            *opacity = 12;
        }
        let presets = ToolPresets::capture(&mut tools, 0, [0; 4], [0; 4]);
        let mut pencil = BrushTool::pencil();
        presets.apply(&mut pencil);
        assert_eq!(
            pencil.ink(),
            InkOptions {
                ink: InkType::AlphaCompositing,
                opacity: 77
            }
        );
        let mut blur = BrushTool::blur();
        presets.apply(&mut blur);
        let Some(ToolInk::Effect(opacity)) = blur.settings().ink else {
            panic!("blur has an effect ink");
        };
        assert_eq!(*opacity, 12);
    }

    #[test]
    fn default_presets_start_with_the_pencil_and_libresprite_colors() {
        let presets = ToolPresets::default();
        assert_eq!(presets.active, "pencil");
        assert_eq!(presets.foreground, [255, 255, 255, 255]);
        assert_eq!(presets.background, [0, 0, 0, 255]);
        assert_eq!(presets.tools.len(), super::super::all().len());
    }
}
