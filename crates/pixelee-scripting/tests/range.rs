// SPDX-License-Identifier: GPL-2.0-only

//! `app.range` (C12): reading and setting the range, and how each edit
//! reaches the host. The studio tests run the same edits on the editor.

use pixelee_core::rotate::Flip;
use pixelee_core::{Cel, CelRange, Depth, Image, Layer, LayerId, RangeKind, Rgba, Sprite};
use pixelee_scripting::{
    EditHost, Hooks, Input, RangeEdit, RangeRequest, SmartFields, run_with_hooks,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const RED: Rgba = [255, 0, 0, 255];

/// Three image layers over three frames, each with a 1×1 cel.
fn sprite() -> (Sprite, [LayerId; 3]) {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    for _ in 0..3 {
        sprite.append_frame(100).unwrap();
    }
    let layers = ["A", "B", "C"].map(|name| sprite.add_layer(Layer::image(name), 0).unwrap());
    for layer in layers {
        for frame in 0..3 {
            let image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
            sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
        }
    }
    (sprite, layers)
}

fn input<'a>(source: &'a str, sprite: Option<&'a Sprite>, layer: Option<LayerId>) -> Input<'a> {
    Input {
        source: source.as_bytes(),
        sprite,
        filename: "",
        layer,
        frame: 1,
        version: "0.1.0-test",
        headless: false,
        storage: BTreeMap::new(),
    }
}

#[derive(Debug, PartialEq)]
struct Seen {
    range: CelRange,
    layer: Option<LayerId>,
    frame: u16,
    edit: RangeEdit,
}

/// Records each request and answers with `answer`: a changed sprite with
/// one more frame, no change, or an error.
#[derive(Clone)]
struct Recorder {
    seen: Rc<RefCell<Vec<Seen>>>,
    answer: Result<bool, &'static str>,
}

impl Recorder {
    fn new(answer: Result<bool, &'static str>) -> Self {
        Self {
            seen: Rc::default(),
            answer,
        }
    }

    fn edits(&self) -> Vec<RangeEdit> {
        self.seen
            .borrow()
            .iter()
            .map(|seen| seen.edit.clone())
            .collect()
    }
}

impl EditHost for Recorder {
    fn edit_range(&mut self, request: RangeRequest<'_>) -> Result<Option<Sprite>, String> {
        self.seen.borrow_mut().push(Seen {
            range: request.range.clone(),
            layer: request.layer,
            frame: request.frame,
            edit: request.edit.clone(),
        });
        match self.answer {
            Ok(true) => {
                let mut sprite = request.sprite.clone();
                sprite.append_frame(100).unwrap();
                Ok(Some(sprite))
            }
            Ok(false) => Ok(None),
            Err(error) => Err(error.to_owned()),
        }
    }
}

fn run(
    source: &str,
    sprite: &Sprite,
    range: Option<CelRange>,
    host: Option<&Recorder>,
) -> Result<Option<Sprite>, String> {
    let layer = sprite.layers().first().map(Layer::id);
    let hooks = Hooks {
        range,
        edits: host.map(|host| Box::new(host.clone()) as Box<dyn EditHost>),
        ..Hooks::default()
    };
    run_with_hooks(input(source, Some(sprite), layer), &[], hooks)
        .map_err(|error| error.to_string())
}

#[test]
fn cel_range_script_reads_and_sets_each_range_kind() {
    let (sprite, [a, b, c]) = sprite();
    let script = r#"
        const r = app.range;
        const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
        const check = (type, layers, frames) => {
            if (r.type !== type || !same(r.layers, layers) || !same(r.frames, frames))
                throw new Error(`got ${r.type} ${r.layers} ${r.frames}, want ${type} ${layers} ${frames}`);
        };
        check("cels", [0, 2], [1]);
        r.selectLayers([2, 1]);
        check("layers", [1, 2], []);
        r.selectFrames([2, 0]);
        check("frames", [], [0, 2]);
        r.selectCels([0], [0, 1]);
        check("cels", [0], [0, 1]);
        r.selectCels([0], []);
        check("empty", [], []);
        r.selectLayers([1]);
        r.clear();
        check("empty", [], []);
        for (const bad of [() => r.selectLayers([3]), () => r.selectFrames([3]),
                           () => r.selectCels([0], [-1]), () => r.selectLayers(5)]) {
            let threw = false;
            try { bad(); } catch (e) { threw = true; }
            if (!threw) throw new Error("bad range accepted");
        }
        check("empty", [], []);
    "#;
    run(script, &sprite, Some(CelRange::of_cels([a, c], [1])), None).unwrap();

    // An empty or missing starting range reads as empty, and a removed
    // layer drops out of the numbers.
    run(
        r#"if (app.range.type !== "empty") throw new Error(app.range.type);"#,
        &sprite,
        Some(CelRange::of_layers([])),
        None,
    )
    .unwrap();
    let mut removed = sprite.clone();
    removed.remove_layer(b).unwrap();
    run(
        r#"if (JSON.stringify(app.range.layers) !== "[1]") throw new Error(app.range.layers);"#,
        &removed,
        Some(CelRange::of_layers([b, c])),
        None,
    )
    .unwrap();

    // Without a sprite there is no range to set.
    let hooks = Hooks {
        range: Some(CelRange::of_frames([0])),
        ..Hooks::default()
    };
    let source = "if (app.range.type !== 'empty') throw new Error(app.range.type); app.range.selectFrames([0]);";
    let error = run_with_hooks(input(source, None, None), &[], hooks).unwrap_err();
    assert!(error.to_string().contains("no active sprite"), "{error}");
}

#[test]
fn cel_range_script_edits_reach_the_host_as_asked() {
    let (sprite, [a, b, _]) = sprite();
    let host = Recorder::new(Ok(false));
    let script = r#"
        const red = app.pixelColor.rgba(255, 0, 0);
        const results = [
            app.range.move(2, -3),
            app.range.cut(),
            app.range.cut(red),
            app.range.clearCels(),
            app.range.fill(red),
            app.range.stroke(red),
            app.range.shift(1, 0),
            app.range.flip("horizontal"),
            app.range.flip("vertical", red),
            app.range.rotate(90),
            app.range.scale(1.5),
            app.range.transform({ reset: true, angle: 30, scaleY: 2, flipH: false }),
            app.range.transform({}),
            app.range.paint([[0, 0], [3, 2]], red),
        ];
        if (results.some((changed) => changed !== false)) throw new Error(results);
    "#;
    let out = run(
        script,
        &sprite,
        Some(CelRange::of_layers([a, b])),
        Some(&host),
    )
    .unwrap();
    assert_eq!(out.as_ref(), Some(&sprite));
    const BLACK: Rgba = [0, 0, 0, 255];
    assert_eq!(
        host.edits(),
        [
            RangeEdit::Move { dx: 2, dy: -3 },
            RangeEdit::Cut { background: BLACK },
            RangeEdit::Cut { background: RED },
            RangeEdit::Clear { background: BLACK },
            RangeEdit::Fill(RED),
            RangeEdit::Stroke(RED),
            RangeEdit::Shift { dx: 1, dy: 0 },
            RangeEdit::Flip {
                flip: Flip::Horizontal,
                background: BLACK
            },
            RangeEdit::Flip {
                flip: Flip::Vertical,
                background: RED
            },
            RangeEdit::Rotate(90.0),
            RangeEdit::Scale(1.5),
            RangeEdit::Transform(SmartFields {
                reset: true,
                angle: Some(30.0),
                scale_x: None,
                scale_y: Some(2.0),
                flip_h: Some(false),
                flip_v: None,
            }),
            RangeEdit::Transform(SmartFields::default()),
            RangeEdit::Paint {
                points: vec![(0, 0), (3, 2)],
                color: RED
            },
        ]
    );
    // Each request carries the current range and the active cel.
    let seen = host.seen.borrow();
    assert!(
        seen.iter()
            .all(|seen| seen.range == CelRange::of_layers([a, b])
                && seen.layer == Some(a)
                && seen.frame == 1)
    );
    assert_eq!(seen[0].range.kind(), RangeKind::Layers);
}

#[test]
fn cel_range_script_rejects_bad_edits_before_the_host() {
    let (sprite, [a, _, _]) = sprite();
    let host = Recorder::new(Ok(true));
    for script in [
        "app.range.flip('sideways');",
        "app.range.fill();",
        "app.range.paint([], app.pixelColor.rgba(1, 2, 3));",
        "app.range.paint([[0]], app.pixelColor.rgba(1, 2, 3));",
        "app.range.paint([[-1, 0]], app.pixelColor.rgba(1, 2, 3));",
        "app.range.transform(3);",
        "app.range.move(1, 1);",
    ] {
        let range = (!script.contains("move")).then(|| CelRange::of_layers([a]));
        let error = run(script, &sprite, range, Some(&host)).unwrap_err();
        assert!(!error.is_empty(), "{script}");
    }
    // The last one had no range.
    let error = run("app.range.move(1, 1);", &sprite, None, Some(&host)).unwrap_err();
    assert!(error.contains("app.range is empty"), "{error}");
    assert!(host.edits().is_empty());

    // Without a host the edits throw.
    let error = run(
        "app.range.fill(1);",
        &sprite,
        Some(CelRange::of_layers([a])),
        None,
    )
    .unwrap_err();
    assert!(error.contains("need the Pixelee Studio host"), "{error}");
}

#[test]
fn cel_range_script_changes_follow_the_run_and_its_transactions() {
    let (sprite, [a, _, _]) = sprite();
    let range = Some(CelRange::of_layers([a]));

    // A change returns true and the next edit sees the changed sprite.
    let host = Recorder::new(Ok(true));
    let out = run(
        r#"
        if (app.range.fill(1) !== true) throw new Error("no change");
        if (app.activeSprite.totalFrames !== 4) throw new Error(app.activeSprite.totalFrames);
        app.range.fill(1);
        "#,
        &sprite,
        range.clone(),
        Some(&host),
    )
    .unwrap()
    .unwrap();
    assert_eq!(out.frames().len(), 5);

    // A failed transaction rolls its range edits back; the run goes on.
    let out = run(
        r#"
        try {
            app.transaction(() => { app.range.fill(1); throw new Error("stop"); });
        } catch (e) {}
        if (app.activeSprite.totalFrames !== 3) throw new Error(app.activeSprite.totalFrames);
        app.transaction(() => app.range.fill(1));
        "#,
        &sprite,
        range.clone(),
        Some(&host),
    )
    .unwrap()
    .unwrap();
    assert_eq!(out.frames().len(), 4);

    // A host error becomes a script error that a script can catch.
    let host = Recorder::new(Err("All selected layers are locked"));
    let out = run(
        r#"
        let message = "";
        try { app.range.rotate(90); } catch (e) { message = e.message; }
        if (message !== "All selected layers are locked") throw new Error(message);
        "#,
        &sprite,
        range.clone(),
        Some(&host),
    )
    .unwrap();
    assert_eq!(out.as_ref(), Some(&sprite));
    let error = run("app.range.rotate(90);", &sprite, range, Some(&host)).unwrap_err();
    assert!(error.contains("All selected layers are locked"), "{error}");
}
