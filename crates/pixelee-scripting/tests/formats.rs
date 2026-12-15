// SPDX-License-Identifier: GPL-2.0-only

//! The `file` object (A14): LibreSprite's registration and reply checks and
//! messages, the frames a save receives, and dialog input that reaches an
//! activation while it runs.

use pixelee_core::{Depth, Image, Layer, LayerFlag, PaletteEntry, Sprite};
use pixelee_scripting::{
    Access, Activation, CodecReply, DialogAction, DialogChange, DialogHost, DialogInput, Env,
    EventArg, FormatHost, Hooks, Input, Permission, ScriptFormat,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Seen {
    registered: Vec<ScriptFormat>,
    replies: Vec<(i32, CodecReply)>,
    resets: Vec<i32>,
    console: Vec<String>,
}

/// Request 7 is the only one waiting.
struct FakeFormats(Rc<RefCell<Seen>>);

impl FormatHost for FakeFormats {
    fn register(&mut self, format: ScriptFormat) {
        self.0.borrow_mut().registered.push(format);
    }

    fn settle(&mut self, id: i32, reply: CodecReply) -> bool {
        self.0.borrow_mut().replies.push((id, reply));
        id == 7
    }

    fn reset_watchdog(&mut self, id: i32) -> bool {
        self.0.borrow_mut().resets.push(id);
        id == 7
    }
}

fn script() -> PathBuf {
    PathBuf::from("formats/codec.js")
}

fn env(access: Access, dialogs: Option<Box<dyn DialogHost>>) -> (Env, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let console = seen.clone();
    let input = Input {
        source: b"",
        sprite: None,
        filename: "",
        layer: None,
        frame: 0,
        version: "test",
        headless: true,
        storage: BTreeMap::new(),
    };
    let hooks = Hooks {
        access,
        script: Some(script()),
        console: Some(Box::new(move |line: &str| {
            console.borrow_mut().console.push(line.to_owned());
        })),
        formats: Some(Box::new(FakeFormats(seen.clone()))),
        dialogs,
        ..Hooks::default()
    };
    (Env::new(&input, hooks).unwrap(), seen)
}

fn all_access() -> Access {
    Access::Granted(
        [Permission::FsRead, Permission::FsWrite]
            .into_iter()
            .collect(),
    )
}

/// The reply `file.onLoad(7, <expression>)` gives.
fn reply(expression: &str) -> CodecReply {
    let (mut env, seen) = env(all_access(), None);
    env.run(format!("file.onLoad(7, {expression});").as_bytes(), &[])
        .unwrap();
    let (id, reply) = seen.borrow_mut().replies.pop().expect("a reply");
    assert_eq!(id, 7);
    reply
}

fn invalid(expression: &str) -> String {
    match reply(expression) {
        CodecReply::Invalid(message) => message,
        _ => panic!("{expression} passed the checks"),
    }
}

fn sprite_of(expression: &str) -> Sprite {
    match reply(expression) {
        CodecReply::Sprite(sprite) => *sprite,
        CodecReply::Invalid(message) => panic!("{expression}: {message}"),
        _ => panic!("{expression} gave no sprite"),
    }
}

const USAGE: &str = "file.registerFormat: expected {name, extensions, load, save}";

#[test]
fn register_format_checks_its_spec_and_permissions() {
    let (mut env, seen) = env(all_access(), None);
    env.run(
        br#"
const results = [
  file.registerFormat(5),
  file.registerFormat([1]),
  file.registerFormat({name: "", extensions: "x"}),
  file.registerFormat({name: "N"}),
  file.registerFormat({name: "N", extensions: 3}),
  file.registerFormat(Object.assign([], {name: "N", extensions: "n"})),
];
if (!results.every((r) => r === null)) throw new Error("expected null");
file.registerFormat({name: "PPM/PGM", extensions: "ppm,,pgm,", load: true, save: true});
new File().registerFormat({name: "Odd", extensions: "odd", load: 1, save: "yes"});
"#,
        &[],
    )
    .unwrap();
    let seen = seen.borrow();
    assert_eq!(seen.console, vec![USAGE; 6]);
    assert_eq!(
        seen.registered,
        vec![
            ScriptFormat {
                script: script(),
                name: "PPM/PGM".into(),
                extensions: vec!["ppm".into(), "pgm".into()],
                load: true,
                save: true,
            },
            // Only true booleans count, as in LibreSprite's JSON.
            ScriptFormat {
                script: script(),
                name: "Odd".into(),
                extensions: vec!["odd".into()],
                load: false,
                save: false,
            },
        ]
    );
}

#[test]
fn loading_and_saving_formats_need_the_file_permissions() {
    for (spec, permission) in [
        ("load: true", Permission::FsRead),
        ("save: true", Permission::FsWrite),
    ] {
        let others: Access = Access::Granted(
            [Permission::FsRead, Permission::FsWrite]
                .into_iter()
                .filter(|&other| other != permission)
                .collect(),
        );
        let (mut env, seen) = env(others, None);
        let error = env
            .run(
                format!("file.registerFormat({{name: \"N\", extensions: \"n\", {spec}}});")
                    .as_bytes(),
                &[],
            )
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with(&format!("Error: {} (", permission.deny_message())),
            "{error}"
        );
        assert!(seen.borrow().registered.is_empty());
    }
}

