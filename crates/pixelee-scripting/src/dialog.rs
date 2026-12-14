// SPDX-License-Identifier: GPL-2.0-only

//! Script dialogs, like LibreSprite's `app.createDialog`: the script side
//! keeps each dialog as owned data and hands the frontend what changed when
//! an activation ends, through a [`DialogHost`]. The frontend sends user
//! input back as [`DialogInput`], which becomes the `<id>_click`,
//! `<id>_change`, `<id>_close` and `<id>_resize` events.

use crate::storage::StorageValue;
use boa_engine::object::ObjectInitializer;
use boa_engine::object::builtins::JsArray;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Identifies a dialog across every script of the process.
pub type DialogId = u64;

static NEXT_DIALOG: AtomicU64 = AtomicU64::new(1);

/// One widget: the id the script gave it and its state.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// The script's id for it; its events are named after it.
    pub name: String,
    pub kind: WidgetKind,
}

/// A widget's type and state.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetKind {
    Label {
        text: String,
    },
    /// Read-only text; `align` holds LibreSprite's alignment flags.
    TextBox {
        text: String,
        align: u32,
    },
    Button {
        text: String,
    },
    /// Opens `url` when clicked.
    LinkLabel {
        text: String,
        url: String,
    },
    CheckBox {
        text: String,
        checked: bool,
    },
    /// A one-line text field accepting up to `max_size` characters typed.
    Entry {
        value: String,
        max_size: u32,
    },
    IntEntry {
        value: i32,
        min: i32,
        max: i32,
    },
    Slider {
        value: i32,
        min: i32,
        max: i32,
    },
    /// `selected` is an index into `options`, or -1.
    Dropdown {
        options: Vec<String>,
        selected: i32,
    },
    /// `selected` is an index into `items`, or -1.
    ListBox {
        items: Vec<String>,
        selected: i32,
    },
    /// A colour button holding a `pixelColor.rgba` value.
    Color {
        rgba: u32,
    },
    /// A list of palette names; `selected` is an index or -1.
    PaletteList {
        names: Vec<String>,
        selected: i32,
    },
    /// RGBA pixels, `width * height * 4` bytes.
    ImageView {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
}

/// Everything needed to show a dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogView {
    pub id: DialogId,
    pub title: String,
    /// Whether the window has a close button.
    pub closable: bool,
    /// Widget indexes, row by row. In each row the first widget takes the
    /// columns the row lacks compared with the longest row.
    pub rows: Vec<Vec<usize>>,
    pub widgets: Vec<Widget>,
}

/// What changed in the script's dialogs during one activation.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogChange {
    Open(DialogView),
    /// Only what the script set; widgets added after the dialog opened are
    /// not shown, as in LibreSprite.
    Update {
        id: DialogId,
        title: Option<String>,
        closable: Option<bool>,
        widgets: Vec<(usize, Widget)>,
    },
    /// The script closed the dialog, or its environment ended.
    Close(DialogId),
}

/// Shows script dialogs. Without one (in batch runs), dialogs are built but
/// never shown.
pub trait DialogHost {
    fn present(&mut self, changes: Vec<DialogChange>);
}

