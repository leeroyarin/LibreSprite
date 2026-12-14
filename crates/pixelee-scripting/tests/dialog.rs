// SPDX-License-Identifier: GPL-2.0-only

//! Script dialogs (A11): the script-side model of LibreSprite's
//! `app.createDialog`, what the frontend is told, and how user input
//! becomes events.

use pixelee_core::{Depth, Sprite};
use pixelee_scripting::{
    Activation, DialogAction, DialogChange, DialogHost, DialogInput, DialogView, Env, Hooks, Input,
    InputValue, Widget, WidgetKind,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

type Shared<T> = Rc<RefCell<Vec<T>>>;

/// Records what the script hands the frontend.
struct Recorder(Shared<DialogChange>);

impl DialogHost for Recorder {
    fn present(&mut self, changes: Vec<DialogChange>) {
        self.0.borrow_mut().extend(changes);
    }
}

struct Script {
    env: Env,
    changes: Shared<DialogChange>,
    lines: Shared<String>,
}

fn sprite() -> Sprite {
    Sprite::blank(4, 4, Depth::Rgba).unwrap()
}

fn start(source: &str, shown: bool) -> Result<Script, String> {
    let changes = Shared::default();
    let lines = Shared::default();
    let sink = lines.clone();
    let document = sprite();
    let input = Input {
        source: b"",
        sprite: Some(&document),
        filename: "doc.ase",
        layer: None,
        frame: 0,
        version: "9.9.9-test",
        headless: !shown,
        storage: BTreeMap::new(),
    };
    let hooks = Hooks {
        console: Some(Box::new(move |line: &str| {
            sink.borrow_mut().push(line.to_owned());
        })),
        dialogs: shown.then(|| Box::new(Recorder(changes.clone())) as Box<dyn DialogHost>),
        ..Hooks::default()
    };
    let mut env = Env::new(&input, hooks).map_err(|error| error.to_string())?;
    let result = env.run(source.as_bytes(), &[]);
    let script = Script {
        env,
        changes,
        lines,
    };
    match result {
        Ok(_) => Ok(script),
        Err(error) => Err(format!("{error} | {:?}", script.changes.borrow())),
    }
}

fn shown(source: &str) -> Script {
    start(source, true).unwrap()
}

impl Script {
    fn take_changes(&self) -> Vec<DialogChange> {
        std::mem::take(&mut *self.changes.borrow_mut())
    }

    fn take_lines(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.borrow_mut())
    }

    fn opened(&self) -> DialogView {
        match self.take_changes().as_slice() {
            [DialogChange::Open(view)] => view.clone(),
            other => panic!("expected one opened dialog, got {other:?}"),
        }
    }

    fn input(&mut self, dialog: u64, action: DialogAction) -> Option<Sprite> {
        let document = sprite();
        self.env
            .deliver(
                &DialogInput { dialog, action },
                Activation {
                    sprite: Some(&document),
                    filename: "doc.ase",
                    ..Activation::default()
                },
            )
            .unwrap()
    }
}

fn names(view: &DialogView) -> Vec<&str> {
    view.widgets
        .iter()
        .map(|widget| widget.name.as_str())
        .collect()
}

const LOG_EVENTS: &str =
    "setEventHandler((...args) => { if (args[0] !== 'init') console.log(args.join(' ')); });";

#[test]
fn a_dialog_opens_when_the_run_ends_with_its_rows() {
    let script = shown(
        r#"
        const dialog = app.createDialog("gallery");
        dialog.title = "Widget Gallery";
        dialog.addLabel("Name:", "nameLabel");
        dialog.addEntry("", "name");
        dialog.addBreak();
        dialog.addBreak();
        dialog.addEntry("Level:", "level");
        dialog.addBreak();
        dialog.addButton("OK", "ok");
        "#,
    );
    let view = script.opened();
    assert_eq!(view.title, "Widget Gallery");
    assert!(view.closable);
    assert_eq!(
        names(&view),
        ["nameLabel", "name", "level-label", "level", "ok"]
    );
    // Consecutive breaks make no empty row; the labelled entry shares a row.
    assert_eq!(view.rows, [vec![0, 1], vec![2, 3], vec![4]]);
    assert_eq!(
        view.widgets[2].kind,
        WidgetKind::Label {
            text: "Level:".into()
        }
    );
}