#[test]
fn replies_settle_requests_and_unknown_ids_are_reported() {
    let (mut env, seen) = env(all_access(), None);
    env.run(
        br#"
file.onSave(7, new Uint8Array([1, 2]));
file.onLoadError(7, "bad header");
file.onSaveError("7", 42);
file.resetWatchdog(7.9);
file.onLoad(8, new Uint8ClampedArray([3]));
file.onSaveError(9, "x");
file.resetWatchdog(10);
"#,
        &[],
    )
    .unwrap();
    let seen = seen.borrow();
    assert_eq!(
        seen.replies,
        vec![
            (7, CodecReply::Bytes(vec![1, 2])),
            (7, CodecReply::Error("bad header".into())),
            (7, CodecReply::Error("42".into())),
            (8, CodecReply::Bytes(vec![3])),
            (9, CodecReply::Error("x".into())),
        ]
    );
    assert_eq!(seen.resets, [7, 10]);
    assert_eq!(
        seen.console,
        [
            "file.onLoad: unknown or completed request id 8",
            "file.onSaveError: unknown or completed request id 9",
            "file.resetWatchdog: unknown or completed request id 10",
        ]
    );
}

#[test]
fn load_replies_are_checked_in_libresprites_order() {
    let frame = |extra: &str| {
        format!("{{width: 1, height: 1, format: \"RGBA\", data: new Uint8Array(4){extra}}}")
    };
    let indexed = |extra: &str| {
        format!("{{width: 1, height: 1, format: \"INDEXED\", data: new Uint8Array(1){extra}}}")
    };
    let cases: Vec<(String, String)> = vec![
        (
            "null".into(),
            "format codec: expected { frames: [...] }".into(),
        ),
        (
            "[1]".into(),
            "format codec: expected { frames: [...] }".into(),
        ),
        (
            "() => 1".into(),
            "format codec: expected { frames: [...] }".into(),
        ),
        (
            "{frames: 3}".into(),
            "format codec: frames must be an array".into(),
        ),
        ("{frames: []}".into(), "format codec: no frames".into()),
        (
            "{frames: new Array(10001)}".into(),
            "format codec: too many frames (10001)".into(),
        ),
        (
            "{frames: new Array(10000)}".into(),
            "format codec: frame 1 is not an object".into(),
        ),
        (
            "{frames: [5]}".into(),
            "format codec: frame 1 is not an object".into(),
        ),
        (
            format!("{{frames: [{}, {{width: 1}}]}}", frame("")),
            "format codec: frame 2: missing width/height".into(),
        ),
        (
            "{width: \"1\", height: 1}".into(),
            "format codec: frame 1: missing width/height".into(),
        ),
        (
            "{width: 0.5, height: 1}".into(),
            "format codec: bad frame dimensions (0x1)".into(),
        ),
        (
            "{width: 16385, height: 1}".into(),
            "format codec: bad frame dimensions (16385x1)".into(),
        ),
        (
            format!(
                "{{frames: [{}, {{width: 2, height: 1, format: \"RGBA\", data: new Uint8Array(8)}}]}}",
                frame("")
            ),
            "format codec: frames have different sizes".into(),
        ),
        (
            "{width: 1, height: 1, format: \"RGBX\"}".into(),
            "format codec: unknown frame format \"RGBX\"".into(),
        ),
        (
            "{width: 1, height: 1}".into(),
            "format codec: unknown frame format \"\"".into(),
        ),
        (
            format!("{{frames: [{}, {}]}}", frame(""), indexed("")),
            "format codec: frames have different pixel formats".into(),
        ),
        (
            "{width: 1, height: 1, format: \"RGBA\", data: [1, 2, 3, 4]}".into(),
            "format codec: frame 1: missing pixel data".into(),
        ),
        (
            "{width: 1, height: 1, format: \"RGB\", data: new Uint8Array(4)}".into(),
            "format codec: frame 1: data size mismatch".into(),
        ),
        (
            indexed(", palette: []"),
            "format codec: frame 1: bad palette".into(),
        ),
        (
            indexed(", palette: new Array(257).fill(0)"),
            "format codec: frame 1: bad palette".into(),
        ),
        (
            indexed(", palette: 5"),
            "format codec: frame 1: bad palette".into(),
        ),
        (
            indexed(", transparentIndex: 256"),
            "format codec: frame 1: bad transparent index".into(),
        ),
        (
            indexed(", transparentIndex: \"1\""),
            "format codec: frame 1: bad transparent index".into(),
        ),
    ];
    for (expression, message) in cases {
        assert_eq!(invalid(&expression), message, "{expression}");
    }
}

