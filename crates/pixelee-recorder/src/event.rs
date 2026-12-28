// SPDX-License-Identifier: GPL-2.0-only

//! What the recorder writes: the event types and their JSON fields.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// A mouse button, by its name in the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    X1,
    X2,
    None,
}

impl Button {
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
            Self::X1 => "x1",
            Self::X2 => "x2",
            Self::None => "none",
        }
    }
}

/// The modifiers held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub cmd: bool,
}

impl Mods {
    /// The held modifiers' names, in the order ctrl, shift, alt, cmd.
    pub fn names(self) -> Vec<&'static str> {
        [
            (self.ctrl, "ctrl"),
            (self.shift, "shift"),
            (self.alt, "alt"),
            (self.cmd, "cmd"),
        ]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect()
    }
}

/// Where a pointer event fell in an editor.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorPoint {
    /// The sprite pixel under the pointer.
    pub sprite: [i32; 2],
    pub zoom: f64,
    /// Whether this is the active editor.
    pub active: bool,
    /// The Easymetric panel's face, for a panel editor.
    pub face: Option<String>,
}

impl EditorPoint {
    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("active".into(), self.active.into());
        if let Some(face) = &self.face {
            map.insert("face".into(), face.clone().into());
        }
        map.insert("sprite".into(), json!(self.sprite));
        map.insert("zoom".into(), json!(self.zoom));
        Value::Object(map)
    }
}

/// The active document, layer, frame and tool.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteContext {
    pub file: Option<String>,
    pub size: Option<[u32; 2]>,
    pub layer: Option<String>,
    /// 1-based.
    pub frame: u32,
    pub tool: Option<String>,
}

impl SiteContext {
    pub(crate) fn to_json(&self) -> Value {
        let mut map = Map::new();
        if let Some(file) = &self.file {
            map.insert("file".into(), file.clone().into());
        }
        map.insert("frame".into(), self.frame.into());
        if let Some(layer) = &self.layer {
            map.insert("layer".into(), layer.clone().into());
        }
        if let Some(size) = self.size {
            map.insert("size".into(), json!(size));
        }
        if let Some(tool) = &self.tool {
            map.insert("tool".into(), tool.clone().into());
        }
        Value::Object(map)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Down,
    Up,
    DoubleClick,
}

/// Why a screenshot was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotReason {
    Key,
    MouseUp,
    Wheel,
    Command,
    Note,
}

impl ShotReason {
    pub fn name(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::MouseUp => "mouse_up",
            Self::Wheel => "wheel",
            Self::Command => "command",
            Self::Note => "note",
        }
    }
}

/// One thing the user or the app did.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Mouse {
        kind: MouseKind,
        button: Button,
        /// Window pixels.
        pos: [i32; 2],
        mods: Mods,
        /// From [`widget_path`].
        widget: Option<String>,
        editor: Option<EditorPoint>,
    },
    /// The pointer moved with a button held.
    Drag {
        pos: [i32; 2],
        widget: Option<String>,
        editor: Option<EditorPoint>,
    },
    Wheel {
        delta: [i32; 2],
        precise: bool,
        pos: [i32; 2],
        mods: Mods,
        widget: Option<String>,
        editor: Option<EditorPoint>,
    },
    /// A pinch.
    Magnify { amount: f64 },
    /// A key press; releases are not recorded.
    Key {
        /// The shortcut text, such as `Ctrl+Z`.
        key: String,
        /// The typed character, if any.
        char: Option<char>,
        repeat: u32,
        /// The focused widget, from [`widget_path`].
        focus: Option<String>,
        /// A key that only changes modifiers.
        modifier_only: bool,
    },
    /// A command about to run.
    Command {
        id: String,
        name: String,
        params: BTreeMap<String, String>,
        canceled: bool,
    },
    /// An undoable change was committed, with its undo label.
    Edit { label: String },
    /// The active tool changed.
    Tool { tool: String },
    /// The active document, layer or frame changed.
    Site(SiteContext),
    /// An editor's zoom or scroll, keyed by an id the frontend gives each editor.
    View {
        editor: u64,
        zoom: f64,
        scroll: [i32; 2],
        face: Option<String>,
    },
}

fn pointer(
    map: &mut Map<String, Value>,
    pos: [i32; 2],
    widget: &Option<String>,
    editor: &Option<EditorPoint>,
) {
    map.insert("pos".into(), json!(pos));
    if let Some(widget) = widget {
        map.insert("widget".into(), widget.clone().into());
    }
    if let Some(editor) = editor {
        map.insert("editor".into(), editor.to_json());
    }
}

