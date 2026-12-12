// SPDX-License-Identifier: GPL-2.0-only

use crate::command::{Command, CommandSpec};
use egui::{Button, Context, Response, Role, Ui, Vec2, WidgetInfo};

pub(crate) fn icon_button(ui: &mut Ui, icon: &str, label: &str, description: &str) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let icon = if ui.fonts_mut(|fonts| fonts.has_glyphs(&font, icon)) {
        icon
    } else {
        label
    };
    let response = ui.add(Button::new(icon).min_size(Vec2::splat(28.0)));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), description));
    response.on_hover_text(description)
}

pub(crate) fn command_button(ui: &mut Ui, spec: &CommandSpec) -> Response {
    let (icon, description) = match spec.command {
        Command::New => ("+", "New sprite: create a blank document"),
        Command::Open => ("📂", "Open a sprite or image from disk"),
        Command::Save => ("💾", "Save the current document"),
        Command::Script => ("▷", "Run a script in the editor"),
        Command::ExportPng => ("⇧", "Export the current frame as a PNG"),
        Command::Redo => ("↪", "Redo the last undone edit"),
        Command::Undo => ("↩", "Undo the last edit"),
        _ => return ui.button(spec.label).on_hover_text(spec.label),
    };
    icon_button(ui, icon, spec.label, description)
}

pub(crate) fn about(ctx: &Context, open: &mut bool) {
    if !*open {
        return;
    }
    egui::Window::new("About Pixelee Studio")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.heading(crate::NAME);
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.label("Built on LibreSprite and the original Aseprite project.");
            ui.hyperlink_to(
                "Source and license",
                "https://github.com/leeroyarin/LibreSprite",
            );
        });
}

use pixelee_core::{Depth, MAX_IMAGE_DIMENSION, PaletteEntry, Sprite};

#[derive(Clone, Copy)]
pub(crate) struct NewSprite {
    width: u16,
    height: u16,
    depth: Depth,
}

impl NewSprite {
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            depth: Depth::Rgba,
        }
    }

    pub(crate) fn sprite(self) -> pixelee_core::Result<Sprite> {
        let mut sprite = Sprite::blank(self.width, self.height, self.depth)?;
        if self.depth == Depth::Indexed {
            let palette = crate::color::COLORS.map(|color| PaletteEntry { color, name: None });
            sprite.palettes.insert(0, palette.to_vec());
        }
        Ok(sprite)
    }
}

pub(crate) fn new_sprite(ctx: &Context, pending: &mut Option<NewSprite>) -> Option<NewSprite> {
    let draft = pending.as_mut()?;
    let mut submitted = false;
    let mut cancelled = false;
    let response = egui::Modal::new(egui::Id::unique("new_sprite")).show(ctx, |ui| {
        ui.heading("New sprite");
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(
                egui::DragValue::new(&mut draft.width)
                    .range(1..=MAX_IMAGE_DIMENSION)
                    .suffix(" px"),
            );
            ui.label("Height");
            ui.add(
                egui::DragValue::new(&mut draft.height)
                    .range(1..=MAX_IMAGE_DIMENSION)
                    .suffix(" px"),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Color mode");
            ui.selectable_value(&mut draft.depth, Depth::Rgba, "RGB");
            ui.selectable_value(&mut draft.depth, Depth::Grayscale, "Grayscale");
            ui.selectable_value(&mut draft.depth, Depth::Indexed, "Indexed");
        });
        submitted = icon_button(ui, "+", "Create", "Create sprite with these settings").clicked();
        if icon_button(ui, "×", "Cancel", "Cancel sprite creation").clicked() {
            cancelled = true;
        }
    });
    if submitted {
        pending.take()
    } else {
        if cancelled || response.should_close() {
            *pending = None;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_sprite_preserves_size_and_color_mode_and_validates_dimensions() {
        for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
            let mut draft = NewSprite::new(42, 17);
            draft.depth = depth;
            let sprite = draft.sprite().unwrap();
            assert_eq!((sprite.width, sprite.height, sprite.depth), (42, 17, depth));
            assert_eq!(sprite.frames().len(), 1);
            assert_eq!(sprite.layers().len(), 1);
            assert_eq!(sprite.palette(0).is_empty(), depth != Depth::Indexed);
        }
        assert!(NewSprite::new(0, 17).sprite().is_err());
    }
}