/// User input on a dialog, sent back to the script that owns it.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogInput {
    pub dialog: DialogId,
    pub action: DialogAction,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DialogAction {
    /// A button, link label or check box at this index was clicked.
    Click(usize),
    /// The user changed the widget at this index to this value.
    Change(usize, InputValue),
    /// The user closed the window.
    Close,
    /// The window now has this size.
    Resize(u32, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputValue {
    /// An entry's text.
    Text(String),
    /// An int entry's or a slider's value.
    Number(i32),
    /// A check box's state.
    Checked(bool),
    /// A dropdown's, list box's or palette list's selected index.
    Selected(i32),
    /// A colour button's `pixelColor.rgba` value.
    Color(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Built during this activation; opens when it ends.
    Building,
    Open,
    /// Closed by the script; the frontend has not been told yet.
    Closing,
    Closed,
}

struct Model {
    name: String,
    title: String,
    closable: bool,
    rows: Vec<Vec<usize>>,
    /// Whether the next widget joins the last row.
    inline: bool,
    widgets: Vec<Widget>,
    /// Indexes of widgets added with an id, for `get`.
    names: HashMap<String, usize>,
    phase: Phase,
    /// How many widgets the frontend shows.
    shown: usize,
    size: (u32, u32),
    title_changed: bool,
    closable_changed: bool,
    changed: BTreeSet<usize>,
}

/// A script's dialogs.
#[derive(Default)]
pub(crate) struct Dialogs {
    host: Option<Box<dyn DialogHost>>,
    list: BTreeMap<DialogId, Model>,
    /// Events raised by the script's own calls, delivered after the
    /// current call as in LibreSprite's event queue.
    queued: VecDeque<String>,
}

impl Dialogs {
    pub(crate) fn new(host: Option<Box<dyn DialogHost>>) -> Self {
        Self {
            host,
            ..Self::default()
        }
    }

    /// Hands the frontend what changed: dialogs built during the activation
    /// open, open ones get what the script set, and those it closed close.
    pub(crate) fn flush(&mut self) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        let mut changes = Vec::new();
        for (&id, model) in &mut self.list {
            match model.phase {
                Phase::Building => {
                    model.phase = Phase::Open;
                    model.shown = model.widgets.len();
                    model.title_changed = false;
                    model.closable_changed = false;
                    model.changed.clear();
                    changes.push(DialogChange::Open(DialogView {
                        id,
                        title: model.title.clone(),
                        closable: model.closable,
                        rows: model.rows.clone(),
                        widgets: model.widgets.clone(),
                    }));
                }
                Phase::Open => {
                    let shown = model.shown;
                    let widgets: Vec<_> = std::mem::take(&mut model.changed)
                        .into_iter()
                        .filter(|&index| index < shown)
                        .map(|index| (index, model.widgets[index].clone()))
                        .collect();
                    let title =
                        std::mem::take(&mut model.title_changed).then(|| model.title.clone());
                    let closable =
                        std::mem::take(&mut model.closable_changed).then_some(model.closable);
                    if title.is_some() || closable.is_some() || !widgets.is_empty() {
                        changes.push(DialogChange::Update {
                            id,
                            title,
                            closable,
                            widgets,
                        });
                    }
                }
                Phase::Closing => {
                    model.phase = Phase::Closed;
                    changes.push(DialogChange::Close(id));
                }
                Phase::Closed => {}
            }
        }
        if !changes.is_empty() {
            host.present(changes);
        }
    }

    /// Closes every dialog the frontend shows, when the script's
    /// environment ends.
    pub(crate) fn close_all(&mut self) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        let changes: Vec<_> = self
            .list
            .iter_mut()
            .filter(|(_, model)| matches!(model.phase, Phase::Open | Phase::Closing))
            .map(|(&id, model)| {
                model.phase = Phase::Closed;
                DialogChange::Close(id)
            })
            .collect();
        if !changes.is_empty() {
            host.present(changes);
        }
    }

    /// The next event the script's own calls raised.
    pub(crate) fn next_queued(&mut self) -> Option<String> {
        self.queued.pop_front()
    }

    /// Applies user input and returns the event it raises: the name and,
    /// for a resize, the new size. Input for a dialog that is gone or
    /// closed raises nothing.
    pub(crate) fn apply(
        &mut self,
        input: &DialogInput,
        storage: &mut crate::storage::StorageStore,
    ) -> Option<(String, Option<(u32, u32)>)> {
        let model = self.list.get_mut(&input.dialog)?;
        if model.phase != Phase::Open {
            return None;
        }
        match &input.action {
            DialogAction::Close => {
                model.phase = Phase::Closed;
                Some((format!("{}_close", model.name), None))
            }
            DialogAction::Resize(width, height) => {
                model.size = (*width, *height);
                Some((format!("{}_resize", model.name), Some((*width, *height))))
            }
            DialogAction::Click(index) => {
                let widget = model.widgets.get(*index).filter(|_| *index < model.shown)?;
                matches!(
                    widget.kind,
                    WidgetKind::Button { .. }
                        | WidgetKind::LinkLabel { .. }
                        | WidgetKind::CheckBox { .. }
                )
                .then(|| (format!("{}_click", widget.name), None))
            }
            DialogAction::Change(index, value) => {
                let widget = model
                    .widgets
                    .get_mut(*index)
                    .filter(|_| *index < model.shown)?;
                let accepted = match (&mut widget.kind, value) {
                    (WidgetKind::Entry { value, .. }, InputValue::Text(text)) => {
                        value.clone_from(text);
                        true
                    }
                    (
                        WidgetKind::IntEntry { value, min, max }
                        | WidgetKind::Slider { value, min, max },
                        InputValue::Number(number),
                    ) => {
                        *value = mid(*min, *number, *max);
                        true
                    }
                    (WidgetKind::CheckBox { checked, .. }, InputValue::Checked(state)) => {
                        *checked = *state;
                        true
                    }
                    (
                        WidgetKind::Dropdown {
                            options: list,
                            selected,
                        }
                        | WidgetKind::ListBox {
                            items: list,
                            selected,
                        }
                        | WidgetKind::PaletteList {
                            names: list,
                            selected,
                        },
                        InputValue::Selected(index),
                    ) => {
                        let valid = *index >= 0 && (*index as usize) < list.len();
                        if valid {
                            *selected = *index;
                        }
                        valid
                    }
                    (WidgetKind::Color { rgba }, InputValue::Color(color)) => {
                        *rgba = *color;
                        true
                    }
                    _ => false,
                };
                if !accepted {
                    return None;
                }
                persist(widget, storage);
                Some((format!("{}_change", widget.name), None))
            }
        }
    }
}

/// LibreSprite's `MID`: `value` limited to `min`, then to `max`.
fn mid(min: i32, value: i32, max: i32) -> i32 {
    min.max(value.min(max))
}

/// Saves a widget's value to the script's storage under the widget's id,
/// as LibreSprite's widgets do on every change.
fn persist(widget: &Widget, storage: &mut crate::storage::StorageStore) {
    let value = match &widget.kind {
        WidgetKind::CheckBox { checked, .. } => StorageValue::Bool(*checked),
        WidgetKind::Entry { value, .. } => StorageValue::String(value.clone()),
        WidgetKind::IntEntry { value, min, max } => {
            StorageValue::Number(f64::from(mid(*min, *value, *max)))
        }
        WidgetKind::Slider { value, .. } => StorageValue::Number(f64::from(*value)),
        WidgetKind::Dropdown { options, selected } => {
            StorageValue::String(selected_text(options, *selected))
        }
        WidgetKind::ListBox { items, selected } => {
            StorageValue::String(selected_text(items, *selected))
        }
        WidgetKind::PaletteList { names, selected } => {
            StorageValue::String(selected_text(names, *selected))
        }
        WidgetKind::Color { rgba } => StorageValue::Number(f64::from(*rgba)),
        _ => return,
    };
    storage.set(value, widget.name.clone(), "");
}

fn selected_text(list: &[String], selected: i32) -> String {
    usize::try_from(selected)
        .ok()
        .and_then(|index| list.get(index))
        .cloned()
        .unwrap_or_default()
}

/// A string argument; anything else is empty, as in LibreSprite's bindings.
fn text(args: &[JsValue], position: usize) -> String {
    args.get(position).map_or_else(String::new, text_of)
}

fn text_of(value: &JsValue) -> String {
    value
        .as_string()
        .map(|text| text.to_std_string_escaped())
        .unwrap_or_default()
}

/// A number argument as an integer; anything else is 0.
fn int(args: &[JsValue], position: usize) -> i32 {
    args.get(position).map_or(0, int_of)
}

fn int_of(value: &JsValue) -> i32 {
    value.as_number().map_or(0, |number| number as i32)
}

fn color_of(value: &JsValue) -> u32 {
    value.as_number().map_or(0, |number| number as i64 as u32)
}

fn dialogs(context: &Context) -> JsResult<std::cell::RefMut<'_, crate::Host>> {
    Ok(crate::host(context)?.borrow_mut())
}

