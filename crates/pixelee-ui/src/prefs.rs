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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NewSpriteProfile {
    #[default]
    Unspecified,
    Srgb,
    LinearSrgb,
}

impl NewSpriteProfile {
    const OPTIONS: [Self; 3] = [Self::Unspecified, Self::Srgb, Self::LinearSrgb];

    fn label(self) -> &'static str {
        match self {
            Self::Unspecified => "Unspecified",
            Self::Srgb => "sRGB",
            Self::LinearSrgb => "Linear sRGB",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::Srgb => "srgb",
            Self::LinearSrgb => "linear-srgb",
        }
    }

    pub(crate) fn from_key(key: Option<&str>) -> Self {
        Self::OPTIONS
            .into_iter()
            .find(|option| Some(option.key()) == key)
            .unwrap_or_default()
    }

    pub(crate) fn color_profile(self) -> Option<pixelee_core::ColorProfile> {
        use pixelee_core::ColorProfile;

        match self {
            Self::Unspecified => None,
            Self::Srgb => Some(ColorProfile::srgb()),
            Self::LinearSrgb => Some(ColorProfile::linear_srgb()),
        }
    }
}

use crate::command::COMMANDS;
use std::collections::BTreeMap;

// Missing entries use the profile default. An explicit null disables the shortcut.
pub(crate) type Bindings = BTreeMap<String, Option<String>>;

pub(crate) struct Draft {
    pub(crate) preferences: Preferences,
    pub(crate) bindings: Bindings,
    pub(crate) export_keys: bool,
    pub(crate) export_key_status: Option<String>,
    selected: usize,
    selected_tool: usize,
    tool_shortcuts: bool,
    shortcut_page: bool,
    recording: bool,
    recording_mouse: Option<ActionModifier>,
    shortcut_search: String,
    selection_binding: bool,
}

