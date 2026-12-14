// SPDX-License-Identifier: GPL-2.0-only

use crate::{Result, command::Command};
use egui::{Color32, Painter, Rect, Stroke, StrokeKind, Vec2};
use pixelee_core::{Brush, BrushType, Sprite};
use pixelee_editor::Document;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Mode {
    #[default]
    Normal,
    ContextAndTimeline,
    Canvas,
}

impl Mode {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Normal => Self::ContextAndTimeline,
            Self::ContextAndTimeline => Self::Canvas,
            Self::Canvas => Self::Normal,
        }
    }

    pub(super) fn shows_chrome(self) -> bool {
        self == Self::Normal
    }

    pub(super) fn shows_context(self) -> bool {
        self != Self::Canvas
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Overlays {
    brush: bool,
    layer: bool,
    selection: bool,
}

impl Default for Overlays {
    fn default() -> Self {
        Self {
            brush: true,
            layer: false,
            selection: true,
        }
    }
}

impl Overlays {
    pub(super) fn enabled(self, command: Command) -> Option<bool> {
        match command {
            Command::ShowBrushPreview => Some(self.brush),
            Command::ShowLayerEdges => Some(self.layer),
            Command::ShowSelectionEdges => Some(self.selection),
            _ => None,
        }
    }

    pub(super) fn toggle(&mut self, command: Command) {
        match command {
            Command::ShowBrushPreview => self.brush = !self.brush,
            Command::ShowLayerEdges => self.layer = !self.layer,
            Command::ShowSelectionEdges => self.selection = !self.selection,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Preferences {
    timeline_right: bool,
    toolbar_left: bool,
    touchbar_right: bool,
    touchbar_visible: bool,
    extras: bool,
    overlays: Overlays,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            timeline_right: false,
            toolbar_left: false,
            touchbar_right: false,
            touchbar_visible: false,
            extras: true,
            overlays: Overlays::default(),
        }
    }
}

impl Preferences {
    const FILE: &str = "workspace-layout.json";

    pub(super) fn load(directory: &Path) -> Result<Self> {
        let value: Value = match std::fs::read(directory.join(Self::FILE)) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let flag = |key: &str, default| value[key].as_bool().unwrap_or(default);
        Ok(Self {
            timeline_right: flag("timeline_right", false),
            toolbar_left: flag("toolbar_left", false),
            touchbar_right: flag("touchbar_right", false),
            touchbar_visible: flag("touchbar_visible", false),
            extras: flag("extras", true),
            overlays: Overlays {
                brush: flag("brush_preview", true),
                layer: flag("layer_edges", false),
                selection: flag("selection_edges", true),
            },
        })
    }

    pub(super) fn save(self, directory: &Path) -> Result<()> {
        let data = serde_json::to_vec_pretty(&json!({
            "timeline_right": self.timeline_right,
            "toolbar_left": self.toolbar_left,
            "touchbar_right": self.touchbar_right,
            "touchbar_visible": self.touchbar_visible,
            "extras": self.extras,
            "brush_preview": self.overlays.brush,
            "layer_edges": self.overlays.layer,
            "selection_edges": self.overlays.selection,
        }))?;
        pixelee_codecs::atomic_write(&directory.join(Self::FILE), |file| {
            file.write_all(&data)?;
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn enabled(self, command: Command) -> Option<bool> {
        match command {
            Command::AlternateTimeline => Some(self.timeline_right),
            Command::AlternateToolbar => Some(self.toolbar_left),
            Command::AlternateTouchbar => Some(self.touchbar_right),
            Command::ToggleTouchbar => Some(self.touchbar_visible),
            Command::ShowExtras => Some(self.extras),
            _ => None,
        }
    }

    pub(super) fn toggle(&mut self, command: Command) {
        match command {
            Command::AlternateTimeline => self.timeline_right = !self.timeline_right,
            Command::AlternateToolbar => self.toolbar_left = !self.toolbar_left,
            Command::AlternateTouchbar => self.touchbar_right = !self.touchbar_right,
            Command::ToggleTouchbar => self.touchbar_visible = !self.touchbar_visible,
            Command::ShowExtras => self.extras = !self.extras,
            _ => {}
        }
    }

    pub(super) fn overlays(self) -> Overlays {
        self.overlays
    }

    pub(super) fn remember_overlay(&mut self, command: Command, overlays: Overlays) {
        match command {
            Command::ShowBrushPreview => self.overlays.brush = overlays.brush,
            Command::ShowLayerEdges => self.overlays.layer = overlays.layer,
            Command::ShowSelectionEdges => self.overlays.selection = overlays.selection,
            _ => {}
        }
    }

    pub(super) fn timeline_panel(self) -> egui::Panel {
        if self.timeline_right {
            egui::Panel::right("timeline_vertical").default_size(320.0)
        } else {
            egui::Panel::bottom("timeline").default_size(142.0)
        }
        .resizable(true)
    }

    pub(super) fn touchbar_panel(self) -> egui::Panel {
        if self.touchbar_right {
            egui::Panel::right("touchbar_right")
        } else {
            egui::Panel::left("touchbar_left")
        }
        .resizable(false)
    }
}

// The source Touch Bar is an on-screen strip of shortcuts.
pub(super) const TOUCH_COMMANDS: [(Command, &str); 8] = [
    (Command::Undo, "↶"),
    (Command::Redo, "↷"),
    (Command::AddLayer, "⊞"),
    (Command::PreviousLayer, "↑"),
    (Command::NextLayer, "↓"),
    (Command::AddFrame, "+"),
    (Command::Playback, "▶"),
    (Command::Timeline, "▤"),
];

fn cel_size(sprite: &Sprite, frame: u16, layer: pixelee_core::LayerId) -> Option<Vec2> {
    if let Some(image) = sprite.image(frame, layer) {
        return Some(Vec2::new(
            f32::from(image.width()),
            f32::from(image.height()),
        ));
    }
    let map = sprite.tilemap(frame, layer)?;
    let index = sprite.layer(layer)?.tileset()? as usize;
    let tileset = sprite.tileset(index)?;
    Some(Vec2::new(
        f32::from(map.width()) * f32::from(tileset.tile_width()),
        f32::from(map.height()) * f32::from(tileset.tile_height()),
    ))
}

pub(super) fn layer_edge(document: &Document, canvas: Rect, scale: Vec2) -> Option<Rect> {
    let layer = document.layer()?;
    let sprite = document.sprite();
    let frame = document.frame();
    let cel = sprite.cel(frame, layer)?;
    let cel_dim = cel_size(sprite, frame, layer)?;
    Some(Rect::from_min_size(
        canvas.min + Vec2::new(f32::from(cel.x) * scale.x, f32::from(cel.y) * scale.y),
        Vec2::new(cel_dim.x * scale.x, cel_dim.y * scale.y),
    ))
}

pub(super) fn brush_preview(
    painter: &Painter,
    canvas: Rect,
    pixel: (i32, i32),
    scale: Vec2,
    brush: Option<&Brush>,
    color: Color32,
) {
    let bounds = brush.map_or(
        pixelee_core::Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        },
        Brush::bounds,
    );
    let rect = Rect::from_min_size(
        canvas.min
            + Vec2::new(
                (pixel.0 + bounds.x) as f32 * scale.x,
                (pixel.1 + bounds.y) as f32 * scale.y,
            ),
        Vec2::new(f32::from(bounds.w) * scale.x, f32::from(bounds.h) * scale.y),
    );
    let stroke = Stroke::new(1.0, color);
    if bounds.w > 1 && brush.is_some_and(|brush| brush.kind() == BrushType::Circle) {
        painter.add(egui::Shape::ellipse_stroke(
            rect.center(),
            rect.size() / 2.0,
            stroke,
        ));
    } else {
        painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Inside);
    }
}

pub(super) fn is_command(command: Command) -> bool {
    matches!(
        command,
        Command::AdvancedMode
            | Command::AlternateTimeline
            | Command::AlternateToolbar
            | Command::AlternateTouchbar
            | Command::ToggleTouchbar
            | Command::ToggleFullscreen
            | Command::ShowBrushPreview
            | Command::ShowExtras
            | Command::ShowLayerEdges
            | Command::ShowSelectionEdges
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_advanced_mode_cycles_normal_context_and_canvas() {
        let normal = Mode::default();
        let context = normal.next();
        let canvas = context.next();
        assert!(normal.shows_chrome() && normal.shows_context());
        assert!(!context.shows_chrome() && context.shows_context());
        assert!(!canvas.shows_chrome() && !canvas.shows_context());
        assert_eq!(canvas.next(), normal);
    }

    #[test]
    fn layout_and_overlay_defaults_survive_profile_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::load(dir.path()).unwrap();
        assert_eq!(prefs, Preferences::default());
        for command in [
            Command::AlternateTimeline,
            Command::AlternateToolbar,
            Command::AlternateTouchbar,
            Command::ToggleTouchbar,
            Command::ShowExtras,
        ] {
            let before = prefs;
            prefs.toggle(command);
            assert_ne!(before.enabled(command), prefs.enabled(command));
            prefs.toggle(command);
            assert_eq!(before, prefs);
            prefs.toggle(command);
        }
        let untouched = prefs.overlays();
        let mut document = untouched;
        for command in [
            Command::ShowBrushPreview,
            Command::ShowLayerEdges,
            Command::ShowSelectionEdges,
        ] {
            document.toggle(command);
            prefs.remember_overlay(command, document);
            assert_ne!(untouched.enabled(command), document.enabled(command));
        }
        prefs.save(dir.path()).unwrap();
        assert_eq!(Preferences::load(dir.path()).unwrap(), prefs);
        std::fs::write(
            dir.path().join(Preferences::FILE),
            r#"{"toolbar_left":true}"#,
        )
        .unwrap();
        let old = Preferences::load(dir.path()).unwrap();
        assert_eq!(old.enabled(Command::AlternateToolbar), Some(true));
        assert_eq!(old.enabled(Command::ShowExtras), Some(true));
        assert_eq!(old.overlays(), Overlays::default());
    }
}
