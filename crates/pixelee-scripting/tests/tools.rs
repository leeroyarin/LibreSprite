// SPDX-License-Identifier: GPL-2.0-only

//! The `tools` object (A13): LibreSprite's option checks and messages, the
//! gestures it asks the host for, and the undo steps its calls make.

use pixelee_core::brush::BrushPattern;
use pixelee_core::{BrushType, Depth, Image, Layer, Sprite};
use pixelee_scripting::{
    Activation, Env, EventArg, Gesture, Hooks, Input, NoPlatform, Pointer, PointerEvent, Steps,
    Text, ToolCall, ToolHost, ToolOutcome, ToolRequest,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What the fake host was asked: the method, layer position, frame and call.
type Calls = Rc<RefCell<Vec<(&'static str, usize, u16, ToolCall)>>>;

/// Names layer 0 after the method it ran, or changes nothing for the
/// `zoom` tool, or fails for the `hand` tool.
struct FakeTools {
    active: &'static str,
    calls: Calls,
}

impl ToolHost for FakeTools {
    fn active_tool(&self) -> String {
        self.active.to_owned()
    }

    fn run_tool(&mut self, request: ToolRequest<'_>) -> Result<Option<ToolOutcome>, String> {
        let position = request
            .sprite
            .layers()
            .iter()
            .position(|layer| layer.id() == request.layer)
            .unwrap();
        self.calls.borrow_mut().push((
            request.method,
            position,
            request.frame,
            request.call.clone(),
        ));
        let label = match request.call {
            ToolCall::Gesture(gesture) if gesture.tool == "zoom" => return Ok(None),
            ToolCall::Gesture(gesture) if gesture.tool == "hand" => {
                return Err(format!("{}: the host failed", request.method));
            }
            ToolCall::Gesture(gesture) => gesture.tool.clone(),
            ToolCall::Text(_) => "Paste Text".to_owned(),
        };
        let mut sprite = request.sprite.clone();
        let id = sprite.layers()[0].id();
        sprite
            .edit_layer(id, |layer| layer.set_name(request.method))
            .unwrap();
        Ok(Some(ToolOutcome { sprite, label }))
    }
}

/// A 4×4 sprite with two frames, an image layer and a hidden and a locked
/// layer above it.
fn sprite() -> Sprite {
    let image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    let mut sprite = Sprite::from_image(image).unwrap();
    sprite.append_frame(100).unwrap();
    let hidden = sprite.add_layer(Layer::image("Hidden"), 0).unwrap();
    sprite
        .edit_layer(hidden, |layer| layer.set_visible(false))
        .unwrap();
    let locked = sprite.add_layer(Layer::image("Locked"), 0).unwrap();
    sprite
        .edit_layer(locked, |layer| {
            layer.set_flag(pixelee_core::LayerFlag::Editable, false);
        })
        .unwrap();
    sprite
}

struct Run {
    env: Env,
    result: Result<Option<Sprite>, String>,
    calls: Calls,
}

fn run_with(source: &str, start: Option<&Sprite>, tools: bool, script: Option<&Path>) -> Run {
    let calls = Calls::default();
    let input = Input {
        source: b"",
        sprite: start,
        filename: "doc.ase",
        layer: start.map(|sprite| sprite.layers()[0].id()),
        frame: 1,
        version: "9.9.9-test",
        headless: false,
        storage: BTreeMap::new(),
    };
    let hooks = Hooks {
        platform: Some(Box::new(NoPlatform)),
        script: script.map(Path::to_path_buf),
        tools: tools.then(|| {
            Box::new(FakeTools {
                active: "spray",
                calls: calls.clone(),
            }) as Box<dyn ToolHost>
        }),
        ..Hooks::default()
    };
    let mut env = Env::new(&input, hooks).unwrap();
    let result = env
        .run(source.as_bytes(), &[])
        .map_err(|error| error.to_string());
    Run { env, result, calls }
}

fn run(source: &str) -> Run {
    run_with(source, Some(&sprite()), true, None)
}

/// The message a script's only call fails with.
fn error(source: &str) -> String {
    run(source).result.unwrap_err()
}

fn assert_error(source: &str, message: &str) {
    let error = error(source);
    assert!(
        error.starts_with(&format!("Error: {message} (")),
        "{source}: {error}"
    );
}

fn gesture(run: &Run, index: usize) -> Gesture {
    match &run.calls.borrow()[index].3 {
        ToolCall::Gesture(gesture) => gesture.clone(),
        ToolCall::Text(_) => panic!("a text call"),
    }
}

fn events(gesture: &Gesture) -> Vec<(Pointer, i32, i32)> {
    gesture
        .events
        .iter()
        .map(|event| (event.pointer, event.x, event.y))
        .collect()
}

#[test]
fn options_must_be_an_object_and_need_a_host_and_a_document() {
    for (source, message) in [
        ("tools.line()", "tools.line: the options must be an object"),
        ("tools.fill(3)", "tools.fill: the options must be an object"),
        (
            "tools.curve([])",
            "tools.curve: the options must be an object",
        ),
        (
            "tools.text('a')",
            "tools.text: the options must be an object",
        ),
    ] {
        assert_error(source, message);
    }
    let without_host = run_with("tools.line({})", Some(&sprite()), false, None);
    assert!(
        without_host
            .result
            .unwrap_err()
            .starts_with("Error: tools.line: no UI context is available (")
    );
    let without_document = run_with("tools.stroke({})", None, true, None);
    assert!(
        without_document
            .result
            .unwrap_err()
            .starts_with("Error: tools.stroke: no active document (")
    );
}

#[test]
fn gesture_options_are_checked_in_libresprites_order() {
    for (source, message) in [
        (
            "tools.line({frame: 2, layer: 9, tool: 'x'})",
            "tools.line: the frame is out of range",
        ),
        (
            "tools.line({frame: -1})",
            "tools.line: the frame is out of range",
        ),
        (
            "tools.line({layer: 3, tool: 'x'})",
            "tools.line: the layer index is out of range",
        ),
        (
            "tools.line({tool: 'brush', ink: 'x'})",
            "Unknown tool id: brush",
        ),
        (
            "tools.line({ink: 'ink', brush: {type: 'star'}})",
            "Unknown ink id: ink",
        ),
        (
            "tools.line({brush: {type: 'star', size: 0}})",
            "tools.line: unknown brush type: star",
        ),
        (
            "tools.line({brush: {size: 257}})",
            "tools.line: the brush size must be between 1 and 256",
        ),
        (
            "tools.line({brush: {size: 0.5}})",
            "tools.line: the brush size must be between 1 and 256",
        ),
        (
            "tools.line({brush: {angle: 360}})",
            "tools.line: the brush angle must be between 0 and 359",
        ),
        (
            "tools.line({brush: {pattern: 'tiled'}})",
            "tools.line: unknown brush pattern: tiled",
        ),
        (
            "tools.line({brush: {image: {}}})",
            "tools.line: the brush 'image' must be an Image object",
        ),
        (
            "tools.line({brush: {type: 'image', size: 999}, opacity: 300})",
            "tools.line: an image brush needs the 'image' field",
        ),
        (
            "tools.line({opacity: 256, x1: 0})",
            "tools.line: the opacity must be between 0 and 255",
        ),
        (
            "tools.line({opacity: -1})",
            "tools.line: the opacity must be between 0 and 255",
        ),
        (
            "tools.line({x1: 0, y1: 0, x2: 1})",
            "tools.line: 'y2' is required (a sprite-space integer)",
        ),
        (
            "tools.rectangle({x1: '0'})",
            "tools.rectangle: 'x1' is required (a sprite-space integer)",
        ),
        (
            "tools.curve({x1: 0, y1: 0, x2: 0, y2: 0, x3: 0, y3: 0, x4: 0})",
            "tools.curve: 'y4' is required (a sprite-space integer)",
        ),
        (
            "tools.fill({x: 0, y: 0, tolerance: 256})",
            "tools.fill: the tolerance must be between 0 and 255",
        ),
        (
            "tools.fill({x: 0})",
            "tools.fill: 'y' is required (a sprite-space integer)",
        ),
    ] {
        assert_error(source, message);
    }
}

#[test]
fn stroke_checks_its_tool_and_points() {
    for (source, message) in [
        (
            "tools.stroke({tool: 'line'})",
            "tools.stroke: 'line' is not a supported freehand tool (pencil, eraser, spray, contour, blur, jumble)",
        ),
        (
            "tools.stroke({})",
            "tools.stroke: 'points' is required (an array of [x, y] or [x, y, pressure])",
        ),
        (
            "tools.stroke({points: {}})",
            "tools.stroke: 'points' is required (an array of [x, y] or [x, y, pressure])",
        ),
        (
            "tools.stroke({points: []})",
            "tools.stroke: at least one point is needed",
        ),
        (
            "tools.stroke({points: [[0, 0], 5]})",
            "tools.stroke: each point must be [x, y] or [x, y, pressure]",
        ),
        (
            "tools.stroke({points: [[0]]})",
            "tools.stroke: each point needs at least x and y",
        ),
        (
            "tools.stroke({points: [[0, 0, 1.5]]})",
            "tools.stroke: the pressure must be between 0 and 1",
        ),
    ] {
        assert_error(source, message);
    }
}

#[test]
fn text_checks_its_own_options_before_the_target() {
    let font = "font: 'a.ttf', size: 12";
    for (source, message) in [
        (
            "tools.text({frame: 9})".to_owned(),
            "tools.text: 'x' is required (a sprite-space integer)",
        ),
        (
            "tools.text({x: 0, y: 0, frame: 9})".to_owned(),
            "tools.text: 'string' is required",
        ),
        (
            "tools.text({x: 0, y: 0, string: ''})".to_owned(),
            "tools.text: 'string' must not be empty",
        ),
        (
            "tools.text({x: 0, y: 0, string: 'A'})".to_owned(),
            "tools.text: 'font' is required (a TTF/OTF file path)",
        ),
        (
            "tools.text({x: 0, y: 0, string: 'A', font: 'a.ttf'})".to_owned(),
            "tools.text: 'size' is required (an integer between 1 and 999)",
        ),
        (
            "tools.text({x: 0, y: 0, string: 'A', font: 'a.ttf', size: 1000})".to_owned(),
            "tools.text: the font size must be between 1 and 999",
        ),
        (
            "tools.text({x: 0, y: 0, string: 'A', font: 'a.ttf', size: 0.5})".to_owned(),
            "tools.text: the font size must be between 1 and 999",
        ),
        (
            format!("tools.text({{x: 0, y: 0, string: 'A', {font}, frame: 2}})"),
            "tools.text: the frame is out of range",
        ),
        (
            format!("tools.text({{x: 0, y: 0, string: 'A', {font}, layer: 1}})"),
            "tools.text: the layer is hidden",
        ),
        (
            format!("tools.text({{x: 0, y: 0, string: 'A', {font}, layer: 2}})"),
            "tools.text: the layer is locked",
        ),
    ] {
        assert_error(&source, message);
    }
}

#[test]
fn hidden_and_locked_layers_fail_after_the_options() {
    assert_error(
        "tools.line({layer: 1, x1: 0, y1: 0, x2: 1, y2: 1})",
        "ScriptToolLoop: the layer is hidden",
    );
    assert_error(
        "tools.line({layer: 2, x1: 0, y1: 0, x2: 1, y2: 1})",
        "ScriptToolLoop: the layer is locked",
    );
    // Options are checked first.
    assert_error(
        "tools.line({layer: 1, x1: 0})",
        "tools.line: 'y1' is required (a sprite-space integer)",
    );
}

#[test]
fn gestures_send_libresprites_pointer_events() {
    let run = run(r#"
        tools.line({x1: 1.9, y1: -1.5, x2: 3, y2: 2});
        tools.rectangle({x1: 0, y1: 0, x2: 3, y2: 3});
        tools.ellipse({x1: 0, y1: 0, x2: 3, y2: 3, filled: true});
        tools.curve({x1: 0, y1: 0, x2: 1, y2: 1, x3: 2, y3: 2, x4: 3, y4: 3});
        tools.fill({x: 2, y: 1, tolerance: 7, contiguous: false});
        tools.stroke({points: [[0, 0], [1, 1, 0.5], [2, 3]]});
    "#);
    run.result.as_ref().unwrap().as_ref().unwrap();
    use Pointer::{Down, Move, Up};
    let line = gesture(&run, 0);
    assert_eq!(line.tool, "line");
    assert_eq!(line.filled, None);
    assert_eq!(events(&line), [(Down, 1, -1), (Move, 3, 2), (Up, 3, 2)]);
    let rectangle = gesture(&run, 1);
    assert_eq!(
        (rectangle.tool.as_str(), rectangle.filled),
        ("rectangle", Some(false))
    );
    let ellipse = gesture(&run, 2);
    assert_eq!(
        (ellipse.tool.as_str(), ellipse.filled),
        ("ellipse", Some(true))
    );
    let curve = gesture(&run, 3);
    assert_eq!(curve.tool, "curve");
    assert_eq!(
        events(&curve),
        [
            (Down, 0, 0),
            (Move, 3, 3),
            (Up, 3, 3),
            (Down, 1, 1),
            (Move, 1, 1),
            (Up, 1, 1),
            (Move, 2, 2),
            (Down, 2, 2),
            (Up, 2, 2),
        ]
    );
    let fill = gesture(&run, 4);
    assert_eq!(fill.tool, "paint_bucket");
    assert_eq!((fill.tolerance, fill.contiguous), (Some(7), Some(false)));
    assert_eq!(events(&fill), [(Down, 2, 1), (Up, 2, 1)]);
    // The stroke takes the active tool.
    let stroke = gesture(&run, 5);
    assert_eq!(stroke.tool, "spray");
    assert_eq!(
        stroke.events,
        [
            PointerEvent {
                pointer: Down,
                x: 0,
                y: 0,
                pressure: 1.0
            },
            PointerEvent {
                pointer: Move,
                x: 1,
                y: 1,
                pressure: 0.5
            },
            PointerEvent {
                pointer: Move,
                x: 2,
                y: 3,
                pressure: 1.0
            },
            PointerEvent {
                pointer: Up,
                x: 2,
                y: 3,
                pressure: 1.0
            },
        ]
    );
    // Every call targets the current layer and frame.
    let targets: Vec<_> = run
        .calls
        .borrow()
        .iter()
        .map(|(method, layer, frame, _)| (*method, *layer, *frame))
        .collect();
    assert_eq!(targets[0], ("tools.line", 0, 1));
    assert_eq!(targets[5], ("tools.stroke", 0, 1));
}

#[test]
fn gesture_options_reach_the_host() {
    let run = run(r#"
        tools.line({x1: 0, y1: 0, x2: 1, y2: 1, frame: 0, layer: 0, tool: "pencil",
            ink: "paint_copy", color: 0x80ff0010, opacity: 99,
            brush: {type: "square", size: 4, angle: 45, pattern: "paint_brush"}});
        tools.line({x1: 0, y1: 0, x2: 1, y2: 1, ink: "", tool: 7, color: "red",
            brush: {type: "image", size: 0, image: app.activeSprite.layer(0).cel(0).image}});
        tools.stroke({tool: "eraser", points: [[0, 0]], filled: true, ink: 3});
    "#);
    run.result.as_ref().unwrap().as_ref().unwrap();
    let first = gesture(&run, 0);
    assert_eq!(first.tool, "pencil");
    assert_eq!(first.ink.as_deref(), Some("paint_copy"));
    assert_eq!(first.color, Some([0x10, 0x00, 0xff, 0x80]));
    assert_eq!(first.opacity, Some(99));
    assert_eq!(first.brush.kind, Some(BrushType::Square));
    assert_eq!((first.brush.size, first.brush.angle), (Some(4), Some(45)));
    assert_eq!(first.brush.pattern, Some(BrushPattern::PaintBrush));
    assert_eq!(run.calls.borrow()[0].2, 0);
    // Values of the wrong type are ignored, and an empty ink keeps the
    // tool's own.
    let second = gesture(&run, 1);
    assert_eq!(
        (second.tool.as_str(), second.ink.as_deref()),
        ("line", None)
    );
    assert_eq!(second.color, None);
    assert_eq!(second.brush.kind, Some(BrushType::Image));
    // An image brush ignores the size, and takes the image's pixels.
    assert_eq!(second.brush.size, None);
    let image = second.brush.image.expect("the brush image");
    assert_eq!((image.width(), image.height()), (4, 4));
    let third = gesture(&run, 2);
    assert_eq!((third.tool.as_str(), third.filled), ("eraser", Some(true)));
    assert_eq!(third.ink, None);
}

#[test]
fn text_resolves_its_font_against_the_script_folder() {
    let folder = std::env::temp_dir().join("pixelee-a13-text");
    let script = folder.join("draw.js");
    let absolute = std::env::temp_dir()
        .join("b.otf")
        .to_string_lossy()
        .replace('\\', "/");
    let run = run_with(
        &format!(
            "tools.text({{x: -2, y: 1, string: 'Hi', font: 'fonts/../a.ttf', size: 12.7, antialias: true, color: 0xff0000ff}});
             tools.text({{x: 0, y: 0, string: 'B', font: '{absolute}', size: 1, antialias: 'yes'}});"
        ),
        Some(&sprite()),
        true,
        Some(&script),
    );
    run.result.as_ref().unwrap().as_ref().unwrap();
    let calls = run.calls.borrow();
    let ToolCall::Text(text) = &calls[0].3 else {
        panic!("a text call");
    };
    assert_eq!(
        *text,
        Text {
            x: -2,
            y: 1,
            text: "Hi".into(),
            font: folder.join("a.ttf"),
            size: 12,
            antialias: Some(true),
            color: Some([0xff, 0, 0, 0xff]),
        }
    );
    let ToolCall::Text(text) = &calls[1].3 else {
        panic!("a text call");
    };
    assert_eq!(text.font, PathBuf::from(&absolute));
    assert_eq!((text.size, text.antialias, text.color), (1, None, None));
}

fn name(sprite: &Sprite) -> &str {
    sprite.layers()[0].name()
}

fn labels(steps: &Steps) -> Vec<(Option<&str>, &str)> {
    steps
        .earlier
        .iter()
        .map(|(label, sprite)| (label.as_deref(), name(sprite)))
        .collect()
}

const LINE: &str = "tools.line({x1: 0, y1: 0, x2: 1, y2: 1})";

#[test]
fn each_call_is_an_undo_step_of_its_own() {
    let mut run = run(&format!(
        r#"
        const layer = app.activeSprite.layer(0);
        layer.name = "a";
        {LINE};
        layer.name = "b";
        tools.rectangle({{x1: 0, y1: 0, x2: 1, y2: 1}});
        tools.ellipse({{x1: 0, y1: 0, x2: 1, y2: 1}});
        layer.name = "c";
        "#
    ));
    assert_eq!(name(&run.result.unwrap().unwrap()), "c");
    let steps = run.env.take_steps();
    assert_eq!(
        labels(&steps),
        [
            (None, "a"),
            (Some("line"), "tools.line"),
            (None, "b"),
            (Some("rectangle"), "tools.rectangle"),
            (Some("ellipse"), "tools.ellipse"),
        ]
    );
    assert_eq!(steps.label, None);
}

#[test]
fn calls_join_transactions_and_marked_steps() {
    let mut run = run(&format!(
        r#"
        app.transaction(() => {{ {LINE}; app.activeSprite.layer(0).name = "in"; }});
        "#
    ));
    assert_eq!(name(&run.result.unwrap().unwrap()), "in");
    assert_eq!(run.env.take_steps(), Steps::default());

    let mut run = self::run(&format!(
        r#"
        app.beginStep("Outline");
        {LINE};
        tools.fill({{x: 0, y: 0}});
        "#
    ));
    run.result.as_ref().unwrap().as_ref().unwrap();
    let steps = run.env.take_steps();
    assert_eq!(labels(&steps).len(), 1);
    assert_eq!(steps.label.as_deref(), Some("Outline"));

    // A rolled-back beginStep no longer holds the calls.
    let mut run = self::run(&format!(
        r#"
        try {{ app.transaction(() => {{ app.beginStep("x"); throw new Error("no"); }}); }} catch (e) {{}}
        {LINE};
        "#
    ));
    run.result.as_ref().unwrap().as_ref().unwrap();
    let steps = run.env.take_steps();
    assert_eq!(labels(&steps)[1], (Some("line"), "tools.line"));
}

#[test]
fn unchanged_and_failed_calls_make_no_step() {
    let mut run = run(
        "tools.line({tool: 'zoom', x1: 0, y1: 0, x2: 1, y2: 1}); app.activeSprite.layer(0).name = 'z';",
    );
    assert_eq!(name(&run.result.unwrap().unwrap()), "z");
    assert_eq!(run.env.take_steps(), Steps::default());
    assert_error(
        "tools.line({tool: 'hand', x1: 0, y1: 0, x2: 1, y2: 1})",
        "tools.line: the host failed",
    );
}

#[test]
fn many_calls_keep_the_history_limit() {
    let mut run = run(&format!(
        "for (let i = 0; i < 40; i++) {{ app.activeSprite.layer(0).name = 'n' + i; {LINE}; }}"
    ));
    run.result.as_ref().unwrap().as_ref().unwrap();
    let steps = run.env.take_steps();
    assert_eq!(steps.earlier.len(), 64);
    // The oldest steps merged into the next; the newest stay apart.
    assert_eq!(
        labels(&steps)[62..],
        [(None, "n39"), (Some("line"), "tools.line")]
    );
}

#[test]
fn the_tools_object_can_be_replaced_as_in_libresprite() {
    let run = run(
        "globalThis.tools = { line() { app.activeSprite.layer(0).name = 'mine'; } }; tools.line();",
    );
    assert_eq!(name(&run.result.unwrap().unwrap()), "mine");
}

#[test]
fn events_use_the_tool_host_of_their_activation() {
    let start = sprite();
    let mut run = run_with(
        &format!("setEventHandler((event) => {{ if (event === 'go') {LINE}; }});"),
        Some(&start),
        false,
        None,
    );
    assert!(run.result.unwrap().is_some());
    let activation = |tools: Option<Box<dyn ToolHost>>| Activation {
        sprite: Some(&start),
        filename: "doc.ase",
        layer: Some(start.layers()[0].id()),
        tools,
        ..Activation::default()
    };
    let error = run
        .env
        .dispatch(&[EventArg::Str("go")], activation(None))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("tools.line: no UI context is available"),
        "{error}"
    );
    let calls = Calls::default();
    let host = FakeTools {
        active: "spray",
        calls: calls.clone(),
    };
    let edited = run
        .env
        .dispatch(&[EventArg::Str("go")], activation(Some(Box::new(host))))
        .unwrap()
        .unwrap();
    assert_eq!(name(&edited), "tools.line");
    assert_eq!(calls.borrow().len(), 1);
}