/// Adds `app.createDialog` to the `app` object.
pub(crate) fn install(context: &mut Context, app: &JsObject) -> JsResult<()> {
    let create = boa_engine::object::FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(create_dialog),
    )
    .name(js_string!("createDialog"))
    .length(1)
    .build();
    app.set(js_string!("createDialog"), create, false, context)?;
    Ok(())
}

fn create_dialog(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = NEXT_DIALOG.fetch_add(1, Ordering::Relaxed);
    dialogs(context)?.dialogs.list.insert(
        id,
        Model {
            name: text(args, 0),
            title: "Script".to_owned(),
            closable: true,
            rows: Vec::new(),
            inline: false,
            widgets: Vec::new(),
            names: HashMap::new(),
            phase: Phase::Building,
            shown: 0,
            size: (0, 0),
            title_changed: false,
            closable_changed: false,
            changed: BTreeSet::new(),
        },
    );
    Ok(dialog_object(context, id)?.into())
}

const WIDGETS_KEY: &str = "__pixeleeWidgets";

/// Runs `apply` on the dialog `id`; `None` once it is gone.
fn with_model<T>(
    context: &Context,
    id: DialogId,
    apply: impl FnOnce(&mut Model) -> T,
) -> JsResult<Option<T>> {
    Ok(dialogs(context)?.dialogs.list.get_mut(&id).map(apply))
}

