// SPDX-License-Identifier: GPL-2.0-only

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Theme {
    #[default]
    Pixelee,
    Dark,
    Light,
    LibreSprite,
}

impl Theme {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pixelee => "Pixelee",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::LibreSprite => "LibreSprite",
        }
    }

    pub(crate) fn from_name(value: Option<&str>) -> Self {
        match value {
            Some("Dark") => Self::Dark,
            Some("Light") => Self::Light,
            Some("LibreSprite") => Self::LibreSprite,
            _ => Self::Pixelee,
        }
    }
}

use crate::command::COMMANDS;
use std::collections::BTreeMap;

// Missing entries use the profile default. An explicit null disables the command shortcut.
pub(crate) type Bindings = BTreeMap<String, Option<String>>;

pub(crate) struct Draft {
    pub(crate) preferences: Preferences,
    pub(crate) bindings: Bindings,
    selected: usize,
    shortcut_page: bool,
    recording: bool,
}

impl Draft {
    pub(crate) fn new(preferences: Preferences, bindings: Bindings) -> Self {
        Self {
            preferences,
            bindings,
            selected: 0,
            shortcut_page: false,
            recording: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub(crate) dimensions: (u16, u16),
    pub(crate) zoom: f32,
    pub(crate) onion: bool,
    pub(crate) range_transforms: bool,
    pub(crate) theme: Theme,
    pub(crate) timeline: crate::timeline::DisplayOptions,
    pub(crate) playback: crate::timeline::PlaybackOptions,
    pub(crate) recovery: pixelee_editor::recovery::RecoveryConfig,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dimensions: (32, 32),
            zoom: 8.0,
            onion: false,
            range_transforms: true,
            theme: Theme::Pixelee,
            timeline: Default::default(),
            playback: Default::default(),
            recovery: Default::default(),
        }
    }
}

pub(crate) fn show(
    ctx: &egui::Context,
    pending: &mut Option<Draft>,
    imported_skin: bool,
) -> Option<Draft> {
    let modal = pending.as_mut()?;
    let response = egui::Modal::new(egui::Id::unique("preferences")).show(ctx, |ui| {
        ui.heading("Preferences");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut modal.shortcut_page, false, "General");
            ui.selectable_value(&mut modal.shortcut_page, true, "Shortcuts");
        });
        if modal.shortcut_page {
            shortcut_editor(ui, modal);
        } else {
            general(ui, &mut modal.preferences, imported_skin);
        }
        ui.horizontal(|ui| {
            let apply = crate::dialogs::icon_button(ui, "✓", "Apply", "Save and apply preferences")
                .clicked();
            let cancel = crate::dialogs::icon_button(
                ui,
                "×",
                "Cancel",
                "Close without changing preferences",
            )
            .clicked();
            (apply, cancel)
        })
        .inner
    });
    let (apply, cancel) = response.inner;
    if apply {
        pending.take()
    } else {
        if cancel || response.should_close() {
            *pending = None;
        }
        None
    }
}