#[test]
fn every_widget_starts_as_in_libresprite() {
    let script = shown(
        r#"
        const d = app.createDialog("all");
        d.addLabel("label", "a"); d.addBreak();
        d.addTextBox("box", "b"); d.addBreak();
        d.addButton("button", "c"); d.addBreak();
        d.addLinkLabel("link", "https://example.com", "d"); d.addBreak();
        d.addCheckBox("check", "e"); d.addBreak();
        d.addEntry("", "f"); d.addBreak();
        d.addIntEntry("", "g", 5, 9); d.addBreak();
        d.addDropDown("h"); d.addBreak();
        d.addListBox("i"); d.addBreak();
        d.addSlider("j", -10, 10); d.addBreak();
        d.addSlider("k", 3, 8); d.addBreak();
        d.addImageView("l"); d.addBreak();
        d.addPaletteListBox("m"); d.addBreak();
        d.addColor("n", 0xff0000ff);
        "#,
    );
    let kinds: Vec<_> = script
        .opened()
        .widgets
        .into_iter()
        .map(|widget| widget.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            WidgetKind::Label {
                text: "label".into()
            },
            WidgetKind::TextBox {
                text: "box".into(),
                align: 0
            },
            WidgetKind::Button {
                text: "button".into()
            },
            WidgetKind::LinkLabel {
                text: "link".into(),
                url: "https://example.com".into()
            },
            WidgetKind::CheckBox {
                text: "check".into(),
                checked: false
            },
            WidgetKind::Entry {
                value: String::new(),
                max_size: 40
            },
            WidgetKind::IntEntry {
                value: 0,
                min: 5,
                max: 9
            },
            WidgetKind::Dropdown {
                options: vec![],
                selected: -1
            },
            WidgetKind::ListBox {
                items: vec![],
                selected: -1
            },
            // A slider's value starts at 0 kept inside its range.
            WidgetKind::Slider {
                value: 0,
                min: -10,
                max: 10
            },
            WidgetKind::Slider {
                value: 3,
                min: 3,
                max: 8
            },
            WidgetKind::ImageView {
                width: 0,
                height: 0,
                pixels: std::sync::Arc::from(Vec::new())
            },
            WidgetKind::PaletteList {
                names: vec![],
                selected: -1
            },
            WidgetKind::Color { rgba: 0xff0000ff },
        ]
    );
}

#[test]
fn widget_properties_read_and_set_silently() {
    let script = shown(&format!(
        r#"{LOG_EVENTS}
        const d = app.createDialog("props");
        const box = d.addTextBox("box", "box");
        const link = d.addLinkLabel("link", "a", "link");
        const check = d.addCheckBox("check", "check");
        const entry = d.addEntry("", "entry");
        const int = d.addIntEntry("", "int", 0, 10);
        const slider = d.addSlider("slider", 0, 10);
        const color = d.addColor("color", 1);
        box.text = "new box"; box.align = 0x02000000;
        link.url = "https://example.org";
        check.checked = true;
        entry.value = "typed"; entry.maxsize = 3;
        int.value = 50;
        slider.value = -4;
        color.color = 0x11223344;
        console.log([box.text, box.align, link.url, check.checked, entry.value, entry.maxsize,
            int.value, slider.value, color.color].join(","));
        int.min = 20; console.log(int.value);
        slider.min = 5; console.log(slider.value);
        "#
    ));
    // The setters raise no events.
    assert_eq!(
        script.take_lines(),
        [
            "new box,33554432,https://example.org,true,typed,3,10,0,287454020",
            "20",
            "5"
        ]
    );
}

#[test]
fn dropdowns_list_boxes_and_palette_lists_follow_libresprite() {
    let script = shown(&format!(
        r#"{LOG_EVENTS}
        const d = app.createDialog("lists");
        const drop = d.addDropDown("drop");
        drop.addOption("one"); drop.addOption("two"); drop.addOption("three");
        console.log("dropdown", drop.count, drop.selected, drop.value);
        drop.value = "three"; console.log(drop.selected);
        drop.value = "missing"; console.log(drop.selected);
        drop.selected = 9; console.log(drop.selected);
        drop.removeOption(0); console.log(drop.selected, drop.value);
        drop.removeOption(1); console.log(drop.selected, drop.value === "");
        drop.clear(); console.log(drop.count, drop.selected);
        const list = d.addListBox("list");
        console.log("list", list.add("a"), list.add("b"), list.add("c"), list.selectedIndex);
        list.selectedIndex = 2; console.log(list.selected);
        list.remove(0); console.log(list.selectedIndex, list.selected);
        list.remove(1); console.log(list.selectedIndex, list.count);
        const palettes = d.addPaletteListBox("palettes");
        console.log("palettes", palettes.addPalette("Demo"), palettes.selected === "");
        "#
    ));
    assert_eq!(
        script.take_lines(),
        [
            "dropdown 3 0 one",
            "2",
            "2",
            "2",
            "1 three",
            "-1 true",
            "0 -1",
            "list 0 1 2 -1",
            "c",
            "1 c",
            "-1 1",
            "palettes undefined true",
            // Adding the first option selected it, which LibreSprite reports
            // as a change once the run's own code is done.
            "drop_change",
        ]
    );
}