fn dialog_object(context: &mut Context, id: DialogId) -> JsResult<JsObject> {
    let get_title = crate::getter(context, move |_, _, context| {
        let title = with_model(context, id, |model| model.title.clone())?;
        Ok(JsString::from(title.unwrap_or_default()).into())
    });
    let set_title = crate::setter(context, move |_, args, context| {
        let title = text(args, 0);
        with_model(context, id, |model| {
            model.title = title;
            model.title_changed = true;
        })?;
        Ok(JsValue::undefined())
    });
    let get_width = crate::getter(context, move |_, _, context| {
        Ok(with_model(context, id, |model| model.size.0)?
            .unwrap_or(0)
            .into())
    });
    let get_height = crate::getter(context, move |_, _, context| {
        Ok(with_model(context, id, |model| model.size.1)?
            .unwrap_or(0)
            .into())
    });
    // LibreSprite's getter always answers true, and only false has an
    // effect: it removes the close button for good.
    let get_can_close = crate::getter(context, |_, _, _| Ok(true.into()));
    let set_can_close = crate::setter(context, move |_, args, context| {
        if !args.first().is_some_and(JsValue::to_boolean) {
            with_model(context, id, |model| {
                if model.closable {
                    model.closable = false;
                    model.closable_changed = true;
                }
            })?;
        }
        Ok(JsValue::undefined())
    });
    let cache = JsArray::new(context)?;
    let access = Attribute::ENUMERABLE | Attribute::CONFIGURABLE;
    let mut object = ObjectInitializer::new(context);
    object
        .property(js_string!(WIDGETS_KEY), cache, Attribute::empty())
        .accessor(
            js_string!("title"),
            Some(get_title),
            Some(set_title),
            access,
        )
        .accessor(js_string!("width"), Some(get_width), None, access)
        .accessor(js_string!("height"), Some(get_height), None, access)
        .accessor(
            js_string!("canClose"),
            Some(get_can_close),
            Some(set_can_close),
            access,
        );
    let adders: [(&str, usize, Adder); 13] = [
        ("addLabel", 2, |args| {
            vec![widget(
                args,
                1,
                WidgetKind::Label {
                    text: text(args, 0),
                },
            )]
        }),
        ("addTextBox", 2, |args| {
            vec![widget(
                args,
                1,
                WidgetKind::TextBox {
                    text: text(args, 0),
                    align: 0,
                },
            )]
        }),
        ("addButton", 2, |args| {
            vec![widget(
                args,
                1,
                WidgetKind::Button {
                    text: text(args, 0),
                },
            )]
        }),
        ("addLinkLabel", 3, |args| {
            vec![widget(
                args,
                2,
                WidgetKind::LinkLabel {
                    text: text(args, 0),
                    url: text(args, 1),
                },
            )]
        }),
        ("addCheckBox", 2, |args| {
            vec![widget(
                args,
                1,
                WidgetKind::CheckBox {
                    text: text(args, 0),
                    checked: false,
                },
            )]
        }),
        ("addEntry", 2, |args| {
            labelled(
                args,
                WidgetKind::Entry {
                    value: String::new(),
                    max_size: 40,
                },
            )
        }),
        ("addIntEntry", 4, |args| {
            labelled(
                args,
                WidgetKind::IntEntry {
                    value: 0,
                    min: int(args, 2),
                    max: int(args, 3),
                },
            )
        }),
        ("addDropDown", 1, |args| {
            vec![widget(
                args,
                0,
                WidgetKind::Dropdown {
                    options: Vec::new(),
                    selected: -1,
                },
            )]
        }),
        ("addListBox", 1, |args| {
            vec![widget(
                args,
                0,
                WidgetKind::ListBox {
                    items: Vec::new(),
                    selected: -1,
                },
            )]
        }),
        ("addSlider", 3, |args| {
            let (min, max) = (int(args, 1), int(args, 2));
            vec![widget(
                args,
                0,
                WidgetKind::Slider {
                    value: mid(min, 0, max),
                    min,
                    max,
                },
            )]
        }),
        ("addImageView", 1, |args| {
            vec![widget(
                args,
                0,
                WidgetKind::ImageView {
                    width: 0,
                    height: 0,
                    pixels: Arc::from(Vec::new()),
                },
            )]
        }),
        ("addPaletteListBox", 1, |args| {
            vec![widget(
                args,
                0,
                WidgetKind::PaletteList {
                    names: Vec::new(),
                    selected: -1,
                },
            )]
        }),
        ("addColor", 2, |args| {
            vec![widget(
                args,
                0,
                WidgetKind::Color {
                    rgba: args.get(1).map_or(0, color_of),
                },
            )]
        }),
    ];
    for (name, length, adder) in adders {
        object.function(
            NativeFunction::from_copy_closure(move |this, args, context| {
                add(this, context, id, adder(args))
            }),
            JsString::from(name),
            length,
        );
    }
    object
        .function(
            NativeFunction::from_copy_closure(move |_, _, context| {
                with_model(context, id, |model| model.inline = false)?;
                Ok(true.into())
            }),
            js_string!("addBreak"),
            0,
        )
        .function(
            NativeFunction::from_copy_closure(move |this, args, context| {
                let name = text(args, 0);
                let index = with_model(context, id, |model| model.names.get(&name).copied())?;
                match index.flatten() {
                    Some(index) => cached_widget(this, context, id, index),
                    None => Ok(JsValue::null()),
                }
            }),
            js_string!("get"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, _, context| {
                with_model(context, id, |model| {
                    model.phase = match model.phase {
                        Phase::Building | Phase::Closed => Phase::Closed,
                        Phase::Open | Phase::Closing => Phase::Closing,
                    };
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("close"),
            0,
        );
    Ok(object.build())
}

/// Makes the widgets an `add…` call adds, from its arguments.
type Adder = fn(&[JsValue]) -> Vec<Widget>;

fn widget(args: &[JsValue], id_position: usize, kind: WidgetKind) -> Widget {
    Widget {
        name: text(args, id_position),
        kind,
    }
}

/// An entry with its label: LibreSprite adds a label named `<id>-label`
/// first when the text is not empty.
fn labelled(args: &[JsValue], kind: WidgetKind) -> Vec<Widget> {
    let label = text(args, 0);
    let entry = widget(args, 1, kind);
    let mut widgets = Vec::with_capacity(2);
    if !label.is_empty() {
        widgets.push(Widget {
            name: format!("{}-label", entry.name),
            kind: WidgetKind::Label { text: label },
        });
    }
    widgets.push(entry);
    widgets
}

/// Adds `widgets` to the dialog's layout and returns the last one's object.
fn add(
    this: &JsValue,
    context: &mut Context,
    id: DialogId,
    widgets: Vec<Widget>,
) -> JsResult<JsValue> {
    let added = with_model(context, id, |model| {
        let mut last = 0;
        let mut seeds = Vec::new();
        for widget in widgets {
            let index = model.widgets.len();
            if model.inline
                && let Some(row) = model.rows.last_mut()
            {
                row.push(index);
            } else {
                model.rows.push(vec![index]);
            }
            model.inline = true;
            if !widget.name.is_empty() {
                model.names.insert(widget.name.clone(), index);
            }
            if matches!(widget.kind, WidgetKind::Color { .. }) {
                seeds.push(widget.clone());
            }
            model.widgets.push(widget);
            last = index;
        }
        (last, seeds)
    })?;
    let Some((index, seeds)) = added else {
        return Ok(JsValue::undefined());
    };
    // A colour button stores its first colour too.
    for seed in seeds {
        persist(&seed, &mut dialogs(context)?.storage);
    }
    cached_widget(this, context, id, index)
}

/// The widget's object, the same one each time when `this` is the dialog.
fn cached_widget(
    this: &JsValue,
    context: &mut Context,
    id: DialogId,
    index: usize,
) -> JsResult<JsValue> {
    let cache = match this.as_object() {
        Some(dialog) => dialog
            .get(js_string!(WIDGETS_KEY), context)?
            .as_object()
            .and_then(|object| JsArray::from_object(object.clone()).ok()),
        None => None,
    };
    if let Some(cache) = &cache {
        let cached = cache.get(index as u32, context)?;
        if cached.is_object() {
            return Ok(cached);
        }
    }
    let object: JsValue = widget_object(context, id, index)?.into();
    if let Some(cache) = cache {
        cache.set(index as u32, object.clone(), false, context)?;
    }
    Ok(object)
}

/// A widget property: its name and whether scripts may set it.
type Prop = (&'static str, bool);

fn props(kind: &WidgetKind) -> &'static [Prop] {
    match kind {
        WidgetKind::Label { .. } | WidgetKind::Button { .. } => &[("text", true)],
        WidgetKind::TextBox { .. } => &[("text", true), ("align", true)],
        WidgetKind::LinkLabel { .. } => &[("text", true), ("url", true)],
        WidgetKind::CheckBox { .. } => &[("text", true), ("checked", true)],
        WidgetKind::Entry { .. } => &[("value", true), ("maxsize", true)],
        WidgetKind::IntEntry { .. } | WidgetKind::Slider { .. } => {
            &[("value", true), ("min", true), ("max", true)]
        }
        WidgetKind::Dropdown { .. } => &[("count", false), ("selected", true), ("value", true)],
        WidgetKind::ListBox { .. } => &[
            ("count", false),
            ("selectedIndex", true),
            ("selected", false),
        ],
        WidgetKind::Color { .. } => &[("color", true)],
        WidgetKind::PaletteList { .. } => &[("selected", false)],
        WidgetKind::ImageView { .. } => &[],
    }
}

/// A widget method: its name, length and body.
type Method = (
    &'static str,
    usize,
    fn(&mut Widget, &[JsValue], &mut Raised) -> JsValue,
);

/// What a widget method did besides changing the widget.
#[derive(Default)]
struct Raised {
    persist: bool,
    event: Option<String>,
}

fn methods(kind: &WidgetKind) -> &'static [Method] {
    match kind {
        WidgetKind::Dropdown { .. } => &[
            ("addOption", 1, |widget, args, raised| {
                if let WidgetKind::Dropdown { options, selected } = &mut widget.kind {
                    options.push(text(args, 0));
                    // The first option is selected, which LibreSprite reports
                    // as a change.
                    if options.len() == 1 {
                        *selected = 0;
                        raised.persist = true;
                        raised.event = Some(format!("{}_change", widget.name));
                    }
                }
                JsValue::undefined()
            }),
            ("removeOption", 1, |widget, args, raised| {
                let index = int(args, 0);
                if let WidgetKind::Dropdown { options, selected } = &mut widget.kind
                    && index >= 0
                    && (index as usize) < options.len()
                {
                    options.remove(index as usize);
                    if *selected > index {
                        *selected -= 1;
                    }
                    if *selected >= options.len() as i32 {
                        *selected = -1;
                    }
                    raised.persist = true;
                }
                JsValue::undefined()
            }),
            ("clear", 0, |widget, _, raised| {
                if let WidgetKind::Dropdown { options, selected } = &mut widget.kind {
                    options.clear();
                    *selected = -1;
                    raised.persist = true;
                }
                JsValue::undefined()
            }),
        ],
        WidgetKind::ListBox { .. } => &[
            ("add", 1, |widget, args, _| {
                if let WidgetKind::ListBox { items, .. } = &mut widget.kind {
                    items.push(text(args, 0));
                    return ((items.len() - 1) as u32).into();
                }
                JsValue::undefined()
            }),
            ("remove", 1, |widget, args, _| {
                let index = int(args, 0);
                if let WidgetKind::ListBox { items, selected } = &mut widget.kind
                    && index >= 0
                    && (index as usize) < items.len()
                {
                    items.remove(index as usize);
                    match (*selected).cmp(&index) {
                        std::cmp::Ordering::Greater => *selected -= 1,
                        std::cmp::Ordering::Equal => *selected = -1,
                        std::cmp::Ordering::Less => {}
                    }
                }
                JsValue::undefined()
            }),
        ],
        WidgetKind::PaletteList { .. } => &[("addPalette", 1, |widget, args, _| {
            if let WidgetKind::PaletteList { names, .. } = &mut widget.kind {
                names.push(text(args, 0));
            }
            JsValue::undefined()
        })],
        _ => &[],
    }
}

fn widget_object(context: &mut Context, id: DialogId, index: usize) -> JsResult<JsObject> {
    let kind = with_model(context, id, |model| {
        model.widgets.get(index).map(|widget| widget.kind.clone())
    })?
    .flatten();
    let get_id = crate::getter(context, move |_, _, context| {
        let name = read_widget(context, id, index, |widget| widget.name.clone())?;
        Ok(JsString::from(name.unwrap_or_default()).into())
    });
    // As in LibreSprite, an id can be given only to a widget without one,
    // and it does not make the widget available to `get`.
    let set_id = crate::setter(context, move |_, args, context| {
        let name = text(args, 0);
        with_widget(context, id, index, |widget| {
            if widget.name.is_empty() {
                widget.name = name;
            }
        })?;
        Ok(JsValue::undefined())
    });
    let mut accessors = vec![(js_string!("id"), get_id, Some(set_id))];
    let mut functions = Vec::new();
    if let Some(kind) = &kind {
        for prop in props(kind) {
            let prop = *prop;
            let get = crate::getter(context, move |_, _, context| {
                Ok(
                    read_widget(context, id, index, |widget| get_prop(widget, prop.0))?
                        .unwrap_or_default(),
                )
            });
            let set = prop.1.then(|| {
                crate::setter(context, move |_, args, context| {
                    let value = args.first().cloned().unwrap_or_default();
                    let persist_after = with_widget(context, id, index, |widget| {
                        set_prop(widget, prop.0, &value)
                    })?;
                    if persist_after == Some(true) {
                        persist_widget(context, id, index)?;
                    }
                    Ok(JsValue::undefined())
                })
            });
            accessors.push((JsString::from(prop.0), get, set));
        }
        for &(name, length, body) in methods(kind) {
            functions.push((
                NativeFunction::from_copy_closure(move |_, args, context| {
                    let mut raised = Raised::default();
                    let result =
                        with_widget(context, id, index, |widget| body(widget, args, &mut raised))?
                            .unwrap_or_default();
                    if raised.persist {
                        persist_widget(context, id, index)?;
                    }
                    if let Some(event) = raised.event {
                        dialogs(context)?.dialogs.queued.push_back(event);
                    }
                    Ok(result)
                }),
                JsString::from(name),
                length,
            ));
        }
        if matches!(kind, WidgetKind::ImageView { .. }) {
            functions.push((
                NativeFunction::from_copy_closure(move |_, args, context| {
                    put_image_data(context, id, index, args)
                }),
                js_string!("putImageData"),
                3,
            ));
        }
    }
    let mut object = ObjectInitializer::new(context);
    for (name, get, set) in accessors {
        object.accessor(
            name,
            Some(get),
            set,
            Attribute::ENUMERABLE | Attribute::CONFIGURABLE,
        );
    }
    for (function, name, length) in functions {
        object.function(function, name, length);
    }
    Ok(object.build())
}

/// Reads a widget; `None` once it is gone.
fn read_widget<T>(
    context: &Context,
    id: DialogId,
    index: usize,
    read: impl FnOnce(&Widget) -> T,
) -> JsResult<Option<T>> {
    Ok(with_model(context, id, |model| model.widgets.get(index).map(read))?.flatten())
}

/// Runs `apply` on a widget and marks it changed for the frontend.
fn with_widget<T>(
    context: &Context,
    id: DialogId,
    index: usize,
    apply: impl FnOnce(&mut Widget) -> T,
) -> JsResult<Option<T>> {
    Ok(with_model(context, id, |model| {
        let widget = model.widgets.get_mut(index)?;
        let result = apply(widget);
        model.changed.insert(index);
        Some(result)
    })?
    .flatten())
}

fn persist_widget(context: &Context, id: DialogId, index: usize) -> JsResult<()> {
    let mut state = dialogs(context)?;
    let state = &mut *state;
    if let Some(widget) = state
        .dialogs
        .list
        .get(&id)
        .and_then(|model| model.widgets.get(index))
    {
        persist(widget, &mut state.storage);
    }
    Ok(())
}

fn get_prop(widget: &Widget, name: &str) -> JsValue {
    let string = |text: &str| -> JsValue { JsString::from(text).into() };
    match (&widget.kind, name) {
        (
            WidgetKind::Label { text }
            | WidgetKind::TextBox { text, .. }
            | WidgetKind::Button { text }
            | WidgetKind::LinkLabel { text, .. }
            | WidgetKind::CheckBox { text, .. },
            "text",
        ) => string(text),
        (WidgetKind::TextBox { align, .. }, "align") => (*align).into(),
        (WidgetKind::LinkLabel { url, .. }, "url") => string(url),
        (WidgetKind::CheckBox { checked, .. }, "checked") => (*checked).into(),
        (WidgetKind::Entry { value, .. }, "value") => string(value),
        (WidgetKind::Entry { max_size, .. }, "maxsize") => (*max_size).into(),
        (WidgetKind::IntEntry { value, min, max }, "value") => mid(*min, *value, *max).into(),
        (WidgetKind::Slider { value, .. }, "value") => (*value).into(),
        (WidgetKind::IntEntry { min, .. } | WidgetKind::Slider { min, .. }, "min") => (*min).into(),
        (WidgetKind::IntEntry { max, .. } | WidgetKind::Slider { max, .. }, "max") => (*max).into(),
        (WidgetKind::Dropdown { options, .. }, "count") => (options.len() as u32).into(),
        (WidgetKind::Dropdown { selected, .. }, "selected")
        | (WidgetKind::ListBox { selected, .. }, "selectedIndex") => (*selected).into(),
        (WidgetKind::Dropdown { options, selected }, "value") => {
            string(&selected_text(options, *selected))
        }
        (WidgetKind::ListBox { items, .. }, "count") => (items.len() as u32).into(),
        (WidgetKind::ListBox { items, selected }, "selected") => {
            string(&selected_text(items, *selected))
        }
        (WidgetKind::PaletteList { names, selected }, "selected") => {
            string(&selected_text(names, *selected))
        }
        (WidgetKind::Color { rgba }, "color") => (*rgba).into(),
        _ => JsValue::undefined(),
    }
}

/// Sets a property silently, as LibreSprite's setters do, and answers
/// whether the widget's value is to be saved to storage.
fn set_prop(widget: &mut Widget, name: &str, value: &JsValue) -> bool {
    match (&mut widget.kind, name) {
        (
            WidgetKind::Label { text }
            | WidgetKind::TextBox { text, .. }
            | WidgetKind::Button { text }
            | WidgetKind::LinkLabel { text, .. }
            | WidgetKind::CheckBox { text, .. },
            "text",
        ) => {
            *text = text_of(value);
            false
        }
        (WidgetKind::TextBox { align, .. }, "align") => {
            *align = int_of(value) as u32;
            false
        }
        (WidgetKind::LinkLabel { url, .. }, "url") => {
            *url = text_of(value);
            false
        }
        (WidgetKind::CheckBox { checked, .. }, "checked") => {
            *checked = value.to_boolean();
            true
        }
        (WidgetKind::Entry { value: text, .. }, "value") => {
            *text = text_of(value);
            true
        }
        (WidgetKind::Entry { max_size, .. }, "maxsize") => {
            *max_size = int_of(value).max(0) as u32;
            false
        }
        (
            WidgetKind::IntEntry {
                value: current,
                min,
                max,
            }
            | WidgetKind::Slider {
                value: current,
                min,
                max,
            },
            "value",
        ) => {
            *current = mid(*min, int_of(value), *max);
            true
        }
        (WidgetKind::IntEntry { min, .. }, "min") => {
            *min = int_of(value);
            false
        }
        (WidgetKind::IntEntry { max, .. }, "max") => {
            *max = int_of(value);
            false
        }
        // A slider's range keeps its value inside, like `ui::Slider`.
        (
            WidgetKind::Slider {
                value: current,
                min,
                max,
            },
            "min",
        ) => {
            *min = int_of(value);
            *current = mid(*min, *current, *max);
            false
        }
        (
            WidgetKind::Slider {
                value: current,
                min,
                max,
            },
            "max",
        ) => {
            *max = int_of(value);
            *current = mid(*min, *current, *max);
            false
        }
        (
            WidgetKind::Dropdown {
                options: list,
                selected,
            }
            | WidgetKind::ListBox {
                items: list,
                selected,
            },
            "selected" | "selectedIndex",
        ) => {
            let index = int_of(value);
            if index >= 0 && (index as usize) < list.len() {
                *selected = index;
            }
            true
        }
        (WidgetKind::Dropdown { options, selected }, "value") => {
            let wanted = text_of(value);
            if let Some(index) = options.iter().position(|option| *option == wanted) {
                *selected = index as i32;
            }
            true
        }
        (WidgetKind::Color { rgba }, "color") => {
            *rgba = color_of(value);
            false
        }
        _ => false,
    }
}

/// `imageView.putImageData(data, width, height)`: copies RGBA bytes into
/// the view; data of the wrong size is refused with LibreSprite's message.
fn put_image_data(
    context: &mut Context,
    id: DialogId,
    index: usize,
    args: &[JsValue],
) -> JsResult<JsValue> {
    let (width, height) = (int(args, 1), int(args, 2));
    let bytes = match args.first() {
        Some(data) => crate::host_api::bytes_of(data, context)?.unwrap_or_default(),
        None => Vec::new(),
    };
    let expected = i64::from(width) * i64::from(height) * 4;
    if width < 0 || height < 0 || bytes.len() as i64 != expected {
        crate::print(
            context,
            &format!(
                "Error: data size {} does not match {width} * {height} * 4 ({expected}).",
                bytes.len()
            ),
        );
        return Ok(JsValue::null());
    }
    with_widget(context, id, index, |widget| {
        if let WidgetKind::ImageView {
            width: w,
            height: h,
            pixels,
        } = &mut widget.kind
        {
            *w = width as u32;
            *h = height as u32;
            *pixels = Arc::from(bytes);
        }
    })?;
    Ok(JsValue::undefined())
}
