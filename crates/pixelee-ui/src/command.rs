// SPDX-License-Identifier: GPL-2.0-only

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    New,
    Open,
    SaveAs,
    Save,
    Script,
    ExportPng,
    Redo,
    Undo,
    Copy,
    Paste,
    Deselect,
    Playback,
    AddLayer,
    AddFrame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    File,
    Edit,
    Animation,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::File, Self::Edit, Self::Animation];

    pub const fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::Animation => "Animation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modifiers {
    None,
    Primary,
    PrimaryShift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub modifiers: Modifiers,
    pub key: &'static str,
}

pub struct CommandSpec {
    pub command: Command,
    pub legacy_id: &'static str,
    pub label: &'static str,
    pub group: Group,
    pub toolbar: bool,
    pub shortcuts: &'static [Shortcut],
}

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        command: Command::New,
        legacy_id: "NewFile",
        label: "New",
        group: Group::File,
        toolbar: true,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "N",
        }],
    },
    CommandSpec {
        command: Command::Open,
        legacy_id: "OpenFile",
        label: "Open…",
        group: Group::File,
        toolbar: true,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "O",
        }],
    },
    CommandSpec {
        command: Command::SaveAs,
        legacy_id: "SaveFileAs",
        label: "Save As…",
        group: Group::File,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::PrimaryShift,
            key: "S",
        }],
    },
    CommandSpec {
        command: Command::Save,
        legacy_id: "SaveFile",
        label: "Save",
        group: Group::File,
        toolbar: true,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "S",
        }],
    },
    CommandSpec {
        command: Command::Script,
        legacy_id: "RunScript",
        label: "Run script…",
        group: Group::File,
        toolbar: true,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ExportPng,
        legacy_id: "SaveFileCopyAs",
        label: "Export PNG…",
        group: Group::File,
        toolbar: true,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::Redo,
        legacy_id: "Redo",
        label: "Redo",
        group: Group::Edit,
        toolbar: true,
        shortcuts: &[
            Shortcut {
                modifiers: Modifiers::PrimaryShift,
                key: "Z",
            },
            Shortcut {
                modifiers: Modifiers::Primary,
                key: "Y",
            },
        ],
    },
    CommandSpec {
        command: Command::Undo,
        legacy_id: "Undo",
        label: "Undo",
        group: Group::Edit,
        toolbar: true,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "Z",
        }],
    },
    CommandSpec {
        command: Command::Copy,
        legacy_id: "Copy",
        label: "Copy",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "C",
        }],
    },
    CommandSpec {
        command: Command::Paste,
        legacy_id: "Paste",
        label: "Paste",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "V",
        }],
    },
    CommandSpec {
        command: Command::Deselect,
        legacy_id: "DeselectMask",
        label: "Deselect",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "Escape",
        }],
    },
    CommandSpec {
        command: Command::Playback,
        legacy_id: "PlayAnimation",
        label: "Play / pause",
        group: Group::Animation,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "Space",
        }],
    },
    CommandSpec {
        command: Command::AddLayer,
        legacy_id: "NewLayer",
        label: "Add layer",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::AddFrame,
        legacy_id: "NewFrame",
        label: "Add frame",
        group: Group::Animation,
        toolbar: false,
        shortcuts: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn actions_bind_each_identity_and_default_shortcut_once() {
        let mut commands = HashSet::new();
        let mut ids = HashSet::new();
        let mut shortcuts = HashSet::new();

        for spec in COMMANDS {
            assert!(commands.insert(spec.command));
            assert!(ids.insert(spec.legacy_id));
            assert!(!spec.label.is_empty());
            for shortcut in spec.shortcuts {
                assert!(shortcuts.insert(*shortcut));
            }
        }
    }
}