impl Draft {
    pub(crate) fn new(preferences: Preferences, bindings: Bindings) -> Self {
        Self {
            preferences,
            bindings,
            export_keys: false,
            export_key_status: None,
            selected: 0,
            selected_tool: 0,
            tool_shortcuts: false,
            shortcut_page: false,
            recording: false,
            recording_mouse: None,
            shortcut_search: String::new(),
            selection_binding: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub(crate) dimensions: (u16, u16),
    pub(crate) new_sprite_profile: NewSpriteProfile,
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
            new_sprite_profile: NewSpriteProfile::default(),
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
    tools: &[Box<dyn pixelee_editor::Tool>],
) -> Option<Draft> {
    let modal = pending.as_mut()?;
    let response = egui::Modal::new(egui::Id::unique("preferences")).show(ctx, |ui| {
        ui.heading("Preferences");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut modal.shortcut_page, false, "General");
            ui.selectable_value(&mut modal.shortcut_page, true, "Shortcuts");
        });
        if modal.shortcut_page {
            shortcut_editor(ui, modal, tools);
            if ui.button("Export key file").on_hover_text("Save compatible keyboard and pointer bindings to an Aseprite key file, preserving existing profile shortcuts.").clicked() {
                modal.export_keys = true;
            }
            if let Some(status) = &modal.export_key_status {
                ui.label(status);
            }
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
        ui.label("New sprite color profile");
        egui::ComboBox::from_id_salt("new_sprite_color_profile")
            .selected_text(draft.new_sprite_profile.label())
            .show_ui(ui, |ui| {
                for profile in NewSpriteProfile::OPTIONS {
                    ui.selectable_value(&mut draft.new_sprite_profile, profile, profile.label());
                }
            })
            .response
            .on_hover_text(
                "Assign this profile to new sprites. Existing sprites keep their profiles.",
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

pub(crate) fn selection_binding_id(action: &str) -> String {
    format!("Selection:{action}")
}

fn shortcut_editor(ui: &mut egui::Ui, draft: &mut Draft, tools: &[Box<dyn pixelee_editor::Tool>]) {
    let previous = (
        draft.tool_shortcuts,
        draft.selected,
        draft.selected_tool,
        draft.selection_binding,
    );
    ui.horizontal(|ui| {
        ui.selectable_value(&mut draft.tool_shortcuts, false, "Commands");
        ui.selectable_value(&mut draft.tool_shortcuts, true, "Tools");
    });
    ui.add(
        egui::TextEdit::singleline(&mut draft.shortcut_search)
            .hint_text("Search names or shortcuts"),
    );
    let query = draft.shortcut_search.trim().to_ascii_lowercase();
    if draft.tool_shortcuts {
        egui::ComboBox::from_id_salt("shortcut-tool")
            .selected_text(tools[draft.selected_tool].label())
            .show_ui(ui, |ui| {
                for (index, tool) in tools.iter().enumerate() {
                    let label = match draft.bindings.get(tool.id()) {
                        Some(binding) => binding.clone().unwrap_or_default(),
                        None => tool.key().to_string(),
                    };
                    if tool.label().to_ascii_lowercase().contains(&query)
                        || label.to_ascii_lowercase().contains(&query)
                    {
                        ui.selectable_value(&mut draft.selected_tool, index, tool.label());
                    }
                }
            });
    } else {
        ui.checkbox(
        &mut draft.selection_binding,
        "Selection tool with active selection",
    )
    .on_hover_text(
        "Set an override used while a selection tool is active and the document has a selection.",
    );
        let spec = &COMMANDS[draft.selected];
        egui::ComboBox::from_id_salt("shortcut-command")
            .selected_text(spec.label)
            .show_ui(ui, |ui| {
                for (index, command) in COMMANDS.iter().enumerate() {
                    if command.label.to_ascii_lowercase().contains(&query)
                        || shortcut_labels(command, &draft.bindings, draft.selection_binding)
                            .iter()
                            .any(|label| label.to_ascii_lowercase().contains(&query))
                    {
                        ui.selectable_value(&mut draft.selected, index, command.label);
                    }
                }
            });
    }
    if previous
        != (
            draft.tool_shortcuts,
            draft.selected,
            draft.selected_tool,
            draft.selection_binding,
        )
    {
        draft.recording = false;
    }
    let legacy_id = if draft.tool_shortcuts {
        tools[draft.selected_tool].id()
    } else {
        COMMANDS[draft.selected].legacy_id
    };
    let selection_id = selection_binding_id(legacy_id);
    let action = if !draft.tool_shortcuts && draft.selection_binding {
        selection_id.as_str()
    } else {
        legacy_id
    };
    if draft.recording {
        let pressed = ui.input_mut(|input| {
            let index = input.events.iter().position(|event| {
                (!draft.tool_shortcuts || wheel_binding(event).is_none())
                    && recorded_binding(event).is_some()
            })?;
            recorded_binding(&input.events.remove(index))
        });
        if let Some(binding) = pressed {
            if let Some(binding) = binding {
                draft.bindings.insert(action.into(), Some(binding));
            }
            draft.recording = false;
        }
    }
    if let Some(Some(binding)) = draft.bindings.get(action) {
        for spec in COMMANDS.iter().filter(|spec| spec.legacy_id != legacy_id) {
            if shortcut_labels(
                spec,
                &draft.bindings,
                !draft.tool_shortcuts && draft.selection_binding,
            )
            .iter()
            .any(|label| label.eq_ignore_ascii_case(binding))
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Also assigned to {}", spec.label),
                );
            }
        }
    }
    ui.horizontal(|ui| {
        let label = match draft.bindings.get(action) {
            Some(Some(binding)) => binding,
            Some(None) => "Disabled",
            None => "Profile default",
        };
        let label = if draft.recording {
            if draft.tool_shortcuts {
                "Press a key or side button"
            } else {
                "Press a key, side button, or scroll the wheel"
            }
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
        if crate::dialogs::icon_button(ui, "×", "Disable", "Disable this shortcut").clicked() {
            draft.bindings.insert(action.into(), None);
        }
        if crate::dialogs::icon_button(ui, "↺", "Reset", "Restore the profile shortcut").clicked()
        {
            draft.bindings.remove(action);
        }
    });
    ui.separator();
    for (target, label) in DragValue::OPTIONS {
        let current = draft.bindings.get(target.id()).cloned();
        ui.label(label);
        egui::ComboBox::from_id_salt(target.id())
            .selected_text(profile_binding_label(current.as_ref()))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(current.is_none(), "Use key file")
                    .clicked()
                {
                    draft.bindings.remove(target.id());
                }
                if ui
                    .selectable_label(current == Some(None), "Disabled")
                    .clicked()
                {
                    draft.bindings.insert(target.id().into(), None);
                }
                for binding in [
                    "Ctrl+Alt+Horizontal",
                    "Ctrl+Alt+Vertical",
                    "Alt+Shift+Horizontal",
                    "Alt+Shift+Vertical",
                ] {
                    if ui
                        .selectable_label(
                            current.as_ref().and_then(Option::as_deref) == Some(binding),
                            binding,
                        )
                        .clicked()
                    {
                        draft
                            .bindings
                            .insert(target.id().into(), Some(binding.into()));
                    }
                }
            })
            .response
            .on_hover_text("Hold the modifiers and move the pointer over the canvas.");
        if let Some(binding) = current.as_ref().and_then(Option::as_deref)
            && DragValue::OPTIONS.iter().any(|(other, _)| {
                *other != target
                    && draft.bindings.get(other.id()).and_then(Option::as_deref) == Some(binding)
            })
        {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "This motion is also assigned to another value",
            );
        }
    }
    ui.separator();
    for (tool, label, tooltip) in [
        (
            QuickTool::Eyedropper,
            "Quick eyedropper",
            "Hold the shortcut when pressing on the canvas to sample color.",
        ),
        (
            QuickTool::Move,
            "Quick move",
            "Hold the shortcut at the start of a drag to move the cel or timeline selection.",
        ),
        (
            QuickTool::Hand,
            "Quick hand",
            "Hold the shortcut at the start of a drag to pan the canvas. A Space tap can still control playback.",
        ),
    ] {
        let id = tool.binding_id();
        let default = tool.legacy_default();
        ui.label(label);
        let active = draft.bindings.get(id).cloned();
        egui::ComboBox::from_id_salt(id)
            .selected_text(profile_binding_label(active.as_ref()))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(active.is_none(), "Use key file")
                    .clicked()
                {
                    draft.bindings.remove(id);
                }
                if ui
                    .selectable_label(active == Some(None), "Disabled")
                    .clicked()
                {
                    draft.bindings.insert(id.into(), None);
                }
                let alternate = (tool == QuickTool::Hand).then_some("F6");
                for chord in std::iter::once(default).chain(alternate) {
                    if ui
                        .selectable_label(
                            active.as_ref().and_then(Option::as_deref) == Some(chord),
                            chord,
                        )
                        .clicked()
                    {
                        draft.bindings.insert(id.into(), Some(chord.into()));
                    }
                }
            })
            .response
            .on_hover_text(tooltip);
    }
    if let Some(action) = draft.recording_mouse {
        let binding = ui.input_mut(|input| {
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
            recorded_binding(&input.events.remove(index))
        });
        if let Some(binding) = binding {
            draft.recording_mouse = None;
            if let Some(binding) = binding
                && crate::profile::action_modifier_shortcut(action, &binding).is_some()
            {
                draft
                    .bindings
                    .insert(action.binding_id().into(), Some(binding));
            }
        }
    }
    ui.collapsing("Action modifiers", |ui| {
        for action in ActionModifier::ALL {
            let (_, label, default) = action.details();
            let id = action.binding_id();
            let active = draft.bindings.get(id).cloned();
            ui.horizontal(|ui| {
                ui.label(label);
                egui::ComboBox::from_id_salt(id)
                    .selected_text(profile_binding_label(active.as_ref()))
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(active.is_none(), "Use key file")
                            .clicked()
                        {
                            draft.bindings.remove(id);
                        }
                        if ui
                            .selectable_label(active == Some(None), "Disabled")
                            .clicked()
                        {
                            draft.bindings.insert(id.into(), None);
                        }
                        if action.mouse_button().is_some() {
                            let recording = draft.recording_mouse == Some(action);
                            let label = if recording {
                                "Press a key or Escape"
                            } else {
                                "Record shortcut"
                            };
                            if ui.button(label).clicked() {
                                draft.recording = false;
                                draft.recording_mouse = Some(action);
                            }
                            return;
                        }
                        for chord in [
                            "Ctrl",
                            "Cmd",
                            "Alt",
                            "Shift",
                            "Space",
                            "Shift+Alt",
                            "Ctrl+Shift",
                        ] {
                            if ui
                                .selectable_label(
                                    active.as_ref().and_then(Option::as_deref) == Some(chord),
                                    chord,
                                )
                                .clicked()
                            {
                                draft.bindings.insert(id.into(), Some(chord.into()));
                            }
                        }
                    })
                    .response
                    .on_hover_text(if default.is_empty() {
                        "Press the shortcut over the canvas. Release the key to release the button."
                            .to_owned()
                    } else {
                        format!("Hold the shortcut during the gesture. Default: {default}.")
                    });
            });
        }
    });
}