#[test]
fn load_replies_build_one_layer_with_a_cel_per_frame() {
    let sprite = sprite_of(
        "{frames: [
          {width: 2, height: 1, format: \"RGBA\", data: new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8])},
          {width: 2, height: 1, format: \"RGBA\", data: new Uint8Array([0, 9, 9, 9, 9, 9, 9, 9, 9]).subarray(1)}]}",
    );
    assert_eq!(sprite.depth, Depth::Rgba);
    assert_eq!(
        (sprite.width, sprite.height, sprite.frames().len()),
        (2, 1, 2)
    );
    assert_eq!(sprite.layers().len(), 1);
    let layer = &sprite.layers()[0];
    assert!(!layer.flags().contains(LayerFlag::Background));
    assert_eq!(
        sprite.image(0, layer.id()).unwrap().to_bytes(),
        [1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(sprite.image(1, layer.id()).unwrap().to_bytes(), [9; 8]);

    let gray =
        sprite_of("{width: 1, height: 1, format: \"GRAYA\", data: new Uint8Array([7, 128])}");
    let layer = gray.layers()[0].id();
    assert_eq!(gray.image(0, layer).unwrap().to_bytes(), [7, 7, 7, 128]);

    let rgb = sprite_of("{width: 1, height: 1, format: \"RGB\", data: new Uint8Array([1, 2, 3])}");
    assert!(rgb.layers()[0].flags().contains(LayerFlag::Background));
    assert_eq!(rgb.layers()[0].name(), "Background");
}

#[test]
fn indexed_replies_keep_palettes_and_the_transparent_index() {
    let sprite = sprite_of(
        "{frames: [
          {width: 1, height: 1, format: \"INDEXED\", data: new Uint8Array([1]), palette: [0, 0xff0000ff], transparentIndex: 1},
          {width: 1, height: 1, format: \"INDEXED\", data: new Uint8Array([0]), palette: [0x80112233]}]}",
    );
    assert_eq!(sprite.depth, Depth::Indexed);
    assert_eq!(sprite.transparent, 1);
    assert!(!sprite.layers()[0].flags().contains(LayerFlag::Background));
    let colors = |frame: u16| -> Vec<[u8; 4]> {
        sprite.palettes[&frame]
            .iter()
            .map(|entry| entry.color)
            .collect()
    };
    // Red is in the low byte, as in LibreSprite's colors.
    assert_eq!(colors(0), [[0, 0, 0, 0], [255, 0, 0, 255]]);
    assert_eq!(colors(1), [[0x33, 0x22, 0x11, 0x80]]);
    let layer = sprite.layers()[0].id();
    assert_eq!(sprite.image(0, layer).unwrap().to_bytes(), [1]);

    let opaque = sprite_of(
        "{width: 1, height: 1, format: \"INDEXED\", data: new Uint8Array([0]), palette: [1]}",
    );
    assert!(opaque.layers()[0].flags().contains(LayerFlag::Background));
}

/// What a `format_save` handler receives for `sprite`, as JSON.
fn save_payload(sprite: &Sprite) -> String {
    let (mut env, seen) = env(all_access(), None);
    env.run(
        br#"setEventHandler((name, id, path, frames) => {
  if (name !== "format_save") return;
  console.log(JSON.stringify(frames.map((f) => ({
    width: f.width, height: f.height, format: f.format, bytes: f.data instanceof Uint8Array,
    data: Array.from(f.data), palette: f.palette, transparentIndex: f.transparentIndex,
  }))));
});"#,
        &[],
    )
    .unwrap();
    env.dispatch(
        &[
            EventArg::Str("format_save"),
            EventArg::Num(7.0),
            EventArg::Str("out.x"),
            EventArg::Frames(sprite),
        ],
        Activation::default(),
    )
    .unwrap();
    seen.borrow_mut().console.pop().expect("the frames")
}

#[test]
fn saves_receive_each_frame_rendered_in_the_sprite_format() {
    let mut rgba = Sprite::from_image(
        Image::from_bytes(2, 1, Depth::Rgba, vec![1, 2, 3, 255, 4, 5, 6, 128]).unwrap(),
    )
    .unwrap();
    let hidden = rgba.add_layer(Layer::image("Hidden"), 0).unwrap();
    rgba.edit_layer(hidden, |layer| layer.set_visible(false))
        .unwrap();
    rgba.set_cel(
        0,
        hidden,
        pixelee_core::Cel::image(Image::from_bytes(2, 1, Depth::Rgba, vec![9; 8]).unwrap()),
    )
    .unwrap();
    rgba.append_frame(100).unwrap();
    assert_eq!(
        save_payload(&rgba),
        r#"[{"width":2,"height":1,"format":"RGBA","bytes":true,"data":[1,2,3,255,4,5,6,128]},{"width":2,"height":1,"format":"RGBA","bytes":true,"data":[0,0,0,0,0,0,0,0]}]"#
    );

    let gray = Sprite::from_image(
        Image::from_bytes(2, 1, Depth::Grayscale, vec![10, 255, 200, 255]).unwrap(),
    )
    .unwrap();
    assert_eq!(
        save_payload(&gray),
        r#"[{"width":2,"height":1,"format":"GRAY","bytes":true,"data":[10,200]}]"#
    );

    let mut indexed =
        Sprite::from_image(Image::from_bytes(2, 1, Depth::Indexed, vec![1, 2]).unwrap()).unwrap();
    let entry = |color| PaletteEntry { color, name: None };
    indexed.palettes.insert(
        0,
        vec![
            entry([0, 0, 0, 0]),
            entry([255, 0, 0, 255]),
            entry([1, 2, 3, 4]),
        ],
    );
    indexed.transparent = 0;
    assert_eq!(
        save_payload(&indexed),
        r#"[{"width":2,"height":1,"format":"INDEXED","bytes":true,"data":[1,2],"palette":[0,4278190335,67305985],"transparentIndex":0}]"#
    );
    // A transparent index past the palette is left out.
    indexed.transparent = 3;
    assert!(!save_payload(&indexed).contains("transparentIndex"));
}

#[test]
fn byte_event_arguments_arrive_as_uint8_arrays() {
    let (mut env, seen) = env(all_access(), None);
    env.run(
        br#"setEventHandler((name, id, path, data) => {
  if (name === "format_load") console.log(data instanceof Uint8Array, Array.from(data).join());
});"#,
        &[],
    )
    .unwrap();
    env.dispatch(
        &[
            EventArg::Str("format_load"),
            EventArg::Num(7.0),
            EventArg::Str("in.x"),
            EventArg::Bytes(&[5, 6, 7]),
        ],
        Activation::default(),
    )
    .unwrap();
    assert_eq!(seen.borrow().console.last().unwrap(), "true 5,6,7");
}

/// Hands each dialog change to the test thread.
struct SharedDialogs(Arc<Mutex<Vec<DialogChange>>>);

impl DialogHost for SharedDialogs {
    fn present(&mut self, changes: Vec<DialogChange>) {
        self.0.lock().unwrap().extend(changes);
    }
}

#[test]
fn inbox_input_reaches_the_running_activation() {
    let shown = Arc::new(Mutex::new(Vec::new()));
    let (mut env, seen) = env(all_access(), Some(Box::new(SharedDialogs(shown.clone()))));
    env.run(
        br#"let keep = null;
setEventHandler((name) => {
  if (name === "go") {
    const dialog = app.createDialog("ask");
    dialog.addButton("OK", "ok");
    keep = setInterval(() => {}, 20);
  } else if (name === "ok_click") {
    clearInterval(keep);
    console.log("clicked");
  }
});"#,
        &[],
    )
    .unwrap();
    let inbox = env.inbox();
    // The dialog shows while the activation still runs, and the click is
    // delivered into it.
    let clicker = std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let view = loop {
            let opened = shown
                .lock()
                .unwrap()
                .iter()
                .find_map(|change| match change {
                    DialogChange::Open(view) => Some(view.clone()),
                    _ => None,
                });
            if let Some(view) = opened {
                break view;
            }
            assert!(started.elapsed().as_secs() < 10, "no dialog");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let button = view
            .widgets
            .iter()
            .position(|widget| widget.name == "ok")
            .unwrap();
        inbox.send(DialogInput {
            dialog: view.id,
            action: DialogAction::Click(button),
        });
    });
    env.dispatch(&[EventArg::Str("go")], Activation::default())
        .unwrap();
    clicker.join().unwrap();
    assert_eq!(seen.borrow().console.last().unwrap(), "clicked");
    assert!(env.take_inbox().is_empty());

    // Input sent when nothing runs waits for the caller to deliver it.
    let input = DialogInput {
        dialog: pixelee_scripting::DialogId::default(),
        action: DialogAction::Click(0),
    };
    env.inbox().send(input.clone());
    assert_eq!(env.take_inbox(), [input]);
}