fn general(ui: &mut egui::Ui, draft: &mut Preferences, imported_skin: bool) {
    ui.horizontal(|ui| {
        ui.label("Theme");
        for theme in [Theme::Pixelee, Theme::Dark, Theme::Light] {
            ui.selectable_value(&mut draft.theme, theme, theme.name());
        }
        if imported_skin {
            ui.selectable_value(
                &mut draft.theme,
                Theme::LibreSprite,
                Theme::LibreSprite.name(),
            )
            .on_hover_text("Use the colors from your imported LibreSprite skin.");
        }
    });
    ui.horizontal(|ui| {
        ui.label("New sprite width");
        ui.add(
            egui::DragValue::new(&mut draft.dimensions.0)
                .range(1..=2048)
                .suffix(" px"),
        );
        ui.label("Height");
        ui.add(
            egui::DragValue::new(&mut draft.dimensions.1)
                .range(1..=2048)
                .suffix(" px"),
        );
    });
    ui.horizontal(|ui| {
        ui.label("Zoom");
        ui.add(
            egui::DragValue::new(&mut draft.zoom)
                .range(crate::view::MIN_ZOOM..=crate::view::MAX_ZOOM)
                .suffix("×"),
        )
        .on_hover_text("Set the active view and default zoom for new views.");
        ui.checkbox(&mut draft.onion, "Onion skin")
            .on_hover_text("Show nearby animation frames around the current frame.");
    });
    ui.checkbox(&mut draft.range_transforms, "Transform timeline ranges")
        .on_hover_text(
            "Apply flips, rotations and other transforms to the selected timeline range.",
        );
    ui.separator();
    ui.checkbox(
        &mut draft.recovery.enabled,
        "Automatically save recovery data",
    )
    .on_hover_text("Periodically snapshot edited sprites for crash recovery.");
    ui.add_enabled_ui(draft.recovery.enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label("Save every");
            let mut mins = (draft.recovery.period_seconds / 60).max(1) as u16;
            if ui
                .add(
                    egui::DragValue::new(&mut mins)
                        .range(1..=1440)
                        .suffix(" min"),
                )
                .changed()
            {
                draft.recovery.period_seconds = u64::from(mins) * 60;
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut draft.recovery.keep_edited_sprite_data,
                "Keep edited sprite data for",
            );
            ui.add_enabled(
                draft.recovery.keep_edited_sprite_data,
                egui::DragValue::new(&mut draft.recovery.keep_edited_days)
                    .range(0..=365)
                    .suffix(" days"),
            );
        });
    });
    ui.horizontal(|ui| {
        ui.checkbox(
            &mut draft.recovery.keep_closed_in_memory,
            "Keep closed sprites in memory for",
        );
        ui.add_enabled(
            draft.recovery.keep_closed_in_memory,
            egui::DragValue::new(&mut draft.recovery.keep_closed_minutes)
                .range(0..=1440)
                .suffix(" min"),
        );
    });
}

fn shortcut_editor(ui: &mut egui::Ui, draft: &mut Draft) {
    let spec = &COMMANDS[draft.selected];
    egui::ComboBox::from_id_salt("shortcut-command")
        .selected_text(spec.label)
        .show_ui(ui, |ui| {
            for (index, command) in COMMANDS.iter().enumerate() {
                ui.selectable_value(&mut draft.selected, index, command.label);
            }
        });
    let action = COMMANDS[draft.selected].legacy_id;
    if draft.recording {
        let pressed = ui.input_mut(|input| {
            let index = input.events.iter().position(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })?;
            match input.events.remove(index) {
                egui::Event::Key { key, modifiers, .. } => Some((key, modifiers)),
                _ => None,
            }
        });
        if let Some((key, modifiers)) = pressed {
            if key != egui::Key::Escape {
                let mut text = String::new();
                for (pressed, name) in [
                    (modifiers.ctrl, "Ctrl+"),
                    (modifiers.mac_cmd, "Cmd+"),
                    (modifiers.alt, "Alt+"),
                    (modifiers.shift, "Shift+"),
                ] {
                    if pressed {
                        text.push_str(name);
                    }
                }
                text.push_str(key.name());
                draft.bindings.insert(action.into(), Some(text));
            }
            draft.recording = false;
        }
    }
    ui.horizontal(|ui| {
        let label = match draft.bindings.get(action) {
            Some(Some(binding)) => binding,
            Some(None) => "Disabled",
            None => "Profile default",
        };
        let label = if draft.recording {
            "Press a shortcut"
        } else {
            label
        };
        if ui
            .button(label)
            .on_hover_text("Record a new shortcut. Press Escape to stop recording.")
            .clicked()
        {
            draft.recording = !draft.recording;
        }
        if crate::dialogs::icon_button(ui, "×", "Disable", "Disable this command shortcut")
            .clicked()
        {
            draft.bindings.insert(action.into(), None);
        }
        if crate::dialogs::icon_button(ui, "↺", "Reset", "Restore the profile shortcut").clicked()
        {
            draft.bindings.remove(action);
        }
    });
}
