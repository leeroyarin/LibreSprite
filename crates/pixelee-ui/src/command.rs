// SPDX-License-Identifier: GPL-2.0-only

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    New,
    Open,
    SaveAs,
    Save,
    Script,
    ExportPng,
    ExportOptions,
    ImportSheet,
    ExportSheet,
    Filter,
    SaveCopy,
    OpenWithApp,
    OpenInFolder,
    RepeatLastExport,
    CloseAll,
    Redo,
    Undo,
    Copy,
    Cut,
    Paste,
    Deselect,
    Playback,
    AddLayer,
    NextLayer,
    PreviousLayer,
    LayerProperties,
    LayerVisibility,
    PaletteEditor,
    AddColor,
    SwapColors,
    LoadPalette,
    SavePalette,
    AddFrame,
    CanvasSize,
    SpriteSize,
    ColorMode,
    SpriteProperties,
    Preferences,
    ZoomIn,
    ZoomOut,
    Zoom100,
    ZoomFit,
    ScrollCenter,
    Home,
    ShowGrid,
    ShowPixelGrid,
    SnapToGrid,
    GridSettings,
    SelectionAsGrid,
    TiledNone,
    TiledBoth,
    TiledX,
    TiledY,
    TogglePreview,
    Timeline,
    FullscreenPreview,
    DuplicateView,
    NextTab,
    PrevTab,
    CloseTab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    File,
    Edit,
    View,
    Animation,
    Sprite,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::File,
        Self::Edit,
        Self::Sprite,
        Self::View,
        Self::Animation,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Animation => "Animation",
            Self::Sprite => "Sprite",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modifiers {
    None,
    Primary,
    PrimaryShift,
    Shift,
    AltShift,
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
        command: Command::Preferences,
        legacy_id: "Options",
        label: "Preferences…",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ExportOptions,
        legacy_id: "ExportFrame",
        label: "Export Options…",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ImportSheet,
        legacy_id: "ImportSpriteSheet",
        label: "Import Sprite Sheet…",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ExportSheet,
        legacy_id: "ExportSpriteSheet",
        label: "Export Sprite Sheet…",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::Filter,
        legacy_id: "FilterDialog",
        label: "Filters…",
        group: Group::Sprite,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::CanvasSize,
        legacy_id: "CanvasSize",
        label: "Canvas Size…",
        group: Group::Sprite,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::SpriteSize,
        legacy_id: "SpriteSize",
        label: "Sprite Size…",
        group: Group::Sprite,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ColorMode,
        legacy_id: "ChangePixelFormat",
        label: "Color Mode…",
        group: Group::Sprite,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::SpriteProperties,
        legacy_id: "SpriteProperties",
        label: "Sprite Properties…",
        group: Group::Sprite,
        toolbar: false,
        shortcuts: &[],
    },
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
        legacy_id: "ExportPng",
        label: "Export PNG…",
        group: Group::File,
        toolbar: true,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::SaveCopy,
        legacy_id: "SaveFileCopyAs",
        label: "Save a Copy…",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::OpenWithApp,
        legacy_id: "OpenWithApp",
        label: "Open with Associated App",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::OpenInFolder,
        legacy_id: "OpenInFolder",
        label: "Open Containing Folder",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::RepeatLastExport,
        legacy_id: "RepeatLastExport",
        label: "Repeat Last Export",
        group: Group::File,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::CloseAll,
        legacy_id: "CloseAllFiles",
        label: "Close All",
        group: Group::File,
        toolbar: false,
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
        command: Command::Cut,
        legacy_id: "Cut",
        label: "Cut",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "X",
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
        command: Command::NextLayer,
        legacy_id: "GotoNextLayer",
        label: "Next layer",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "ArrowUp",
        }],
    },
    CommandSpec {
        command: Command::PreviousLayer,
        legacy_id: "GotoPreviousLayer",
        label: "Previous layer",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "ArrowDown",
        }],
    },
    CommandSpec {
        command: Command::LayerProperties,
        legacy_id: "LayerProperties",
        label: "Layer properties",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Shift,
            key: "P",
        }],
    },
    CommandSpec {
        command: Command::LayerVisibility,
        legacy_id: "LayerVisibility",
        label: "Layer visible",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Shift,
            key: "X",
        }],
    },
    CommandSpec {
        command: Command::PaletteEditor,
        legacy_id: "PaletteEditor",
        label: "Palette editor",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "F4",
        }],
    },
    CommandSpec {
        command: Command::AddColor,
        legacy_id: "AddColor",
        label: "Add foreground to palette",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::SwapColors,
        legacy_id: "SwitchColors",
        label: "Swap foreground and background",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "X",
        }],
    },
    CommandSpec {
        command: Command::LoadPalette,
        legacy_id: "LoadPalette",
        label: "Load palette",
        group: Group::Edit,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::SavePalette,
        legacy_id: "SavePalette",
        label: "Save palette",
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
    CommandSpec {
        command: Command::ZoomIn,
        legacy_id: "ZoomIn",
        label: "Zoom in",
        group: Group::View,
        toolbar: false,
        shortcuts: &[
            Shortcut {
                modifiers: Modifiers::Primary,
                key: "=",
            },
            Shortcut {
                modifiers: Modifiers::Primary,
                key: "+",
            },
        ],
    },
    CommandSpec {
        command: Command::ZoomOut,
        legacy_id: "ZoomOut",
        label: "Zoom out",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "-",
        }],
    },
    CommandSpec {
        command: Command::Zoom100,
        legacy_id: "Zoom100",
        label: "Zoom 100%",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "1",
        }],
    },
    CommandSpec {
        command: Command::ZoomFit,
        legacy_id: "ZoomFit",
        label: "Fit canvas",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ScrollCenter,
        legacy_id: "ScrollCenter",
        label: "Center canvas",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Shift,
            key: "C",
        }],
    },
    CommandSpec {
        command: Command::Home,
        legacy_id: "Home",
        label: "Home",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::ShowPixelGrid,
        legacy_id: "ShowPixelGrid",
        label: "Show pixel grid",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::AltShift,
            key: "G",
        }],
    },
    CommandSpec {
        command: Command::ShowGrid,
        legacy_id: "ShowGrid",
        label: "Show grid",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Shift,
            key: "G",
        }],
    },
    CommandSpec {
        command: Command::SnapToGrid,
        legacy_id: "SnapToGrid",
        label: "Snap to grid",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Shift,
            key: "S",
        }],
    },
    CommandSpec {
        command: Command::GridSettings,
        legacy_id: "GridSettings",
        label: "Grid settings…",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::SelectionAsGrid,
        legacy_id: "SelectionAsGrid",
        label: "Selection as grid",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::TiledNone,
        legacy_id: "TiledModeNone",
        label: "Tiled: None",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::TiledBoth,
        legacy_id: "TiledMode",
        label: "Tiled: Both axes",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Shift,
            key: "T",
        }],
    },
    CommandSpec {
        command: Command::TiledX,
        legacy_id: "TiledModeX",
        label: "Tiled: X axis",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::TiledY,
        legacy_id: "TiledModeY",
        label: "Tiled: Y axis",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::TogglePreview,
        legacy_id: "TogglePreview",
        label: "Preview window",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "F7",
        }],
    },
    CommandSpec {
        command: Command::Timeline,
        legacy_id: "Timeline",
        label: "Timeline",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "Tab",
        }],
    },
    CommandSpec {
        command: Command::FullscreenPreview,
        legacy_id: "FullscreenPreview",
        label: "Fullscreen preview",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::None,
            key: "F8",
        }],
    },
    CommandSpec {
        command: Command::DuplicateView,
        legacy_id: "DuplicateView",
        label: "Duplicate view",
        group: Group::View,
        toolbar: false,
        shortcuts: &[],
    },
    CommandSpec {
        command: Command::PrevTab,
        legacy_id: "GotoPreviousTab",
        label: "Previous tab",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::PrimaryShift,
            key: "Tab",
        }],
    },
    CommandSpec {
        command: Command::NextTab,
        legacy_id: "GotoNextTab",
        label: "Next tab",
        group: Group::View,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "Tab",
        }],
    },
    CommandSpec {
        command: Command::CloseTab,
        legacy_id: "CloseFile",
        label: "Close tab",
        group: Group::File,
        toolbar: false,
        shortcuts: &[Shortcut {
            modifiers: Modifiers::Primary,
            key: "W",
        }],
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