fn profile_binding_label(binding: Option<&Option<String>>) -> &str {
    match binding {
        Some(Some(label)) => label,
        Some(None) => "Disabled",
        None => "Use key file",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickTool {
    Eyedropper,
    Move,
    Hand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionModifier {
    CopySelection,
    AddSelection,
    SubtractSelection,
    LockAxis,
    SnapToGrid,
    AutoSelectLayer,
    MoveOrigin,
    StraightLine,
    LeftMouseButton,
    RightMouseButton,
    AngleSnap,
    MaintainAspect,
    ScaleFromPivot,
    SquareAspect,
    DrawFromCenter,
}

impl ActionModifier {
    pub(crate) const ALL: [Self; 15] = [
        Self::CopySelection,
        Self::AddSelection,
        Self::SubtractSelection,
        Self::LockAxis,
        Self::SnapToGrid,
        Self::AutoSelectLayer,
        Self::MoveOrigin,
        Self::StraightLine,
        Self::LeftMouseButton,
        Self::RightMouseButton,
        Self::AngleSnap,
        Self::MaintainAspect,
        Self::ScaleFromPivot,
        Self::SquareAspect,
        Self::DrawFromCenter,
    ];

    pub(crate) fn binding_id(self) -> &'static str {
        match self {
            // The persistent grid toggle already uses the command ID.
            Self::SnapToGrid => "Action:SnapToGrid",
            _ => self.details().0,
        }
    }

    pub(crate) fn mouse_button(self) -> Option<egui::PointerButton> {
        match self {
            Self::LeftMouseButton => Some(egui::PointerButton::Primary),
            Self::RightMouseButton => Some(egui::PointerButton::Secondary),
            _ => None,
        }
    }

    pub(crate) fn details(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::CopySelection => ("CopySelection", "Copy selection while moving", "Ctrl"),
            Self::AddSelection => ("AddSelection", "Add to selection", "Shift"),
            Self::SubtractSelection => {
                ("SubtractSelection", "Subtract from selection", "Shift+Alt")
            }
            Self::LockAxis => ("LockAxis", "Lock movement to one axis", "Shift"),
            Self::SnapToGrid => ("SnapToGrid", "Snap moved selection to grid", "Alt"),
            Self::AutoSelectLayer => (
                "AutoSelectLayer",
                "Select layer at start of Move",
                if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Ctrl"
                },
            ),
            Self::MoveOrigin => ("MoveOrigin", "Reposition shape while drawing", "Space"),
            Self::StraightLine => (
                "StraightLineFromLastPoint",
                "Start a line from the last drawing point",
                "Shift",
            ),
            Self::LeftMouseButton => ("LeftMouseButton", "Primary canvas button", ""),
            Self::RightMouseButton => ("RightMouseButton", "Secondary canvas button", ""),
            Self::AngleSnap => ("AngleSnap", "Snap rotation angle", "Shift"),
            Self::MaintainAspect => (
                "MaintainAspectRatio",
                "Maintain transform aspect ratio",
                "Shift",
            ),
            Self::ScaleFromPivot => ("ScaleFromCenter", "Scale from selection pivot", "Alt"),
            Self::SquareAspect => ("SquareAspect", "Constrain shape or line", "Shift"),
            Self::DrawFromCenter => ("DrawFromCenter", "Draw shape from center", "Ctrl"),
        }
    }
}