#[test]
fn get_returns_the_same_widget_and_ids_follow_libresprite() {
    let script = shown(
        r#"
        const d = app.createDialog("ids");
        const button = d.addButton("Go", "go");
        const plain = d.addLabel("no id");
        plain.id = "later";
        plain.id = "ignored";
        button.id = "renamed";
        console.log(d.get("go") === button, d.get("later"), plain.id, button.id, d.get("missing"));
        console.log(d.addEntry("Name:", "name") === d.get("name"), d.get("name-label").text);
        "#,
    );
    assert_eq!(
        script.take_lines(),
        ["true null later go null", "true Name:"]
    );
}

#[test]
fn image_views_take_rgba_data_of_the_right_size() {
    let script = shown(
        r#"
        const view = app.createDialog("img").addImageView("view");
        console.log(view.putImageData(new Uint8Array(2 * 1 * 4).fill(7), 2, 1));
        console.log(view.putImageData(new Uint8Array(3), 2, 1));
        "#,
    );
    assert_eq!(
        script.take_lines(),
        [
            "undefined",
            "Error: data size 3 does not match 2 * 1 * 4 (8).",
            "null"
        ]
    );
    assert_eq!(
        script.opened().widgets[0].kind,
        WidgetKind::ImageView {
            width: 2,
            height: 1,
            pixels: std::sync::Arc::from(vec![7; 8])
        }
    );
}

#[test]
fn input_becomes_events_and_values_the_script_sees_and_stores() {
    let mut script = shown(
        r#"
        var d = app.createDialog("form");
        var name = d.addEntry("", "name");
        var check = d.addCheckBox("Check", "check");
        var go = d.addButton("Go", "go");
        var level = d.addSlider("level", 0, 10);
        var pick = d.addDropDown("pick");
        pick.addOption("a"); pick.addOption("b");
        setEventHandler((...args) => {
            if (args[0] === "init" || args[0] === "pick_change") return;
            console.log(args.join(" "), name.value, check.checked, level.value, pick.value,
                storage.get("name"), storage.get("level"), storage.get("pick"), d.width, d.height);
        });
        "#,
    );
    let id = script.opened().id;
    script.input(id, DialogAction::Change(0, InputValue::Text("Ada".into())));
    script.input(id, DialogAction::Change(1, InputValue::Checked(true)));
    script.input(id, DialogAction::Click(1));
    script.input(id, DialogAction::Change(3, InputValue::Number(99)));
    script.input(id, DialogAction::Change(4, InputValue::Selected(1)));
    script.input(id, DialogAction::Click(2));
    script.input(id, DialogAction::Resize(320, 200));
    assert_eq!(
        script.take_lines(),
        [
            "name_change Ada false 0 a Ada null a 0 0",
            "check_change Ada true 0 a Ada null a 0 0",
            "check_click Ada true 0 a Ada null a 0 0",
            "level_change Ada true 10 a Ada 10 a 0 0",
            "go_click Ada true 10 b Ada 10 b 0 0",
            "form_resize 320 200 Ada true 10 b Ada 10 b 320 200",
        ]
    );
    // User input is not echoed back to the frontend.
    assert_eq!(script.take_changes(), []);
}

#[test]
fn input_that_does_not_fit_raises_nothing() {
    let mut script = shown(&format!(
        r#"{LOG_EVENTS}
        var d = app.createDialog("form");
        d.addLabel("text", "label");
        d.addDropDown("pick");
        "#
    ));
    let id = script.opened().id;
    assert!(script.input(id, DialogAction::Click(0)).is_none());
    assert!(
        script
            .input(id, DialogAction::Change(0, InputValue::Text("x".into())))
            .is_none()
    );
    assert!(
        script
            .input(id, DialogAction::Change(1, InputValue::Selected(0)))
            .is_none()
    );
    assert!(script.input(id, DialogAction::Click(7)).is_none());
    assert!(script.input(id + 1000, DialogAction::Close).is_none());
    assert_eq!(script.take_lines(), Vec::<String>::new());
}

