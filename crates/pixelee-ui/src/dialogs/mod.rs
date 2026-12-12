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