impl QuickTool {
    pub(crate) const OPTIONS: [Self; 3] = [Self::Eyedropper, Self::Move, Self::Hand];

    pub(crate) fn binding_id(self) -> &'static str {
        match self {
            Self::Eyedropper => "QuickEyedropper",
            Self::Move => "QuickMove",
            Self::Hand => "QuickHand",
        }
    }

    pub(crate) fn tool_id(self) -> &'static str {
        match self {
            Self::Eyedropper => "eyedropper",
            Self::Move => "move",
            Self::Hand => "hand",
        }
    }

    pub(crate) fn legacy_default(self) -> &'static str {
        match self {
            Self::Eyedropper => "Alt",
            Self::Move if cfg!(target_os = "macos") => "Cmd",
            Self::Move => "Ctrl",
            Self::Hand => "Space",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragValue {
    BrushSize,
    BrushAngle,
    Zoom,
}

impl DragValue {
    const OPTIONS: [(Self, &'static str); 3] = [
        (Self::BrushSize, "Drag brush size"),
        (Self::BrushAngle, "Drag brush angle"),
        (Self::Zoom, "Drag canvas zoom"),
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::BrushSize => "DragBrushSize",
            Self::BrushAngle => "DragBrushAngle",
            Self::Zoom => "DragCanvasZoom",
        }
    }
}

pub(crate) fn drag_value_delta(
    bindings: &Bindings,
    modifiers: egui::Modifiers,
    delta: egui::Vec2,
) -> Option<(DragValue, f32)> {
    let horizontal = format_binding(modifiers, "Horizontal");
    let vertical = format_binding(modifiers, "Vertical");
    DragValue::OPTIONS.iter().find_map(|&(target, _)| {
        let binding = bindings.get(target.id())?.as_deref()?;
        if binding == horizontal {
            Some((target, delta.x))
        } else if binding == vertical {
            Some((target, -delta.y))
        } else {
            None
        }
    })
}

pub(crate) fn wheel_binding(event: &egui::Event) -> Option<String> {
    let egui::Event::MouseWheel {
        delta,
        modifiers,
        source: egui::MouseWheelSource::Wheel,
        ..
    } = event
    else {
        return None;
    };
    let name = if delta.y.abs() >= delta.x.abs() && delta.y != 0.0 {
        if delta.y > 0.0 {
            "Wheel Up"
        } else {
            "Wheel Down"
        }
    } else if delta.x != 0.0 {
        if delta.x > 0.0 {
            "Wheel Right"
        } else {
            "Wheel Left"
        }
    } else {
        return None;
    };
    Some(format_binding(*modifiers, name))
}

pub(crate) fn format_binding(modifiers: egui::Modifiers, name: &str) -> String {
    let mut text = String::new();
    for (pressed, prefix) in [
        (modifiers.ctrl, "Ctrl+"),
        (modifiers.mac_cmd, "Cmd+"),
        (modifiers.alt, "Alt+"),
        (modifiers.shift, "Shift+"),
    ] {
        if pressed {
            text.push_str(prefix);
        }
    }
    text.push_str(name);
    text
}

pub(crate) fn mouse_binding(event: &egui::Event) -> Option<String> {
    let egui::Event::PointerButton {
        button,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    let name = match button {
        egui::PointerButton::Extra1 => "Mouse X1",
        egui::PointerButton::Extra2 => "Mouse X2",
        _ => return None,
    };
    Some(format_binding(*modifiers, name))
}

fn recorded_binding(event: &egui::Event) -> Option<Option<String>> {
    if let egui::Event::Key {
        key,
        pressed: true,
        repeat: false,
        modifiers,
        ..
    } = event
    {
        return Some((*key != egui::Key::Escape).then(|| format_binding(*modifiers, key.name())));
    }
    mouse_binding(event)
        .or_else(|| wheel_binding(event))
        .map(Some)
}

pub(crate) fn shortcut_labels(
    spec: &crate::command::CommandSpec,
    bindings: &Bindings,
    selection: bool,
) -> Vec<String> {
    use crate::command::Modifiers;
    let custom = selection
        .then(|| selection_binding_id(spec.legacy_id))
        .and_then(|key| bindings.get(&key))
        .or_else(|| bindings.get(spec.legacy_id));
    match custom {
        Some(binding) => binding.iter().cloned().collect(),
        None => {
            let primary = if cfg!(target_os = "macos") {
                "Cmd+"
            } else {
                "Ctrl+"
            };
            spec.shortcuts
                .iter()
                .map(|shortcut| {
                    let prefix = match shortcut.modifiers {
                        Modifiers::None => String::new(),
                        Modifiers::Primary => primary.to_owned(),
                        Modifiers::PrimaryShift => format!("{primary}Shift+"),
                        Modifiers::Shift => "Shift+".into(),
                        Modifiers::AltShift => "Alt+Shift+".into(),
                        Modifiers::PrimaryAlt => format!("{primary}Alt+"),
                        Modifiers::PrimaryAltShift => format!("{primary}Alt+Shift+"),
                    };
                    prefix + shortcut.key
                })
                .collect()
        }
    }
}

#[cfg(test)]
#[test]
fn shortcut_search_labels_include_modifiers_and_honor_overrides() {
    let save = COMMANDS
        .iter()
        .find(|spec| spec.command == crate::command::Command::Save)
        .unwrap();
    let mut bindings = Bindings::new();
    let expected = if cfg!(target_os = "macos") {
        "Cmd+S"
    } else {
        "Ctrl+S"
    };
    assert!(
        shortcut_labels(save, &bindings, false)
            .iter()
            .any(|label| label == expected)
    );
    bindings.insert(save.legacy_id.into(), Some("Shift+Mouse X2".into()));
    assert_eq!(shortcut_labels(save, &bindings, false), ["Shift+Mouse X2"]);
    bindings.insert(save.legacy_id.into(), None);
    assert!(shortcut_labels(save, &bindings, false).is_empty());
}

#[cfg(test)]
#[test]
fn wheel_and_brush_drag_match_modifiers_and_axes() {
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -1.0),
        modifiers: egui::Modifiers::SHIFT,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    assert_eq!(
        recorded_binding(&wheel),
        Some(Some("Shift+Wheel Down".into()))
    );
    let mut bindings = Bindings::new();
    let ctrl_alt = egui::Modifiers::CTRL | egui::Modifiers::ALT;
    let motion = egui::vec2(8.0, -12.0);
    assert_eq!(drag_value_delta(&bindings, ctrl_alt, motion), None);
    bindings.insert(
        DragValue::BrushSize.id().into(),
        Some("Ctrl+Alt+Horizontal".into()),
    );
    assert_eq!(
        drag_value_delta(&bindings, ctrl_alt, motion),
        Some((DragValue::BrushSize, 8.0))
    );
    assert_eq!(
        drag_value_delta(&bindings, ctrl_alt | egui::Modifiers::SHIFT, motion),
        None
    );
    bindings.insert(
        DragValue::BrushSize.id().into(),
        Some("Ctrl+Alt+Vertical".into()),
    );
    assert_eq!(
        drag_value_delta(&bindings, ctrl_alt, motion),
        Some((DragValue::BrushSize, 12.0))
    );
    bindings.remove(DragValue::BrushSize.id());
    bindings.insert(
        DragValue::BrushAngle.id().into(),
        Some("Ctrl+Alt+Horizontal".into()),
    );
    bindings.insert(
        DragValue::Zoom.id().into(),
        Some("Ctrl+Alt+Vertical".into()),
    );
    assert_eq!(
        drag_value_delta(&bindings, ctrl_alt, motion),
        Some((DragValue::BrushAngle, 8.0))
    );
    bindings.remove(DragValue::BrushAngle.id());
    assert_eq!(
        drag_value_delta(&bindings, ctrl_alt, motion),
        Some((DragValue::Zoom, 12.0))
    );
}