#[test]
fn closing_by_the_user_raises_close_and_ends_input() {
    let mut script = shown(&format!(
        r#"{LOG_EVENTS}
        var d = app.createDialog("main");
        d.addButton("Go", "go");
        "#
    ));
    let id = script.opened().id;
    script.input(id, DialogAction::Close);
    script.input(id, DialogAction::Click(0));
    assert_eq!(script.take_lines(), ["main_close"]);
    // The frontend closed it already.
    assert_eq!(script.take_changes(), []);
}

#[test]
fn a_handler_update_sends_only_what_the_script_set() {
    let mut script = shown(
        r#"
        var d = app.createDialog("live");
        var status = d.addLabel("idle", "status");
        var name = d.addEntry("", "name");
        d.addButton("Go", "go");
        setEventHandler((event) => {
            if (event !== "go_click") return;
            name.value;
            status.text = "busy " + name.value;
            d.title = "Working";
        });
        "#,
    );
    let id = script.opened().id;
    script.input(
        id,
        DialogAction::Change(1, InputValue::Text("typed".into())),
    );
    script.input(id, DialogAction::Click(2));
    assert_eq!(
        script.take_changes(),
        [DialogChange::Update {
            id,
            title: Some("Working".into()),
            closable: None,
            widgets: vec![(
                0,
                Widget {
                    name: "status".into(),
                    kind: WidgetKind::Label {
                        text: "busy typed".into()
                    }
                }
            )],
        }]
    );
}

#[test]
fn widgets_added_after_opening_are_not_shown() {
    let mut script = shown(
        r#"
        var d = app.createDialog("late");
        d.addButton("Go", "go");
        setEventHandler((event) => {
            if (event === "go_click") { d.addLabel("late", "late").text = "changed"; d.canClose = false; }
        });
        "#,
    );
    let id = script.opened().id;
    script.input(id, DialogAction::Click(0));
    assert_eq!(
        script.take_changes(),
        [DialogChange::Update {
            id,
            title: None,
            closable: Some(false),
            widgets: vec![],
        }]
    );
}

#[test]
fn the_script_closes_its_dialogs_and_they_close_with_its_environment() {
    let mut script = shown(
        r#"
        var shown = app.createDialog("shown");
        var gone = app.createDialog("gone");
        gone.close();
        var other = app.createDialog("other");
        setEventHandler((event) => { if (event === "close") shown.close(); });
        "#,
    );
    let opened: Vec<_> = script
        .take_changes()
        .into_iter()
        .map(|change| match change {
            DialogChange::Open(view) => view.id,
            other => panic!("{other:?}"),
        })
        .collect();
    // A dialog closed before it opened never shows.
    assert_eq!(opened.len(), 2);
    let document = sprite();
    script
        .env
        .dispatch(
            &[pixelee_scripting::EventArg::Str("close")],
            Activation {
                sprite: Some(&document),
                ..Activation::default()
            },
        )
        .unwrap();
    assert_eq!(script.take_changes(), [DialogChange::Close(opened[0])]);
    let changes = script.changes.clone();
    drop(script);
    assert_eq!(*changes.borrow(), [DialogChange::Close(opened[1])]);
}

#[test]
fn dialogs_built_before_an_error_still_open() {
    let error = start(
        r#"
        app.createDialog("broken").addLabel("half", "half");
        throw new Error("after the dialog");
        "#,
        true,
    )
    .err()
    .unwrap();
    assert!(error.contains("after the dialog"), "{error}");
    assert!(error.contains("Open(DialogView"), "{error}");
}

#[test]
fn headless_dialogs_are_built_but_never_shown() {
    let script = start(
        r#"
        const d = app.createDialog("batch");
        d.addButton("Go", "go").text = "Run";
        console.log(d !== null, d.get("go").text, d.width, d.height, d.canClose);
        "#,
        false,
    )
    .unwrap();
    assert_eq!(script.take_lines(), ["true Run 0 0 true"]);
    assert_eq!(script.take_changes(), []);
}