fn mods_field(map: &mut Map<String, Value>, mods: Mods) {
    let names = mods.names();
    if !names.is_empty() {
        map.insert("mods".into(), json!(names));
    }
}

/// The `char` field: code points below 32 are left out, and non-ASCII becomes `?`.
fn char_field(c: char) -> Option<String> {
    match u32::from(c) {
        0..32 => None,
        32..128 => Some(c.to_string()),
        _ => Some("?".into()),
    }
}

impl Event {
    /// The type and fields of the line, without `t` and `time`.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut map = Map::new();
        let kind = match self {
            Self::Mouse {
                kind,
                button,
                pos,
                mods,
                widget,
                editor,
            } => {
                map.insert("button".into(), button.name().into());
                mods_field(&mut map, *mods);
                pointer(&mut map, *pos, widget, editor);
                match kind {
                    MouseKind::Down => "mouse_down",
                    MouseKind::Up => "mouse_up",
                    MouseKind::DoubleClick => "double_click",
                }
            }
            Self::Drag {
                pos,
                widget,
                editor,
            } => {
                pointer(&mut map, *pos, widget, editor);
                "drag"
            }
            Self::Wheel {
                delta,
                precise,
                pos,
                mods,
                widget,
                editor,
            } => {
                map.insert("delta".into(), json!(delta));
                map.insert("precise".into(), (*precise).into());
                mods_field(&mut map, *mods);
                pointer(&mut map, *pos, widget, editor);
                "wheel"
            }
            Self::Magnify { amount } => {
                map.insert("amount".into(), json!(amount));
                "magnify"
            }
            Self::Key {
                key,
                char,
                repeat,
                focus,
                ..
            } => {
                map.insert("key".into(), key.clone().into());
                if let Some(text) = char.and_then(char_field) {
                    map.insert("char".into(), text.into());
                }
                if *repeat > 0 {
                    map.insert("repeat".into(), (*repeat).into());
                }
                if let Some(focus) = focus {
                    map.insert("focus".into(), focus.clone().into());
                }
                "key"
            }
            Self::Command {
                id,
                name,
                params,
                canceled,
            } => {
                map.insert("id".into(), id.clone().into());
                map.insert("name".into(), name.clone().into());
                if !params.is_empty() {
                    map.insert("params".into(), json!(params));
                }
                if *canceled {
                    map.insert("canceled".into(), true.into());
                }
                "command"
            }
            Self::Edit { label } => {
                map.insert("label".into(), label.clone().into());
                "edit"
            }
            Self::Tool { tool } => {
                map.insert("tool".into(), tool.clone().into());
                "tool"
            }
            Self::Site(context) => {
                map.insert("context".into(), context.to_json());
                "site"
            }
            Self::View {
                zoom, scroll, face, ..
            } => {
                map.insert("zoom".into(), json!(zoom));
                map.insert("scroll".into(), json!(scroll));
                if let Some(face) = face {
                    map.insert("face".into(), face.clone().into());
                }
                "view"
            }
        };
        map.insert("type".into(), kind.into());
        map
    }
}

/// One widget of a path: its class name, id and text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetLevel<'a> {
    pub class: &'a str,
    pub id: &'a str,
    pub text: &'a str,
    /// A text entry, whose text is typed and so stays out of the path.
    pub entry: bool,
}

/// The longest widget text kept in a path, in characters.
const WIDGET_TEXT: usize = 24;

/// The path of a widget, from the widget itself outwards in `levels`: up to 4 levels, written
/// outermost first and joined by ` > `. Each level is its class name, then `#id`, or `:text`
/// cut to 24 characters and `...` when it has no id.
pub fn widget_path(levels: &[WidgetLevel<'_>]) -> String {
    let mut parts: Vec<String> = levels
        .iter()
        .take(4)
        .map(|level| {
            let mut name = level.class.to_owned();
            if !level.id.is_empty() {
                name.push('#');
                name.push_str(level.id);
            } else if !level.text.is_empty() && !level.entry {
                name.push(':');
                name.extend(level.text.chars().take(WIDGET_TEXT));
                if level.text.chars().count() > WIDGET_TEXT {
                    name.push_str("...");
                }
            }
            name
        })
        .collect();
    parts.reverse();
    parts.join(" > ")
}
